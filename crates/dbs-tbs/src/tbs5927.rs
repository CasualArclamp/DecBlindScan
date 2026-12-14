// made by CasualArclamp
//! The TBS 5927 as a [`Frontend`]: STV0910 demod and STV6120 tuner through
//! the driver's QBOX I2C property. Register facts are in `docs/DESIGN.md`.
//!
//! Do not use the 5927 while EBSpro (or any other BDA program) has it open:
//! both programs then write the same registers.

use std::collections::BTreeMap;
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use dbs_core::frontend::rf_steps;
use dbs_core::lnb::IF_MAX_KHZ;
use dbs_core::peaks::{Candidate, candidates};
use dbs_core::{
    BlindMode, Carrier, Coding, Fec, Frontend, Lnb, Modulation, Pol, RfPoint, RollOff, ScanEvent,
    ScanRange, SignalInfo, Standard, dvbs2,
};

use crate::ks::{self, KsFilter};
use crate::qbox::{Qbox, STV0910_ADDR as D};
use crate::stv6120::{self, ADDR as T, TUNER1};

const PID: &str = "pid_5927";
/// TBS 5927SE (USB\\VID_734C&PID_5929, Device Manager, 2026-12-13). Its
/// demod is an Availink AVL6261A, not an STV0910: this back end must not
/// touch it (no register reads, no writes).
pub(crate) const PID_SE: &str = "pid_5929";

/// True for a 5927 (STV0910), which opens without a chip check.
fn known(key: &str) -> bool {
    key.ends_with(PID)
}
/// P1_I2CRPT: the I2C repeater to the tuner. 0x34 after power-up.
const I2CRPT: u16 = 0xF12A;
const RPT_CLOSED: u8 = 0x34;
/// AGC1CN: bit 7 freezes the AGC1 loop.
const AGC1CN: u16 = 0xF206;
/// POWERI, POWERQ, two more, AGCIQIN1, AGCIQIN0.
const POWERI: u16 = 0xF20A;
/// The tuner filter for the RF scan: 5 MHz cutoff (10 MHz wide).
const SCAN_CUTOFF_MHZ: u32 = 5;
/// `POWERI` while the AGC regulates (measured, about 145).
const POWER_TARGET: f32 = 145.0;

/// STV0910 master clock (SFRINIT 0x0E38 = 7498 kS/s in the EBSpro lock dump).
const MCLK: f64 = 135e6;
// Demod path 2 registers (docs/research/tbs-bda-and-stv0910.md, section 4.4).
const IQCONST: u16 = 0xF200;
const ISYMB: u16 = 0xF202;
const DEMOD: u16 = 0xF210;
const DMDMODCOD: u16 = 0xF211;
const DSTATUS: u16 = 0xF212;
const DMDCFGMD: u16 = 0xF214;
const DMDISTATE: u16 = 0xF216;
const DMDSTATE: u16 = 0xF21B;
const SPECINV: u16 = 0xF224;
const CARCFG: u16 = 0xF238;
const CFRUP: u16 = 0xF242;
const CFRLOW: u16 = 0xF246;
const CFRINIT: u16 = 0xF248;
const CFR: u16 = 0xF24C;
const SFRINIT: u16 = 0xF25E;
const SFRUP: u16 = 0xF260;
const SFRLOW: u16 = 0xF262;
const SFR: u16 = 0xF264;
const TMGREG: u16 = 0xF268;
const TMGOBS: u16 = 0xF26D;
const NNOSDATAT: u16 = 0xF280;
const VITCURPUN: u16 = 0xF33A;
const MATSTR: u16 = 0xF360;
/// Blindscan 2: tuner cutoff (72 MHz wide) and the search span on each side.
const WIDE_CUTOFF_MHZ: u32 = 36;
const WINDOW_KHZ: i32 = 30_000;
/// Blindscan 2: the next window starts this far below the end of the last one.
const WINDOW_OVERLAP_KHZ: u32 = 10_000;
/// Time for one blind search. A present carrier locked in 50-120 ms in the tests.
const SEARCH_TIMEOUT: Duration = Duration::from_millis(1500);

/// SNR in dB from `NNOSPLHT` (PL-header noise). Own fit to EBSpro on three
/// carriers (13.6, 12.0 and 12.1 dB, 2026-12-13): good near 12-14 dB only.
pub fn snr_db(nnosplht: f64) -> f32 {
    (67.3 - 15.5 * nnosplht.max(1.0).log10()) as f32
}

/// RF level in dBm from `AGCIQIN` after a lock. Own fit to EBSpro on the same
/// three carriers (-39, -45 and -50 dBm).
pub fn rf_dbm(agciqin: u16) -> f32 {
    (f64::from(agciqin) * 0.00308 - 149.1) as f32
}

/// DVB-S code rate from `VITCURPUN` bits 4:0. Not checked on a real DVB-S carrier.
fn dvbs_fec(v: u8) -> Option<Fec> {
    Some(match v & 0x1F {
        0x0D => Fec::R1_2,
        0x12 => Fec::R2_3,
        0x15 => Fec::R3_4,
        0x18 => Fec::R5_6,
        0x19 => Fec::R6_7,
        0x1A => Fec::R7_8,
        _ => return None,
    })
}

/// RF frequency of an IF inside one range (the reverse of `Lnb::tune`).
pub(crate) fn rf_of(lnb: &Lnb, range: &ScanRange, if_khz: u32) -> u32 {
    let t = lnb.tune(range.start_khz);
    if t.inverted {
        let lo = range.start_khz + t.if_khz;
        lo - if_khz
    } else {
        let lo = range.start_khz - t.if_khz;
        lo + if_khz
    }
}

/// Two reports of one carrier (overlapping windows, sub-ranges).
pub(crate) fn same(a: &Carrier, b: &Carrier) -> bool {
    a.freq_khz.abs_diff(b.freq_khz) < (a.symbol_rate.max(b.symbol_rate) / 4000).max(1_000)
}

/// One blind-search lock: carrier offset from the tuned IF, and symbol rate.
#[derive(Debug, Clone, Copy)]
struct Lock {
    offset_khz: f64,
    sr: f64,
    ms: u32,
    /// The stream layer locked too (DVB-S2 packet delineator, DVB-S Viterbi).
    /// A demod lock without it was a false lock in the tests (2026-12-13).
    valid: bool,
}

const PDELSTATUS1: u16 = 0xF369;
const VSTATUSVIT: u16 = 0xF33E;
/// Time for the stream layer to lock after the demod lock.
const STREAM_TIMEOUT: Duration = Duration::from_millis(400);

/// The demod setup that a cold 5927 needs (after a power cycle). These are
/// the setup registers (not the status registers) that differ between a
/// power-on dump and a dump taken while EBSpro held a lock (2026-12-13).
/// Observed values only; see docs/DESIGN.md.
const COLD_INIT: &[(u16, u8)] = &[
    (0xF11C, 0x40), // OUTCFG
    (0xF1B6, 0x22), // SYNTCTRL
    (0xFA86, 0x06), // GENCFG
    (0xF206, 0x19), // AGC1CN (AGC running)
    (0xF25B, 0x80), // KREFTMG2
    (0xF297, 0x1A), // ACLC2S2Q
    (0xF298, 0x18), // ACLC2S28
    (0xF299, 0x19), // ACLC2S216A
    (0xF29A, 0x09), // ACLC2S232A
    (0xF29D, 0x31), // BCLC2S28
    (0xF2B1, 0xCC), // MODCODLST1
    (0xF30D, 0x2A), // NOSRAMCFG
    (0xF350, 0x00), // PDELCTRL1: no ISI filter
    (0xF351, 0x21), // PDELCTRL2
    (0xF35F, 0xFF), // ISIBITENA
    (0xF36F, 0x20), // PDELCTRL3
    (0xF372, 0x00), // TSCFGH
    (0xF374, 0x20), // TSCFGL
    (0xF375, 0x00), // TSSYNC: 0x20 (cold) gives 0x00 in place of the 0x47 sync byte
    // TS output values from the EBSpro TS lock. The generic-stream tests
    // (docs/DESIGN.md) change these; a new open puts them back.
    (0xF373, 0x04), // TSCFGM
    (0xF377, 0x00), // TSINSDELM
    (0xF378, 0x00), // TSINSDELL
    (0xF392, 0x01), // TSDLYSET2
    (0xF393, 0x18), // TSDLYSET1
    (0xF394, 0x00), // TSDLYSET0
];
/// TS output for transport streams (the EBSpro TS lock values).
const TS_OUT: &[(u16, u8)] = &[
    (0xF350, 0x00), // PDELCTRL1: no ISI filter
    (0xF351, 0x21), // PDELCTRL2
    (0xF374, 0x20), // TSCFGL
    (0xF377, 0x00), // TSINSDELM
    (0xF378, 0x00), // TSINSDELL
    (0xF392, 0x01), // TSDLYSET2
    (0xF393, 0x18), // TSDLYSET1
    (0xF394, 0x00), // TSDLYSET0
];
/// Output for generic streams: the values EBSpro leaves with FrameMode=1 and
/// "Raw data handling" (docs/DESIGN.md). The bytes come with repeats, but
/// the BBFRAMEs and most IP packets in them decode.
const RAW_OUT: &[(u16, u8)] = &[
    (0xF350, 0x00), // PDELCTRL1: all ISIs
    (0xF351, 0xA1), // PDELCTRL2: FORCE_CONTINUOUS
    (0xF374, 0x20), // TSCFGL
    (0xF377, 0x00), // TSINSDELM
    (0xF378, 0x00), // TSINSDELL
    (0xF392, 0x00), // TSDLYSET2
    (0xF393, 0x78), // TSDLYSET1
    (0xF394, 0xC0), // TSDLYSET0
];
/// P2_TSSTATEM. Bit 0 is `TSOUT_NOSYNC`: the TS output does not wait for
/// sync bytes. A generic stream has none: without the bit, only about
/// 0.8 Mbit/s of mostly filler frames came out of a 49 MS/s ACM carrier,
/// with the bit about 86 Mbit/s of whole frames (2026-12-14). The bit
/// stays set until it is cleared, so a TS carrier clears it.
const TSSTATEM: u16 = 0xF370;

/// MATSTR1: the current MATYPE1 (bits 7:6 = TS/GS; 3 = transport stream).
const MATSTR1: u16 = 0xF360;

/// P2_NBITER_NF1..SF27: LDPC iterations, 100 for each MODCOD in the lock dump.
const NBITER: std::ops::RangeInclusive<u16> = 0xFAC0..=0xFAF3;

/// The TBS USB vendor id in a device path.
const VID: &str = "vid_734c";
/// STV0910 `MID` register and its value (cut 2: 0x51, read on the 5927).
const MID: u16 = 0xF100;
const MID_STV0910: u8 = 0x51;

/// The TBS tuner filters, the 5927 first. A 5927 SE or another TBS box
/// with an STV0910 can have a different product id.
pub(crate) fn tbs_tuners() -> Vec<String> {
    let mut v: Vec<String> = ks::interfaces(&ks::KSCATEGORY_BDA_NETWORK_TUNER)
        .into_iter()
        .filter(|p| p.to_ascii_lowercase().contains(VID))
        .collect();
    v.sort_by_key(|p| !known(&device_key(p)));
    v
}

/// "vid_734c&pid_xxxx" of a device path: the same key is in the path of
/// each filter of that box.
pub(crate) fn device_key(path: &str) -> String {
    let p = path.to_ascii_lowercase();
    let i = p.find(VID).unwrap_or(0);
    p[i..].chars().take(VID.len() + 9).collect()
}

/// Open the first TBS tuner with an STV0910 demod (a 5927 without a check).
fn find_device() -> io::Result<(Qbox, String)> {
    for path in tbs_tuners() {
        let Ok(q) = Qbox::open_path(&path) else {
            continue;
        };
        let key = device_key(&path);
        if key.ends_with(PID_SE) {
            // Availink AVL6261A: `tbs5927se`, not this back end. No probe.
            continue;
        }
        if known(&key) || q.read_reg(crate::qbox::STV0910_ADDR, MID).ok() == Some(MID_STV0910) {
            return Ok((q, key));
        }
    }
    let se = tbs_tuners().iter().any(|p| device_key(p).ends_with(PID_SE));
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        if se {
            "the only TBS box is a 5927SE (AVL6261A): see tbs5927se"
        } else {
            "no TBS 5927 (or other TBS STV0910 box) was found"
        },
    ))
}

/// True when a TBS tuner filter is present (a 5927, a 5927 SE or another
/// TBS USB box; `open` checks for the STV0910).
pub fn present() -> bool {
    !tbs_tuners().is_empty()
}

pub struct Tbs5927 {
    q: Qbox,
    /// "vid_734c&pid_xxxx" of the open box.
    key: String,
    /// The carrier that `tune` locked, for `signal`.
    tuned: Option<Carrier>,
    /// The LNB supply and tone that are on now (polarisation, 22 kHz).
    lnb_state: Option<(Pol, bool, dbs_core::Diseqc)>,
    /// The `IQSYMB_SEL` value in `IQCONST` now.
    iq_point: Option<u8>,
}

impl Drop for Tbs5927 {
    /// Leave the box as EBSpro does at close: demod stopped, LNB off.
    fn drop(&mut self) {
        if self.lnb_state.is_some() || self.tuned.is_some() {
            let _ = self.w(DMDISTATE, 0x5C);
            let _ = self.q.set_22k(false);
            let _ = self.q.set_lnb_power(None);
        }
    }
}

fn err(e: io::Error) -> String {
    format!("TBS 5927: {e}")
}

impl Tbs5927 {
    pub fn open() -> io::Result<Self> {
        let (q, key) = find_device()?;
        Ok(Self {
            q,
            key,
            tuned: None,
            lnb_state: None,
            iq_point: None,
        })
        .and_then(|t| t.init().map(|()| t))
    }

    /// Write the setup that a cold demod needs. Safe to repeat.
    pub fn init(&self) -> io::Result<()> {
        for &(reg, v) in COLD_INIT {
            self.w(reg, v)?;
        }
        // STV6120 register 0x0A: bits 3 and 4 were clear after one power
        // cycle (0x03) and set in every working dump (0x1B). With them clear
        // no RF reaches the demod (POWERI 2, 2026-12-13).
        self.w(I2CRPT, (RPT_CLOSED & !0x86) | 0x80)?;
        let r = self.q.read_reg8(T, 0x0A).and_then(|v| {
            if v & 0x18 != 0x18 {
                self.q.write_regs8(T, 0x0A, &[v | 0x18])
            } else {
                Ok(())
            }
        });
        self.w(I2CRPT, RPT_CLOSED)?;
        r?;
        let iters = [0x64u8; 0x34];
        for (k, chunk) in iters.chunks(16).enumerate() {
            self.q
                .write_regs(D, NBITER.start() + 16 * k as u16, chunk)?;
        }
        Ok(())
    }

    /// Write one demod register (for probes and experiments).
    pub fn poke(&self, reg: u16, v: u8) -> io::Result<()> {
        self.w(reg, v)
    }

    /// Read one demod register.
    pub fn peek(&self, reg: u16) -> io::Result<u8> {
        self.r(reg)
    }

    fn w(&self, reg: u16, v: u8) -> io::Result<()> {
        self.q.write_regs(D, reg, &[v])
    }

    fn r(&self, reg: u16) -> io::Result<u8> {
        self.q.read_reg(D, reg)
    }

    fn r16(&self, reg: u16) -> io::Result<[u8; 2]> {
        let mut b = [0u8; 2];
        self.q.read_regs(D, reg, &mut b)?;
        Ok(b)
    }

    /// Stop the demod and tune the STV6120 to one IF. `regs` holds the tuner block.
    fn tune_if(&self, regs: &mut [u8; 7], if_khz: u32, cutoff_mhz: u32) -> io::Result<()> {
        self.w(DMDISTATE, 0x5C)?;
        self.w(I2CRPT, (RPT_CLOSED & !0x86) | 0x80)?;
        *regs = stv6120::lo_regs(*regs, if_khz, cutoff_mhz);
        let r = self
            .q
            .write_regs8(T, TUNER1, regs)
            .and_then(|_| self.q.read_reg8(T, TUNER1 + 6).map(|_| ()));
        regs[6] &= !0x06;
        self.w(I2CRPT, RPT_CLOSED)?;
        r
    }

    /// One blind search around the tuned IF. The carrier search runs from
    /// `cfr_low_khz` to `cfr_up_khz` (offsets from the tuned IF).
    fn search(
        &self,
        sr_guess: f64,
        sr_min: f64,
        sr_max: f64,
        cfr_low_khz: i32,
        cfr_up_khz: i32,
    ) -> io::Result<Option<Lock>> {
        let cfr = |khz: i32| (((i64::from(khz)) << 16) / 135_000).clamp(-0x7FFF, 0x7FFF) as i16;
        let sfr = |sps: f64| ((sps * 65536.0 / MCLK).round() as u16).clamp(1, 0x7FFF);
        // Automatic roll-off; DVB-S2 + DVB-S + scan + carrier autoscan.
        self.w(DEMOD, self.r(DEMOD)? & 0x7F)?;
        self.w(DMDCFGMD, self.r(DMDCFGMD)? | 0xF0)?;
        self.w(DMDISTATE, 0x1F)?;
        self.w(CARCFG, 0x46)?;
        self.q
            .write_regs(D, CFRUP, &cfr(cfr_up_khz).to_be_bytes())?;
        self.q
            .write_regs(D, CFRLOW, &cfr(cfr_low_khz).to_be_bytes())?;
        // Start at zero offset when it is inside the span, else at the low end.
        self.q.write_regs(
            D,
            CFRINIT,
            &cfr(0.clamp(cfr_low_khz, cfr_up_khz.max(cfr_low_khz))).to_be_bytes(),
        )?;
        self.q
            .write_regs(D, SFRINIT, &sfr(sr_guess).to_be_bytes())?;
        self.q.write_regs(D, SFRUP, &sfr(sr_max).to_be_bytes())?;
        self.q.write_regs(D, SFRLOW, &sfr(sr_min).to_be_bytes())?;
        self.w(DMDISTATE, 0x00)?;
        let t0 = Instant::now();
        while t0.elapsed() < SEARCH_TIMEOUT {
            // DSTATUS bit 3: definitive lock.
            if self.r(DSTATUS)? & 0x08 != 0 {
                let ms = t0.elapsed().as_millis() as u32;
                let mut sf = [0u8; 4];
                self.q.read_regs(D, SFR, &mut sf)?;
                let mut tg = [0u8; 3];
                self.q.read_regs(D, TMGREG, &mut tg)?;
                let sr0 = f64::from(u32::from_be_bytes(sf)) * MCLK / 4_294_967_296.0;
                let tmg = f64::from(i32::from_be_bytes([tg[0], tg[1], tg[2], 0]) >> 8);
                let c = self.r16(CFR)?;
                let dvbs = self.r(DMDSTATE)? & 0x20 != 0;
                let t1 = Instant::now();
                let valid = loop {
                    // PDELSTATUS1 bit 1: packet delineator lock. VSTATUSVIT bit 3:
                    // Viterbi lock (DVB-S; not checked on a real DVB-S carrier).
                    let ok = if dvbs {
                        self.r(VSTATUSVIT)? & 0x08 != 0
                    } else {
                        self.r(PDELSTATUS1)? & 0x02 != 0
                    };
                    if ok || t1.elapsed() > STREAM_TIMEOUT {
                        break ok;
                    }
                };
                return Ok(Some(Lock {
                    offset_khz: f64::from(i16::from_be_bytes(c)) * 135_000.0 / 65536.0,
                    sr: sr0 + sr0 * tmg / 536_870_912.0,
                    ms,
                    valid,
                }));
            }
        }
        self.w(DMDISTATE, 0x5C)?;
        Ok(None)
    }

    /// Read the parameters of the locked carrier. `if_khz` is the tuned IF.
    fn describe(
        &self,
        lnb: &Lnb,
        range: &ScanRange,
        if_khz: u32,
        lock: Lock,
    ) -> io::Result<Carrier> {
        let carrier_if = (f64::from(if_khz) + lock.offset_khz).round() as u32;
        let freq_khz = rf_of(lnb, range, carrier_if);
        thread::sleep(Duration::from_millis(150));
        let dvbs = self.r(DMDSTATE)? & 0x20 != 0;
        // ACM changes the MODCOD from frame to frame: take the most common one.
        let mut seen: BTreeMap<u8, u32> = BTreeMap::new();
        let mut short = false;
        let mut pilots = false;
        for _ in 0..12 {
            let m = self.r(DMDMODCOD)?;
            if (m >> 2) & 0x1F != 0 {
                *seen.entry((m >> 2) & 0x1F).or_insert(0) += 1;
                short = m & 2 != 0;
                pilots = m & 1 != 0;
            }
        }
        let mc = seen
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(m, _)| *m)
            .unwrap_or(0);
        let ma = self.r16(MATSTR)?;
        let tmgobs = self.r(TMGOBS)?;
        let inverted = self.r(SPECINV)? & 0x80 != 0;
        let mut noise = 0.0;
        for _ in 0..6 {
            let mut b = [0u8; 6];
            self.q.read_regs(D, NNOSDATAT, &mut b)?;
            // DVB-S has no PL header: use the data noise there.
            let (hi, lo) = if dvbs { (b[0], b[1]) } else { (b[4], b[5]) };
            noise += f64::from(u16::from_be_bytes([hi, lo]));
        }
        let agc = u16::from_be_bytes(self.r16(0xF20E)?);
        let (standard, modulation, fec, coding, roll_off, streams) = if dvbs {
            let fec = dvbs_fec(self.r(VITCURPUN)?);
            (
                Standard::DvbS,
                Modulation::Qpsk,
                fec,
                Coding::Ccm,
                Some(RollOff::R35),
                0,
            )
        } else {
            let (m, f) = dvbs2::modcod(mc).map_or((Modulation::Qpsk, None), |(m, f)| (m, Some(f)));
            // MATYPE-1: bit 5 = single stream, bit 4 = CCM, bits 1:0 = roll-off.
            let ccm = ma[0] & 0x10 != 0;
            let single = ma[0] & 0x20 != 0;
            let ro = match (tmgobs >> 6) & 3 {
                0 => Some(RollOff::R35),
                1 => Some(RollOff::R25),
                2 => Some(RollOff::R20),
                _ => None,
            };
            let coding = if ccm { Coding::Ccm } else { Coding::Acm };
            // A MIS count needs a pass over the ISIs; 1 marks "MIS, count not read".
            (Standard::DvbS2, m, f, coding, ro, u8::from(!single))
        };
        Ok(Carrier {
            freq_khz,
            pol: range.pol,
            symbol_rate: lock.sr.round() as u32,
            standard,
            modulation,
            fec,
            inverted,
            roll_off,
            pilots: (!dvbs).then_some(pilots),
            coding,
            short_frames: short,
            rf_level_dbm: rf_dbm(agc),
            snr_db: snr_db(noise / 6.0),
            streams,
            ber: 0.0,
            lock_ms: Some(lock.ms),
        })
    }

    /// The RF part of a range as IF: (if_lo, if_hi, tone, inverted).
    pub(crate) fn if_span(lnb: &Lnb, range: &ScanRange) -> Option<(u32, u32, bool, bool)> {
        let s = rf_steps(lnb, range, 1_000);
        let (a, b) = (s.first()?, s.last()?);
        if a.2 != b.2 {
            return None;
        }
        let inv = lnb.tune(a.0).inverted;
        Some((a.1.min(b.1), a.1.max(b.1), a.2, inv))
    }

    /// Blindscan 2: step the tuner, let the demod search each 60 MHz window.
    fn scan_device(
        &self,
        lnb: &Lnb,
        range: &ScanRange,
        regs: &mut [u8; 7],
        event: &mut dyn FnMut(ScanEvent) -> bool,
    ) -> Result<(), String> {
        let (if_lo, if_hi, _, _) = Self::if_span(lnb, range)
            .ok_or("A range must not cross the 22 kHz band switch. Split it into two ranges.")?;
        let mut found: Vec<Carrier> = Vec::new();
        // Everything below `next` (IF, kHz) has been searched.
        let mut next = if_lo;
        while next < if_hi {
            let centre = (next + WINDOW_KHZ as u32).min(IF_MAX_KHZ);
            if !event(ScanEvent::Progress {
                at_khz: rf_of(lnb, range, next),
            }) {
                return Ok(());
            }
            self.tune_if(regs, centre, WIDE_CUTOFF_MHZ).map_err(err)?;
            let mut low = next as i32 - centre as i32;
            let mut locks = 0;
            let reached = loop {
                if low >= WINDOW_KHZ || locks >= 12 {
                    break centre as i32 + low;
                }
                let Some(lock) = self
                    .search(
                        20e6,
                        1e6,
                        2.0 * f64::from(WINDOW_KHZ) * 1000.0,
                        low,
                        WINDOW_KHZ,
                    )
                    .map_err(err)?
                else {
                    break centre as i32 + WINDOW_KHZ;
                };
                locks += 1;
                if !lock.valid {
                    let rf = rf_of(
                        lnb,
                        range,
                        (f64::from(centre) + lock.offset_khz).round() as u32,
                    );
                    event(ScanEvent::Log(format!(
                        "False lock at {:.3} MHz (SR {:.0} kS/s): no stream lock",
                        f64::from(rf) / 1000.0,
                        lock.sr / 1000.0
                    )));
                    low += 3_000;
                    continue;
                }
                let half = (lock.sr * 1.35 / 2000.0) as i32;
                let off = lock.offset_khz.round() as i32;
                // Move past this carrier, and at least 2 MHz on.
                low = (off + half + 1_000).max(low + 2_000);
                let c = self.describe(lnb, range, centre, lock).map_err(err)?;
                if (range.start_khz..=range.stop_khz).contains(&c.freq_khz)
                    && !found.iter().any(|o| same(o, &c))
                {
                    found.push(c.clone());
                    if !event(ScanEvent::Found(c)) {
                        return Ok(());
                    }
                }
            };
            // A carrier cut by the filter edge gets a second chance in the next window.
            next = (reached as u32)
                .saturating_sub(WINDOW_OVERLAP_KHZ)
                .max(next + WINDOW_OVERLAP_KHZ);
            if centre >= IF_MAX_KHZ && reached as u32 >= IF_MAX_KHZ {
                break;
            }
        }
        Ok(())
    }

    /// Blindscan 1: RF scan, then a blind lock at each peak.
    fn scan_frequencies(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        regs: &mut [u8; 7],
        event: &mut dyn FnMut(ScanEvent) -> bool,
    ) -> Result<(), String> {
        let mut pts = Vec::new();
        for (rf_khz, if_khz, _) in rf_steps(lnb, range, 2_000) {
            let level = self.level_at(regs, if_khz).map_err(err)?;
            let p = RfPoint { rf_khz, level };
            pts.push(p);
            if !event(ScanEvent::Rf(p)) || !event(ScanEvent::Progress { at_khz: rf_khz }) {
                return Ok(());
            }
        }
        let mut queue: Vec<Candidate> = candidates(&pts, 3.0);
        event(ScanEvent::Log(format!(
            "RF scan: {} candidates: {}",
            queue.len(),
            queue
                .iter()
                .map(|c| format!("{}/{}", c.centre_khz / 1000, c.width_khz / 1000))
                .collect::<Vec<_>>()
                .join(" ")
        )));
        queue.reverse();
        let mut found: Vec<Carrier> = Vec::new();
        while let Some(cand) = queue.pop() {
            if !event(ScanEvent::Progress {
                at_khz: cand.centre_khz,
            }) {
                return Ok(());
            }
            let if_khz = lnb.tune(cand.centre_khz).if_khz;
            let half = cand.width_khz / 2;
            let cutoff = (half / 1000 + 4).clamp(5, WIDE_CUTOFF_MHZ);
            self.tune_if(regs, if_khz, cutoff).map_err(err)?;
            let span = ((half + 2_000) as i32).min(cutoff as i32 * 1000);
            let sr_guess = (f64::from(cand.width_khz) * 1000.0 / 1.25).min(45e6);
            let Some(lock) = self
                .search(
                    sr_guess,
                    1e6,
                    f64::from(cand.width_khz) * 1100.0 + 2e6,
                    -span,
                    span,
                )
                .map_err(err)?
                .filter(|l| l.valid)
            else {
                event(ScanEvent::Log(format!(
                    "No lock at {} MHz ({} MHz wide)",
                    cand.centre_khz / 1000,
                    cand.width_khz / 1000
                )));
                continue;
            };
            let c = self.describe(lnb, range, if_khz, lock).map_err(err)?;
            // Try the parts of the candidate that this carrier does not cover.
            let bw = (c.width_hz() / 1000.0) as u32;
            let (c_lo, c_hi) = (c.freq_khz.saturating_sub(bw / 2), c.freq_khz + bw / 2);
            let (k_lo, k_hi) = (cand.centre_khz - half, cand.centre_khz + half);
            for (a, b) in [(k_lo, c_lo), (c_hi, k_hi)] {
                if b > a + 4_000 {
                    queue.push(Candidate {
                        centre_khz: a + (b - a) / 2,
                        width_khz: b - a,
                    });
                }
            }
            if found.iter().any(|o| same(o, &c)) {
                event(ScanEvent::Log(format!(
                    "{} MHz ({} MHz wide): locked again on {:.3} MHz",
                    cand.centre_khz / 1000,
                    cand.width_khz / 1000,
                    c.freq_mhz()
                )));
            } else {
                found.push(c.clone());
                if !event(ScanEvent::Found(c)) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// LNB supply and tone. The commands go out every time: the driver
    /// turns the LNB off when the stream pins stop, so `lnb_state` can be
    /// wrong. A change needs 300 ms to settle.
    ///
    /// With a switch (`lnb.diseqc`), a change also sends the switch command:
    /// tone off, message, tone burst, then the band tone, with 20 ms gaps
    /// (DiSEqC bus timing: at least 15 ms between parts).
    fn set_lnb(&mut self, lnb: &Lnb, pol: Pol, tone: bool) -> io::Result<()> {
        set_lnb(&self.q, &mut self.lnb_state, lnb, pol, tone)
    }

    /// Open the repeater, check the tuner block, unfreeze the AGC. Returns the
    /// values to restore. Stops when the tuner block does not look sane: a bad
    /// write there needs a power cycle of the box.
    fn sweep_begin(&self) -> Result<([u8; 7], u8), String> {
        self.q
            .write_regs(D, I2CRPT, &[(RPT_CLOSED & !0x86) | 0x80])
            .map_err(err)?;
        let mut tuner = [0u8; 7];
        let read = self.q.read_regs8(T, TUNER1, &mut tuner);
        let lo = stv6120::lo_khz(tuner);
        if read.is_err()
            || tuner == [0xFF; 7]
            || !(250_000..=2_500_000).contains(&lo)
            || tuner[6] & 0x06 != 0
        {
            let _ = self.q.write_regs(D, I2CRPT, &[RPT_CLOSED]);
            return Err(format!(
                "TBS 5927: the tuner registers {tuner:02x?} do not look correct. \
                 Unplug the box, wait 10 s and plug it in again."
            ));
        }
        let agc1cn = self.q.read_reg(D, AGC1CN).map_err(err)?;
        self.q
            .write_regs(D, AGC1CN, &[agc1cn & 0x7F])
            .map_err(err)?;
        Ok((tuner, agc1cn))
    }

    /// Put the tuner and AGC back. The LNB stays on (the user tunes next).
    fn sweep_end(&mut self, tuner: [u8; 7], agc1cn: u8) {
        let mut back = tuner;
        back[6] &= !0x06;
        let _ = self.q.write_regs8(T, TUNER1, &back);
        let _ = self.q.write_regs(D, AGC1CN, &[agc1cn]);
        let _ = self.q.write_regs(D, I2CRPT, &[RPT_CLOSED]);
    }

    /// Tune the LO to one IF and read the input level.
    fn level_at(&self, regs: &mut [u8; 7], if_khz: u32) -> io::Result<f32> {
        *regs = stv6120::lo_regs(*regs, if_khz, SCAN_CUTOFF_MHZ);
        self.q.write_regs8(T, TUNER1, regs)?;
        // One read of the calibration register: the PLL and the AGC settle
        // in that time (one I2C call, about 12 ms).
        let _ = self.q.read_reg8(T, TUNER1 + 6)?;
        regs[6] &= !0x06;
        let mut a = [0u8; 6];
        self.q.read_regs(D, POWERI, &mut a)?;
        Ok(level(u16::from_be_bytes([a[4], a[5]]), a[0]))
    }
}

/// One relative level from AGCIQIN and POWERI. Inside the AGC range it is
/// AGCIQIN / 1000 (higher = more power). Below that range AGCIQIN reads 0
/// and POWERI falls under its target, so the level goes below zero.
pub fn level(agciqin: u16, poweri: u8) -> f32 {
    if agciqin >= 1000 {
        f32::from(agciqin) / 1000.0
    } else {
        -(POWER_TARGET - f32::from(poweri)).max(0.0) / 5.0
    }
}

impl Frontend for Tbs5927 {
    fn name(&self) -> String {
        if self.key.ends_with(PID) {
            "TBS 5927 USB DVB-S2 Tuner".into()
        } else {
            format!("TBS STV0910 USB tuner ({})", self.key.replace('&', " "))
        }
    }

    fn blind_scan(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        mode: BlindMode,
        event: &mut dyn FnMut(ScanEvent) -> bool,
    ) -> Result<(), String> {
        let Some((_, _, tone, _)) = Self::if_span(lnb, range) else {
            return Err(format!(
                "{}-{} MHz: the range is outside the tuner IF range, or it crosses the 22 kHz switch. \
                 Split it at {} MHz.",
                range.start_khz / 1000,
                range.stop_khz / 1000,
                lnb.switch_khz / 1000
            ));
        };
        self.tuned = None;
        self.set_lnb(lnb, range.pol, tone).map_err(err)?;
        let (saved, agc1cn) = match self.sweep_begin() {
            Ok(v) => v,
            Err(e) => {
                let _ = self.q.set_lnb_power(None);
                return Err(e);
            }
        };
        self.w(I2CRPT, RPT_CLOSED).map_err(err)?;
        let mut regs = saved;
        let r = match mode {
            BlindMode::Device => self.scan_device(lnb, range, &mut regs, event),
            BlindMode::Frequencies => {
                self.w(I2CRPT, (RPT_CLOSED & !0x86) | 0x80).map_err(err)?;
                self.scan_frequencies(lnb, range, &mut regs, event)
            }
        };
        let _ = self.w(DMDISTATE, 0x5C);
        self.sweep_end(saved, agc1cn);
        r
    }

    fn tune(&mut self, lnb: &Lnb, carrier: &Carrier) -> Result<SignalInfo, String> {
        self.tuned = None;
        let t = lnb.tune(carrier.freq_khz);
        if !lnb.reachable(carrier.freq_khz) {
            return Err(format!(
                "{:.3} MHz is outside the tuner IF range with this LNB.",
                carrier.freq_mhz()
            ));
        }
        self.set_lnb(lnb, carrier.pol, t.tone_22k).map_err(err)?;
        let (saved, _) = self.sweep_begin()?;
        let mut regs = saved;
        let sr = f64::from(carrier.symbol_rate);
        let cutoff = ((carrier.width_hz() / 2e6).ceil() as u32 + 3).clamp(5, WIDE_CUTOFF_MHZ);
        self.tune_if(&mut regs, t.if_khz, cutoff).map_err(err)?;
        let span = ((sr / 1000.0 * 0.4) as i32).clamp(1_000, 5_000);
        let lock = self
            .search(sr, sr * 0.95, sr * 1.05, -span, span)
            .map_err(err)?
            .filter(|l| l.valid);
        if lock.is_none() {
            return Err(format!("No lock on {}", carrier.short_name()));
        }
        self.tuned = Some(carrier.clone());
        self.signal()
    }

    fn signal(&mut self) -> Result<SignalInfo, String> {
        let Some(c) = self.tuned.clone() else {
            return Ok(SignalInfo::default());
        };
        let dstatus = self.r(DSTATUS).map_err(err)?;
        let dvbs = self.r(DMDSTATE).map_err(err)? & 0x20 != 0;
        let stream = if dvbs {
            self.r(VSTATUSVIT).map_err(err)? & 0x08 != 0
        } else {
            self.r(PDELSTATUS1).map_err(err)? & 0x02 != 0
        };
        let locked = dstatus & 0x08 != 0 && stream;
        let mut noise = 0.0;
        for _ in 0..4 {
            let mut b = [0u8; 6];
            self.q.read_regs(D, NNOSDATAT, &mut b).map_err(err)?;
            let (hi, lo) = if dvbs { (b[0], b[1]) } else { (b[4], b[5]) };
            noise += f64::from(u16::from_be_bytes([hi, lo]));
        }
        let snr = snr_db(noise / 4.0);
        let dbm = rf_dbm(u16::from_be_bytes(self.r16(0xF20E).map_err(err)?));
        // The MODCOD of the current frame (ACM changes it), else the scan's.
        // On DVB-S2, sample it: each read is one I2C transfer (about 12 ms),
        // so 16 reads give about 30 samples a second with a 480 ms poll.
        let mut m = self.r(DMDMODCOD).map_err(err)?;
        let mut modcod_samples = [0u16; 32];
        if !dvbs && locked {
            for _ in 0..16 {
                m = self.r(DMDMODCOD).map_err(err)?;
                modcod_samples[usize::from((m >> 2) & 0x1F)] += 1;
            }
        }
        let modcod = (!dvbs && locked)
            .then_some((m >> 2) & 0x1F)
            .filter(|&x| x > 0);
        // MATYPE-1 and the ISI (MATYPE-2) of the current BBHEADER: 8 samples
        // of the ISI for the stream count.
        let mut matype = None;
        let mut isis = [0u64; 4];
        if !dvbs && locked {
            for _ in 0..8 {
                let ma = self.r16(MATSTR).map_err(err)?;
                matype = Some(ma[0]);
                if ma[0] & 0x20 == 0 {
                    isis[usize::from(ma[1] / 64)] |= 1 << (ma[1] % 64);
                }
            }
        }
        let (modulation, fec, pilots, short) = if dvbs {
            (
                Modulation::Qpsk,
                dvbs_fec(self.r(VITCURPUN).map_err(err)?),
                false,
                false,
            )
        } else {
            match dvbs2::modcod((m >> 2) & 0x1F) {
                Some((md, f)) => (md, Some(f), m & 1 != 0, m & 2 != 0),
                None => (
                    c.modulation,
                    c.fec,
                    c.pilots.unwrap_or(true),
                    c.short_frames,
                ),
            }
        };
        let threshold = fec.and_then(|f| dvbs2::esn0_threshold_db(dvbs, modulation, f));
        let margin = if locked {
            threshold.map_or(0.0, |t| snr - t)
        } else {
            -1.0
        };
        let sr = f64::from(c.symbol_rate);
        let ts_bitrate = match fec {
            Some(f) if dvbs => dvbs2::dvbs_bitrate(sr, f),
            Some(f) => dvbs2::useful_bitrate(sr, modulation, f, pilots, short).unwrap_or(0.0),
            None => 0.0,
        };
        Ok(SignalInfo {
            present: dstatus & 0x80 != 0 || dbm > -65.0,
            locked,
            rf_level_dbm: dbm,
            snr_db: snr,
            margin_db: margin,
            // -75 dBm = 0 %, -25 dBm = 100 %.
            level_pct: ((dbm + 75.0) * 2.0).clamp(0.0, 100.0) as u8,
            // A 10 dB margin = 100 %.
            quality_pct: if locked {
                (margin * 10.0).clamp(0.0, 100.0) as u8
            } else {
                0
            },
            pre_ber: 0.0,
            ber: 0.0,
            ts_bitrate: if locked { ts_bitrate } else { 0.0 },
            modcod,
            modcod_samples,
            matype,
            short_frames: (!dvbs && locked).then_some(m & 2 != 0),
            pilots: (!dvbs && locked).then_some(m & 1 != 0),
            isis,
        })
    }

    fn iq_symbols(&mut self, n: usize, point: u8) -> Result<Vec<(i8, i8)>, String> {
        if self.tuned.is_none() {
            return Err("no carrier is tuned".into());
        }
        if self.iq_point != Some(point) {
            // IQCONST: CONSTEL_SELECT (bits 6:5) = 0, IQSYMB_SEL (bits 4:0) = point.
            self.w(IQCONST, point & 0x1F).map_err(err)?;
            self.iq_point = Some(point);
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            // ISYMB and QSYMB in one read: one symbol for each I2C call.
            let b = self.r16(ISYMB).map_err(err)?;
            out.push((b[0] as i8, b[1] as i8));
        }
        Ok(out)
    }

    /// PDELCTRL1 `FILTER_EN` with `ISIENTRY` and `ISIBITENA` = 0xFF: only
    /// frames of this ISI pass to the output.
    /// The 5927's code search. A code changes only the data, not the PL
    /// header, so the demod lock stays while the codes change: no new
    /// acquisition for each code. On 12406.9 V a right code gave the stream
    /// lock in about 50 ms, a wrong code lost it after about 420 ms
    /// (`pls_probe`, 2026-12-14). So a hit is checked again for 600 ms:
    /// a late lock from the code before must not count.
    fn pls_search(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        min_sr: u32,
        codes: &mut dyn Iterator<Item = u32>,
        tried: &mut dyn FnMut(u32) -> bool,
    ) -> Result<Option<(Carrier, dbs_core::PlScrambling)>, String> {
        use dbs_core::PlScrambling::Gold;
        self.tuned = None;
        let mid = range.start_khz / 2 + range.stop_khz / 2;
        if !lnb.reachable(mid) {
            return Err(format!(
                "{:.3} MHz is outside the tuner IF range with this LNB.",
                f64::from(mid) / 1000.0
            ));
        }
        let t = lnb.tune(mid);
        self.set_lnb(lnb, range.pol, t.tone_22k).map_err(err)?;
        let (saved, _) = self.sweep_begin()?;
        let mut regs = saved;
        self.tune_if(&mut regs, t.if_khz, WIDE_CUTOFF_MHZ)
            .map_err(err)?;
        let span = (((range.stop_khz - range.start_khz) / 2) as i32).clamp(1_000, WINDOW_KHZ);
        let sr_min = f64::from(min_sr).max(1e6);
        let acquire = |me: &Self| {
            me.search(
                20e6,
                sr_min,
                2.0 * f64::from(span) * 1000.0 + 2e6,
                -span,
                span,
            )
        };
        let Some(mut lock) = acquire(self).map_err(err)? else {
            return Ok(None);
        };
        if self.r(DMDSTATE).map_err(err)? & 0x20 != 0 {
            // DVB-S has no PL scrambling.
            return Ok(None);
        }
        let stream = |me: &Self| me.r(PDELSTATUS1).map(|v| v & 0x02 != 0).map_err(err);
        // Four normal QPSK frames, at least 60 ms (the I2C reads).
        let wait =
            Duration::from_millis(((4.0 * 33_282.0 / lock.sr * 1000.0) as u64).clamp(60, 2_000));
        let mut found = None;
        let mut prev: Option<u32> = None;
        for (n, code) in codes.enumerate() {
            if !tried(code) {
                return Ok(None);
            }
            self.set_pls(Some(Gold(code)))?;
            let t0 = Instant::now();
            let hit = loop {
                if stream(self)? {
                    break true;
                }
                if t0.elapsed() > wait {
                    break false;
                }
            };
            if hit {
                for c in [Some(code), prev].into_iter().flatten() {
                    self.set_pls(Some(Gold(c)))?;
                    thread::sleep(Duration::from_millis(600) + wait);
                    if stream(self)? {
                        found = Some(c);
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            prev = Some(code);
            // Check the demod lock now and then; lock again if it went.
            if n % 50 == 49 && self.r(DSTATUS).map_err(err)? & 0x08 == 0 {
                match acquire(self).map_err(err)? {
                    Some(l) => lock = l,
                    None => return Ok(None),
                }
            }
        }
        let Some(code) = found else {
            return Ok(None);
        };
        lock.valid = true;
        let c = self.describe(lnb, range, t.if_khz, lock).map_err(err)?;
        self.tuned = Some(c.clone());
        Ok(Some((c, Gold(code))))
    }

    /// PLROOT2 (mode in bits 3:2: 0 root, 1 Gold; code bits 17:16),
    /// PLROOT1 and PLROOT0. The demod keeps them over tunes and scans.
    fn set_pls(&mut self, pls: Option<dbs_core::PlScrambling>) -> Result<(), String> {
        let (mode, code) = match pls {
            None => (0u32, 1u32),
            Some(dbs_core::PlScrambling::Root(c)) => (0, c),
            Some(dbs_core::PlScrambling::Gold(c)) => (1, c),
        };
        if code >= 1 << 18 {
            return Err(format!("PL scrambling code {code} is over 18 bits"));
        }
        self.w(0xF2AC, ((mode << 2) | (code >> 16)) as u8)
            .map_err(err)?;
        self.w(0xF2AD, (code >> 8) as u8).map_err(err)?;
        self.w(0xF2AE, code as u8).map_err(err)
    }

    fn set_isi(&mut self, isi: Option<u8>) -> Result<(), String> {
        match isi {
            Some(i) => {
                self.w(0xF35E, i).map_err(err)?;
                self.w(0xF35F, 0xFF).map_err(err)?;
                self.w(0xF350, 0x20).map_err(err)
            }
            None => self.w(0xF350, 0x00).map_err(err),
        }
    }

    fn open_ts(&mut self) -> Result<Box<dyn dbs_core::TsReader>, String> {
        if self.tuned.is_none() {
            return Err("no carrier is tuned".into());
        }
        let key = self.key.clone();
        let find = |cat| {
            ks::interfaces(&cat)
                .into_iter()
                .find(|p| p.to_ascii_lowercase().contains(&key))
                .ok_or_else(|| format!("no {key} filter"))
        };
        let tuner = KsFilter::open(&find(ks::KSCATEGORY_BDA_NETWORK_TUNER)?).map_err(err)?;
        let recv = KsFilter::open(&find(ks::KSCATEGORY_BDA_RECEIVER_COMPONENT)?).map_err(err)?;
        let generic = self.r(MATSTR1).map_err(err)? >> 6 != 3;
        // The driver turns the LNB off when these pins stop: the next tune
        // must wait for the supply to come back.
        self.lnb_state = None;
        for &(reg, v) in if generic { RAW_OUT } else { TS_OUT } {
            self.w(reg, v).map_err(err)?;
        }
        let st = self.r(TSSTATEM).map_err(err)?;
        let want = if generic { st | 0x01 } else { st & !0x01 };
        if want != st {
            self.w(TSSTATEM, want).map_err(err)?;
        }
        let pin = crate::tspin::TsPin::open(tuner, recv).map_err(|e| format!("TS pins: {e}"))?;
        Ok(Box::new(crate::tspin::Stream { pin, generic }))
    }

    fn rf_scan(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        step_khz: u32,
        point: &mut dyn FnMut(RfPoint) -> bool,
    ) -> Result<(), String> {
        let steps = rf_steps(lnb, range, step_khz);
        if steps.is_empty() {
            return Err(format!(
                "No part of {}-{} MHz is inside the tuner IF range with this LNB.",
                range.start_khz / 1000,
                range.stop_khz / 1000
            ));
        }
        self.tuned = None;
        let mut tone = steps[0].2;
        self.set_lnb(lnb, range.pol, tone).map_err(err)?;
        let (saved, agc1cn) = match self.sweep_begin() {
            Ok(v) => v,
            Err(e) => {
                let _ = self.q.set_lnb_power(None);
                return Err(e);
            }
        };
        let mut regs = saved;
        let mut result = Ok(());
        for (rf_khz, if_khz, t) in steps {
            if t != tone {
                tone = t;
                if let Err(e) = self.q.set_22k(tone) {
                    result = Err(err(e));
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            match self.level_at(&mut regs, if_khz) {
                Ok(level) => {
                    if !point(RfPoint { rf_khz, level }) {
                        break;
                    }
                }
                Err(e) => {
                    result = Err(err(e));
                    break;
                }
            }
        }
        self.sweep_end(saved, agc1cn);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::level;

    #[test]
    fn level_rises_with_power_and_goes_below_zero_under_the_agc_range() {
        assert!(level(34_000, 140) > level(28_000, 140));
        assert!(level(1_000, 140) > 0.0);
        assert!(level(0, 120) < 0.0);
        assert!(level(0, 90) < level(0, 120));
    }
}

#[cfg(test)]
mod device_tests {
    #[test]
    fn device_key_of_paths() {
        let p = r"\\?\usb#vid_734c&pid_5927#8&1fb63bb6&0&12#{71985f48}\{b45b}";
        assert_eq!(super::device_key(p), "vid_734c&pid_5927");
        assert_eq!(
            super::device_key(r"\\?\USB#VID_734C&PID_5928#x"),
            "vid_734c&pid_5928"
        );
        assert!(!super::known("vid_734c&pid_5929"));
        assert!(!super::known("vid_734c&pid_5928"));
    }
}

/// Set the LNB supply, the DiSEqC switch and the 22 kHz tone (see
/// `Tbs5927::set_lnb`). The TBSACCESS calls work for each TBS box.
pub(crate) fn set_lnb(
    q: &Qbox,
    lnb_state: &mut Option<(Pol, bool, dbs_core::Diseqc)>,
    lnb: &Lnb,
    pol: Pol,
    tone: bool,
) -> io::Result<()> {
    let state = (pol, tone, lnb.diseqc);
    let changed = *lnb_state != Some(state);
    lnb_for(q, pol)?;
    if changed && lnb.diseqc != dbs_core::Diseqc::None {
        let gap = || thread::sleep(Duration::from_millis(20));
        q.set_22k(false)?;
        // A switch that was without power needs time to start.
        thread::sleep(Duration::from_millis(if lnb_state.is_none() {
            300
        } else {
            20
        }));
        let horizontal = matches!(pol, Pol::H | Pol::L);
        if let Some(m) = lnb.diseqc.message(horizontal, tone) {
            q.diseqc(&m)?;
            gap();
            // A second copy for cascaded switches and slow receivers.
            q.diseqc(&m)?;
            gap();
        }
        if let dbs_core::Diseqc::ToneBurst(b) = lnb.diseqc {
            q.tone_burst(b)?;
            gap();
        }
    }
    q.set_22k(tone)?;
    if changed {
        *lnb_state = Some(state);
        thread::sleep(Duration::from_millis(300));
    }
    Ok(())
}

fn lnb_for(q: &Qbox, pol: Pol) -> io::Result<()> {
    // V and R take 13 V, H and L take 18 V.
    let volts = if matches!(pol, Pol::V | Pol::R) {
        13
    } else {
        18
    };
    q.set_lnb_power(Some(volts))
}

// made by CasualArclamp
//! Availink AVL62x1 (AVL6261A in the TBS 5927SE) demodulator and its
//! tuners, over any I2C bus.
//!
//! Facts (register addresses, command codes, enum values, the blind-scan
//! flow) come from Availink's own GPL-2.0-or-later SDK
//! (github.com/availink/dvb-frontends-availink, AVL62x1 SDK 3.8.6), and the
//! tuner facts from the GPL-2.0-or-later drivers in
//! github.com/edision-open/dvb-frontends-avl62x1 (Airoha AV201x, Luis Alves)
//! and github.com/Duoslow/usb-dvbs2-driver (RDA5815M). DecBlindScan is
//! GPL-3.0-or-later, so this port is allowed. See `docs/DESIGN.md`.
//!
//! The demod runs Availink firmware. The TBS driver loads it when the box
//! starts; this code never loads firmware. It only sends commands to the
//! running firmware and reads its status words.

use std::io;
use std::thread;
use std::time::Duration;

use dbs_core::{Fec, Modulation, Standard, dvbs2};

/// An I2C bus. Addresses are 8-bit (7-bit address shifted left by one).
pub trait I2c {
    fn write(&self, addr: u8, data: &[u8]) -> io::Result<()>;
    fn write_read(&self, addr: u8, w: &[u8], r: &mut [u8]) -> io::Result<()>;
}

/// The AVL62x1 at 7-bit address 0x14 (`avl62x1_sa_0`) or 0x15.
pub const DEMOD_ADDRS: [u8; 2] = [0x14 << 1, 0x15 << 1];
/// The value at [`CHIP_ID_ADDR`] (`AVL62X1_CHIP_ID`).
pub const CHIP_ID: u32 = 0x6261_5CA8;
pub const CHIP_ID_ADDR: u32 = 0x0004_0000;

// Status and config blocks of the firmware.
const DEMOD_CFG: u32 = 0x0000_0200;
const DEMOD_STAT: u32 = 0x0000_00A4;
const S2X_CFG: u32 = 0x0000_0800;
const S2X_STAT: u32 = 0x0000_0400;
const SP_CFG: u32 = 0x00A0_0200;
const SP_S2X_CFG: u32 = 0x00A0_0600;
const SP_S2X_STAT: u32 = 0x00A0_0400;

pub const SRST: u32 = 0x0011_0840;
pub const READY_WORD: u32 = 0x0000_00A0;
pub const READY: u32 = 0x5AA5_7FF7;

pub const COMMAND: u32 = DEMOD_CFG;
pub const SP_COMMAND: u32 = SP_CFG;
const PATCH_VER: u32 = DEMOD_STAT + 0x04;
const RFAGC_GAIN: u32 = DEMOD_STAT + 0x44;

const NOM_SYMBOL_RATE: u32 = S2X_CFG + 0x04;
const SAMPLE_RATE: u32 = S2X_CFG + 0x08;
const NOM_CARRIER_FREQ: u32 = S2X_CFG + 0x30;
const BLIND_SR_ENABLE: u32 = S2X_CFG + 0x51;
const BLIND_CFO_ENABLE: u32 = S2X_CFG + 0x52;
const SEARCH_RANGE_PCT: u32 = S2X_CFG + 0x55;
const BW_TO_RSAMP: u32 = S2X_CFG + 0x56;
const BS_MIN_SR_KHZ: u32 = S2X_CFG + 0x5A;
const PL_SCRAM_KEY: u32 = S2X_CFG + 0x5C;
const BS_CENTER_HZ: u32 = S2X_CFG + 0x60;

const SP_LOCK: u32 = S2X_STAT + 0x08;
const FEC_LOCK: u32 = S2X_STAT + 0x0A;
const DVBS_CODE_RATE: u32 = S2X_STAT + 0x0C;
const CCM_PLS_MODE: u32 = S2X_STAT + 0x0D;
const CCM1_ACM0: u32 = S2X_STAT + 0x0E;
const SIGNAL_TYPE: u32 = S2X_STAT + 0x0F;
const SNR_X100: u32 = S2X_STAT + 0x12;
const SYMBOL_RATE: u32 = S2X_STAT + 0x1C;
const SPECTRUM_INV: u32 = S2X_STAT + 0x28;
const ALPHA: u32 = S2X_STAT + 0x38;
/// Pilots, FEC length, modulation and code rate: four bytes in a row.
const S2_PILOT: u32 = S2X_STAT + 0x48;
const BS_CONFIRMED: u32 = S2X_STAT + 0x4D;
const BS_CANDIDATES: u32 = S2X_STAT + 0x4F;
const BS_PAIR_INDEX: u32 = S2X_STAT + 0x51;
const ACTIVE_MODE: u32 = S2X_STAT + 0x52;
const CARRIER_FREQ: u32 = S2X_STAT + 0x5C;
const CARRIER_FREQ_ERR: u32 = S2X_STAT + 0x60;
const BS_NEXT_START: u32 = S2X_STAT + 0x64;
const BS_CARRIER_LIST: u32 = S2X_STAT + 0x68;

const SP_RAW_T2MI: u32 = SP_S2X_CFG + 0x04;
const SP_STREAM_TYPE: u32 = SP_S2X_CFG + 0x05;
const SP_PLP_ID: u32 = SP_S2X_CFG + 0x06;
const SP_WANTED_ISI: u32 = SP_S2X_CFG + 0x0A;
const SP_T2MI_AUTO: u32 = SP_S2X_CFG + 0x14;
const SP_T2MI_PID: u32 = SP_S2X_CFG + 0x1A;
const SP_NUM_STREAMS: u32 = SP_S2X_STAT + 0x52;
const SP_STREAM_LIST: u32 = SP_S2X_STAT + 0x54;
const SP_SIS_MIS: u32 = SP_S2X_STAT + 0x58;

/// `psc_tuner_i2c__tuner_hw_i2c_bit_rpt_cntrl`: 7 opens the tuner bus, 6 closes it.
pub const TUNER_REPEATER: u32 = 0x0011_801C;

/// `AVL62X1_SAT_CARRIER`: one blind-scan result.
const CARRIER_SIZE: u32 = 0x14;
/// `AVL62X1_DVB_STREAM`: one stream of a multistream carrier.
const STREAM_SIZE: u32 = 0x04;

pub const CMD_IDLE: u8 = 0;
pub const CMD_ACQUIRE: u8 = 2;
pub const CMD_HALT: u8 = 3;
pub const CMD_BLIND_SCAN: u8 = 9;
pub const SP_CMD_HALT: u8 = 3;
pub const SP_CMD_ACQUIRE: u8 = 2;

/// Stream types (`avl62x1_dvb_stream_type`).
const STREAM_TRANSPORT: u8 = 3;
const STREAM_UNDETERMINED: u8 = 255;
/// `AVL62X1_PL_SCRAM_AUTO`: the firmware finds the PL scrambling code.
const PL_SCRAM_AUTO: u32 = 0x80_0000;
/// The SDK moves the tuner off a carrier below 15 Msps (`IF_SHIFT_MAX_SR_HZ`)
/// so that it is not on the DC point.
const IF_SHIFT_MAX_SR: u32 = 15_000_000;

/// The QBOX I2C call takes 34 bytes at most: 3 address bytes and 28 data
/// bytes keep each write under it (even, as the SDK wants).
const WRITE_CHUNK: usize = 28;
const READ_CHUNK: usize = 32;

/// Modulation from `avl62x1_modulation_mode`.
pub fn modulation(v: u8) -> Option<Modulation> {
    Some(match v {
        2 => Modulation::Qpsk,
        3 => Modulation::Psk8,
        4 => Modulation::Apsk16,
        5 => Modulation::Apsk32,
        _ => return None,
    })
}

/// DVB-S code rate from `avl62x1_dvbs_code_rate`.
pub fn dvbs_fec(v: u8) -> Option<Fec> {
    Some(match v {
        0 => Fec::R1_2,
        1 => Fec::R2_3,
        2 => Fec::R3_4,
        3 => Fec::R5_6,
        4 => Fec::R7_8,
        _ => return None,
    })
}

/// DVB-S2 code rate from `avl62x1_dvbs2_code_rate` (the S2X rates are None).
pub fn dvbs2_fec(v: u8) -> Option<Fec> {
    Some(match v {
        0 => Fec::R1_4,
        1 => Fec::R1_3,
        2 => Fec::R2_5,
        3 => Fec::R1_2,
        4 => Fec::R3_5,
        5 => Fec::R2_3,
        6 => Fec::R3_4,
        7 => Fec::R4_5,
        8 => Fec::R5_6,
        9 => Fec::R8_9,
        10 => Fec::R9_10,
        _ => return None,
    })
}

/// The DVB-S2 MODCOD (1-28) of a modulation and code rate.
pub fn modcod_of(m: Modulation, f: Fec) -> Option<u8> {
    (1..=28).find(|&n| dvbs2::modcod(n) == Some((m, f)))
}

/// One carrier of a blind-scan step.
#[derive(Debug, Clone, PartialEq)]
pub struct BsCarrier {
    /// Carrier offset from the tuner centre, Hz.
    pub offset_hz: i32,
    pub symbol_rate: u32,
    pub standard: Standard,
    pub modulation: Option<Modulation>,
    pub fec: Option<Fec>,
    pub pilots: bool,
    pub short_frames: bool,
    /// `PLS_ACM` 0 = ACM/VCM.
    pub acm: bool,
    pub snr_db: f32,
}

/// The progress of a blind-scan step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BsStatus {
    pub finished: bool,
    pub progress: u8,
    pub carriers: u8,
    pub next_start_hz: u32,
}

/// The status of a tuned carrier.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub locked: bool,
    pub fec_locked: bool,
    pub snr_db: f32,
    /// `rfagc_gain`: 25000 or less is a strong signal, 55000 or more weak.
    pub rfagc: u16,
    pub symbol_rate: u32,
    pub standard: Option<Standard>,
    pub modulation: Option<Modulation>,
    pub fec: Option<Fec>,
    pub pilots: bool,
    pub short_frames: bool,
    pub acm: bool,
    /// `avl62x1_rolloff`: 0 = 0.35, 1 = 0.25, 2 = 0.20 (smaller: S2X).
    pub roll_off: u8,
    pub inverted: bool,
    /// The carrier frequency that the firmware found, minus the nominal
    /// offset, Hz.
    pub cfo_hz: i32,
    /// Single stream (true), multistream (false), unknown (None).
    pub single_stream: Option<bool>,
}

/// The AVL62x1 at one I2C address.
pub struct Avl<I: I2c> {
    pub bus: I,
    pub addr: u8,
    /// The tuner offset that the last `lock` asked for, Hz (the SDK's
    /// `carrier_freq_offset_hz`).
    nominal_cfo: i32,
}

impl<I: I2c> Avl<I> {
    pub fn new(bus: I, addr: u8) -> Self {
        Self {
            bus,
            addr,
            nominal_cfo: 0,
        }
    }

    pub fn read(&self, at: u32, buf: &mut [u8]) -> io::Result<()> {
        for (i, part) in buf.chunks_mut(READ_CHUNK).enumerate() {
            let a = at + (i * READ_CHUNK) as u32;
            self.bus
                .write_read(self.addr, &a.to_be_bytes()[1..], part)?;
        }
        Ok(())
    }

    pub fn write(&self, at: u32, data: &[u8]) -> io::Result<()> {
        for (i, part) in data.chunks(WRITE_CHUNK).enumerate() {
            let a = at + (i * WRITE_CHUNK) as u32;
            let mut w = a.to_be_bytes()[1..].to_vec();
            w.extend_from_slice(part);
            self.bus.write(self.addr, &w)?;
        }
        Ok(())
    }

    pub fn r8(&self, at: u32) -> io::Result<u8> {
        let mut b = [0u8];
        self.read(at, &mut b)?;
        Ok(b[0])
    }

    pub fn r16(&self, at: u32) -> io::Result<u16> {
        let mut b = [0u8; 2];
        self.read(at, &mut b)?;
        Ok(u16::from_be_bytes(b))
    }

    pub fn r32(&self, at: u32) -> io::Result<u32> {
        let mut b = [0u8; 4];
        self.read(at, &mut b)?;
        Ok(u32::from_be_bytes(b))
    }

    pub fn w8(&self, at: u32, v: u8) -> io::Result<()> {
        self.write(at, &[v])
    }

    pub fn w16(&self, at: u32, v: u16) -> io::Result<()> {
        self.write(at, &v.to_be_bytes())
    }

    pub fn w32(&self, at: u32, v: u32) -> io::Result<()> {
        self.write(at, &v.to_be_bytes())
    }

    pub fn chip_id(&self) -> io::Result<u32> {
        self.r32(CHIP_ID_ADDR)
    }

    /// The firmware runs: no soft reset and the ready word is set.
    pub fn ready(&self) -> io::Result<bool> {
        Ok(self.r32(SRST)? != 1 && self.r32(READY_WORD)? == READY)
    }

    /// The firmware patch version (for the log).
    pub fn patch_version(&self) -> io::Result<u32> {
        self.r32(PATCH_VER)
    }

    fn wait_idle(&self, reg: u32) -> io::Result<()> {
        // The SDK waits 50 times 10 ms.
        for _ in 0..=50 {
            if self.r16(reg)? == u16::from(CMD_IDLE) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "AVL62x1 firmware did not take the command",
        ))
    }

    /// Send a command to the demod firmware and wait until it takes it.
    pub fn command(&self, cmd: u8) -> io::Result<()> {
        self.wait_idle(COMMAND)?;
        self.w16(COMMAND, u16::from(cmd))?;
        self.wait_idle(COMMAND)
    }

    /// Send a command to the stream processor.
    pub fn sp_command(&self, cmd: u8) -> io::Result<()> {
        self.wait_idle(SP_COMMAND)?;
        self.w16(SP_COMMAND, u16::from(cmd))?;
        self.wait_idle(SP_COMMAND)
    }

    /// Open (true) or close the I2C repeater to the tuner. The SDK writes
    /// the latch three times.
    pub fn tuner_gate(&self, open: bool) -> io::Result<()> {
        for _ in 0..3 {
            self.w32(TUNER_REPEATER, if open { 7 } else { 6 })?;
        }
        Ok(())
    }

    /// Acquire a carrier (`avl62x1_lock_tp`). `cfo_hz` is the carrier offset
    /// from the tuner frequency. With `isi`, only that stream goes to the TS
    /// output; without, the firmware takes the first stream it finds.
    pub fn lock(&mut self, symbol_rate: u32, cfo_hz: i32, isi: Option<u8>) -> io::Result<()> {
        self.command(CMD_HALT)?;
        self.w8(BLIND_SR_ENABLE, 0)?;
        self.w8(BLIND_CFO_ENABLE, 1)?;
        self.w32(NOM_SYMBOL_RATE, symbol_rate)?;
        self.w32(NOM_CARRIER_FREQ, cfo_hz as u32)?;
        self.w32(PL_SCRAM_KEY, PL_SCRAM_AUTO)?;
        self.stream_select(isi)?;
        self.nominal_cfo = cfo_hz;
        self.command(CMD_ACQUIRE)
    }

    fn stream_select(&self, isi: Option<u8>) -> io::Result<()> {
        match isi {
            Some(i) => {
                self.w8(SP_STREAM_TYPE, STREAM_TRANSPORT)?;
                self.w8(SP_WANTED_ISI, i)?;
                self.w8(SP_PLP_ID, 0)?;
                self.w16(SP_T2MI_PID, 0x1000)?;
                self.w8(SP_T2MI_AUTO, 0)?;
            }
            None => {
                self.w8(SP_STREAM_TYPE, STREAM_UNDETERMINED)?;
                self.w8(SP_WANTED_ISI, 0)?;
            }
        }
        self.w8(SP_RAW_T2MI, 0)
    }

    /// Change the stream of a locked carrier (`avl62x1_switch_stream`).
    pub fn switch_stream(&self, isi: Option<u8>) -> io::Result<()> {
        if self.r8(FEC_LOCK)? == 0 {
            return Err(io::Error::other("the carrier is not locked"));
        }
        self.sp_command(SP_CMD_HALT)?;
        self.stream_select(isi)?;
        self.w8(SP_LOCK, 0)?;
        self.sp_command(SP_CMD_ACQUIRE)
    }

    /// The current DVB-S2 MODCOD (1-28), from one read of four bytes.
    pub fn modcod(&self) -> io::Result<Option<(u8, bool, bool)>> {
        let mut b = [0u8; 4];
        self.read(S2_PILOT, &mut b)?;
        let m = modulation(b[2]).zip(dvbs2_fec(b[3]));
        Ok(m.and_then(|(m, f)| modcod_of(m, f))
            .map(|n| (n, b[1] == 0, b[0] != 0)))
    }

    pub fn status(&self) -> io::Result<Status> {
        let locked = self.r8(SP_LOCK)? != 0;
        let fec_locked = self.r8(FEC_LOCK)? != 0;
        let snr = self.r16(SNR_X100)? as i16;
        let rfagc = self.r16(RFAGC_GAIN)?;
        let mut s = Status {
            locked,
            fec_locked,
            snr_db: f32::from(snr) / 100.0,
            rfagc,
            ..Status::default()
        };
        if !locked {
            return Ok(s);
        }
        let freq = self.r32(CARRIER_FREQ)? as i32;
        let err = self.r32(CARRIER_FREQ_ERR)? as i32;
        s.cfo_hz = freq.wrapping_add(err).wrapping_sub(self.nominal_cfo);
        s.symbol_rate = self.r32(SYMBOL_RATE)?;
        s.inverted = self.r8(SPECTRUM_INV)? == 1;
        match self.r8(SIGNAL_TYPE)? {
            0 => {
                s.standard = Some(Standard::DvbS);
                s.modulation = Some(Modulation::Qpsk);
                s.fec = dvbs_fec(self.r8(DVBS_CODE_RATE)?);
                s.roll_off = 0;
            }
            1 => {
                s.standard = Some(Standard::DvbS2);
                let mut b = [0u8; 4];
                self.read(S2_PILOT, &mut b)?;
                s.pilots = b[0] != 0;
                s.short_frames = b[1] == 0;
                s.modulation = modulation(b[2]);
                s.fec = dvbs2_fec(b[3]);
                s.acm = self.r8(CCM1_ACM0)? == 0;
                let _pls = self.r8(CCM_PLS_MODE)?;
                s.roll_off = self.r8(ALPHA)?;
                s.single_stream = match self.r8(SP_SIS_MIS)? {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                };
            }
            _ => {}
        }
        Ok(s)
    }

    /// The ISIs of a multistream carrier, from the stream processor's list.
    pub fn streams(&self) -> io::Result<Vec<u8>> {
        let n = self.r8(SP_NUM_STREAMS)?;
        let list = self.r32(SP_STREAM_LIST)?;
        let mut v = Vec::with_capacity(usize::from(n));
        for i in 0..u32::from(n) {
            v.push(self.r8(list + i * STREAM_SIZE + 3)?);
        }
        Ok(v)
    }

    /// Start one blind-scan step (`avl62x1_blindscan_start`): the firmware
    /// searches the band that the tuner gives, around `center_hz`.
    /// `lpf_hz` is the single-sided tuner filter.
    pub fn blindscan_start(
        &mut self,
        center_hz: u32,
        lpf_hz: u32,
        min_sr_khz: u16,
    ) -> io::Result<()> {
        let samp = self.r32(SAMPLE_RATE)?;
        let ratio = if samp == 0 {
            1u16 << 15
        } else {
            // The filter is single-sided; the ratio is double-sided.
            (((2 * u64::from(lpf_hz / 100_000)) << 15) / u64::from((samp / 100_000).max(1))) as u16
        };
        self.w32(NOM_CARRIER_FREQ, 0)?;
        self.w32(PL_SCRAM_KEY, PL_SCRAM_AUTO)?;
        self.w16(BW_TO_RSAMP, ratio)?;
        self.w8(SEARCH_RANGE_PCT, 90)?;
        self.w16(BS_MIN_SR_KHZ, min_sr_khz)?;
        self.w32(BS_CENTER_HZ, center_hz)?;
        self.nominal_cfo = 0;
        self.command(CMD_BLIND_SCAN)
    }

    pub fn blindscan_status(&self) -> io::Result<BsStatus> {
        let pair = self.r8(BS_PAIR_INDEX)?;
        let cand = self.r8(BS_CANDIDATES)?;
        let conf = self.r8(BS_CONFIRMED)?;
        let mode = self.r8(ACTIVE_MODE)?;
        Ok(BsStatus {
            // Idle, and the count is not the start value 255.
            finished: mode == 0 && conf != 255,
            progress: if cand == 0 {
                0
            } else {
                (100 * u32::from(pair) / u32::from(cand)).min(100) as u8
            },
            carriers: if conf == 255 { 0 } else { conf },
            next_start_hz: self.r32(BS_NEXT_START)?,
        })
    }

    /// The carriers of the finished step (`avl62x1_blindscan_get_carrier_list`).
    pub fn blindscan_carriers(&self, n: u8) -> io::Result<Vec<BsCarrier>> {
        let list = self.r32(BS_CARRIER_LIST)?;
        let mut v = Vec::new();
        for i in 0..u32::from(n) {
            let mut b = [0u8; CARRIER_SIZE as usize];
            self.read(list + i * CARRIER_SIZE, &mut b)?;
            let be32 = |o: usize| u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
            let standard = match b[8] {
                0 => Standard::DvbS,
                1 => Standard::DvbS2,
                _ => continue,
            };
            let s2 = standard == Standard::DvbS2;
            v.push(BsCarrier {
                offset_hz: be32(0) as i32,
                symbol_rate: be32(4),
                standard,
                modulation: if s2 {
                    modulation(b[0x10])
                } else {
                    Some(Modulation::Qpsk)
                },
                fec: if s2 {
                    dvbs2_fec(b[0x13])
                } else {
                    dvbs_fec(b[0x13])
                },
                pilots: s2 && b[0x11] != 0,
                short_frames: s2 && b[0x12] == 0,
                acm: s2 && b[0x0C] == 0,
                snr_db: f32::from(i16::from_be_bytes([b[0x0E], b[0x0F]])) / 100.0,
            });
        }
        Ok(v)
    }

    pub fn halt(&self) -> io::Result<()> {
        self.command(CMD_HALT)
    }
}

/// How to place the tuner for one carrier (the SDK's
/// `avl62x1_optimize_carrier`): below 15 Msps the tuner sits beside the
/// carrier, so the carrier is not on the DC point.
/// Returns (tuner IF kHz, single-sided filter Hz).
pub fn tuner_plan(if_khz: u32, symbol_rate: u32, tuner: Tuner) -> (u32, u32) {
    let step = tuner.step_hz();
    let mut bw = symbol_rate / 100 * 135 + 5_000_000 + step / 2;
    let mut tune = if_khz;
    if symbol_rate < IF_SHIFT_MAX_SR {
        tune = if_khz - bw / 2 / 1000;
        bw *= 2;
    }
    let lpf = (bw + tuner.lpf_step_hz() / 2).clamp(tuner.min_lpf_hz(), tuner.max_lpf_hz());
    (tune, lpf)
}

/// The tuner behind the AVL62x1 repeater.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tuner {
    /// RDA Microelectronics RDA5815M at 7-bit 0x0C.
    Rda5815m,
    /// Airoha AV2018 at 7-bit 0x62.
    Av2018,
}

pub const RDA5815M_ADDR: u8 = 0x0C << 1;
pub const AV2018_ADDR: u8 = 0x62 << 1;
/// AV201x reference crystal (27 MHz on the Availink reference designs).
const AV201X_XTAL_KHZ: u32 = 27_000;

impl Tuner {
    pub fn label(self) -> &'static str {
        match self {
            Tuner::Rda5815m => "RDA5815M",
            Tuner::Av2018 => "AV2018",
        }
    }

    fn step_hz(self) -> u32 {
        // Both tuners tune in 1 MHz steps in these drivers.
        1_000_000
    }

    fn lpf_step_hz(self) -> u32 {
        match self {
            Tuner::Rda5815m => 1_000_000,
            Tuner::Av2018 => 166_142,
        }
    }

    fn min_lpf_hz(self) -> u32 {
        match self {
            Tuner::Rda5815m => 4_000_000,
            Tuner::Av2018 => 9_300_000,
        }
    }

    pub fn max_lpf_hz(self) -> u32 {
        40_000_000
    }

    /// Find the tuner: the RDA5815M answers with its chip id in registers
    /// 0 and 1; the AV2018 has no id, so a read that the bus accepts is
    /// taken as an AV2018. The repeater must be open.
    pub fn detect<I: I2c>(bus: &I) -> Option<(Tuner, String)> {
        let mut id = [0u8; 2];
        if bus.write_read(RDA5815M_ADDR, &[0x00], &mut id).is_ok()
            && id != [0, 0]
            && id != [0xFF, 0xFF]
        {
            return Some((
                Tuner::Rda5815m,
                format!("RDA5815M (id {:02X}{:02X})", id[0], id[1]),
            ));
        }
        let mut b = [0u8; 1];
        if bus.write_read(AV2018_ADDR, &[0x0B], &mut b).is_ok() && b[0] != 0xFF {
            return Some((Tuner::Av2018, format!("AV2018 (status {:02X})", b[0])));
        }
        None
    }

    /// Tune to `if_khz` with a single-sided filter of `lpf_hz`. Returns the
    /// IF that the tuner really tunes (1 MHz steps). The repeater must be open.
    pub fn tune<I: I2c>(self, bus: &I, if_khz: u32, lpf_hz: u32) -> io::Result<u32> {
        let mhz = (if_khz + 500) / 1000;
        let lpf_mhz = lpf_hz.div_ceil(1_000_000).clamp(4, 40);
        match self {
            Tuner::Rda5815m => {
                // Frequency word: MHz x 2^21 / 27 MHz (the native driver
                // uses the constant 0x12F68).
                let word = mhz * 0x12F68;
                let wr = |r: u8, v: u8| bus.write(RDA5815M_ADDR, &[r, v]);
                wr(0x04, 0xC1)?;
                wr(0x2B, 0x95)?;
                for (i, b) in word.to_be_bytes().into_iter().enumerate() {
                    wr(0x07 + i as u8, b)?;
                }
                wr(0x0B, 0x40 | lpf_mhz as u8)?;
                wr(0x04, 0xC3)?;
                wr(0x2B, 0x97)?;
                thread::sleep(Duration::from_millis(5));
                Ok(mhz * 1000)
            }
            Tuner::Av2018 => {
                let f = mhz * 1000;
                let n = (f + AV201X_XTAL_KHZ / 2) / AV201X_XTAL_KHZ;
                let frac = ((mhz << 17) + 27 / 2) / 27;
                let buf = [
                    0x00,
                    n.min(0xFF) as u8,
                    (frac >> 9) as u8,
                    (frac >> 1) as u8,
                    (((frac << 7) & 0x80) | 0x54) as u8,
                ];
                bus.write(AV2018_ADDR, &buf)?;
                thread::sleep(Duration::from_millis(20));
                // Filter: 211 kHz steps (x 127 / 21100).
                let bw_khz = (lpf_mhz * 1000).clamp(4_000, 40_000);
                let bf = (bw_khz * 127 + 21_100 / 2) / 21_100;
                bus.write(AV2018_ADDR, &[0x05, bf as u8])?;
                // Fine-tune AGC on (FT_EN | FT_BLK), then start.
                bus.write(AV2018_ADDR, &[0x25, 0x06])?;
                bus.write(AV2018_ADDR, &[0x0C, 0x96])?;
                thread::sleep(Duration::from_millis(20));
                Ok(f)
            }
        }
    }
}

/// RF level estimate from `rfagc_gain`: the SDK maps 25000 to 100 % and
/// 55000 to 10 %. Here 25000 = -25 dBm and 55000 = -70 dBm, a straight line
/// (not measured on an SE).
pub fn rf_dbm(rfagc: u16) -> f32 {
    let g = f32::from(rfagc).clamp(25_000.0, 55_000.0);
    -25.0 - (g - 25_000.0) * 45.0 / 30_000.0
}

#[cfg(test)]
pub mod fake {
    //! A fake AVL62x1: memory, a command register that the "firmware"
    //! clears, and a blind scan that finds two carriers.
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    pub struct Fake {
        pub mem: RefCell<BTreeMap<u32, u8>>,
        pub tuner_writes: RefCell<Vec<(u8, Vec<u8>)>>,
        pub commands: RefCell<Vec<u8>>,
        pub demod: u8,
    }

    pub const LIST: u32 = 0x0002_0000;

    impl Fake {
        pub fn new() -> Self {
            let f = Fake {
                demod: DEMOD_ADDRS[0],
                ..Fake::default()
            };
            f.put32(CHIP_ID_ADDR, CHIP_ID);
            f.put32(READY_WORD, READY);
            f.put32(SAMPLE_RATE, 100_000_000);
            f.put32(BS_CARRIER_LIST, LIST);
            f
        }

        pub fn put(&self, at: u32, b: &[u8]) {
            let mut m = self.mem.borrow_mut();
            for (i, &v) in b.iter().enumerate() {
                m.insert(at + i as u32, v);
            }
        }

        pub fn put32(&self, at: u32, v: u32) {
            self.put(at, &v.to_be_bytes());
        }

        pub fn get(&self, at: u32, n: usize) -> Vec<u8> {
            let m = self.mem.borrow();
            (0..n as u32)
                .map(|i| *m.get(&(at + i)).unwrap_or(&0))
                .collect()
        }

        fn run(&self, cmd: u8) {
            self.commands.borrow_mut().push(cmd);
            match cmd {
                CMD_BLIND_SCAN => {
                    // Carrier 1: DVB-S2 8PSK 3/4, pilots, +5 MHz, 27.5 Msps, 12.3 dB.
                    let mut c = [0u8; CARRIER_SIZE as usize];
                    c[0..4].copy_from_slice(&5_000_000i32.to_be_bytes());
                    c[4..8].copy_from_slice(&27_500_000u32.to_be_bytes());
                    c[8] = 1;
                    c[0x0C] = 0x38;
                    c[0x0E..0x10].copy_from_slice(&1230i16.to_be_bytes());
                    c[0x10] = 3;
                    c[0x11] = 1;
                    c[0x12] = 1;
                    c[0x13] = 6;
                    self.put(LIST, &c);
                    // Carrier 2: DVB-S QPSK 7/8, -12 MHz, 7.5 Msps.
                    let mut c = [0u8; CARRIER_SIZE as usize];
                    c[0..4].copy_from_slice(&(-12_000_000i32).to_be_bytes());
                    c[4..8].copy_from_slice(&7_500_000u32.to_be_bytes());
                    c[8] = 0;
                    c[0x0E..0x10].copy_from_slice(&800i16.to_be_bytes());
                    c[0x13] = 4;
                    self.put(LIST + CARRIER_SIZE, &c);
                    self.put(BS_CONFIRMED, &[2]);
                    self.put(BS_CANDIDATES, &[4]);
                    self.put(BS_PAIR_INDEX, &[4]);
                    self.put(ACTIVE_MODE, &[0]);
                }
                CMD_ACQUIRE => {
                    self.put(SP_LOCK, &[1]);
                    self.put(FEC_LOCK, &[1]);
                    self.put(SIGNAL_TYPE, &[1]);
                    self.put(S2_PILOT, &[1, 1, 3, 6]);
                    self.put(CCM1_ACM0, &[1]);
                    self.put(SNR_X100, &1150i16.to_be_bytes());
                    self.put32(SYMBOL_RATE, 27_500_000);
                    // The firmware reports the nominal offset back.
                    let nom = self.get(NOM_CARRIER_FREQ, 4);
                    self.put(CARRIER_FREQ, &nom);
                    self.put32(CARRIER_FREQ_ERR, 2_000);
                }
                _ => {}
            }
            self.put(COMMAND, &[0, 0]);
        }
    }

    impl I2c for Fake {
        fn write(&self, addr: u8, data: &[u8]) -> io::Result<()> {
            if addr != self.demod {
                self.tuner_writes.borrow_mut().push((addr, data.to_vec()));
                return Ok(());
            }
            let at = u32::from_be_bytes([0, data[0], data[1], data[2]]);
            self.put(at, &data[3..]);
            if at == COMMAND && data.len() == 5 {
                self.run(data[4]);
            }
            if at == SP_COMMAND && data.len() == 5 {
                self.put(SP_COMMAND, &[0, 0]);
            }
            Ok(())
        }

        fn write_read(&self, addr: u8, w: &[u8], r: &mut [u8]) -> io::Result<()> {
            if addr == RDA5815M_ADDR {
                r.copy_from_slice(&[0x58, 0x16][..r.len()]);
                return Ok(());
            }
            if addr != self.demod {
                return Err(io::Error::other("no ack"));
            }
            let at = u32::from_be_bytes([0, w[0], w[1], w[2]]);
            r.copy_from_slice(&self.get(at, r.len()));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    #[test]
    fn framing_and_chip_id() {
        let a = Avl::new(Fake::new(), DEMOD_ADDRS[0]);
        assert_eq!(a.chip_id().unwrap(), CHIP_ID);
        assert!(a.ready().unwrap());
        // A long write is split, each part with its own address.
        let data: Vec<u8> = (0..60).collect();
        a.write(0x1000, &data).unwrap();
        assert_eq!(a.bus.get(0x1000, 60), data);
        let mut back = vec![0u8; 60];
        a.read(0x1000, &mut back).unwrap();
        assert_eq!(back, data);
    }

    #[test]
    fn blind_scan_step() {
        let mut a = Avl::new(Fake::new(), DEMOD_ADDRS[0]);
        a.blindscan_start(1_500_000_000, 34_000_000, 1000).unwrap();
        assert_eq!(a.bus.get(BS_CENTER_HZ, 4), 1_500_000_000u32.to_be_bytes());
        // 2 x 340 x 2^15 / 1000.
        assert_eq!(a.bus.get(BW_TO_RSAMP, 2), 22282u16.to_be_bytes());
        let s = a.blindscan_status().unwrap();
        assert!(s.finished);
        assert_eq!(s.carriers, 2);
        let c = a.blindscan_carriers(s.carriers).unwrap();
        assert_eq!(c[0].offset_hz, 5_000_000);
        assert_eq!(c[0].standard, Standard::DvbS2);
        assert_eq!(c[0].modulation, Some(Modulation::Psk8));
        assert_eq!(c[0].fec, Some(Fec::R3_4));
        assert!(c[0].pilots && !c[0].short_frames && !c[0].acm);
        assert_eq!(c[0].snr_db, 12.3);
        assert_eq!(c[1].offset_hz, -12_000_000);
        assert_eq!(c[1].standard, Standard::DvbS);
        assert_eq!(c[1].fec, Some(Fec::R7_8));
    }

    #[test]
    fn lock_and_status() {
        let mut a = Avl::new(Fake::new(), DEMOD_ADDRS[0]);
        a.lock(27_500_000, 3_000_000, Some(5)).unwrap();
        assert_eq!(*a.bus.commands.borrow(), vec![CMD_HALT, CMD_ACQUIRE]);
        assert_eq!(a.bus.get(SP_WANTED_ISI, 1), [5]);
        assert_eq!(a.bus.get(SP_STREAM_TYPE, 1), [STREAM_TRANSPORT]);
        let s = a.status().unwrap();
        assert!(s.locked);
        assert_eq!(s.snr_db, 11.5);
        assert_eq!(s.cfo_hz, 2_000);
        assert_eq!(s.modulation, Some(Modulation::Psk8));
        assert_eq!(s.fec, Some(Fec::R3_4));
        assert_eq!(a.modcod().unwrap(), Some((14, false, true)));
    }

    #[test]
    fn tuner_detect_and_tune() {
        let f = Fake::new();
        let (t, name) = Tuner::detect(&f).unwrap();
        assert_eq!(t, Tuner::Rda5815m);
        assert!(name.contains("5816"));
        assert_eq!(t.tune(&f, 1_234_400, 20_000_000).unwrap(), 1_234_000);
        let w = f.tuner_writes.borrow();
        let word = 1234u32 * 0x12F68;
        assert!(w.contains(&(RDA5815M_ADDR, vec![0x07, (word >> 24) as u8])));
        assert!(w.contains(&(RDA5815M_ADDR, vec![0x0B, 0x40 | 20])));
        drop(w);
        // AV2018: 1500 MHz = N 56 (1500/27 = 55.6).
        Tuner::Av2018.tune(&f, 1_500_000, 30_000_000).unwrap();
        let w = f.tuner_writes.borrow();
        let fnw = w
            .iter()
            .find(|(a, d)| *a == AV2018_ADDR && d[0] == 0)
            .unwrap();
        assert_eq!(fnw.1[1], 56);
    }

    #[test]
    fn plan_moves_tuner_off_narrow_carriers() {
        // 7.5 Msps: width 10.125 + 5 + 0.5 = 15.625 MHz; tuner 7.8 MHz below.
        let (t, lpf) = tuner_plan(1_400_000, 7_500_000, Tuner::Av2018);
        assert_eq!(t, 1_400_000 - 7_812);
        assert_eq!(lpf, 31_250_000 + 83_071);
        // 30 Msps: no shift.
        let (t, lpf) = tuner_plan(1_400_000, 30_000_000, Tuner::Rda5815m);
        assert_eq!(t, 1_400_000);
        assert_eq!(lpf, 40_000_000);
    }

    #[test]
    fn modcod_numbers() {
        assert_eq!(modcod_of(Modulation::Qpsk, Fec::R1_4), Some(1));
        assert_eq!(modcod_of(Modulation::Psk8, Fec::R3_5), Some(12));
        assert_eq!(modcod_of(Modulation::Apsk32, Fec::R9_10), Some(28));
        assert_eq!(rf_dbm(25_000), -25.0);
        assert_eq!(rf_dbm(55_000), -70.0);
    }
}

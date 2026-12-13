// made by CasualArclamp
//! The TBS 5927SE (USB\VID_734C&PID_5929) as a [`Frontend`]: Availink
//! AVL6261A demod and its tuner, through the same QBOX I2C property as the
//! 5927. The chip facts are in [`crate::avl62x1`] and `docs/DESIGN.md`.
//!
//! Not tested on a real 5927SE (2026-12-13): no SE was at hand. The I2C
//! address, the tuner type and the firmware state are found at open time,
//! and each guess is checked before a write.
//!
//! Do not use the box while EBSpro (or any other BDA program) has it open.

use std::io;
use std::thread;
use std::time::{Duration, Instant};

use dbs_core::{
    BlindMode, Carrier, Coding, Frontend, Lnb, Pol, RollOff, ScanEvent, ScanRange, SignalInfo,
    Standard, dvbs2,
};

use crate::avl62x1::{self, Avl, DEMOD_ADDRS, I2c, Status, Tuner};
use crate::ks::{self, KSPROPERTY_TYPE_GET, KSPROPERTY_TYPE_SET, KsFilter};
use crate::qbox::Qbox;
use crate::tbs5927::{PID_SE, Tbs5927, device_key, rf_of, same, set_lnb, tbs_tuners};

impl I2c for Qbox {
    fn write(&self, addr: u8, data: &[u8]) -> io::Result<()> {
        self.i2c_flags(addr, data, &mut [], KSPROPERTY_TYPE_SET)
    }

    fn write_read(&self, addr: u8, w: &[u8], r: &mut [u8]) -> io::Result<()> {
        self.i2c_flags(addr, w, r, KSPROPERTY_TYPE_GET)
    }
}

/// The blind-scan tuner filter (single-sided) and the tuner step. The
/// firmware searches 90 % of the filter on each side, so a 40 MHz step
/// leaves an overlap; `same` removes the double reports.
const BS_LPF_HZ: u32 = 34_000_000;
const BS_STEP_KHZ: u32 = 40_000;
/// The SDK default (`bs_min_sr`).
const BS_MIN_SR_KHZ: u16 = 1_000;
/// The Linux driver waits 50 x 100 ms for one step.
const BS_TIMEOUT: Duration = Duration::from_secs(5);
const LOCK_TIMEOUT: Duration = Duration::from_millis(2_500);

/// True when a 5927SE filter is present.
pub fn present() -> bool {
    tbs_tuners().iter().any(|p| device_key(p).ends_with(PID_SE))
}

pub struct Tbs5927Se {
    avl: Avl<Qbox>,
    key: String,
    tuner: Tuner,
    tuner_name: String,
    tuned: Option<Carrier>,
    lnb_state: Option<(Pol, bool, dbs_core::Diseqc)>,
}

fn err(e: io::Error) -> String {
    format!("TBS 5927SE: {e}")
}

impl Drop for Tbs5927Se {
    fn drop(&mut self) {
        if self.lnb_state.is_some() || self.tuned.is_some() {
            let _ = self.avl.halt();
            let _ = self.avl.bus.set_22k(false);
            let _ = self.avl.bus.set_lnb_power(None);
        }
    }
}

impl Tbs5927Se {
    /// Open the first 5927SE. Each step reads before it writes: the chip id
    /// at both possible addresses, then the firmware ready word, then the
    /// tuner id behind the repeater.
    pub fn open() -> io::Result<Self> {
        let path = tbs_tuners()
            .into_iter()
            .find(|p| device_key(p).ends_with(PID_SE))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no TBS 5927SE was found"))?;
        let key = device_key(&path);
        let mut found = None;
        for addr in DEMOD_ADDRS {
            let q = Qbox::open_path(&path)?;
            let avl = Avl::new(q, addr);
            if avl.chip_id().ok() == Some(avl62x1::CHIP_ID) {
                found = Some(avl);
                break;
            }
        }
        let avl = found.ok_or_else(|| {
            io::Error::other(
                "no AVL62x1 answered at I2C 0x14 or 0x15 (chip id 0x62615CA8 not read)",
            )
        })?;
        if !avl.ready()? {
            return Err(io::Error::other(
                "the AVL6261A firmware does not run: unplug the box, plug it in again, \
                 and let the TBS driver start it",
            ));
        }
        avl.tuner_gate(true)?;
        let tuner = Tuner::detect(&avl.bus);
        avl.tuner_gate(false)?;
        let (tuner, tuner_name) = tuner.ok_or_else(|| {
            io::Error::other("no RDA5815M or AV2018 tuner answered behind the AVL6261A")
        })?;
        Ok(Self {
            avl,
            key,
            tuner,
            tuner_name,
            tuned: None,
            lnb_state: None,
        })
    }

    /// The firmware patch version, the tuner and the I2C address (for the log).
    pub fn describe(&self) -> String {
        format!(
            "AVL6261A at I2C 0x{:02X}, firmware patch {:08X}, tuner {}",
            self.avl.addr >> 1,
            self.avl.patch_version().unwrap_or(0),
            self.tuner_name
        )
    }

    /// Tune the tuner through the repeater; returns the IF it really tunes.
    fn tune_tuner(&self, if_khz: u32, lpf_hz: u32) -> io::Result<u32> {
        self.avl.tuner_gate(true)?;
        let r = self.tuner.tune(&self.avl.bus, if_khz, lpf_hz);
        let c = self.avl.tuner_gate(false);
        let f = r?;
        c?;
        Ok(f)
    }

    fn carrier_of(
        &self,
        lnb: &Lnb,
        range: &ScanRange,
        if_khz: u32,
        c: &avl62x1::BsCarrier,
    ) -> Carrier {
        let s2 = c.standard == Standard::DvbS2;
        Carrier {
            freq_khz: rf_of(lnb, range, if_khz),
            pol: range.pol,
            symbol_rate: c.symbol_rate,
            standard: c.standard,
            modulation: c.modulation.unwrap_or(dbs_core::Modulation::Qpsk),
            fec: c.fec,
            inverted: lnb.tune(range.start_khz).inverted,
            roll_off: (!s2).then_some(RollOff::R35),
            pilots: s2.then_some(c.pilots),
            coding: if c.acm { Coding::Acm } else { Coding::Ccm },
            short_frames: c.short_frames,
            rf_level_dbm: -60.0,
            snr_db: c.snr_db,
            streams: 0,
            ber: 0.0,
            lock_ms: None,
        }
    }

    fn scan(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        if_lo: u32,
        if_hi: u32,
        event: &mut dyn FnMut(ScanEvent) -> bool,
    ) -> Result<(), String> {
        let mut found: Vec<Carrier> = Vec::new();
        let mut center = if_lo + BS_STEP_KHZ / 2;
        loop {
            if !event(ScanEvent::Progress {
                at_khz: rf_of(lnb, range, center.min(if_hi)),
            }) {
                break;
            }
            let actual = self.tune_tuner(center, BS_LPF_HZ).map_err(err)?;
            // The Linux driver lets the tuner settle for 250 ms.
            thread::sleep(Duration::from_millis(250));
            self.avl
                .blindscan_start(actual * 1000, BS_LPF_HZ, BS_MIN_SR_KHZ)
                .map_err(err)?;
            let t0 = Instant::now();
            let status = loop {
                thread::sleep(Duration::from_millis(100));
                let s = self.avl.blindscan_status().map_err(err)?;
                if s.finished || t0.elapsed() > BS_TIMEOUT {
                    break s;
                }
            };
            if !status.finished {
                let _ = self.avl.halt();
                event(ScanEvent::Log(format!(
                    "{} MHz IF: the step did not finish in 5 s",
                    actual / 1000
                )));
            } else {
                for c in self.avl.blindscan_carriers(status.carriers).map_err(err)? {
                    let if_khz = (i64::from(actual) + i64::from(c.offset_hz) / 1000) as u32;
                    if !(if_lo..=if_hi).contains(&if_khz) {
                        continue;
                    }
                    let car = self.carrier_of(lnb, range, if_khz, &c);
                    if found.iter().any(|f| same(f, &car)) {
                        continue;
                    }
                    found.push(car.clone());
                    if !event(ScanEvent::Found(car)) {
                        return Ok(());
                    }
                }
            }
            if center >= if_hi.saturating_sub(BS_STEP_KHZ / 2) {
                break;
            }
            center += BS_STEP_KHZ;
        }
        Ok(())
    }
}

impl Frontend for Tbs5927Se {
    fn name(&self) -> String {
        format!(
            "TBS 5927SE USB DVB-S2 Tuner (AVL6261A, {})",
            self.tuner.label()
        )
    }

    fn blind_scan(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        mode: BlindMode,
        event: &mut dyn FnMut(ScanEvent) -> bool,
    ) -> Result<(), String> {
        let Some((if_lo, if_hi, tone, _)) = Tbs5927::if_span(lnb, range) else {
            return Err(format!(
                "{}-{} MHz: the range is outside the tuner IF range, or it crosses the 22 kHz switch. \
                 Split it at {} MHz.",
                range.start_khz / 1000,
                range.stop_khz / 1000,
                lnb.switch_khz / 1000
            ));
        };
        if mode == BlindMode::Frequencies {
            event(ScanEvent::Log(
                "5927SE: the AVL6261A firmware does the search; both blind scan modes use it"
                    .into(),
            ));
        }
        event(ScanEvent::Log(format!("5927SE: {}", self.describe())));
        self.tuned = None;
        set_lnb(&self.avl.bus, &mut self.lnb_state, lnb, range.pol, tone).map_err(err)?;
        let r = self.scan(lnb, range, if_lo, if_hi, event);
        let _ = self.avl.halt();
        r
    }

    fn tune(&mut self, lnb: &Lnb, carrier: &Carrier) -> Result<SignalInfo, String> {
        self.tuned = None;
        if !lnb.reachable(carrier.freq_khz) {
            return Err(format!(
                "{:.3} MHz is outside the tuner IF range with this LNB.",
                carrier.freq_mhz()
            ));
        }
        let t = lnb.tune(carrier.freq_khz);
        set_lnb(
            &self.avl.bus,
            &mut self.lnb_state,
            lnb,
            carrier.pol,
            t.tone_22k,
        )
        .map_err(err)?;
        let (tune_if, lpf) = avl62x1::tuner_plan(t.if_khz, carrier.symbol_rate, self.tuner);
        let actual = self.tune_tuner(tune_if, lpf).map_err(err)?;
        let cfo_hz = (i64::from(t.if_khz) - i64::from(actual)) as i32 * 1000;
        self.avl
            .lock(carrier.symbol_rate, cfo_hz, None)
            .map_err(err)?;
        let t0 = Instant::now();
        loop {
            thread::sleep(Duration::from_millis(80));
            let s = self.avl.status().map_err(err)?;
            if s.locked && s.fec_locked {
                break;
            }
            if t0.elapsed() > LOCK_TIMEOUT {
                return Err(format!("No lock on {}", carrier.short_name()));
            }
        }
        let mut c = carrier.clone();
        c.lock_ms = Some(t0.elapsed().as_millis() as u32);
        self.tuned = Some(c);
        self.signal()
    }

    fn signal(&mut self) -> Result<SignalInfo, String> {
        let Some(c) = self.tuned.clone() else {
            return Ok(SignalInfo::default());
        };
        let s: Status = self.avl.status().map_err(err)?;
        let locked = s.locked && s.fec_locked;
        let dvbs = s.standard == Some(Standard::DvbS);
        let s2 = locked && s.standard == Some(Standard::DvbS2);
        // The MODCOD of the current frame, 16 samples (one I2C read each).
        let mut modcod_samples = [0u16; 32];
        let mut last = None;
        if s2 {
            for _ in 0..16 {
                if let Some(m) = self.avl.modcod().map_err(err)? {
                    modcod_samples[usize::from(m.0)] += 1;
                    last = Some(m);
                }
            }
        }
        let mut isis = [0u64; 4];
        if s2 && s.single_stream == Some(false) {
            for i in self.avl.streams().map_err(err)? {
                isis[usize::from(i / 64)] |= 1 << (i % 64);
            }
        }
        let modulation = s.modulation.unwrap_or(c.modulation);
        let fec = s.fec.or(c.fec);
        let threshold = fec.and_then(|f| dvbs2::esn0_threshold_db(dvbs, modulation, f));
        let margin = if locked {
            threshold.map_or(0.0, |t| s.snr_db - t)
        } else {
            -1.0
        };
        let sr = f64::from(if s.symbol_rate > 0 {
            s.symbol_rate
        } else {
            c.symbol_rate
        });
        let ts_bitrate = match fec {
            Some(f) if dvbs => dvbs2::dvbs_bitrate(sr, f),
            Some(f) => {
                dvbs2::useful_bitrate(sr, modulation, f, s.pilots, s.short_frames).unwrap_or(0.0)
            }
            None => 0.0,
        };
        let dbm = avl62x1::rf_dbm(s.rfagc);
        Ok(SignalInfo {
            present: s.locked || s.rfagc < 50_000,
            locked,
            rf_level_dbm: dbm,
            snr_db: s.snr_db,
            margin_db: margin,
            level_pct: ((dbm + 75.0) * 2.0).clamp(0.0, 100.0) as u8,
            quality_pct: if locked {
                (margin * 10.0).clamp(0.0, 100.0) as u8
            } else {
                0
            },
            pre_ber: 0.0,
            ber: 0.0,
            ts_bitrate: if locked { ts_bitrate } else { 0.0 },
            modcod: last.map(|m| m.0),
            modcod_samples,
            matype: None,
            short_frames: s2.then_some(s.short_frames),
            pilots: s2.then_some(s.pilots),
            isis,
        })
    }

    fn set_isi(&mut self, isi: Option<u8>) -> Result<(), String> {
        self.avl.switch_stream(isi).map_err(err)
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
        // As on the 5927, the driver may turn the LNB off when the pins stop.
        self.lnb_state = None;
        let pin = crate::tspin::TsPin::open(tuner, recv).map_err(|e| format!("TS pins: {e}"))?;
        // The firmware sends transport streams only (stream type 3);
        // generic streams are not set up on the SE.
        Ok(Box::new(crate::tspin::Stream {
            pin,
            generic: false,
        }))
    }
}

// made by CasualArclamp
//! A simulated receiver with a fixed, made-up sky. It lets the GUI and the
//! tests run with no hardware. The carriers are not from a real satellite.

use std::thread;
use std::time::Duration;

use crate::carrier::{Carrier, Coding, Fec, Modulation, Pol, RollOff, Standard};
use crate::frontend::{
    BlindMode, Frontend, RfPoint, ScanEvent, ScanRange, SignalInfo, TsReader, rf_steps,
};
use crate::lnb::Lnb;

pub struct SimFrontend {
    /// State of the noise generator for the I/Q symbols.
    seed: u64,
    sky: Vec<Carrier>,
    tuned: Option<Carrier>,
    /// Pause after each search step, so the GUI shows a scan in progress.
    step_delay: Duration,
    /// RF step of the search, kHz.
    step_khz: u32,
}

impl Default for SimFrontend {
    fn default() -> Self {
        Self::new(Duration::from_millis(20))
    }
}

#[allow(clippy::too_many_arguments)]
fn c(
    mhz: f64,
    pol: Pol,
    ksps: u32,
    standard: Standard,
    modulation: Modulation,
    fec: Fec,
    roll_off: Option<RollOff>,
    pilots: Option<bool>,
    coding: Coding,
    level: f32,
    snr: f32,
) -> Carrier {
    Carrier {
        freq_khz: (mhz * 1000.0).round() as u32,
        pol,
        symbol_rate: ksps * 1000,
        standard,
        modulation,
        fec: Some(fec),
        inverted: false,
        roll_off,
        pilots,
        coding,
        short_frames: false,
        rf_level_dbm: level,
        snr_db: snr,
        streams: 0,
        ber: 0.0,
        lock_ms: None,
    }
}

impl SimFrontend {
    pub fn new(step_delay: Duration) -> Self {
        use Coding::*;
        use Fec::*;
        use Modulation::*;
        use Pol::*;
        use Standard::*;
        let r20 = Some(RollOff::R20);
        let r35 = Some(RollOff::R35);
        let mut sky = vec![
            c(
                10_775.0,
                H,
                30_000,
                DvbS2,
                Psk8,
                R2_3,
                r20,
                Some(true),
                Ccm,
                -41.0,
                11.8,
            ),
            c(
                10_832.5, V, 22_000, DvbS, Qpsk, R5_6, r35, None, Ccm, -43.0, 10.4,
            ),
            c(
                11_012.0,
                H,
                3_600,
                DvbS2,
                Qpsk,
                R3_5,
                r20,
                Some(false),
                Ccm,
                -52.0,
                6.1,
            ),
            c(
                11_310.0,
                V,
                45_000,
                DvbS2,
                Apsk16,
                R3_4,
                Some(RollOff::R25),
                Some(true),
                Ccm,
                -38.0,
                15.9,
            ),
            c(
                12_281.7,
                V,
                49_085,
                DvbS2,
                Qpsk,
                R1_4,
                None,
                Some(true),
                Acm,
                -38.0,
                14.6,
            ),
            c(
                12_406.9,
                V,
                49_086,
                DvbS2,
                Qpsk,
                R1_4,
                None,
                Some(true),
                Acm,
                -39.0,
                15.0,
            ),
            c(
                12_509.6,
                V,
                7_499,
                DvbS2,
                Psk8,
                R3_4,
                r20,
                Some(true),
                Ccm,
                -45.0,
                12.2,
            ),
            c(
                12_518.6,
                V,
                7_499,
                DvbS2,
                Psk8,
                R3_4,
                r20,
                Some(false),
                Ccm,
                -45.0,
                12.3,
            ),
            c(
                12_527.6,
                V,
                7_499,
                DvbS2,
                Qpsk,
                R1_2,
                r20,
                Some(false),
                Ccm,
                -44.0,
                9.5,
            ),
            c(
                12_536.6,
                V,
                7_499,
                DvbS2,
                Qpsk,
                R1_2,
                r20,
                Some(false),
                Ccm,
                -44.0,
                12.2,
            ),
            c(
                12_554.6,
                V,
                7_499,
                DvbS2,
                Psk8,
                R3_4,
                r20,
                Some(true),
                Ccm,
                -47.0,
                12.1,
            ),
            c(
                12_602.0,
                H,
                1_200,
                DvbS2,
                Psk8,
                R2_3,
                r35,
                Some(true),
                Ccm,
                -55.0,
                8.7,
            ),
            c(
                12_719.9,
                V,
                49_086,
                DvbS2,
                Qpsk,
                R4_5,
                None,
                Some(true),
                Acm,
                -45.0,
                13.0,
            ),
        ];
        for (i, carrier) in sky.iter_mut().enumerate() {
            carrier.inverted = carrier.symbol_rate == 7_499_000;
            if carrier.coding == Acm {
                carrier.streams = 16;
            }
            carrier.lock_ms = Some(180 + 37 * i as u32);
        }
        Self {
            sky,
            tuned: None,
            seed: 0x9E37_79B9_7F4A_7C15,
            step_delay,
            step_khz: 2_000,
        }
    }

    /// The made-up sky, for tests.
    pub fn sky(&self) -> &[Carrier] {
        &self.sky
    }

    fn status_of(c: &Carrier) -> SignalInfo {
        SignalInfo {
            present: true,
            locked: true,
            rf_level_dbm: c.rf_level_dbm,
            snr_db: c.snr_db,
            margin_db: c.snr_db - 7.9,
            level_pct: (100.0 + (c.rf_level_dbm + 25.0) * 1.3).clamp(0.0, 100.0) as u8,
            quality_pct: 100,
            pre_ber: 1e-7,
            ber: 0.0,
            ts_bitrate: c.bit_rate().unwrap_or(0.0),
            ..Self::modcods(c)
        }
    }

    /// Made-up frame MODCOD samples: an ACM carrier spreads its frames over
    /// four MODCODs (QPSK 1/2, QPSK 2/3, 8PSK 2/3, 16APSK 3/4); a CCM
    /// carrier has none.
    fn modcods(c: &Carrier) -> SignalInfo {
        let mut s = SignalInfo::default();
        if c.coding != crate::Coding::Acm {
            // CCM: its one MODCOD in every frame.
            let m = (1..=28u8).find(|&m| {
                crate::dvbs2::modcod(m)
                    .is_some_and(|(md, f)| md == c.modulation && Some(f) == c.fec)
            });
            if let Some(m) = m {
                s.modcod_samples[usize::from(m)] = 16;
                s.modcod = Some(m);
            }
            return s;
        }
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let mut x = t.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        for _ in 0..16 {
            x ^= x >> 29;
            x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let m = match x % 10 {
                0 => 4,
                1..=3 => 6,
                4..=7 => 13,
                _ => 19,
            };
            s.modcod_samples[m] += 1;
            s.modcod = Some(m as u8);
        }
        s
    }
}

/// The simulator's transport stream: a TS file named by `DBS_SIM_TS`, read
/// in a loop at its carrier's rate (2 MB/s, about 16 Mbit/s).
struct FileTs {
    data: Vec<u8>,
    pos: usize,
    generic: bool,
}

impl TsReader for FileTs {
    fn read(&mut self, buf: &mut Vec<u8>) -> Result<usize, String> {
        const PIECE: usize = 188 * 512;
        thread::sleep(Duration::from_millis(47));
        buf.clear();
        let end = (self.pos + PIECE).min(self.data.len());
        buf.extend_from_slice(&self.data[self.pos..end]);
        self.pos = if end == self.data.len() { 0 } else { end };
        Ok(buf.len())
    }

    fn generic(&self) -> bool {
        self.generic
    }
}

impl Frontend for SimFrontend {
    fn name(&self) -> String {
        "Simulated tuner (no hardware)".into()
    }

    /// The simulated sky has no scrambled carriers: the nearest carrier in
    /// the range has the default code (Gold 0).
    fn pls_search(
        &mut self,
        _lnb: &Lnb,
        range: &ScanRange,
        min_sr: u32,
        codes: &mut dyn Iterator<Item = u32>,
        tried: &mut dyn FnMut(u32) -> bool,
    ) -> Result<Option<(Carrier, crate::PlScrambling)>, String> {
        let mid = range.start_khz / 2 + range.stop_khz / 2;
        let Some(c) = self
            .sky
            .iter()
            .filter(|c| c.pol == range.pol && c.symbol_rate >= min_sr)
            .filter(|c| (range.start_khz..=range.stop_khz).contains(&c.freq_khz))
            .min_by_key(|c| c.freq_khz.abs_diff(mid))
            .cloned()
        else {
            return Ok(None);
        };
        for code in codes {
            if !tried(code) {
                return Ok(None);
            }
            if code == 0 {
                return Ok(Some((c, crate::PlScrambling::Gold(0))));
            }
        }
        Ok(None)
    }

    /// The simulated sky has no scrambled carriers: accept any setting.
    fn set_pls(&mut self, _pls: Option<crate::PlScrambling>) -> Result<(), String> {
        Ok(())
    }

    fn open_ts(&mut self) -> Result<Box<dyn TsReader>, String> {
        if self.tuned.is_none() {
            return Err("no carrier is tuned".into());
        }
        // DBS_SIM_RAW: a raw BBFRAME capture (generic stream), else a TS file.
        let (path, generic) = match std::env::var("DBS_SIM_RAW") {
            Ok(p) => (p, true),
            Err(_) => (
                std::env::var("DBS_SIM_TS").map_err(|_| {
                    "the simulator plays a file: set DBS_SIM_TS (TS) or DBS_SIM_RAW (BBFRAMEs)"
                        .to_string()
                })?,
                false,
            ),
        };
        let data = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
        if data.is_empty() {
            return Err(format!("{path}: empty"));
        }
        Ok(Box::new(FileTs {
            data,
            pos: 0,
            generic,
        }))
    }

    fn blind_scan(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        _mode: BlindMode,
        event: &mut dyn FnMut(ScanEvent) -> bool,
    ) -> Result<(), String> {
        let mut pending: Vec<&Carrier> = self
            .sky
            .iter()
            .filter(|c| {
                c.pol == range.pol
                    && (range.start_khz..=range.stop_khz).contains(&c.freq_khz)
                    && lnb.reachable(c.freq_khz)
            })
            .collect();
        pending.sort_by_key(|c| c.freq_khz);
        let mut at = range.start_khz;
        while at <= range.stop_khz {
            if !event(ScanEvent::Progress { at_khz: at }) {
                return Ok(());
            }
            while let Some(c) = pending.first()
                && c.freq_khz <= at
            {
                if !event(ScanEvent::Found((*c).clone())) {
                    return Ok(());
                }
                pending.remove(0);
            }
            thread::sleep(self.step_delay);
            at += self.step_khz;
        }
        for c in pending {
            event(ScanEvent::Found(c.clone()));
        }
        event(ScanEvent::Progress {
            at_khz: range.stop_khz,
        });
        Ok(())
    }

    fn tune(&mut self, _lnb: &Lnb, carrier: &Carrier) -> Result<SignalInfo, String> {
        let hit = self
            .sky
            .iter()
            .find(|c| c.pol == carrier.pol && c.freq_khz.abs_diff(carrier.freq_khz) < 2_000)
            .cloned();
        self.tuned = hit;
        Ok(self
            .tuned
            .as_ref()
            .map_or_else(SignalInfo::default, Self::status_of))
    }

    fn signal(&mut self) -> Result<SignalInfo, String> {
        Ok(self
            .tuned
            .as_ref()
            .map_or_else(SignalInfo::default, Self::status_of))
    }

    fn iq_symbols(&mut self, n: usize, _point: u8) -> Result<Vec<(i8, i8)>, String> {
        let Some(c) = &self.tuned else {
            return Err("no carrier is tuned".into());
        };
        let (m, snr) = (c.modulation, c.snr_db);
        // Ideal points on a ring of radius 70, plus Gaussian noise for the SNR.
        let sigma = 70.0 / (2.0 * 10f32.powf(snr / 10.0)).sqrt();
        let mut rnd = || {
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 7;
            self.seed ^= self.seed << 17;
            (self.seed >> 11) as f32 / (1u64 << 53) as f32
        };
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let (k, rings): (f32, &[(f32, u32, f32)]) = match m {
                Modulation::Qpsk => (rnd(), &[(1.0, 4, 0.25)]),
                Modulation::Psk8 => (rnd(), &[(1.0, 8, 0.0)]),
                Modulation::Apsk16 => (rnd(), &[(0.38, 4, 0.25), (1.0, 12, 0.25)]),
                Modulation::Apsk32 => (rnd(), &[(0.3, 4, 0.25), (0.6, 12, 0.25), (1.0, 16, 0.0)]),
            };
            let total: u32 = rings.iter().map(|r| r.1).sum();
            let mut idx = (k * total as f32) as u32;
            let mut point = (0.0, 0.0);
            for &(r, cnt, off) in rings {
                if idx < cnt {
                    let a = (idx as f32 + off) * std::f32::consts::TAU / cnt as f32;
                    point = (70.0 * r * a.cos(), 70.0 * r * a.sin());
                    break;
                }
                idx -= cnt;
            }
            // Box-Muller.
            let (u1, u2) = (rnd().max(1e-9), rnd());
            let g = (-2.0 * u1.ln()).sqrt();
            let (ni, nq) = (
                g * (std::f32::consts::TAU * u2).cos(),
                g * (std::f32::consts::TAU * u2).sin(),
            );
            let q = |v: f32| v.round().clamp(-128.0, 127.0) as i8;
            out.push((q(point.0 + sigma * ni), q(point.1 + sigma * nq)));
        }
        thread::sleep(Duration::from_millis(12) * n as u32);
        Ok(out)
    }

    fn rf_scan(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        step_khz: u32,
        point: &mut dyn FnMut(RfPoint) -> bool,
    ) -> Result<(), String> {
        for (i, (rf, _, _)) in rf_steps(lnb, range, step_khz).into_iter().enumerate() {
            // Noise floor with a slope and a small ripple, plus each carrier as a
            // flat top with steep edges (made up, for the GUI only).
            let mut level =
                20.0 - (rf as f32 - 11_700_000.0) / 200_000.0 + 0.4 * ((i as f32) * 0.07).sin();
            for c in self.sky.iter().filter(|c| c.pol == range.pol) {
                let half = c.width_hz() as f32 / 2000.0;
                let d = (rf as f32 - c.freq_khz as f32).abs();
                if d < half {
                    level += (c.snr_db + 3.0) * (1.0 - (d / half).powi(6));
                }
            }
            if !point(RfPoint { rf_khz: rf, level }) {
                return Ok(());
            }
            thread::sleep(self.step_delay / 2);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_each_carrier_of_the_range_once() {
        let mut fe = SimFrontend::new(Duration::ZERO);
        let range = ScanRange {
            start_khz: 11_700_000,
            stop_khz: 12_750_000,
            pol: Pol::V,
        };
        let mut found = Vec::new();
        fe.blind_scan(&Lnb::default(), &range, BlindMode::Device, &mut |e| {
            if let ScanEvent::Found(c) = e {
                found.push(c.freq_khz);
            }
            true
        })
        .unwrap();
        assert_eq!(found.len(), 8);
        assert!(found.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn rf_scan_shows_a_carrier_above_the_floor() {
        let mut fe = SimFrontend::new(Duration::ZERO);
        let range = ScanRange {
            start_khz: 12_400_000,
            stop_khz: 12_700_000,
            pol: Pol::V,
        };
        let mut pts = Vec::new();
        fe.rf_scan(&Lnb::default(), &range, 1_000, &mut |p| {
            pts.push(p);
            true
        })
        .unwrap();
        let at = |khz: u32| pts.iter().find(|p| p.rf_khz == khz).unwrap().level;
        assert!(at(12_510_000) > at(12_600_000) + 8.0);
    }

    #[test]
    fn stop_ends_the_scan() {
        let mut fe = SimFrontend::new(Duration::ZERO);
        let range = ScanRange {
            start_khz: 10_700_000,
            stop_khz: 12_750_000,
            pol: Pol::V,
        };
        let mut steps = 0;
        fe.blind_scan(&Lnb::default(), &range, BlindMode::Device, &mut |_| {
            steps += 1;
            steps < 10
        })
        .unwrap();
        assert_eq!(steps, 10);
    }
}

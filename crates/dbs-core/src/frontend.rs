// made by CasualArclamp
//! The receiver interface. The TBS BDA back end, the Linux DVB back end and the
//! simulator all implement [`Frontend`]. One tuner does one job at a time, so
//! every call blocks; the GUI runs them on a worker thread.

use crate::carrier::{Carrier, Pol};
use crate::lnb::Lnb;

/// One blind-scan range: RF start and stop in kHz on one polarisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanRange {
    pub start_khz: u32,
    pub stop_khz: u32,
    pub pol: Pol,
}

impl ScanRange {
    /// Split the range at the 22 kHz band switch of a universal LNB: one
    /// tuner setting cannot cover both bands. The low part stops 1 kHz
    /// under the switch frequency. A range on one band stays as it is.
    pub fn split_at_switch(&self, lnb: &Lnb) -> Vec<ScanRange> {
        let s = lnb.switch_khz;
        if s == 0 || self.start_khz >= s || self.stop_khz < s {
            return vec![*self];
        }
        let mut out = Vec::new();
        if self.start_khz < s - 1 {
            out.push(ScanRange {
                stop_khz: s - 1,
                ..*self
            });
        }
        out.push(ScanRange {
            start_khz: s,
            ..*self
        });
        out
    }

    pub fn span_khz(&self) -> u32 {
        self.stop_khz.saturating_sub(self.start_khz)
    }
}

/// How a blind scan finds the carriers (EBSpro's two methods).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum BlindMode {
    /// Blindscan 1: the program picks the frequencies (RF scan peaks) and the
    /// demodulator tries a blind lock at each one.
    Frequencies,
    /// Blindscan 2: the program steps the tuner and the demodulator searches
    /// the full tuner bandwidth itself.
    #[default]
    Device,
}

impl BlindMode {
    pub const ALL: [BlindMode; 2] = [BlindMode::Frequencies, BlindMode::Device];

    pub fn label(self) -> &'static str {
        match self {
            BlindMode::Frequencies => "Blindscan 1 (RF peaks)",
            BlindMode::Device => "Blindscan 2 (demod search)",
        }
    }
}

/// What a scan reports while it runs.
#[derive(Debug, Clone, PartialEq)]
pub enum ScanEvent {
    /// The search is at this RF frequency.
    Progress {
        at_khz: u32,
    },
    Found(Carrier),
    Log(String),
    /// One RF scan point (Blindscan 1 sweeps the range first).
    Rf(RfPoint),
}

/// The demodulator status, as the EBSpro status bar shows it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SignalInfo {
    pub present: bool,
    pub locked: bool,
    pub rf_level_dbm: f32,
    pub snr_db: f32,
    /// SNR above the threshold of the current MODCOD.
    pub margin_db: f32,
    /// Level and quality bars in percent.
    pub level_pct: u8,
    pub quality_pct: u8,
    pub pre_ber: f64,
    pub ber: f64,
    /// TS bit rate at the capture pin, bit/s.
    pub ts_bitrate: f64,
    /// DVB-S2 MODCOD of the current frame (1-28), at the last sample.
    pub modcod: Option<u8>,
    /// How many of this read's samples of the frame MODCOD had each
    /// value (index = DVB-S2 MODCOD, 0 = dummy frame). ACM carriers change
    /// it from frame to frame.
    pub modcod_samples: [u16; 32],
    /// MATYPE-1 of the current BBHEADER (TS/GS, SIS/MIS, CCM/ACM, ISSYI,
    /// NPD, roll-off), DVB-S2 only.
    pub matype: Option<u8>,
    /// Frame type and pilots of the current frame, DVB-S2 only.
    pub short_frames: Option<bool>,
    pub pilots: Option<bool>,
    /// The ISIs (MATYPE-2) seen in this read's samples: bit n of word n/64.
    pub isis: [u64; 4],
}

impl SignalInfo {
    pub fn isi_list(&self) -> Vec<u8> {
        (0..=255u8)
            .filter(|&i| self.isis[usize::from(i / 64)] >> (i % 64) & 1 != 0)
            .collect()
    }
}

/// A DVB-S2 physical-layer scrambling sequence (EN 302 307-1 clause 5.5.4):
/// an 18-bit root code or Gold code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PlScrambling {
    Root(u32),
    Gold(u32),
}

/// Gold codes that the code search tries first: 0 (the default, root 1)
/// and values that community lists give for feeds. Not checked here.
pub const COMMON_GOLD_CODES: [u32; 14] = [
    0, 1, 8, 16, 4, 131_070, 262_141, 262_142, 96_786, 74_445, 16_416, 32_768, 65_536, 131_072,
];

/// The order of the code search: the common codes, then every Gold code
/// from 0 to 262143 (the common ones only once).
pub fn pls_search_order() -> impl Iterator<Item = u32> {
    COMMON_GOLD_CODES
        .into_iter()
        .chain((0..1u32 << 18).filter(|c| !COMMON_GOLD_CODES.contains(c)))
}

/// One point of an RF scan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RfPoint {
    pub rf_khz: u32,
    /// Relative level. Higher is more power; the scale depends on the receiver.
    pub level: f32,
}

/// The RF steps of one scan range: RF frequency, IF frequency, 22 kHz.
/// A range that crosses the band switch splits at the switch.
pub fn rf_steps(lnb: &Lnb, range: &ScanRange, step_khz: u32) -> Vec<(u32, u32, bool)> {
    let step = step_khz.max(100);
    let mut out = Vec::new();
    let mut rf = range.start_khz;
    while rf <= range.stop_khz {
        if lnb.reachable(rf) {
            let t = lnb.tune(rf);
            out.push((rf, t.if_khz, t.tone_22k));
        }
        rf += step;
    }
    out
}

/// A running transport stream. Dropping it stops the stream.
pub trait TsReader: Send {
    /// Read the next piece of the stream into `buf` (cleared first). It
    /// waits about a second at most; 0 bytes means nothing came. The bytes
    /// need not start on a packet: see [`crate::ts::TsAligner`].
    fn read(&mut self, buf: &mut Vec<u8>) -> Result<usize, String>;

    /// The carrier is a generic stream (MATYPE TS/GS not "transport"): the
    /// bytes are BBFRAMEs (BBHEADER and data field), not TS packets.
    fn generic(&self) -> bool {
        false
    }
}

/// A satellite receiver.
pub trait Frontend: Send {
    /// The name that the device list shows.
    fn name(&self) -> String;

    /// Blind-scan one range. Call `event` for each step and each carrier;
    /// stop early when it returns `false` (the user pressed Stop).
    fn blind_scan(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        mode: BlindMode,
        event: &mut dyn FnMut(ScanEvent) -> bool,
    ) -> Result<(), String>;

    /// Tune to a carrier and return the first status after the lock attempt.
    fn tune(&mut self, lnb: &Lnb, carrier: &Carrier) -> Result<SignalInfo, String>;

    /// The current status of the tuned carrier.
    fn signal(&mut self) -> Result<SignalInfo, String>;

    /// Read up to `n` I/Q symbols of the tuned carrier (signed 8-bit I and Q).
    /// `point` picks where in the demodulator the symbols come from; the
    /// meaning depends on the receiver.
    fn iq_symbols(&mut self, _n: usize, _point: u8) -> Result<Vec<(i8, i8)>, String> {
        Err("this receiver gives no I/Q symbols".into())
    }

    /// Set the DVB-S2 physical-layer scrambling for the next searches and
    /// tunes. `None` is the default sequence (root code 1).
    fn set_pls(&mut self, _pls: Option<PlScrambling>) -> Result<(), String> {
        Err("this receiver cannot set the PL scrambling".into())
    }

    /// Find the PL scrambling code of a carrier in `range` (the
    /// Transponder tab's "Auto-search of code"). The demod locks the
    /// carrier, then the codes of `codes` (Gold numbers) are tried in order
    /// until the stream layer locks. `tried` gets each code before its test
    /// and stops the search when it returns false. Returns the carrier and
    /// its code, or `None` (no carrier, or no code found). The code stays
    /// set for the next tune.
    fn pls_search(
        &mut self,
        _lnb: &Lnb,
        _range: &ScanRange,
        _min_sr: u32,
        _codes: &mut dyn Iterator<Item = u32>,
        _tried: &mut dyn FnMut(u32) -> bool,
    ) -> Result<Option<(Carrier, PlScrambling)>, String> {
        Err("this receiver cannot search the PL scrambling code".into())
    }

    /// Start the transport stream of the tuned carrier.
    /// Pass only one stream (ISI) of a multistream carrier, or all (`None`).
    fn set_isi(&mut self, _isi: Option<u8>) -> Result<(), String> {
        Err("this receiver cannot filter streams".into())
    }

    fn open_ts(&mut self) -> Result<Box<dyn TsReader>, String> {
        Err("this receiver gives no transport stream".into())
    }

    /// Sweep one range in RF steps and report a level for each step.
    /// Stop early when `point` returns `false`.
    fn rf_scan(
        &mut self,
        _lnb: &Lnb,
        _range: &ScanRange,
        _step_khz: u32,
        _point: &mut dyn FnMut(RfPoint) -> bool,
    ) -> Result<(), String> {
        Err("this receiver has no RF scan".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_at_band_switch() {
        let lnb = Lnb::default();
        let r = ScanRange {
            start_khz: 10_700_000,
            stop_khz: 12_750_000,
            pol: Pol::H,
        };
        let p = r.split_at_switch(&lnb);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].start_khz, p[0].stop_khz), (10_700_000, 11_699_999));
        assert_eq!((p[1].start_khz, p[1].stop_khz), (11_700_000, 12_750_000));
        assert!(p.iter().all(|x| x.pol == Pol::H));
        // One band, or a single-LO LNB: no split.
        let low = ScanRange {
            stop_khz: 11_600_000,
            ..r
        };
        assert_eq!(low.split_at_switch(&lnb), vec![low]);
        assert_eq!(r.split_at_switch(&Lnb::single(10_600_000)), vec![r]);
    }
}

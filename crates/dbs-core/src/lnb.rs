// made by CasualArclamp
//! Universal LNB arithmetic: RF to IF, the 22 kHz band switch, and C band inversion.

use serde::{Deserialize, Serialize};

/// The switch in front of the LNB (EN 50017 / Eutelsat DiSEqC 1.0, 1.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Diseqc {
    /// No switch: nothing is sent.
    #[default]
    None,
    /// DiSEqC 1.0 committed switch, port 1-4 (A-D).
    Committed(u8),
    /// DiSEqC 1.1 uncommitted switch, port 1-16.
    Uncommitted(u8),
    /// Mini DiSEqC: tone burst A (false) or B (true).
    ToneBurst(bool),
}

impl Diseqc {
    /// The DiSEqC message for this port, polarisation and band: framing
    /// `E0` (master, no reply), address `10` (any LNB or switch), then
    /// command `38` (committed) or `39` (uncommitted) with `F0 | bits`.
    /// Committed bits: 0 = high band, 1 = horizontal, 2-3 = port.
    pub fn message(self, horizontal: bool, high_band: bool) -> Option<[u8; 4]> {
        match self {
            Diseqc::Committed(p) => {
                let p = p.clamp(1, 4) - 1;
                let bits = (p << 2) | (u8::from(horizontal) << 1) | u8::from(high_band);
                Some([0xE0, 0x10, 0x38, 0xF0 | bits])
            }
            Diseqc::Uncommitted(p) => Some([0xE0, 0x10, 0x39, 0xF0 | (p.clamp(1, 16) - 1)]),
            _ => None,
        }
    }

    pub fn label(self) -> String {
        match self {
            Diseqc::None => "none".into(),
            Diseqc::Committed(p) => format!("1.0 port {p}"),
            Diseqc::Uncommitted(p) => format!("1.1 port {p}"),
            Diseqc::ToneBurst(b) => format!("tone burst {}", if b { "B" } else { "A" }),
        }
    }
}

/// LNB local oscillators, all in kHz. A single-LO LNB has `lof_high == lof_low`
/// and `switch_khz == 0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lnb {
    pub lof_low_khz: u32,
    pub lof_high_khz: u32,
    /// RF frequency at and above which the high LO (22 kHz on) is used.
    pub switch_khz: u32,
    /// The switch port for this LNB.
    pub diseqc: Diseqc,
}

/// The IF limits of the TBS 5927 tuner input (StreamReader log: "Allowed IF Freq 950-2150 Mhz").
pub const IF_MIN_KHZ: u32 = 950_000;
pub const IF_MAX_KHZ: u32 = 2_150_000;

/// What the receiver must set for one RF frequency.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IfTune {
    pub if_khz: u32,
    pub tone_22k: bool,
    /// The LO is above the RF (C band), so the spectrum is mirrored.
    pub inverted: bool,
}

impl Default for Lnb {
    /// Ku universal LNB: 9750 / 10600 MHz, switch at 11700 MHz.
    fn default() -> Self {
        Self {
            lof_low_khz: 9_750_000,
            lof_high_khz: 10_600_000,
            switch_khz: 11_700_000,
            diseqc: Diseqc::None,
        }
    }
}

impl Lnb {
    /// A single-LO LNB (no band switch).
    pub fn single(lof_khz: u32) -> Self {
        Self {
            lof_low_khz: lof_khz,
            lof_high_khz: lof_khz,
            switch_khz: 0,
            diseqc: Diseqc::None,
        }
    }

    pub fn is_single(&self) -> bool {
        self.switch_khz == 0
    }

    /// The RF range that lands inside the tuner IF range, in kHz.
    pub fn rf_span_khz(&self) -> (u32, u32) {
        if self.is_single() {
            (self.lof_low_khz + IF_MIN_KHZ, self.lof_low_khz + IF_MAX_KHZ)
        } else {
            (
                self.lof_low_khz + IF_MIN_KHZ,
                self.lof_high_khz + IF_MAX_KHZ,
            )
        }
    }

    pub fn tune(&self, rf_khz: u32) -> IfTune {
        let tone_22k = self.switch_khz != 0 && rf_khz >= self.switch_khz;
        let lo = if tone_22k {
            self.lof_high_khz
        } else {
            self.lof_low_khz
        };
        IfTune {
            if_khz: rf_khz.abs_diff(lo),
            tone_22k,
            inverted: lo > rf_khz,
        }
    }

    /// True when the RF frequency lands inside the tuner's IF range.
    pub fn reachable(&self, rf_khz: u32) -> bool {
        (IF_MIN_KHZ..=IF_MAX_KHZ).contains(&self.tune(rf_khz).if_khz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diseqc_messages() {
        // Port 1, vertical, high band: E0 10 38 F1. Port 4, H, low: FE.
        assert_eq!(
            Diseqc::Committed(1).message(false, true),
            Some([0xE0, 0x10, 0x38, 0xF1])
        );
        assert_eq!(
            Diseqc::Committed(4).message(true, false),
            Some([0xE0, 0x10, 0x38, 0xFE])
        );
        assert_eq!(
            Diseqc::Uncommitted(16).message(false, false),
            Some([0xE0, 0x10, 0x39, 0xFF])
        );
        assert_eq!(Diseqc::ToneBurst(true).message(false, false), None);
    }

    #[test]
    fn single_lo_10600() {
        let lnb = Lnb::single(10_600_000);
        let t = lnb.tune(12_527_619);
        assert_eq!((t.if_khz, t.tone_22k), (1_927_619, false));
        assert_eq!(lnb.rf_span_khz(), (11_550_000, 12_750_000));
        assert!(!lnb.reachable(11_500_000));
    }

    #[test]
    fn universal_ku_bands() {
        let lnb = Lnb::default();
        let low = lnb.tune(11_000_000);
        assert_eq!(
            (low.if_khz, low.tone_22k, low.inverted),
            (1_250_000, false, false)
        );
        let high = lnb.tune(12_509_592);
        assert_eq!((high.if_khz, high.tone_22k), (1_909_592, true));
    }

    #[test]
    fn c_band_is_inverted() {
        let lnb = Lnb {
            lof_low_khz: 5_150_000,
            lof_high_khz: 5_150_000,
            switch_khz: 0,
            diseqc: Diseqc::None,
        };
        let t = lnb.tune(3_800_000);
        assert_eq!((t.if_khz, t.tone_22k, t.inverted), (1_350_000, false, true));
    }
}

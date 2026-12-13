// made by CasualArclamp
//! Universal LNB arithmetic: RF to IF, the 22 kHz band switch, and C band inversion.

/// LNB local oscillators, all in kHz. A single-LO LNB has `lof_high == lof_low`
/// and `switch_khz == 0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lnb {
    pub lof_low_khz: u32,
    pub lof_high_khz: u32,
    /// RF frequency at and above which the high LO (22 kHz on) is used.
    pub switch_khz: u32,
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
        }
    }
}

impl Lnb {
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
        };
        let t = lnb.tune(3_800_000);
        assert_eq!((t.if_khz, t.tone_22k, t.inverted), (1_350_000, false, true));
    }
}

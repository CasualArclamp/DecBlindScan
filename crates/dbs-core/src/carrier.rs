// made by CasualArclamp
//! One carrier and its DVB-S/S2 parameters, as the demodulator reports them.

use crate::dvbs2;

/// LNB polarisation. Linear V/H select 13 V / 18 V; circular L/R do the same.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Pol {
    V,
    H,
    L,
    R,
}

impl Pol {
    pub const ALL: [Pol; 4] = [Pol::V, Pol::H, Pol::L, Pol::R];

    pub fn label(self) -> &'static str {
        match self {
            Pol::V => "Vertical",
            Pol::H => "Horizontal",
            Pol::L => "Left",
            Pol::R => "Right",
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            Pol::V => "V",
            Pol::H => "H",
            Pol::L => "L",
            Pol::R => "R",
        }
    }

    /// LNB supply voltage: 13 V for V and R, 18 V for H and L.
    pub fn volts(self) -> u8 {
        match self {
            Pol::V | Pol::R => 13,
            Pol::H | Pol::L => 18,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Standard {
    DvbS,
    DvbS2,
    Dss,
}

impl Standard {
    pub fn label(self) -> &'static str {
        match self {
            Standard::DvbS => "DVB-S",
            Standard::DvbS2 => "DVB-S2",
            Standard::Dss => "DSS",
        }
    }
}

/// Constellations that the STV0910 demodulates (DVB-S2 Table 12 MODCODs plus DVB-S QPSK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Modulation {
    Qpsk,
    Psk8,
    Apsk16,
    Apsk32,
}

impl Modulation {
    pub fn label(self) -> &'static str {
        match self {
            Modulation::Qpsk => "QPSK",
            Modulation::Psk8 => "8PSK",
            Modulation::Apsk16 => "16APSK",
            Modulation::Apsk32 => "32APSK",
        }
    }

    pub fn bits_per_symbol(self) -> u32 {
        match self {
            Modulation::Qpsk => 2,
            Modulation::Psk8 => 3,
            Modulation::Apsk16 => 4,
            Modulation::Apsk32 => 5,
        }
    }
}

/// Code rates. DVB-S uses 1/2..7/8, DVB-S2 uses 1/4..9/10 (EN 302 307-1 Table 5a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Fec {
    R1_4,
    R1_3,
    R2_5,
    R1_2,
    R3_5,
    R2_3,
    R3_4,
    R4_5,
    R5_6,
    R6_7,
    R7_8,
    R8_9,
    R9_10,
}

impl Fec {
    pub fn label(self) -> &'static str {
        match self {
            Fec::R1_4 => "1/4",
            Fec::R1_3 => "1/3",
            Fec::R2_5 => "2/5",
            Fec::R1_2 => "1/2",
            Fec::R3_5 => "3/5",
            Fec::R2_3 => "2/3",
            Fec::R3_4 => "3/4",
            Fec::R4_5 => "4/5",
            Fec::R5_6 => "5/6",
            Fec::R6_7 => "6/7",
            Fec::R7_8 => "7/8",
            Fec::R8_9 => "8/9",
            Fec::R9_10 => "9/10",
        }
    }

    /// The rate as a number, for DVB-S (convolutional) rates.
    pub fn ratio(self) -> f64 {
        let (n, d) = match self {
            Fec::R1_4 => (1, 4),
            Fec::R1_3 => (1, 3),
            Fec::R2_5 => (2, 5),
            Fec::R1_2 => (1, 2),
            Fec::R3_5 => (3, 5),
            Fec::R2_3 => (2, 3),
            Fec::R3_4 => (3, 4),
            Fec::R4_5 => (4, 5),
            Fec::R5_6 => (5, 6),
            Fec::R6_7 => (6, 7),
            Fec::R7_8 => (7, 8),
            Fec::R8_9 => (8, 9),
            Fec::R9_10 => (9, 10),
        };
        f64::from(n) / f64::from(d)
    }
}

/// DVB-S2 roll-off factor (EN 302 307-1 clause 5.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RollOff {
    R20,
    R25,
    R35,
}

impl RollOff {
    pub fn alpha(self) -> f64 {
        match self {
            RollOff::R20 => 0.20,
            RollOff::R25 => 0.25,
            RollOff::R35 => 0.35,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RollOff::R20 => "0.20",
            RollOff::R25 => "0.25",
            RollOff::R35 => "0.35",
        }
    }
}

/// Constant or adaptive/variable coding. A carrier is ACM/VCM when the
/// MODCOD changes from frame to frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Coding {
    Ccm,
    Acm,
}

impl Coding {
    pub fn label(self) -> &'static str {
        match self {
            Coding::Ccm => "CCM",
            Coding::Acm => "ACM",
        }
    }
}

/// One carrier that a blind scan found.
///
/// `None` in a field means the demodulator did not report it (for example
/// the roll-off of an ACM carrier, which EBSpro shows as "Auto").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Carrier {
    /// RF frequency in kHz (not IF).
    pub freq_khz: u32,
    pub pol: Pol,
    /// Symbol rate in symbols a second.
    pub symbol_rate: u32,
    pub standard: Standard,
    pub modulation: Modulation,
    pub fec: Option<Fec>,
    pub inverted: bool,
    pub roll_off: Option<RollOff>,
    pub pilots: Option<bool>,
    pub coding: Coding,
    /// Short FEC frames (16200 bits) instead of normal ones (64800).
    pub short_frames: bool,
    pub rf_level_dbm: f32,
    /// SNR (C/N) in dB, as the demodulator estimates it.
    pub snr_db: f32,
    /// Number of input streams; 0 for a single-stream carrier.
    pub streams: u8,
    pub ber: f64,
    /// Time from the tune to the lock, when known.
    pub lock_ms: Option<u32>,
}

impl Carrier {
    pub fn freq_mhz(&self) -> f64 {
        f64::from(self.freq_khz) / 1000.0
    }

    /// Occupied bandwidth: symbol rate x (1 + roll-off). DVB-S uses 0.35.
    pub fn width_hz(&self) -> f64 {
        let alpha = match self.standard {
            Standard::DvbS | Standard::Dss => 0.35,
            Standard::DvbS2 => self.roll_off.map_or(0.35, RollOff::alpha),
        };
        f64::from(self.symbol_rate) * (1.0 + alpha)
    }

    /// Useful (TS) bit rate in bit/s, when the MODCOD is known.
    pub fn bit_rate(&self) -> Option<f64> {
        let fec = self.fec?;
        let sr = f64::from(self.symbol_rate);
        match self.standard {
            Standard::DvbS | Standard::Dss => Some(dvbs2::dvbs_bitrate(sr, fec)),
            Standard::DvbS2 => dvbs2::useful_bitrate(
                sr,
                self.modulation,
                fec,
                self.pilots.unwrap_or(true),
                self.short_frames,
            ),
        }
    }

    /// The "12510-V-7499-DVB-S2/8PSK" form that the status bar shows.
    pub fn short_name(&self) -> String {
        format!(
            "{}-{}-{}-{}/{}",
            (self.freq_khz + 500) / 1000,
            self.pol.letter(),
            (self.symbol_rate + 500) / 1000,
            self.standard.label(),
            self.modulation.label()
        )
    }
}

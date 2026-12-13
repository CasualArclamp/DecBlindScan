// made by CasualArclamp
//! Useful bit rates of DVB-S and DVB-S2 carriers.
//!
//! DVB-S2: ETSI EN 302 307-1 V1.4.1. The PL frame is one 90-symbol header
//! slot, the XFECFRAME in 90-symbol slots, and with pilots one 36-symbol
//! pilot block after each 16 slots except at the end (clause 5.5.3).
//! The useful payload of a frame is Kbch minus the 80-bit BBHEADER (clause 5.1.6).

use crate::carrier::{Fec, Modulation};

/// Kbch for normal frames, nldpc = 64800 (EN 302 307-1 Table 5a).
fn kbch_normal(fec: Fec) -> Option<u32> {
    Some(match fec {
        Fec::R1_4 => 16008,
        Fec::R1_3 => 21408,
        Fec::R2_5 => 25728,
        Fec::R1_2 => 32208,
        Fec::R3_5 => 38688,
        Fec::R2_3 => 43040,
        Fec::R3_4 => 48408,
        Fec::R4_5 => 51648,
        Fec::R5_6 => 53840,
        Fec::R8_9 => 57472,
        Fec::R9_10 => 58192,
        Fec::R6_7 | Fec::R7_8 => return None,
    })
}

/// Kbch for short frames, nldpc = 16200 (EN 302 307-1 Table 5b). There is no 9/10.
fn kbch_short(fec: Fec) -> Option<u32> {
    Some(match fec {
        Fec::R1_4 => 3072,
        Fec::R1_3 => 5232,
        Fec::R2_5 => 6312,
        Fec::R1_2 => 7032,
        Fec::R3_5 => 9552,
        Fec::R2_3 => 10632,
        Fec::R3_4 => 11712,
        Fec::R4_5 => 12432,
        Fec::R5_6 => 13152,
        Fec::R8_9 => 14232,
        Fec::R6_7 | Fec::R7_8 | Fec::R9_10 => return None,
    })
}

/// Symbols in one PL frame (EN 302 307-1 clause 5.5).
pub fn plframe_symbols(modulation: Modulation, pilots: bool, short: bool) -> u32 {
    let nldpc = if short { 16200 } else { 64800 };
    let slots = nldpc / (90 * modulation.bits_per_symbol());
    let pilot_blocks = if pilots { (slots - 1) / 16 } else { 0 };
    90 + slots * 90 + pilot_blocks * 36
}

/// DVB-S2 useful bit rate in bit/s. `None` for a rate that DVB-S2 does not have.
pub fn useful_bitrate(
    symbol_rate: f64,
    modulation: Modulation,
    fec: Fec,
    pilots: bool,
    short: bool,
) -> Option<f64> {
    let kbch = if short {
        kbch_short(fec)?
    } else {
        kbch_normal(fec)?
    };
    let symbols = plframe_symbols(modulation, pilots, short);
    Some(symbol_rate * f64::from(kbch - 80) / f64::from(symbols))
}

/// DVB-S2 MODCOD number (EN 302 307-1 table 12) to modulation and code rate.
/// 0 is a dummy frame; 29-31 are reserved.
pub fn modcod(n: u8) -> Option<(Modulation, Fec)> {
    use Fec::*;
    use Modulation::*;
    Some(match n {
        1 => (Qpsk, R1_4),
        2 => (Qpsk, R1_3),
        3 => (Qpsk, R2_5),
        4 => (Qpsk, R1_2),
        5 => (Qpsk, R3_5),
        6 => (Qpsk, R2_3),
        7 => (Qpsk, R3_4),
        8 => (Qpsk, R4_5),
        9 => (Qpsk, R5_6),
        10 => (Qpsk, R8_9),
        11 => (Qpsk, R9_10),
        12 => (Psk8, R3_5),
        13 => (Psk8, R2_3),
        14 => (Psk8, R3_4),
        15 => (Psk8, R5_6),
        16 => (Psk8, R8_9),
        17 => (Psk8, R9_10),
        18 => (Apsk16, R2_3),
        19 => (Apsk16, R3_4),
        20 => (Apsk16, R4_5),
        21 => (Apsk16, R5_6),
        22 => (Apsk16, R8_9),
        23 => (Apsk16, R9_10),
        24 => (Apsk32, R3_4),
        25 => (Apsk32, R4_5),
        26 => (Apsk32, R5_6),
        27 => (Apsk32, R8_9),
        28 => (Apsk32, R9_10),
        _ => return None,
    })
}

/// Es/N0 in dB for quasi-error-free reception (packet error rate 1e-7) on an
/// AWGN channel, normal frames. DVB-S2: EN 302 307-1 table 13. DVB-S: the
/// Eb/N0 of EN 300 421 table 2, converted to Es/N0 for QPSK and the code rate.
pub fn esn0_threshold_db(dvbs: bool, modulation: Modulation, fec: Fec) -> Option<f32> {
    use Fec::*;
    use Modulation::*;
    if dvbs {
        let eb = match fec {
            R1_2 => 4.5,
            R2_3 => 5.0,
            R3_4 => 5.5,
            R5_6 => 6.0,
            R7_8 => 6.4,
            _ => return None,
        };
        // Es = Eb x 2 bits x inner rate x 188/204.
        return Some(eb + 10.0 * (2.0 * fec.ratio() as f32 * 188.0 / 204.0).log10());
    }
    Some(match (modulation, fec) {
        (Qpsk, R1_4) => -2.35,
        (Qpsk, R1_3) => -1.24,
        (Qpsk, R2_5) => -0.30,
        (Qpsk, R1_2) => 1.00,
        (Qpsk, R3_5) => 2.23,
        (Qpsk, R2_3) => 3.10,
        (Qpsk, R3_4) => 4.03,
        (Qpsk, R4_5) => 4.68,
        (Qpsk, R5_6) => 5.18,
        (Qpsk, R8_9) => 6.20,
        (Qpsk, R9_10) => 6.42,
        (Psk8, R3_5) => 5.50,
        (Psk8, R2_3) => 6.62,
        (Psk8, R3_4) => 7.91,
        (Psk8, R5_6) => 9.35,
        (Psk8, R8_9) => 10.69,
        (Psk8, R9_10) => 10.98,
        (Apsk16, R2_3) => 8.97,
        (Apsk16, R3_4) => 10.21,
        (Apsk16, R4_5) => 11.03,
        (Apsk16, R5_6) => 11.61,
        (Apsk16, R8_9) => 12.89,
        (Apsk16, R9_10) => 13.13,
        (Apsk32, R3_4) => 12.73,
        (Apsk32, R4_5) => 13.64,
        (Apsk32, R5_6) => 14.28,
        (Apsk32, R8_9) => 15.69,
        (Apsk32, R9_10) => 16.05,
        _ => return None,
    })
}

/// DVB-S bit rate in bit/s: QPSK, inner rate, RS(204,188) (EN 300 421 clause 4).
pub fn dvbs_bitrate(symbol_rate: f64, fec: Fec) -> f64 {
    symbol_rate * 2.0 * fec.ratio() * 188.0 / 204.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds() {
        assert_eq!(
            esn0_threshold_db(false, Modulation::Psk8, Fec::R3_4),
            Some(7.91)
        );
        // DVB-S 3/4: 5.5 + 10 log10(2 x 0.75 x 188/204) = 6.91 dB.
        let s = esn0_threshold_db(true, Modulation::Qpsk, Fec::R3_4).unwrap();
        assert!((s - 6.91).abs() < 0.02, "{s}");
    }

    #[test]
    fn frame_lengths_match_the_spec() {
        // EN 302 307-1 clause 5.5.2: 8PSK normal frame is 240 slots, 14 pilot blocks.
        assert_eq!(plframe_symbols(Modulation::Psk8, false, false), 90 + 21600);
        assert_eq!(
            plframe_symbols(Modulation::Psk8, true, false),
            90 + 21600 + 14 * 36
        );
        assert_eq!(
            plframe_symbols(Modulation::Qpsk, true, false),
            90 + 32400 + 22 * 36
        );
    }

    #[test]
    fn eight_psk_three_quarters_at_7499_ksps() {
        let r = useful_bitrate(7_499_000.0, Modulation::Psk8, Fec::R3_4, true, false).unwrap();
        assert!((r - 16.329e6).abs() < 5e3, "{r}");
    }

    #[test]
    fn dvbs_qpsk_three_quarters_at_27500() {
        let r = dvbs_bitrate(27_500_000.0, Fec::R3_4);
        assert!((r - 38.015e6).abs() < 5e3, "{r}");
    }
}

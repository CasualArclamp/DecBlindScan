// made by CasualArclamp
//! STV6120 tuner arithmetic: LO frequency to register values.
//!
//! Hardware facts (register layout, 30 MHz crystal, R = 2 on the TBS 5927)
//! are from the register use in the TBS Linux driver `stv6120.c` and
//! `tbs5927.c`. That code is GPL-2.0-only, so none of it is copied here;
//! this is our own arithmetic for the same registers.
//!
//! Each tuner has 7 registers. Tuner 1 starts at 0x02 and tuner 2 at 0x0C.
//! The TBS 5927 uses **tuner 1**: after an EBSpro lock on IF 1927.6 MHz,
//! tuner 1 held LO 1927.5 MHz and tuner 2 still held its power-on 775 MHz
//! (register dumps, 2026-12-13). StreamReader's log name "STV6120_2" misleads.
//!
//! | offset | bits |
//! |---|---|
//! | 0 | N[7:0] |
//! | 1 | F[6:0] << 1, N[8] |
//! | 2 | F[14:7] |
//! | 3 | ICP[2:0] << 4, F[17:15] (bits 7 and 3 kept) |
//! | 4 | PDIV[1:0] << 5, CF[4:0] (bit 7 kept) |
//! | 5 | CFHF (kept) |
//! | 6 | calibration: bit 1 VCO cal start, bit 2 CF cal start; they clear when done |

/// 8-bit I2C address of the STV6120 (behind the STV0910 repeater).
pub const ADDR: u8 = 0xC0;
/// First register of tuner 1 (the one the TBS 5927 uses).
pub const TUNER1: u8 = 0x02;
/// First register of tuner 2.
pub const TUNER2: u8 = 0x0C;

pub const XTAL_KHZ: u32 = 30_000;
pub const RDIV: u32 = 2;

/// Register values for one LO frequency. `old` is the current 7-register
/// block; the bits that this does not set are kept from it.
pub fn lo_regs(old: [u8; 7], lo_khz: u32, cutoff_mhz: u32) -> [u8; 7] {
    // The output divider P keeps the VCO in its range (about 2.4 to 4.8 GHz).
    let (pdiv, p) = match lo_khz {
        1_191_000.. => (0u8, 2u32),
        596_000.. => (1, 4),
        299_000.. => (2, 8),
        _ => (3, 16),
    };
    let fvco = u64::from(lo_khz) * u64::from(p);
    let fpfd = u64::from(XTAL_KHZ / RDIV);
    let n = (fvco / fpfd) as u32;
    let frac = (((fvco % fpfd) << 18) / fpfd) as u32;
    // Charge-pump current rises with the VCO frequency.
    const ICP: [(u64, u8); 6] = [
        (2_472_000, 0),
        (2_700_000, 1),
        (3_021_000, 2),
        (3_387_000, 3),
        (3_845_000, 5),
        (4_394_000, 6),
    ];
    let icp = ICP
        .iter()
        .find(|(limit, _)| fvco < *limit)
        .map_or(7, |&(_, v)| v);
    let cf = cutoff_mhz.saturating_sub(5).min(31) as u8;
    let mut r = old;
    r[0] = n as u8;
    r[1] = ((n >> 8) & 1) as u8 | (((frac & 0x7F) as u8) << 1);
    r[2] = (frac >> 7) as u8;
    r[3] = (old[3] & 0x88) | (icp << 4) | ((frac >> 15) & 0x07) as u8;
    r[4] = (old[4] & 0x80) | (pdiv << 5) | cf;
    r[6] = (old[6] & 0xF8) | 0x06;
    r
}

/// The LO frequency in kHz that a register block holds.
pub fn lo_khz(r: [u8; 7]) -> u32 {
    let n = u64::from(r[0]) | (u64::from(r[1] & 1) << 8);
    let frac = u64::from(r[1] >> 1) | (u64::from(r[2]) << 7) | (u64::from(r[3] & 7) << 15);
    let p = 2u64 << ((r[4] >> 5) & 3);
    let fpfd = u64::from(XTAL_KHZ / RDIV);
    ((n * fpfd + ((frac * fpfd) >> 18)) / p) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_on_block_is_775_mhz() {
        // Tuner 2 after a replug of the 5927 (read on 2026-12-13).
        let r = [0xce, 0x54, 0x55, 0x0d, 0x32, 0x44, 0x09];
        assert!(lo_khz(r).abs_diff(775_000) <= 1);
    }

    #[test]
    fn round_trip_over_the_if_band() {
        let old = [0xce, 0x54, 0x55, 0x0d, 0x32, 0x44, 0x09];
        for lo in (950_000..=2_150_000).step_by(12_345) {
            let r = lo_regs(old, lo, 10);
            assert!(lo_khz(r).abs_diff(lo) <= 1, "{lo} {}", lo_khz(r));
            assert_eq!(r[5], old[5]);
            assert_eq!(r[6] & 0x06, 0x06);
        }
    }
}

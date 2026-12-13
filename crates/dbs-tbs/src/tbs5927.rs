// made by CasualArclamp
//! The TBS 5927 as a [`Frontend`]: STV0910 demod and STV6120 tuner through
//! the driver's QBOX I2C property. Register facts are in `docs/DESIGN.md`.
//!
//! Do not use the 5927 while EBSpro (or any other BDA program) has it open:
//! both programs then write the same registers.

use std::io;
use std::thread;
use std::time::Duration;

use dbs_core::frontend::rf_steps;
use dbs_core::{Carrier, Frontend, Lnb, Pol, RfPoint, ScanEvent, ScanRange, SignalInfo};

use crate::ks;
use crate::qbox::{Qbox, STV0910_ADDR as D};
use crate::stv6120::{self, ADDR as T, TUNER1};

const PID: &str = "pid_5927";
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

/// True when a TBS 5927 tuner filter is present.
pub fn present() -> bool {
    ks::interfaces(&ks::KSCATEGORY_BDA_NETWORK_TUNER)
        .iter()
        .any(|p| p.to_ascii_lowercase().contains(PID))
}

pub struct Tbs5927 {
    q: Qbox,
}

fn err(e: io::Error) -> String {
    format!("TBS 5927: {e}")
}

impl Tbs5927 {
    pub fn open() -> io::Result<Self> {
        Ok(Self {
            q: Qbox::open(PID)?,
        })
    }

    fn lnb_for(&self, pol: Pol) -> io::Result<()> {
        // V and R take 13 V, H and L take 18 V.
        let volts = if matches!(pol, Pol::V | Pol::R) {
            13
        } else {
            18
        };
        self.q.set_lnb_power(Some(volts))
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

    fn sweep_end(&self, tuner: [u8; 7], agc1cn: u8) {
        let mut back = tuner;
        back[6] &= !0x06;
        let _ = self.q.write_regs8(T, TUNER1, &back);
        let _ = self.q.write_regs(D, AGC1CN, &[agc1cn]);
        let _ = self.q.write_regs(D, I2CRPT, &[RPT_CLOSED]);
        let _ = self.q.set_22k(false);
        let _ = self.q.set_lnb_power(None);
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
        "TBS 5927 USB DVB-S2 Tuner".into()
    }

    fn blind_scan(
        &mut self,
        _lnb: &Lnb,
        _range: &ScanRange,
        _event: &mut dyn FnMut(ScanEvent) -> bool,
    ) -> Result<(), String> {
        Err("Blind scan on the TBS 5927 is not written yet. Use the RF Scan tab.".into())
    }

    fn tune(&mut self, _lnb: &Lnb, _carrier: &Carrier) -> Result<SignalInfo, String> {
        Err("Tuning on the TBS 5927 is not written yet.".into())
    }

    fn signal(&mut self) -> Result<SignalInfo, String> {
        Ok(SignalInfo::default())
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
        self.lnb_for(range.pol).map_err(err)?;
        let mut tone = steps[0].2;
        self.q.set_22k(tone).map_err(err)?;
        thread::sleep(Duration::from_millis(300));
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

// made by CasualArclamp
//! First RF sweep on the TBS 5927: LNB on, step the STV6120 LO over the IF
//! band, read the STV0910 AGC1 integrator (AGCIQIN) at each step.
//!
//! rf_sweep [V|H] [low|high] [STEP_MHZ] [CUTOFF_MHZ] [LOF_MHZ] > out/sweep.csv
//! LOF_MHZ is the LNB LO for the RF column (default 10600, a single-LO LNB).

#[cfg(windows)]
fn main() {
    use dbs_tbs::qbox::{Qbox, STV0910_ADDR as D};
    use dbs_tbs::stv6120::{self, ADDR as T, TUNER1 as TUNER};
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let pol_h = args.first().is_some_and(|s| s.eq_ignore_ascii_case("h"));
    let high = args.get(1).is_none_or(|s| s != "low");
    let step: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(5);
    let cutoff: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5);
    let lof: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(10_600);

    let q = Qbox::open("pid_5927").expect("open the 5927");
    eprintln!("LNB {} V, 22 kHz {}", if pol_h { 18 } else { 13 }, high);
    q.set_lnb_power(Some(if pol_h { 18 } else { 13 }))
        .expect("LNB power");
    q.set_22k(high).expect("22 kHz");
    std::thread::sleep(Duration::from_millis(300));

    // The value after a replug is 0x34. Open = bit 7 set, bits 2 and 1 clear
    // (the open value that worked was 0xB8; 0xBA did not pass the tuner).
    let rpt = 0x34;
    q.write_regs(D, 0xF12A, &[(rpt & !0x86) | 0x80]).unwrap();
    let mut old = [0u8; 7];
    q.read_regs8(T, TUNER, &mut old).unwrap();
    // A sane block: the LO is inside the tuner range and the calibration bits are clear.
    let lo = stv6120::lo_khz(old);
    if old == [0xFF; 7] || !(250_000..=2_500_000).contains(&lo) || old[6] & 0x06 != 0 {
        q.write_regs(D, 0xF12A, &[rpt]).unwrap();
        eprintln!("tuner 1 block {old:02x?} ({lo} kHz) does not look sane; stop");
        std::process::exit(1);
    }
    eprintln!(
        "repeater {rpt:#04x}; tuner 1 was {old:02x?} = {} kHz",
        stv6120::lo_khz(old)
    );

    // AGC1CN (0xF206): bit 7 is set in the cold and after-close states (0x99)
    // and clear while EBSpro holds a lock (0x19). Clear it for the sweep.
    let agc1cn = q.read_reg(D, 0xF206).unwrap();
    q.write_regs(D, 0xF206, &[agc1cn & 0x7F]).unwrap();
    eprintln!("AGC1CN {agc1cn:#04x} -> {:#04x}", agc1cn & 0x7F);
    let t0 = Instant::now();
    println!("if_mhz,rf_mhz,agciqin,poweri,powerq,cal_polls,agc2,cal_reg");
    let mut f = 950;
    let mut cur = old;
    while f <= 2150 {
        cur = stv6120::lo_regs(cur, f * 1000, cutoff);
        q.write_regs8(T, TUNER, &cur).unwrap();
        // Wait for the calibration bits to clear.
        let mut polls = 0;
        let mut cal_reg;
        loop {
            polls += 1;
            cal_reg = q.read_reg8(T, TUNER + 6).unwrap();
            if cal_reg & 0x06 == 0 || polls >= 10 {
                break;
            }
        }
        cur[6] &= !0x06;
        // POWERI, POWERQ, (2 more), AGCIQIN1, AGCIQIN0 in one call.
        let mut a = [0u8; 6];
        q.read_regs(D, 0xF20A, &mut a).unwrap();
        let agc = u16::from_be_bytes([a[4], a[5]]);
        let mut b = [0u8; 2];
        q.read_regs(D, 0xF20E, &mut b).unwrap();
        let agc2 = u16::from_be_bytes(b);
        println!(
            "{f},{},{agc},{},{},{polls},{agc2},{cal_reg}",
            f + lof,
            a[0],
            a[1]
        );
        f += step;
    }
    eprintln!("sweep {:.1} s", t0.elapsed().as_secs_f64());

    old[6] &= !0x06;
    let restore = stv6120::lo_regs(old, stv6120::lo_khz(old), 5);
    q.write_regs8(T, TUNER, &restore).unwrap();
    q.write_regs(D, 0xF12A, &[rpt]).unwrap();
    q.write_regs(D, 0xF206, &[agc1cn]).unwrap();
    q.set_22k(false).ok();
    q.set_lnb_power(None).ok();
    eprintln!("restored, LNB off");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

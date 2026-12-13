// made by CasualArclamp
//! First RF sweep on the TBS 5927: LNB on, step the STV6120 LO over the IF
//! band, read the STV0910 AGC1 integrator (AGCIQIN) at each step.
//!
//! rf_sweep [V|H] [low|high] [STEP_MHZ] [CUTOFF_MHZ] > out/sweep.csv

#[cfg(windows)]
fn main() {
    use dbs_tbs::qbox::{Qbox, STV0910_ADDR as D};
    use dbs_tbs::stv6120::{self, ADDR as T, TUNER2};
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let pol_h = args.first().is_some_and(|s| s.eq_ignore_ascii_case("h"));
    let high = args.get(1).is_none_or(|s| s != "low");
    let step: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(5);
    let cutoff: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5);
    let lof = if high { 10_600 } else { 9_750 };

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
    q.read_regs8(T, TUNER2, &mut old).unwrap();
    // A sane block: the LO is inside the tuner range and the calibration bits are clear.
    let lo = stv6120::lo_khz(old);
    if old == [0xFF; 7] || !(250_000..=2_500_000).contains(&lo) || old[6] & 0x06 != 0 {
        q.write_regs(D, 0xF12A, &[rpt]).unwrap();
        eprintln!("tuner 2 block {old:02x?} ({lo} kHz) does not look sane; stop");
        std::process::exit(1);
    }
    eprintln!(
        "repeater {rpt:#04x}; tuner 2 was {old:02x?} = {} kHz",
        stv6120::lo_khz(old)
    );

    let t0 = Instant::now();
    println!("if_mhz,rf_mhz,agciqin,cal_polls");
    let mut f = 950;
    let mut cur = old;
    while f <= 2150 {
        cur = stv6120::lo_regs(cur, f * 1000, cutoff);
        q.write_regs8(T, TUNER2, &cur).unwrap();
        // Wait for the calibration bits to clear.
        let mut polls = 0;
        loop {
            polls += 1;
            let c = q.read_reg8(T, TUNER2 + 6).unwrap();
            if c & 0x06 == 0 || polls >= 10 {
                break;
            }
        }
        cur[6] &= !0x06;
        let mut a = [0u8; 2];
        q.read_regs(D, 0xF20E, &mut a).unwrap();
        let agc = u16::from_be_bytes(a);
        println!("{f},{},{agc},{polls}", f + lof);
        f += step;
    }
    eprintln!("sweep {:.1} s", t0.elapsed().as_secs_f64());

    old[6] &= !0x06;
    let restore = stv6120::lo_regs(old, stv6120::lo_khz(old), 5);
    q.write_regs8(T, TUNER2, &restore).unwrap();
    q.write_regs(D, 0xF12A, &[rpt]).unwrap();
    q.set_22k(false).ok();
    q.set_lnb_power(None).ok();
    eprintln!("restored, LNB off");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

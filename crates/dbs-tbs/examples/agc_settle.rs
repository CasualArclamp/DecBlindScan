// made by CasualArclamp
//! AGC settling on the TBS 5927: tune STV6120 tuner 1 to one IF, then read
//! AGCIQIN and POWERI/Q 20 times (about 12 ms apart).
//!
//! agc_settle IF_MHZ [IF_MHZ ...]

#[cfg(windows)]
fn main() {
    use dbs_tbs::qbox::{Qbox, STV0910_ADDR as D};
    use dbs_tbs::stv6120::{self, ADDR as T, TUNER1};
    use std::time::Instant;
    let freqs: Vec<u32> = std::env::args()
        .skip(1)
        .filter_map(|s| s.parse().ok())
        .collect();
    let q = Qbox::open("pid_5927").expect("open the 5927");
    q.set_lnb_power(Some(13)).unwrap();
    q.set_22k(true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let rpt = 0x34;
    q.write_regs(D, 0xF12A, &[(rpt & !0x86) | 0x80]).unwrap();
    let agc1cn = q.read_reg(D, 0xF206).unwrap();
    q.write_regs(D, 0xF206, &[agc1cn & 0x7F]).unwrap();
    let mut cur = [0u8; 7];
    q.read_regs8(T, TUNER1, &mut cur).unwrap();
    let old = cur;
    for f in freqs {
        cur = stv6120::lo_regs(cur, f * 1000, 5);
        q.write_regs8(T, TUNER1, &cur).unwrap();
        cur[6] &= !0x06;
        let t0 = Instant::now();
        let mut line = format!("{f}:");
        for _ in 0..20 {
            let mut a = [0u8; 6];
            q.read_regs(D, 0xF20A, &mut a).unwrap();
            line.push_str(&format!(
                " {}/{}@{}",
                u16::from_be_bytes([a[4], a[5]]),
                a[0],
                t0.elapsed().as_millis()
            ));
        }
        println!("{line}");
    }
    let mut back = old;
    back[6] &= !0x06;
    q.write_regs8(T, TUNER1, &back).unwrap();
    q.write_regs(D, 0xF206, &[agc1cn]).unwrap();
    q.write_regs(D, 0xF12A, &[rpt]).unwrap();
    q.set_22k(false).ok();
    q.set_lnb_power(None).ok();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

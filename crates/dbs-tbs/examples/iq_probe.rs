// made by CasualArclamp
//! Tune one carrier and read I/Q symbols at each tap point (IQSYMB_SEL).
//! Output: point,i,q lines on stdout.
//!
//! iq_probe FREQ_MHZ SR_KSPS [N] [POINTS e.g. 0-7]

#[cfg(windows)]
fn main() {
    use dbs_core::sim::SimFrontend;
    use dbs_core::{Frontend, Lnb};
    use dbs_tbs::tbs5927::Tbs5927;
    let a: Vec<String> = std::env::args().skip(1).collect();
    let f: f64 = a.first().and_then(|s| s.parse().ok()).unwrap_or(12_554.561);
    let sr: u32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(7_499);
    let n: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(400);
    let last: u8 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(7);
    let mut c = SimFrontend::default().sky()[0].clone();
    c.freq_khz = (f * 1000.0).round() as u32;
    c.symbol_rate = sr * 1000;
    c.pol = dbs_core::Pol::V;
    c.roll_off = None;
    let mut fe = Tbs5927::open().expect("open the 5927");
    let s = fe.tune(&Lnb::default(), &c).expect("tune");
    eprintln!("locked {} SNR {:.1}", s.locked, s.snr_db);
    println!("point,i,q");
    for p in 0..=last {
        let t0 = std::time::Instant::now();
        let v = fe.iq_symbols(n, p).expect("iq");
        eprintln!(
            "point {p}: {n} symbols in {:.1} s",
            t0.elapsed().as_secs_f32()
        );
        for (i, q) in v {
            println!("{p},{i},{q}");
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

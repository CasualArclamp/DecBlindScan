// made by CasualArclamp
//! Reproduce the LNB loss after a stream: tune, open the stream, read 1 s,
//! close it, then tune two carriers again and print the lock and the level.
//!
//! retune_probe FREQ1_MHZ SR1 FREQ2_MHZ SR2 (all V)

#[cfg(windows)]
fn main() {
    use dbs_core::sim::SimFrontend;
    use dbs_core::{Frontend, Lnb, Pol};
    use std::time::Instant;
    let a: Vec<f64> = std::env::args()
        .skip(1)
        .filter_map(|s| s.parse().ok())
        .collect();
    let car = |f: f64, sr: f64| {
        let mut c = SimFrontend::default().sky()[0].clone();
        c.freq_khz = (f * 1000.0).round() as u32;
        c.symbol_rate = (sr * 1000.0) as u32;
        c.pol = Pol::V;
        c.roll_off = None;
        c
    };
    let c1 = car(a[0], a[1]);
    let c2 = car(a[2], a[3]);
    let mut fe = dbs_tbs::tbs5927::Tbs5927::open().expect("open");
    let lnb = Lnb::default();
    for (i, c) in [&c1, &c2, &c1].iter().enumerate() {
        match fe.tune(&lnb, c) {
            Ok(s) => eprintln!(
                "tune {i} {:.3}: locked {} SNR {:.1} level {}%",
                c.freq_khz as f64 / 1e3,
                s.locked,
                s.snr_db,
                s.level_pct
            ),
            Err(e) => eprintln!("tune {i}: {e}"),
        }
        match fe.open_ts() {
            Ok(mut r) => {
                let t = Instant::now();
                let mut buf = Vec::new();
                let mut n = 0;
                while t.elapsed().as_secs_f32() < 1.0 {
                    n += r.read(&mut buf).unwrap_or(0);
                }
                eprintln!("  stream {n} bytes, generic {}", r.generic());
            }
            Err(e) => eprintln!("  stream: {e}"),
        }
    }
}

#[cfg(not(windows))]
fn main() {}

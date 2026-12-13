// made by CasualArclamp
//! Tune one carrier through switch ports in turn and print the lock and level.
//!
//! diseqc_probe FREQ_MHZ SR_KSPS PORT... (c1-c4 committed, u1-u16
//! uncommitted, a/b tone burst, n none)

#[cfg(windows)]
fn main() {
    use dbs_core::sim::SimFrontend;
    use dbs_core::{Diseqc, Frontend, Lnb, Pol};
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut c = SimFrontend::default().sky()[0].clone();
    c.freq_khz = (a[0].parse::<f64>().unwrap() * 1000.0).round() as u32;
    c.symbol_rate = a[1].parse::<u32>().unwrap() * 1000;
    c.pol = Pol::V;
    c.roll_off = None;
    let mut fe = dbs_tbs::tbs5927::Tbs5927::open().expect("open");
    for p in &a[2..] {
        let n = p[1..].parse().unwrap_or(1);
        let d = match p.chars().next() {
            Some('c') => Diseqc::Committed(n),
            Some('u') => Diseqc::Uncommitted(n),
            Some('a') => Diseqc::ToneBurst(false),
            Some('b') => Diseqc::ToneBurst(true),
            _ => Diseqc::None,
        };
        let lnb = Lnb {
            diseqc: d,
            ..Lnb::default()
        };
        let t = std::time::Instant::now();
        match fe.tune(&lnb, &c) {
            Ok(s) => eprintln!(
                "{:<14} locked {} SNR {:.1} level {}% ({} ms)",
                d.label(),
                s.locked,
                s.snr_db,
                s.level_pct,
                t.elapsed().as_millis()
            ),
            Err(e) => eprintln!("{:<14} {e} ({} ms)", d.label(), t.elapsed().as_millis()),
        }
    }
}

#[cfg(not(windows))]
fn main() {}

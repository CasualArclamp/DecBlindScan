// made by CasualArclamp
//! Tune one carrier on the TBS 5927 and print the status each second.
//!
//! tune FREQ_MHZ SR_KSPS [V|H] [SECS]   (universal LNB)

#[cfg(windows)]
fn main() {
    use dbs_core::sim::SimFrontend;
    use dbs_core::{Frontend, Lnb, Pol};
    use dbs_tbs::tbs5927::Tbs5927;
    let a: Vec<String> = std::env::args().skip(1).collect();
    let f: f64 = a.first().and_then(|s| s.parse().ok()).unwrap_or(12_554.561);
    let sr: u32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(7_499);
    let pol = if a.get(2).is_some_and(|s| s.eq_ignore_ascii_case("h")) {
        Pol::H
    } else {
        Pol::V
    };
    let secs: u32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(10);
    // Any carrier works as a template; only frequency, polarisation and SR matter.
    let mut c = SimFrontend::default().sky()[0].clone();
    c.freq_khz = (f * 1000.0).round() as u32;
    c.symbol_rate = sr * 1000;
    c.pol = pol;
    c.roll_off = None;
    let mut fe = Tbs5927::open().expect("open the 5927");
    let t0 = std::time::Instant::now();
    let r = fe.tune(&Lnb::default(), &c);
    println!("tune {:.0} ms: {r:?}", t0.elapsed().as_secs_f64() * 1000.0);
    for _ in 0..secs {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let s = fe.signal().unwrap();
        println!(
            "lock {} SNR {:.1} dB margin {:.1} dB level {:.0} dBm {:.3} Mbit/s",
            s.locked,
            s.snr_db,
            s.margin_db,
            s.rf_level_dbm,
            s.ts_bitrate / 1e6
        );
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

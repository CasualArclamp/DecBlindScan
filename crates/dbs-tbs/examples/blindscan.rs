// made by CasualArclamp
//! Blind scan on the TBS 5927 without the GUI. Prints each event.
//!
//! blindscan [1|2] [START_MHZ] [STOP_MHZ] [V|H]   (universal LNB)

#[cfg(windows)]
fn main() {
    use dbs_core::{BlindMode, Frontend, Lnb, Pol, ScanEvent, ScanRange};
    use dbs_tbs::tbs5927::Tbs5927;
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mode = if a.first().is_some_and(|s| s == "1") {
        BlindMode::Frequencies
    } else {
        BlindMode::Device
    };
    let mhz = |i: usize, d: u32| a.get(i).and_then(|s| s.parse::<u32>().ok()).unwrap_or(d) * 1000;
    let pol = if a.get(3).is_some_and(|s| s.eq_ignore_ascii_case("h")) {
        Pol::H
    } else {
        Pol::V
    };
    let range = ScanRange {
        start_khz: mhz(1, 11_700),
        stop_khz: mhz(2, 12_750),
        pol,
    };
    let mut fe = Tbs5927::open().expect("open the 5927");
    let t0 = std::time::Instant::now();
    let r = fe.blind_scan(&Lnb::default(), &range, mode, &mut |e| {
        match e {
            ScanEvent::Found(c) => println!(
                "{:6.1} s FOUND {:.3} {} SR {} {}/{} {:?} SNR {:.1} dB {:.0} dBm inv {} lock {:?} ms",
                t0.elapsed().as_secs_f32(),
                c.freq_mhz(),
                c.pol.letter(),
                c.symbol_rate,
                c.modulation.label(),
                c.fec.map_or("-", |f| f.label()),
                c.coding,
                c.snr_db,
                c.rf_level_dbm,
                c.inverted,
                c.lock_ms
            ),
            ScanEvent::Log(s) => println!("{:6.1} s {s}", t0.elapsed().as_secs_f32()),
            _ => {}
        }
        true
    });
    println!("{:.1} s done: {r:?}", t0.elapsed().as_secs_f32());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

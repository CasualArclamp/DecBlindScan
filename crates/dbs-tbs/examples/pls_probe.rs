// made by CasualArclamp
//! Tune a carrier, then change the PL scrambling code and time how fast
//! the stream lock (PDELSTATUS1 bit 1) goes and comes back, with no new
//! acquisition. Shows the cost of one code in a code search. Then a code
//! search after a wrong code (Gold 777), as on a scrambled carrier.
//!
//! pls_probe FREQ_MHZ SR_KSPS [V|H]

#[cfg(windows)]
fn main() {
    use dbs_core::sim::SimFrontend;
    use dbs_core::{Frontend, Lnb, PlScrambling, Pol};
    use dbs_tbs::tbs5927::Tbs5927;
    use std::time::Instant;
    let a: Vec<String> = std::env::args().skip(1).collect();
    let f: f64 = a.first().and_then(|s| s.parse().ok()).unwrap_or(12_406.936);
    let sr: u32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(49_085);
    let pol = if a.get(2).is_some_and(|s| s.eq_ignore_ascii_case("h")) {
        Pol::H
    } else {
        Pol::V
    };
    let mut c = SimFrontend::default().sky()[0].clone();
    c.freq_khz = (f * 1000.0).round() as u32;
    c.symbol_rate = sr * 1000;
    c.pol = pol;
    c.roll_off = None;
    let mut fe = Tbs5927::open().expect("open the 5927");
    fe.set_pls(None).unwrap();
    let s = fe.tune(&Lnb::default(), &c).expect("tune");
    eprintln!("locked {} SNR {:.1}", s.locked, s.snr_db);
    for (name, pls) in [
        ("gold 5 (wrong)", Some(PlScrambling::Gold(5))),
        ("default", None),
        ("gold 777 (wrong)", Some(PlScrambling::Gold(777))),
        ("root 1 (right)", Some(PlScrambling::Root(1))),
    ] {
        let t0 = Instant::now();
        fe.set_pls(pls).unwrap();
        let tw = t0.elapsed().as_millis();
        let mut trace = Vec::new();
        while t0.elapsed().as_millis() < 600 {
            let p = fe.peek(0xF369).unwrap();
            let d = fe.peek(0xF212).unwrap();
            trace.push(format!(
                "{}:{}{}",
                t0.elapsed().as_millis(),
                (d & 0x08 != 0) as u8,
                (p & 0x02 != 0) as u8
            ));
        }
        eprintln!("{name}: write {tw} ms | t:demod,stream {}", trace.join(" "));
    }
    use dbs_core::ScanRange;
    fe.set_pls(Some(PlScrambling::Gold(777))).unwrap();
    let range = ScanRange {
        start_khz: c.freq_khz - 5_000,
        stop_khz: c.freq_khz + 5_000,
        pol,
    };
    let t0 = Instant::now();
    let r = fe.pls_search(
        &Lnb::default(),
        &range,
        1_000_000,
        &mut [3u32, 5, 7, 9, 11, 0].into_iter(),
        &mut |code| {
            eprintln!("{} ms: try Gold {code}", t0.elapsed().as_millis());
            true
        },
    );
    match r {
        Ok(Some((c, pls))) => eprintln!(
            "found {} with {pls:?} in {} ms",
            c.short_name(),
            t0.elapsed().as_millis()
        ),
        Ok(None) => eprintln!("no code found"),
        Err(e) => eprintln!("error: {e}"),
    }
}

#[cfg(not(windows))]
fn main() {}

// made by CasualArclamp
//! Tune a carrier, then read the transport stream from the BDA receiver
//! filter's output pin. Prints rate, sync and the PIDs seen.
//!
//! ts_probe FREQ_MHZ SR_KSPS [V|H] [SECS] [OUT.ts]

#[cfg(windows)]
fn main() {
    use dbs_core::sim::SimFrontend;
    use dbs_core::{Frontend, Lnb, Pol};
    use dbs_tbs::ks::{self, KsFilter};
    use dbs_tbs::tbs5927::Tbs5927;
    use dbs_tbs::tspin::TsPin;
    use std::collections::BTreeMap;
    use std::io::Write;
    let a: Vec<String> = std::env::args().skip(1).collect();
    let f: f64 = a.first().and_then(|s| s.parse().ok()).unwrap_or(12_554.561);
    let sr: u32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(7_499);
    let pol = if a.get(2).is_some_and(|s| s.eq_ignore_ascii_case("h")) {
        Pol::H
    } else {
        Pol::V
    };
    let secs: f32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(5.0);
    let mut out = a
        .get(4)
        .map(|p| std::fs::File::create(p).expect("out file"));
    let mut c = SimFrontend::default().sky()[0].clone();
    c.freq_khz = (f * 1000.0).round() as u32;
    c.symbol_rate = sr * 1000;
    c.pol = pol;
    c.roll_off = None;
    let mut fe = Tbs5927::open().expect("open the 5927");
    let s = fe.tune(&Lnb::default(), &c).expect("tune");
    eprintln!("locked {} SNR {:.1}", s.locked, s.snr_db);
    // TS_REGS="F351=23,F370=F8": demod writes before the stream starts.
    if let Ok(list) = std::env::var("TS_REGS") {
        for kv in list.split(',').filter(|x| !x.is_empty()) {
            let (k, v) = kv.split_once('=').expect("REG=VAL");
            let (k, v) = (
                u16::from_str_radix(k, 16).unwrap(),
                u8::from_str_radix(v, 16).unwrap(),
            );
            let old = fe.peek(k).unwrap();
            fe.poke(k, v).unwrap();
            eprintln!(
                "{k:04X}: {old:02X} -> {v:02X} (reads {:02X})",
                fe.peek(k).unwrap_or(0xEE)
            );
        }
    }
    let raw = std::env::var("TS_RAW").is_ok();
    let find = |cat| {
        ks::interfaces(&cat)
            .into_iter()
            .find(|p| p.to_ascii_lowercase().contains("pid_5927"))
            .expect("filter")
    };
    let tuner = KsFilter::open(&find(ks::KSCATEGORY_BDA_NETWORK_TUNER)).expect("tuner filter");
    let recv =
        KsFilter::open(&find(ks::KSCATEGORY_BDA_RECEIVER_COMPONENT)).expect("receiver filter");
    let mut pin = match TsPin::open(tuner, recv) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("pins: {e}");
            return;
        }
    };
    eprintln!("pin running");
    // TS_REGS_AFTER: demod writes after the pins run (the driver writes
    // some TS output registers when the stream starts).
    if let Ok(list) = std::env::var("TS_REGS_AFTER") {
        for kv in list.split(',').filter(|x| !x.is_empty()) {
            let (k, v) = kv.split_once('=').expect("REG=VAL");
            let (k, v) = (
                u16::from_str_radix(k, 16).unwrap(),
                u8::from_str_radix(v, 16).unwrap(),
            );
            fe.poke(k, v).unwrap();
        }
    }
    let t0 = std::time::Instant::now();
    let (mut bytes, mut bufs) = (0usize, 0usize);
    let mut pids: BTreeMap<u16, usize> = BTreeMap::new();
    let mut buf = Vec::new();
    let mut al = dbs_core::ts::TsAligner::default();
    let mut cc = dbs_core::ts::CcCheck::default();
    let mut packets = 0usize;
    // TS_DUMP=1: the TS output registers, once a second, while it runs.
    let dump = std::env::var("TS_DUMP").is_ok();
    let mut next_dump = 0.0f32;
    while t0.elapsed().as_secs_f32() < secs {
        if dump && t0.elapsed().as_secs_f32() >= next_dump {
            next_dump += 1.0;
            let regs = [
                0xF350u16, 0xF351, 0xF360, 0xF370, 0xF371, 0xF373, 0xF374, 0xF380, 0xF381,
            ];
            let v: Vec<String> = regs
                .iter()
                .map(|&r| format!("{r:04X}={:02X}", fe.peek(r).unwrap_or(0xEE)))
                .collect();
            eprintln!(
                "{:.1} s: {} | {bytes} bytes",
                t0.elapsed().as_secs_f32(),
                v.join(" ")
            );
        }
        match pin.read(&mut buf, 1000) {
            Ok(0) => eprintln!("{:.1} s: no data", t0.elapsed().as_secs_f32()),
            Ok(n) => {
                bufs += 1;
                bytes += n;
                if let Some(o) = out.as_mut()
                    && (!raw || buf.iter().any(|&b| b != 0))
                {
                    o.write_all(&buf).unwrap();
                }
                for p in al.push(&buf) {
                    cc.check(&p);
                    *pids.entry(dbs_core::ts::pid(&p)).or_default() += 1;
                    packets += 1;
                }
            }
            Err(e) => {
                eprintln!("read: {e}");
                break;
            }
        }
    }
    let t = t0.elapsed().as_secs_f64();
    eprintln!(
        "{bufs} buffers ({bytes} bytes), {packets} packets, {:.3} Mbit/s, {} bytes skipped, {} CC gaps",
        packets as f64 * 188.0 * 8.0 / t / 1e6,
        al.skipped,
        cc.errors
    );
    let mut v: Vec<_> = pids.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    for (pid, n) in v.iter().take(20) {
        eprintln!("  PID {pid:#06x} {n}");
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

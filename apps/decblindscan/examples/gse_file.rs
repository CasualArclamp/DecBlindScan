// made by CasualArclamp
//! Find BBFRAMEs in a raw byte file (a 5927 or EBSpro raw capture) by their
//! BBHEADER CRC-8, decode GSE in each stream (ISI), and report the IP found.
//! Optional: write the IP packets to a pcap file.
//!
//! gse_file IN.bin [OUT.pcap]

use std::collections::{BTreeMap, HashMap};

use decsat_gse::GseIp;

fn crc8(b: &[u8]) -> u8 {
    let mut c = 0u8;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0xD5
            } else {
                c << 1
            };
        }
    }
    c
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let d = std::fs::read(&a[0]).expect("read");
    let mut pcap = a
        .get(1)
        .map(|p| decsat_ip::PcapWriter::create(std::path::Path::new(p)).expect("pcap"));
    let mut per_isi: HashMap<u8, (GseIp, u64, u64)> = HashMap::new();
    let mut protos: BTreeMap<&'static str, u64> = BTreeMap::new();
    let mut ports: HashMap<(u8, u16), u64> = HashMap::new();
    let mut hosts: HashMap<String, u64> = HashMap::new();
    let (mut i, mut frames, mut ip_total) = (0usize, 0u64, 0u64);
    let mut out = Vec::new();
    while i + 10 <= d.len() {
        let h = &d[i..i + 10];
        if h[0] >> 6 != 1 || crc8(&h[..9]) != h[9] {
            i += 1;
            continue;
        }
        let dfl = u16::from_be_bytes([h[4], h[5]]) as usize / 8;
        if dfl == 0 || dfl > 7274 || i + 10 + dfl > d.len() {
            i += 1;
            continue;
        }
        frames += 1;
        let key = if std::env::var("PER_ISI").is_ok() {
            h[1]
        } else {
            0
        };
        let e = per_isi.entry(key).or_insert_with(|| (GseIp::new(), 0, 0));
        e.1 += 1;
        out.clear();
        e.0.bbframe(&d[i..i + 10 + dfl], &mut out);
        e.2 += out.len() as u64;
        for p in &out {
            ip_total += 1;
            *protos.entry(p.info.protocol_name()).or_default() += 1;
            if let Some((s, t)) = p.info.ports {
                *ports.entry((p.info.protocol, s.min(t))).or_default() += 1;
            }
            *hosts
                .entry(format!("{} -> {}", p.info.src, p.info.dst))
                .or_default() += 1;
            if let Some(w) = pcap.as_mut() {
                let _ = w.write(std::time::SystemTime::now(), &p.data);
            }
        }
        i += 10 + dfl;
    }
    println!("{frames} frames, {ip_total} IP packets");
    let mut isis: Vec<_> = per_isi.iter().collect();
    isis.sort_by_key(|x| std::cmp::Reverse(x.1.1));
    for (isi, (g, n, ip)) in isis.iter().take(12) {
        println!(
            "  ISI {isi:3}: {n} frames, {ip} IP, variant {:?}",
            g.source()
        );
    }
    println!("protocols {protos:?}");
    let mut v: Vec<_> = ports.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    println!("ports {:?}", &v[..v.len().min(12)]);
    let mut v: Vec<_> = hosts.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    for (h, n) in v.iter().take(10) {
        println!("  {n:6} {h}");
    }
}

// made by CasualArclamp
//! First lock on the TBS 5927 from our own code: tune STV6120 tuner 1 to one
//! IF and start the STV0910 blind search (DMDISTATE 0x00) on path 2.
//! Register facts: docs/research/tbs-bda-and-stv0910.md sections 4.4-5.4.
//!
//! lock_probe IF_KHZ [SR_GUESS_KSPS] [CUTOFF_MHZ] [V|H] [22k:0|1]

#[cfg(windows)]
fn main() {
    use dbs_tbs::qbox::{Qbox, STV0910_ADDR as D};
    use dbs_tbs::stv6120::{self, ADDR as T, TUNER1};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    const MCLK: f64 = 135e6;
    let a: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, d: u32| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let if_khz = num(0, 1_954_561);
    let sr_guess = num(1, 7_500);
    let cutoff = num(2, 10);
    let h = a.get(3).is_some_and(|s| s.eq_ignore_ascii_case("h"));
    let tone = num(4, 1) == 1;

    let q = Qbox::open("pid_5927").expect("open the 5927");
    let w = |reg: u16, v: u8| q.write_regs(D, reg, &[v]).unwrap();
    let r = |reg: u16| q.read_reg(D, reg).unwrap();
    q.set_lnb_power(Some(if h { 18 } else { 13 })).unwrap();
    q.set_22k(tone).unwrap();
    sleep(Duration::from_millis(300));

    // Stop the demod before the tuner changes.
    w(0xF216, 0x5C);
    let rpt = 0x34;
    w(0xF12A, (rpt & !0x86) | 0x80);
    let mut t = [0u8; 7];
    q.read_regs8(T, TUNER1, &mut t).unwrap();
    let lo = stv6120::lo_khz(t);
    assert!(
        t != [0xFF; 7] && (250_000..=2_500_000).contains(&lo) && t[6] & 0x06 == 0,
        "tuner block {t:02x?}"
    );
    let nt = stv6120::lo_regs(t, if_khz, cutoff);
    q.write_regs8(T, TUNER1, &nt).unwrap();
    let cal = q.read_reg8(T, TUNER1 + 6).unwrap();
    w(0xF12A, rpt);
    eprintln!(
        "tuner 1 {} kHz -> {} kHz (cal {cal:#04x}), cutoff {cutoff} MHz",
        lo, if_khz
    );

    // AGC1 running.
    w(0xF206, r(0xF206) & 0x7F);
    // Automatic roll-off; DVB-S2 + DVB-S + scan + carrier autoscan.
    w(0xF210, r(0xF210) & 0x7F);
    w(0xF214, r(0xF214) | 0xF0);
    w(0xF216, 0x1F);
    w(0xF238, 0x46);
    // Carrier search range +-(cutoff) MHz: (kHz << 16) / (mclk/1000).
    let cfr = ((cutoff as i64 * 1000) << 16) / 135_000;
    let cfr = cfr.min(0x7FFF) as i16;
    q.write_regs(D, 0xF242, &cfr.to_be_bytes()).unwrap();
    q.write_regs(D, 0xF246, &(-cfr).to_be_bytes()).unwrap();
    q.write_regs(D, 0xF248, &[0, 0]).unwrap();
    // Symbol rate start and limits (SFR16 = SR * 65536 / mclk).
    let sfr = |ksps: f64| ((ksps * 1000.0 * 65536.0 / MCLK).round() as u16).min(0x7FFF);
    q.write_regs(D, 0xF25E, &sfr(f64::from(sr_guess)).to_be_bytes())
        .unwrap();
    q.write_regs(
        D,
        0xF260,
        &sfr(f64::from(cutoff) * 2000.0 * 1.1).to_be_bytes(),
    )
    .unwrap();
    q.write_regs(D, 0xF262, &sfr(1000.0).to_be_bytes()).unwrap();
    eprintln!(
        "DEMOD {:#04x} DMDCFGMD {:#04x} CFRUP {:04x} SFRINIT/UP/LOW {:02x?}",
        r(0xF210),
        r(0xF214),
        cfr,
        {
            let mut b = [0u8; 6];
            q.read_regs(D, 0xF25E, &mut b).unwrap();
            b
        }
    );
    w(0xF216, 0x00);
    let t0 = Instant::now();
    let mut last = (0u8, 0u8);
    while t0.elapsed() < Duration::from_secs(4) {
        let mut s = [0u8; 2];
        q.read_regs(D, 0xF212, &mut s).unwrap();
        let st = r(0xF21B);
        if (s[0], st) != last {
            println!(
                "{:5} ms DSTATUS {:#04x} DMDSTATE {:#04x}",
                t0.elapsed().as_millis(),
                s[0],
                st
            );
            last = (s[0], st);
        }
        if s[0] & 0x08 != 0 {
            break;
        }
    }
    sleep(Duration::from_millis(300));
    let (mut pl, mut da) = (0f64, 0f64);
    for _ in 0..16 {
        let mut b = [0u8; 6];
        q.read_regs(D, 0xF280, &mut b).unwrap();
        da += f64::from(u16::from_be_bytes([b[0], b[1]]));
        pl += f64::from(u16::from_be_bytes([b[4], b[5]]));
    }
    println!("NNOSPLHT {:.0} NNOSDATAT {:.0}", pl / 16.0, da / 16.0);
    let mut ag = [0u8; 2];
    q.read_regs(D, 0xF20E, &mut ag).unwrap();
    let mut tn = [0u8; 4];
    q.read_regs(D, 0xF2E0, &mut tn).unwrap();
    let mut dm = [0u8; 16];
    q.read_regs(D, 0xF210, &mut dm).unwrap();
    println!("F224 SPECINV_DEMOD {:#04x}", r(0xF224));
    println!(
        "AGCIQIN {} TNRCFG F2E0.. {tn:02x?} F210.. {dm:02x?}",
        u16::from_be_bytes(ag)
    );
    let mut mods = std::collections::BTreeMap::new();
    let mut isis = std::collections::BTreeSet::new();
    for _ in 0..30 {
        *mods.entry(r(0xF211) >> 2).or_insert(0) += 1;
        let mut m = [0u8; 2];
        q.read_regs(D, 0xF360, &mut m).unwrap();
        isis.insert(m[1]);
    }
    println!("modcods {mods:?} matype2 seen {}", isis.len());
    let mut tg = [0u8; 3];
    q.read_regs(D, 0xF268, &mut tg).unwrap();
    let tmg = (i32::from_be_bytes([tg[0], tg[1], tg[2], 0]) >> 8) as f64;
    let mut sf = [0u8; 4];
    q.read_regs(D, 0xF264, &mut sf).unwrap();
    let sr0 = f64::from(u32::from_be_bytes(sf)) * MCLK / 4_294_967_296.0;
    let sr = sr0 + sr0 * tmg / 536_870_912.0;
    println!("SR raw {:.1} kS/s, TMGREG {tmg}", sr0 / 1000.0);
    let mut c = [0u8; 2];
    q.read_regs(D, 0xF24C, &mut c).unwrap();
    let off_khz = f64::from(i16::from_be_bytes(c)) * 135_000.0 / 65536.0;
    let mc = r(0xF211);
    let mut ma = [0u8; 2];
    q.read_regs(D, 0xF360, &mut ma).unwrap();
    println!(
        "SR {:.1} kS/s, carrier offset {off_khz:.0} kHz, DMDMODCOD {mc:#04x} (modcod {} type {}), TMGOBS {:#04x}, MATYPE {:02x?}, PDELSTATUS1 {:#04x}",
        sr / 1000.0,
        (mc >> 2) & 0x1F,
        mc & 3,
        r(0xF26D),
        ma,
        r(0xF369)
    );
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

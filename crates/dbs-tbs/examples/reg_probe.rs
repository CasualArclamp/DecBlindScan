// made by CasualArclamp
//! Register access checks on the TBS 5927, one step a run:
//!
//! reg_probe mid          read the STV0910 chip ID (0xF100, expect 0x51)
//! reg_probe loop N       N 1-byte reads, with the time of each
//! reg_probe read LEN     one read of LEN registers from 0xF200
//! reg_probe write        write-and-restore IQCONST (0xF200)
//! reg_probe status       lock status of both demod paths

#[cfg(windows)]
fn main() {
    use dbs_tbs::qbox::{Qbox, STV0910_ADDR as D};
    use std::time::Instant;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let step = args.first().map_or("mid", String::as_str);
    let arg = |i: usize, d: usize| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    eprintln!("open");
    let q = Qbox::open("pid_5927").expect("open the 5927");
    match step {
        "mid" => {
            eprintln!("read MID");
            println!("MID 0xF100 = {:#04x}", q.read_reg(D, 0xF100).unwrap());
        }
        "loop" => {
            let n = arg(1, 10);
            for i in 0..n {
                let t = Instant::now();
                let v = q.read_reg(D, 0xF100);
                eprintln!("{i}: {v:?} {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
                if v.is_err() {
                    break;
                }
            }
        }
        "read" => {
            let len = arg(1, 8);
            let mut buf = vec![0u8; len];
            eprintln!("read {len} from 0xF200");
            let t = Instant::now();
            let r = q.read_regs(D, 0xF200, &mut buf);
            println!("{r:?} {:.2} ms {buf:02x?}", t.elapsed().as_secs_f64() * 1e3);
        }
        "write" => {
            let old = q.read_reg(D, 0xF200).unwrap();
            let new = old ^ 0x01;
            eprintln!("write {new:#04x}");
            q.write_regs(D, 0xF200, &[new]).unwrap();
            let back = q.read_reg(D, 0xF200).unwrap();
            eprintln!("restore {old:#04x}");
            q.write_regs(D, 0xF200, &[old]).unwrap();
            let restored = q.read_reg(D, 0xF200).unwrap();
            println!(
                "IQCONST {old:#04x} -> wrote {new:#04x}, read {back:#04x}, restored {restored:#04x}"
            );
        }
        "write2" => {
            // mode: "set" = KSPROPERTY Set, nlenth 0; "get1" = Get with a 1-byte read back.
            use dbs_tbs::ks::{KSPROPERTY_TYPE_GET, KSPROPERTY_TYPE_SET};
            let mode = args.get(1).map_or("set", String::as_str);
            let old = q.read_reg(D, 0xF200).unwrap();
            let new = old ^ 0x01;
            let w = |v: u8| {
                let mut rb = [0u8; 1];
                match mode {
                    "get1" => q.i2c_flags(D, &[0xF2, 0x00, v], &mut rb, KSPROPERTY_TYPE_GET),
                    _ => q.i2c_flags(D, &[0xF2, 0x00, v], &mut [], KSPROPERTY_TYPE_SET),
                }
            };
            eprintln!("write {new:#04x} ({mode})");
            let r = w(new);
            let back = q.read_reg(D, 0xF200).unwrap();
            eprintln!("restore {old:#04x}");
            let r2 = w(old);
            let restored = q.read_reg(D, 0xF200).unwrap();
            println!(
                "{mode}: {r:?}/{r2:?} IQCONST {old:#04x} -> wrote {new:#04x}, read {back:#04x}, restored {restored:#04x}"
            );
        }
        "tuner" => {
            // Open the STV0910 I2C repeater (P1_I2CRPT 0xF12A = 0xB8), read the
            // 25 STV6120 registers at 0xC0, close the repeater (0x3A).
            let rpt = q.read_reg(D, 0xF12A).unwrap();
            eprintln!("I2CRPT was {rpt:#04x}; open");
            q.write_regs(D, 0xF12A, &[(rpt & !0x86) | 0x80]).unwrap();
            let mut r = [0u8; 25];
            let res = q.read_regs8(0xC0, 0x00, &mut r);
            eprintln!("close");
            q.write_regs(D, 0xF12A, &[rpt]).unwrap();
            println!("{res:?} STV6120 00..18: {r:02x?}");
            println!("I2CRPT now {:#04x}", q.read_reg(D, 0xF12A).unwrap());
        }
        "dump" => {
            // reg_probe dump NAME: all STV0910 registers 0xF000-0xFFFF and the
            // STV6120 registers 0x00-0x18, to out/dump_NAME.txt (read only).
            let name = args.get(1).map_or("x", String::as_str);
            let mut text = String::new();
            let mut row = [0u8; 32];
            for base in (0xF000u32..0x1_0000).step_by(32) {
                q.read_regs(D, base as u16, &mut row).unwrap();
                text.push_str(&format!("{base:04X}"));
                for b in row {
                    text.push_str(&format!(" {b:02X}"));
                }
                text.push('\n');
            }
            // "dump NAME demod": demod only, no repeater (safe while another program runs).
            if args.get(2).is_some_and(|s| s == "demod") {
                std::fs::create_dir_all("out").unwrap();
                let path = format!("out/dump_{name}.txt");
                std::fs::write(&path, text).unwrap();
                println!("wrote {path}");
                return;
            }
            let rpt = q.read_reg(D, 0xF12A).unwrap();
            q.write_regs(D, 0xF12A, &[(rpt & !0x86) | 0x80]).unwrap();
            let mut t = [0u8; 25];
            let r = q.read_regs8(0xC0, 0x00, &mut t);
            q.write_regs(D, 0xF12A, &[rpt]).unwrap();
            r.unwrap();
            text.push_str("T00");
            for b in t {
                text.push_str(&format!(" {b:02X}"));
            }
            text.push('\n');
            std::fs::create_dir_all("out").unwrap();
            let path = format!("out/dump_{name}.txt");
            std::fs::write(&path, text).unwrap();
            println!("wrote {path}");
        }
        "lnb" => {
            // reg_probe lnb VOLTS SECS: LNB on through TBSACCESS, hold, then off.
            let volts = arg(1, 13) as u8;
            let secs = arg(2, 30) as u64;
            let r = q.set_lnb_power(Some(volts));
            eprintln!("LNB {volts} V: {r:?}; holding {secs} s");
            std::thread::sleep(std::time::Duration::from_secs(secs));
            let r = q.set_lnb_power(None);
            eprintln!("LNB off: {r:?}");
        }
        "lnbone" => {
            // reg_probe lnbone A|B|C: one LNB call, hold 20 s, all off.
            let r = match args.get(1).map_or("A", String::as_str) {
                "A" => q.tbs_access(0, 0, 3),
                "B" => q.tbs_access(0, 0, 2),
                "H" => q.tbs_access(0, 0, 1),
                _ => q.old_lnb_power(true, 0),
            };
            println!("on: {r:?}");
            std::thread::sleep(std::time::Duration::from_secs(20));
            println!(
                "off: {:?} {:?}",
                q.old_lnb_power(false, 0),
                q.tbs_access(0, 0, 0)
            );
        }
        "lnbvolts" => {
            let hold = || std::thread::sleep(std::time::Duration::from_secs(15));
            println!("1 on: {:?}", q.tbs_access(0, 0, 3));
            hold();
            println!("2 18 V: {:?}", q.tbs_access(0, 0, 1));
            hold();
            println!("3 13 V: {:?}", q.tbs_access(0, 0, 2));
            hold();
            println!("off: {:?}", q.tbs_access(0, 0, 0));
        }
        "tone" => {
            // reg_probe tone [13|18]
            let hold = || std::thread::sleep(std::time::Duration::from_secs(15));
            let v = if arg(1, 13) == 18 { 1 } else { 2 };
            println!(
                "on, mode {v}: {:?} {:?}",
                q.tbs_access(0, 0, 3),
                q.tbs_access(0, 0, v)
            );
            println!("1 22k on: {:?}", q.set_22k(true));
            hold();
            println!("2 22k off: {:?}", q.set_22k(false));
            hold();
            println!("3 22k on: {:?}", q.set_22k(true));
            hold();
            println!("off: {:?} {:?}", q.set_22k(false), q.tbs_access(0, 0, 0));
        }
        "lnbtry" => {
            let now = || {
                let t = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs();
                format!("{:02}:{:02}:{:02}", t / 3600 % 24, t / 60 % 60, t % 60)
            };
            let hold = || std::thread::sleep(std::time::Duration::from_secs(10));
            println!(
                "{} A: TBSACCESS mode ON (3): {:?}",
                now(),
                q.tbs_access(0, 0, 3)
            );
            hold();
            println!(
                "{} B: then TBSACCESS 13 V (2): {:?}",
                now(),
                q.tbs_access(0, 0, 2)
            );
            hold();
            println!(
                "{} C: old ID 4 LNB_POWER 1: {:?}",
                now(),
                q.old_lnb_power(true, 0)
            );
            hold();
            println!(
                "{} off: {:?} {:?}",
                now(),
                q.old_lnb_power(false, 0),
                q.tbs_access(0, 0, 0)
            );
        }
        "status" => {
            for (name, base) in [("path 0xF2xx", 0xF200u16), ("path 0xF4xx", 0xF400)] {
                let r = |o: u16| q.read_reg(D, base + o).unwrap();
                println!(
                    "{name}: DMDMODCOD {:#04x} DSTATUS {:#04x} DMDISTATE {:#04x} DMDSTATE {:#04x} AGCIQIN {:#04x}{:02x}",
                    r(0x11),
                    r(0x12),
                    r(0x16),
                    r(0x1B),
                    r(0x0E),
                    r(0x0F)
                );
            }
        }
        _ => eprintln!("unknown step"),
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

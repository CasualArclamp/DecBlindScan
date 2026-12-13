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

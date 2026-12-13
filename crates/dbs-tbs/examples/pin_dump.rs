// made by CasualArclamp
//! Hex dump of pin 0's data ranges, mediums and interfaces on the 5927 filters.

#[cfg(windows)]
fn main() {
    use dbs_tbs::ks::{self, KsFilter, KsProperty};
    use windows_sys::core::GUID;
    const PIN_SET: GUID = GUID::from_u128(0x8c134960_51ad_11cf_878a_94f801c10000);
    for cat in [
        ks::KSCATEGORY_BDA_NETWORK_TUNER,
        ks::KSCATEGORY_BDA_RECEIVER_COMPONENT,
    ] {
        let path = ks::interfaces(&cat)
            .into_iter()
            .find(|p| p.to_ascii_lowercase().contains("pid_5927"))
            .unwrap();
        let f = KsFilter::open(&path).unwrap();
        println!("== {}", ks::guid_string(&cat));
        let q = |id: u32, pin: u32, buf: &mut Vec<u8>| {
            let mut req = ks::as_bytes(&KsProperty {
                set: PIN_SET,
                id,
                flags: 1,
            })
            .to_vec();
            req.extend_from_slice(&pin.to_le_bytes());
            req.extend_from_slice(&0u32.to_le_bytes());
            f.ioctl(&req, buf)
        };
        let mut b = vec![0u8; 4096];
        let n = q(1, 0, &mut b).map(|_| u32::from_le_bytes(b[..4].try_into().unwrap()));
        println!("CTYPES {n:?}");
        for pin in 0..n.unwrap_or(0) {
            println!(" pin {pin}");
            for (id, name) in [
                (0, "CINSTANCES"),
                (2, "DATAFLOW"),
                (3, "DATARANGES"),
                (5, "INTERFACES"),
                (6, "MEDIUMS"),
                (7, "COMMUNICATION"),
                (11, "CATEGORY"),
                (12, "NAME"),
            ] {
                let mut buf = vec![0u8; 4096];
                match q(id, pin, &mut buf) {
                    Ok(n) => {
                        println!("  {name}: {n} bytes");
                        for c in buf[..n].chunks(16) {
                            println!(
                                "     {}",
                                c.iter()
                                    .map(|b| format!("{b:02x}"))
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            );
                        }
                    }
                    Err(e) => println!("  {name}: {e}"),
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn main() {}

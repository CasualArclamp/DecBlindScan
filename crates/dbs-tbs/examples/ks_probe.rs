// made by CasualArclamp
//! Read-only probe: list the BDA filters and the property sets that each supports.
//! For each set, list the property ids 0..63 that answer BASICSUPPORT.
//!
//! cargo run -p dbs-tbs --example ks_probe

#[cfg(windows)]
fn main() {
    use dbs_tbs::ks::*;
    for (name, cat) in [
        ("tuner", KSCATEGORY_BDA_NETWORK_TUNER),
        ("receiver", KSCATEGORY_BDA_RECEIVER_COMPONENT),
    ] {
        for path in interfaces(&cat) {
            println!("[{name}] {path}");
            let f = match KsFilter::open(&path) {
                Ok(f) => f,
                Err(e) => {
                    println!("  open failed: {e}");
                    continue;
                }
            };
            match f.property_sets() {
                Ok(sets) => {
                    for s in sets {
                        let mut ids = Vec::new();
                        for id in 0..64u32 {
                            for topo in [0, KSPROPERTY_TYPE_TOPOLOGY] {
                                let req = KsProperty {
                                    set: s,
                                    id,
                                    flags: KSPROPERTY_TYPE_BASICSUPPORT | topo,
                                };
                                // KSP_NODE: KSPROPERTY + node id + reserved.
                                let mut bytes = as_bytes(&req).to_vec();
                                if topo != 0 {
                                    bytes.extend_from_slice(&[0u8; 8]);
                                }
                                let mut out = [0u8; 64];
                                match f.ioctl(&bytes, &mut out) {
                                    Ok(_) => {
                                        ids.push(if topo != 0 {
                                            format!("{id}n")
                                        } else {
                                            id.to_string()
                                        });
                                        break;
                                    }
                                    Err(e) if e.raw_os_error() == Some(234) => {
                                        ids.push(format!("{id}+"));
                                        break;
                                    }
                                    Err(_) => {}
                                }
                            }
                        }
                        println!("  set {}  ids [{}]", guid_string(&s), ids.join(" "));
                    }
                }
                Err(e) => println!("  SETSUPPORT failed: {e}"),
            }
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

// made by CasualArclamp
//! Read-only: the pin instance counts (KSPROPERTY_PIN_CINSTANCES) of the
//! TBS tuner and receiver filters. Shows a pin that another handle holds.

#[cfg(windows)]
fn main() {
    use dbs_tbs::ks::{self, KSPROPERTY_TYPE_GET, KsFilter, KsProperty};
    use windows_sys::core::GUID;
    const PIN_SET: GUID = GUID::from_u128(0x8C134960_51AD_11CF_878A_94F801C10000);
    for (name, cat) in [
        ("tuner", ks::KSCATEGORY_BDA_NETWORK_TUNER),
        ("receiver", ks::KSCATEGORY_BDA_RECEIVER_COMPONENT),
    ] {
        for path in ks::interfaces(&cat)
            .into_iter()
            .filter(|p| p.to_ascii_lowercase().contains("vid_734c"))
        {
            let f = KsFilter::open(&path).expect("open filter");
            for pin in 0..4u32 {
                let req = KsProperty {
                    set: PIN_SET,
                    id: 0,
                    flags: KSPROPERTY_TYPE_GET,
                };
                let mut input = ks::as_bytes(&req).to_vec();
                input.extend_from_slice(&pin.to_le_bytes());
                input.extend_from_slice(&0u32.to_le_bytes());
                let mut out = [0u8; 8];
                match f.ioctl(&input, &mut out) {
                    Ok(_) => println!(
                        "{name} pin {pin}: possible {} current {}",
                        u32::from_le_bytes(out[0..4].try_into().unwrap()),
                        u32::from_le_bytes(out[4..8].try_into().unwrap())
                    ),
                    Err(e) => println!("{name} pin {pin}: {e}"),
                }
                // KSPROPERTY_PIN_MEDIUMS: KSMULTIPLE_ITEM, then KSIDENTIFIERs.
                let req = KsProperty {
                    set: PIN_SET,
                    id: 6,
                    flags: KSPROPERTY_TYPE_GET,
                };
                let mut input = ks::as_bytes(&req).to_vec();
                input.extend_from_slice(&pin.to_le_bytes());
                input.extend_from_slice(&0u32.to_le_bytes());
                let mut out = [0u8; 8 + 24 * 4];
                if let Ok(n) = f.ioctl(&input, &mut out) {
                    let count = u32::from_le_bytes(out[4..8].try_into().unwrap()) as usize;
                    for k in 0..count.min(4) {
                        let m = &out[8 + 24 * k..8 + 24 * (k + 1)];
                        let g = u128::from_le_bytes(m[..16].try_into().unwrap());
                        println!(
                            "  medium {k}: set {g:032x} (raw LE) id {:08x} flags {:08x} ({n} bytes)",
                            u32::from_le_bytes(m[16..20].try_into().unwrap()),
                            u32::from_le_bytes(m[20..24].try_into().unwrap())
                        );
                    }
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn main() {}

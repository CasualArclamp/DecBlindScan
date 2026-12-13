// made by CasualArclamp
//! Find how the QBOX I2C property (ID 10) works: read STV0910 MID (0xF100, expect 0x51).
//! It writes only the 2-byte register address, then reads 1 byte.
//!
//! cargo run -p dbs-tbs --example i2c_probe

#[cfg(windows)]
fn main() {
    use dbs_tbs::ks::*;
    use windows_sys::core::GUID;
    const QBOX: GUID = GUID::from_u128(0xc6efe5eb_855a_4f1b_b7aa_87b5e1dc4113);
    let path = interfaces(&KSCATEGORY_BDA_NETWORK_TUNER)
        .into_iter()
        .find(|p| p.contains("pid_5927"))
        .expect("no TBS 5927 tuner filter");
    let f = KsFilter::open(&path).expect("open the tuner filter");

    // KSPROPERTY_DESCRIPTION: AccessFlags, DescriptionSize, ...
    let req = KsProperty {
        set: QBOX,
        id: 10,
        flags: KSPROPERTY_TYPE_BASICSUPPORT,
    };
    let mut d = [0u8; 64];
    match f.ioctl(as_bytes(&req), &mut d) {
        Ok(n) => println!(
            "BASICSUPPORT id 10: {n} bytes, access flags {:#x}",
            u32::from_le_bytes(d[0..4].try_into().unwrap())
        ),
        Err(e) => println!("BASICSUPPORT id 10: {e}"),
    }

    for flags in [KSPROPERTY_TYPE_GET, KSPROPERTY_TYPE_SET] {
        for chip in [0x68u8, 0xD0] {
            // QBOX_I2CACCESS_CMD: chip_add, data[128], nbdata, outbuffer[128], nlenth.
            let mut cmd = [0u8; 259];
            cmd[0] = chip;
            cmd[1] = 0xF1;
            cmd[2] = 0x00;
            cmd[129] = 2;
            cmd[258] = 1;
            let req = KsProperty {
                set: QBOX,
                id: 10,
                flags,
            };
            // IKsPropertySet passes the instance data after the KSPROPERTY in the
            // input buffer, and the property data as the output buffer.
            let mut input = as_bytes(&req).to_vec();
            input.extend_from_slice(&cmd);
            let mut out = cmd;
            let r = f.ioctl(&input, &mut out);
            let kind = if flags == KSPROPERTY_TYPE_GET {
                "GET"
            } else {
                "SET"
            };
            match r {
                Ok(n) => println!(
                    "{kind} chip {chip:#04x}: {n} bytes, out[0..4] {:02x?}, data[0..4] {:02x?}, nlenth {}",
                    &out[130..134],
                    &out[1..5],
                    out[258]
                ),
                Err(e) => println!("{kind} chip {chip:#04x}: {e}"),
            }
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

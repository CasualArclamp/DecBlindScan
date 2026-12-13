// made by CasualArclamp
//! Print the TBS tuner filters and the demod chip id (MID, 0xF100) of the 5927.
#[cfg(windows)]
fn main() {
    for p in dbs_tbs::ks::interfaces(&dbs_tbs::ks::KSCATEGORY_BDA_NETWORK_TUNER) {
        println!("{p}");
    }
    let t = dbs_tbs::tbs5927::Tbs5927::open().expect("open");
    println!("MID {:02X}", t.peek(0xF100).unwrap());
}
#[cfg(not(windows))]
fn main() {}

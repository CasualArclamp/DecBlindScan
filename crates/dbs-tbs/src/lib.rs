// made by CasualArclamp
//! TBS BDA receivers on Windows. The calls go straight to the driver with
//! IOCTL_KS_PROPERTY, so there is no DirectShow graph and no StreamReader.dll.

pub mod avl62x1;
#[cfg(windows)]
pub mod ks;
#[cfg(windows)]
pub mod qbox;
pub mod stv6120;
#[cfg(windows)]
pub mod tbs5927;
#[cfg(windows)]
pub mod tbs5927se;
#[cfg(windows)]
pub mod tspin;

/// Open the first TBS box: a 5927 (STV0910), else a 5927SE (AVL6261A).
#[cfg(windows)]
pub fn open_any() -> Result<Box<dyn dbs_core::Frontend>, String> {
    match tbs5927::Tbs5927::open() {
        Ok(t) => Ok(Box::new(t)),
        Err(e5927) if tbs5927se::present() => tbs5927se::Tbs5927Se::open()
            .map(|t| Box::new(t) as Box<dyn dbs_core::Frontend>)
            .map_err(|e| format!("TBS 5927SE: {e} (5927 search: {e5927})")),
        Err(e) => Err(format!("TBS 5927: {e}")),
    }
}

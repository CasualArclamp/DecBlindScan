// made by CasualArclamp
//! TBS BDA receivers on Windows. The calls go straight to the driver with
//! IOCTL_KS_PROPERTY, so there is no DirectShow graph and no StreamReader.dll.

#[cfg(windows)]
pub mod ks;
#[cfg(windows)]
pub mod qbox;
pub mod stv6120;
#[cfg(windows)]
pub mod tbs5927;
#[cfg(windows)]
pub mod tspin;

// made by CasualArclamp
//! TBS "QBOX" USB receivers (TBS 5925, 5927 and others) through the vendor
//! property set on the tuner filter.
//!
//! Property set and IDs: crazycat69/AltBDA2 `qboxbda.h`. Found on the 5927
//! with `examples/ks_probe.rs`: the filter supports IDs 0-7, 9-12, 15, 16, 18-21.
//!
//! I2C access (ID 10), as measured on the 5927 (driver 1.0.0.7) on 2026-12-13:
//! `QBOX_I2CACCESS_CMD` goes as both the instance data and the output buffer.
//! `chip_add` is the 8-bit (write) address: STV0910 = 0xD0.
//! - Read: a **Get**. The driver writes `data[0..nbdata]` (the register
//!   address), then reads `nlenth` bytes into `outbuffer`.
//! - Write: a **Set** with `nlenth` 0.
//! - Each call takes about 12 ms, for 1 to 32 bytes. 64 bytes blocks the driver.

use std::io;

use windows_sys::core::GUID;

use crate::ks::{self, KSPROPERTY_TYPE_GET, KSPROPERTY_TYPE_SET, KsFilter, KsProperty};

/// KSPROPERTYSET_QBOXControl (AltBDA2 `qboxbda.h`).
pub const QBOX_SET: GUID = GUID::from_u128(0xc6efe5eb_855a_4f1b_b7aa_87b5e1dc4113);
pub const ID_I2C_ACCESS: u32 = 10;

/// QBOX_I2CACCESS_CMD (AltBDA2 `qboxbda.h`): 1 + 128 + 1 + 128 + 1 = 259 bytes.
const CMD_LEN: usize = 259;
const MAX_DATA: usize = 128;
/// The largest transfer that is safe on the 5927. A 64-byte read blocked
/// `tbs5927.sys` until a replug (2026-12-13); 32 bytes work.
pub const MAX_SAFE: usize = 32;
const OFF_DATA: usize = 1;
const OFF_NBDATA: usize = 129;
const OFF_OUT: usize = 130;
const OFF_NLENTH: usize = 258;

/// The STV0910 demodulator's 8-bit I2C address on the TBS 5927.
pub const STV0910_ADDR: u8 = 0xD0;

pub struct Qbox {
    filter: KsFilter,
}

impl Qbox {
    /// Open the first present tuner filter whose path holds `pid` (for example "pid_5927").
    pub fn open(pid: &str) -> io::Result<Self> {
        let path = ks::interfaces(&ks::KSCATEGORY_BDA_NETWORK_TUNER)
            .into_iter()
            .find(|p| p.to_ascii_lowercase().contains(pid))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no tuner {pid}")))?;
        Ok(Self {
            filter: KsFilter::open(&path)?,
        })
    }

    fn i2c(&self, chip: u8, write: &[u8], read: &mut [u8]) -> io::Result<()> {
        self.i2c_flags(chip, write, read, KSPROPERTY_TYPE_GET)
    }

    /// One I2C transfer with the given KSPROPERTY flags (Get or Set).
    pub fn i2c_flags(&self, chip: u8, write: &[u8], read: &mut [u8], flags: u32) -> io::Result<()> {
        if write.len() > MAX_DATA.min(MAX_SAFE + 2) || read.len() > MAX_SAFE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "I2C transfer over 32 bytes",
            ));
        }
        let mut cmd = [0u8; CMD_LEN];
        cmd[0] = chip;
        cmd[OFF_DATA..OFF_DATA + write.len()].copy_from_slice(write);
        cmd[OFF_NBDATA] = write.len() as u8;
        cmd[OFF_NLENTH] = read.len() as u8;
        let req = KsProperty {
            set: QBOX_SET,
            id: ID_I2C_ACCESS,
            flags,
        };
        let mut input = ks::as_bytes(&req).to_vec();
        input.extend_from_slice(&cmd);
        let mut out = cmd;
        self.filter.ioctl(&input, &mut out)?;
        read.copy_from_slice(&out[OFF_OUT..OFF_OUT + read.len()]);
        Ok(())
    }

    /// Read `buf.len()` consecutive registers from a 16-bit register address.
    pub fn read_regs(&self, chip: u8, reg: u16, buf: &mut [u8]) -> io::Result<()> {
        self.i2c(chip, &reg.to_be_bytes(), buf)
    }

    pub fn read_reg(&self, chip: u8, reg: u16) -> io::Result<u8> {
        let mut b = [0u8];
        self.read_regs(chip, reg, &mut b)?;
        Ok(b[0])
    }

    /// Write consecutive registers from a 16-bit register address.
    pub fn write_regs(&self, chip: u8, reg: u16, values: &[u8]) -> io::Result<()> {
        let mut w = reg.to_be_bytes().to_vec();
        w.extend_from_slice(values);
        // A write must be a Set with no read part. A Get with nlenth 0 fails
        // with error 31, and a Get with a read part does not write.
        self.i2c_flags(chip, &w, &mut [], KSPROPERTY_TYPE_SET)
    }
}

// made by CasualArclamp
//! Kernel-streaming property calls on a BDA filter, with no DirectShow.
//!
//! A KS filter is a device interface. `CreateFile` on its path gives a handle,
//! and `DeviceIoControl(IOCTL_KS_PROPERTY)` sends a `KSPROPERTY` request
//! (Windows Driver Kit, ks.h). This is the call that `IKsPropertySet` makes
//! inside DirectShow.

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_MORE_DATA, GENERIC_READ, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, DeviceIoControl, GetOverlappedResultEx, OVERLAPPED,
};
use windows_sys::Win32::System::Threading::CreateEventW;
use windows_sys::core::GUID;

/// CTL_CODE(FILE_DEVICE_KS = 0x2F, 0x000, METHOD_NEITHER, FILE_ANY_ACCESS) (ks.h).
const IOCTL_KS_PROPERTY: u32 = 0x002F_0003;

pub const KSPROPERTY_TYPE_GET: u32 = 0x0000_0001;
pub const KSPROPERTY_TYPE_SET: u32 = 0x0000_0002;
pub const KSPROPERTY_TYPE_SETSUPPORT: u32 = 0x0000_0100;
pub const KSPROPERTY_TYPE_BASICSUPPORT: u32 = 0x0000_0200;
pub const KSPROPERTY_TYPE_TOPOLOGY: u32 = 0x1000_0000;

/// KSCATEGORY_BDA_NETWORK_TUNER (bdamedia.h).
pub const KSCATEGORY_BDA_NETWORK_TUNER: GUID =
    GUID::from_u128(0x71985f48_1ca1_11d3_9cc8_00c04f7971e0);
/// KSCATEGORY_BDA_RECEIVER_COMPONENT (bdamedia.h).
pub const KSCATEGORY_BDA_RECEIVER_COMPONENT: GUID =
    GUID::from_u128(0xfd0a5af4_b41d_11d2_9c95_00c04f7971e0);

pub fn guid_string(g: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

/// The device paths of all present interfaces of one KS category.
pub fn interfaces(category: &GUID) -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: plain SetupAPI calls; every buffer is sized as the API asks.
    unsafe {
        let set = SetupDiGetClassDevsW(
            category,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if set as isize == -1 {
            return out;
        }
        for i in 0.. {
            let mut data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, null(), category, i, &mut data) == 0 {
                break;
            }
            let mut need = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &data, null_mut(), 0, &mut need, null_mut());
            // The detail struct is a u32 size then a wide string; align for u32.
            let mut buf = vec![0u32; (need as usize).div_ceil(4) + 1];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &data, detail, need, null_mut(), null_mut())
                != 0
            {
                let p = (&raw const (*detail).DevicePath).cast::<u16>();
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                out.push(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}

/// An open KS filter.
pub struct KsFilter {
    handle: HANDLE,
    pub path: String,
}

// The handle is used from one thread at a time (the tuner thread).
unsafe impl Send for KsFilter {}

impl Drop for KsFilter {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateFileW and is closed once.
        unsafe { CloseHandle(self.handle) };
    }
}

/// The KSPROPERTY header (ks.h): set GUID, property id, flags.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KsProperty {
    pub set: GUID,
    pub id: u32,
    pub flags: u32,
}

impl KsFilter {
    pub fn open(path: &str) -> io::Result<Self> {
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a valid NUL-terminated path.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            handle,
            path: path.to_string(),
        })
    }

    /// The raw handle, for calls such as `KsCreatePin`.
    pub fn raw(&self) -> HANDLE {
        self.handle
    }

    /// One IOCTL_KS_PROPERTY call. `request` starts with a [`KsProperty`]
    /// (and may carry more, for example a node id). Returns the bytes written.
    ///
    /// The call has a 2 s timeout. On a timeout it is cancelled. If the driver
    /// does not give the request back, the buffers are leaked on purpose (the
    /// kernel can still write to them) and the call returns `TimedOut`.
    pub fn ioctl(&self, request: &[u8], data: &mut [u8]) -> io::Result<usize> {
        /// Everything the kernel can touch lives on the heap, so it can outlive this call.
        struct Pending {
            ov: OVERLAPPED,
            input: Vec<u8>,
            output: Vec<u8>,
        }
        // SAFETY: the kernel gets pointers into `p`, which we free only after
        // the request completes (or never, when it does not).
        unsafe {
            let event = CreateEventW(null(), 1, 0, null());
            let mut p = Box::new(Pending {
                ov: std::mem::zeroed(),
                input: request.to_vec(),
                output: data.to_vec(),
            });
            p.ov.hEvent = event;
            let mut got = 0u32;
            let out_ptr = if p.output.is_empty() {
                null_mut()
            } else {
                p.output.as_mut_ptr().cast::<c_void>()
            };
            let ok = DeviceIoControl(
                self.handle,
                IOCTL_KS_PROPERTY,
                p.input.as_ptr().cast::<c_void>(),
                p.input.len() as u32,
                out_ptr,
                p.output.len() as u32,
                &mut got,
                &mut p.ov,
            );
            let mut result = Ok(());
            if ok == 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(ERROR_IO_PENDING as i32) {
                    if GetOverlappedResultEx(self.handle, &p.ov, &mut got, 2000, 0) == 0 {
                        let e = io::Error::last_os_error();
                        if e.raw_os_error() == Some(WAIT_TIMEOUT as i32) {
                            CancelIoEx(self.handle, &p.ov);
                            if GetOverlappedResultEx(self.handle, &p.ov, &mut got, 1000, 0) == 0
                                && io::Error::last_os_error().raw_os_error()
                                    == Some(WAIT_TIMEOUT as i32)
                            {
                                // The driver still owns the buffers: leak them.
                                Box::leak(p);
                                return Err(io::Error::new(
                                    io::ErrorKind::TimedOut,
                                    "the driver did not answer and did not cancel",
                                ));
                            }
                            result = Err(io::Error::new(io::ErrorKind::TimedOut, "driver timeout"));
                        } else {
                            result = Err(e);
                        }
                    }
                } else {
                    result = Err(err);
                }
            }
            CloseHandle(event);
            data.copy_from_slice(&p.output);
            result.map(|()| got as usize)
        }
    }

    /// The bytes that a request needs, from a zero-length call.
    pub fn size_needed(&self, request: &[u8]) -> io::Result<usize> {
        match self.ioctl(request, &mut []) {
            Ok(n) => Ok(n),
            Err(e) if e.raw_os_error() == Some(ERROR_MORE_DATA as i32) => {
                // Some drivers report the size in the error path; ask again with room.
                Ok(0)
            }
            Err(e) => Err(e),
        }
    }

    /// All property sets that the filter supports (KSPROPERTY_TYPE_SETSUPPORT, GUID_NULL).
    pub fn property_sets(&self) -> io::Result<Vec<GUID>> {
        let req = KsProperty {
            set: GUID::from_u128(0),
            id: 0,
            flags: KSPROPERTY_TYPE_SETSUPPORT,
        };
        let bytes = as_bytes(&req);
        let n = self.size_needed(bytes).unwrap_or(0).max(16 * 64);
        let mut buf = vec![0u8; n];
        let got = self.ioctl(bytes, &mut buf)?;
        Ok(buf[..got]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|c| GUID::from_u128(u128::from_be_bytes(guid_be(c))))
            .collect())
    }
}

/// A GUID in memory is little-endian data1..data3 then data4 bytes;
/// GUID::from_u128 takes the big-endian textual order.
fn guid_be(c: &[u8]) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0..4].copy_from_slice(&[c[3], c[2], c[1], c[0]]);
    b[4..6].copy_from_slice(&[c[5], c[4]]);
    b[6..8].copy_from_slice(&[c[7], c[6]]);
    b[8..16].copy_from_slice(&c[8..16]);
    b
}

/// The raw bytes of a `#[repr(C)]` value, for an IOCTL input buffer.
pub fn as_bytes<T: Copy>(v: &T) -> &[u8] {
    // SAFETY: T is plain old data with a C layout.
    unsafe { std::slice::from_raw_parts((v as *const T).cast::<u8>(), size_of::<T>()) }
}

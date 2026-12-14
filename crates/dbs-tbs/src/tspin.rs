// made by CasualArclamp
//! The transport stream from the BDA receiver filter, with no DirectShow.
//!
//! `KsCreatePin` makes an instance of the filter's "MPEG2 Transport" output
//! pin, `KSPROPERTY_CONNECTION_STATE` sets it to run, and
//! `IOCTL_KS_READ_STREAM` reads its buffers (Windows Driver Kit, ks.h).

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};

use std::collections::VecDeque;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::System::IO::{
    CancelIoEx, DeviceIoControl, GetOverlappedResultEx, OVERLAPPED,
};
use windows_sys::Win32::System::Threading::CreateEventW;
use windows_sys::core::GUID;

use crate::ks::{self, KsFilter};

const IOCTL_KS_PROPERTY: u32 = 0x002F_0003;
/// CTL_CODE(FILE_DEVICE_KS, 0x005, METHOD_NEITHER, FILE_READ_ACCESS) (ks.h).
const IOCTL_KS_READ_STREAM: u32 = 0x002F_4017;

const KSINTERFACESETID_STANDARD: GUID = GUID::from_u128(0x1a8766a0_62ce_11cf_a5d6_28db04c10000);
const KSMEDIUMSETID_STANDARD: GUID = GUID::from_u128(0x4747b320_62ce_11cf_a5d6_28db04c10000);
const KSPROPSETID_CONNECTION: GUID = GUID::from_u128(0x1d58c920_ac9b_11cf_a5d6_28db04c10000);
const MEDIATYPE_STREAM: GUID = GUID::from_u128(0xe436eb83_524f_11ce_9f53_0020af0ba770);
/// KSDATAFORMAT_SUBTYPE_BDA_MPEG2_TRANSPORT: the receiver filter's output.
const SUBTYPE_BDA_MPEG2_TRANSPORT: GUID = GUID::from_u128(0xf4aeb342_0329_4fdd_a8fd_4aff4926c978);
const MEDIASUBTYPE_MPEG2_TRANSPORT: GUID = GUID::from_u128(0xe06d8023_db46_11cf_b4d1_00805f6cbbea);
/// KSDATAFORMAT_SPECIFIER_BDA_TRANSPORT (bdamedia.h).
const SPECIFIER_BDA_TRANSPORT: GUID = GUID::from_u128(0x8deda6fd_ac5f_4334_8ecf_a4ba8fa7d0f0);
/// KSPROPSETID_Pin.
const KSPROPSETID_PIN: GUID = GUID::from_u128(0x8c134960_51ad_11cf_878a_94f801c10000);
/// KSPROPERTY_PIN_MEDIUMS.
const PIN_MEDIUMS: u32 = 6;
/// KSDATAFORMAT_TYPE_BDA_ANTENNA, the tuner filter's input.
const TYPE_BDA_ANTENNA: GUID = GUID::from_u128(0x71985f41_1ca1_11d3_9cc8_00c04f7971e0);
/// MEDIASUBTYPE_None.
const SUBTYPE_NONE: GUID = GUID::from_u128(0xe436eb8e_524f_11ce_9f53_0020af0ba770);
const KSDATAFORMAT_SPECIFIER_NONE: GUID = GUID::from_u128(0x0f6417d6_c318_11d0_a43f_00a0c9223196);

/// Bytes in one read buffer: 512 packets, the sample size of the pin's data range.
pub const BUF: usize = 188 * 512;

#[repr(C)]
#[derive(Clone, Copy)]
struct KsIdentifier {
    set: GUID,
    id: u32,
    flags: u32,
}

#[repr(C)]
struct KsPinConnect {
    interface: KsIdentifier,
    medium: KsIdentifier,
    pin_id: u32,
    pin_to_handle: HANDLE,
    priority_class: u32,
    priority_sub: u32,
}

#[repr(C)]
struct KsDataFormat {
    format_size: u32,
    flags: u32,
    sample_size: u32,
    reserved: u32,
    major: GUID,
    sub: GUID,
    specifier: GUID,
}

#[repr(C, align(8))]
struct Connect {
    c: KsPinConnect,
    f: KsDataFormat,
    /// BDA_TRANSPORT_INFO, for the tuner filter's pin.
    packet: u32,
    frame: u32,
    align: u32,
    pad: u32,
    avg_time: i64,
}

/// Reads queued in the driver at one time. With one read, the driver drops
/// the data that comes while no buffer is queued: the pin gave only 9 to
/// 12 Mbit/s of a 23 Mbit/s generic stream (2026-12-14).
const QUEUE: usize = 16;

/// One queued read: its header, buffer and OVERLAPPED stay at one address
/// while the driver holds them (they are boxed).
struct Slot {
    hdr: StreamHeader,
    ov: OVERLAPPED,
    buf: Vec<u8>,
}

/// KSSTREAM_HEADER (x64: 56 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
struct StreamHeader {
    size: u32,
    type_flags: u32,
    pt_time: i64,
    pt_num: u32,
    pt_den: u32,
    duration: i64,
    frame_extent: u32,
    data_used: u32,
    data: *mut c_void,
    options: u32,
    reserved: u32,
}

#[link(name = "ksuser")]
unsafe extern "system" {
    fn KsCreatePin(filter: HANDLE, connect: *const c_void, access: u32, pin: *mut HANDLE) -> u32;
}

/// A running transport-stream path: tuner output → receiver input, and the
/// receiver output that is read. Dropping it stops the pins.
pub struct TsPin {
    /// The pin that is read (the receiver output).
    pin: HANDLE,
    /// Every pin handle, downstream first.
    pins: Vec<HANDLE>,
    _filters: Vec<KsFilter>,
    /// The queued reads, oldest first.
    queue: VecDeque<Box<Slot>>,
}

unsafe impl Send for TsPin {}

/// The first medium of a pin (KSPROPERTY_PIN_MEDIUMS). The TBS driver
/// gives the tuner-receiver link a medium id that changes each time it
/// loads the box (0x8C803EA0 one day, 0xF8802390 the next, 2026-12-14), so
/// it must be read, not stored.
fn pin_medium(filter: &KsFilter, pin: u32) -> io::Result<KsIdentifier> {
    let mut input = ks::as_bytes(&ks::KsProperty {
        set: KSPROPSETID_PIN,
        id: PIN_MEDIUMS,
        flags: ks::KSPROPERTY_TYPE_GET,
    })
    .to_vec();
    input.extend_from_slice(&pin.to_le_bytes());
    input.extend_from_slice(&0u32.to_le_bytes());
    // KSMULTIPLE_ITEM (size, count), then 24-byte KSIDENTIFIERs.
    let mut out = [0u8; 8 + 24 * 4];
    filter.ioctl(&input, &mut out)?;
    if u32::from_le_bytes([out[4], out[5], out[6], out[7]]) == 0 {
        return Err(io::Error::other(format!("pin {pin} has no medium")));
    }
    let m = &out[8..32];
    let le32 = |o: usize| u32::from_le_bytes([m[o], m[o + 1], m[o + 2], m[o + 3]]);
    Ok(KsIdentifier {
        set: GUID {
            data1: le32(0),
            data2: u16::from_le_bytes([m[4], m[5]]),
            data3: u16::from_le_bytes([m[6], m[7]]),
            data4: m[8..16].try_into().unwrap(),
        },
        id: le32(16),
        flags: le32(20),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fmt {
    Antenna,
    Transport,
    BdaTransport,
}

fn create(
    filter: &KsFilter,
    pin_id: u32,
    fmt: Fmt,
    medium: Option<KsIdentifier>,
    to: HANDLE,
) -> io::Result<HANDLE> {
    let tuner_fmt = fmt == Fmt::Transport;
    let conn = Connect {
        c: KsPinConnect {
            interface: KsIdentifier {
                set: KSINTERFACESETID_STANDARD,
                id: 0,
                flags: 0,
            },
            medium: medium.unwrap_or(KsIdentifier {
                set: KSMEDIUMSETID_STANDARD,
                id: 0,
                flags: 0,
            }),
            pin_id,
            pin_to_handle: to,
            priority_class: 0x4000_0000,
            priority_sub: 1,
        },
        f: KsDataFormat {
            format_size: if tuner_fmt { 88 } else { 64 },
            flags: 0,
            sample_size: if fmt == Fmt::Antenna { 0 } else { BUF as u32 },
            reserved: 0,
            major: if fmt == Fmt::Antenna {
                TYPE_BDA_ANTENNA
            } else {
                MEDIATYPE_STREAM
            },
            sub: match fmt {
                Fmt::Antenna => SUBTYPE_NONE,
                Fmt::Transport => MEDIASUBTYPE_MPEG2_TRANSPORT,
                Fmt::BdaTransport => SUBTYPE_BDA_MPEG2_TRANSPORT,
            },
            specifier: if tuner_fmt {
                SPECIFIER_BDA_TRANSPORT
            } else {
                KSDATAFORMAT_SPECIFIER_NONE
            },
        },
        packet: 188,
        frame: BUF as u32,
        align: 0,
        pad: 0,
        avg_time: 0,
    };
    let mut pin: HANDLE = null_mut();
    // GENERIC_READ | GENERIC_WRITE
    let r = unsafe {
        KsCreatePin(
            filter.raw(),
            (&raw const conn).cast(),
            0xC000_0000,
            &mut pin,
        )
    };
    if r != 0 {
        return Err(io::Error::from_raw_os_error(r as i32));
    }
    Ok(pin)
}

impl TsPin {
    /// Connect the 5927's tuner filter to its receiver filter and run the
    /// receiver's output pin.
    pub fn open(tuner: KsFilter, receiver: KsFilter) -> io::Result<Self> {
        let mut p = TsPin {
            pin: null_mut(),
            pins: Vec::new(),
            _filters: Vec::new(),
            queue: VecDeque::new(),
        };
        let link = pin_medium(&tuner, 1)
            .map_err(|e| io::Error::new(e.kind(), format!("tuner output medium: {e}")))?;
        let out = create(&receiver, 1, Fmt::BdaTransport, None, null_mut())
            .map_err(|e| io::Error::new(e.kind(), format!("receiver output: {e}")))?;
        p.pins.push(out);
        p.pin = out;
        let sink = create(&receiver, 0, Fmt::Transport, Some(link), null_mut())
            .map_err(|e| io::Error::new(e.kind(), format!("receiver input: {e}")))?;
        p.pins.push(sink);
        let src = create(&tuner, 1, Fmt::Transport, Some(link), sink)
            .map_err(|e| io::Error::new(e.kind(), format!("tuner output: {e}")))?;
        p.pins.push(src);
        let ant = create(&tuner, 0, Fmt::Antenna, None, null_mut())
            .map_err(|e| io::Error::new(e.kind(), format!("tuner input: {e}")))?;
        p.pins.push(ant);
        p._filters = vec![tuner, receiver];
        for state in 1..=3u32 {
            for (k, &h) in p.pins.iter().enumerate() {
                set_state(h, state)
                    .map_err(|e| io::Error::new(e.kind(), format!("pin {k} state {state}: {e}")))?;
            }
        }
        for _ in 0..QUEUE {
            let mut slot = Box::new(Slot {
                hdr: unsafe { std::mem::zeroed() },
                ov: unsafe { std::mem::zeroed() },
                buf: vec![0; BUF],
            });
            slot.ov.hEvent = unsafe { CreateEventW(null(), 1, 0, null()) };
            p.submit(&mut slot)
                .map_err(|e| io::Error::new(e.kind(), format!("queue a read: {e}")))?;
            p.queue.push_back(slot);
        }
        Ok(p)
    }
}

fn set_state(pin: HANDLE, state: u32) -> io::Result<()> {
    let mut req = ks::as_bytes(&ks::KsProperty {
        set: KSPROPSETID_CONNECTION,
        id: 0,
        flags: ks::KSPROPERTY_TYPE_SET,
    })
    .to_vec();
    let mut data = state.to_le_bytes();
    io(
        pin,
        IOCTL_KS_PROPERTY,
        req.as_mut_ptr().cast(),
        req.len(),
        data.as_mut_ptr().cast(),
        4,
        3000,
    )
    .map(|_| ())
}

impl TsPin {
    /// Read one buffer of the stream into `out` (cleared first). Waits up to
    /// `timeout_ms`; returns the bytes read (0 on a timeout).
    /// Give a read to the driver.
    fn submit(&self, slot: &mut Slot) -> io::Result<()> {
        // The driver gives back some buffers as full when it wrote nothing
        // in them: clear each buffer, so old data does not come again.
        slot.buf.fill(0);
        slot.hdr = StreamHeader {
            size: size_of::<StreamHeader>() as u32,
            type_flags: 0,
            pt_time: 0,
            pt_num: 1,
            pt_den: 1,
            duration: 0,
            frame_extent: BUF as u32,
            data_used: 0,
            data: slot.buf.as_mut_ptr().cast(),
            options: 0,
            reserved: 0,
        };
        let event = slot.ov.hEvent;
        slot.ov = unsafe { std::mem::zeroed() };
        slot.ov.hEvent = event;
        let ok = unsafe {
            DeviceIoControl(
                self.pin,
                IOCTL_KS_READ_STREAM,
                null_mut(),
                0,
                (&raw mut slot.hdr).cast(),
                size_of::<StreamHeader>() as u32,
                null_mut(),
                &mut slot.ov,
            )
        };
        if ok == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(e);
            }
        }
        Ok(())
    }

    /// The next buffer of the stream, in order. 0 bytes when no data came
    /// in `timeout_ms` (the read stays queued).
    pub fn read(&mut self, out: &mut Vec<u8>, timeout_ms: u32) -> io::Result<usize> {
        out.clear();
        let Some(mut slot) = self.queue.pop_front() else {
            return Err(io::Error::other("no queued read"));
        };
        let mut got = 0u32;
        if unsafe { GetOverlappedResultEx(self.pin, &slot.ov, &mut got, timeout_ms, 0) } == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(WAIT_TIMEOUT as i32) {
                self.queue.push_front(slot);
                return Ok(0);
            }
            // A failed read: give it to the driver again.
            let r = self.submit(&mut slot);
            self.queue.push_back(slot);
            r?;
            return Err(e);
        }
        if std::env::var("TS_DEBUG").is_ok() {
            let nz = slot
                .buf
                .chunks(188)
                .filter(|c| c.iter().any(|&b| b != 0))
                .count();
            eprintln!(
                "got {got} used {} opt {:#x} tsf {:#x} pt {} real {nz}/512",
                slot.hdr.data_used, slot.hdr.options, slot.hdr.type_flags, slot.hdr.pt_time
            );
        }
        let used = (slot.hdr.data_used as usize).min(BUF);
        out.extend_from_slice(&slot.buf[..used]);
        let r = self.submit(&mut slot);
        self.queue.push_back(slot);
        r?;
        Ok(used)
    }
}

/// One overlapped DeviceIoControl, waited for here (so the buffers
/// outlive it: on a timeout the request is cancelled and waited for).
fn io(
    pin: HANDLE,
    code: u32,
    inp: *mut c_void,
    in_len: usize,
    outp: *mut c_void,
    out_len: usize,
    ms: u32,
) -> io::Result<usize> {
    unsafe {
        let event = CreateEventW(null(), 1, 0, null());
        let mut ov: OVERLAPPED = std::mem::zeroed();
        ov.hEvent = event;
        let mut got = 0u32;
        let ok = DeviceIoControl(
            pin,
            code,
            inp,
            in_len as u32,
            outp,
            out_len as u32,
            &mut got,
            &mut ov,
        );
        let mut res = Ok(());
        if ok == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                res = Err(e);
            } else if GetOverlappedResultEx(pin, &ov, &mut got, ms, 0) == 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() == Some(WAIT_TIMEOUT as i32) {
                    CancelIoEx(pin, &ov);
                    // Wait until the driver gives the buffers back.
                    GetOverlappedResultEx(pin, &ov, &mut got, u32::MAX, 0);
                    res = Err(io::Error::new(io::ErrorKind::TimedOut, "no data"));
                } else {
                    res = Err(e);
                }
            }
        }
        CloseHandle(event);
        res.map(|()| got as usize)
    }
}

/// The 5927's stream: TS packets, or BBFRAMEs of a generic stream.
pub struct Stream {
    pub pin: TsPin,
    pub generic: bool,
}

impl dbs_core::TsReader for Stream {
    fn read(&mut self, buf: &mut Vec<u8>) -> Result<usize, String> {
        self.pin
            .read(buf, 1000)
            .map_err(|e| format!("stream read: {e}"))
    }

    fn generic(&self) -> bool {
        self.generic
    }
}

impl Drop for TsPin {
    fn drop(&mut self) {
        // Take the queued reads back before the buffers go.
        unsafe { CancelIoEx(self.pin, null()) };
        for slot in &self.queue {
            let mut got = 0u32;
            unsafe {
                GetOverlappedResultEx(self.pin, &slot.ov, &mut got, u32::MAX, 0);
                CloseHandle(slot.ov.hEvent);
            }
        }
        self.queue.clear();
        for &h in self.pins.iter().rev() {
            let _ = set_state(h, 0);
        }
        for &h in self.pins.iter().rev() {
            unsafe { CloseHandle(h) };
        }
    }
}

//! MTP over USB with libusb, for systems without WPD (macOS; Linux too).
//!
//! macOS has no MTP stack of its own, so GarminSync speaks the protocol to
//! the watch itself: PTP containers (ISO 15740, MTP 1.1 section 6) on the
//! interface's bulk endpoints. The calls and the object ids are those of the
//! WPD backend (mtp.rs): storages are "s" and objects "o" followed by the
//! MTP handle in hex, as WPD names them on Garmin watches, so the code above
//! (all_children's handles, install, dump) works on either.
//!
//! The protocol runs over the `Transport` trait, so that tests can drive it
//! with a simulated device (tests at the end) and the USB part stays small.

use std::io::{Read, Write};
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow, bail};

pub use crate::devid::{is_garmin, watch_key, watch_name};

/// The id of the device root, as WPD names it.
pub const ROOT: &str = "DEVICE";

const GARMIN_VID: u16 = 0x091e;
/// Product id of a Garmin watch in Garmin USB mode (not MTP).
const GARMIN_MODE_PID: u16 = 0x0003;

pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Object {
    pub id: String,
    pub name: String,
    pub is_folder: bool,
    /// A storage or other functional object: a container, but not a folder.
    pub is_functional: bool,
    pub size: Option<u64>,
}

// Operation, response and format codes used here (MTP 1.1 appendices).
mod op {
    pub const GET_DEVICE_INFO: u16 = 0x1001;
    pub const OPEN_SESSION: u16 = 0x1002;
    pub const CLOSE_SESSION: u16 = 0x1003;
    pub const GET_STORAGE_IDS: u16 = 0x1004;
    pub const GET_STORAGE_INFO: u16 = 0x1005;
    pub const GET_OBJECT_HANDLES: u16 = 0x1007;
    pub const GET_OBJECT_INFO: u16 = 0x1008;
    pub const GET_OBJECT: u16 = 0x1009;
    pub const DELETE_OBJECT: u16 = 0x100B;
    pub const SEND_OBJECT_INFO: u16 = 0x100C;
    pub const SEND_OBJECT: u16 = 0x100D;
    pub const GET_PARTIAL_OBJECT: u16 = 0x101B;
    pub const GET_OBJECT_PROP_VALUE: u16 = 0x9803;
    pub const SET_OBJECT_PROP_VALUE: u16 = 0x9804;
    pub const SEND_OBJECT_PROP_LIST: u16 = 0x9808;
}
const OK: u16 = 0x2001;
const SESSION_ALREADY_OPEN: u16 = 0x201E;
const OPERATION_NOT_SUPPORTED: u16 = 0x2005;
const FORMAT_UNDEFINED: u16 = 0x3000;
const FORMAT_ASSOCIATION: u16 = 0x3001;
const PROP_OBJECT_SIZE: u16 = 0xDC04;
const PROP_OBJECT_FILE_NAME: u16 = 0xDC07;
/// "All storages" / "the root" in handle and storage parameters.
const ALL: u32 = 0xFFFF_FFFF;

/// The response codes a watch may give, by name, for error messages.
fn code_name(c: u16) -> String {
    let n = match c {
        0x2002 => "General Error",
        0x2003 => "Session Not Open",
        0x2005 => "Operation Not Supported",
        0x2008 => "Invalid Storage ID",
        0x2009 => "Invalid Object Handle",
        0x200A => "Device Prop Not Supported",
        0x200C => "Store Full",
        0x200D => "Object Write Protected",
        0x200E => "Store Read Only",
        0x200F => "Access Denied",
        0x2019 => "Device Busy",
        0x201A => "Invalid Parent Object",
        0x201D => "Invalid Parameter",
        0xA801 => "Invalid Object Prop Code",
        0xA80A => "Object Too Large",
        _ => return format!("response {c:#06x}"),
    };
    format!("{n} ({c:#06x})")
}

/// One USB link to an MTP interface: whole bulk transfers out and in.
pub trait Transport: Send {
    /// Sends one bulk transfer (the caller adds the zero-length packet where
    /// the protocol needs one, by sending an empty buffer).
    fn send(&mut self, data: &[u8]) -> Result<()>;
    /// Receives one bulk transfer into `buf`: it ends when `buf` is full or
    /// the device sends a short (or zero-length) packet.
    fn recv(&mut self, buf: &mut [u8]) -> Result<usize>;
    /// The bulk endpoints' packet size (512 on high speed USB).
    fn max_packet(&self) -> usize;
}

/// GARMINSYNC_MTP_TRACE=1 prints every transfer (its length and first
/// bytes) to stderr, to see where a device stops answering.
fn trace(dir: &str, b: &[u8]) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("GARMINSYNC_MTP_TRACE").is_some()) {
        let head: Vec<String> = b.iter().take(32).map(|x| format!("{x:02x}")).collect();
        eprintln!("mtp {dir} {:>7} {}", b.len(), head.join(" "));
    }
}

/// The size of each bulk transfer: a whole number of packets.
const CHUNK: usize = 1 << 20;

struct Response {
    code: u16,
    params: Vec<u32>,
}

/// A PTP session over a transport: one transaction at a time.
struct Session {
    t: Box<dyn Transport>,
    tid: u32,
    // inside a session the transactions are numbered from 1; outside one
    // (GetDeviceInfo, OpenSession) their id is 0 (PTP, ISO 15740 9.3.1)
    open: bool,
}

fn container(kind: u16, code: u16, tid: u32, params: &[u32], len: u32) -> Vec<u8> {
    let mut b = Vec::with_capacity(12 + 4 * params.len());
    b.extend_from_slice(&len.to_le_bytes());
    b.extend_from_slice(&kind.to_le_bytes());
    b.extend_from_slice(&code.to_le_bytes());
    b.extend_from_slice(&tid.to_le_bytes());
    for p in params {
        b.extend_from_slice(&p.to_le_bytes());
    }
    b
}

impl Session {
    /// Runs one operation. `out`: a data phase to the device (its length and
    /// a reader that gives exactly that many bytes). `sink`: takes the data
    /// phase from the device, piece by piece; it returns false to have the
    /// rest read but not passed on.
    fn run(
        &mut self,
        code: u16,
        params: &[u32],
        out: Option<(u64, &mut dyn Read)>,
        sink: Option<&mut dyn FnMut(&[u8]) -> Result<bool>>,
    ) -> Result<Response> {
        let tid = if self.open {
            self.tid = self.tid.wrapping_add(1);
            if self.tid == 0 || self.tid == ALL {
                self.tid = 1;
            }
            self.tid
        } else {
            0
        };
        let len = 12 + 4 * params.len() as u32;
        self.t.send(&container(1, code, tid, params, len)).with_context(|| format!("MTP operation {code:#06x}"))?;
        let mut missing = None;
        if let Some((size, r)) = out {
            missing = self.send_data(code, tid, size, r)?;
        }
        let mut buf = vec![0u8; CHUNK];
        let mut sink = sink;
        // The data phase from the device (if any), then the response.
        loop {
            let got = self.t.recv(&mut buf)?;
            if got == 0 {
                continue; // a zero-length packet that ended the data phase before
            }
            if got < 12 {
                bail!("MTP: short container ({got} bytes)");
            }
            let total = u32::from_le_bytes(buf[0..4].try_into().unwrap());
            let kind = u16::from_le_bytes(buf[4..6].try_into().unwrap());
            let rcode = u16::from_le_bytes(buf[6..8].try_into().unwrap());
            match kind {
                2 => {
                    // Data: as many transfers as the length in its header
                    // says (all of it up to a short packet when the length
                    // does not fit 32 bits).
                    let mut pass = true;
                    let mut take = |b: &[u8], pass: &mut bool| -> Result<()> {
                        if *pass {
                            if let Some(s) = sink.as_mut() {
                                *pass = s(b)?;
                            }
                        }
                        Ok(())
                    };
                    take(&buf[12..got], &mut pass)?;
                    if total == ALL {
                        let mut last = got;
                        while last == buf.len() || (last > 0 && last % self.t.max_packet() == 0) {
                            last = self.t.recv(&mut buf)?;
                            take(&buf[..last], &mut pass)?;
                        }
                    } else {
                        let mut left = (total as usize).saturating_sub(got);
                        while left > 0 {
                            let n = self.t.recv(&mut buf[..left.min(CHUNK)])?;
                            if n == 0 {
                                bail!("MTP: data phase ended {left} bytes early");
                            }
                            take(&buf[..n], &mut pass)?;
                            left -= n;
                        }
                    }
                }
                3 => {
                    if u32::from_le_bytes(buf[8..12].try_into().unwrap()) != tid {
                        bail!("MTP: response for another transaction");
                    }
                    if let Some(e) = missing {
                        return Err(e);
                    }
                    let n = ((total as usize).min(got).saturating_sub(12)) / 4;
                    let params = (0..n).map(|i| u32::from_le_bytes(buf[12 + 4 * i..16 + 4 * i].try_into().unwrap())).collect();
                    return Ok(Response { code: rcode, params });
                }
                _ => bail!("MTP: unexpected container type {kind}"),
            }
        }
    }

    /// The data phase to the device, sent as Windows' MTP driver sends it
    /// (USB capture of WPD writing to a fenix 9): the 12 byte header as a
    /// transfer of its own, then the data in transfers of whole packets, the
    /// last one ended by a short or zero-length packet. The fenix 9 reads the
    /// first transfer as the header only; with the data in the same transfer
    /// it waited for ever for the rest.
    /// A reader that ends or fails before `size` bytes cannot end the phase
    /// early (the device would wait for the rest): the phase is filled up
    /// with zeros and the error comes back, for run() to return once the
    /// device has answered, so that the caller can delete the object.
    fn send_data(&mut self, code: u16, tid: u32, size: u64, r: &mut dyn Read) -> Result<Option<anyhow::Error>> {
        let mut failed: Option<anyhow::Error> = None;
        let total = 12 + size;
        let len = if total > u32::MAX as u64 { ALL } else { total as u32 };
        self.t.send(&container(2, code, tid, &[], len)).context("MTP data")?;
        if size == 0 {
            return Ok(None);
        }
        let mut buf: Vec<u8> = Vec::with_capacity(CHUNK);
        let mut left = size;
        while left > 0 {
            buf.clear();
            while buf.len() < CHUNK && left > 0 {
                let want = (CHUNK - buf.len()).min(left as usize);
                let start = buf.len();
                buf.resize(start + want, 0);
                let n = if failed.is_some() {
                    want
                } else {
                    match r.read(&mut buf[start..]) {
                        Ok(0) => {
                            failed = Some(anyhow!("the data ended {left} bytes before its size"));
                            want
                        }
                        Ok(n) => n,
                        Err(e) => {
                            failed = Some(anyhow::Error::new(e).context(format!("reading the data, {left} bytes before its end")));
                            want
                        }
                    }
                };
                if failed.is_some() {
                    buf[start..start + n].fill(0);
                }
                buf.truncate(start + n);
                left -= n as u64;
            }
            self.t.send(&buf).context("MTP data")?;
        }
        if size % self.t.max_packet() as u64 == 0 {
            self.t.send(&[]).context("MTP data end")?;
        }
        Ok(failed)
    }

    fn read(&mut self, code: u16, params: &[u32]) -> Result<(Response, Vec<u8>)> {
        let mut data = Vec::new();
        let r = self.run(code, params, None, Some(&mut |b: &[u8]| {
            data.extend_from_slice(b);
            Ok(true)
        }))?;
        Ok((r, data))
    }

    fn ok(&mut self, code: u16, params: &[u32], what: &str) -> Result<(Vec<u32>, Vec<u8>)> {
        let (r, data) = self.read(code, params)?;
        if r.code != OK {
            bail!("{what}: {}", code_name(r.code));
        }
        Ok((r.params, data))
    }
}

// Datasets (MTP 1.1 section 5): little endian integers, strings as a count
// of UTF-16 units (with the closing 0) followed by the units.

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(b: &'a [u8]) -> Self {
        Cursor { b, at: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self.b.get(self.at..self.at + n).ok_or_else(|| anyhow!("MTP dataset cut short"))?;
        self.at += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<String> {
        let n = self.u8()? as usize;
        let units: Vec<u16> = self.take(2 * n)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Ok(String::from_utf16_lossy(&units).trim_end_matches('\0').to_string())
    }
    fn u16_array(&mut self) -> Result<Vec<u16>> {
        let n = self.u32()? as usize;
        (0..n).map(|_| self.u16()).collect()
    }
}

fn put_string(b: &mut Vec<u8>, s: &str) {
    let units: Vec<u16> = s.encode_utf16().take(254).collect();
    if units.is_empty() {
        b.push(0);
        return;
    }
    b.push(units.len() as u8 + 1);
    for u in units.iter().chain(std::iter::once(&0)) {
        b.extend_from_slice(&u.to_le_bytes());
    }
}

fn handles(data: &[u8]) -> Result<Vec<u32>> {
    let mut c = Cursor::new(data);
    let n = c.u32()?;
    (0..n).map(|_| c.u32()).collect()
}

/// An ObjectInfo dataset, the fields GarminSync uses.
struct ObjectInfo {
    storage: u32,
    format: u16,
    protection: u16,
    size: u32,
    parent: u32,
    name: String,
    created: String,
    modified: String,
}

impl ObjectInfo {
    fn parse(d: &[u8]) -> Result<ObjectInfo> {
        let mut c = Cursor::new(d);
        let storage = c.u32()?;
        let format = c.u16()?;
        let protection = c.u16()?;
        let size = c.u32()?;
        c.take(2 + 4 + 4 + 4 + 4 + 4 + 4)?; // thumb format/size/width/height, image width/height/depth
        let parent = c.u32()?;
        c.take(2 + 4 + 4)?; // association type and description, sequence number
        let name = c.string()?;
        let created = c.string().unwrap_or_default();
        let modified = c.string().unwrap_or_default();
        Ok(ObjectInfo { storage, format, protection, size, parent, name, created, modified })
    }

    /// The dataset of SendObjectInfo for a new file or folder.
    fn new_object(storage: u32, parent: u32, name: &str, size: u64, folder: bool) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&storage.to_le_bytes());
        b.extend_from_slice(&(if folder { FORMAT_ASSOCIATION } else { FORMAT_UNDEFINED }).to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes()); // protection
        b.extend_from_slice(&(size.min(u32::MAX as u64) as u32).to_le_bytes());
        b.extend_from_slice(&[0u8; 2 + 4 + 4 + 4 + 4 + 4 + 4]);
        b.extend_from_slice(&parent.to_le_bytes());
        b.extend_from_slice(&(if folder { 1u16 } else { 0 }).to_le_bytes()); // association: generic folder
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        put_string(&mut b, name);
        put_string(&mut b, "");
        put_string(&mut b, "");
        put_string(&mut b, "");
        b
    }
}

/// A StorageInfo dataset.
struct StorageInfo {
    kind: u16,
    fs: u16,
    access: u16,
    capacity: u64,
    free: u64,
    description: String,
    label: String,
}

impl StorageInfo {
    fn parse(d: &[u8]) -> Result<StorageInfo> {
        let mut c = Cursor::new(d);
        let kind = c.u16()?;
        let fs = c.u16()?;
        let access = c.u16()?;
        let capacity = c.u64()?;
        let free = c.u64()?;
        c.u32()?; // free space in objects
        let description = c.string()?;
        let label = c.string().unwrap_or_default();
        Ok(StorageInfo { kind, fs, access, capacity, free, description, label })
    }
}

/// The DeviceInfo dataset: the operations the device supports and the
/// strings GarminSync shows.
struct UsbDeviceInfo {
    ops: Vec<u16>,
    extension: String,
    manufacturer: String,
    model: String,
    version: String,
    serial: String,
}

impl UsbDeviceInfo {
    fn parse(d: &[u8]) -> Result<UsbDeviceInfo> {
        let mut c = Cursor::new(d);
        c.u16()?; // standard version
        c.u32()?; // vendor extension id
        c.u16()?; // vendor extension version
        let extension = c.string()?;
        c.u16()?; // functional mode
        let ops = c.u16_array()?;
        for _ in 0..4 {
            c.u16_array()?; // events, device properties, capture and playback formats
        }
        let manufacturer = c.string()?;
        let model = c.string()?;
        let version = c.string()?;
        let serial = c.string()?;
        Ok(UsbDeviceInfo { ops, extension, manufacturer, model, version, serial })
    }
}

/// Parses "s1A" / "o1A" to the handle.
fn handle(id: &str) -> Result<u32> {
    u32::from_str_radix(id.trim_start_matches(['o', 's']), 16).map_err(|_| anyhow!("{id}: not an MTP object id"))
}

/// Held for as long as a Device is open: MTP runs one session per interface,
/// so a second open (the CLI while the app reads the watch) waits for the
/// first to close. A lock on a file in the system's temporary folder works
/// across processes and is released by the system if the owner dies.
struct DeviceLock(#[allow(dead_code)] std::fs::File);

impl DeviceLock {
    fn take() -> Result<DeviceLock> {
        let p = std::env::temp_dir().join("GarminSync-device.lock");
        let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&p).with_context(|| format!("{}", p.display()))?;
        f.lock().context("device lock")?;
        Ok(DeviceLock(f))
    }
}

pub struct Device {
    s: Mutex<Session>,
    // the device creates objects with SendObjectPropList (see create)
    prop_list: bool,
    // the storage ids, read once per open (Garmin watches have one)
    storage_ids: Mutex<Option<Vec<u32>>>,
    _lock: Option<DeviceLock>,
}

impl Drop for Device {
    fn drop(&mut self) {
        if let Ok(mut s) = self.s.lock() {
            let _ = s.run(op::CLOSE_SESSION, &[], None, None);
        }
    }
}

impl Device {
    /// A device on a transport, with its session open.
    fn start(t: Box<dyn Transport>, lock: Option<DeviceLock>) -> Result<Device> {
        let mut s = Session { t, tid: 0, open: false };
        let (r, d) = s.read(op::GET_DEVICE_INFO, &[])?;
        if r.code != OK {
            bail!("device info: {}", code_name(r.code));
        }
        let prop_list = UsbDeviceInfo::parse(&d)?.ops.contains(&op::SEND_OBJECT_PROP_LIST);
        // A session id of our own; a session left open by a process that
        // died is reused, as the device allows only one.
        let r = s.run(op::OPEN_SESSION, &[1], None, None)?;
        if r.code != OK && r.code != SESSION_ALREADY_OPEN {
            bail!("open the MTP session: {}", code_name(r.code));
        }
        s.open = true;
        Ok(Device { s: Mutex::new(s), prop_list, storage_ids: Mutex::new(None), _lock: lock })
    }

    #[cfg(test)]
    fn on(t: Box<dyn Transport>) -> Result<Device> {
        Device::start(t, None)
    }

    /// Opens a device by the id devices() gave. `write` is accepted for the
    /// same calls as WPD; MTP has no read-only session.
    pub fn open(id: &str, _write: bool) -> Result<Device> {
        let lock = DeviceLock::take()?;
        let t = usb::open(id)?;
        Device::start(t, Some(lock))
    }

    fn session(&self) -> std::sync::MutexGuard<'_, Session> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn storages(&self) -> Result<Vec<u32>> {
        let mut c = self.storage_ids.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = c.as_ref() {
            return Ok(v.clone());
        }
        let v = handles(&self.session().ok(op::GET_STORAGE_IDS, &[], "storages")?.1)?;
        *c = Some(v.clone());
        Ok(v)
    }

    /// The storage an object is on: the only one, else from its ObjectInfo.
    fn storage_of(&self, h: u32) -> Result<u32> {
        match self.storages()?.as_slice() {
            [one] => Ok(*one),
            _ => Ok(self.info(h)?.storage),
        }
    }

    fn storage_info(&self, sid: u32) -> Result<StorageInfo> {
        StorageInfo::parse(&self.session().ok(op::GET_STORAGE_INFO, &[sid], "storage info")?.1)
    }

    fn info(&self, h: u32) -> Result<ObjectInfo> {
        ObjectInfo::parse(&self.session().ok(op::GET_OBJECT_INFO, &[h], &format!("object o{h:X}"))?.1)
    }

    /// The size of an object: ObjectInfo has 32 bits, so a larger file's
    /// size comes from the ObjectSize property.
    fn size_of(&self, h: u32, info: &ObjectInfo) -> Option<u64> {
        if info.format == FORMAT_ASSOCIATION {
            return None;
        }
        if info.size != u32::MAX {
            return Some(info.size as u64);
        }
        let (_, d) = self.session().ok(op::GET_OBJECT_PROP_VALUE, &[h, PROP_OBJECT_SIZE as u32], "size").ok()?;
        Cursor::new(&d).u64().ok()
    }

    pub fn children(&self, parent: &str) -> Result<Vec<Object>> {
        if parent == ROOT {
            return self.storages()?.into_iter().map(|s| self.object(&format!("s{s:X}"))).collect();
        }
        // A folder's children are asked for with its own storage: the fenix 9
        // answers Invalid Parameter to "all storages" (0xFFFFFFFF) with a
        // parent handle, which the specification allows.
        let params = if parent.starts_with('s') {
            [handle(parent)?, 0, ALL]
        } else {
            let h = handle(parent)?;
            [self.storage_of(h)?, 0, h]
        };
        let hs = handles(&self.session().ok(op::GET_OBJECT_HANDLES, &params, &format!("list {parent}"))?.1)?;
        hs.iter().map(|h| self.object(&format!("o{h:X}"))).collect()
    }

    pub fn object(&self, id: &str) -> Result<Object> {
        if id == ROOT {
            return Ok(Object { id: ROOT.into(), name: self.device_info()?.model, is_folder: false, is_functional: true, size: None });
        }
        let h = handle(id)?;
        if id.starts_with('s') {
            let si = self.storage_info(h)?;
            let name = if si.description.is_empty() { si.label } else { si.description };
            return Ok(Object { id: id.into(), name, is_folder: false, is_functional: true, size: None });
        }
        let info = self.info(h)?;
        let size = self.size_of(h, &info);
        Ok(Object { id: id.into(), name: info.name, is_folder: info.format == FORMAT_ASSOCIATION, is_functional: false, size })
    }

    fn device_info(&self) -> Result<UsbDeviceInfo> {
        UsbDeviceInfo::parse(&self.session().ok(op::GET_DEVICE_INFO, &[], "device info")?.1)
    }

    /// Every property GarminSync knows of an object, as (key, value) text,
    /// with the key names of the WPD backend.
    pub fn properties(&self, id: &str) -> Result<Vec<(String, String)>> {
        let p = |k: &str, v: String| (k.to_string(), v);
        if id == ROOT {
            let d = self.device_info()?;
            return Ok(vec![
                p("object.id", ROOT.into()),
                p("device.manufacturer", d.manufacturer),
                p("device.model", d.model.clone()),
                p("device.friendly_name", d.model),
                p("device.firmware_version", d.version),
                p("device.serial_number", d.serial),
                p("device.protocol", format!("MTP: {}", d.extension)),
            ]);
        }
        let h = handle(id)?;
        if id.starts_with('s') {
            let s = self.storage_info(h)?;
            return Ok(vec![
                p("object.id", id.into()),
                p("storage.type", s.kind.to_string()),
                p("storage.file_system", s.fs.to_string()),
                p("storage.capacity", s.capacity.to_string()),
                p("storage.free_bytes", s.free.to_string()),
                p("storage.description", s.description),
                p("storage.access", s.access.to_string()),
            ]);
        }
        let i = self.info(h)?;
        let size = self.size_of(h, &i);
        let parent = if i.parent == 0 || i.parent == ALL { format!("s{:X}", i.storage) } else { format!("o{:X}", i.parent) };
        let mut v = vec![
            p("object.id", id.into()),
            p("object.parent_id", parent),
            p("object.name", i.name.clone()),
            p("object.original_file_name", i.name),
            p("object.format", format!("{:#06x}", i.format)),
            p("object.content_type", (if i.format == FORMAT_ASSOCIATION { "folder" } else { "file" }).into()),
            p("object.can_delete", (i.protection == 0).to_string()),
            p("object.date_created", i.created),
            p("object.date_modified", i.modified),
        ];
        if let Some(s) = size {
            v.push(p("object.size", s.to_string()));
        }
        Ok(v)
    }

    /// Copies an object's bytes into `w`, calling `progress` with the
    /// running byte count.
    pub fn read_to(&self, id: &str, w: &mut dyn Write, progress: &mut dyn FnMut(u64)) -> Result<u64> {
        let h = handle(id)?;
        let mut total = 0u64;
        let r = self.session().run(op::GET_OBJECT, &[h], None, Some(&mut |b: &[u8]| {
            w.write_all(b)?;
            total += b.len() as u64;
            progress(total);
            Ok(true)
        }))?;
        if r.code != OK {
            bail!("read {id}: {}", code_name(r.code));
        }
        Ok(total)
    }

    /// The first storage of the device (Garmin watches have one).
    pub fn storage(&self) -> Result<Object> {
        self.children(ROOT)?.into_iter().find(|o| o.is_functional).ok_or_else(|| anyhow!("device has no storage"))
    }

    /// The child of `parent` with this name, compared without case, as the
    /// watch's FAT file system does.
    pub fn child(&self, parent: &str, name: &str) -> Result<Option<Object>> {
        Ok(self.children(parent)?.into_iter().find(|o| o.name.eq_ignore_ascii_case(name)))
    }

    /// Runs an MTP operation with a data phase from the device (Garmin's
    /// vendor operations) and returns the response code and the data.
    pub fn mtp_read(&self, op: u16, params: &[u32]) -> Result<(u32, Vec<u8>)> {
        let (r, data) = self.session().read(op, params).with_context(|| format!("MTP operation {op:#06x}"))?;
        Ok((r.code as u32, data))
    }

    /// The children of a folder including the ones the watch leaves out of
    /// the normal listing (GARMIN/Apps/Media holds the installed apps), by
    /// Garmin's vendor operation 0x9002 (GetObjectIds), as Express does.
    pub fn all_children(&self, parent: &Object) -> Result<Vec<Object>> {
        let mut out = self.children(&parent.id)?;
        let (Ok(storage), Ok(h)) = (handle(&self.storage()?.id), handle(&parent.id)) else { return Ok(out) };
        let (code, data) = self.mtp_read(0x9002, &[storage, h])?;
        if code != OK as u32 {
            return Ok(out);
        }
        for h in handles(&data).unwrap_or_default() {
            let id = format!("o{h:X}");
            if !out.iter().any(|o| o.id == id) {
                if let Ok(o) = self.object(&id) {
                    out.push(o);
                }
            }
        }
        Ok(out)
    }

    /// The object at a "/" separated path, also below folders the watch
    /// hides (see all_children).
    pub fn find_any(&self, path: &str) -> Result<Option<Object>> {
        let mut cur = self.storage()?;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            let next = match self.child(&cur.id, part)? {
                Some(o) => Some(o),
                None => self.all_children(&cur)?.into_iter().find(|o| o.name.eq_ignore_ascii_case(part)),
            };
            match next {
                Some(o) => cur = o,
                None => return Ok(None),
            }
        }
        Ok(Some(cur))
    }

    /// Free bytes on the device's storage.
    pub fn free_bytes(&self) -> Option<u64> {
        let st = self.storage().ok()?;
        self.storage_info(handle(&st.id).ok()?).ok().map(|s| s.free)
    }

    /// The object at a "/" separated path from the storage root, if present.
    pub fn find(&self, path: &str) -> Result<Option<Object>> {
        let mut cur = self.storage()?;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            match self.child(&cur.id, part)? {
                Some(o) => cur = o,
                None => return Ok(None),
            }
        }
        Ok(Some(cur))
    }

    /// Every object below `path` (depth first), with its path relative to it.
    pub fn walk(&self, path: &str) -> Result<Vec<(String, Object)>> {
        let mut out = Vec::new();
        let Some(root) = self.find(path)? else { return Ok(out) };
        let mut stack = vec![(String::new(), root.id)];
        while let Some((rel, id)) = stack.pop() {
            for o in self.children(&id)? {
                let p = if rel.is_empty() { o.name.clone() } else { format!("{rel}/{}", o.name) };
                if o.is_folder {
                    stack.push((p.clone(), o.id.clone()));
                }
                out.push((p, o));
            }
        }
        Ok(out)
    }

    /// The first `n` bytes of an object (GetPartialObject; a device without
    /// it sends the whole file, of which the rest is dropped).
    pub fn read_head(&self, id: &str, n: usize) -> Result<Vec<u8>> {
        let h = handle(id)?;
        let (r, mut data) = self.session().read(op::GET_PARTIAL_OBJECT, &[h, 0, n as u32])?;
        match r.code {
            OK => {}
            OPERATION_NOT_SUPPORTED => {
                data.clear();
                let r = self.session().run(op::GET_OBJECT, &[h], None, Some(&mut |b: &[u8]| {
                    let room = n - data.len();
                    data.extend_from_slice(&b[..b.len().min(room)]);
                    Ok(data.len() < n)
                }))?;
                if r.code != OK {
                    bail!("read {id}: {}", code_name(r.code));
                }
            }
            c => bail!("read {id}: {}", code_name(c)),
        }
        data.truncate(n);
        Ok(data)
    }

    pub fn read_path(&self, path: &str) -> Result<Vec<u8>> {
        let o = self.find(path)?.ok_or_else(|| anyhow!("{path}: not on the device"))?;
        let mut v = Vec::new();
        self.read_to(&o.id, &mut v, &mut |_| {})?;
        Ok(v)
    }

    /// The folder at a "/" separated path below `root`, created where missing.
    /// A folder the watch hides (GARMIN/APPS/MEDIA) is found with
    /// all_children, since creating it again fails.
    pub fn ensure_dir(&self, root: &str, path: &str) -> Result<String> {
        let mut cur = root.to_string();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            let found = match self.child(&cur, part)? {
                Some(o) => Some(o),
                None => self.object(&cur).and_then(|o| self.all_children(&o)).ok().and_then(|c| c.into_iter().find(|o| o.name.eq_ignore_ascii_case(part))),
            };
            cur = match found {
                Some(o) if o.is_folder || o.is_functional => o.id,
                Some(_) => bail!("{path}: {part} is a file"),
                None => self.create(&cur, part, 0, true)?,
            };
        }
        Ok(cur)
    }

    /// A new object below `parent` (a storage or a folder); returns its id.
    /// A device that lists SendObjectPropList (MTP 1.1 D.2.1) gets that, as
    /// WPD does on Windows: the fenix 9 creates folders with SendObjectInfo
    /// too, but never answers it for a file. Others get SendObjectInfo.
    fn create(&self, parent: &str, name: &str, size: u64, folder: bool) -> Result<String> {
        let (storage, ph) = if parent.starts_with('s') {
            (handle(parent)?, 0)
        } else {
            let h = handle(parent)?;
            (self.storage_of(h)?, h)
        };
        let format = if folder { FORMAT_ASSOCIATION } else { FORMAT_UNDEFINED };
        let r = if self.prop_list {
            // an ObjectPropList of one element: the file name (handle 0 for a
            // new object, data type string)
            let mut ds = Vec::new();
            ds.extend_from_slice(&1u32.to_le_bytes());
            ds.extend_from_slice(&0u32.to_le_bytes());
            ds.extend_from_slice(&PROP_OBJECT_FILE_NAME.to_le_bytes());
            ds.extend_from_slice(&0xFFFFu16.to_le_bytes());
            put_string(&mut ds, name);
            let params = [storage, ph, format as u32, (size >> 32) as u32, size as u32];
            self.session().run(op::SEND_OBJECT_PROP_LIST, &params, Some((ds.len() as u64, &mut &ds[..])), None)?
        } else {
            // the root is 0xFFFFFFFF here, 0 for SendObjectPropList
            let ph = if ph == 0 { ALL } else { ph };
            let ds = ObjectInfo::new_object(storage, ph, name, size, folder);
            self.session().run(op::SEND_OBJECT_INFO, &[storage, ph], Some((ds.len() as u64, &mut &ds[..])), None)?
        };
        if r.code != OK {
            bail!("create {name}: {}", code_name(r.code));
        }
        let h = *r.params.get(2).ok_or_else(|| anyhow!("create {name}: no handle in the response"))?;
        Ok(format!("o{h:X}"))
    }

    /// Writes a new file into `parent` and returns its object id.
    pub fn write_file(&self, parent: &str, name: &str, size: u64, r: &mut dyn Read, progress: &mut dyn FnMut(u64)) -> Result<String> {
        Ok(self.write_file_with(parent, name, size, r, progress, None)?.0)
    }

    /// write_file with the size of each bulk transfer given (`chunk`, else
    /// 1 MiB); also returns that size, for measuring.
    pub fn write_file_with(
        &self,
        parent: &str,
        name: &str,
        size: u64,
        r: &mut dyn Read,
        progress: &mut dyn FnMut(u64),
        chunk: Option<usize>,
    ) -> Result<(String, u32)> {
        let id = self.create(parent, name, size, false)?;
        let step = chunk.unwrap_or(CHUNK).max(1);
        let mut total = 0u64;
        let mut counted = Counting { r, total: &mut total, step, progress };
        let res = self.session().run(op::SEND_OBJECT, &[], Some((size, &mut counted)), None);
        let failed = match res {
            Ok(r) if r.code == OK => None,
            Ok(r) => Some(anyhow!("write {name}: {}", code_name(r.code))),
            Err(e) => Some(e.context(format!("write {name}"))),
        };
        if let Some(e) = failed {
            // The object exists from SendObjectInfo on; without its data it
            // is removed again (an interrupted transfer may leave the device
            // unable to answer, hence no error from this).
            let _ = self.delete(&id);
            return Err(e);
        }
        Ok((id, step as u32))
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.session().ok(op::DELETE_OBJECT, &[handle(id)?, 0], &format!("delete {id}"))?;
        Ok(())
    }

    /// Renames an object in place (its ObjectFileName property).
    pub fn rename(&self, id: &str, name: &str) -> Result<()> {
        let mut v = Vec::new();
        put_string(&mut v, name);
        let r = self.session().run(op::SET_OBJECT_PROP_VALUE, &[handle(id)?, PROP_OBJECT_FILE_NAME as u32], Some((v.len() as u64, &mut &v[..])), None)?;
        if r.code != OK {
            bail!("rename to {name}: {}", code_name(r.code));
        }
        Ok(())
    }

    /// Puts `r` at `dir/name` on the device and replaces a file already there.
    /// The new file is written under a temporary name first so that a failed
    /// transfer leaves the old file in place. After that the old file is
    /// deleted so that the new one can take its name. Returns the new id.
    pub fn replace_file(&self, dir: &str, name: &str, size: u64, r: &mut dyn Read, progress: &mut dyn FnMut(u64)) -> Result<String> {
        let storage = self.storage()?;
        let parent = self.ensure_dir(&storage.id, dir)?;
        let old = self.child(&parent, name)?;
        let tmp = format!("{name}.GarminSync-new");
        if let Some(stale) = self.child(&parent, &tmp)? {
            self.delete(&stale.id)?;
        }
        let new = self.write_file(&parent, &tmp, size, r, progress)?;
        if let Some(old) = old {
            self.delete(&old.id).with_context(|| format!("delete old {name}"))?;
        }
        self.rename(&new, name)?;
        Ok(new)
    }

    /// Writes a file under its final name, the old one deleted first, as
    /// Express writes unlock files: the fenix 6 refuses to rename a file to
    /// a .unl name, so replace_file can not write those.
    pub fn write_direct(&self, dir: &str, name: &str, size: u64, r: &mut dyn Read) -> Result<String> {
        let storage = self.storage()?;
        let parent = self.ensure_dir(&storage.id, dir)?;
        for n in [name.to_string(), format!("{name}.GarminSync-new")] {
            if let Some(old) = self.child(&parent, &n)? {
                self.delete(&old.id).with_context(|| format!("delete old {n}"))?;
            }
        }
        self.write_file(&parent, name, size, r, &mut |_| {})
    }
}

/// A reader that reports the bytes read so far every `step` bytes.
struct Counting<'a> {
    r: &'a mut dyn Read,
    total: &'a mut u64,
    step: usize,
    progress: &'a mut dyn FnMut(u64),
}

impl Read for Counting<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let want = buf.len().min(self.step);
        let n = self.r.read(&mut buf[..want])?;
        *self.total += n as u64;
        (self.progress)(*self.total);
        Ok(n)
    }
}

/// All MTP devices on USB right now: the id has the WPD form (vendor,
/// product, serial) so that devid's functions read it as on Windows.
pub fn devices() -> Result<Vec<DeviceInfo>> {
    usb::devices()
}

/// How many Garmin devices are connected in Garmin USB mode right now.
pub fn garmin_mode_count() -> usize {
    usb::count(GARMIN_VID, GARMIN_MODE_PID)
}

pub use usb::{DeviceWatch, watch_devices};

mod usb {
    use super::*;
    use rusb::{Context as UsbContext, Device as UsbDevice, DeviceHandle, Direction, TransferType, UsbContext as _};
    use std::time::Duration;

    /// No timeout: a transfer ends when the device answers or goes away.
    const WAIT: Duration = Duration::ZERO;

    struct Usb {
        h: DeviceHandle<UsbContext>,
        iface: u8,
        ep_in: u8,
        ep_out: u8,
        packet: usize,
    }

    impl Transport for Usb {
        fn send(&mut self, data: &[u8]) -> Result<()> {
            trace(">", data);
            let mut off = 0;
            loop {
                let n = self.h.write_bulk(self.ep_out, &data[off..], WAIT)?;
                off += n;
                if off >= data.len() {
                    return Ok(());
                }
            }
        }
        fn recv(&mut self, buf: &mut [u8]) -> Result<usize> {
            trace("< wait", &[]);
            let n = self.h.read_bulk(self.ep_in, buf, WAIT)?;
            trace("<", &buf[..n]);
            Ok(n)
        }
        fn max_packet(&self) -> usize {
            self.packet
        }
    }

    impl Drop for Usb {
        fn drop(&mut self) {
            let _ = self.h.release_interface(self.iface);
        }
    }

    /// The MTP interface of a device: still image class 6/1/1, or a vendor
    /// specific interface named "MTP" (as many phones and watches have), with
    /// its bulk in, bulk out and packet size.
    fn mtp_interface(d: &UsbDevice<UsbContext>, h: Option<&DeviceHandle<UsbContext>>) -> Option<(u8, u8, u8, usize)> {
        let cfg = d.active_config_descriptor().or_else(|_| d.config_descriptor(0)).ok()?;
        for i in cfg.interfaces() {
            for a in i.descriptors() {
                let image = a.class_code() == 6 && a.sub_class_code() == 1 && a.protocol_code() == 1;
                let named = a.class_code() == 0xFF
                    && h.is_some_and(|h| text(h, a.description_string_index()).trim() == "MTP");
                if !image && !named {
                    continue;
                }
                let bulk = |dir: Direction| a.endpoint_descriptors().find(|e| e.transfer_type() == TransferType::Bulk && e.direction() == dir);
                if let (Some(i_), Some(o)) = (bulk(Direction::In), bulk(Direction::Out)) {
                    return Some((a.interface_number(), i_.address(), o.address(), i_.max_packet_size() as usize));
                }
            }
        }
        None
    }

    /// The models read from the watches, by device id.
    static NAMES: Mutex<std::collections::BTreeMap<String, String>> = Mutex::new(std::collections::BTreeMap::new());

    /// The model in a device's MTP DeviceInfo (an operation outside a
    /// session); None when another program (or an open Device) holds the
    /// interface.
    fn model(d: &UsbDevice<UsbContext>, h: DeviceHandle<UsbContext>) -> Option<String> {
        let (iface, ep_in, ep_out, packet) = mtp_interface(d, Some(&h))?;
        let _ = h.set_auto_detach_kernel_driver(true);
        h.claim_interface(iface).ok()?;
        let mut s = Session { t: Box::new(Usb { h, iface, ep_in, ep_out, packet: packet.max(64) }), tid: 0, open: false };
        let (r, data) = s.read(op::GET_DEVICE_INFO, &[]).ok()?;
        if r.code != OK {
            return None;
        }
        UsbDeviceInfo::parse(&data).ok().map(|i| i.model).filter(|m| !m.is_empty())
    }

    /// A USB string descriptor in the device's first language (UTF-16 as the
    /// device sends it; an empty string when it has none).
    fn text(h: &DeviceHandle<UsbContext>, i: Option<u8>) -> String {
        let Some(i) = i else { return String::new() };
        let lang = h.read_languages(WAIT).ok().and_then(|l| l.first().copied());
        match lang {
            Some(l) => {
                let mut buf = [0u8; 255];
                // GET_DESCRIPTOR (string), from the device, standard request
                match h.read_control(0x80, 0x06, 0x0300 | i as u16, l.lang_id(), &mut buf, WAIT) {
                    Ok(n) if n >= 2 => {
                        let n = (buf[0] as usize).min(n);
                        let units: Vec<u16> = buf[2..n].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                        String::from_utf16_lossy(&units)
                    }
                    _ => String::new(),
                }
            }
            None => h.read_string_descriptor_ascii(i).unwrap_or_default(),
        }
    }

    fn id_of(vid: u16, pid: u16, serial: &str, bus: u8, addr: u8) -> String {
        let s = if serial.is_empty() { format!("bus{bus}-{addr}") } else { serial.to_ascii_lowercase() };
        format!(r"\\?\usb#vid_{vid:04x}&pid_{pid:04x}#{s}#mtp")
    }

    pub fn devices() -> Result<Vec<DeviceInfo>> {
        let ctx = UsbContext::new().context("libusb")?;
        let mut out = Vec::new();
        for d in ctx.devices().context("USB devices")?.iter() {
            let Ok(desc) = d.device_descriptor() else { continue };
            // Opening a device only to read its strings needs no claim.
            let h = d.open().ok();
            if mtp_interface(&d, h.as_ref()).is_none() {
                continue;
            }
            let serial = h.as_ref().map(|h| text(h, desc.serial_number_string_index())).unwrap_or_default();
            let id = id_of(desc.vendor_id(), desc.product_id(), &serial, d.bus_number(), d.address());
            let mut name = h.as_ref().map(|h| text(h, desc.product_string_index())).unwrap_or_default();
            if name.is_empty() {
                // Garmin watches have no product string (macOS lists them as
                // "Composite Device"); the model comes from MTP's DeviceInfo,
                // as on Windows, once per watch.
                let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(n) = names.get(&id) {
                    name = n.clone();
                } else if let Some(m) = h.and_then(|h| model(&d, h)) {
                    names.insert(id.clone(), m.clone());
                    name = m;
                }
            }
            out.push(DeviceInfo { id, name });
        }
        Ok(out)
    }

    pub fn count(vid: u16, pid: u16) -> usize {
        let Ok(ctx) = UsbContext::new() else { return 0 };
        let Ok(list) = ctx.devices() else { return 0 };
        list.iter().filter(|d| d.device_descriptor().is_ok_and(|x| x.vendor_id() == vid && x.product_id() == pid)).count()
    }

    pub fn open(id: &str) -> Result<Box<dyn Transport>> {
        let ctx = UsbContext::new().context("libusb")?;
        for d in ctx.devices()?.iter() {
            let Ok(desc) = d.device_descriptor() else { continue };
            let Ok(h) = d.open() else { continue };
            let serial = text(&h, desc.serial_number_string_index());
            if id_of(desc.vendor_id(), desc.product_id(), &serial, d.bus_number(), d.address()) != id {
                continue;
            }
            let (iface, ep_in, ep_out, packet) = mtp_interface(&d, Some(&h)).ok_or_else(|| anyhow!("{id}: no MTP interface"))?;
            let _ = h.set_auto_detach_kernel_driver(true);
            if let Err(e) = h.claim_interface(iface) {
                // On macOS the system's photo import (ptpcamerad) opens
                // devices of the still image class as they arrive.
                let hint = if cfg!(target_os = "macos") {
                    ": another program holds the watch (macOS's photo import, Image Capture, Android File Transfer?). \
                     Quit those, or run `killall ptpcamerad` in Terminal, then connect again"
                } else {
                    ": another program holds the watch"
                };
                bail!("claim the MTP interface ({e}){hint}");
            }
            return Ok(Box::new(Usb { h, iface, ep_in, ep_out, packet: packet.max(64) }));
        }
        bail!("{id}: not connected")
    }

    /// Calls `on_change` on a thread of its own whenever a Garmin device
    /// arrives or leaves, for as long as the returned guard lives (libusb's
    /// hotplug events; the events that come together give one call).
    pub struct DeviceWatch {
        ctx: UsbContext,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
        _reg: Option<rusb::Registration<UsbContext>>,
    }

    impl Drop for DeviceWatch {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            self._reg.take();
            self.ctx.interrupt_handle_events();
        }
    }

    struct Hook(std::sync::mpsc::Sender<()>);

    impl rusb::Hotplug<UsbContext> for Hook {
        fn device_arrived(&mut self, _d: UsbDevice<UsbContext>) {
            let _ = self.0.send(());
        }
        fn device_left(&mut self, _d: UsbDevice<UsbContext>) {
            let _ = self.0.send(());
        }
    }

    pub fn watch_devices(on_change: impl Fn() + Send + 'static) -> Result<DeviceWatch> {
        if !rusb::has_hotplug() {
            bail!("this libusb has no hotplug events");
        }
        let ctx = UsbContext::new().context("libusb")?;
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::Builder::new().name("device-watch".into()).spawn(move || {
            while rx.recv().is_ok() {
                while rx.try_recv().is_ok() {}
                on_change();
            }
        })?;
        let reg = rusb::HotplugBuilder::new().vendor_id(GARMIN_VID).enumerate(false).register(&ctx, Box::new(Hook(tx)))?;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (c, s) = (ctx.clone(), stop.clone());
        std::thread::Builder::new().name("usb-events".into()).spawn(move || {
            while !s.load(std::sync::atomic::Ordering::SeqCst) {
                if c.handle_events(None).is_err() {
                    break;
                }
            }
        })?;
        Ok(DeviceWatch { ctx, stop, _reg: Some(reg) })
    }
}

#[cfg(test)]
mod tests {
    //! The protocol against a simulated MTP device: a storage with folders
    //! and files (one hidden from the normal listing, as GARMIN/Apps/Media),
    //! answering the operations above. Its transfers behave as USB bulk
    //! transfers: a read ends when the buffer is full or at a short packet,
    //! a data phase whose length is a whole number of packets ends with a
    //! zero-length packet, and a transfer shorter than a packet ends the
    //! host's data phase (a header sent alone would be an error).
    use super::*;
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::{Arc, Mutex as M};

    const P: usize = 512;
    const SID: u32 = 0x0001_0001;

    #[derive(Clone)]
    struct Obj {
        parent: u32,
        name: String,
        folder: bool,
        hidden: bool,
        data: Vec<u8>,
    }

    #[derive(Default)]
    struct Fake {
        objs: BTreeMap<u32, Obj>,
        next: u32,
        // device to host transfers, each a Vec (empty = zero-length packet)
        outq: VecDeque<Vec<u8>>,
        // the host's data phase being received
        inbuf: Vec<u8>,
        pending: Option<(u16, u32, Vec<u32>)>,
        // the command waiting for its data phase
        cmd: Option<(u16, u32, Vec<u32>)>,
        session: bool,
        ops: Vec<u16>,
        errors: Vec<String>,
        partial: bool,
        // as the fenix 9: SendObjectPropList listed, no answer to SendObjectInfo for a file
        no_prop_list: bool,
    }

    #[derive(Clone)]
    struct Link(Arc<M<Fake>>);

    impl Fake {
        fn add(&mut self, parent: u32, name: &str, folder: bool, hidden: bool, data: &[u8]) -> u32 {
            self.next += 1;
            self.objs.insert(self.next, Obj { parent, name: name.into(), folder, hidden, data: data.to_vec() });
            self.next
        }

        fn queue(&mut self, kind: u16, code: u16, tid: u32, payload: &[u8], params: &[u32]) {
            let mut c = container(kind, code, tid, params, (12 + 4 * params.len() + payload.len()) as u32);
            c.extend_from_slice(payload);
            let len = c.len();
            self.outq.push_back(c);
            if kind == 2 && len % P == 0 {
                self.outq.push_back(Vec::new());
            }
        }

        fn info(&self, h: u32) -> Vec<u8> {
            let o = &self.objs[&h];
            let mut b = ObjectInfo::new_object(SID, if o.parent == 0 { 0 } else { o.parent }, &o.name, o.data.len() as u64, o.folder);
            // the dataset again with dates, as a watch sends it
            b.truncate(b.len() - 3);
            put_string(&mut b, "20261128T100000");
            put_string(&mut b, "20261128T100500");
            put_string(&mut b, "");
            b
        }

        fn command(&mut self, code: u16, tid: u32, p: Vec<u32>, data: Option<Vec<u8>>) {
            self.ops.push(code);
            let ok = |f: &mut Fake, payload: &[u8], params: &[u32]| {
                if !payload.is_empty() || matches!(code, 0x1001 | 0x1004 | 0x1005 | 0x1007 | 0x1008 | 0x1009 | 0x101B | 0x9002 | 0x9803) {
                    f.queue(2, code, tid, payload, &[]);
                }
                f.queue(3, OK, tid, &[], params);
            };
            let fail = |f: &mut Fake, c: u16| f.queue(3, c, tid, &[], &[]);
            if code != 0x1001 && code != 0x1002 && !self.session {
                return fail(self, 0x2003);
            }
            match code {
                0x1001 => {
                    let mut b = vec![100, 0, 6, 0, 0, 0, 100, 0];
                    put_string(&mut b, "microsoft.com: 1.0; garmin.com: 1.0;");
                    b.extend_from_slice(&[0, 0]);
                    let ops: &[u16] = if self.no_prop_list { &[0x1001, 0x100C] } else { &[0x1001, 0x100C, 0x9808] };
                    b.extend_from_slice(&(ops.len() as u32).to_le_bytes());
                    for o in ops {
                        b.extend_from_slice(&o.to_le_bytes());
                    }
                    for _ in 0..4 {
                        b.extend_from_slice(&0u32.to_le_bytes());
                    }
                    for s in ["Garmin", "fenix 9 Pro", "6.74", "0000aaaa"] {
                        put_string(&mut b, s);
                    }
                    ok(self, &b, &[]);
                }
                0x1002 => {
                    if self.session {
                        return fail(self, SESSION_ALREADY_OPEN);
                    }
                    self.session = true;
                    ok(self, &[], &[]);
                }
                0x1003 => {
                    self.session = false;
                    ok(self, &[], &[]);
                }
                0x1004 => {
                    let mut b = 1u32.to_le_bytes().to_vec();
                    b.extend_from_slice(&SID.to_le_bytes());
                    ok(self, &b, &[]);
                }
                0x1005 => {
                    let mut b = vec![3, 0, 2, 0, 0, 0];
                    b.extend_from_slice(&(32u64 << 30).to_le_bytes());
                    b.extend_from_slice(&(20u64 << 30).to_le_bytes());
                    b.extend_from_slice(&0u32.to_le_bytes());
                    put_string(&mut b, "Primary");
                    put_string(&mut b, "");
                    ok(self, &b, &[]);
                }
                0x1007 if p[0] == ALL && p[2] != ALL && p[2] != 0 => fail(self, 0x201D),
                0x1007 | 0x9002 => {
                    let parent = if code == 0x1007 { if p[2] == ALL { 0 } else { p[2] } } else if p[1] == ALL { 0 } else { p[1] };
                    let hs: Vec<u32> = self.objs.iter().filter(|(_, o)| o.parent == parent && (code == 0x9002 || !o.hidden)).map(|(h, _)| *h).collect();
                    let mut b = (hs.len() as u32).to_le_bytes().to_vec();
                    for h in hs {
                        b.extend_from_slice(&h.to_le_bytes());
                    }
                    ok(self, &b, &[]);
                }
                0x1008 if self.objs.contains_key(&p[0]) => {
                    let b = self.info(p[0]);
                    ok(self, &b, &[]);
                }
                0x1009 if self.objs.contains_key(&p[0]) => {
                    let b = self.objs[&p[0]].data.clone();
                    ok(self, &b, &[]);
                }
                0x101B if self.objs.contains_key(&p[0]) => {
                    if !self.partial {
                        return fail(self, OPERATION_NOT_SUPPORTED);
                    }
                    let d = &self.objs[&p[0]].data;
                    let b = d[(p[1] as usize).min(d.len())..((p[1] + p[2]) as usize).min(d.len())].to_vec();
                    ok(self, &b, &[]);
                }
                0x100B if self.objs.contains_key(&p[0]) => {
                    self.objs.remove(&p[0]);
                    ok(self, &[], &[]);
                }
                0x100C => {
                    let d = data.unwrap_or_default();
                    let i = ObjectInfo::parse(&d).unwrap();
                    let parent = if p[1] == ALL { 0 } else { p[1] };
                    if p[0] != SID || i.storage != SID || (parent != 0 && !self.objs.get(&parent).is_some_and(|o| o.folder)) {
                        return fail(self, 0x201A);
                    }
                    if i.format != FORMAT_ASSOCIATION && !self.no_prop_list {
                        // the fenix 9 does not answer this; here it is an error
                        self.errors.push(format!("SendObjectInfo for the file {}", i.name));
                    }
                    let h = self.add(parent, &i.name, i.format == FORMAT_ASSOCIATION, false, &[]);
                    self.pending = Some((0x100C, h, vec![i.size]));
                    ok(self, &[], &[SID, p[1], h]);
                }
                0x9808 => {
                    let d = data.unwrap_or_default();
                    let mut c = Cursor::new(&d);
                    let n = c.u32().unwrap();
                    let mut name = String::new();
                    for _ in 0..n {
                        let (h, code, kind) = (c.u32().unwrap(), c.u16().unwrap(), c.u16().unwrap());
                        assert_eq!((h, kind), (0, 0xFFFF));
                        if code == PROP_OBJECT_FILE_NAME {
                            name = c.string().unwrap();
                        }
                    }
                    let parent = p[1];
                    if p[0] != SID || (parent != 0 && !self.objs.get(&parent).is_some_and(|o| o.folder)) {
                        return fail(self, 0x201A);
                    }
                    let size = ((p[3] as u64) << 32 | p[4] as u64) as u32;
                    let h = self.add(parent, &name, p[2] as u16 == FORMAT_ASSOCIATION, false, &[]);
                    self.pending = Some((0x9808, h, vec![size]));
                    ok(self, &[], &[SID, p[1], h]);
                }
                0x100D => {
                    let Some((_, h, sz)) = self.pending.take() else { return fail(self, 0x2002) };
                    let d = data.unwrap_or_default();
                    if d.len() as u32 != sz[0] {
                        self.errors.push(format!("SendObject: {} bytes, announced {}", d.len(), sz[0]));
                    }
                    self.objs.get_mut(&h).unwrap().data = d;
                    ok(self, &[], &[]);
                }
                0x9804 if self.objs.contains_key(&p[0]) && p[1] == PROP_OBJECT_FILE_NAME as u32 => {
                    let name = Cursor::new(&data.unwrap_or_default()).string().unwrap();
                    self.objs.get_mut(&p[0]).unwrap().name = name;
                    ok(self, &[], &[]);
                }
                0x9803 if self.objs.contains_key(&p[0]) => {
                    let b = (self.objs[&p[0]].data.len() as u64).to_le_bytes();
                    ok(self, &b, &[]);
                }
                _ => fail(self, 0x2009),
            }
        }
    }

    impl Transport for Link {
        fn send(&mut self, data: &[u8]) -> Result<()> {
            let mut f = self.0.lock().unwrap();
            if f.inbuf.is_empty() {
                if data.is_empty() {
                    return Ok(()); // the zero-length packet after a phase
                }
                let kind = u16::from_le_bytes([data[4], data[5]]);
                let code = u16::from_le_bytes([data[6], data[7]]);
                let tid = u32::from_le_bytes(data[8..12].try_into().unwrap());
                if kind == 1 {
                    let outside = code == 0x1001 || code == 0x1002;
                    if (outside && !f.session) != (tid == 0) {
                        f.errors.push(format!("operation {code:#06x} with transaction id {tid}"));
                    }
                    let n = (data.len() - 12) / 4;
                    let p = (0..n).map(|i| u32::from_le_bytes(data[12 + 4 * i..16 + 4 * i].try_into().unwrap())).collect();
                    let needs_data = code == 0x100C || code == 0x100D || code == 0x9804 || code == 0x9808;
                    if needs_data {
                        f.cmd = Some((code, tid, p));
                    } else {
                        f.command(code, tid, p, None);
                    }
                    return Ok(());
                }
            }
            if f.inbuf.is_empty() && data.len() != 12 {
                // the fenix 9 takes the first transfer as the header only
                f.errors.push(format!("data header sent with {} bytes of data in its transfer", data.len() - 12));
            }
            let header = f.inbuf.is_empty();
            f.inbuf.extend_from_slice(data);
            let total = u32::from_le_bytes(f.inbuf[0..4].try_into().unwrap()) as usize;
            let short = !header && (data.len() % P != 0 || data.is_empty());
            if f.inbuf.len() >= total {
                if f.inbuf.len() > total {
                    f.errors.push("data phase longer than its header".into());
                }
                let d = f.inbuf[12..total.min(f.inbuf.len())].to_vec();
                f.inbuf.clear();
                let (code, tid, p) = f.cmd.take().unwrap();
                f.command(code, tid, p, Some(d));
            } else if short {
                let at = f.inbuf.len();
                f.errors.push(format!("data phase ended by a short transfer at {at} of {total} bytes"));
                f.inbuf.clear();
            }
            Ok(())
        }

        fn recv(&mut self, buf: &mut [u8]) -> Result<usize> {
            let mut f = self.0.lock().unwrap();
            let Some(mut t) = f.outq.pop_front() else { bail!("the device has nothing to send") };
            if t.len() > buf.len() {
                let rest = t.split_off(buf.len());
                f.outq.push_front(rest);
            }
            buf[..t.len()].copy_from_slice(&t);
            Ok(t.len())
        }

        fn max_packet(&self) -> usize {
            P
        }
    }

    fn watch() -> (Arc<M<Fake>>, Device) {
        watch_with(false)
    }

    fn watch_with(no_prop_list: bool) -> (Arc<M<Fake>>, Device) {
        let mut f = Fake { no_prop_list, ..Default::default() };
        let garmin = f.add(0, "GARMIN", true, false, &[]);
        let apps = f.add(garmin, "Apps", true, false, &[]);
        f.add(apps, "Media", true, true, &[]);
        f.add(garmin, "GarminDevice.xml", false, false, b"<Device><Model>fenix</Model></Device>");
        // sizes around whole packets: one data phase ends with a zero-length packet
        f.add(garmin, "exact.bin", false, false, &vec![7u8; 2 * P - 12]);
        f.add(garmin, "big.bin", false, false, &(0..3_000_000u32).map(|i| i as u8).collect::<Vec<_>>());
        let link = Arc::new(M::new(f));
        let d = Device::on(Box::new(Link(link.clone()))).unwrap();
        (link, d)
    }

    #[test]
    fn lists_reads_and_finds_hidden_folders() {
        let (link, d) = watch();
        let st = d.storage().unwrap();
        assert_eq!(st.id, "s10001");
        assert_eq!(st.name, "Primary");
        assert_eq!(d.free_bytes(), Some(20 << 30));
        let garmin = d.child(&st.id, "garmin").unwrap().unwrap();
        assert!(garmin.is_folder);
        let names: Vec<String> = d.children(&garmin.id).unwrap().into_iter().map(|o| o.name).collect();
        assert_eq!(names, ["Apps", "GarminDevice.xml", "exact.bin", "big.bin"]);
        assert_eq!(d.read_path("GARMIN/GarminDevice.xml").unwrap(), b"<Device><Model>fenix</Model></Device>");
        assert_eq!(d.read_path("GARMIN/exact.bin").unwrap(), vec![7u8; 2 * P - 12]);
        let mut n = 0u64;
        let mut big = Vec::new();
        let o = d.find("GARMIN/big.bin").unwrap().unwrap();
        assert_eq!(o.size, Some(3_000_000));
        d.read_to(&o.id, &mut big, &mut |t| n = t).unwrap();
        assert_eq!((big.len(), n), (3_000_000, 3_000_000));
        assert!(big.iter().enumerate().all(|(i, b)| *b == i as u8));
        // Media only through Garmin's 0x9002
        assert!(d.find("GARMIN/Apps/Media").unwrap().is_none());
        assert!(d.find_any("GARMIN/Apps/Media").unwrap().unwrap().is_folder);
        // the head of a file, with and without GetPartialObject
        assert_eq!(d.read_head(&o.id, 4).unwrap(), [0, 1, 2, 3]);
        link.lock().unwrap().partial = true;
        assert_eq!(d.read_head(&o.id, 5).unwrap(), [0, 1, 2, 3, 4]);
        let props = d.properties(&o.id).unwrap();
        assert!(props.contains(&("object.size".into(), "3000000".into())));
        assert!(props.contains(&("object.date_modified".into(), "20261128T100500".into())));
        let dev = d.properties(ROOT).unwrap();
        assert!(dev.contains(&("device.serial_number".into(), "0000aaaa".into())));
        assert!(link.lock().unwrap().errors.is_empty());
    }

    #[test]
    fn writes_replaces_renames_and_deletes() {
        let (link, d) = watch();
        // a new folder path, then files whose data phases end at every case:
        // short, a whole number of packets (zero-length packet), several MiB
        for (name, size) in [("a.txt", 10usize), ("b.bin", P - 12), ("c.bin", 3 * P - 12), ("d.bin", 2_500_000)] {
            let data: Vec<u8> = (0..size).map(|i| (i * 7) as u8).collect();
            let id = d.replace_file("GARMIN/Apps/SETTINGS", name, size as u64, &mut &data[..], &mut |_| {}).unwrap();
            assert_eq!(d.object(&id).unwrap().name, name);
            assert_eq!(d.read_path(&format!("GARMIN/Apps/SETTINGS/{name}")).unwrap(), data);
        }
        // replacing keeps one file of that name and no temporary one
        let id = d.replace_file("GARMIN/Apps/SETTINGS", "a.txt", 3, &mut &b"new"[..], &mut |_| {}).unwrap();
        let dir = d.find("GARMIN/Apps/SETTINGS").unwrap().unwrap();
        let names: Vec<String> = d.children(&dir.id).unwrap().into_iter().map(|o| o.name).collect();
        assert_eq!(names, ["b.bin", "c.bin", "d.bin", "a.txt"]);
        assert_eq!(d.read_path("GARMIN/Apps/SETTINGS/a.txt").unwrap(), b"new");
        d.delete(&id).unwrap();
        assert!(d.find("GARMIN/Apps/SETTINGS/a.txt").unwrap().is_none());
        // into the hidden folder: found, not created again
        let media = d.ensure_dir(&d.storage().unwrap().id, "GARMIN/Apps/Media").unwrap();
        assert_eq!(media, d.find_any("GARMIN/Apps/Media").unwrap().unwrap().id);
        // a reader that ends early fails and leaves no object behind
        let e = d.write_direct("GARMIN", "short.bin", 100, &mut &b"only 13 bytes"[..]).unwrap_err();
        assert!(format!("{e:#}").contains("before its size"), "{e:#}");
        assert!(d.find("GARMIN/short.bin").unwrap().is_none());
        let f = link.lock().unwrap();
        assert!(f.errors.is_empty(), "{:?}", f.errors);
        assert!(f.ops.contains(&0x9804) && f.ops.contains(&0x9808));
    }

    // a device without SendObjectPropList gets SendObjectInfo
    #[test]
    fn writes_with_send_object_info() {
        let (link, d) = watch_with(true);
        let data = vec![9u8; 5000];
        d.replace_file("GARMIN/New", "x.bin", 5000, &mut &data[..], &mut |_| {}).unwrap();
        assert_eq!(d.read_path("GARMIN/New/x.bin").unwrap(), data);
        let f = link.lock().unwrap();
        assert!(f.errors.is_empty(), "{:?}", f.errors);
        assert!(f.ops.contains(&0x100C) && !f.ops.contains(&0x9808));
    }

    #[test]
    fn errors_name_the_response() {
        let (_, d) = watch();
        let e = d.delete("o999").unwrap_err();
        assert!(format!("{e:#}").contains("Invalid Object Handle (0x2009)"), "{e:#}");
    }
}

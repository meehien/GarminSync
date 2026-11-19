//! MTP access through Windows Portable Devices (WPD).
//!
//! Garmin watches since about 2019 enumerate as MTP devices. WPD is the
//! system's own MTP stack, so it needs no driver and coexists with Explorer
//! and Garmin Express, which hold their own sessions on the same device.

use std::io::{Read, Write};

use anyhow::{Context, Result, anyhow, bail};
use windows::Win32::Devices::PortableDevices::*;
use windows::Win32::Foundation::{PROPERTYKEY, S_FALSE};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    IStream, STGM_READ, STGC_DEFAULT,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, PWSTR};

/// The object id WPD gives the root of every device.
pub const ROOT: &str = "DEVICE";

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

/// Held for as long as a Device is open. MTP runs one transaction at a time,
/// so a second session that reads the watch while another one does gets
/// ERROR_BUSY (0x800700AA). A named mutex makes every open wait for the one
/// before it, in this process and in any other GarminSync process (app and
/// CLI). The wait ends when the owner releases it, or when Windows gives it
/// on because the owner died (WAIT_ABANDONED).
struct DeviceLock(windows::Win32::Foundation::HANDLE);

impl DeviceLock {
    fn take() -> Result<DeviceLock> {
        use windows::Win32::System::Threading::{CreateMutexW, INFINITE, WaitForSingleObject};
        unsafe {
            let h = CreateMutexW(None, false, &HSTRING::from("Local\\GarminSync-device")).context("device mutex")?;
            let _ = WaitForSingleObject(h, INFINITE);
            Ok(DeviceLock(h))
        }
    }
}

impl Drop for DeviceLock {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::ReleaseMutex;
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

pub struct Device {
    dev: IPortableDevice,
    content: IPortableDeviceContent,
    props: IPortableDeviceProperties,
    resources: IPortableDeviceResources,
    _lock: DeviceLock,
}

fn init_com() {
    // A second call on the same thread returns S_FALSE or RPC_E_CHANGED_MODE;
    // either way COM is usable, so the result is not checked.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// All MTP devices Windows knows of right now, with their friendly names.
pub fn devices() -> Result<Vec<DeviceInfo>> {
    init_com();
    unsafe {
        let mgr: IPortableDeviceManager =
            CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER)
                .context("PortableDeviceManager")?;
        mgr.RefreshDeviceList()?;
        let mut n = 0u32;
        mgr.GetDevices(std::ptr::null_mut(), &mut n)?;
        let mut ids = vec![PWSTR::null(); n as usize];
        if n > 0 {
            mgr.GetDevices(ids.as_mut_ptr(), &mut n)?;
        }
        let mut out = Vec::new();
        for p in ids.into_iter().take(n as usize) {
            let id = take_pwstr(p);
            let h = HSTRING::from(id.as_str());
            let mut len = 0u32;
            let _ = mgr.GetDeviceFriendlyName(&h, PWSTR::null(), &mut len);
            let mut buf = vec![0u16; len as usize + 1];
            let name = match mgr.GetDeviceFriendlyName(&h, PWSTR(buf.as_mut_ptr()), &mut len) {
                Ok(()) => String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]),
                Err(_) => String::new(),
            };
            out.push(DeviceInfo { id, name });
        }
        Ok(out)
    }
}

impl Device {
    /// Opens a device for reading, or for reading and writing.
    pub fn open(id: &str, write: bool) -> Result<Device> {
        init_com();
        let lock = DeviceLock::take()?;
        unsafe {
            let client: IPortableDeviceValues =
                CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)?;
            client.SetStringValue(&WPD_CLIENT_NAME, &HSTRING::from("GarminSync"))?;
            client.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 0)?;
            client.SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 1)?;
            client.SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0)?;
            client.SetUnsignedIntegerValue(&WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE, 0x20000)?; // SECURITY_IMPERSONATION
            let access = if write { 0xC0000000 } else { 0x80000000 }; // GENERIC_READ (| GENERIC_WRITE)
            client.SetUnsignedIntegerValue(&WPD_CLIENT_DESIRED_ACCESS, access)?;
            let dev: IPortableDevice =
                CoCreateInstance(&PortableDeviceFTM, None, CLSCTX_INPROC_SERVER)?;
            dev.Open(&HSTRING::from(id), &client).with_context(|| format!("open {id}"))?;
            let content = dev.Content()?;
            let props = content.Properties()?;
            let resources = content.Transfer()?;
            Ok(Device { dev, content, props, resources, _lock: lock })
        }
    }

    pub fn children(&self, parent: &str) -> Result<Vec<Object>> {
        let mut ids = Vec::new();
        unsafe {
            let e = self.content.EnumObjects(0, &HSTRING::from(parent), None).with_context(|| format!("list {parent}"))?;
            loop {
                let mut batch = [PWSTR::null(); 64];
                let mut got = 0u32;
                let hr = e.Next(&mut batch, &mut got);
                for p in batch.iter().take(got as usize) {
                    ids.push(take_pwstr(*p));
                }
                if hr == S_FALSE || got == 0 {
                    break;
                }
                hr.ok().with_context(|| format!("list {parent}"))?;
            }
        }
        ids.iter().map(|id| self.object(id)).collect()
    }

    pub fn object(&self, id: &str) -> Result<Object> {
        unsafe {
            let v = self.props.GetValues(&HSTRING::from(id), None).with_context(|| format!("properties of {id}"))?;
            let name = v
                .GetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME)
                .or_else(|_| v.GetStringValue(&WPD_OBJECT_NAME))
                .map(take_pwstr)
                .unwrap_or_else(|_| id.to_string());
            let ct: GUID = v.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE).unwrap_or_default();
            let size = v.GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE).ok();
            Ok(Object {
                id: id.to_string(),
                name,
                is_folder: ct == WPD_CONTENT_TYPE_FOLDER,
                is_functional: ct == WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT,
                size,
            })
        }
    }

    /// Every property the driver reports for an object, as (key, value) text.
    pub fn properties(&self, id: &str) -> Result<Vec<(String, String)>> {
        let mut out = Vec::new();
        unsafe {
            let v = self.props.GetValues(&HSTRING::from(id), None).with_context(|| format!("properties of {id}"))?;
            let mut n = 0u32;
            v.GetCount(&mut n)?;
            for i in 0..n {
                let mut key = PROPERTYKEY::default();
                let mut pv = PROPVARIANT::default();
                if v.GetAt(i, &mut key, &mut pv).is_err() {
                    continue;
                }
                let text = match PropVariantToStringAlloc(&pv) {
                    Ok(p) => take_pwstr(p),
                    Err(_) => format!("<vt {}>", pv.vt().0),
                };
                let _ = PropVariantClear(&mut pv);
                out.push((key_name(&key), text));
            }
        }
        Ok(out)
    }

    /// Copies an object's default resource (the file's bytes) into `w`,
    /// calling `progress` with the running byte count.
    pub fn read_to(&self, id: &str, w: &mut dyn Write, progress: &mut dyn FnMut(u64)) -> Result<u64> {
        unsafe {
            let mut optimal = 0u32;
            let mut stream: Option<IStream> = None;
            self.resources.GetStream(
                &HSTRING::from(id),
                &WPD_RESOURCE_DEFAULT,
                STGM_READ.0,
                &mut optimal,
                &mut stream,
            )
            .with_context(|| format!("read {id}"))?;
            let stream = stream.ok_or_else(|| anyhow!("no stream"))?;
            let mut buf = vec![0u8; (optimal as usize).clamp(64 * 1024, 4 * 1024 * 1024)];
            let mut total = 0u64;
            loop {
                let mut got = 0u32;
                let hr = stream.Read(buf.as_mut_ptr() as _, buf.len() as u32, Some(&mut got));
                if hr.is_err() {
                    bail!("read at {total}: {hr:?}");
                }
                if got == 0 {
                    break;
                }
                w.write_all(&buf[..got as usize])?;
                total += got as u64;
                progress(total);
            }
            Ok(total)
        }
    }
}

impl Device {
    /// The first storage of the device (Garmin watches have one).
    pub fn storage(&self) -> Result<Object> {
        self.children(ROOT)?
            .into_iter()
            .find(|o| o.is_functional)
            .ok_or_else(|| anyhow!("device has no storage"))
    }

    /// The child of `parent` with this name, compared without case, as the
    /// watch's FAT file system does.
    pub fn child(&self, parent: &str, name: &str) -> Result<Option<Object>> {
        Ok(self.children(parent)?.into_iter().find(|o| o.name.eq_ignore_ascii_case(name)))
    }

    /// Runs an MTP operation with a data phase from the device (for Garmin's
    /// vendor operations, which WPD has no call of its own for) and returns
    /// the response code and the data.
    pub fn mtp_read(&self, op: u16, params: &[u32]) -> Result<(u32, Vec<u8>)> {
        let cmd = |key: &PROPERTYKEY| -> Result<IPortableDeviceValues> {
            unsafe {
                let v: IPortableDeviceValues = CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)?;
                v.SetGuidValue(&WPD_PROPERTY_COMMON_COMMAND_CATEGORY, &key.fmtid)?;
                v.SetUnsignedIntegerValue(&WPD_PROPERTY_COMMON_COMMAND_ID, key.pid)?;
                Ok(v)
            }
        };
        unsafe {
            let v = cmd(&WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_READ)?;
            v.SetUnsignedIntegerValue(&WPD_PROPERTY_MTP_EXT_OPERATION_CODE, op as u32)?;
            let ps: IPortableDevicePropVariantCollection = CoCreateInstance(&PortableDevicePropVariantCollection, None, CLSCTX_INPROC_SERVER)?;
            for p in params {
                ps.Add(&PROPVARIANT::from(*p))?;
            }
            v.SetIPortableDevicePropVariantCollectionValue(&WPD_PROPERTY_MTP_EXT_OPERATION_PARAMS, &ps)?;
            let r = self.dev.SendCommand(0, &v).with_context(|| format!("MTP operation {op:#06x}"))?;
            r.GetErrorValue(&WPD_PROPERTY_COMMON_HRESULT)?.ok().with_context(|| format!("MTP operation {op:#06x}"))?;
            let ctx = take_pwstr(r.GetStringValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT)?);
            let total = r.GetUnsignedLargeIntegerValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE)? as usize;
            let mut data = Vec::with_capacity(total);
            while data.len() < total {
                let want = (total - data.len()).min(1 << 20) as u32;
                let v = cmd(&WPD_COMMAND_MTP_EXT_READ_DATA)?;
                v.SetStringValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT, &HSTRING::from(&ctx))?;
                v.SetUnsignedIntegerValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_READ, want)?;
                let buf = vec![0u8; want as usize];
                v.SetBufferValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, &buf)?;
                let r = self.dev.SendCommand(0, &v).context("MTP read")?;
                r.GetErrorValue(&WPD_PROPERTY_COMMON_HRESULT)?.ok().context("MTP read")?;
                let mut ptr = std::ptr::null_mut();
                let mut len = 0u32;
                r.GetBufferValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, &mut ptr, &mut len)?;
                let got = r.GetUnsignedIntegerValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_READ).unwrap_or(len).min(len);
                data.extend_from_slice(std::slice::from_raw_parts(ptr, got as usize));
                CoTaskMemFree(Some(ptr as _));
                if got == 0 {
                    break;
                }
            }
            let v = cmd(&WPD_COMMAND_MTP_EXT_END_DATA_TRANSFER)?;
            v.SetStringValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT, &HSTRING::from(&ctx))?;
            let r = self.dev.SendCommand(0, &v).context("MTP end of transfer")?;
            let code = r.GetUnsignedIntegerValue(&WPD_PROPERTY_MTP_EXT_RESPONSE_CODE).unwrap_or(0);
            Ok((code, data))
        }
    }

    /// The children of a folder including the ones the watch leaves out of
    /// the normal listing (GARMIN/Apps/Media holds the installed apps), by
    /// Garmin's vendor operation 0x9002 (GetObjectIds), as Express does.
    pub fn all_children(&self, parent: &Object) -> Result<Vec<Object>> {
        let mut out = self.children(&parent.id)?;
        let handle = |id: &str| u32::from_str_radix(id.trim_start_matches(['o', 's']), 16).ok();
        let (Some(storage), Some(h)) = (handle(&self.storage()?.id), handle(&parent.id)) else { return Ok(out) };
        let (code, data) = self.mtp_read(0x9002, &[storage, h])?;
        if code != 0x2001 {
            return Ok(out);
        }
        // An MTP array of handles: a count, then the handles.
        let n = data.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize).unwrap_or(0);
        for c in data.get(4..4 + 4 * n).unwrap_or(&[]).chunks_exact(4) {
            let id = format!("o{:X}", u32::from_le_bytes(c.try_into().unwrap()));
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
        let props = self.properties(&st.id).ok()?;
        props.iter().find(|(n, _)| n == "storage.free_bytes").and_then(|(_, v)| v.parse().ok())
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

    /// The first `n` bytes of an object, without reading the rest.
    pub fn read_head(&self, id: &str, n: usize) -> Result<Vec<u8>> {
        unsafe {
            let mut optimal = 0u32;
            let mut stream: Option<IStream> = None;
            self.resources.GetStream(&HSTRING::from(id), &WPD_RESOURCE_DEFAULT, STGM_READ.0, &mut optimal, &mut stream).with_context(|| format!("read {id}"))?;
            let stream = stream.ok_or_else(|| anyhow!("no stream"))?;
            let mut buf = vec![0u8; n];
            let mut got = 0usize;
            while got < n {
                let mut r = 0u32;
                let hr = stream.Read(buf[got..].as_mut_ptr() as _, (n - got) as u32, Some(&mut r));
                if hr.is_err() {
                    bail!("read: {hr:?}");
                }
                if r == 0 {
                    break;
                }
                got += r as usize;
            }
            buf.truncate(got);
            Ok(buf)
        }
    }

    pub fn read_path(&self, path: &str) -> Result<Vec<u8>> {
        let o = self.find(path)?.ok_or_else(|| anyhow!("{path}: not on the device"))?;
        let mut v = Vec::new();
        self.read_to(&o.id, &mut v, &mut |_| {})?;
        Ok(v)
    }

    /// The folder at a "/" separated path below `root`, created where missing.
    /// A folder the watch hides (GARMIN/APPS/MEDIA) is found with
    /// all_children, since creating it again fails with E_FAIL.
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
                None => self.create_folder(&cur, part)?,
            };
        }
        Ok(cur)
    }

    fn create_folder(&self, parent: &str, name: &str) -> Result<String> {
        unsafe {
            let v: IPortableDeviceValues = CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)?;
            v.SetStringValue(&WPD_OBJECT_PARENT_ID, &HSTRING::from(parent))?;
            v.SetStringValue(&WPD_OBJECT_NAME, &HSTRING::from(name))?;
            v.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, &HSTRING::from(name))?;
            v.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, &WPD_CONTENT_TYPE_FOLDER)?;
            v.SetGuidValue(&WPD_OBJECT_FORMAT, &WPD_OBJECT_FORMAT_PROPERTIES_ONLY)?;
            let mut id = PWSTR::null();
            self.content.CreateObjectWithPropertiesOnly(&v, &mut id).with_context(|| format!("create folder {name}"))?;
            Ok(take_pwstr(id))
        }
    }

    /// Writes a new file into `parent` and returns its object id. The device
    /// gets the file only when the whole stream is committed.
    pub fn write_file(
        &self,
        parent: &str,
        name: &str,
        size: u64,
        r: &mut dyn Read,
        progress: &mut dyn FnMut(u64),
    ) -> Result<String> {
        Ok(self.write_file_with(parent, name, size, r, progress, None)?.0)
    }

    /// write_file with the size of each Write given (`chunk`, else the
    /// driver's optimal size within 64 KiB to 4 MiB); also returns the
    /// driver's optimal size, for measuring.
    pub fn write_file_with(
        &self,
        parent: &str,
        name: &str,
        size: u64,
        r: &mut dyn Read,
        progress: &mut dyn FnMut(u64),
        chunk: Option<usize>,
    ) -> Result<(String, u32)> {
        unsafe {
            let v: IPortableDeviceValues = CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)?;
            v.SetStringValue(&WPD_OBJECT_PARENT_ID, &HSTRING::from(parent))?;
            v.SetStringValue(&WPD_OBJECT_NAME, &HSTRING::from(name))?;
            v.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, &HSTRING::from(name))?;
            v.SetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE, size)?;
            v.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, &WPD_CONTENT_TYPE_GENERIC_FILE)?;
            v.SetGuidValue(&WPD_OBJECT_FORMAT, &WPD_OBJECT_FORMAT_UNSPECIFIED)?;
            let mut stream: Option<IStream> = None;
            let mut optimal = 0u32;
            self.content
                .CreateObjectWithPropertiesAndData(&v, &mut stream, &mut optimal, std::ptr::null_mut())
                .with_context(|| format!("create {name}"))?;
            let stream = stream.ok_or_else(|| anyhow!("no stream"))?;
            let mut buf = vec![0u8; chunk.unwrap_or((optimal as usize).clamp(64 * 1024, 4 * 1024 * 1024))];
            let mut total = 0u64;
            loop {
                let n = r.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                let mut off = 0;
                while off < n {
                    let mut put = 0u32;
                    stream.Write(buf[off..].as_ptr() as _, (n - off) as u32, Some(&mut put)).ok().with_context(|| format!("write {name}"))?;
                    off += put as usize;
                }
                total += n as u64;
                progress(total);
            }
            if total != size {
                let _ = stream.Revert();
                bail!("{name}: wrote {total} bytes, expected {size}");
            }
            stream.Commit(STGC_DEFAULT).with_context(|| format!("finish {name}"))?;
            let ds: IPortableDeviceDataStream = stream.cast()?;
            Ok((take_pwstr(ds.GetObjectID().with_context(|| format!("id of {name}"))?), optimal))
        }
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        unsafe {
            let ids: IPortableDevicePropVariantCollection =
                CoCreateInstance(&PortableDevicePropVariantCollection, None, CLSCTX_INPROC_SERVER)?;
            let pv = PROPVARIANT::from(id);
            ids.Add(&pv)?;
            self.content.Delete(PORTABLE_DEVICE_DELETE_NO_RECURSION.0 as u32, &ids, std::ptr::null_mut()).with_context(|| format!("delete {id}"))?;
            Ok(())
        }
    }

    /// Renames an object in place, where the driver allows it.
    pub fn rename(&self, id: &str, name: &str) -> Result<()> {
        unsafe {
            let v: IPortableDeviceValues = CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)?;
            v.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, &HSTRING::from(name))?;
            let res = self.props.SetValues(&HSTRING::from(id), &v).with_context(|| format!("rename to {name}"))?;
            if let Ok(err) = res.GetErrorValue(&WPD_OBJECT_ORIGINAL_FILE_NAME) {
                if err.is_err() {
                    bail!("rename to {name}: {err:?}");
                }
            }
            Ok(())
        }
    }

    /// Puts `r` at `dir/name` on the device and replaces a file already there.
    /// The new file is written under a temporary name first so that a failed
    /// transfer leaves the old file in place. After that the old file is
    /// deleted so that the new one can take its name. Returns the new id.
    pub fn replace_file(
        &self,
        dir: &str,
        name: &str,
        size: u64,
        r: &mut dyn Read,
        progress: &mut dyn FnMut(u64),
    ) -> Result<String> {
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
    /// a .unl name (E_FAIL), so replace_file can not write those.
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

/// Readable names for the WPD keys seen on Garmin devices; others print as
/// `{fmtid} pid`.
fn key_name(k: &PROPERTYKEY) -> String {
    let known: &[(&PROPERTYKEY, &str)] = &[
        (&WPD_OBJECT_ID, "object.id"),
        (&WPD_OBJECT_PARENT_ID, "object.parent_id"),
        (&WPD_OBJECT_NAME, "object.name"),
        (&WPD_OBJECT_PERSISTENT_UNIQUE_ID, "object.persistent_id"),
        (&WPD_OBJECT_FORMAT, "object.format"),
        (&WPD_OBJECT_CONTENT_TYPE, "object.content_type"),
        (&WPD_OBJECT_ISHIDDEN, "object.hidden"),
        (&WPD_OBJECT_ISSYSTEM, "object.system"),
        (&WPD_OBJECT_SIZE, "object.size"),
        (&WPD_OBJECT_ORIGINAL_FILE_NAME, "object.original_file_name"),
        (&WPD_OBJECT_DATE_CREATED, "object.date_created"),
        (&WPD_OBJECT_DATE_MODIFIED, "object.date_modified"),
        (&WPD_OBJECT_DATE_AUTHORED, "object.date_authored"),
        (&WPD_OBJECT_CAN_DELETE, "object.can_delete"),
        (&WPD_OBJECT_NON_CONSUMABLE, "object.non_consumable"),
        (&WPD_DEVICE_FIRMWARE_VERSION, "device.firmware_version"),
        (&WPD_DEVICE_MANUFACTURER, "device.manufacturer"),
        (&WPD_DEVICE_MODEL, "device.model"),
        (&WPD_DEVICE_SERIAL_NUMBER, "device.serial_number"),
        (&WPD_DEVICE_FRIENDLY_NAME, "device.friendly_name"),
        (&WPD_DEVICE_POWER_LEVEL, "device.power_level"),
        (&WPD_DEVICE_POWER_SOURCE, "device.power_source"),
        (&WPD_DEVICE_PROTOCOL, "device.protocol"),
        (&WPD_DEVICE_TYPE, "device.type"),
        (&WPD_DEVICE_SYNC_PARTNER, "device.sync_partner"),
        (&WPD_DEVICE_SUPPORTS_NON_CONSUMABLE, "device.supports_non_consumable"),
        (&WPD_STORAGE_TYPE, "storage.type"),
        (&WPD_STORAGE_FILE_SYSTEM_TYPE, "storage.file_system"),
        (&WPD_STORAGE_CAPACITY, "storage.capacity"),
        (&WPD_STORAGE_FREE_SPACE_IN_BYTES, "storage.free_bytes"),
        (&WPD_STORAGE_DESCRIPTION, "storage.description"),
        (&WPD_STORAGE_SERIAL_NUMBER, "storage.serial_number"),
        (&WPD_STORAGE_ACCESS_CAPABILITY, "storage.access"),
        (&WPD_FUNCTIONAL_OBJECT_CATEGORY, "functional.category"),
    ];
    for (key, name) in known {
        if key.fmtid == k.fmtid && key.pid == k.pid {
            return name.to_string();
        }
    }
    format!("{{{:?}}} {}", k.fmtid, k.pid)
}

#[allow(dead_code)]
fn pcwstr(s: &HSTRING) -> PCWSTR {
    PCWSTR(s.as_ptr())
}

/// Device interface of Garmin's own USB driver (grmnusb): a watch whose USB
/// mode is "Garmin" shows up here and not as an MTP device.
pub const GUID_GARMIN_USB: GUID = GUID::from_u128(0x2c9c45c2_8e7d_4c08_a12d_816bbae722c0);
/// Windows Portable Devices interface (GUID_DEVINTERFACE_WPD).
pub const GUID_WPD: GUID = GUID::from_u128(0x6ac27878_a6fa_4155_ba85_f98f491d4f33);

pub use crate::devid::{is_garmin, watch_key, watch_name};

/// How many Garmin devices are connected in Garmin USB mode right now.
pub fn garmin_mode_count() -> usize {
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    unsafe {
        let mut len = 0u32;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &GUID_GARMIN_USB, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
            != CR_SUCCESS
        {
            return 0;
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&GUID_GARMIN_USB, PCWSTR::null(), &mut buf, CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
            != CR_SUCCESS
        {
            return 0;
        }
        buf.split(|&c| c == 0).filter(|s| !s.is_empty()).count()
    }
}

/// Calls `on_change` on a thread of its own whenever an MTP or Garmin-mode
/// device arrives or leaves, for as long as the returned guard lives.
/// Windows' callback only sends a signal, because Microsoft asks for these
/// callbacks to return quickly. The thread takes all signals that arrived
/// together before it calls `on_change` once, so a mode change (several
/// events in a row) gives one refresh.
pub struct DeviceWatch {
    handles: Vec<windows::Win32::Devices::DeviceAndDriverInstallation::HCMNOTIFICATION>,
    // Windows holds the address of this sender until the handles are unregistered.
    _tx: Box<std::sync::mpsc::Sender<()>>,
}

unsafe impl Send for DeviceWatch {}

impl Drop for DeviceWatch {
    fn drop(&mut self) {
        use windows::Win32::Devices::DeviceAndDriverInstallation::CM_Unregister_Notification;
        // Unregister first: after this no callback can use the sender, which
        // is dropped with the struct and ends the thread.
        for h in self.handles.drain(..) {
            unsafe {
                let _ = CM_Unregister_Notification(h);
            }
        }
    }
}

pub fn watch_devices(on_change: impl Fn() + Send + 'static) -> Result<DeviceWatch> {
    use std::sync::mpsc::{Sender, channel};
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;

    unsafe extern "system" fn cb(
        _h: HCMNOTIFICATION,
        ctx: *const core::ffi::c_void,
        action: CM_NOTIFY_ACTION,
        _data: *const CM_NOTIFY_EVENT_DATA,
        _size: u32,
    ) -> u32 {
        if action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL || action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL {
            // ctx is the address of the Sender owned by DeviceWatch.
            let tx = unsafe { &*(ctx as *const Sender<()>) };
            let _ = tx.send(());
        }
        0 // ERROR_SUCCESS
    }

    let (tx, rx) = channel::<()>();
    std::thread::Builder::new().name("device-watch".into()).spawn(move || {
        while rx.recv().is_ok() {
            while rx.try_recv().is_ok() {}
            on_change();
        }
    })?;
    let tx = Box::new(tx);
    let ctx = &*tx as *const Sender<()> as *const core::ffi::c_void;
    let mut handles = Vec::new();
    for guid in [GUID_WPD, GUID_GARMIN_USB] {
        let mut filter = CM_NOTIFY_FILTER {
            cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            ..Default::default()
        };
        filter.u.DeviceInterface.ClassGuid = guid;
        let mut h = HCMNOTIFICATION::default();
        let r = unsafe { CM_Register_Notification(&filter, Some(ctx), Some(cb), &mut h) };
        if r != CR_SUCCESS {
            for h in handles {
                unsafe {
                    let _ = CM_Unregister_Notification(h);
                }
            }
            bail!("CM_Register_Notification: {r:?}");
        }
        handles.push(h);
    }
    Ok(DeviceWatch { handles, _tx: tx })
}

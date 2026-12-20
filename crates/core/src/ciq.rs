//! Connect IQ apps (watch faces, apps, data fields, widgets) found in folders
//! on the PC, and which of them fit a given watch.
//!
//! A .prg is one build for one device and carries no device id; the device
//! id is in its file name, which is how the SDK names its builds. The id is
//! looked up in a table of Connect IQ devices (Devices) to get its part
//! numbers, which are compared with the watch's. An .iq package is a 7-Zip
//! archive whose manifest.xml lists every build by part number, so it needs
//! no table.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use md5::Digest;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Built for this watch's part number.
    Exact,
    /// Built for another device.
    Other,
    /// Nothing says which device it is for, or its device id is not known.
    Unknown,
}

/// The Connect IQ store's public list of devices, with the part number and
/// the name of each. Its urlName is the Connect IQ device id for most
/// devices (fenix9prosolar47mm, venu3, fenix7pro), but not for all (the
/// fenix 6 Pro is fenix6p there and fenix6pro in the SDK), so an id it does
/// not have stays unknown.
pub const STORE_DEVICES: &str = "https://apps.garmin.com/api/appsLibraryExternalServices/api/asw/deviceTypes";

/// One Connect IQ device: its id, part numbers and name.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceType {
    pub id: String,
    pub part_numbers: Vec<String>,
    pub name: String,
}

/// Connect IQ device ids with their part numbers and names, from the SDK's
/// device files on the PC (exact ids) and from the store's list.
#[derive(Debug, Clone, Default)]
pub struct Devices {
    pub list: Vec<DeviceType>,
}

/// A device id as compared: lower case letters and digits only.
fn id_key(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

impl Devices {
    /// From the SDK's device files (Devices/<id>/compiler.json).
    pub fn from_sdk() -> Devices {
        let mut list = Vec::new();
        for base in sdk_dirs() {
            let Ok(rd) = std::fs::read_dir(base.join("Devices")) else { continue };
            for e in rd.flatten() {
                let Ok(raw) = std::fs::read(e.path().join("compiler.json")) else { continue };
                let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) else { continue };
                let Some(id) = v["deviceId"].as_str() else { continue };
                let part_numbers = v["partNumbers"].as_array().into_iter().flatten().filter_map(|p| p["number"].as_str().map(String::from)).collect();
                list.push(DeviceType { id: id_key(id), part_numbers, name: v["displayName"].as_str().unwrap_or(id).to_string() });
            }
        }
        Devices { list }
    }

    /// From the store's list (STORE_DEVICES) as downloaded.
    pub fn from_store(json: &[u8]) -> Result<Devices> {
        let v: Vec<serde_json::Value> = serde_json::from_slice(json).context("Connect IQ device list")?;
        Ok(Devices {
            list: v
                .iter()
                .filter_map(|d| {
                    Some(DeviceType {
                        id: id_key(d["urlName"].as_str()?),
                        part_numbers: vec![d["partNumber"].as_str()?.to_string()],
                        name: d["name"].as_str().unwrap_or("").to_string(),
                    })
                })
                .collect(),
        })
    }

    /// Both lists; for an id in both, the SDK's entry wins.
    pub fn merged(mut self, other: Devices) -> Devices {
        for d in other.list {
            if !self.list.iter().any(|e| e.id == d.id) {
                self.list.push(d);
            }
        }
        self
    }

    pub fn get(&self, id: &str) -> Option<&DeviceType> {
        let k = id_key(id);
        self.list.iter().find(|d| d.id == k)
    }

    /// The name of the device with this part number.
    pub fn name_of(&self, part_number: &str) -> Option<&str> {
        self.list.iter().find(|d| d.part_numbers.iter().any(|p| p == part_number)).map(|d| d.name.as_str())
    }
}

/// The device table: the SDK's files, and the store's list as kept in
/// GarminSyncData/ciq-devices.json. The list is downloaded when there is no
/// copy, and again with `refresh` (for a device id the copy does not have)
/// when the copy is more than a day old, as Garmin adds devices.
pub fn devices(refresh: bool) -> Devices {
    let file = crate::paths::data_dir().ok().map(|d| d.join("ciq-devices.json"));
    let age = file.as_ref().and_then(|f| std::fs::metadata(f).ok()?.modified().ok()?.elapsed().ok());
    let mut raw = file.as_ref().and_then(|f| std::fs::read(f).ok());
    if raw.is_none() || (refresh && age.is_none_or(|a| a.as_secs() > 86_400)) {
        if let Ok(b) = fetch_store_devices() {
            if let Some(f) = &file {
                let _ = std::fs::write(f, &b);
            }
            raw = Some(b);
        }
    }
    let store = raw.and_then(|b| Devices::from_store(&b).ok()).unwrap_or_default();
    Devices::from_sdk().merged(store)
}

/// Whether a scan found builds for device ids the table does not know.
pub fn has_unknown_ids(s: &Scan) -> bool {
    s.found.iter().any(|f| f.kind == "prg" && f.fit == Fit::Unknown && f.built_for != "no device in its name")
}

/// Downloads the store's device list (no account needed).
pub fn fetch_store_devices() -> Result<Vec<u8>> {
    let mut r = ureq::get(STORE_DEVICES).header("Accept", "application/json").call().context("Connect IQ device list")?;
    Ok(r.body_mut().with_config().limit(16 << 20).read_to_vec()?)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Found {
    pub path: PathBuf,
    pub file_name: String,
    /// The name the app gets on the watch (GARMIN/Apps/<name>.prg).
    pub name: String,
    /// prg or iq.
    pub kind: String,
    /// watchface, watch-app, datafield, widget ... from an .iq manifest.
    pub app_type: Option<String>,
    pub fit: Fit,
    /// What the file was built for, as shown to the user.
    pub built_for: String,
    pub size: u64,
    pub modified: Option<u64>,
    /// The app's UUID (hex), from the .prg's entry section or the .iq
    /// manifest; the watch lists installed apps by it.
    pub uuid: Option<String>,
    /// MD5 (hex) and size of what installing would put on the watch: the
    /// .prg itself, or the watch's build inside an .iq.
    pub md5: Option<String>,
    pub build_size: Option<u64>,
}

/// What a folder scan found, and whether it stopped at a limit.
#[derive(Debug, Clone, Serialize)]
pub struct Scan {
    pub found: Vec<Found>,
    /// Why the scan stopped early, if it did.
    pub stopped: Option<String>,
}

/// Limits of a scan, so that a folder like C:\ ends in a known number of
/// steps instead of walking the whole disk.
pub const MAX_ENTRIES: usize = 50_000;
pub const MAX_DEPTH: usize = 12;
/// Folders that never hold Connect IQ builds and can be very large.
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "$recycle.bin", "system volume information", ".gradle", ".cache"];

/// The app UUID in a .prg: the entry section (magic 0x6060c0de) starts with
/// a 16-bit count and then the first entry's 16-byte UUID.
pub fn prg_uuid(data: &[u8]) -> Option<String> {
    let mut i = 0;
    while i + 8 <= data.len() {
        let magic = u32::from_be_bytes(data[i..i + 4].try_into().ok()?);
        let len = u32::from_be_bytes(data[i + 4..i + 8].try_into().ok()?) as usize;
        if magic == 0 {
            return None;
        }
        if magic == 0x6060_c0de && len >= 18 && i + 8 + 18 <= data.len() {
            return Some(hex::encode(&data[i + 10..i + 26]));
        }
        i = i.checked_add(8 + len)?;
    }
    None
}

/// The watch as the matching needs it.
pub struct Watch<'a> {
    pub part_number: &'a str,
    /// GarminDevice.xml's description, e.g. "fenix 9 Pro - inReach, Solar, 47mm".
    pub description: &'a str,
}

fn sdk_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(a) = std::env::var_os("APPDATA") {
        v.push(PathBuf::from(a).join("Garmin").join("ConnectIQ"));
    }
    if let Some(h) = std::env::var_os("HOME") {
        v.push(PathBuf::from(h).join(".Garmin").join("ConnectIQ"));
    }
    v
}

/// The device id at the end of a .prg's file name, e.g.
/// "ClassicAnalog-fenix9prosolar47mm.prg" -> "fenix9prosolar47mm".
fn name_device_id(stem: &str) -> Option<&str> {
    stem.rsplit_once('-').map(|(_, d)| d).filter(|d| d.len() >= 4 && d.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Whether a .prg fits the watch, and the name of the device it was built
/// for (its id when the device is not known).
fn prg_fit(stem: &str, watch: &Watch, devices: &Devices) -> (Fit, String) {
    let Some(id) = name_device_id(stem) else { return (Fit::Unknown, "no device in its name".into()) };
    match devices.get(id) {
        Some(d) if d.part_numbers.iter().any(|p| p == watch.part_number) => (Fit::Exact, d.name.clone()),
        Some(d) => (Fit::Other, d.name.clone()),
        None => (Fit::Unknown, id.to_string()),
    }
}

#[derive(Deserialize)]
struct Manifest {
    application: Application,
}

#[derive(Deserialize)]
struct Application {
    #[serde(rename = "@type")]
    app_type: Option<String>,
    #[serde(rename = "@id")]
    id: Option<String>,
    products: Option<Products>,
}

#[derive(Deserialize)]
struct Products {
    #[serde(default)]
    product: Vec<Product>,
}

#[derive(Deserialize, Clone)]
struct Product {
    #[serde(rename = "@partNumber")]
    part_number: Option<String>,
    #[serde(rename = "@filename")]
    filename: Option<String>,
}

fn read_iq_manifest(path: &Path) -> Result<Manifest> {
    let mut r = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
        .with_context(|| format!("{}: not a Connect IQ package", path.display()))?;
    let raw = r.read_file("manifest.xml").context("manifest.xml")?;
    // The manifest uses an iq: namespace prefix on every element.
    let text = String::from_utf8_lossy(&raw).replace("<iq:", "<").replace("</iq:", "</");
    quick_xml::de::from_str(&text).context("manifest.xml")
}

/// The build of an .iq package for this part number, as (file in the archive, bytes).
pub fn iq_build(path: &Path, part_number: &str) -> Result<(String, Vec<u8>)> {
    let m = read_iq_manifest(path)?;
    let p = m
        .application
        .products
        .map(|p| p.product)
        .unwrap_or_default()
        .into_iter()
        .find(|p| p.part_number.as_deref() == Some(part_number))
        .ok_or_else(|| anyhow!("{} has no build for {part_number}", path.display()))?;
    let file = p.filename.ok_or_else(|| anyhow!("no file name for {part_number}"))?;
    let mut r = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())?;
    let data = r.read_file(&file).with_context(|| format!("{file} in {}", path.display()))?;
    Ok((file, data))
}

fn found(path: &Path, watch: &Watch, devices: &Devices) -> Option<Found> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let meta = std::fs::metadata(path).ok()?;
    let file_name = path.file_name()?.to_string_lossy().to_string();
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
    match ext.as_str() {
        "prg" => {
            let (fit, built_for) = prg_fit(&stem, watch, devices);
            let name = name_device_id(&stem).map(|d| stem[..stem.len() - d.len() - 1].to_string()).unwrap_or(stem.clone());
            // The UUID is in the first few hundred bytes; read only those.
            let uuid = {
                use std::io::Read;
                let mut head = vec![0u8; 512];
                std::fs::File::open(path).ok().and_then(|mut f| f.read(&mut head).ok()).and_then(|n| prg_uuid(&head[..n]))
            };
            let md5 = std::fs::read(path).ok().map(|b| hex::encode(md5::Md5::digest(&b)));
            Some(Found { path: path.into(), file_name, name, kind: "prg".into(), app_type: None, fit, built_for, size: meta.len(), modified, uuid, md5, build_size: Some(meta.len()) })
        }
        "iq" => {
            let mut uuid = None;
            let (fit, built_for, app_type) = match read_iq_manifest(path) {
                Ok(m) => {
                    let products = m.application.products.map(|p| p.product).unwrap_or_default();
                    let n = products.len();
                    let has = products.iter().any(|p| p.part_number.as_deref() == Some(watch.part_number));
                    uuid = m.application.id.clone().map(|u| u.replace('-', "").to_ascii_lowercase());
                    if has {
                        let me = devices.name_of(watch.part_number).unwrap_or(watch.description);
                        (Fit::Exact, if n == 1 { me.to_string() } else { format!("{me}, in a package for {n} devices") }, m.application.app_type)
                    } else {
                        (Fit::Other, if n == 1 { "another device".to_string() } else { format!("{n} other devices") }, m.application.app_type)
                    }
                }
                Err(e) => (Fit::Unknown, format!("unreadable: {e:#}"), None),
            };
            let build = if fit == Fit::Exact { iq_build(path, watch.part_number).ok() } else { None };
            let md5 = build.as_ref().map(|(_, b)| hex::encode(md5::Md5::digest(b)));
            let build_size = build.as_ref().map(|(_, b)| b.len() as u64);
            Some(Found { path: path.into(), file_name, name: stem, kind: "iq".into(), app_type, fit, built_for, size: meta.len(), modified, uuid, md5, build_size })
        }
        _ => None,
    }
}

/// .prg and .iq files in the folders and all their sub-folders, best fit
/// first. The walk stops after MAX_ENTRIES files and folders or below
/// MAX_DEPTH levels, and says so in `stopped`.
pub fn scan(folders: &[PathBuf], watch: &Watch, devices: &Devices) -> Scan {
    let mut found = Vec::new();
    let mut seen = 0usize;
    let mut stopped = None;
    'folders: for f in folders {
        let mut stack = vec![(f.clone(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                seen += 1;
                if seen > MAX_ENTRIES {
                    stopped = Some(format!("stopped after {MAX_ENTRIES} files and folders; choose a smaller folder"));
                    break 'folders;
                }
                let p = e.path();
                // file_type does not follow links, so a link loop is not walked.
                let Ok(t) = e.file_type() else { continue };
                if t.is_dir() {
                    let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                    if SKIP_DIRS.contains(&name.as_str()) {
                        continue;
                    }
                    if depth + 1 > MAX_DEPTH {
                        stopped.get_or_insert_with(|| format!("folders deeper than {MAX_DEPTH} levels were left out"));
                        continue;
                    }
                    stack.push((p, depth + 1));
                } else if t.is_file() {
                    found.extend(self::found(&p, watch, devices));
                }
            }
        }
    }
    let rank = |f: Fit| match f {
        Fit::Exact => 0,
        Fit::Unknown => 1,
        Fit::Other => 2,
    };
    found.sort_by(|a, b| rank(a.fit).cmp(&rank(b.fit)).then(b.modified.cmp(&a.modified)));
    Scan { found, stopped }
}

/// The bytes to put on the watch for a found app, and the name to give the file
/// in GARMIN/Apps.
pub fn payload(f: &Found, part_number: &str) -> Result<(String, Vec<u8>)> {
    let safe: String = f.name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    let data = match f.kind.as_str() {
        "iq" => iq_build(&f.path, part_number)?.1,
        _ => std::fs::read(&f.path).with_context(|| f.path.display().to_string())?,
    };
    Ok((format!("{safe}.prg"), data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_uuid_of_a_prg() {
        // Header section, then the entry section as in ClassicAnalog.prg.
        let mut b = vec![0xd0, 0x00, 0xd0, 0x0d, 0, 0, 0, 2, 0, 6];
        b.extend([0x60, 0x60, 0xc0, 0xde, 0, 0, 0, 0x26, 0x00, 0x01]);
        b.extend(hex::decode("38b309aeeb0f47ce9654701c10d8b1a7").unwrap());
        b.extend([0u8; 20]);
        assert_eq!(prg_uuid(&b).as_deref(), Some("38b309aeeb0f47ce9654701c10d8b1a7"));
        assert_eq!(prg_uuid(b"\0\0\0\0"), None);
    }

    #[test]
    fn scan_walks_sub_folders_within_limits() {
        let root = std::env::temp_dir().join(format!("garminsync-scan-{}", std::process::id()));
        let deep = root.join("a").join("b").join("bin");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        std::fs::write(deep.join("Face-fenix9prosolar47mm.prg"), b"x").unwrap();
        std::fs::write(root.join("node_modules").join("Other-fenix9prosolar47mm.prg"), b"x").unwrap();
        let w = Watch { part_number: "006-B4955-00", description: "fenix 9 Pro - inReach, Solar, 47mm" };
        let s = scan(&[root.clone()], &w, &Devices::default());
        assert_eq!(s.found.len(), 1, "node_modules is skipped");
        assert_eq!(s.found[0].name, "Face");
        assert!(s.stopped.is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn prg_names_match_by_part_number() {
        let store = br#"[{"id":"353","partNumber":"006-B4955-00","name":"fenix 9 Pro - Solar 47 mm","urlName":"fenix9pro-solar-47mm"},
            {"id":"9","partNumber":"006-B3290-00","name":"fenix 6 Pro","urlName":"fenix6p"}]"#;
        let devices = Devices::from_store(store).unwrap();
        let w9 = Watch { part_number: "006-B4955-00", description: "fenix 9 Pro - inReach, Solar, 47mm" };
        let w6 = Watch { part_number: "006-B3290-00", description: "fenix 6 Pro Solar" };
        assert_eq!(prg_fit("ClassicAnalog-fenix9prosolar47mm", &w9, &devices), (Fit::Exact, "fenix 9 Pro - Solar 47 mm".into()));
        assert_eq!(prg_fit("ClassicAnalog-fenix9prosolar47mm", &w6, &devices), (Fit::Other, "fenix 9 Pro - Solar 47 mm".into()));
        // The store calls the fenix 6 Pro fenix6p; without the SDK's files the id stays unknown.
        assert_eq!(prg_fit("OldField-fenix6pro", &w6, &devices), (Fit::Unknown, "fenix6pro".into()));
        let sdk = Devices { list: vec![DeviceType { id: "fenix6pro".into(), part_numbers: vec!["006-B3290-00".into()], name: "fēnix® 6 Pro".into() }] };
        assert_eq!(prg_fit("OldField-fenix6pro", &w6, &sdk.merged(devices.clone())).0, Fit::Exact);
        assert_eq!(prg_fit("Plain", &w9, &devices).0, Fit::Unknown);
        assert_eq!(devices.name_of("006-B4955-00"), Some("fenix 9 Pro - Solar 47 mm"));
    }
}

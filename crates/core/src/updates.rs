//! Garmin's update services, as Garmin Express 7.29.1 uses them.
//!
//! Both take the watch's GarminDevice.xml and need no account:
//! api/device-software/v1/updates lists the software parts (system software,
//! sub-chip firmware, voice and text packs, map element files etc.), and
//! api/maps/universal/* lists the maps with their files and unlocks. The
//! service decides what is newer than the watch, so GarminSync only shows
//! what it says.

use std::io::{Read, Write};

use anyhow::{Context, Result, bail};
use md5::{Digest, Md5};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::device_xml::DeviceXml;

pub const OMT: &str = "https://omt.garmin.com";

/// Express sends its own version and the service checks the client name.
pub const CLIENT_VERSION: &str = "7.29.1.0";

/// null in a reply reads as the default value.
fn nd<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UnitInfo {
    /// Unknown, LegacyRmu, Gemini, UniversalDetect or Universal.
    #[serde(deserialize_with = "nd")]
    pub map_update_type: String,
    /// Required when the service wants to fix the XML before it is used.
    #[serde(deserialize_with = "nd")]
    pub xml_repair: String,
    #[serde(deserialize_with = "nd")]
    pub device_model: String,
    /// What the services want done differently for this watch, by name.
    pub application_behaviors: Value,
}

impl UnitInfo {
    /// Whether GetPreloadedMapUpdates wants the whole GarminDevice.xml.
    fn maps_want_xml(&self) -> bool {
        let b = &self.application_behaviors["GetPreloadedMapUpdatesIncludeFullXML"];
        b.as_bool().unwrap_or_else(|| b.as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("true")))
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SoftwareUpdate {
    pub part_number: String,
    #[serde(deserialize_with = "nd")]
    pub product_name: String,
    #[serde(deserialize_with = "nd")]
    pub description: String,
    /// Firmware, UpdateMetadata (the "<part>-META" entries) or Etyp.
    #[serde(deserialize_with = "nd")]
    pub data_type: String,
    #[serde(deserialize_with = "nd")]
    pub version: String,
    #[serde(deserialize_with = "nd")]
    pub display_version: String,
    pub deliverable: Deliverable,
    pub installation: Installation,
    #[serde(deserialize_with = "nd")]
    pub release_notes: Vec<ReleaseNote>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Deliverable {
    #[serde(deserialize_with = "nd")]
    pub download_url: String,
    #[serde(deserialize_with = "nd")]
    pub secure_download_url: String,
    #[serde(deserialize_with = "nd")]
    pub md5: String,
    pub size_in_bytes: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Installation {
    pub is_reinstall: bool,
    #[serde(deserialize_with = "nd")]
    pub path: String,
    #[serde(deserialize_with = "nd")]
    pub file_name: String,
    pub order: i32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReleaseNote {
    #[serde(deserialize_with = "nd")]
    pub change_log: Vec<String>,
}

impl SoftwareUpdate {
    /// Folder and file name on the watch.
    pub fn target(&self) -> (String, String) {
        (self.installation.path.replace('\\', "/"), self.installation.file_name.clone())
    }

    pub fn shown_version(&self) -> &str {
        if self.display_version.is_empty() { &self.version } else { &self.display_version }
    }

    pub fn remote(&self) -> Remote {
        let d = &self.deliverable;
        let url = if d.secure_download_url.is_empty() { &d.download_url } else { &d.secure_download_url };
        Remote { urls: vec![url.clone()], md5: d.md5.to_ascii_lowercase(), size: d.size_in_bytes }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UniversalMap {
    #[serde(deserialize_with = "nd")]
    pub release: Release,
    #[serde(deserialize_with = "nd")]
    pub display_name: String,
    /// TopoActive, Golf, Points of Interest, Base maps ...
    #[serde(deserialize_with = "nd")]
    pub map_type: String,
    pub geographic_region: Option<Region>,
    /// The licence texts; their names say where the data comes from.
    #[serde(deserialize_with = "nd")]
    pub eula_urls: Vec<String>,
    #[serde(deserialize_with = "nd")]
    pub files_to_remove: Vec<FileToRemove>,
    #[serde(deserialize_with = "nd")]
    pub install_options: Vec<InstallOption>,
    pub is_reinstall: bool,
    /// False for maps the watch needs (base map, golf courses).
    pub can_uninstall: bool,
    #[serde(deserialize_with = "nd")]
    pub download_hosts: Hosts,
    /// 0 not installed, 1 installed, 2 partly installed, 3 newer on the watch.
    pub installation_state: u8,
    /// Express copies the reply's directoriesToRemove into every map.
    #[serde(deserialize_with = "nd")]
    pub file_cleanup_rules: Vec<CleanupRule>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Release {
    #[serde(deserialize_with = "nd")]
    pub product_group_name: String,
    #[serde(deserialize_with = "nd")]
    pub product_group_code: String,
    pub major_version: u32,
    pub minor_version: u32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Region {
    #[serde(deserialize_with = "nd")]
    pub title: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileToRemove {
    #[serde(deserialize_with = "nd")]
    pub file_name: String,
    #[serde(deserialize_with = "nd")]
    pub part_number: String,
    pub size_in_bytes: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InstallOption {
    /// Sent back unchanged to activate the map.
    pub identifier: Value,
    pub is_preferred: bool,
    /// An image of the area the map covers.
    #[serde(deserialize_with = "nd")]
    pub preview_url: String,
    #[serde(deserialize_with = "nd")]
    pub files: Vec<Content>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Content {
    #[serde(deserialize_with = "nd")]
    pub part_number: String,
    /// Path on the watch's internal storage, e.g. Garmin/gmapbmap.img.
    #[serde(deserialize_with = "nd")]
    pub file_name: String,
    /// What the file is, e.g. PreProgrammedNamedMaps (the map itself),
    /// SubRegionDEMMaps (elevation), TopoActiveInstaSearch (search index).
    #[serde(deserialize_with = "nd")]
    pub data_type: String,
    #[serde(deserialize_with = "nd")]
    pub deliverable_options: Vec<DeliverableOption>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeliverableOption {
    /// 1 is the file itself (2 manifest, 3 package, 4 and 5 previews).
    #[serde(rename = "type")]
    pub kind: u8,
    /// Relative to a download host, or a full URL.
    #[serde(deserialize_with = "nd")]
    pub url: String,
    /// Base64.
    #[serde(deserialize_with = "nd")]
    pub md5: String,
    pub size_in_bytes: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hosts {
    #[serde(deserialize_with = "nd")]
    pub foreground_primary_host: String,
    #[serde(deserialize_with = "nd")]
    pub failover_hosts: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CleanupRule {
    #[serde(deserialize_with = "nd")]
    pub path: String,
    /// `*` matches any run of characters, case is ignored.
    #[serde(deserialize_with = "nd")]
    pub file_match: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct MapsReply {
    #[serde(deserialize_with = "nd")]
    maps: Vec<UniversalMap>,
    #[serde(deserialize_with = "nd")]
    directories_to_remove: Vec<CleanupRule>,
}

impl MapsReply {
    /// The maps, each with the cleanup rules of the reply. A file to remove
    /// without a name is left out: its path would be the storage itself.
    fn into_maps(mut self) -> Vec<UniversalMap> {
        for m in &mut self.maps {
            m.files_to_remove.retain(|f| !f.file_name.trim_matches(['/', '\\', ' ']).is_empty());
            m.file_cleanup_rules.extend(self.directories_to_remove.iter().cloned());
        }
        self.maps
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Activation {
    #[serde(deserialize_with = "nd")]
    pub unlocks: Vec<Unlock>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Unlock {
    /// Path on the watch, e.g. Garmin/xxx.gma.
    #[serde(deserialize_with = "nd")]
    pub file_name: String,
    /// Base64.
    #[serde(deserialize_with = "nd")]
    pub gma: String,
}

impl UniversalMap {
    /// The option Express installs: the preferred one, else the first.
    pub fn option(&self) -> Option<&InstallOption> {
        self.install_options.iter().find(|o| o.is_preferred).or(self.install_options.first())
    }

    /// The map image's part number: unique per map (several maps share a
    /// region part number) and the part the watch lists once it has the map.
    pub fn part(&self) -> String {
        let id = self.option().map(|o| &o.identifier);
        id.and_then(|i| i["mapImagePartNumber"].as_str()).unwrap_or(&self.release.product_group_code).to_string()
    }

    pub fn key(&self) -> String {
        format!("map:{}", self.part())
    }

    pub fn version(&self) -> String {
        format!("{}.{}", self.release.major_version, self.release.minor_version)
    }

    /// Each file to put on the watch with where to get it.
    pub fn files(&self) -> Result<Vec<(Content, Remote)>> {
        let Some(o) = self.option() else { return Ok(vec![]) };
        let mut out = Vec::new();
        for c in &o.files {
            let d = c.deliverable_options.iter().find(|d| d.kind == 1).with_context(|| format!("{}: the service names no download for it", c.file_name))?;
            let urls = if d.url.starts_with("http") {
                vec![d.url.clone()]
            } else {
                let h = &self.download_hosts;
                std::iter::once(&h.foreground_primary_host)
                    .chain(&h.failover_hosts)
                    .filter(|h| !h.is_empty())
                    .map(|h| format!("{}/{}", h.trim_end_matches('/'), d.url.trim_start_matches('/')))
                    .collect()
            };
            let md5 = hex::encode(base64(&d.md5).with_context(|| format!("MD5 of {}", c.file_name))?);
            out.push((c.clone(), Remote { urls, md5, size: d.size_in_bytes }));
        }
        Ok(out)
    }

    pub fn size(&self) -> u64 {
        self.files().map(|f| f.iter().map(|(_, r)| r.size).sum()).unwrap_or(0)
    }
}

/// A file to download, from the first URL that works, checked by MD5 (hex).
#[derive(Debug, Clone)]
pub struct Remote {
    pub urls: Vec<String>,
    pub md5: String,
    pub size: u64,
}

/// Standard base64 with padding.
pub fn base64_encode(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decodes standard base64 (as the map service sends MD5s and unlocks).
pub fn base64(s: &str) -> Result<Vec<u8>> {
    let val = |c: u8| -> Result<u32> {
        Ok(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => bail!("not base64: {:?}", c as char),
        } as u32)
    };
    let s: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Ok(out)
}

/// Garmin's update services answer 502, 503 or 504 now and then (seen on
/// unit info and on GetPreloadedMapUpdates), which they mean as "try again":
/// a call is tried up to three times, 1 s and then 3 s apart.
fn busy_retry<T>(what: &str, call: impl FnMut() -> Result<T, ureq::Error>) -> Result<T> {
    busy_retry_after(what, &[1000, 3000], call)
}

/// busy_retry with the waits in milliseconds.
fn busy_retry_after<T>(what: &str, waits_ms: &[u64], mut call: impl FnMut() -> Result<T, ureq::Error>) -> Result<T> {
    let mut waits = waits_ms.iter();
    loop {
        match call() {
            Err(ureq::Error::StatusCode(c @ (502..=504))) => match waits.next() {
                Some(ms) => std::thread::sleep(std::time::Duration::from_millis(*ms)),
                None => bail!("{what}: http status: {c}, Garmin's service is busy (tried 3 times)"),
            },
            r => return r.with_context(|| what.to_string()),
        }
    }
}

/// The update services with the headers Express sends.
pub struct Service {
    session: String,
    locale: String,
}

impl Service {
    /// `locale` as Express sends it, e.g. en-GB.
    pub fn new(locale: &str) -> Service {
        // Express sends a new GUID per run; any unique value does.
        let mut h = Md5::new();
        h.update(format!("{:?}{}", std::time::SystemTime::now(), std::process::id()));
        let g = hex::encode(h.finalize());
        let session = format!("{}-{}-{}-{}-{}", &g[..8], &g[8..12], &g[12..16], &g[16..20], &g[20..]);
        Service { session, locale: locale.replace('_', "-") }
    }

    pub(crate) fn locale(&self) -> &str {
        &self.locale
    }

    fn headers<B>(&self, r: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        r.header("Garmin-Client-Name", "express")
            .header("Garmin-Client-Version", CLIENT_VERSION)
            .header("Garmin-Client-Platform", "WINDOWS")
            .header("Garmin-Client-Platform-Version", "10.0")
            .header("Garmin-Client-LocaleCode", &self.locale)
            .header("Garmin-Client-SessionId", &self.session)
            .header("Accept-Language", &self.locale)
            .header("Accept", "application/json")
    }

    pub(crate) fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        let body = serde_json::to_vec(body)?;
        let mut r = busy_retry(path, || self.headers(ureq::post(format!("{OMT}{path}"))).header("Content-Type", "application/json").send(&body[..]))?;
        let b = r.body_mut().with_config().limit(64 << 20).read_to_vec()?;
        serde_json::from_slice(&b).with_context(|| format!("{path}: reply"))
    }

    pub fn unit_info(&self, x: &DeviceXml) -> Result<UnitInfo> {
        let path = format!("/api/unit-info/manufacturers/Taiwan/unitids/{}?primaryFirmwarePartNumber={}", x.unit_id, x.part_number);
        let mut r = busy_retry("unit info", || self.headers(ureq::get(format!("{OMT}{path}"))).call())?;
        serde_json::from_slice(&r.body_mut().read_to_vec()?).context("unit info: reply")
    }

    /// The XML as the service wants it (unchanged for most watches).
    pub fn repair(&self, x: &DeviceXml) -> Result<DeviceXml> {
        let r: Value = self.post("/Devices/xHaas/RepairDeviceXml", &json!({ "content": x.raw }))?;
        let fixed = r["content"].as_str().or(r["Content"].as_str()).context("repaired XML missing")?;
        DeviceXml::parse(fixed)
    }

    /// Every software part for the watch: the newer ones and, with their
    /// is_reinstall flag set, the ones it has already.
    pub fn software(&self, x: &DeviceXml) -> Result<Vec<SoftwareUpdate>> {
        let body = json!({ "garminDeviceXml": x.raw, "isUserInteractive": false, "clientInfo": {} });
        let r: Value = self.post("/api/device-software/v1/updates?filter=all", &body)?;
        Ok(serde_json::from_value(r["updates"].clone()).context("software updates")?)
    }

    /// Maps from api/maps/universal/update (`reinstall` false: updates and
    /// maps not on the watch) or /reinstall (the installed maps).
    pub fn maps(&self, x: &DeviceXml, reinstall: bool) -> Result<Vec<UniversalMap>> {
        let path = if reinstall { "/api/maps/universal/reinstall" } else { "/api/maps/universal/update" };
        let body = json!({ "garminDeviceXml": x.raw, "options": { "groupingMode": 2, "extractionMode": 2 } });
        Ok(self.post::<MapsReply>(path, &body)?.into_maps())
    }

    /// Activates maps for this watch and returns their unlock files.
    pub fn activate(&self, x: &DeviceXml, identifiers: &[Value]) -> Result<Activation> {
        self.post("/api/maps/universal/activate", &json!({ "garminDeviceXml": x.raw, "installedMaps": identifiers }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// The service has a newer version than the watch.
    Update,
    /// Not on the watch; can be installed (maps).
    Available,
    /// On the watch and current; can be installed again.
    Reinstall,
}

/// One line of the update list: a software part (with its metadata entry)
/// or a map.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Offer {
    pub key: String,
    pub map: bool,
    pub name: String,
    pub part: String,
    pub installed: Option<String>,
    pub offered: String,
    pub action: Action,
    pub size: u64,
    pub target: String,
    pub notes: Vec<String>,
    /// A map on the watch which may be removed.
    pub removable: bool,
    /// What the map service says about a map.
    pub info: Option<MapInfo>,
    /// The installed maps that need this file.
    pub needed_by: Vec<String>,
    /// A file the installed maps need which is not on the watch (the watch
    /// deletes the files of a removed map when it is disconnected, shared
    /// ones included).
    pub missing: bool,
    /// For a map on the watch: the other maps that use some of its files.
    pub shares_with: Vec<String>,
}

/// What the map service says about a map, to choose which to install.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapInfo {
    pub kind: String,
    pub region: String,
    pub product: String,
    /// The files with their data type and size.
    pub parts: Vec<(String, u64)>,
    pub preview_url: String,
    /// Where the data comes from, from the licence's file name (e.g. osm).
    pub source: String,
}

impl UniversalMap {
    pub fn info(&self) -> MapInfo {
        let files = self.files().unwrap_or_default();
        MapInfo {
            kind: self.map_type.clone(),
            region: self.geographic_region.as_ref().map(|r| r.title.clone()).unwrap_or_default(),
            product: self.release.product_group_name.clone(),
            parts: files.iter().map(|(c, r)| (c.data_type.clone(), r.size)).collect(),
            preview_url: self.option().map(|o| o.preview_url.clone()).unwrap_or_default(),
            source: self
                .eula_urls
                .iter()
                .filter_map(|u| u.rsplit('/').next())
                .map(|f| f.trim_end_matches(".txt").trim_end_matches("_english").to_string())
                .collect::<Vec<_>>()
                .join(", "),
        }
    }
}

/// What the services offer a watch.
pub struct Check {
    /// The XML the services were asked with (repaired if the service wants it).
    pub xml: DeviceXml,
    pub map_type: String,
    pub software: Vec<SoftwareUpdate>,
    pub maps: Vec<UniversalMap>,
    pub map_reinstalls: Vec<UniversalMap>,
    /// Map updates of the older map service (crate::rmu).
    pub legacy: Vec<crate::rmu::LegacyMap>,
    /// Why the maps were not checked: the map service's error. The software
    /// check stands without them.
    pub map_error: Option<String>,
    /// The files in the map folders of the watch ("/" separated, lower case),
    /// when they were looked at (install::look_at_map_files).
    pub present: Option<std::collections::HashSet<String>>,
}

impl Check {
    /// Whether the watch takes its maps from the universal map service
    /// (Express: Universal, or UniversalDetect with optional maps).
    pub fn universal_maps(map_type: &str, x: &DeviceXml) -> bool {
        map_type == "Universal" || (map_type == "UniversalDetect" && x.raw.contains("<Name>PreProgrammedNamedMaps</Name>"))
    }

    /// Whether the watch takes its maps from the older map service (Express:
    /// LegacyRmu, or UniversalDetect without optional maps).
    pub fn legacy_maps(map_type: &str, x: &DeviceXml) -> bool {
        (map_type == "LegacyRmu" || map_type == "UniversalDetect") && !Self::universal_maps(map_type, x)
    }

    /// The map service GarminSync uses for this watch: universal, legacy, or
    /// the type the unit info names when GarminSync has no support for it.
    /// Whether the watch has maps at all: a watch without map data types (the
    /// Venu Sq) has none, and the map services are not asked for it.
    pub fn has_maps(x: &DeviceXml) -> bool {
        x.data_types.iter().any(|t| t.name.contains("Maps"))
    }

    pub fn map_service(&self) -> String {
        if !Self::has_maps(&self.xml) {
            "none".into()
        } else if Self::universal_maps(&self.map_type, &self.xml) {
            "universal".into()
        } else if Self::legacy_maps(&self.map_type, &self.xml) {
            "legacy".into()
        } else {
            self.map_type.clone()
        }
    }

    pub fn run(svc: &Service, x: &DeviceXml) -> Result<Check> {
        // Unit info only says which map service the watch uses and whether
        // its XML needs a repair, so without it the software is still checked.
        let (info, unit_error) = match svc.unit_info(x) {
            Ok(i) => (i, None),
            Err(e) => (UnitInfo::default(), Some(format!("{e:#}"))),
        };
        // Express keeps the XML as it is when the repair fails.
        let xml = if info.xml_repair == "Required" { svc.repair(x).unwrap_or_else(|_| x.clone()) } else { x.clone() };
        let software = svc.software(&xml)?;
        // A map service that fails (Garmin's older one answers 503 at times)
        // leaves the maps out of this check, not the software.
        let (mut maps, mut map_reinstalls, mut legacy, mut map_error) = (vec![], vec![], vec![], unit_error);
        let has_maps = Self::has_maps(&xml);
        if has_maps && Self::universal_maps(&info.map_update_type, &xml) {
            match svc.maps(&xml, false).and_then(|m| Ok((m, svc.maps(&xml, true)?))) {
                Ok((m, r)) => (maps, map_reinstalls) = (m, r),
                Err(e) => map_error = Some(format!("{e:#}")),
            }
        } else if has_maps && Self::legacy_maps(&info.map_update_type, &xml) {
            match svc.legacy_maps(&xml, info.maps_want_xml()) {
                Ok(l) => legacy = l,
                Err(e) => map_error = Some(format!("{e:#}")),
            }
        }
        Ok(Check { xml, map_type: info.map_update_type, software, maps, map_reinstalls, legacy, map_error, present: None })
    }

    /// The maps on the watch, as the service sees them, each with the files
    /// of the release the watch has. An entry of the update list which is an
    /// update (installed, not a reinstall) carries the files of the newer
    /// release, so it is left out: its files are not on the watch until the
    /// update is installed, and they are not missing (#63: on a fenix 9 Pro
    /// the TopoActive maps of 26.20 counted as missing next to 26.11).
    pub fn installed_maps(&self) -> Vec<&UniversalMap> {
        let mut out: Vec<&UniversalMap> = self.map_reinstalls.iter().filter(|m| m.installation_state != 0).collect();
        for m in self.maps.iter().filter(|m| m.installation_state != 0 && !(matches!(m.installation_state, 1 | 2) && !m.is_reinstall)) {
            if !out.iter().any(|o| o.key() == m.key()) {
                out.push(m);
            }
        }
        out
    }

    /// Every file the installed maps need ("/" separated, lower case), with
    /// the file and the names of the maps that need it.
    pub fn needed_files(&self) -> Vec<(String, Content, Remote, Vec<String>)> {
        let mut out: Vec<(String, Content, Remote, Vec<String>)> = Vec::new();
        for m in self.installed_maps() {
            for (c, r) in m.files().unwrap_or_default() {
                let path = c.file_name.replace('\\', "/").to_ascii_lowercase();
                match out.iter_mut().find(|(p, ..)| *p == path) {
                    Some(e) => e.3.push(m.display_name.clone()),
                    None => out.push((path, c, r, vec![m.display_name.clone()])),
                }
            }
        }
        out
    }

    /// A needed file that is not on the watch (only known once the map
    /// folders were looked at).
    fn missing(&self, path: &str) -> bool {
        self.present.as_ref().is_some_and(|p| !p.contains(&path.to_ascii_lowercase()))
    }

    /// The metadata entry that goes with a software part.
    pub fn meta_of(&self, part: &str) -> Option<&SoftwareUpdate> {
        self.software.iter().find(|u| u.part_number == format!("{part}-META"))
    }

    pub fn offers(&self) -> Vec<Offer> {
        let mut out: Vec<Offer> = self
            .software
            .iter()
            .filter(|u| u.data_type != "UpdateMetadata")
            .map(|u| {
                let (d, f) = u.target();
                let size = u.deliverable.size_in_bytes + self.meta_of(&u.part_number).map_or(0, |m| m.deliverable.size_in_bytes);
                Offer {
                    key: u.part_number.clone(),
                    map: false,
                    // The description often holds Garmin's internal notes, so only the
                    // product name is shown; for map element files (Etyp) that is just
                    // the type, so the file name goes with it.
                    name: if u.product_name == u.data_type { format!("{} {}", u.product_name, u.installation.file_name) } else { u.product_name.clone() },
                    part: u.part_number.clone(),
                    installed: self.xml.part(&u.part_number).and_then(|p| p.version.as_ref().map(|v| v.to_string())),
                    offered: u.shown_version().to_string(),
                    action: if u.installation.is_reinstall { Action::Reinstall } else { Action::Update },
                    size,
                    target: if d.is_empty() { f } else { format!("{d}/{f}") },
                    notes: u.release_notes.iter().flat_map(|n| n.change_log.clone()).collect(),
                    removable: false,
                    info: None,
                    needed_by: vec![],
                    missing: false,
                    shares_with: vec![],
                }
            })
            .collect();
        // Files the installed maps need: the software offer for the same file
        // says which maps need it, and a missing file without one becomes an
        // offer of its own.
        for (path, c, r, maps) in self.needed_files() {
            let missing = self.missing(&path);
            match out.iter_mut().find(|o| o.target.to_ascii_lowercase() == path) {
                Some(o) => {
                    o.needed_by = maps;
                    o.missing = missing;
                }
                None if missing => out.push(Offer {
                    key: format!("file:{path}"),
                    map: false,
                    name: c.file_name.rsplit('/').next().unwrap_or(&c.file_name).to_string(),
                    part: c.part_number.clone(),
                    installed: None,
                    offered: String::new(),
                    action: Action::Update,
                    size: r.size,
                    target: c.file_name.clone(),
                    notes: vec![],
                    removable: false,
                    info: None,
                    needed_by: maps,
                    missing: true,
                    shares_with: vec![],
                }),
                None => {}
            }
        }
        let needed = self.needed_files();
        let map_offer = |m: &UniversalMap, action: Action| Offer {
            key: m.key(),
            map: true,
            name: m.display_name.clone(),
            part: m.part(),
            installed: self.xml.part(&m.part()).and_then(|p| p.version.as_ref().map(|v| v.to_string())),
            offered: m.version(),
            action,
            size: m.size(),
            target: m.files().map(|f| f.iter().map(|(c, _)| c.file_name.clone()).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
            notes: vec![],
            removable: action != Action::Available && m.can_uninstall,
            info: Some(m.info()),
            needed_by: vec![],
            missing: false,
            // Other maps on the watch that use some of the same files.
            shares_with: if action == Action::Available {
                vec![]
            } else {
                let mut names: Vec<String> = needed
                    .iter()
                    .filter(|(_, _, _, maps)| maps.contains(&m.display_name))
                    .flat_map(|(_, _, _, maps)| maps.iter().filter(|n| **n != m.display_name).cloned())
                    .collect();
                names.sort();
                names.dedup();
                names
            },
        };
        for m in &self.maps {
            match (m.installation_state, m.is_reinstall) {
                (1 | 2, false) => out.push(map_offer(m, Action::Update)),
                (0, _) => out.push(map_offer(m, Action::Available)),
                _ => {}
            }
        }
        for m in self.map_reinstalls.iter().filter(|m| m.installation_state != 0) {
            if !out.iter().any(|o| o.key == m.key()) {
                out.push(map_offer(m, Action::Reinstall));
            }
        }
        for m in &self.legacy {
            let Some(main) = m.main() else { continue };
            let u = &m.update;
            out.push(Offer {
                key: m.key(),
                map: true,
                name: u.display_name.clone(),
                part: main.part_number.clone(),
                installed: self.xml.part(&main.part_number_to_replace).and_then(|p| p.version.as_ref().map(|v| v.to_string())),
                offered: format!("{}.{:02}", u.major_version, u.minor_version),
                action: if u.is_reinstall { Action::Reinstall } else { Action::Update },
                size: m.size(&self.xml),
                target: m.plan(&self.xml).map(|p| std::iter::once(&p.map).chain(&p.additions).map(|i| i.path.clone()).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
                notes: vec![],
                removable: false,
                info: Some(m.info(&self.xml)),
                needed_by: vec![],
                missing: false,
                shares_with: vec![],
            });
        }
        out
    }

    /// The map update of the older service behind an offer key.
    pub fn legacy_map(&self, key: &str) -> Option<&crate::rmu::LegacyMap> {
        self.legacy.iter().find(|m| m.key() == key)
    }

    /// The installed map behind an offer key, with the files to delete to
    /// remove it.
    pub fn installed_map(&self, key: &str) -> Option<&UniversalMap> {
        self.map_reinstalls.iter().chain(self.maps.iter().filter(|m| m.installation_state != 0)).find(|m| m.key() == key)
    }

    /// The map behind an offer key: the update or new map, else the reinstall.
    pub fn map(&self, key: &str) -> Option<&UniversalMap> {
        self.maps
            .iter()
            .filter(|m| !(m.installation_state == 1 && m.is_reinstall) && m.installation_state != 3)
            .chain(self.map_reinstalls.iter())
            .find(|m| m.key() == key)
    }
}

/// Downloads one file to `w` from the first URL that answers, checking size
/// and MD5. `salt` adds the garmindlm token the map hosts want.
pub fn download(file: &Remote, salt: &str, w: &mut dyn Write, progress: &mut dyn FnMut(u64, u64)) -> Result<()> {
    let mut last = None;
    let mut resp = None;
    for u in &file.urls {
        let url = if salt.is_empty() { u.clone() } else { crate::keys::tokenize_url(u, salt, now()) };
        match ureq::get(&url).call() {
            Ok(r) => {
                resp = Some(r);
                break;
            }
            Err(e) => last = Some(anyhow::Error::from(e).context(u.clone())),
        }
    }
    let Some(mut resp) = resp else {
        return Err(last.unwrap_or_else(|| anyhow::anyhow!("no URL for the file")));
    };
    let mut r = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut h = Md5::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        w.write_all(&buf[..n])?;
        total += n as u64;
        progress(total, file.size);
    }
    let name = file.urls.first().map(String::as_str).unwrap_or("");
    if total != file.size {
        bail!("{name}: got {total} bytes, expected {}", file.size);
    }
    let got = hex::encode(h.finalize());
    if !got.eq_ignore_ascii_case(&file.md5) {
        bail!("{name}: MD5 {got}, expected {}", file.md5);
    }
    Ok(())
}

/// Whether `name` matches a cleanup rule's pattern: `*` is any run of
/// characters, case is ignored.
pub fn matches(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_ascii_lowercase(), name.to_ascii_lowercase());
    let parts: Vec<&str> = p.split('*').collect();
    if parts.len() == 1 {
        return p == n;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !n.starts_with(first) || !n[first.len()..].ends_with(last) || n.len() < first.len() + last.len() {
        return false;
    }
    let mut rest = &n[first.len()..n.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(i) => rest = &rest[i + mid.len()..],
            None => return false,
        }
    }
    true
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<Device xmlns="http://www.garmin.com/xmlschemas/GarminDevice/v2"><Model><PartNumber>006-B9999-00</PartNumber></Model>
        <Id>1</Id><MassStorageMode><DataType><Name>PreProgrammedNamedMaps</Name></DataType>
        <UpdateFile><PartNumber>006-A</PartNumber><Version><Major>6</Major><Minor>74</Minor></Version></UpdateFile>
        </MassStorageMode></Device>"#;

    fn sw(part: &str, kind: &str, reinstall: bool) -> SoftwareUpdate {
        serde_json::from_value(json!({
            "partNumber": part, "productName": "P", "description": null, "dataType": kind, "version": "6.80",
            "displayVersion": "6.80", "deliverable": { "secureDownloadUrl": "https://x/y", "md5": "AB", "sizeInBytes": 10 },
            "installation": { "isReinstall": reinstall, "path": "Garmin", "fileName": "GUPDATE.GSP", "order": 100 },
            "releaseNotes": null }))
        .unwrap()
    }

    fn map(region: &str, state: u8, reinstall: bool) -> UniversalMap {
        serde_json::from_value(json!({
            "release": { "productGroupCode": "X", "majorVersion": 9, "minorVersion": 10 }, "displayName": region,
            "isReinstall": reinstall, "installationState": state,
            "downloadHosts": { "foregroundPrimaryHost": "https://a/", "failoverHosts": ["http://a/"] },
            "installOptions": [{ "identifier": { "regionPartNumber": "REC-1", "mapImagePartNumber": region }, "isPreferred": true, "files": [
                { "partNumber": "006-F", "fileName": "Garmin/m.img", "deliverableOptions": [
                    { "type": 4, "url": "p.png", "md5": "", "sizeInBytes": 1 },
                    { "type": 1, "url": "rmu/m.img", "md5": "1ycfcokOgTWhTaQIoLP2bQ==", "sizeInBytes": 7 }] },
                { "partNumber": "006-S", "fileName": "Garmin/SID/s.sid", "deliverableOptions": [
                    { "type": 1, "url": "https://d/s.sid", "md5": "BiZOEz+CrzUPOZWTeLJBPg==", "sizeInBytes": 3 }] }] }] }))
        .unwrap()
    }

    #[test]
    fn cleanup_patterns() {
        assert!(matches("*.img", "GMAP3D.IMG"));
        assert!(matches("gmap*3d*.img", "gmapprm3d_x.img"));
        assert!(!matches("gmap*.img", "gmap.gma"));
        assert!(matches("a.sid", "A.SID"));
        assert!(!matches("ab*ba", "aba"));
    }

    #[test]
    fn a_map_without_release_or_hosts_does_not_fail_the_others() {
        let r: MapsReply = serde_json::from_value(json!({ "maps": [{ "displayName": "A", "release": null, "downloadHosts": null }, { "displayName": "B" }] })).unwrap();
        assert_eq!(r.maps.len(), 2);
    }

    #[test]
    fn unit_info_says_whether_maps_want_the_xml() {
        let want = |b: Value| serde_json::from_value::<UnitInfo>(json!({ "mapUpdateType": "LegacyRmu", "applicationBehaviors": b })).unwrap().maps_want_xml();
        assert!(want(json!({ "GetPreloadedMapUpdatesIncludeFullXML": "True" })));
        assert!(want(json!({ "GetPreloadedMapUpdatesIncludeFullXML": true })));
        assert!(!want(json!({ "GetPreloadedMapUpdatesIncludeFullXML": "false" })));
        assert!(!want(json!({})) && !want(Value::Null));
    }

    #[test]
    fn files_to_remove_without_a_name_are_left_out() {
        let r: MapsReply = serde_json::from_value(json!({ "maps": [{ "filesToRemove": [{ "fileName": null, "partNumber": "006-A" }, { "fileName": "/" }, { "fileName": "Garmin/a.img" }] }],
            "directoriesToRemove": [{ "path": "Garmin", "fileMatch": "*.tmp" }] }))
        .unwrap();
        let m = r.into_maps();
        assert_eq!(m[0].files_to_remove.iter().map(|f| f.file_name.as_str()).collect::<Vec<_>>(), ["Garmin/a.img"]);
        assert_eq!(m[0].file_cleanup_rules.len(), 1);
    }

    #[test]
    fn a_map_file_without_a_download_is_an_error() {
        let mut m = map("006-T", 0, false);
        assert_eq!(m.files().unwrap().len(), 2);
        m.install_options[0].files[1].deliverable_options[0].kind = 2;
        assert!(m.files().unwrap_err().to_string().contains("s.sid"));
    }

    #[test]
    fn decodes_base64() {
        assert_eq!(hex::encode(base64("1ycfcokOgTWhTaQIoLP2bQ==").unwrap()), "d7271f72890e8135a14da408a0b3f66d");
        assert_eq!(base64("TWE=").unwrap(), b"Ma");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
        assert!(base64("a!").is_err());
    }

    #[test]
    fn busy_services_are_asked_again() {
        let mut n = 0;
        let r = busy_retry_after("x", &[0, 0], || {
            n += 1;
            if n < 3 { Err(ureq::Error::StatusCode(503)) } else { Ok(n) }
        });
        assert_eq!(r.unwrap(), 3);
        let mut n = 0;
        let e = busy_retry_after::<()>("unit info", &[0, 0], || {
            n += 1;
            Err(ureq::Error::StatusCode(503))
        });
        assert_eq!(n, 3);
        assert!(format!("{:#}", e.unwrap_err()).contains("503"));
        let mut n = 0;
        let _ = busy_retry_after::<()>("x", &[0, 0], || {
            n += 1;
            Err(ureq::Error::StatusCode(404))
        });
        assert_eq!(n, 1, "other errors are not retried");
    }

    #[test]
    fn offers_updates_new_maps_and_reinstalls() {
        let check = Check {
            xml: DeviceXml::parse(XML).unwrap(),
            map_type: "UniversalDetect".into(),
            software: vec![sw("006-A", "Firmware", false), sw("006-A-META", "UpdateMetadata", false), sw("006-B", "Firmware", true)],
            maps: vec![map("006-U", 1, false), map("006-N", 0, false), map("006-R", 1, true), map("006-W", 3, false)],
            map_reinstalls: vec![map("006-R", 1, true), map("006-U", 1, true)],
            legacy: vec![],
            map_error: None,
            present: Some(["garmin/m.img".to_string()].into_iter().collect()),
        };
        assert!(Check::universal_maps("UniversalDetect", &check.xml));
        let o = check.offers();
        let act = |k: &str| o.iter().find(|o| o.key == k).map(|o| o.action);
        assert_eq!(act("006-A"), Some(Action::Update));
        assert_eq!(act("006-A-META"), None);
        assert_eq!(act("006-B"), Some(Action::Reinstall));
        assert_eq!(act("map:006-U"), Some(Action::Update));
        assert_eq!(act("map:006-N"), Some(Action::Available));
        assert_eq!(act("map:006-R"), Some(Action::Reinstall));
        assert_eq!(act("map:006-W"), None);
        let a = o.iter().find(|o| o.key == "006-A").unwrap();
        assert_eq!((a.installed.as_deref(), a.size, a.target.as_str()), (Some("6.74"), 20, "Garmin/GUPDATE.GSP"));
        let files = check.map("map:006-U").unwrap().files().unwrap();
        assert_eq!(files[0].1.urls, ["https://a/rmu/m.img", "http://a/rmu/m.img"]);
        assert_eq!(files[0].1.md5, "d7271f72890e8135a14da408a0b3f66d");
        assert_eq!(files[1].1.urls, ["https://d/s.sid"]);
        assert!(check.map("map:006-R").unwrap().is_reinstall);
        // The three installed test maps use Garmin/SID/s.sid, which is not on the watch.
        let s = o.iter().find(|o| o.key == "file:garmin/sid/s.sid").unwrap();
        assert!(s.missing && s.needed_by.len() == 3, "{s:?}");
        assert_eq!(o.iter().find(|o| o.key == "map:006-U").unwrap().shares_with, ["006-R", "006-W"]);
        assert!(o.iter().find(|o| o.key == "map:006-N").unwrap().shares_with.is_empty());
    }

    /// A map with an update and no reinstall entry: the files of the newer
    /// release are not on the watch, and they are not missing either.
    #[test]
    fn files_of_a_pending_update_are_not_missing() {
        let mut t = map("006-T", 1, false);
        for f in &mut t.install_options[0].files {
            f.file_name = f.file_name.replace("m.img", "t2.img").replace("s.sid", "t2.sid");
        }
        let check = Check {
            xml: DeviceXml::parse(XML).unwrap(),
            map_type: "UniversalDetect".into(),
            software: vec![],
            maps: vec![t],
            map_reinstalls: vec![map("006-R", 1, true)],
            legacy: vec![],
            map_error: None,
            present: Some(["garmin/m.img".to_string(), "garmin/sid/s.sid".to_string()].into_iter().collect()),
        };
        let o = check.offers();
        assert!(o.iter().all(|o| !o.missing), "{:?}", o.iter().filter(|o| o.missing).map(|o| &o.key).collect::<Vec<_>>());
        assert!(check.needed_files().iter().all(|(p, ..)| !p.contains("t2")));
        assert_eq!(o.iter().find(|o| o.key == "map:006-T").map(|o| o.action), Some(Action::Update));
    }
}

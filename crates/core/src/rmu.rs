//! Garmin's older map service (MapUpdateService, "legacy RMU"). Express uses
//! it for watches whose unit info says LegacyRmu, or UniversalDetect without
//! a PreProgrammedNamedMaps data type in GarminDevice.xml (the fenix 6 Pro).
//! The calls take JSON, the replies come in PascalCase:
//! GetPreloadedMapUpdates lists the map updates of the watch,
//! GetDownloadDetails says per update what to download and what it replaces,
//! and ActivateMapUpdate unlocks it for the watch.

use crate::device_xml::DeviceXml;
use crate::updates::{Remote, Service};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

/// null in a reply reads as the default value.
fn nd<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// One map update of GetPreloadedMapUpdates (MapUpdateInfo).
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MapUpdate {
    #[serde(deserialize_with = "nd")]
    pub product_key: String,
    pub is_reinstall: bool,
    /// The product, e.g. REC-RTEU-15; GetDownloadDetails takes it.
    #[serde(deserialize_with = "nd")]
    pub part_number: String,
    /// 1 Lifetime, 2 Onetime, 3 NuMapsGuarantee, 4 Purchasable, 5 MapCare.
    pub update_type: i32,
    pub major_version: i32,
    pub minor_version: i32,
    #[serde(deserialize_with = "nd")]
    pub product_group: String,
    #[serde(deserialize_with = "nd")]
    pub display_name: String,
    #[serde(deserialize_with = "nd")]
    pub eula_url: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct FileToRemove {
    /// A file name, or a part number the XML names a file for.
    #[serde(deserialize_with = "nd")]
    pub identifier: String,
    pub is_file_name: bool,
    pub size_in_bytes: i64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Url {
    /// 1 the file itself, 2 a download manifest, 4 a preview picture.
    #[serde(rename = "Type")]
    pub kind: i32,
    #[serde(deserialize_with = "nd")]
    pub url: String,
    /// Hex.
    #[serde(deserialize_with = "nd")]
    pub md5: String,
    #[serde(deserialize_with = "nd")]
    pub size: u64,
    pub is_relative: bool,
}

/// DeliverableContent: a map file, with the files that come with it.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Content {
    #[serde(deserialize_with = "nd")]
    pub part_number: String,
    #[serde(deserialize_with = "nd")]
    pub display_name: String,
    #[serde(deserialize_with = "nd")]
    pub unlock_code: String,
    #[serde(deserialize_with = "nd")]
    pub content_type: String,
    #[serde(deserialize_with = "nd")]
    pub additional_content: Vec<Content>,
    #[serde(deserialize_with = "nd")]
    pub part_number_to_replace: String,
    pub is_recommended: bool,
    #[serde(deserialize_with = "nd")]
    pub urls: Vec<Url>,
    #[serde(deserialize_with = "nd")]
    pub smaller_content_options: Vec<Content>,
    pub is_reinstall_only: bool,
    pub content_to_replace: Option<FileToRemove>,
    #[serde(deserialize_with = "nd")]
    pub extra_contents: Vec<Content>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Hosts {
    #[serde(deserialize_with = "nd")]
    pub foreground_primary_host: String,
    #[serde(deserialize_with = "nd")]
    pub failover_hosts: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Details {
    #[serde(deserialize_with = "nd")]
    pub files_to_remove: Vec<FileToRemove>,
    #[serde(deserialize_with = "nd")]
    pub available_contents: Vec<Content>,
    /// null when the update has nothing for the watch itself.
    #[serde(deserialize_with = "nd")]
    pub download_hosts: Hosts,
}

/// A map update with what GetDownloadDetails says about it.
#[derive(Debug, Clone)]
pub struct LegacyMap {
    pub update: MapUpdate,
    pub details: Details,
}

impl Content {
    /// The map file itself (URL type 1), on the download hosts when the URL
    /// is relative.
    pub fn file(&self, hosts: &Hosts) -> Option<Remote> {
        let u = self.urls.iter().find(|u| u.kind == 1)?;
        let urls = if u.is_relative {
            std::iter::once(&hosts.foreground_primary_host)
                .chain(&hosts.failover_hosts)
                .filter(|h| !h.is_empty())
                .map(|h| format!("{}/{}", h.trim_end_matches('/'), u.url.trim_start_matches('/')))
                .collect()
        } else {
            vec![u.url.clone()]
        };
        Some(Remote { urls, md5: u.md5.to_ascii_lowercase(), size: u.size })
    }

    /// The file name the server gives it, e.g. D7672140A.img.
    pub fn file_name(&self) -> Option<&str> {
        self.urls.iter().find(|u| u.kind == 1).and_then(|u| u.url.rsplit('/').next())
    }

    /// This content and the smaller regions it can be replaced with. Express
    /// leaves out a content with neither a file nor a download manifest, and
    /// one whose two sizes differ.
    fn with_smaller<'a>(&'a self, out: &mut Vec<&'a Content>) {
        let url = |kind| self.urls.iter().find(|u| u.kind == kind);
        match (url(1), url(2)) {
            (None, None) => return,
            (Some(f), Some(m)) if f.size != m.size => return,
            _ => out.push(self),
        }
        self.smaller_content_options.iter().for_each(|c| c.with_smaller(out));
    }

    pub fn preview_url(&self) -> Option<&str> {
        self.urls.iter().find(|u| u.kind == 4).map(|u| u.url.as_str())
    }
}

/// FullUnitInfo as Express sends it: the unit, its software and the update
/// files and data types of GarminDevice.xml.
pub fn full_unit_info(x: &DeviceXml) -> Result<Value> {
    let unit_id: i64 = x.unit_id.trim().parse().context("unit id")?;
    let mut types: Vec<(String, Vec<Value>)> = Vec::new();
    for t in &x.data_types {
        let loc = json!({ "baseName": t.base_name, "extension": t.extension, "path": t.path });
        match types.iter_mut().find(|(n, _)| *n == t.name) {
            Some((_, l)) => l.push(loc),
            None => types.push((t.name.clone(), vec![loc])),
        }
    }
    Ok(json!({
        "unitId": unit_id,
        "firstFix": x.first_fix,
        "softwarePartNumber": x.part_number,
        "softwareVersion": x.software_version,
        "updateFiles": x.parts.iter().map(|p| json!({
            "fileName": p.file_name,
            "majorVersion": p.version.as_ref().map_or(0, |v| v.major),
            "minorVersion": p.version.as_ref().map_or(0, |v| v.minor),
            "partNumber": p.part_number,
            "path": p.path,
        })).collect::<Vec<_>>(),
        "dataTypes": types.into_iter().map(|(n, l)| json!({ "name": n, "locations": l })).collect::<Vec<_>>(),
    }))
}

/// The update type of a map which has to be bought.
const PURCHASABLE: i32 = 4;

/// The map updates in a reply of GetPreloadedMapUpdates; null means none.
fn offered(r: &Value) -> Result<Vec<MapUpdate>> {
    let updates: Option<Vec<MapUpdate>> = serde_json::from_value(r["MapUpdates"].clone()).context("map updates")?;
    // Express does not offer the ones which have to be bought first.
    Ok(updates.unwrap_or_default().into_iter().filter(|u| u.update_type != PURCHASABLE).collect())
}

fn preloaded_request(x: &DeviceXml, locale: &str, with_xml: bool) -> Result<Value> {
    let unit_id: i64 = x.unit_id.trim().parse().context("unit id")?;
    let mut body = json!({
        "basicUnitInfo": { "unitId": unit_id, "firstFix": x.first_fix },
        "isUserInteractive": true,
        "clientInfo": { "localeCode": locale },
    });
    if with_xml {
        body["deviceXml"] = json!(x.raw);
    }
    Ok(body)
}

impl Service {
    /// The map updates of the watch with their download details.
    /// `with_xml` sends GarminDevice.xml along (UnitInfo::maps_want_xml).
    pub fn legacy_maps(&self, x: &DeviceXml, with_xml: bool) -> Result<Vec<LegacyMap>> {
        let body = preloaded_request(x, self.locale(), with_xml)?;
        let r: Value = self.post("/Rce/ProtobufApi/MapUpdateService/GetPreloadedMapUpdates", &body)?;
        let updates = offered(&r)?;
        let full = full_unit_info(x)?;
        let mut out = Vec::new();
        for update in updates {
            let body = json!({ "fullUnitInfo": full, "partNumber": update.part_number, "clientInfo": { "localeCode": self.locale() } });
            let details: Details = self
                .post("/Rce/ProtobufApi/MapUpdateService/GetDownloadDetails", &body)
                .with_context(|| format!("download details of {}", update.display_name))?;
            out.push(LegacyMap::new(update, details, x));
        }
        Ok(out)
    }
}

/// A file of a map update and where it goes on the watch.
#[derive(Debug, Clone)]
pub struct Item {
    pub part_number: String,
    /// "/" separated, from the storage root, e.g. Garmin/gmapprom.img.
    pub path: String,
    pub remote: Remote,
}

/// What installing a map update does, worked out as Express does it.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The map itself, under the name of the file it replaces.
    pub map: Item,
    /// The files that come with it (DEM, road data, base map, other regions).
    pub additions: Vec<Item>,
    /// Files to delete if present: the replaced ones and the targets.
    pub remove: Vec<String>,
    /// File names the service wants deleted, looked for in the map folder.
    pub remove_names: Vec<String>,
    /// For ActivateMapUpdate: the additions first, the map last.
    pub part_numbers: Vec<String>,
    /// Where Express leaves its `.express` file.
    pub marker_dir: String,
}

fn join(dir: &str, name: &str) -> String {
    let dir = dir.trim_matches(['/', '\\']).replace('\\', "/");
    if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") }
}

/// `name` fits `<base>[0-9]?.<ext>` (Express matches it anywhere in the name).
fn fits(name: &str, base: &str, ext: &str) -> bool {
    let (n, b) = (name.to_ascii_lowercase(), base.to_ascii_lowercase());
    let tail = format!(".{}", ext.to_ascii_lowercase());
    n.match_indices(&b).any(|(i, _)| {
        let rest = &n[i + b.len()..];
        rest.starts_with(&tail) || (rest.as_bytes().first().is_some_and(|c| c.is_ascii_digit()) && rest[1..].starts_with(&tail))
    })
}

impl LegacyMap {
    /// The service may call a map a reinstall which the watch does not list
    /// (any more); Express then offers it as an update.
    fn new(update: MapUpdate, details: Details, x: &DeviceXml) -> LegacyMap {
        let mut m = LegacyMap { update, details };
        m.update.is_reinstall &= m.contents().iter().any(|c| x.part(&c.part_number).is_some());
        m
    }

    /// The key of its offer.
    pub fn key(&self) -> String {
        format!("rmu:{}", self.update.part_number)
    }

    /// The contents to choose from, each followed by its smaller regions.
    fn contents(&self) -> Vec<&Content> {
        let mut out = Vec::new();
        self.details.available_contents.iter().for_each(|c| c.with_smaller(&mut out));
        out
    }

    /// The content Express installs: the recommended one, else the first.
    pub fn main(&self) -> Option<&Content> {
        let c = self.contents();
        c.iter().find(|c| c.is_recommended).or(c.first()).copied()
    }

    /// The additions in Express's order: the content's own, then for each
    /// extra its additions and the extra itself (another region), each part
    /// number once.
    fn additions(&self, x: &DeviceXml) -> Vec<Content> {
        let Some(main) = self.main() else { return vec![] };
        let nmaps = x.data_types.iter().any(|t| t.name == "NMaps");
        let mut out: Vec<Content> = Vec::new();
        let mut add = |c: Content| match out.iter_mut().find(|o| o.part_number == c.part_number) {
            Some(o) => *o = c,
            None => out.push(c),
        };
        for c in &main.additional_content {
            add(c.clone());
        }
        for e in &main.extra_contents {
            for c in &e.additional_content {
                add(c.clone());
            }
            let mut e = e.clone();
            e.content_type = if e.content_type == "SupplementalMaps" && !nmaps { "SupplementalMaps1".into() } else { "NMaps".into() };
            add(e);
        }
        out
    }

    pub fn size(&self, x: &DeviceXml) -> u64 {
        let hosts = &self.details.download_hosts;
        self.main().into_iter().chain(self.additions(x).iter()).filter_map(|c| c.file(hosts)).map(|r| r.size).sum()
    }

    /// What the service says about it, for the Maps tab.
    pub fn info(&self, x: &DeviceXml) -> crate::updates::MapInfo {
        let hosts = &self.details.download_hosts;
        let main = self.main();
        crate::updates::MapInfo {
            kind: main.map(|c| c.content_type.clone()).unwrap_or_default(),
            region: self.regions().join(", "),
            product: self.update.product_group.clone(),
            parts: main
                .into_iter()
                .chain(self.additions(x).iter())
                .filter_map(|c| c.file(hosts).map(|r| (c.content_type.clone(), r.size)))
                .collect(),
            preview_url: main.and_then(|c| c.preview_url()).unwrap_or_default().to_string(),
            source: self.update.eula_url.rsplit('/').next().unwrap_or_default().trim_end_matches(".txt").trim_end_matches("_english").to_string(),
        }
    }

    /// The regions it covers: the content and the other regions with it.
    pub fn regions(&self) -> Vec<String> {
        let Some(main) = self.main() else { return vec![] };
        std::iter::once(main).chain(&main.extra_contents).map(|c| c.display_name.clone()).filter(|n| !n.is_empty()).collect()
    }

    pub fn plan(&self, x: &DeviceXml) -> Result<Plan> {
        let name = &self.update.display_name;
        let main = self.main().with_context(|| format!("{name}: the service lists nothing to install"))?;
        let hosts = &self.details.download_hosts;
        let proms: Vec<&crate::device_xml::DataType> = x
            .data_types
            .iter()
            .filter(|t| t.to_unit() && t.name.strip_prefix("PreProgrammedMaps").is_some_and(|r| r.len() <= 1 && r.chars().all(|c| c.is_ascii_digit())))
            .collect();
        let first = proms.first().with_context(|| format!("{name}: the watch has no data type for maps"))?;

        // The map takes the place (and name) of the file it replaces, if that
        // name is one of the watch's map names; else it keeps its own name.
        let replaced: Vec<&crate::device_xml::Part> = x.parts.iter().filter(|p| !main.part_number_to_replace.is_empty() && p.part_number == main.part_number_to_replace).collect();
        let old = replaced.iter().find(|p| p.version.as_ref().is_some_and(|v| v.major != 0 && v.minor != 0)).or(replaced.first());
        let own = main.file_name().with_context(|| format!("{name}: no file to download"))?;
        let map_path = match old {
            Some(p) if proms.iter().any(|t| fits(&p.file_name, &t.base_name, &t.extension)) => join(&p.path, &p.file_name),
            _ => join(&first.path, own),
        };
        let map = Item { part_number: main.part_number.clone(), path: map_path.clone(), remote: main.file(hosts).context("map file")? };

        let mut taken = vec![map_path.to_ascii_lowercase()];
        let mut additions = Vec::new();
        for c in self.additions(x) {
            let Some(remote) = c.file(hosts) else {
                // Express builds such a file from the parts its manifest lists.
                if c.urls.iter().any(|u| u.kind == 2) {
                    bail!("{name}: {} only comes as a download manifest, which GarminSync can not install", c.part_number);
                }
                continue;
            };
            let url_name = c.file_name().unwrap_or_default().to_string();
            let t = x.input(&c.content_type).with_context(|| format!("{name}: the watch has no data type {}", c.content_type))?;
            let (stem, ext) = url_name.rsplit_once('.').unwrap_or((&url_name, ""));
            let stem = if !t.base_name.is_empty() && c.part_number != "006-D2047-00" { t.base_name.clone() } else { stem.to_string() };
            let ext = if t.extension.is_empty() || c.part_number == "006-D2047-00" { ext.to_string() } else { t.extension.clone() };
            // Express means to number clashing names 1 to 9 but compares them
            // in the wrong case, so all road data files of TopoActive Europe
            // end up as one gmaprda.img there; here each gets its own name.
            let path = std::iter::once(String::new())
                .chain((1..=9).map(|i| i.to_string()))
                .map(|n| join(&t.path, &format!("{stem}{n}.{ext}")))
                .find(|p| !taken.contains(&p.to_ascii_lowercase()))
                .with_context(|| format!("{name}: no free name for {}", c.part_number))?;
            taken.push(path.to_ascii_lowercase());
            additions.push(Item { part_number: c.part_number.clone(), path, remote });
        }

        let mut remove: Vec<String> = Vec::new();
        let mut remove_names = Vec::new();
        let mut push = |p: String| {
            if !remove.iter().any(|r: &String| r.eq_ignore_ascii_case(&p)) {
                remove.push(p);
            }
        };
        // Where the watch has a part. An entry without a folder or a file name
        // names no file, and its path would be the folder (or the storage).
        let file_of = |p: &crate::device_xml::Part| (!p.path.is_empty() && !p.file_name.is_empty()).then(|| join(&p.path, &p.file_name));
        for f in &self.details.files_to_remove {
            if f.is_file_name {
                remove_names.push(f.identifier.clone());
            } else {
                x.parts.iter().filter(|p| p.part_number == f.identifier).filter_map(file_of).for_each(&mut push);
            }
        }
        push(map_path);
        for a in &additions {
            if let Some(p) = x.parts.iter().filter(|p| p.part_number == a.part_number).find_map(file_of) {
                push(p);
            }
            push(a.path.clone());
        }
        let mut part_numbers: Vec<String> = additions.iter().map(|a| a.part_number.clone()).collect();
        part_numbers.push(map.part_number.clone());
        Ok(Plan { map, additions, remove, remove_names, part_numbers, marker_dir: first.path.clone() })
    }

    /// MapUpdateInfo as Express sends it back for the activation.
    fn update_info(&self) -> Value {
        let u = &self.update;
        let mut v = json!({
            "productKey": u.product_key,
            "isReinstall": u.is_reinstall,
            "partNumber": u.part_number,
            "updateType": if u.update_type == 5 { 0 } else { u.update_type },
            "majorVersion": u.major_version,
            "minorVersion": u.minor_version,
            "productGroup": u.product_group,
            "displayName": u.display_name,
            "canAutoStartDownload": false,
        });
        if u.eula_url.starts_with("http") {
            v["eulaUrl"] = json!(u.eula_url);
        }
        v
    }
}

/// The unlocks ActivateMapUpdate returns, by part number.
#[derive(Debug, Default)]
pub struct Unlocks {
    /// (part number, unlock code, GMA bytes).
    pub files: Vec<(String, String, Vec<u8>)>,
}

impl Service {
    /// Activates a map update for the watch.
    pub fn legacy_activate(&self, x: &DeviceXml, m: &LegacyMap, part_numbers: &[String]) -> Result<Unlocks> {
        let body = json!({
            "fullUnitInfo": full_unit_info(x)?,
            "updateInfo": m.update_info(),
            "partNumbersToInstall": part_numbers,
            "clientInfo": { "localeCode": self.locale() },
        });
        let r: Value = self.post("/Rce/ProtobufApi/MapUpdateService/ActivateMapUpdate", &body)?;
        unlocks(&r, part_numbers.last().map(String::as_str).unwrap_or_default())
    }
}

/// The unlocks of an activation reply: the primary one belongs to the map,
/// the others name their part. No primary unlock means none at all.
pub fn unlocks(r: &Value, map_part: &str) -> Result<Unlocks> {
    let gma = |v: &Value| -> Result<Vec<u8>> { v.as_str().filter(|s| !s.is_empty()).map(crate::updates::base64).transpose().map(Option::unwrap_or_default) };
    let primary = r["PrimaryUnlock"].as_str().unwrap_or_default().to_string();
    let primary_gma = gma(&r["PrimaryGma"])?;
    let mut out = Unlocks::default();
    if primary.is_empty() && primary_gma.is_empty() {
        return Ok(out);
    }
    out.files.push((map_part.to_string(), primary, primary_gma));
    for f in r["FileUnlocks"].as_array().into_iter().flatten() {
        let part = f["PartNumber"].as_str().unwrap_or_default();
        let (u, g) = (f["Unlock"].as_str().unwrap_or_default().to_string(), gma(&f["Gma"])?);
        if !part.is_empty() && (!u.is_empty() || !g.is_empty()) {
            out.files.push((part.to_string(), u, g));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The map data types and files of a fenix 6 Pro Solar, made-up unit id.
    fn xml() -> DeviceXml {
        let dt = |n: &str, base: &str| {
            format!("<DataType><Name>{n}</Name><File><Location><Path>Garmin</Path>{}<FileExtension>img</FileExtension></Location><TransferDirection>InputOutput</TransferDirection></File></DataType>",
                if base.is_empty() { String::new() } else { format!("<BaseName>{base}</BaseName>") })
        };
        let uf = |pn: &str, v: (u32, u32), f: &str| {
            format!("<UpdateFile><PartNumber>{pn}</PartNumber><Version><Major>{}</Major><Minor>{:02}</Minor></Version><Path>Garmin</Path><FileName>{f}</FileName></UpdateFile>", v.0, v.1)
        };
        let types = [("PreProgrammedMaps", "gmapprom"), ("PreProgrammedMaps1", "gmapprom1"), ("PreProgrammedMaps2", "gmapski"), ("NMaps", ""),
            ("TopoActiveDEM", "gmapdem"), ("PreProgrammedRDA", "gmaprda"), ("BaseMaps", "gmapbmap")];
        let files = [("006-F0057-01", (7, 0), "gmapbmap.img"), ("006-D6184-16", (25, 10), "gmapprom.img"), ("006-D6185-07", (0, 0), "gmapprom1.img"),
            ("006-D4713-09", (23, 10), "gmapdem.img"), ("006-D7726-02", (0, 0), "gmaprda.img"), ("006-D7672-13", (26, 10), "gmapski.img"),
            ("006-D6185-16", (25, 10), "D6185160A.img"), ("006-D9486-05", (25, 10), "D9486050A.img")];
        let raw = format!(
            r#"<Device xmlns="http://www.garmin.com/xmlschemas/GarminDevice/v2"><Model><PartNumber>006-B3290-00</PartNumber><SoftwareVersion>2802</SoftwareVersion></Model><Id>1</Id><MassStorageMode>{}{}</MassStorageMode><Extensions><DeviceExtension><Ifix>2</Ifix></DeviceExtension></Extensions></Device>"#,
            types.iter().map(|(n, b)| dt(n, b)).collect::<String>(),
            files.iter().map(|(p, v, f)| uf(p, *v, f)).collect::<String>()
        );
        DeviceXml::parse(&raw).unwrap()
    }

    fn content(pn: &str, kind: &str, url: &str, size: u64) -> Value {
        json!({ "PartNumber": pn, "ContentType": kind, "Urls": [{ "Type": 4, "Url": "https://d/p.png", "Size": null }, { "Type": 1, "Url": url, "Md5": "AB", "Size": size, "IsRelative": true }] })
    }

    fn map(update: Value, details: Value) -> LegacyMap {
        LegacyMap { update: serde_json::from_value(update).unwrap(), details: serde_json::from_value(details).unwrap() }
    }

    #[test]
    fn ski_map_takes_the_place_of_the_old_one() {
        let x = xml();
        assert_eq!(x.first_fix, Some(2));
        let mut c = content("006-D7672-14", "PreProgrammedMaps", "rmu/ski/D7672140A.img", 43632640);
        c["IsRecommended"] = json!(true);
        c["PartNumberToReplace"] = json!("006-D7672-13");
        let m = map(
            json!({ "PartNumber": "REC-SKM-15", "UpdateType": 3, "MajorVersion": 2026, "MinorVersion": 20, "DisplayName": "Garmin Ski Map", "EulaUrl": "" }),
            json!({ "FilesToRemove": [{ "Identifier": "D8552000A.img", "IsFileName": true, "SizeInBytes": -1 }], "AvailableContents": [c],
                "DownloadHosts": { "ForegroundPrimaryHost": "https://omtmapupdate.garmin.com", "FailoverHosts": ["http://omtmapupdate.garmin.com"] } }),
        );
        let p = m.plan(&x).unwrap();
        assert_eq!(p.map.path, "Garmin/gmapski.img");
        assert_eq!(p.map.remote.urls[0], "https://omtmapupdate.garmin.com/rmu/ski/D7672140A.img");
        assert!(p.additions.is_empty());
        assert_eq!(p.remove, ["Garmin/gmapski.img"]);
        assert_eq!(p.remove_names, ["D8552000A.img"]);
        assert_eq!(p.part_numbers, ["006-D7672-14"]);
        assert_eq!(p.marker_dir, "Garmin");
        assert!(m.update_info().get("eulaUrl").is_none());
    }

    #[test]
    fn topoactive_europe_with_its_regions_and_additions() {
        let x = xml();
        let mut c = content("FC6-D9486-08", "PreProgrammedMaps", "rmu/eu/D9486080A.img", 3457482752);
        c["IsRecommended"] = json!(true);
        c["PartNumberToReplace"] = json!("006-D6184-16");
        c["AdditionalContent"] = json!([content("006-D4713-11", "TopoActiveDEM", "a/D4713110A.img", 1), content("006-DB981-01", "PreProgrammedRDA", "a/DB981010A.img", 2),
            content("006-F0057-01", "BaseMaps", "s/F0057010J.img", 3)]);
        let mut east = content("006-D6184-19", "PreProgrammedMaps", "i/D6184190A.img", 4);
        east["AdditionalContent"] = json!([content("006-D7726-10", "PreProgrammedRDA", "a/D7726100A.img", 5)]);
        let mut west = content("006-D6185-19", "PreProgrammedMaps", "i/D6185190A.img", 6);
        west["AdditionalContent"] = json!([content("006-DB980-01", "PreProgrammedRDA", "a/DB980010A.img", 7)]);
        east["DisplayName"] = json!("TopoActive Eastern Europe");
        west["DisplayName"] = json!("TopoActive Western Europe");
        c["DisplayName"] = json!("TopoActive Central Europe");
        c["ExtraContents"] = json!([east, west]);
        c["SmallerContentOptions"] = json!([content("006-D6184-19", "PreProgrammedMaps", "i/D6184190A.img", 4)]);
        let remove: Vec<Value> = ["006-D4713-09", "006-D7726-02", "006-D6185-07", "006-D9486-05", "006-D6185-16"]
            .iter()
            .map(|p| json!({ "Identifier": p, "IsFileName": false }))
            .collect();
        let m = map(
            json!({ "PartNumber": "REC-RTEU-15", "UpdateType": 5, "MajorVersion": 2026, "MinorVersion": 11, "DisplayName": "TopoActive Europe",
                "EulaUrl": "https://download.garmin.com/rmu_eulas/osm_english.txt" }),
            json!({ "FilesToRemove": remove, "AvailableContents": [c], "DownloadHosts": { "ForegroundPrimaryHost": "https://h/" } }),
        );
        let p = m.plan(&x).unwrap();
        assert_eq!(p.map.path, "Garmin/gmapprom.img");
        let adds: Vec<(&str, &str)> = p.additions.iter().map(|a| (a.part_number.as_str(), a.path.as_str())).collect();
        assert_eq!(adds, [
            ("006-D4713-11", "Garmin/gmapdem.img"),
            ("006-DB981-01", "Garmin/gmaprda.img"),
            ("006-F0057-01", "Garmin/gmapbmap.img"),
            ("006-D7726-10", "Garmin/gmaprda1.img"),
            ("006-D6184-19", "Garmin/D6184190A.img"),
            ("006-DB980-01", "Garmin/gmaprda2.img"),
            ("006-D6185-19", "Garmin/D6185190A.img"),
        ]);
        assert_eq!(p.part_numbers.last().unwrap(), "FC6-D9486-08");
        assert_eq!(p.part_numbers[0], "006-D4713-11");
        for f in ["Garmin/gmapdem.img", "Garmin/gmaprda.img", "Garmin/gmapprom1.img", "Garmin/D9486050A.img", "Garmin/D6185160A.img", "Garmin/gmapprom.img", "Garmin/gmapbmap.img"] {
            assert!(p.remove.iter().any(|r| r == f), "{f} not removed");
        }
        assert!(!p.remove.iter().any(|r| r.contains("gmapski")));
        assert_eq!(m.size(&x), 3457482752 + 1 + 2 + 3 + 4 + 5 + 6 + 7);
        assert_eq!(m.regions(), ["TopoActive Central Europe", "TopoActive Eastern Europe", "TopoActive Western Europe"]);
        let u = m.update_info();
        assert_eq!(u["updateType"], 0);
        assert_eq!(u["eulaUrl"], "https://download.garmin.com/rmu_eulas/osm_english.txt");
    }

    #[test]
    fn details_without_contents_or_hosts() {
        let d: Details = serde_json::from_value(json!({ "FilesToRemove": null, "AvailableContents": null, "ComputerInstallUrl": "https://h/m.xml", "DownloadHosts": null })).unwrap();
        assert!(d.available_contents.is_empty() && d.download_hosts.foreground_primary_host.is_empty());
    }

    #[test]
    fn unreadable_map_updates_are_an_error() {
        assert!(offered(&json!({ "MapUpdates": null })).unwrap().is_empty());
        assert_eq!(offered(&json!({ "MapUpdates": [{ "PartNumber": "REC-A-1", "UpdateType": 5 }] })).unwrap().len(), 1);
        assert!(offered(&json!({ "MapUpdates": [{ "PartNumber": "REC-A-1", "UpdateType": 5 }, { "PartNumber": "REC-B-1", "MajorVersion": "x" }] })).is_err());
    }

    #[test]
    fn the_xml_goes_along_when_asked_for() {
        let x = xml();
        assert!(preloaded_request(&x, "en-GB", false).unwrap().get("deviceXml").is_none());
        assert_eq!(preloaded_request(&x, "en-GB", true).unwrap()["deviceXml"], x.raw.as_str());
    }

    #[test]
    fn parts_without_a_file_name_delete_nothing() {
        let raw = xml().raw.replace("<FileName>gmaprda.img</FileName>", "").replace("<FileName>gmapdem.img</FileName>", "");
        let x = DeviceXml::parse(&raw).unwrap();
        let mut c = content("006-D7672-14", "PreProgrammedMaps", "rmu/a.img", 1);
        c["AdditionalContent"] = json!([content("006-D4713-09", "TopoActiveDEM", "a/b.img", 1)]);
        let m = map(json!({ "PartNumber": "REC-A-1" }), json!({ "FilesToRemove": [{ "Identifier": "006-D7726-02", "IsFileName": false }], "AvailableContents": [c] }));
        assert_eq!(m.plan(&x).unwrap().remove, ["Garmin/a.img", "Garmin/gmapdem.img"]);
    }

    #[test]
    fn the_recommended_content_may_be_a_smaller_region() {
        let mut big = content("006-BIG", "PreProgrammedMaps", "a/big.img", 9);
        let mut small = content("006-SMALL", "PreProgrammedMaps", "a/small.img", 1);
        small["IsRecommended"] = json!(true);
        big["SmallerContentOptions"] = json!([small]);
        let m = map(json!({}), json!({ "AvailableContents": [big] }));
        assert_eq!(m.main().unwrap().part_number, "006-SMALL");
    }

    #[test]
    fn contents_without_a_file_are_not_chosen() {
        let none = json!({ "PartNumber": "006-NONE", "IsRecommended": true, "Urls": [{ "Type": 4, "Url": "https://d/p.png" }] });
        let m = map(json!({}), json!({ "AvailableContents": [none, content("006-FILE", "PreProgrammedMaps", "a/f.img", 1)] }));
        assert_eq!(m.main().unwrap().part_number, "006-FILE");
        let m = map(json!({}), json!({ "AvailableContents": [none] }));
        assert!(m.main().is_none());
    }

    #[test]
    fn an_addition_with_only_a_manifest_stops_the_install() {
        let mut c = content("006-M", "PreProgrammedMaps", "a/m.img", 1);
        c["AdditionalContent"] = json!([{ "PartNumber": "006-DEM", "ContentType": "TopoActiveDEM", "Urls": [{ "Type": 2, "Url": "https://d/m.xml", "Size": 5 }] }]);
        let e = map(json!({ "DisplayName": "Map" }), json!({ "AvailableContents": [c] })).plan(&xml()).unwrap_err();
        assert!(e.to_string().contains("006-DEM"), "{e}");
        // One without any file is left out, as Express does.
        c["AdditionalContent"] = json!([{ "PartNumber": "006-DEM", "ContentType": "TopoActiveDEM", "Urls": null }]);
        assert!(map(json!({}), json!({ "AvailableContents": [c] })).plan(&xml()).unwrap().additions.is_empty());
    }

    #[test]
    fn a_reinstall_is_of_a_map_on_the_watch() {
        let new = |pn: &str| {
            let u = serde_json::from_value(json!({ "PartNumber": "REC-A-1", "IsReinstall": true })).unwrap();
            let d = serde_json::from_value(json!({ "AvailableContents": [content(pn, "PreProgrammedMaps", "a/m.img", 1)] })).unwrap();
            LegacyMap::new(u, d, &xml()).update.is_reinstall
        };
        assert!(new("006-D7672-13"));
        assert!(!new("006-D7672-99"));
    }

    #[test]
    fn updates_to_buy_are_not_offered() {
        let u = offered(&json!({ "MapUpdates": [{ "PartNumber": "REC-A-1", "UpdateType": 4 }, { "PartNumber": "REC-B-1", "UpdateType": 1 }] })).unwrap();
        assert_eq!(u.iter().map(|u| u.part_number.as_str()).collect::<Vec<_>>(), ["REC-B-1"]);
    }

    #[test]
    fn unlocks_belong_to_their_parts() {
        let r = json!({ "PrimaryUnlock": "ABC", "PrimaryGma": "AQI=", "FileUnlocks": [{ "PartNumber": "006-D4713-11", "Unlock": "", "Gma": "Aw==" }, { "PartNumber": "x", "Unlock": "", "Gma": null }] });
        let u = unlocks(&r, "FC6-D9486-08").unwrap();
        assert_eq!(u.files, [("FC6-D9486-08".to_string(), "ABC".to_string(), vec![1, 2]), ("006-D4713-11".to_string(), String::new(), vec![3])]);
        assert!(unlocks(&json!({ "PrimaryUnlock": "", "FileUnlocks": [{ "PartNumber": "y", "Unlock": "Z" }] }), "m").unwrap().files.is_empty());
    }
}

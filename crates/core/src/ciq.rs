//! Connect IQ apps (watch faces, apps, data fields, widgets) found in folders
//! on the PC, and which of them fit a given watch.
//!
//! A .prg is one build for one device and carries no device id, so a lone
//! .prg is matched through the Connect IQ SDK's device files when they are on
//! the PC (exact, by part number), else through the device id in its file
//! name, which is how the SDK names its builds (probable). An .iq package is
//! a 7-Zip archive whose manifest.xml lists every build by part number, so it
//! matches exactly.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Built for this watch's part number.
    Exact,
    /// The file name carries a device id that matches the watch's name.
    Probable,
    /// Built for another device.
    Other,
    /// Nothing says which device it is for.
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Found {
    pub path: PathBuf,
    pub file_name: String,
    /// The name the app gets on the watch (GARMIN/Apps/<name>.prg).
    pub name: String,
    pub kind: &'static str,
    /// watchface, watch-app, datafield, widget ... from an .iq manifest.
    pub app_type: Option<String>,
    pub fit: Fit,
    /// What the file was built for, as shown to the user.
    pub built_for: String,
    pub size: u64,
    pub modified: Option<u64>,
}

/// The watch as the matching needs it.
pub struct Watch<'a> {
    pub part_number: &'a str,
    /// GarminDevice.xml's description, e.g. "fenix 9 Pro - inReach, Solar, 47mm".
    pub description: &'a str,
}

/// Lower case letters and digits only, without "inreach" (the SDK's device ids
/// leave it out): "fenix 9 Pro - inReach, Solar, 47mm" -> "fenix9prosolar47mm".
pub fn normalise(s: &str) -> String {
    s.to_lowercase().replace("inreach", "").chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// Device ids of the Connect IQ SDK's device files that list this part number.
/// The SDK Manager keeps them in %APPDATA%\Garmin\ConnectIQ\Devices on Windows.
pub fn sdk_device_ids(part_number: &str) -> Vec<String> {
    let mut out = Vec::new();
    for base in sdk_dirs() {
        let Ok(rd) = std::fs::read_dir(base.join("Devices")) else { continue };
        for e in rd.flatten() {
            let Ok(raw) = std::fs::read(e.path().join("compiler.json")) else { continue };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) else { continue };
            let parts = v["partNumbers"].as_array().cloned().unwrap_or_default();
            if parts.iter().any(|p| p["number"].as_str() == Some(part_number)) {
                if let Some(id) = v["deviceId"].as_str() {
                    out.push(id.to_string());
                }
            }
        }
    }
    out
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

fn prg_fit(stem: &str, watch: &Watch, sdk_ids: &[String]) -> (Fit, String) {
    let Some(dev) = name_device_id(stem) else { return (Fit::Unknown, "no device in its name".into()) };
    let dev_l = dev.to_lowercase();
    if sdk_ids.iter().any(|i| i.eq_ignore_ascii_case(&dev_l)) {
        return (Fit::Exact, dev.into());
    }
    if !sdk_ids.is_empty() {
        return (Fit::Other, dev.into());
    }
    // A device id is a prefix of the watch's normalised name, e.g. fenix6pro
    // for "fenix 6 Pro Solar", and the longest such id is the model.
    if normalise(watch.description).starts_with(&dev_l) {
        (Fit::Probable, dev.into())
    } else {
        (Fit::Other, dev.into())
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
    #[serde(rename = "@id")]
    id: Option<String>,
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

fn found(path: &Path, watch: &Watch, sdk_ids: &[String]) -> Option<Found> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let meta = std::fs::metadata(path).ok()?;
    let file_name = path.file_name()?.to_string_lossy().to_string();
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
    match ext.as_str() {
        "prg" => {
            let (fit, built_for) = prg_fit(&stem, watch, sdk_ids);
            let name = name_device_id(&stem).map(|d| stem[..stem.len() - d.len() - 1].to_string()).unwrap_or(stem.clone());
            Some(Found { path: path.into(), file_name, name, kind: "prg", app_type: None, fit, built_for, size: meta.len(), modified })
        }
        "iq" => {
            let (fit, built_for, app_type) = match read_iq_manifest(path) {
                Ok(m) => {
                    let products = m.application.products.map(|p| p.product).unwrap_or_default();
                    let n = products.len();
                    let has = products.iter().any(|p| p.part_number.as_deref() == Some(watch.part_number));
                    let _ = (&m.application.id, products.iter().map(|p| p.id.clone()).count());
                    if has {
                        (Fit::Exact, if n == 1 { "this watch".to_string() } else { format!("this watch, in a package for {n} devices") }, m.application.app_type)
                    } else {
                        (Fit::Other, if n == 1 { "another device".to_string() } else { format!("{n} other devices") }, m.application.app_type)
                    }
                }
                Err(e) => (Fit::Unknown, format!("unreadable: {e:#}"), None),
            };
            Some(Found { path: path.into(), file_name, name: stem, kind: "iq", app_type, fit, built_for, size: meta.len(), modified })
        }
        _ => None,
    }
}

/// .prg and .iq files in the folders (and one level of sub-folders, as an SDK
/// project keeps its builds in bin/), best fit first.
pub fn scan(folders: &[PathBuf], watch: &Watch) -> Vec<Found> {
    let sdk_ids = sdk_device_ids(watch.part_number);
    let mut out = Vec::new();
    for f in folders {
        let mut dirs = vec![f.clone()];
        if let Ok(rd) = std::fs::read_dir(f) {
            dirs.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        }
        for d in dirs {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            out.extend(rd.flatten().filter_map(|e| found(&e.path(), watch, &sdk_ids)));
        }
    }
    let rank = |f: Fit| match f {
        Fit::Exact => 0,
        Fit::Probable => 1,
        Fit::Unknown => 2,
        Fit::Other => 3,
    };
    out.sort_by(|a, b| rank(a.fit).cmp(&rank(b.fit)).then(b.modified.cmp(&a.modified)));
    out
}

/// The bytes to put on the watch for a found app, and the name to give the file
/// in GARMIN/Apps.
pub fn payload(f: &Found, part_number: &str) -> Result<(String, Vec<u8>)> {
    let safe: String = f.name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    let data = match f.kind {
        "iq" => iq_build(&f.path, part_number)?.1,
        _ => std::fs::read(&f.path).with_context(|| f.path.display().to_string())?,
    };
    Ok((format!("{safe}.prg"), data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_normalise_to_sdk_ids() {
        assert_eq!(normalise("fenix 9 Pro - inReach, Solar, 47mm"), "fenix9prosolar47mm");
        assert_eq!(normalise("fēnix 6 Pro Solar"), "fnix6prosolar");
        assert_eq!(normalise("fenix 6 Pro Solar"), "fenix6prosolar");
    }

    #[test]
    fn prg_names_match_by_device_id() {
        let w9 = Watch { part_number: "006-B4955-00", description: "fenix 9 Pro - inReach, Solar, 47mm" };
        let w6 = Watch { part_number: "006-B3290-00", description: "fenix 6 Pro Solar" };
        assert_eq!(prg_fit("ClassicAnalog-fenix9prosolar47mm", &w9, &[]).0, Fit::Probable);
        assert_eq!(prg_fit("ClassicAnalog-fenix9prosolar47mm", &w6, &[]).0, Fit::Other);
        assert_eq!(prg_fit("OldField-fenix6pro", &w6, &[]).0, Fit::Probable);
        assert_eq!(prg_fit("Plain", &w9, &[]).0, Fit::Unknown);
        let sdk = vec!["fenix9prosolar47mm".to_string()];
        assert_eq!(prg_fit("ClassicAnalog-fenix9prosolar47mm", &w9, &sdk).0, Fit::Exact);
        assert_eq!(prg_fit("X-fenix7", &w9, &sdk).0, Fit::Other);
    }
}

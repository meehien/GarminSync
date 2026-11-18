//! Garmin's software update service, as Garmin Express uses it.
//!
//! One POST with the device's GarminDevice.xml returns every part the
//! service has for that device (e.g. system software, voice packs or fonts).
//! Each part comes with its version, target path, download URL and MD5. No
//! account is needed.

use std::io::{Read, Write};

use anyhow::{Context, Result, bail};
use md5::{Digest, Md5};
use prost::Message;

use crate::device_xml::{DeviceXml, Version};

pub const ENDPOINT: &str =
    "https://omt.garmin.com/Rce/ProtobufApi/SoftwareUpdateService/GetAllUnitSoftwareUpdates";

/// Express sends its own version; the service has answered for every version
/// tried so far (6.19 in older clients, 7.29 here).
const CLIENT_VERSION: &str = "7.29.1.0";

#[derive(Clone, PartialEq, Message)]
pub struct Request {
    #[prost(message, optional, tag = "1")]
    pub client: Option<ClientData>,
    #[prost(string, tag = "2")]
    pub device_xml: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct ClientData {
    #[prost(string, tag = "1")]
    pub client: String,
    #[prost(string, tag = "2")]
    pub language: String,
    #[prost(string, tag = "3")]
    pub platform: String,
    #[prost(string, tag = "4")]
    pub platform_version: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Reply {
    #[prost(message, repeated, tag = "1")]
    pub updates: Vec<UpdateInfo>,
    #[prost(string, tag = "2")]
    pub source: String,
}

/// Field meanings from the replies seen; 5, 10, 12, 13 and 15 are kept but
/// not understood yet.
#[derive(Clone, PartialEq, Message)]
pub struct UpdateInfo {
    #[prost(string, repeated, tag = "1")]
    pub changelog: Vec<String>,
    #[prost(string, tag = "2")]
    pub description: String,
    #[prost(string, tag = "3")]
    pub license_url: String,
    /// Target on the device, `\` separated, e.g. `Garmin/RemoteSW\gup3651.gcd`.
    #[prost(string, tag = "4")]
    pub update_file: String,
    #[prost(int64, tag = "5")]
    pub unknown5: i64,
    #[prost(message, repeated, tag = "6")]
    pub files: Vec<FileInfo>,
    #[prost(string, tag = "8")]
    pub part_number: String,
    #[prost(string, tag = "9")]
    pub version: String,
    #[prost(int64, tag = "10")]
    pub unknown10: i64,
    #[prost(string, tag = "11")]
    pub language: String,
    #[prost(int64, tag = "12")]
    pub unknown12: i64,
    #[prost(int64, tag = "13")]
    pub unknown13: i64,
    /// "Firmware", "UpdateMetadata", "Etyp" (map unlock files).
    #[prost(string, tag = "14")]
    pub file_type: String,
    #[prost(string, tag = "15")]
    pub unknown15: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct FileInfo {
    #[prost(int64, tag = "1")]
    pub unknown1: i64,
    #[prost(string, tag = "2")]
    pub url: String,
    #[prost(string, tag = "3")]
    pub md5: String,
    #[prost(int64, tag = "4")]
    pub size: i64,
}

impl UpdateInfo {
    /// Folder and file name on the device, "/" separated.
    pub fn target(&self) -> (String, String) {
        let t = self.update_file.replace('\\', "/");
        match t.rsplit_once('/') {
            Some((d, f)) => (d.to_string(), f.to_string()),
            None => (String::new(), t),
        }
    }
}

pub fn encode_request(dev: &DeviceXml, language: &str) -> Vec<u8> {
    Request {
        client: Some(ClientData {
            client: "express".into(),
            language: language.into(),
            platform: "Windows".into(),
            platform_version: "10.0".into(),
        }),
        device_xml: dev.raw.clone(),
    }
    .encode_to_vec()
}

pub fn query(dev: &DeviceXml, language: &str) -> Result<Reply> {
    let body = encode_request(dev, language);
    let mut resp = ureq::post(ENDPOINT)
        .header("User-Agent", &format!("Garmin Express Win - {CLIENT_VERSION}"))
        .header("Garmin-Client-Name", "Express")
        .header("X-garmin-client-id", "EXPRESS")
        .header("Content-Type", "application/octet-stream")
        .send(&body[..])
        .context("update service")?;
    let bytes = resp.body_mut().read_to_vec()?;
    Reply::decode(&bytes[..]).context("update service reply")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The service has a newer version than the device.
    Update,
    /// The device lists no such part.
    NotInstalled,
    /// Same version, or the device has a newer one.
    Current,
}

#[derive(Debug, Clone)]
pub struct PlanItem {
    pub update: UpdateInfo,
    pub installed: Option<Version>,
    pub offered: Option<Version>,
    pub action: Action,
}

/// What the service offers, compared part by part with the device.
/// Metadata entries ("<part>-META") follow their part; map unlock files
/// (Etyp) belong to map updates and are left out here.
pub fn plan(dev: &DeviceXml, reply: &Reply) -> Vec<PlanItem> {
    let mut items: Vec<PlanItem> = reply
        .updates
        .iter()
        .filter(|u| u.file_type == "Firmware")
        .map(|u| {
            let installed = dev.part(&u.part_number).and_then(|p| p.version.clone());
            let offered = Version::parse(&u.version);
            let action = match (&installed, &offered) {
                (None, _) if dev.part(&u.part_number).is_none() => Action::NotInstalled,
                (Some(i), Some(o)) if o > i => Action::Update,
                _ => Action::Current,
            };
            PlanItem { update: u.clone(), installed, offered, action }
        })
        .collect();
    let metas: Vec<PlanItem> = reply
        .updates
        .iter()
        .filter(|u| u.file_type == "UpdateMetadata")
        .filter_map(|u| {
            let base = u.part_number.strip_suffix("-META")?;
            let owner = items.iter().find(|i| i.update.part_number == base)?;
            Some(PlanItem { update: u.clone(), installed: None, offered: Version::parse(&u.version), action: owner.action })
        })
        .collect();
    items.extend(metas);
    items
}

/// Downloads one file to `w`, checking size and MD5.
pub fn download(file: &FileInfo, w: &mut dyn Write, progress: &mut dyn FnMut(u64, u64)) -> Result<()> {
    let mut resp = ureq::get(&file.url).call().with_context(|| file.url.clone())?;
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
        progress(total, file.size as u64);
    }
    if total != file.size as u64 {
        bail!("{}: got {total} bytes, expected {}", file.url, file.size);
    }
    let got = hex::encode(h.finalize());
    if !got.eq_ignore_ascii_case(&file.md5) {
        bail!("{}: MD5 {got}, expected {}", file.url, file.md5);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upd(part: &str, ver: &str, kind: &str) -> UpdateInfo {
        UpdateInfo { part_number: part.into(), version: ver.into(), file_type: kind.into(),
            update_file: "Garmin/RemoteSW\\x.gcd".into(), ..Default::default() }
    }

    #[test]
    fn plans_by_part_version() {
        let dev = DeviceXml::parse(r#"<Device xmlns="http://www.garmin.com/xmlschemas/GarminDevice/v2">
            <Model><PartNumber>006-B9999-00</PartNumber></Model><MassStorageMode>
            <UpdateFile><PartNumber>006-A</PartNumber><Version><Major>6</Major><Minor>74</Minor></Version></UpdateFile>
            <UpdateFile><PartNumber>006-B</PartNumber><Version><Major>3</Major><Minor>2</Minor></Version></UpdateFile>
            </MassStorageMode></Device>"#).unwrap();
        let reply = Reply { source: "live".into(), updates: vec![
            upd("006-A", "6.80", "Firmware"),
            upd("006-A-META", "6.80", "UpdateMetadata"),
            upd("006-B", "3.01", "Firmware"),
            upd("006-C", "1.00", "Firmware"),
            upd("006-D", "2.70", "Etyp"),
        ]};
        let p = plan(&dev, &reply);
        let act = |n: &str| p.iter().find(|i| i.update.part_number == n).map(|i| i.action);
        assert_eq!(act("006-A"), Some(Action::Update));
        assert_eq!(act("006-A-META"), Some(Action::Update));
        assert_eq!(act("006-B"), Some(Action::Current)); // device 3.02 is newer than 3.01
        assert_eq!(act("006-C"), Some(Action::NotInstalled));
        assert_eq!(act("006-D"), None);
        assert_eq!(p[0].update.target(), ("Garmin/RemoteSW".into(), "x.gcd".into()));
    }

    #[test]
    fn request_round_trips() {
        let dev = DeviceXml::parse(r#"<Device xmlns="http://www.garmin.com/xmlschemas/GarminDevice/v2"><Model><PartNumber>006-B1-00</PartNumber></Model></Device>"#).unwrap();
        let r = Request::decode(&encode_request(&dev, "en_GB")[..]).unwrap();
        assert_eq!(r.client.unwrap().language, "en_GB");
        assert!(r.device_xml.contains("006-B1-00"));
    }
}

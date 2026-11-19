//! GarminDevice.xml is the watch's own description of itself, kept in GARMIN/
//! on the device. The update service takes it as the request. Its UpdateFile
//! entries give the installed version of every part that can be updated.

use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
}

impl Version {
    /// "6.74", "43.00", "2.3" (read as 2.30, as Garmin prints minor as two digits).
    pub fn parse(s: &str) -> Option<Version> {
        let (a, b) = s.trim().split_once('.').unwrap_or((s.trim(), "0"));
        let minor = if b.len() == 1 { b.parse::<u32>().ok()? * 10 } else { b.parse().ok()? };
        Some(Version { major: a.parse().ok()?, minor })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}.{:02}", self.major, self.minor)
    }
}

#[derive(Debug, Clone)]
pub struct Part {
    pub part_number: String,
    pub version: Option<Version>,
    /// Folder on the device, "/" separated, as the XML gives it (e.g. Garmin/RemoteSW).
    pub path: String,
    pub file_name: String,
}

/// Where the watch takes or gives one kind of file (a DataType of the XML).
#[derive(Debug, Clone)]
pub struct DataType {
    pub name: String,
    /// "/" separated, as the XML gives it (e.g. GARMIN/APPS).
    pub path: String,
    pub base_name: String,
    pub extension: String,
    /// InputToUnit, OutputFromUnit or InputOutput.
    pub direction: String,
}

impl DataType {
    pub fn to_unit(&self) -> bool {
        self.direction == "InputToUnit" || self.direction == "InputOutput"
    }
}

#[derive(Debug, Clone)]
pub struct DeviceXml {
    pub part_number: String,
    pub software_version: String,
    pub description: String,
    pub unit_id: String,
    /// Ifix of the device extension (the legacy map service wants it).
    pub first_fix: Option<i64>,
    pub parts: Vec<Part>,
    pub data_types: Vec<DataType>,
    /// The document as read from the device: the update request sends it unchanged.
    pub raw: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XDevice {
    model: XModel,
    #[serde(default)]
    id: String,
    #[serde(default)]
    mass_storage_mode: Option<XMsm>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XModel {
    part_number: String,
    #[serde(default)]
    software_version: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XMsm {
    #[serde(default)]
    data_type: Vec<XDataType>,
    #[serde(default)]
    update_file: Vec<XUpdateFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XDataType {
    name: String,
    #[serde(default)]
    file: Vec<XFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XFile {
    #[serde(default)]
    location: Option<XLocation>,
    #[serde(default)]
    transfer_direction: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct XLocation {
    #[serde(default)]
    path: String,
    #[serde(default)]
    base_name: String,
    #[serde(default)]
    file_extension: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XUpdateFile {
    part_number: String,
    #[serde(default)]
    version: Option<XVersion>,
    #[serde(default)]
    path: String,
    #[serde(default)]
    file_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XVersion {
    major: String,
    minor: String,
}

impl DeviceXml {
    pub fn parse(raw: &str) -> Result<DeviceXml> {
        let d: XDevice = quick_xml::de::from_str(raw).context("GarminDevice.xml")?;
        let (types, files) = d.mass_storage_mode.map(|m| (m.data_type, m.update_file)).unwrap_or_default();
        let data_types = types
            .into_iter()
            .flat_map(|t| {
                t.file.into_iter().map(move |f| {
                    let l = f.location.unwrap_or_default();
                    DataType {
                        name: t.name.clone(),
                        path: l.path.replace('\\', "/"),
                        base_name: l.base_name,
                        extension: l.file_extension,
                        direction: f.transfer_direction,
                    }
                })
            })
            .collect();
        let parts = files
            .into_iter()
            .map(|u| Part {
                part_number: u.part_number,
                version: u.version.and_then(|v| {
                    Some(Version { major: v.major.trim().parse().ok()?, minor: v.minor.trim().parse().ok()? })
                }),
                path: u.path.replace('\\', "/"),
                file_name: u.file_name,
            })
            .collect();
        Ok(DeviceXml {
            part_number: d.model.part_number,
            software_version: d.model.software_version,
            description: d.model.description,
            unit_id: d.id,
            first_fix: raw.split_once("<Ifix>").and_then(|(_, r)| r.split_once("</Ifix>")).and_then(|(v, _)| v.trim().parse().ok()),
            parts,
            data_types,
            raw: raw.to_string(),
        })
    }

    /// Where files of this data type go on the watch.
    pub fn input(&self, name: &str) -> Option<&DataType> {
        self.data_types.iter().find(|t| t.name == name && t.to_unit())
    }

    pub fn part(&self, part_number: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.part_number.eq_ignore_ascii_case(part_number))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Device xmlns="http://www.garmin.com/xmlschemas/GarminDevice/v2">
  <Model><PartNumber>006-B9999-00</PartNumber><SoftwareVersion>674</SoftwareVersion><Description>test watch</Description></Model>
  <Id>1234567890</Id>
  <MassStorageMode>
    <DataType><Name>FIT_TYPE_4</Name></DataType>
    <DataType><Name>IQAppsConfiguration</Name><File><Location><Path>GARMIN/APPS</Path><BaseName>OUT</BaseName><FileExtension>BIN</FileExtension></Location><TransferDirection>OutputFromUnit</TransferDirection></File><File><Location><Path>GARMIN/APPS</Path><BaseName>IN</BaseName><FileExtension>BIN</FileExtension></Location><TransferDirection>InputToUnit</TransferDirection></File></DataType>
    <DataType><Name>IQWatchApps</Name><File><Location><Path>GARMIN\APPS\MEDIA</Path><FileExtension>PRG</FileExtension></Location><TransferDirection>InputOutput</TransferDirection></File></DataType>
    <UpdateFile><PartNumber>006-B9999-00</PartNumber><Version><Major>6</Major><Minor>74</Minor></Version><Path>Garmin</Path><FileName>GUPDATE.GCD</FileName></UpdateFile>
    <UpdateFile><PartNumber>006-D1111-02</PartNumber><Version><Major>1</Major><Minor>2</Minor></Version><Path>Garmin\RemoteSW</Path><FileName>x.zip</FileName></UpdateFile>
    <UpdateFile><PartNumber>006-DA389-00</PartNumber><Version><Major>0</Major><Minor>19</Minor></Version></UpdateFile>
  </MassStorageMode>
</Device>"#;

    #[test]
    fn parses_model_and_parts() {
        let d = DeviceXml::parse(XML).unwrap();
        assert_eq!(d.part_number, "006-B9999-00");
        assert_eq!(d.unit_id, "1234567890");
        assert_eq!(d.parts.len(), 3);
        assert_eq!(d.part("006-b9999-00").unwrap().version, Version::parse("6.74"));
        assert_eq!(d.parts[1].path, "Garmin/RemoteSW");
        assert_eq!(d.parts[1].version, Some(Version { major: 1, minor: 2 }));
        assert_eq!(d.parts[2].path, "");
        assert_eq!(d.input("IQAppsConfiguration").map(|t| t.base_name.as_str()), Some("IN"));
        assert_eq!(d.input("IQWatchApps").map(|t| (t.path.as_str(), t.extension.as_str())), Some(("GARMIN/APPS/MEDIA", "PRG")));
        assert!(d.input("FIT_TYPE_4").is_none());
    }

    #[test]
    fn versions_order_numerically() {
        assert!(Version::parse("6.74") < Version::parse("6.100"));
        assert!(Version::parse("3.01") < Version::parse("3.02"));
        assert!(Version::parse("43.00") > Version::parse("9.10"));
        assert_eq!(Version::parse("2.3").unwrap().to_string(), "2.30");
    }
}

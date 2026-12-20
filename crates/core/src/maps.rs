//! Maps on a watch: the .img files in GARMIN/. Their header names the map
//! (e.g. "TopoActive Europe, East 2026.11"): after an XOR with the first byte
//! there is the signature DSKIMG at 0x10 and the name in two parts, 20 bytes
//! at 0x49 and 31 bytes at 0x65. Maps that need an unlock (a .gma next to
//! them) can not be read over MTP, so for those the name stays unknown.
//! Maps listed in GarminDevice.xml, or with a .gma, are Garmin's and are
//! left alone; other .img files were added by the user and can be removed.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapFile {
    pub file_name: String,
    pub id: String,
    pub name: Option<String>,
    pub size: u64,
    pub part_number: Option<String>,
    pub version: Option<String>,
    /// Listed in GarminDevice.xml or unlocked by a .gma: installed by Garmin.
    pub garmin: bool,
    /// Has a .gma unlock file.
    pub locked: bool,
}

fn text(b: &[u8]) -> String {
    b.iter().map(|&c| if (32..127).contains(&c) { c as char } else { ' ' }).collect::<String>().trim_end().to_string()
}

/// The map name in an .img header (at least 0x84 bytes), or None if it is
/// not a Garmin image.
pub fn header_name(head: &[u8]) -> Option<String> {
    if head.len() < 0x84 {
        return None;
    }
    let k = head[0];
    let d: Vec<u8> = head.iter().map(|x| x ^ k).collect();
    if &d[0x10..0x16] != b"DSKIMG" {
        return None;
    }
    let mut name = text(&d[0x49..0x5d]);
    if name.len() == 20 {
        // The name runs on into the second part without a separator.
        name.push_str(&text(&d[0x65..0x84]));
    } else {
        let more = text(&d[0x65..0x84]);
        if !more.is_empty() {
            name = format!("{name}{more}");
        }
    }
    let name = name.trim().to_string();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(key: u8, first: &[u8], second: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 0x84];
        b[0x10..0x16].copy_from_slice(b"DSKIMG");
        b[0x49..0x49 + first.len()].copy_from_slice(first);
        b[0x65..0x65 + second.len()].copy_from_slice(second);
        b.iter().map(|x| x ^ key).collect()
    }

    #[test]
    fn joins_the_two_parts_of_the_name() {
        // As in GARMIN/D6184190A.img on a fenix 9 Pro (XOR key 0).
        let b = header(0, b"TopoActive Europe, E", b"ast 2026.11");
        assert_eq!(header_name(&b).as_deref(), Some("TopoActive Europe, East 2026.11"));
        let b = header(0x5a, b"Time Zone Map", b"");
        assert_eq!(header_name(&b).as_deref(), Some("Time Zone Map"));
        assert_eq!(header_name(b"short"), None);
        assert_eq!(header_name(&vec![0u8; 0x84]), None);
    }
}

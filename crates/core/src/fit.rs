//! Summary of a FIT activity file (sport, start, duration, distance, heart
//! rate), from its session message. Only what the activity list needs is
//! decoded; every other message is skipped by its definition.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// Seconds between the Unix epoch and Garmin's (1989-12-31 00:00 UTC).
pub const GARMIN_EPOCH: u64 = 631_065_600;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Summary {
    /// Unix time of the start.
    pub start: Option<u64>,
    pub sport: Option<String>,
    pub sub_sport: Option<u8>,
    /// Seconds.
    pub elapsed: Option<f64>,
    pub timer: Option<f64>,
    /// Metres.
    pub distance: Option<f64>,
    pub calories: Option<u32>,
    pub avg_hr: Option<u8>,
    pub max_hr: Option<u8>,
    /// file_id type: 4 is an activity.
    pub file_type: Option<u8>,
    /// file_id time_created as stored (seconds since 1989-12-31); Connect
    /// knows an activity of a device by this number.
    #[serde(default)]
    pub created: Option<u32>,
    /// file_id serial_number: the unit id of the watch that recorded it,
    /// which need not be the one the file is on now.
    #[serde(default)]
    pub recorded_by: Option<u32>,
}

pub fn sport_name(s: u8) -> String {
    let n = match s {
        0 => "Generic",
        1 => "Running",
        2 => "Cycling",
        3 => "Transition",
        4 => "Fitness equipment",
        5 => "Swimming",
        6 => "Basketball",
        7 => "Soccer",
        8 => "Tennis",
        9 => "American football",
        10 => "Training",
        11 => "Walking",
        12 => "Cross-country skiing",
        13 => "Alpine skiing",
        14 => "Snowboarding",
        15 => "Rowing",
        16 => "Mountaineering",
        17 => "Hiking",
        18 => "Multisport",
        19 => "Paddling",
        20 => "Flying",
        21 => "E-biking",
        22 => "Motorcycling",
        23 => "Boating",
        24 => "Driving",
        25 => "Golf",
        26 => "Hang gliding",
        27 => "Horseback riding",
        28 => "Hunting",
        29 => "Fishing",
        30 => "Inline skating",
        31 => "Rock climbing",
        32 => "Sailing",
        33 => "Ice skating",
        34 => "Sky diving",
        35 => "Snowshoeing",
        36 => "Snowmobiling",
        37 => "Stand up paddleboarding",
        38 => "Surfing",
        39 => "Wakeboarding",
        40 => "Water skiing",
        41 => "Kayaking",
        42 => "Rafting",
        43 => "Windsurfing",
        44 => "Kitesurfing",
        45 => "Tactical",
        46 => "Jumpmaster",
        47 => "Boxing",
        48 => "Floor climbing",
        53 => "Diving",
        64 => "Racket",
        _ => return format!("Sport {s}"),
    };
    n.to_string()
}

struct Def {
    big: bool,
    global: u16,
    /// (field number, size, base type)
    fields: Vec<(u8, u8, u8)>,
    dev_size: usize,
}

fn uint(b: &[u8], big: bool) -> u64 {
    let mut v = 0u64;
    if big {
        for &x in b {
            v = v << 8 | x as u64;
        }
    } else {
        for &x in b.iter().rev() {
            v = v << 8 | x as u64;
        }
    }
    v
}

/// The value of a field, or None for FIT's "invalid" (all bits set).
fn valid(b: &[u8], big: bool) -> Option<u64> {
    let v = uint(b, big);
    let all = if b.len() >= 8 { u64::MAX } else { (1u64 << (8 * b.len())) - 1 };
    (v != all).then_some(v)
}

pub fn summary(data: &[u8]) -> Result<Summary> {
    if data.len() < 12 || &data[8..12] != b".FIT" {
        bail!("not a FIT file");
    }
    let hlen = data[0] as usize;
    let dlen = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let end = (hlen + dlen).min(data.len());
    let mut defs: Vec<Option<Def>> = (0..16).map(|_| None).collect();
    let mut s = Summary::default();
    let mut i = hlen;
    while i < end {
        let h = data[i];
        i += 1;
        if h & 0x80 == 0 && h & 0x40 != 0 {
            // definition message
            let local = (h & 0x0f) as usize;
            if i + 5 > end {
                break;
            }
            let big = data[i + 1] == 1;
            let global = if big { u16::from_be_bytes([data[i + 2], data[i + 3]]) } else { u16::from_le_bytes([data[i + 2], data[i + 3]]) };
            let n = data[i + 4] as usize;
            i += 5;
            let mut fields = Vec::with_capacity(n);
            for _ in 0..n {
                if i + 3 > end {
                    break;
                }
                fields.push((data[i], data[i + 1], data[i + 2]));
                i += 3;
            }
            let mut dev_size = 0;
            if h & 0x20 != 0 && i < end {
                let nd = data[i] as usize;
                i += 1;
                for _ in 0..nd {
                    if i + 3 > end {
                        break;
                    }
                    dev_size += data[i + 1] as usize;
                    i += 3;
                }
            }
            defs[local] = Some(Def { big, global, fields, dev_size });
            continue;
        }
        let local = if h & 0x80 != 0 { ((h >> 5) & 0x03) as usize } else { (h & 0x0f) as usize };
        let Some(d) = &defs[local] else { bail!("data message without definition at {}", i - 1) };
        let mut off = i;
        for &(num, size, _base) in &d.fields {
            let size = size as usize;
            if off + size > end {
                break;
            }
            let b = &data[off..off + size];
            match (d.global, num) {
                (0, 0) => s.file_type = valid(b, d.big).map(|v| v as u8),
                // uint32z: 0 is invalid as well
                (0, 3) => s.recorded_by = valid(b, d.big).filter(|v| *v != 0).map(|v| v as u32),
                (0, 4) => s.created = valid(b, d.big).map(|v| v as u32),
                (18, 2) => s.start = valid(b, d.big).map(|v| v + GARMIN_EPOCH),
                (18, 5) => s.sport = valid(b, d.big).map(|v| sport_name(v as u8)),
                (18, 6) => s.sub_sport = valid(b, d.big).map(|v| v as u8),
                (18, 7) => s.elapsed = valid(b, d.big).map(|v| v as f64 / 1000.0),
                (18, 8) => s.timer = valid(b, d.big).map(|v| v as f64 / 1000.0),
                (18, 9) => s.distance = valid(b, d.big).map(|v| v as f64 / 100.0),
                (18, 11) => s.calories = valid(b, d.big).map(|v| v as u32),
                (18, 16) => s.avg_hr = valid(b, d.big).map(|v| v as u8),
                (18, 17) => s.max_hr = valid(b, d.big).map(|v| v as u8),
                _ => {}
            }
            off += size;
        }
        i += d.fields.iter().map(|f| f.1 as usize).sum::<usize>() + d.dev_size;
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with file_id (activity) and one session, little endian.
    fn sample() -> Vec<u8> {
        let mut r = Vec::new();
        // definition, local 0, global 0 (file_id): type, serial_number, time_created
        r.extend([0x40, 0, 0, 0, 0, 3, 0, 1, 0, 3, 4, 0x8c, 4, 4, 0x86]);
        r.extend([0x00, 4]);
        r.extend(3_300_000_001u32.to_le_bytes());
        r.extend(1_163_931_170u32.to_le_bytes());
        // definition, local 1, global 18 (session): start_time, sport, elapsed, distance, avg_hr
        r.extend([0x41, 0, 0, 18, 0, 5, 2, 4, 0x86, 5, 1, 0, 7, 4, 0x86, 9, 4, 0x86, 16, 1, 2]);
        r.push(0x01);
        r.extend(1_163_931_173u32.to_le_bytes());
        r.push(1);
        r.extend(3_600_500u32.to_le_bytes());
        r.extend(1_000_000u32.to_le_bytes());
        r.push(150);
        let mut f = vec![12, 0x10, 0, 0];
        f.extend((r.len() as u32).to_le_bytes());
        f.extend(b".FIT");
        f.extend(r);
        f.extend([0, 0]);
        f
    }

    #[test]
    fn reads_session() {
        let s = summary(&sample()).unwrap();
        assert_eq!(s.file_type, Some(4));
        assert_eq!((s.recorded_by, s.created), (Some(3_300_000_001), Some(1_163_931_170)));
        assert_eq!(s.start, Some(1_163_931_173 + GARMIN_EPOCH));
        assert_eq!(s.sport.as_deref(), Some("Running"));
        assert_eq!(s.elapsed, Some(3600.5));
        assert_eq!(s.distance, Some(10_000.0));
        assert_eq!(s.avg_hr, Some(150));
        assert_eq!(s.max_hr, None);
    }

    #[test]
    fn rejects_other_files() {
        assert!(summary(b"not a fit file at all").is_err());
    }
}

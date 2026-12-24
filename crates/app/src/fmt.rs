//! Sizes, dates and durations as the window writes them, and the coverage
//! pictures of maps as Slint images.

use chrono::{Datelike, Local, TimeZone};

/// 1.5 GB, 24.3 MB, 18 kB (at least 1 kB); empty without a size.
pub fn fmt_size(b: Option<u64>) -> String {
    let Some(b) = b else { return String::new() };
    let b = b as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{} kB", (b / 1e3).round().max(1.0))
    }
}

fn local(s: i64) -> chrono::DateTime<Local> {
    Local.timestamp_opt(s, 0).single().unwrap_or_else(Local::now)
}

/// The day, with the year only when it is not this one: 17 Nov, 19 Jul 2024.
pub fn fmt_day(s: i64) -> String {
    let d = local(s);
    if d.year() == Local::now().year() { d.format("%-d %b").to_string() } else { d.format("%-d %b %Y").to_string() }
}

pub fn fmt_time(s: i64) -> String {
    local(s).format("%H:%M").to_string()
}

/// 2:30 h, 45 min; empty without a duration.
pub fn fmt_dur(s: Option<f64>) -> String {
    let Some(s) = s else { return String::new() };
    if s >= 3600.0 {
        format!("{}:{:02} h", (s / 3600.0).floor(), ((s % 3600.0) / 60.0).floor())
    } else {
        format!("{} min", (s / 60.0).round())
    }
}

/// 8.42 km, 14.3 km from 10 km; empty for none or 0.
pub fn fmt_km(m: Option<f64>) -> String {
    match m {
        None => String::new(),
        Some(m) if m == 0.0 => String::new(),
        Some(m) if m >= 10000.0 => format!("{:.1} km", m / 1000.0),
        Some(m) => format!("{:.2} km", m / 1000.0),
    }
}

pub fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// An image of the map service (png, jpeg, or svg+xml in the checks).
pub fn image(bytes: &[u8], kind: &str) -> Result<slint::Image, String> {
    if kind.starts_with("svg") {
        return slint::Image::load_from_svg_data(bytes).map_err(|_| "not an SVG image".to_string());
    }
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?.to_rgba8();
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(img.as_raw(), img.width(), img.height());
    Ok(slint::Image::from_rgba8(buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_as_the_page_writes_them() {
        assert_eq!(fmt_size(None), "");
        assert_eq!(fmt_size(Some(124_190_000)), "124.2 MB");
        assert_eq!(fmt_size(Some(27_119_222_784)), "27.1 GB");
        assert_eq!(fmt_size(Some(182_000)), "182 kB");
        assert_eq!(fmt_size(Some(12)), "1 kB");
    }

    #[test]
    fn durations_and_distances() {
        assert_eq!(fmt_dur(Some(2950.0)), "49 min");
        assert_eq!(fmt_dur(Some(10900.0)), "3:01 h");
        assert_eq!(fmt_km(Some(8420.0)), "8.42 km");
        assert_eq!(fmt_km(Some(14310.0)), "14.3 km");
        assert_eq!(fmt_km(Some(0.0)), "");
    }

    /// A new number needs its entry in CHANGELOG.md, and the other way round.
    #[test]
    fn the_changelog_starts_with_this_version() {
        let log = include_str!("../../../CHANGELOG.md");
        let first = log.lines().find_map(|l| l.strip_prefix("## ")).unwrap();
        assert_eq!(first.split(' ').next(), Some(env!("CARGO_PKG_VERSION")));
    }
}

//! Which parts of a watch count as Garmin system data, for dumps that leave
//! out what the user put on it or recorded with it.

/// Folders below GARMIN that hold the watch's own software, configuration and
/// diagnostics, as opposed to what the user put on it or recorded with it.
const SYSTEM_DIRS: &[&str] = &[
    "RemoteSW", "inReach", "WIFI", "Device", "Settings", "Debug", "UpdateManager", "UpdateMetadata",
    "EXPRESS", "http", "SQL", "Apps", "TLG", "EDM", "Data", "ExtData", "Text", "ASR", "KBD", "NewFiles",
];

/// Inside system folders: personal data and bulky media that are not software.
const SKIP_DIRS: &[&str] = &["Debug/MetricsBackup"];
const SKIP_EXT: &[&str] = &["mp3", "wav", "m4a", "aac", "ogg", "opus", "mp4", "zvp", "img", "sid", "gma"];
/// Content packs installed like firmware but holding only audio: translated
/// voice recordings and meditation themes.
const SKIP_PREFIX: &[&str] = &["006-DA208-", "006-D9033-"];

/// Whether `path` (below the storage, e.g. "GARMIN/RemoteSW/x.gcd") belongs to
/// a system-only dump. Unknown folders are left out; the caller logs them.
pub fn system_only(path: &str, is_folder: bool) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    if !parts[0].eq_ignore_ascii_case("GARMIN") {
        return false;
    }
    if parts.len() == 1 {
        return true;
    }
    let name = parts[parts.len() - 1];
    if !is_folder {
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
        if SKIP_EXT.contains(&ext.as_str()) || SKIP_PREFIX.iter().any(|p| name.to_ascii_uppercase().starts_with(p)) {
            return false;
        }
        if parts.len() == 2 {
            return true; // files directly in GARMIN: GarminDevice.xml, update packages
        }
    }
    let below = parts[1..].join("/");
    if SKIP_DIRS.iter().any(|d| below.to_ascii_lowercase().starts_with(&d.to_ascii_lowercase())) {
        return false;
    }
    SYSTEM_DIRS.iter().any(|d| d.eq_ignore_ascii_case(parts[1]))
}

#[cfg(test)]
mod tests {
    use super::system_only;

    #[test]
    fn keeps_system_parts() {
        for p in ["GARMIN", "GARMIN/GarminDevice.xml", "GARMIN/GUPDATE.GCD", "GARMIN/RemoteSW/gup3651.gcd",
                  "GARMIN/RemoteSW/006B504000.zip", "GARMIN/inReach/x.cfg", "GARMIN/Debug/err.txt", "GARMIN/http/client1.TMP"] {
            assert!(system_only(p, false), "{p}");
        }
        assert!(system_only("GARMIN/RemoteSW", true));
    }

    #[test]
    fn leaves_out_user_content() {
        for (p, dir) in [("Music", true), ("Podcasts/a.mp3", false), ("GARMIN/Activity", true),
                         ("GARMIN/Activity/2026-11-01.fit", false), ("GARMIN/Sleep", true), ("GARMIN/WALLET", true),
                         ("GARMIN/D2471580A.img", false), ("GARMIN/SID/DA74600.sid", false), ("GARMIN/D1399590A.gma", false),
                         ("GARMIN/RemoteSW/006-D7890-08.zvp", false), ("GARMIN/RemoteSW/006-DA208-XX.zip", false),
                         ("GARMIN/RemoteSW/006-D9033-02.zip", false), ("GARMIN/Debug/MetricsBackup/a.fit", false),
                         ("GARMIN/Audio", true), ("GARMIN/SomethingNew", true), (".VolumeIcon.icns", false)] {
            assert!(!system_only(p, dir), "{p}");
        }
    }
}

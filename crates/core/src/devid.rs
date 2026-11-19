//! Which WPD devices are Garmin watches, what identifies one across
//! connections and what to call it.

/// A Garmin watch among the WPD devices: one on MTP (USB vendor 091e), or
/// one that connects as a USB drive (the Venu Sq), which Windows lists by
/// its volume with the disk's vendor GARMIN in the id.
pub fn is_garmin(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    id.contains("vid_091e") || id.contains("&ven_garmin&")
}

/// What identifies a watch across connections: the USB serial number on
/// MTP; for a USB drive, whose id has no serial, its product
/// (disk&ven_garmin&prod_venu_sq_flash&rev_1.00).
pub fn watch_key(id: &str) -> String {
    let parts: Vec<&str> = id.split('#').collect();
    let k = parts.iter().find(|p| p.to_ascii_lowercase().contains("&ven_garmin&")).or(parts.get(2)).copied().unwrap_or(id);
    k.to_ascii_lowercase()
}

/// The name to show for a watch: Windows names a USB drive by its volume
/// label (GARMIN), so for those it comes from the product in the id,
/// e.g. prod_venu_sq_flash gives "Venu Sq".
pub fn watch_name(id: &str, name: &str) -> String {
    let k = watch_key(id);
    let Some(p) = k.split('&').find_map(|p| p.strip_prefix("prod_")) else { return name.to_string() };
    p.trim_end_matches("_flash")
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| w[..1].to_ascii_uppercase() + &w[1..])
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MTP: &str = r"\\?\usb#vid_091e&pid_535b#0000aaaa#{6ac27878-a6fa-4155-ba85-f98f491d4f33}";
    const DRIVE: &str = r"\\?\swd#wpdbusenum#_??_usbstor#disk&ven_garmin&prod_venu_sq_flash&rev_1.00#9&1a2b3c4d&0#{53f56307-b6bf-11d0-94f2-00a0c91efb8b}#{6ac27878-a6fa-4155-ba85-f98f491d4f33}";
    const STICK: &str = r"\\?\swd#wpdbusenum#{00000000-1111-2222-3333-444444444444}#0000000000100000#{6ac27878-a6fa-4155-ba85-f98f491d4f33}";

    #[test]
    fn watches_on_mtp_and_as_usb_drives() {
        assert!(is_garmin(MTP) && is_garmin(DRIVE) && !is_garmin(STICK));
        assert_eq!(watch_key(MTP), "0000aaaa");
        assert_eq!(watch_key(DRIVE), "disk&ven_garmin&prod_venu_sq_flash&rev_1.00");
        assert_eq!(watch_name(DRIVE, "GARMIN"), "Venu Sq");
        assert_eq!(watch_name(MTP, "fenix 9 Pro - inReach, 47mm"), "fenix 9 Pro - inReach, 47mm");
    }
}

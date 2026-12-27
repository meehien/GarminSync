//! Installs what the update services offer, the way Express does it: each
//! file is downloaded into the cache (MD5 checked), then written next to the
//! old one on the watch and swapped in. The downloads of what is installed are
//! deleted at the end.

use anyhow::{Result, bail};

use crate::cache::Downloads;
use crate::mtp::Device;
use crate::updates::{self, Check, Remote, Service, SoftwareUpdate, UniversalMap};

pub enum Progress<'a> {
    Download { part: &'a str, done: u64, total: u64 },
    Transfer { part: &'a str, done: u64, total: u64 },
    Installed { part: &'a str },
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn put(dev: &Device, path: &str, local: &std::path::Path, part: &str, progress: &mut dyn FnMut(Progress)) -> Result<()> {
    let (dir, name) = split(path);
    let total = std::fs::metadata(local)?.len();
    // The new file is written beside the old one; when both do not fit, the
    // old one goes first, as Express does it for every file. When even that
    // is not enough nothing is touched (the Venu Sq has a 15 MB drive).
    if let Some(free) = dev.free_bytes().filter(|f| *f < total) {
        let old = dev.find(path)?;
        let room = free + old.as_ref().and_then(|o| o.size).unwrap_or(0);
        if room < total {
            bail!("{path}: needs {:.1} MB, the watch has {:.1} MB free", total as f64 / 1e6, room as f64 / 1e6);
        }
        if let Some(o) = old {
            dev.delete(&o.id)?;
        }
    }
    let mut r = std::fs::File::open(local)?;
    dev.replace_file(dir, name, total, &mut r, &mut |done| progress(Progress::Transfer { part, done, total }))?;
    Ok(())
}

/// Marks as current the software parts the watch has although its
/// GarminDevice.xml does not list them: the target file is on the watch with
/// the size and MD5 of Garmin's file. The watch leaves the map element files
/// (Etyp) out of the XML on some connections, and the service then offers
/// them again. Returns the parts marked.
pub fn mark_present(dev: &Device, check: &mut Check) -> Result<Vec<String>> {
    use md5::{Digest, Md5};
    let mut marked = Vec::new();
    for u in check.software.iter_mut() {
        if u.installation.is_reinstall || u.data_type == "UpdateMetadata" || check.xml.part(&u.part_number).is_some_and(|p| p.version.is_some()) {
            continue;
        }
        let (d, n) = u.target();
        let path = if d.is_empty() { n } else { format!("{d}/{n}") };
        let Some(o) = dev.find(&path)? else { continue };
        if o.size != Some(u.deliverable.size_in_bytes) {
            continue;
        }
        let mut h = Md5::new();
        struct W<'a>(&'a mut Md5);
        impl std::io::Write for W<'_> {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.update(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        dev.read_to(&o.id, &mut W(&mut h), &mut |_| {})?;
        if hex::encode(h.finalize()).eq_ignore_ascii_case(&u.deliverable.md5) {
            u.installation.is_reinstall = true;
            marked.push(u.part_number.clone());
        }
    }
    Ok(marked)
}

/// Lists the folders the installed maps keep their files in (Garmin and
/// Garmin/SID), so the check can tell which needed files are missing.
pub fn look_at_map_files(dev: &Device, check: &mut Check) -> Result<()> {
    let mut dirs: Vec<String> = check.needed_files().iter().map(|(p, ..)| split(p).0.to_string()).collect();
    dirs.sort();
    dirs.dedup();
    let mut present = std::collections::HashSet::new();
    for d in dirs {
        if let Some(o) = dev.find(&d)? {
            for f in dev.children(&o.id)?.into_iter().filter(|f| !f.is_folder) {
                present.insert(format!("{d}/{}", f.name).to_ascii_lowercase());
            }
        }
    }
    check.present = Some(present);
    Ok(())
}

/// Installs the offers named by `keys` (Offer::key): software parts with
/// their metadata entries, then maps. `salt` is the download token salt.
pub fn install(dev: &Device, svc: &Service, check: &Check, keys: &[String], salt: &str, progress: &mut dyn FnMut(Progress)) -> Result<()> {
    let mut dl = Downloads::default();
    let mut sw: Vec<&SoftwareUpdate> = check
        .software
        .iter()
        .filter(|u| u.data_type != "UpdateMetadata" && keys.contains(&u.part_number))
        .collect();
    sw.sort_by_key(|u| u.installation.order);
    for u in sw {
        let part = u.part_number.as_str();
        for f in std::iter::once(u).chain(check.meta_of(part)) {
            let local = dl.fetch(&f.remote(), salt, &mut |done, total| progress(Progress::Download { part, done, total }))?;
            let (d, n) = f.target();
            put(dev, &if d.is_empty() { n } else { format!("{d}/{n}") }, &local, part, progress)?;
        }
        dl.finished();
        progress(Progress::Installed { part });
    }
    // Files the installed maps need that the watch no longer has.
    let needed = check.needed_files();
    let mut put_back_for: Vec<&str> = Vec::new();
    for key in keys.iter().filter_map(|k| k.strip_prefix("file:")) {
        let Some((_, c, r, maps)) = needed.iter().find(|(p, ..)| p == key) else { bail!("{key}: no installed map needs it") };
        let part = c.file_name.as_str();
        let local = dl.fetch(r, salt, &mut |done, total| progress(Progress::Download { part, done, total }))?;
        put(dev, &c.file_name, &local, part, progress)?;
        dl.finished();
        progress(Progress::Installed { part });
        for m in maps {
            if !put_back_for.contains(&m.as_str()) {
                put_back_for.push(m);
            }
        }
    }
    // As the install of a map does it, the maps whose files were put back
    // are activated and their unlock files written (#64: without this the
    // watch had no unlocks for the TopoActive maps a put back wrote).
    if !put_back_for.is_empty() {
        let ids: Vec<serde_json::Value> = check
            .installed_maps()
            .into_iter()
            .filter(|m| put_back_for.contains(&m.display_name.as_str()))
            .filter_map(|m| m.option().map(|o| o.identifier.clone()))
            .collect();
        if !ids.is_empty() {
            write_unlocks(dev, &svc.activate(&check.xml, &ids)?)?;
        }
    }
    for key in keys.iter().filter(|k| k.starts_with("map:")) {
        let Some(m) = check.map(key) else { bail!("{key}: not offered any more, check again") };
        install_map(dev, svc, check, m, salt, &mut dl, progress)?;
        dl.finished();
    }
    for key in keys.iter().filter(|k| k.starts_with("rmu:")) {
        let Some(m) = check.legacy_map(key) else { bail!("{key}: not offered any more, check again") };
        install_legacy(dev, svc, check, m, salt, &mut dl, progress)?;
        dl.finished();
    }
    Ok(())
}

/// One map update of the older map service, in Express's order: all files
/// downloaded, the update activated, the files it replaces deleted, then the
/// map, the files that come with it and their unlocks written, and the
/// `.express` file Express leaves in the map folder.
fn install_legacy(dev: &Device, svc: &Service, check: &Check, m: &crate::rmu::LegacyMap, salt: &str, dl: &mut Downloads, progress: &mut dyn FnMut(Progress)) -> Result<()> {
    let part = m.update.display_name.as_str();
    let plan = m.plan(&check.xml)?;
    let items: Vec<&crate::rmu::Item> = std::iter::once(&plan.map).chain(&plan.additions).collect();

    // The files named by the service, looked for in the map folder.
    let mut old: Vec<crate::mtp::Object> = Vec::new();
    for p in &plan.remove {
        if let Some(o) = dev.find(p)? {
            old.push(o);
        }
    }
    if !plan.remove_names.is_empty() {
        if let Some(dir) = dev.find(&plan.marker_dir)? {
            for o in dev.children(&dir.id)?.into_iter().filter(|o| !o.is_folder) {
                if plan.remove_names.iter().any(|n| n.eq_ignore_ascii_case(&o.name)) && !old.iter().any(|x| x.id == o.id) {
                    old.push(o);
                }
            }
        }
    }
    // Space as Express counts it: the new files against what is free plus
    // what they replace.
    let need: u64 = items.iter().map(|i| i.remote.size).sum();
    let have = dev.free_bytes().unwrap_or(0) + old.iter().filter_map(|o| o.size).sum::<u64>();
    if need > have {
        bail!("{part}: needs {} MB more than the watch has free", (need - have) / 1_000_000 + 1);
    }

    let mut local = Vec::new();
    for i in &items {
        local.push(dl.fetch(&i.remote, salt, &mut |done, total| progress(Progress::Download { part, done, total }))?);
    }
    // Nothing on the watch changes before every file is downloaded and the
    // update is activated.
    let unlocks = svc.legacy_activate(&check.xml, m, &plan.part_numbers)?;
    for o in &old {
        dev.delete(&o.id)?;
    }
    for (i, l) in items.iter().zip(&local) {
        put(dev, &i.path, l, part, progress)?;
        let stem = i.path.rsplit_once('.').map_or(i.path.as_str(), |(s, _)| s);
        for (_, code, gma) in unlocks.files.iter().filter(|(pn, ..)| *pn == i.part_number) {
            for (ext, data) in [("unl", code.as_bytes()), ("gma", &gma[..])] {
                if !data.is_empty() {
                    let (dir, name) = split(stem);
                    dev.write_direct(dir, &format!("{name}.{ext}"), data.len() as u64, &mut &data[..])?;
                }
            }
        }
    }
    let marker = format!("Garmin Operation Service v{}", updates::CLIENT_VERSION);
    dev.write_direct(&plan.marker_dir, ".express", marker.len() as u64, &mut marker.as_bytes())?;
    progress(Progress::Installed { part });
    Ok(())
}

/// One universal map: space check, the server's cleanup rules, downloads,
/// activation, the new files, removal of the old ones, then the unlocks.
fn install_map(dev: &Device, svc: &Service, check: &Check, m: &UniversalMap, salt: &str, dl: &mut Downloads, progress: &mut dyn FnMut(Progress)) -> Result<()> {
    let part = m.display_name.as_str();
    let mut files: Vec<(updates::Content, Remote)> = m.files()?;
    if files.is_empty() {
        bail!("{part}: the service lists no files for it");
    }
    files.sort_by_key(|(_, r)| r.size);

    // Space as Express counts it: the new files, less what they replace and
    // less the map's old files.
    let size_on = |path: &str| -> Result<u64> { Ok(dev.find(path)?.and_then(|o| o.size).unwrap_or(0)) };
    let mut need: i64 = 0;
    for (c, r) in &files {
        need += r.size as i64 - size_on(&c.file_name)? as i64;
    }
    let old: Vec<&str> = m
        .files_to_remove
        .iter()
        .map(|f| f.file_name.as_str())
        .filter(|f| !files.iter().any(|(c, _)| c.file_name.eq_ignore_ascii_case(f)))
        .collect();
    let mut freed: i64 = 0;
    for f in &old {
        freed += size_on(f)? as i64;
    }
    let free = dev.free_bytes().unwrap_or(0) as i64;
    if need - freed > free {
        bail!("{part}: needs {} MB more than the watch has free", (need - freed - free) / 1_000_000 + 1);
    }

    let mut local = Vec::new();
    for (c, r) in &files {
        local.push((c.file_name.clone(), dl.fetch(r, salt, &mut |done, total| progress(Progress::Download { part, done, total }))?));
    }
    // Everything is downloaded before the watch is touched, and the map is
    // activated only then, so a failure up to here leaves the watch as it was.
    let id = m.option().map(|o| o.identifier.clone()).unwrap_or_default();
    let act = svc.activate(&check.xml, &[id])?;

    for rule in &m.file_cleanup_rules {
        if rule.file_match.is_empty() {
            continue;
        }
        if let Some(dir) = dev.find(&rule.path)? {
            for o in dev.children(&dir.id)?.into_iter().filter(|o| !o.is_folder && updates::matches(&rule.file_match, &o.name)) {
                dev.delete(&o.id)?;
            }
        }
    }
    // Old files go first when the new ones only fit without them.
    let delete_old = |dev: &Device| -> Result<()> {
        for f in &old {
            if let Some(o) = dev.find(f)? {
                dev.delete(&o.id)?;
            }
        }
        Ok(())
    };
    let early = need > free;
    if early {
        delete_old(dev)?;
    }
    for (path, l) in &local {
        put(dev, path, l, part, progress)?;
    }
    if !early {
        delete_old(dev)?;
    }
    write_unlocks(dev, &act)?;
    progress(Progress::Installed { part });
    Ok(())
}

/// Writes the unlock files (.gma) of a map activation to the watch.
fn write_unlocks(dev: &Device, act: &updates::Activation) -> Result<()> {
    for u in &act.unlocks {
        let gma = updates::base64(&u.gma)?;
        let (dir, name) = split(&u.file_name);
        dev.replace_file(dir, name, gma.len() as u64, &mut &gma[..], &mut |_| {})?;
    }
    Ok(())
}

/// Removes an installed map the way Express does it: its files as the
/// service lists them (map tiles and unlock), only for maps it marks as
/// removable. Returns the files deleted.
pub fn remove_map(dev: &Device, check: &Check, key: &str) -> Result<Vec<String>> {
    let Some(m) = check.installed_map(key) else { bail!("{key}: not on the watch") };
    if !m.can_uninstall {
        bail!("{}: Garmin does not allow removing this map", m.display_name);
    }
    let mut gone = Vec::new();
    for f in &m.files_to_remove {
        if let Some(o) = dev.find(&f.file_name)? {
            dev.delete(&o.id)?;
            gone.push(f.file_name.clone());
        }
    }
    Ok(gone)
}

/// Updates Connect IQ store apps the way Express does it: Garmin is asked to
/// send the versions (installApps), the files then wait in Connect's device
/// message queue, and each is written to the folder the watch's XML gives
/// for its data type under a new name of 8 hex digits and acknowledged. An
/// updated app keeps its IN.BIN entry, so IN.BIN is not touched. `apps` are
/// (store GUID, version). Returns the names written.
pub fn update_apps(
    dev: &Device,
    conn: &crate::connect::Connect,
    xml: &crate::device_xml::DeviceXml,
    apps: &[(String, u64)],
    progress: &mut dyn FnMut(Progress),
) -> Result<Vec<String>> {
    use md5::{Digest, Md5};
    conn.iq_install(&xml.unit_id, apps)?;
    let wanted = |id: &str| apps.iter().any(|(g, _)| g.eq_ignore_ascii_case(id));
    let mut written = Vec::new();
    let mut done: Vec<String> = Vec::new();
    for m in conn.messages(&xml.unit_id)? {
        let Some(meta) = &m.meta_data else { continue };
        let Some(app) = meta.app_details.as_ref().map(|a| a.id.clone()) else { continue };
        if m.message_type == "software-update" || !wanted(&app) || done.iter().any(|d| d.eq_ignore_ascii_case(&app)) {
            continue;
        }
        let Some(t) = xml.input(&m.device_xml_data_type) else { continue };
        let part = app.as_str();
        if let Some(bytes) = conn.download(meta)? {
            let mut h = Md5::new();
            h.update(format!("{:?}{}{part}", std::time::SystemTime::now(), m.message_id));
            let name = format!("{}.{}", hex::encode_upper(&h.finalize()[..4]), t.extension);
            let total = bytes.len() as u64;
            dev.replace_file(&t.path, &name, total, &mut &bytes[..], &mut |d| progress(Progress::Transfer { part, done: d, total }))?;
            written.push(format!("{}/{name}", t.path));
        }
        // The file is on the watch already: without the receipt Garmin only
        // keeps the message, so this does not stop the other apps.
        let _ = conn.ack(m.message_id);
        progress(Progress::Installed { part });
        done.push(app);
    }
    let missing: Vec<&str> = apps.iter().map(|(g, _)| g.as_str()).filter(|g| !done.iter().any(|d| d.eq_ignore_ascii_case(g))).collect();
    if !missing.is_empty() {
        bail!("Garmin has not put {} in the watch's queue yet; check again in a moment", missing.join(", "));
    }
    Ok(written)
}

/// The folders an app's program file can be in: those of the IQ data types
/// of GarminDevice.xml, and GARMIN/Apps for a copy not installed yet.
fn app_dirs(xml: &crate::device_xml::DeviceXml) -> Vec<(String, String)> {
    let mut dirs: Vec<(String, String)> = xml
        .data_types
        .iter()
        .filter(|t| t.name.starts_with("IQ") && t.to_unit() && t.extension.eq_ignore_ascii_case("prg"))
        .map(|t| (t.path.trim_end_matches('/').to_string(), t.extension.clone()))
        .collect();
    dirs.push(("GARMIN/Apps".into(), "prg".into()));
    dirs.sort_by_key(|(d, _)| d.to_ascii_lowercase());
    dirs.dedup_by_key(|(d, _)| d.to_ascii_lowercase());
    dirs
}

/// Connect IQ apps that OUT.BIN still lists but whose program file is gone:
/// they were removed and the watch drops them when it is disconnected.
/// This also covers music providers, which IN.BIN does not list.
pub fn removed_apps(dev: &Device, xml: &crate::device_xml::DeviceXml, out_bin: &[u8]) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for (dir, _) in app_dirs(xml) {
        if let Some(d) = dev.find_any(&dir)? {
            names.extend(dev.all_children(&d)?.into_iter().map(|o| o.name.to_ascii_lowercase()));
        }
    }
    Ok(crate::installed::parse(out_bin)?
        .into_iter()
        .filter(|a| !a.file_name.is_empty() && !names.iter().any(|n| n.rsplit_once('.').map(|(s, _)| s) == Some(&a.file_name.to_ascii_lowercase())))
        .map(|a| a.uuid)
        .collect())
}

/// The changes that wait for the watch to be disconnected (IN.BIN), None when
/// there are none. A file that is there and cannot be read is an error, as
/// writing a new one would drop what it asks for.
pub fn pending_list(dev: &Device) -> Result<Option<Vec<u8>>> {
    let Some(o) = dev.find("GARMIN/Apps/IN.BIN")? else { return Ok(None) };
    let mut v = Vec::new();
    dev.read_to(&o.id, &mut v, &mut |_| {})?;
    Ok(Some(v))
}

/// Removes Connect IQ apps the way Express does it: the program file of each
/// is deleted first, then the request (IN.BIN without them) is written for
/// the watch to apply when it is disconnected. The watch keeps an app whose
/// file is still there whatever IN.BIN says. The files are in the folders of
/// the IQ data types of GarminDevice.xml (GARMIN/APPS/MEDIA on a fenix 9),
/// which the watch leaves out of the normal listing; a copy waiting in
/// GARMIN/Apps to be installed goes too, or the watch would install it
/// again. Returns the files deleted.
pub fn remove_apps(dev: &Device, xml: &crate::device_xml::DeviceXml, uuids: &[String]) -> Result<Vec<String>> {
    use crate::installed;
    let out = dev.read_path("GARMIN/Apps/OUT.BIN")?;
    let all = installed::parse(&out)?;
    // Made first: a list that cannot be read or changed must not leave the
    // apps without their files.
    let req = installed::removal_request(&out, pending_list(dev)?.as_deref(), uuids)?;
    let dirs = app_dirs(xml);
    let mut gone = Vec::new();
    for u in uuids {
        let Some(a) = all.iter().find(|a| a.uuid.eq_ignore_ascii_case(u)) else { bail!("{u} is not installed") };
        if a.file_name.is_empty() {
            continue;
        }
        for (dir, ext) in &dirs {
            let path = format!("{dir}/{}.{ext}", a.file_name);
            if let Some(o) = dev.find_any(&path)? {
                dev.delete(&o.id)?;
                gone.push(path);
            }
        }
    }
    dev.replace_file("GARMIN/Apps", "IN.BIN", req.len() as u64, &mut &req[..], &mut |_| {})?;
    Ok(gone)
}

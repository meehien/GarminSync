//! Connect IQ apps installed on a watch, from GARMIN/Apps/OUT.BIN.
//!
//! Newer watches keep installed apps where MTP can not see them, however the
//! watch writes OUT.BIN with every app, glance and activity it can launch.
//! It is protobuf: field 3 -> field 2 -> repeated field 3, one entry each,
//! with the UUID (1), kind (2), name (3), version (5), file name (6) and
//! size (7). Garmin's own apps have UUIDs that start with c0ffee15 and no
//! file name; Connect IQ apps have both. Garmin Express reads the same file
//! (its IQAppInfo.xml cache lists the same store apps).
//!
//! To remove apps the host writes GARMIN/Apps/IN.BIN, the list of entries to
//! keep: field 3 -> field 5 -> repeated field 1, each with the UUID (1), kind
//! (2) and the flags of OUT.BIN fields 4 and 9 (3, 4). The watch applies it
//! when it is disconnected: an entry left out is removed, and the order of
//! the list becomes the order on the watch. Garmin's own apps, glances and
//! activities can not be removed, however their flag 3 (OUT.BIN field 4)
//! says whether they are in the watch's menus: 0 in the menu, 1 not in it.
//! Express takes a built-in out of the menu by setting it to 1 (seen with
//! Nutrition on the same watch). Garmin Express leaves music
//! providers (kind 7) out of the list and the watch keeps them, so they are
//! left out here as well. Seen on a fenix 9 Pro (6.74) by removing a watch
//! face with Express.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InstalledApp {
    pub uuid: String,
    pub name: String,
    /// 1 app, 2 glance, 7 music provider (from the entries seen so far).
    pub kind: u64,
    pub version: u64,
    /// The app's file name on the watch, e.g. GBHN1507.
    pub file_name: String,
    pub size: u64,
}

fn varint(b: &[u8], i: &mut usize) -> Result<u64> {
    let (mut v, mut s) = (0u64, 0);
    loop {
        let Some(&c) = b.get(*i) else { bail!("truncated") };
        *i += 1;
        v |= ((c & 0x7f) as u64) << s;
        if c < 0x80 {
            return Ok(v);
        }
        s += 7;
        if s > 63 {
            bail!("varint too long");
        }
    }
}

enum Val<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

fn fields(b: &[u8]) -> Result<Vec<(u64, Val<'_>)>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let k = varint(b, &mut i)?;
        let v = match k & 7 {
            0 => Val::Int(varint(b, &mut i)?),
            2 => {
                let l = varint(b, &mut i)? as usize;
                let end = i.checked_add(l).filter(|&e| e <= b.len()).ok_or_else(|| anyhow::anyhow!("bad length"))?;
                let v = &b[i..end];
                i = end;
                Val::Bytes(v)
            }
            5 => {
                i += 4;
                Val::Int(0)
            }
            1 => {
                i += 8;
                Val::Int(0)
            }
            w => bail!("wire type {w}"),
        };
        out.push((k >> 3, v));
    }
    Ok(out)
}

fn bytes_of<'a>(fs: &[(u64, Val<'a>)], f: u64) -> Option<&'a [u8]> {
    fs.iter().find_map(|(n, v)| match v {
        Val::Bytes(b) if *n == f => Some(*b),
        _ => None,
    })
}

fn int_of(fs: &[(u64, Val)], f: u64) -> u64 {
    fs.iter().find_map(|(n, v)| match v {
        Val::Int(i) if *n == f => Some(*i),
        _ => None,
    }).unwrap_or(0)
}

/// One entry of OUT.BIN: a built-in or Connect IQ app, glance, watch face,
/// music provider or activity.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub uuid: String,
    pub kind: u64,
    pub name: String,
    /// In the watch's menus (field 4 is 0).
    pub in_menu: bool,
    /// A Connect IQ app (it has a file name), not one of Garmin's own.
    pub ciq: bool,
    pub version: u64,
    pub size: u64,
}

/// Every entry of OUT.BIN, in the watch's order.
pub fn entries(out_bin: &[u8]) -> Result<Vec<Entry>> {
    let top = fields(out_bin)?;
    let l1 = bytes_of(&top, 3).ok_or_else(|| anyhow::anyhow!("no list"))?;
    let l2 = bytes_of(&fields(l1)?, 2).ok_or_else(|| anyhow::anyhow!("no list"))?.to_vec();
    let mut out = Vec::new();
    for (n, v) in fields(&l2)? {
        if let (3, Val::Bytes(e)) = (n, v) {
            let f = fields(e)?;
            out.push(Entry {
                uuid: bytes_of(&f, 1).map(hex::encode).unwrap_or_default(),
                kind: int_of(&f, 2),
                name: bytes_of(&f, 3).map(|b| String::from_utf8_lossy(b).trim().to_string()).unwrap_or_default(),
                in_menu: int_of(&f, 4) == 0,
                ciq: bytes_of(&f, 6).is_some_and(|b| !b.is_empty()),
                version: int_of(&f, 5),
                size: int_of(&f, 7),
            });
        }
    }
    Ok(out)
}

/// The Connect IQ apps in OUT.BIN, one per app (an app with a glance is
/// listed twice in the file).
pub fn parse(out_bin: &[u8]) -> Result<Vec<InstalledApp>> {
    let top = fields(out_bin)?;
    let l1 = bytes_of(&top, 3).ok_or_else(|| anyhow::anyhow!("no list"))?;
    let l2 = bytes_of(&fields(l1)?, 2).ok_or_else(|| anyhow::anyhow!("no list"))?.to_vec();
    let mut apps: Vec<InstalledApp> = Vec::new();
    for (n, v) in fields(&l2)? {
        let Val::Bytes(e) = v else { continue };
        if n != 3 {
            continue;
        }
        let f = fields(e)?;
        let file_name = bytes_of(&f, 6).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
        let uuid = bytes_of(&f, 1).map(hex::encode).unwrap_or_default();
        if file_name.is_empty() || uuid.starts_with("c0ffee15") {
            continue;
        }
        if apps.iter().any(|a| a.uuid == uuid) {
            continue;
        }
        apps.push(InstalledApp {
            uuid,
            name: bytes_of(&f, 3).map(|b| String::from_utf8_lossy(b).trim().to_string()).unwrap_or_default(),
            kind: int_of(&f, 2),
            version: int_of(&f, 5),
            file_name,
            size: int_of(&f, 7),
        });
    }
    Ok(apps)
}

fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn encode_bytes(field: u64, v: &[u8], out: &mut Vec<u8>) {
    encode_varint(field << 3 | 2, out);
    encode_varint(v.len() as u64, out);
    out.extend_from_slice(v);
}

fn encode_int(field: u64, v: u64, out: &mut Vec<u8>) {
    encode_varint(field << 3, out);
    encode_varint(v, out);
}

/// One entry of the keep list: (uuid, kind, flag 3, flag 4).
type Keep = (Vec<u8>, u64, u64, u64);

/// Whether an IN.BIN has a list of apps. An empty file or a message without
/// one asks for nothing: Express then starts from OUT.BIN.
fn has_list(in_bin: &[u8]) -> Result<bool> {
    Ok(match bytes_of(&fields(in_bin)?, 3) {
        Some(l1) => bytes_of(&fields(l1)?, 5).is_some(),
        None => false,
    })
}

/// The entries of an IN.BIN, to add to a removal that is still pending.
fn keep_list_of_in(in_bin: &[u8]) -> Result<Vec<Keep>> {
    let top = fields(in_bin)?;
    let l1 = bytes_of(&top, 3).ok_or_else(|| anyhow::anyhow!("no list"))?;
    let l2 = bytes_of(&fields(l1)?, 5).ok_or_else(|| anyhow::anyhow!("no list"))?.to_vec();
    let mut out = Vec::new();
    for (n, v) in fields(&l2)? {
        if let (1, Val::Bytes(e)) = (n, v) {
            let f = fields(e)?;
            let uuid = bytes_of(&f, 1).ok_or_else(|| anyhow::anyhow!("entry without UUID"))?.to_vec();
            out.push((uuid, int_of(&f, 2), int_of(&f, 3), int_of(&f, 4)));
        }
    }
    Ok(out)
}

fn keep_list_of_out(out_bin: &[u8]) -> Result<Vec<Keep>> {
    let top = fields(out_bin)?;
    let l1 = bytes_of(&top, 3).ok_or_else(|| anyhow::anyhow!("no list"))?;
    let l2 = bytes_of(&fields(l1)?, 2).ok_or_else(|| anyhow::anyhow!("no list"))?.to_vec();
    let mut out = Vec::new();
    for (n, v) in fields(&l2)? {
        if let (3, Val::Bytes(e)) = (n, v) {
            let f = fields(e)?;
            let uuid = bytes_of(&f, 1).ok_or_else(|| anyhow::anyhow!("entry without UUID"))?.to_vec();
            out.push((uuid, int_of(&f, 2), int_of(&f, 4), int_of(&f, 9)));
        }
    }
    Ok(out)
}

/// A change for IN.BIN: uninstall a Connect IQ app (all its entries), or
/// put an entry into the watch's menus or take it out. The order is not set
/// here: the watch keeps it in its own settings, with Settings in it, which
/// OUT.BIN does not list. Garmin Connect changes it there over Bluetooth
/// (the watch's real-time settings); an IN.BIN in another order replaces it.
#[derive(Debug, Clone, serde::Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Change {
    Uninstall { uuid: String },
    Menu { uuid: String, kind: u64, in_menu: bool },
}

/// IN.BIN with these changes, keeping every other entry as it is and in the
/// order the watch has it. `pending` is an IN.BIN already on the watch,
/// which then is the starting point so that earlier changes stay.
pub fn change_request(out_bin: &[u8], pending: Option<&[u8]>, changes: &[Change]) -> Result<Vec<u8>> {
    let base = match pending {
        Some(p) if has_list(p)? => keep_list_of_in(p)?,
        _ => keep_list_of_out(out_bin)?,
    };
    let ciq: Vec<String> = entries(out_bin)?.into_iter().filter(|e| e.ciq).map(|e| e.uuid).collect();
    for c in changes {
        if let Change::Uninstall { uuid } = c {
            if !ciq.iter().any(|u| u.eq_ignore_ascii_case(uuid)) {
                bail!("{uuid} is not a Connect IQ app: Garmin's own apps can only be taken out of the menus");
            }
        }
    }
    let mut list = Vec::new();
    let mut kept = 0;
    for (uuid, kind, mut f3, f4) in base {
        let u = hex::encode(&uuid);
        if kind == 7 {
            continue;
        }
        if changes.iter().any(|c| matches!(c, Change::Uninstall { uuid } if uuid.eq_ignore_ascii_case(&u))) {
            continue;
        }
        for c in changes {
            if let Change::Menu { uuid, kind: k, in_menu } = c {
                if uuid.eq_ignore_ascii_case(&u) && *k == kind {
                    f3 = if *in_menu { 0 } else { 1 };
                }
            }
        }
        let mut e = Vec::new();
        encode_bytes(1, &uuid, &mut e);
        encode_int(2, kind, &mut e);
        encode_int(3, f3, &mut e);
        encode_int(4, f4, &mut e);
        encode_bytes(1, &e, &mut list);
        kept += 1;
    }
    if kept == 0 {
        bail!("the list would be empty");
    }
    let mut l1 = Vec::new();
    encode_bytes(5, &list, &mut l1);
    let mut out = Vec::new();
    encode_bytes(3, &l1, &mut out);
    Ok(out)
}

/// IN.BIN that puts the watch's entries into the order they have in another
/// OUT.BIN (e.g. one from a backup), so that an order changed by someone
/// else (Garmin Express sorts the glances its own way) can be restored.
/// Kinds keep the sequence they have now; entries the reference does not
/// know stay after the known ones, in their order. Flags are not changed.
pub fn order_like(out_bin: &[u8], reference_out: &[u8]) -> Result<Vec<u8>> {
    let base = keep_list_of_out(out_bin)?;
    let reference = keep_list_of_out(reference_out)?;
    let mut kinds: Vec<u64> = Vec::new();
    for k in &base {
        if !kinds.contains(&k.1) {
            kinds.push(k.1);
        }
    }
    let mut sorted: Vec<(usize, Keep)> = base.into_iter().enumerate().collect();
    sorted.sort_by_key(|(i, k)| {
        let block = kinds.iter().position(|x| *x == k.1).unwrap_or(usize::MAX);
        let at = reference.iter().position(|r| r.0 == k.0 && r.1 == k.1).unwrap_or(usize::MAX);
        (block, at, *i)
    });
    let mut list = Vec::new();
    for (_, (uuid, kind, f3, f4)) in sorted {
        if kind == 7 {
            continue;
        }
        let mut e = Vec::new();
        encode_bytes(1, &uuid, &mut e);
        encode_int(2, kind, &mut e);
        encode_int(3, f3, &mut e);
        encode_int(4, f4, &mut e);
        encode_bytes(1, &e, &mut list);
    }
    let mut l1 = Vec::new();
    encode_bytes(5, &list, &mut l1);
    let mut out = Vec::new();
    encode_bytes(3, &l1, &mut out);
    Ok(out)
}

/// IN.BIN that removes the Connect IQ apps with these UUIDs (hex).
pub fn removal_request(out_bin: &[u8], pending: Option<&[u8]>, remove: &[String]) -> Result<Vec<u8>> {
    let changes: Vec<Change> = remove.iter().map(|u| Change::Uninstall { uuid: u.clone() }).collect();
    change_request(out_bin, pending, &changes)
}

/// What an IN.BIN on the watch will change when the watch is disconnected:
/// the Connect IQ apps it removes, and (uuid, kind, in_menu) for the
/// entries whose place in the menus it changes.
pub fn pending_changes(out_bin: &[u8], in_bin: &[u8]) -> Result<(Vec<String>, Vec<(String, u64, bool)>)> {
    if !has_list(in_bin)? {
        return Ok((Vec::new(), Vec::new()));
    }
    let keep = keep_list_of_in(in_bin)?;
    let mut removed = Vec::new();
    let mut menu = Vec::new();
    for e in entries(out_bin)? {
        if e.kind == 7 {
            continue;
        }
        match keep.iter().find(|k| hex::encode(&k.0) == e.uuid && k.1 == e.kind) {
            None => {
                if !removed.contains(&e.uuid) {
                    removed.push(e.uuid.clone());
                }
            }
            Some(k) if (k.2 == 0) != e.in_menu => menu.push((e.uuid.clone(), e.kind, k.2 == 0)),
            _ => {}
        }
    }
    Ok((removed, menu))
}

/// UUIDs (hex) of the apps an IN.BIN already on the watch will remove.
pub fn pending_removals(out_bin: &[u8], in_bin: &[u8]) -> Result<Vec<String>> {
    Ok(pending_changes(out_bin, in_bin)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(n: u64, v: &[u8]) -> Vec<u8> {
        let mut o = vec![(n << 3 | 2) as u8];
        let mut l = v.len();
        while l >= 0x80 {
            o.push((l as u8 & 0x7f) | 0x80);
            l >>= 7;
        }
        o.push(l as u8);
        o.extend_from_slice(v);
        o
    }

    fn entry(uuid: [u8; 16], kind: u8, name: &str, file: &str) -> Vec<u8> {
        let mut e = field(1, &uuid);
        e.extend([0x10, kind]);
        e.extend(field(3, name.as_bytes()));
        e.extend([0x28, 49]);
        if !file.is_empty() {
            e.extend(field(6, file.as_bytes()));
            e.extend([0x38, 0x95, 0x76]);
        }
        field(3, &e)
    }

    #[test]
    fn keeps_connect_iq_apps_once() {
        let mut list = vec![0x08, 0x01, 0x10, 0x1c];
        let mut g = [0u8; 16];
        g[..4].copy_from_slice(&[0xc0, 0xff, 0xee, 0x15]);
        list.extend(entry(g, 8, "Run ", ""));
        list.extend(entry([7; 16], 1, "WhatsApp ", "GBHN1507"));
        list.extend(entry([7; 16], 2, "WhatsApp ", "GBHN1507"));
        let out = field(3, &field(2, &list));
        let apps = parse(&out).unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "WhatsApp");
        assert_eq!(apps[0].file_name, "GBHN1507");
        assert_eq!(apps[0].version, 49);
        assert_eq!(apps[0].size, 0x95 & 0x7f | 0x76 << 7);
    }

    #[test]
    fn removal_keeps_the_rest_in_order() {
        let mut list = vec![0x08, 0x01, 0x10, 0x1c];
        let mut g = [0u8; 16];
        g[..4].copy_from_slice(&[0xc0, 0xff, 0xee, 0x15]);
        list.extend(entry(g, 2, "Weather ", ""));
        list.extend(entry([3; 16], 3, "Face ", "FACE1"));
        list.extend(entry([7; 16], 1, "WhatsApp ", "GBHN1507"));
        list.extend(entry([9; 16], 7, "Amazon Music ", "GBHN1258"));
        let out = field(3, &field(2, &list));
        let face = hex::encode([3u8; 16]);
        let inb = removal_request(&out, None, &[face.clone()]).unwrap();
        let keep = keep_list_of_in(&inb).unwrap();
        // The face is removed, the music provider is not listed (as Express does it).
        assert_eq!(keep.iter().map(|k| k.0[0]).collect::<Vec<_>>(), vec![0xc0, 7]);
        assert_eq!(keep.iter().map(|k| k.1).collect::<Vec<_>>(), vec![2, 1]);
        // A second removal starts from the pending IN.BIN.
        let inb2 = removal_request(&out, Some(&inb), &[hex::encode([7u8; 16])]).unwrap();
        assert_eq!(keep_list_of_in(&inb2).unwrap().len(), 1);
        assert!(removal_request(&out, None, &[hex::encode(g)]).is_err());
    }

    #[test]
    fn order_follows_a_reference() {
        let g = |n: u8| {
            let mut u = [0u8; 16];
            u[..4].copy_from_slice(&[0xc0, 0xff, 0xee, 0x15]);
            u[15] = n;
            u
        };
        let out_of = |order: &[(u8, u8)]| {
            let mut list = vec![0x08, 0x01, 0x10, 0x1c];
            for &(n, kind) in order {
                list.extend(entry(g(n), kind, "x ", ""));
            }
            field(3, &field(2, &list))
        };
        // Now: app 1, glances 3 2 4; before: glances 2 3, app 1.
        let now = out_of(&[(1, 1), (3, 2), (2, 2), (4, 2)]);
        let before = out_of(&[(2, 2), (3, 2), (1, 1)]);
        let k = keep_list_of_in(&order_like(&now, &before).unwrap()).unwrap();
        // Kinds keep their sequence; glances follow the reference, the new one last.
        assert_eq!(k.iter().map(|k| (k.0[15], k.1)).collect::<Vec<_>>(), vec![(1, 1), (2, 2), (3, 2), (4, 2)]);
    }

    #[test]
    fn menu_changes_flip_the_flag_of_built_ins() {
        let mut list = vec![0x08, 0x01, 0x10, 0x1c];
        let mut g = [0u8; 16];
        g[..4].copy_from_slice(&[0xc0, 0xff, 0xee, 0x15]);
        list.extend(entry(g, 1, "Weather ", ""));
        list.extend(entry(g, 2, "Weather ", ""));
        list.extend(entry([7; 16], 1, "WhatsApp ", "GBHN1507"));
        let out = field(3, &field(2, &list));
        let es = entries(&out).unwrap();
        assert_eq!(es.len(), 3);
        assert!(es.iter().all(|e| e.in_menu));
        let u = hex::encode(g);
        // Take the Weather glance (kind 2) out of the menus, keep the app.
        let inb = change_request(&out, None, &[Change::Menu { uuid: u.clone(), kind: 2, in_menu: false }]).unwrap();
        let k = keep_list_of_in(&inb).unwrap();
        assert_eq!(k.iter().map(|k| (k.1, k.2)).collect::<Vec<_>>(), vec![(1, 0), (2, 1), (1, 0)]);
        let (removed, menu) = pending_changes(&out, &inb).unwrap();
        assert!(removed.is_empty());
        assert_eq!(menu, vec![(u.clone(), 2, false)]);
        // A built-in can not be uninstalled.
        assert!(change_request(&out, None, &[Change::Uninstall { uuid: u }]).is_err());
    }

    #[test]
    fn in_bin_has_the_bytes_express_writes() {
        let native = [0xc0, 0xff, 0xee, 0x15, 0x60, 0x0d, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        // OUT.BIN fields 4 (disabled) and 9 (favorite) after the usual ones.
        let flagged = |uuid: [u8; 16], kind: u8, file: &str, disabled: u8, favorite: Option<u8>| {
            let mut e = entry(uuid, kind, "x ", file)[2..].to_vec();
            e.extend([0x20, disabled]);
            e.extend(favorite.iter().flat_map(|f| [0x48, *f]));
            field(3, &e)
        };
        let mut list = vec![0x08, 0x01, 0x10, 0x1c];
        list.extend(flagged(native, 2, "", 0, Some(1)));
        list.extend(flagged(native, 1, "", 0, None));
        list.extend(flagged([3; 16], 3, "FACE1", 1, None));
        list.extend(flagged([9; 16], 7, "MUSIC1", 0, None));
        list.extend(flagged([7; 16], 1, "APP1", 0, None));
        let out = field(3, &field(2, &list));
        // Each entry: UUID, kind, disabled, favorite, the last two also when 0.
        let line = |uuid: [u8; 16], rest: [u8; 6]| [&[0x0a, 24, 0x0a, 16][..], &uuid[..], &rest[..]].concat();
        let file = |lines: &[Vec<u8>]| {
            let n = lines.len() as u8 * 26;
            [&[0x1a, n + 2, 0x2a, n][..], &lines.concat()[..]].concat()
        };
        let app = line(native, [0x10, 1, 0x18, 0, 0x20, 0]);
        let face = line([3; 16], [0x10, 3, 0x18, 1, 0x20, 0]);
        let own = line([7; 16], [0x10, 1, 0x18, 0, 0x20, 0]);
        // Hide the glance: it stays in the list, disabled, still a favorite.
        let hide = change_request(&out, None, &[Change::Menu { uuid: hex::encode(native), kind: 2, in_menu: false }]).unwrap();
        assert_eq!(hide, file(&[line(native, [0x10, 2, 0x18, 1, 0x20, 1]), app.clone(), face.clone(), own.clone()]));
        // Remove the music provider: the list names every other entry.
        let music = removal_request(&out, None, &[hex::encode([9u8; 16])]).unwrap();
        assert_eq!(music, file(&[line(native, [0x10, 2, 0x18, 0, 0x20, 1]), app, face, own]));
    }

    #[test]
    fn an_in_bin_without_a_list_is_no_pending_change() {
        let mut list = entry([3; 16], 3, "Face ", "FACE1");
        list.extend(entry([7; 16], 1, "WhatsApp ", "GBHN1507"));
        let out = field(3, &field(2, &list));
        let remove = [hex::encode([3u8; 16])];
        let fresh = removal_request(&out, None, &remove).unwrap();
        // An empty file, and one whose message has no list in it.
        for pending in [vec![], field(3, &[])] {
            assert_eq!(removal_request(&out, Some(&pending), &remove).unwrap(), fresh);
            assert_eq!(pending_changes(&out, &pending).unwrap(), (vec![], vec![]));
        }
        // A file cut short is an error, not a list to start from.
        assert!(removal_request(&out, Some(&fresh[..fresh.len() - 1]), &remove).is_err());
    }
}

//! A read-only dump of an MTP device which keeps every object with all the
//! properties the driver reports, in order to have the metadata next to the
//! bytes of each file.
//!
//! Layout of the output folder:
//!   device.json      properties of the device object
//!   manifest.jsonl   one line per object: path, id, properties, copy result
//!   files/<storage>/<path>  the files, as they are on the device
//!   summary.json     counts, bytes, errors

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};

use crate::filter::system_only;
use crate::mtp::{Device, Object, ROOT};

pub struct Options {
    /// Skip files already in the output with the size the device reports, so
    /// an interrupted dump continues where it stopped.
    pub skip_existing: bool,
    /// Only Garmin system parts (see [`crate::filter::system_only`]), no user content.
    pub system_only: bool,
}



#[derive(Default)]
struct Totals {
    objects: u64,
    files: u64,
    bytes: u64,
    skipped: u64,
    excluded: u64,
    errors: u64,
}

/// Characters Windows does not allow in names, and names it reserves.
fn safe_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if c < ' ' || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    if s.is_empty() {
        s.push('_');
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"];
    if reserved.contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4)
    {
        s.insert(0, '_');
    }
    s
}

pub fn dump(dev: &Device, out: &Path, opt: &Options, log: &mut dyn FnMut(&str)) -> Result<()> {
    fs::create_dir_all(out.join("files")).with_context(|| format!("create {}", out.display()))?;

    let device_props: Map<String, Value> = dev
        .properties(ROOT)?
        .into_iter()
        .map(|(k, v)| (k, Value::String(v)))
        .collect();
    fs::write(out.join("device.json"), serde_json::to_vec_pretty(&device_props)?)?;
    log(&format!("DEVICE {}", device_props.get("device.friendly_name").and_then(|v| v.as_str()).unwrap_or("?")));

    let mut manifest = BufWriter::new(File::create(out.join("manifest.jsonl"))?);
    let mut t = Totals::default();
    let root = Object { id: ROOT.into(), name: String::new(), is_folder: true, is_functional: true, size: None };
    walk(dev, &root, "", &out.join("files"), opt, &mut manifest, &mut t, log)?;
    manifest.flush()?;

    let summary = json!({
        "objects": t.objects, "files": t.files, "bytes": t.bytes,
        "skipped_existing": t.skipped, "excluded": t.excluded, "system_only": opt.system_only, "errors": t.errors,
    });
    fs::write(out.join("summary.json"), serde_json::to_vec_pretty(&summary)?)?;
    log(&format!("DONE objects={} files={} bytes={} skipped={} excluded={} errors={}", t.objects, t.files, t.bytes, t.skipped, t.excluded, t.errors));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn walk(
    dev: &Device,
    parent: &Object,
    path: &str,
    dir: &Path,
    opt: &Options,
    manifest: &mut BufWriter<File>,
    t: &mut Totals,
    log: &mut dyn FnMut(&str),
) -> Result<()> {
    let children = match dev.children(&parent.id) {
        Ok(c) => c,
        Err(e) => {
            t.errors += 1;
            log(&format!("ERROR list {path}: {e:#}"));
            writeln!(manifest, "{}", json!({"path": path, "id": parent.id, "error": format!("list: {e:#}")}))?;
            return Ok(());
        }
    };
    let mut used = HashSet::new();
    for o in children {
        t.objects += 1;
        // Two objects may share a name in one folder; the second gets its id.
        let mut name = safe_name(&o.name);
        if !used.insert(name.to_ascii_lowercase()) {
            name = format!("{name}~{}", safe_name(&o.id));
            used.insert(name.to_ascii_lowercase());
        }
        let opath = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
        let props: Map<String, Value> = match dev.properties(&o.id) {
            Ok(p) => p.into_iter().map(|(k, v)| (k, Value::String(v))).collect(),
            Err(e) => Map::from_iter([("error".to_string(), Value::String(format!("{e:#}")))]),
        };
        if opt.system_only && !(parent.id == ROOT) {
            let rel = opath.split_once('/').map(|(_, r)| r).unwrap_or("");
            if !system_only(rel, o.is_folder || o.is_functional) {
                if o.is_folder && rel.matches('/').count() <= 1 {
                    log(&format!("SKIP {opath}"));
                }
                t.excluded += 1;
                continue;
            }
        }
        let mut rec = json!({"path": opath, "id": o.id, "name": o.name,
            "folder": o.is_folder, "functional": o.is_functional, "size": o.size, "properties": props});

        if o.is_folder || o.is_functional {
            writeln!(manifest, "{rec}")?;
            manifest.flush()?;
            let sub: PathBuf = dir.join(&name);
            fs::create_dir_all(&sub)?;
            walk(dev, &o, &opath, &sub, opt, manifest, t, log)?;
            continue;
        }

        let target = dir.join(&name);
        if opt.skip_existing
            && o.size.is_some()
            && fs::metadata(&target).map(|m| Some(m.len()) == o.size).unwrap_or(false)
        {
            t.skipped += 1;
            t.files += 1;
            t.bytes += o.size.unwrap_or(0);
            rec["copied"] = json!(o.size);
            rec["skipped_existing"] = json!(true);
            writeln!(manifest, "{rec}")?;
            manifest.flush()?;
            continue;
        }
        let part = dir.join(format!("{name}.part"));
        let result = File::create(&part)
            .map_err(anyhow::Error::from)
            .and_then(|f| {
                let mut w = BufWriter::new(f);
                let n = dev.read_to(&o.id, &mut w, &mut |_| {})?;
                w.flush()?;
                Ok(n)
            });
        match result {
            Ok(n) => {
                fs::rename(&part, &target)?;
                t.files += 1;
                t.bytes += n;
                rec["copied"] = json!(n);
                if o.size.is_some_and(|s| s != n) {
                    rec["size_mismatch"] = json!(true);
                }
                log(&format!("FILE {} {} {opath}", t.files, n));
            }
            Err(e) => {
                let _ = fs::remove_file(&part);
                t.errors += 1;
                rec["error"] = json!(format!("{e:#}"));
                log(&format!("ERROR copy {opath}: {e:#}"));
            }
        }
        writeln!(manifest, "{rec}")?;
            manifest.flush()?;
    }
    Ok(())
}

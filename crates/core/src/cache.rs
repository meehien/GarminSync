//! Downloads in GarminSyncData/cache, checked by MD5. A file stays there until what it belongs
//! to is installed, so that a retry after a failure does not fetch it again. What installs that
//! never finished leave behind goes with `clear` (Settings, Downloads).

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::paths;
use md5::{Digest, Md5};

use crate::updates::{Remote, download};


fn md5_of(p: &PathBuf) -> Result<String> {
    let mut f = File::open(p)?;
    let mut h = Md5::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// The local copy of `file`, downloaded if it is not cached yet. `salt`
/// adds the download token (see updates::download).
pub fn fetch(file: &Remote, salt: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf> {
    let d = paths::cache_dir()?.join(file.md5.to_ascii_lowercase());
    let first = file.urls.first().map(String::as_str).unwrap_or("file");
    let name = first.split('?').next().unwrap_or(first).rsplit('/').next().unwrap_or("file").to_string();
    let p = d.join(&name);
    if p.exists() && md5_of(&p).map(|m| m.eq_ignore_ascii_case(&file.md5)).unwrap_or(false) {
        // A file in the cache counts as downloaded, so that the progress of
        // the whole install still adds up.
        progress(file.size, file.size);
        return Ok(p);
    }
    fs::create_dir_all(&d)?;
    let part = d.join(format!("{name}.part"));
    {
        let mut w = BufWriter::new(File::create(&part)?);
        download(file, salt, &mut w, progress)?;
        w.flush()?;
    }
    fs::rename(&part, &p)?;
    Ok(p)
}

/// The downloads of one install run. Those of finished parts are deleted when
/// it goes out of scope, also when a later part failed; a file which the
/// failed part needs as well stays for the retry.
#[derive(Default)]
pub struct Downloads {
    open: BTreeSet<PathBuf>,
    done: BTreeSet<PathBuf>,
}

impl Downloads {
    /// `fetch`, with the file counted to the part being installed.
    pub fn fetch(&mut self, file: &Remote, salt: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf> {
        let p = fetch(file, salt, progress)?;
        self.open.insert(p.clone());
        Ok(p)
    }

    /// The part is installed: its files are not needed any more.
    pub fn finished(&mut self) {
        self.done.append(&mut self.open);
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        for p in self.done.difference(&self.open) {
            // The install is done either way; what cannot be deleted shows up in Settings.
            let _ = fs::remove_file(p);
            if let Some(d) = p.parent() {
                // only an empty folder goes
                let _ = fs::remove_dir(d);
            }
        }
    }
}

fn size_of(dir: &Path) -> u64 {
    let Ok(list) = fs::read_dir(dir) else { return 0 };
    list.flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => size_of(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// The bytes in the cache: files of unfinished installs and map pictures.
pub fn size() -> Result<u64> {
    Ok(size_of(&paths::cache_dir()?))
}

/// Empties the cache and returns the bytes freed. A file that cannot be
/// deleted does not keep the others; the first such error is returned.
pub fn clear() -> Result<u64> {
    clear_dir(&paths::cache_dir()?)
}

fn clear_dir(dir: &Path) -> Result<u64> {
    if !dir.exists() {
        return Ok(0);
    }
    let before = size_of(dir);
    let mut failed = None;
    for e in fs::read_dir(dir)? {
        let p = e?.path();
        let r = if p.is_dir() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) };
        if let Err(e) = r {
            failed.get_or_insert(anyhow::Error::from(e).context(p.display().to_string()));
        }
    }
    match failed {
        Some(e) => Err(e),
        None => Ok(before),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("garminsync-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn file(cache: &Path, name: &str) -> PathBuf {
        let d = cache.join(name);
        fs::create_dir_all(&d).unwrap();
        let p = d.join("MAP.IMG");
        fs::write(&p, b"12345").unwrap();
        p
    }

    #[test]
    fn finished_downloads_go_and_those_of_a_failed_part_stay() {
        let c = dir("downloads");
        let (a, shared, b, other) = (file(&c, "a"), file(&c, "shared"), file(&c, "b"), file(&c, "other"));
        let mut d = Downloads::default();
        d.open.extend([a.clone(), shared.clone()]);
        d.finished();
        // the second part needs one of the first's files again and fails
        d.open.extend([shared.clone(), b.clone()]);
        assert!(a.exists());
        drop(d);
        assert!(!a.exists() && !a.parent().unwrap().exists());
        assert!(shared.exists() && b.exists() && other.exists());
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn clear_empties_the_cache() {
        let c = dir("clear");
        assert_eq!(clear_dir(&c).unwrap(), 0);
        file(&c, "a");
        file(&c, "previews");
        assert_eq!(size_of(&c), 10);
        assert_eq!(clear_dir(&c).unwrap(), 10);
        assert!(c.exists() && fs::read_dir(&c).unwrap().next().is_none());
        fs::remove_dir_all(&c).unwrap();
    }
}

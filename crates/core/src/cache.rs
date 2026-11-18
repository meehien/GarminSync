//! Downloads kept in GarminSyncData/cache, checked by MD5, so a retry or a second watch of
//! the same model does not fetch them again.

use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;

use anyhow::Result;

use crate::paths;
use md5::{Digest, Md5};

use crate::updates::{FileInfo, download};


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

/// The local copy of `file`, downloaded if it is not cached yet.
pub fn fetch(file: &FileInfo, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf> {
    let d = paths::cache_dir()?.join(file.md5.to_ascii_lowercase());
    let name = file.url.rsplit('/').next().unwrap_or("file").to_string();
    let p = d.join(&name);
    if p.exists() && md5_of(&p).map(|m| m.eq_ignore_ascii_case(&file.md5)).unwrap_or(false) {
        return Ok(p);
    }
    fs::create_dir_all(&d)?;
    let part = d.join(format!("{name}.part"));
    {
        let mut w = BufWriter::new(File::create(&part)?);
        download(file, &mut w, progress)?;
        w.flush()?;
    }
    fs::rename(&part, &p)?;
    Ok(p)
}

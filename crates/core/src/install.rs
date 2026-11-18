//! Installs planned parts on a watch: each file is downloaded into the cache
//! (MD5 checked), then written next to the old one and swapped in.

use anyhow::Result;

use crate::cache;
use crate::mtp::Device;
use crate::updates::PlanItem;

pub enum Progress<'a> {
    Download { part: &'a str, done: u64, total: u64 },
    Transfer { part: &'a str, done: u64, total: u64 },
    Installed { part: &'a str },
}

pub fn install(dev: &Device, items: &[&PlanItem], progress: &mut dyn FnMut(Progress)) -> Result<()> {
    for i in items {
        let part = i.update.part_number.as_str();
        let (dir, name) = i.update.target();
        for f in &i.update.files {
            let local = cache::fetch(f, &mut |done, total| progress(Progress::Download { part, done, total }))?;
            let mut r = std::fs::File::open(&local)?;
            let total = f.size as u64;
            dev.replace_file(&dir, &name, total, &mut r, &mut |done| progress(Progress::Transfer { part, done, total }))?;
        }
        progress(Progress::Installed { part });
    }
    Ok(())
}

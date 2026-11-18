//! GarminSync is portable, i.e. it keeps settings, logs and the download cache
//! in `GarminSyncData` next to the executable so that nothing goes to %APPDATA%
//! or %LOCALAPPDATA%. Copying the folder moves the app with its settings.

use std::path::PathBuf;

use anyhow::{Context, Result};

pub const DATA_DIR: &str = "GarminSyncData";

/// `GarminSyncData` beside the executable (GARMINSYNC_DATA overrides it, for
/// tests). Created if missing; an error when it cannot be written, so the
/// caller can tell the user instead of writing somewhere else.
pub fn data_dir() -> Result<PathBuf> {
    let dir = match std::env::var_os("GARMINSYNC_DATA") {
        Some(d) => PathBuf::from(d),
        None => std::env::current_exe()
            .context("own path")?
            .parent()
            .context("own folder")?
            .join(DATA_DIR),
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let probe = dir.join(".write-test");
    std::fs::write(&probe, b"").with_context(|| format!("cannot write to {}", dir.display()))?;
    let _ = std::fs::remove_file(probe);
    Ok(dir)
}

pub fn cache_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("cache"))
}

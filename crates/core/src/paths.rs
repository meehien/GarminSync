//! On Windows GarminSync is portable, i.e. it keeps settings, logs and the
//! download cache in `GarminSyncData` next to the executable so that nothing
//! goes to %APPDATA% or %LOCALAPPDATA%. Copying the folder moves the app with
//! its settings. On macOS the app lives in /Applications, so it keeps them
//! where macOS apps do: ~/Library/Application Support/GarminSync for the
//! settings and ~/Library/Caches/GarminSync for the downloads (the sign-in
//! is in the Keychain, see connect.rs).

use std::path::PathBuf;

use anyhow::{Context, Result};

pub const DATA_DIR: &str = "GarminSyncData";

/// GARMINSYNC_DATA overrides the data folder (for tests); the cache is then
/// inside it, as on Windows.
fn override_dir() -> Option<PathBuf> {
    std::env::var_os("GARMINSYNC_DATA").map(PathBuf::from)
}

/// The data folder, created if missing; an error when it cannot be written,
/// so the caller can tell the user instead of writing somewhere else.
pub fn data_dir() -> Result<PathBuf> {
    let dir = match override_dir() {
        Some(d) => d,
        None => default_data()?,
    };
    writable(dir)
}

fn writable(dir: PathBuf) -> Result<PathBuf> {
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let probe = dir.join(".write-test");
    std::fs::write(&probe, b"").with_context(|| format!("cannot write to {}", dir.display()))?;
    let _ = std::fs::remove_file(probe);
    Ok(dir)
}

#[cfg(not(target_os = "macos"))]
fn default_data() -> Result<PathBuf> {
    Ok(std::env::current_exe().context("own path")?.parent().context("own folder")?.join(DATA_DIR))
}

#[cfg(target_os = "macos")]
fn library(sub: &str) -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join("Library").join(sub).join("GarminSync"))
}

#[cfg(target_os = "macos")]
fn default_data() -> Result<PathBuf> {
    library("Application Support")
}

#[cfg(not(target_os = "macos"))]
pub fn cache_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("cache"))
}

#[cfg(target_os = "macos")]
pub fn cache_dir() -> Result<PathBuf> {
    match override_dir() {
        Some(d) => Ok(writable(d)?.join("cache")),
        None => writable(library("Caches")?),
    }
}

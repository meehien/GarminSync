//! The values Garmin's services expect from a client: the client ids and
//! the OAuth1 consumer key and secret for the sign-in, and the salt of the
//! token that download URLs carry. They are the same for every installation
//! of Garmin Express, not tied to a user, so GarminSync imports them from an
//! installed Express (or they are typed in) and keeps them in
//! GarminSyncData/garmin-keys.json, where they can be changed when Garmin
//! changes them. None of them is in the source code.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{dotnet, paths};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GarminKeys {
    /// X-garmin-client-id on Connect and Garmin's IT services.
    pub client_id: String,
    /// client_id of the IT services' token endpoint and the SSO app id.
    pub sso_app_id: String,
    /// client_id of Connect's DI OAuth2 (health uploads).
    pub di_client_id: String,
    /// clientId of the upload configuration service.
    pub upload_client_id: String,
    pub consumer_key: String,
    pub consumer_secret: String,
    /// Salt of the garmindlm token on download URLs.
    pub download_salt: String,
    /// Where the secrets came from, e.g. "Garmin Express 7.29.1.0".
    pub source: String,
}

impl Default for GarminKeys {
    fn default() -> Self {
        // The client ids are plain names Garmin gives the Express client.
        GarminKeys {
            client_id: "EXPRESS".into(),
            sso_app_id: "GARMIN_EXPRESS".into(),
            di_client_id: "EXPRESS_PC".into(),
            upload_client_id: "express-windows".into(),
            consumer_key: String::new(),
            consumer_secret: String::new(),
            download_salt: String::new(),
            source: String::new(),
        }
    }
}

impl GarminKeys {
    /// Whether the sign-in (OAuth1) can be used.
    pub fn has_oauth(&self) -> bool {
        !self.consumer_key.is_empty() && !self.consumer_secret.is_empty()
    }

    /// Whether download URLs can be tokenised.
    pub fn has_download_salt(&self) -> bool {
        !self.download_salt.is_empty()
    }
}

fn file() -> Result<PathBuf> {
    Ok(paths::data_dir()?.join("garmin-keys.json"))
}

pub fn load() -> GarminKeys {
    file().ok().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(k: &GarminKeys) -> Result<()> {
    std::fs::write(file()?, serde_json::to_vec_pretty(k)?).context("garmin-keys.json")
}

/// Where Garmin Express is installed by default.
pub const EXPRESS_DIR: &str = r"C:\Program Files (x86)\Garmin\Express";

/// The keys of the Garmin Express in `dir`, read from the metadata of its
/// assemblies (Networking.dll: ConnectTokenProvider.ConsumerKey and
/// ConsumerSecret; GarminService.dll: URLToken.s_salt). Client ids stay as
/// they are in `base`.
pub fn import_from_express(dir: &Path, base: &GarminKeys) -> Result<GarminKeys> {
    let net = std::fs::read(dir.join("Networking.dll"))
        .with_context(|| format!("no Garmin Express in {} (Networking.dll is not there)", dir.display()))?;
    let oauth = dotnet::const_strings(&net, "ConnectTokenProvider", &["ConsumerKey", "ConsumerSecret"])?;
    let svc = std::fs::read(dir.join("GarminService.dll")).with_context(|| format!("GarminService.dll in {}", dir.display()))?;
    let salt = dotnet::const_strings(&svc, "URLToken", &["s_salt"])?;
    let get = |m: &std::collections::HashMap<String, String>, k: &str, file: &str| {
        m.get(k).cloned().with_context(|| format!("{k} not found in {file}: this Express keeps it elsewhere"))
    };
    let mut k = base.clone();
    k.consumer_key = get(&oauth, "ConsumerKey", "Networking.dll")?;
    k.consumer_secret = get(&oauth, "ConsumerSecret", "Networking.dll")?;
    k.download_salt = get(&salt, "s_salt", "GarminService.dll")?;
    k.source = format!("Garmin Express {}", express_version(dir).unwrap_or_else(|| "(version unknown)".into()));
    Ok(k)
}

/// The file version of express.exe, from its VS_VERSION_INFO resource.
fn express_version(dir: &Path) -> Option<String> {
    let b = std::fs::read(dir.join("express.exe")).ok()?;
    // VS_FIXEDFILEINFO starts with the signature 0xFEEF04BD; the file version
    // follows at +8 as two dwords (major.minor, build.revision).
    let sig = [0xbd, 0x04, 0xef, 0xfe];
    let i = b.windows(4).position(|w| w == sig)?;
    let ms = u32::from_le_bytes(b.get(i + 8..i + 12)?.try_into().ok()?);
    let ls = u32::from_le_bytes(b.get(i + 12..i + 16)?.try_into().ok()?);
    Some(format!("{}.{}.{}.{}", ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff))
}

/// `url` with the garmindlm token Garmin's download servers expect, valid
/// for a day from `now` (Unix seconds): MD5 over the expiry (4 bytes, little
/// endian) and the URL path with the salt, then MD5 over the salt and that.
pub fn tokenize_url(url: &str, salt: &str, now: u64) -> String {
    use md5::{Digest, Md5};
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let path_start = base.find("://").map(|i| base[i + 3..].find('/').map(|j| i + 3 + j).unwrap_or(base.len())).unwrap_or(0);
    let path = base[path_start..].replace(' ', "%20");
    let expiry = (now + 86_400) as u32;
    let mut h = Md5::new();
    h.update(expiry.to_le_bytes());
    h.update(format!("{path}{salt}").as_bytes());
    let h1 = h.finalize();
    let mut h = Md5::new();
    h.update(salt.as_bytes());
    h.update(h1);
    let token = format!("{expiry}_{}", hex::encode(h.finalize()));
    let rest: Vec<&str> = query.split('&').filter(|p| !p.is_empty() && !p.starts_with("garmindlm=")).collect();
    let mut q = rest.join("&");
    if !q.is_empty() {
        q.push('&');
    }
    format!("{base}?{q}garmindlm={token}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenised_urls_keep_their_query_and_replace_an_old_token() {
        let u = tokenize_url("https://download.garmin.com/a b/c.img?x=1&garmindlm=old", "salt", 1_000);
        assert!(u.starts_with("https://download.garmin.com/a b/c.img?x=1&garmindlm=87400_"));
        assert_eq!(u.matches("garmindlm=").count(), 1);
        // Same inputs, same token; another path, another token.
        assert_eq!(u, tokenize_url("https://download.garmin.com/a b/c.img?x=1", "salt", 1_000));
        assert_ne!(u.split("garmindlm=").nth(1), tokenize_url("https://download.garmin.com/other", "salt", 1_000).split("garmindlm=").nth(1));
    }
}

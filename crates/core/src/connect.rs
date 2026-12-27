//! Garmin sign-in and the Connect and Connect IQ services, as Garmin Express
//! 7.29.1 uses them.
//!
//! The sign-in itself is Garmin's SSO web page in a browser window; the
//! client only reads the service ticket from the page's navigations and
//! trades it for an OAuth1 token at connectapi. The token signs every later
//! call together with the Express consumer key and secret (see keys.rs). The
//! token does not expire; a 401 means signing in again.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::Sha1;

use crate::keys::GarminKeys;

pub const CONNECT: &str = "https://connectapi.garmin.com";
pub const SERVICES: &str = "https://services.garmin.com";

/// The SSO page Express opens to sign in to Connect for a device.
pub fn sign_in_url(locale: &str) -> String {
    format!("https://sso.garmin.com/mobile/sso/{}/sign-in?clientId=GarminExpress_WIN_ShowLegalTerms", locale.replace('-', "_"))
}

/// The value of a query parameter of `url`, decoded.
pub fn query_param(url: &str, name: &str) -> Option<String> {
    let q = url.split_once('?')?.1.split('#').next()?;
    q.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == name).then(|| decode(v))
    })
}

/// Follows the sign-in page's navigations as Express does: the last
/// `service=` seen and the first `ticket=` (ST-...) give the ticket to trade.
#[derive(Default)]
pub struct TicketWatch {
    service: Option<String>,
    done: bool,
}

impl TicketWatch {
    /// The ticket and its service URL once a navigation carries the ticket.
    pub fn navigated(&mut self, url: &str) -> Option<(String, String)> {
        if let Some(s) = query_param(url, "service") {
            self.service = Some(s);
        }
        let ticket = query_param(url, "ticket").filter(|t| t.starts_with("ST-"))?;
        if self.done {
            return None;
        }
        self.done = true;
        // Without a service parameter the ticket was issued for the page that
        // received it (CAS), i.e. the URL without the ticket.
        let service = self.service.clone().unwrap_or_else(|| strip_param(url, "ticket"));
        Some((ticket, service))
    }
}

fn strip_param(url: &str, name: &str) -> String {
    let Some((base, q)) = url.split_once('?') else { return url.to_string() };
    let rest: Vec<&str> = q.split('&').filter(|kv| kv.split('=').next() != Some(name)).collect();
    if rest.is_empty() { base.to_string() } else { format!("{base}?{}", rest.join("&")) }
}

/// RFC 3986 encoding as OAuth1 wants it (unreserved characters stay).
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The OAuth1 Authorization header (HMAC-SHA1) for a request. The query of
/// `url` and `form` (a form body) are part of the signature, a JSON body is
/// not.
pub fn oauth_header(
    method: &str,
    url: &str,
    form: &[(&str, &str)],
    consumer: (&str, &str),
    token: Option<(&str, &str)>,
    nonce: &str,
    timestamp: u64,
) -> String {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let ts = timestamp.to_string();
    let mut oauth = vec![
        ("oauth_consumer_key", consumer.0.to_string()),
        ("oauth_nonce", nonce.to_string()),
        ("oauth_signature_method", "HMAC-SHA1".to_string()),
        ("oauth_timestamp", ts),
        ("oauth_version", "1.0".to_string()),
    ];
    if let Some((t, _)) = token {
        oauth.push(("oauth_token", t.to_string()));
    }
    let mut params: Vec<(String, String)> = query
        .split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (encode(&decode(k)), encode(&decode(v)))
        })
        .chain(form.iter().map(|(k, v)| (encode(k), encode(v))))
        .chain(oauth.iter().map(|(k, v)| (encode(k), encode(v))))
        .collect();
    params.sort();
    let joined = params.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let text = format!("{}&{}&{}", method.to_ascii_uppercase(), encode(base), encode(&joined));
    let key = format!("{}&{}", encode(consumer.1), encode(token.map(|t| t.1).unwrap_or("")));
    let mut mac = Hmac::<Sha1>::new_from_slice(key.as_bytes()).expect("any key length");
    mac.update(text.as_bytes());
    let sig = crate::updates::base64_encode(&mac.finalize().into_bytes());
    let mut fields: Vec<String> = oauth.iter().map(|(k, v)| format!("{k}=\"{}\"", encode(v))).collect();
    fields.push(format!("oauth_signature=\"{}\"", encode(&sig)));
    format!("OAuth {}", fields.join(", "))
}

fn nonce() -> String {
    use md5::{Digest, Md5};
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut h = Md5::new();
    h.update(format!("{:?}{}{}", SystemTime::now(), std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    hex::encode(h.finalize())
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The Connect token of a signed-in user.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Auth {
    pub token: String,
    pub secret: String,
    /// Shown in the app, e.g. the account's display name.
    pub user: String,
    /// When the sign-in happened (Unix seconds).
    pub at: u64,
}

/// An app of the Connect IQ store as the update check returns it.
#[derive(Debug, Clone, Default)]
pub struct IqItem {
    pub app_id: String,
    pub name: String,
    pub kind: String,
    pub size: u64,
    pub latest_internal_version_number: u64,
    pub latest_version_name: String,
    pub permissions_changed: bool,
}

/// A file waiting for the watch in Connect's device message queue.
#[derive(Debug, Clone, Default)]
pub struct Message {
    pub message_id: u64,
    pub message_type: String,
    pub device_xml_data_type: String,
    pub meta_data: Option<MetaData>,
}

#[derive(Debug, Clone, Default)]
pub struct MetaData {
    pub message_url: String,
    pub absolute: bool,
    pub app_details: Option<AppDetails>,
}

#[derive(Debug, Clone, Default)]
pub struct AppDetails {
    pub id: String,
}

pub fn looks_like_guid(s: &str) -> bool {
    s.len() == 36 && s.chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// The 16 bytes of an app UUID (32 hex digits, as in OUT.BIN) as the GUID
/// string the store uses: the bytes in order, 8-4-4-4-12.
pub fn app_guid(hex32: &str) -> String {
    let h = hex32.to_ascii_lowercase();
    if h.len() != 32 {
        return h;
    }
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// Garmin's preloaded apps (not from the store) start with C0FFEE15-600D.
pub fn is_builtin(hex32: &str) -> bool {
    hex32.to_ascii_lowercase().starts_with("c0ffee15600d")
}

/// Signed calls to connectapi and services.garmin.com.
pub struct Connect {
    keys: GarminKeys,
    auth: Auth,
    locale: String,
}

impl Connect {
    pub fn new(keys: &GarminKeys, auth: &Auth, locale: &str) -> Connect {
        Connect { keys: keys.clone(), auth: auth.clone(), locale: locale.replace('_', "-") }
    }

    fn headers<B>(&self, r: ureq::RequestBuilder<B>, method: &str, url: &str, signed: bool) -> ureq::RequestBuilder<B> {
        let token = signed.then_some((self.auth.token.as_str(), self.auth.secret.as_str()));
        let auth = oauth_header(method, url, &[], (&self.keys.consumer_key, &self.keys.consumer_secret), token, &nonce(), now());
        r.header("Authorization", &auth)
            .header("X-garmin-client-id", &self.keys.client_id)
            .header("Garmin-Client-Name", "express")
            .header("Garmin-Client-Version", "7.29.1.0")
            .header("Garmin-Client-Platform", "WINDOWS")
            .header("Accept-Language", &self.locale)
    }

    fn get(&self, url: &str) -> Result<ureq::http::Response<ureq::Body>> {
        let r = self.headers(ureq::get(url), "GET", url, true).header("Accept", "application/json").call();
        r.map_err(|e| status_error(e, url))
    }

    fn post_json(&self, url: &str, body: &Value) -> Result<ureq::http::Response<ureq::Body>> {
        let r = self
            .headers(ureq::post(url), "POST", url, true)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(&serde_json::to_vec(body)?[..]);
        r.map_err(|e| status_error(e, url))
    }

    fn json<T: serde::de::DeserializeOwned>(mut r: ureq::http::Response<ureq::Body>, what: &str) -> Result<T> {
        let b = r.body_mut().with_config().limit(32 << 20).read_to_vec()?;
        serde_json::from_slice(&b).with_context(|| format!("{what}: reply"))
    }

    /// The reply of a service that can answer without one.
    fn optional_json(mut r: ureq::http::Response<ureq::Body>, what: &str) -> Result<Value> {
        let kind = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let b = r.body_mut().with_config().limit(32 << 20).read_to_vec().with_context(|| format!("{what}: reply"))?;
        optional_reply(&kind, &b).with_context(|| format!("{what}: reply"))
    }

    /// Trades a service ticket from the sign-in page for a Connect token.
    pub fn sign_in(keys: &GarminKeys, ticket: &str, service: &str, locale: &str) -> Result<Auth> {
        if !keys.has_oauth() {
            bail!("Garmin's service keys are missing: import them in Settings first");
        }
        let url = format!("{CONNECT}/oauth-service/oauth/preauthorized?ticket={}&login-url={}", encode(ticket), encode(service));
        let c = Connect::new(keys, &Auth::default(), locale);
        let mut r = c.headers(ureq::get(&url), "GET", &url, false).call().map_err(|e| status_error(e, "sign-in"))?;
        let body = r.body_mut().read_to_string()?;
        let token = query_param(&format!("?{body}"), "oauth_token").context("no token in the sign-in reply")?;
        let secret = query_param(&format!("?{body}"), "oauth_token_secret").context("no token secret in the sign-in reply")?;
        let mut auth = Auth { token, secret, user: String::new(), at: now() };
        auth.user = Connect::new(keys, &auth, locale).account_name()?;
        Ok(auth)
    }

    /// The name to show for the account. Connect's displayName can be a
    /// GUID, so the full name and the user name come first.
    pub fn account_name(&self) -> Result<String> {
        let p: Value = Self::json(self.get(&format!("{CONNECT}/userprofile-service/userprofile/userProfileBase"))?, "profile")?;
        Ok(["fullName", "userName", "displayName"]
            .iter()
            .filter_map(|k| p[*k].as_str().filter(|s| !s.is_empty() && !looks_like_guid(s)).map(String::from))
            .next()
            .unwrap_or_else(|| "Garmin account".into()))
    }

    /// Whether the watch is registered to this account in Connect.
    pub fn registered(&self, unit_id: &str) -> Result<bool> {
        let url = format!("{CONNECT}/device-service/deviceregistration/device/name/{unit_id}");
        match self.get(&url) {
            Ok(_) => Ok(true),
            Err(e) if e.downcast_ref::<HttpStatus>().is_some_and(|s| matches!(s.0, 403 | 404)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Registers the watch to this account (the raw GarminDevice.xml). A
    /// watch the account had retired stays retired until it is set to active.
    pub fn register(&self, device_xml: &str) -> Result<()> {
        let url = format!("{CONNECT}/device-service/deviceregistration/device");
        let r = self
            .headers(ureq::post(&url), "POST", &url, true)
            .header("Content-Type", "application/xml")
            .header("Accept", "application/json")
            .send(device_xml.as_bytes());
        match r {
            Ok(r) => {
                if retired(&Self::optional_json(r, "register")?) {
                    self.set_active(device_xml)?;
                }
                Ok(())
            }
            Err(ureq::Error::StatusCode(409)) => bail!("the watch is registered to another Garmin account"),
            Err(e) => Err(status_error(e, "register")),
        }
    }

    fn set_active(&self, device_xml: &str) -> Result<()> {
        let url = format!("{CONNECT}/device-service/deviceregistration/device/status/{}", crate::device_xml::DeviceXml::parse(device_xml)?.unit_id);
        self.headers(ureq::put(&url), "PUT", &url, true)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(&serde_json::to_vec(&json!({ "deviceStatus": "active" }))?[..])
            .map_err(|e| status_error(e, "set the watch active"))?;
        Ok(())
    }

    /// Newer versions of the installed store apps, `apps` as (UUID hex,
    /// OUT.BIN version). `sku` is the Model/PartNumber of GarminDevice.xml.
    pub fn iq_updates(&self, sku: &str, apps: &[(String, u64)]) -> Result<Vec<IqItem>> {
        if apps.is_empty() {
            return Ok(vec![]);
        }
        let list: Vec<Value> = apps.iter().map(|(u, v)| json!({ "appId": app_guid(u), "internalVersionNumber": v })).collect();
        let body = json!({ "apps": list, "deviceSKU": sku, "locale": self.locale });
        let v: Value = Self::json(self.post_json(&format!("{SERVICES}/express/appstore/rest/apps/updates"), &body)?, "app updates")?;
        store_items(&v).context("app updates")
    }

    /// Asks Garmin to send these app versions to the watch; they then wait in
    /// the device message queue.
    pub fn iq_install(&self, unit_id: &str, apps: &[(String, u64)]) -> Result<()> {
        let list: Vec<Value> = apps.iter().map(|(g, v)| json!({ "appId": g, "internalVersionNumber": v })).collect();
        let unit: u64 = unit_id.parse().context("unit id")?;
        let r: Value = Self::json(
            self.post_json(&format!("{SERVICES}/express/appstore/rest/apps/installApps"), &json!({ "apps": list, "unitId": unit }))?,
            "install apps",
        )?;
        all_queued(&r)
    }

    pub fn messages(&self, unit_id: &str) -> Result<Vec<Message>> {
        let v: Value = Self::json(self.get(&format!("{CONNECT}/device-service/devicemessage/messages?device_id={unit_id}"))?, "device messages")?;
        queue(&v).context("device messages")
    }

    /// The file of a message; None when there is nothing to write.
    pub fn download(&self, m: &MetaData) -> Result<Option<Vec<u8>>> {
        let url = address(m)?;
        let r = self.headers(ureq::get(&url), "GET", &url, true).header("Accept", "application/octet-stream, application/json, */*").call();
        match r {
            Ok(mut r) if r.status() == 204 => {
                let _ = r.body_mut().read_to_vec();
                Ok(None)
            }
            Ok(mut r) => Ok(Some(r.body_mut().with_config().limit(256 << 20).read_to_vec()?)),
            Err(ureq::Error::StatusCode(404)) => Ok(None),
            Err(e) => Err(status_error(e, "download")),
        }
    }

    /// Marks a message as received, so Garmin does not send it again.
    pub fn ack(&self, message_id: u64) -> Result<()> {
        let url = format!("{CONNECT}/device-service/devicemessage/message/{message_id}?status=received");
        self.headers(ureq::post(&url), "POST", &url, true)
            .header("X-HTTP-Method-Override", "PUT")
            .send_empty()
            .map_err(|e| status_error(e, "ack"))?;
        Ok(())
    }
}

impl Connect {
    /// Which of the activities a watch recorded Connect has, by FIT
    /// time_created: Some(activity id) when it has it, None when it does not.
    /// `unit_id` is the watch that recorded them (fit::Summary::recorded_by),
    /// as Connect does not find them under another watch they were copied to.
    pub fn activity_matches(&self, unit_id: &str, created: &[u32]) -> Result<std::collections::HashMap<u32, Option<u64>>> {
        let mut ids: Vec<u32> = created.to_vec();
        ids.sort();
        ids.dedup();
        let mut out = std::collections::HashMap::new();
        // Express sends every id in one query; long lists go in parts.
        for chunk in ids.chunks(50) {
            let q: String = std::iter::once(format!("deviceId={unit_id}")).chain(chunk.iter().map(|i| format!("externalIds={i}"))).collect::<Vec<_>>().join("&");
            let url = format!("{CONNECT}/activity-search-service-1.2/json/matchesByDeviceId?{q}");
            let r = self
                .headers(ureq::post(&url), "POST", &url, true)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .header("Accept", "application/json")
                .send(q.as_bytes())
                .map_err(|e| status_error(e, "activity matches"))?;
            let v: Value = Self::json(r, "activity matches")?;
            out.extend(chunk.iter().map(|i| (*i, matched(&v, *i))));
        }
        Ok(out)
    }

    /// Where Garmin wants a device's files uploaded, per FIT data type name
    /// (e.g. FIT_TYPE_4 for activities): (url, signed).
    pub fn upload_locations(&self, unit_id: &str, client_guid: &str) -> Result<Vec<(String, String, bool)>> {
        let url = format!(
            "https://omt.garmin.com/UploadConfigurationService/UnitUploadSettings/{unit_id}?clientId={}&enforceConsent=False",
            self.keys.upload_client_id
        );
        let r = ureq::get(&url)
            .header("Garmin-Client-Guid", client_guid)
            .header("Garmin-Client-Name", "express")
            .header("Accept", "application/json")
            .call()
            .map_err(|e| status_error(e, "upload settings"))?;
        Ok(locations(&Self::json(r, "upload settings")?))
    }

    /// Connect takes a file first and turns it into an activity afterwards;
    /// until then it answers that it does not have the activity. As Express,
    /// this asks at the interval Connect gives while the answer is 202, for
    /// 30 s at most. The file is uploaded either way.
    fn wait_until_processed(&self, at: &str, wait: Duration) {
        let end = Instant::now() + Duration::from_secs(30);
        while Instant::now() + wait < end {
            std::thread::sleep(wait);
            if !self.get(at).is_ok_and(|r| r.status() == 202) {
                return;
            }
        }
    }

    /// Uploads one file. Ok(true) when Connect took it, Ok(false) when it
    /// already had it.
    pub fn upload(&self, url: &str, signed: bool, data: &[u8]) -> Result<bool> {
        // Express signs only the locations that require it.
        let req = if signed { self.headers(ureq::post(url), "POST", url, true) } else { ureq::post(url).header("X-garmin-client-id", &self.keys.client_id) };
        let r = req.header("Content-Type", "application/octet-stream").header("Accept", "application/json").send(data);
        match r {
            Ok(r) => {
                let taken_in = (r.status() == 202).then(|| processing(r.headers())).flatten();
                let v = Self::optional_json(r, "upload")?;
                let dup = already_there(&v)?;
                if let (false, Some((at, wait))) = (dup, taken_in) {
                    self.wait_until_processed(&at, wait);
                }
                Ok(!dup)
            }
            Err(ureq::Error::StatusCode(409)) => Ok(false),
            Err(e) => Err(status_error(e, "upload")),
        }
    }
}

/// The id of the activity Connect matched to a time_created, which it
/// writes as a string ("10000000000").
fn matched(v: &Value, created: u32) -> Option<u64> {
    let id = &v["matches"][created.to_string()]["match"]["activityId"];
    id.as_u64().or_else(|| id.as_str()?.parse().ok())
}

/// The member `name` of a JSON object, whatever its case: the upload
/// configuration service writes DataTypes, the Connect services dataTypes.
fn member<'a>(v: &'a Value, name: &str) -> &'a Value {
    v.as_object().and_then(|o| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(name))).map_or(&Value::Null, |(_, v)| v)
}

/// A text member; "" when it is absent or null.
fn text(v: &Value, name: &str) -> Result<String> {
    match member(v, name) {
        Value::Null => Ok(String::new()),
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        _ => bail!("{name} is not a text"),
    }
}

/// A number member, also one written as a string; None when it is absent or
/// null.
fn number(v: &Value, name: &str) -> Result<Option<u64>> {
    let m = member(v, name);
    if m.is_null() {
        return Ok(None);
    }
    m.as_u64().or_else(|| m.as_str()?.trim().parse().ok()).map(Some).with_context(|| format!("{name} is not a number"))
}

/// A yes or no member; no when it is absent or null.
fn flag(v: &Value, name: &str) -> Result<bool> {
    match member(v, name) {
        Value::Null => Ok(false),
        Value::Bool(b) => Ok(*b),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Ok(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Ok(false),
        _ => bail!("{name} is not true or false"),
    }
}

/// An app id as `app_guid` writes it, whatever the case and the dashes.
fn same_guid(id: &str) -> String {
    let hex = id.replace(['-', '{', '}'], "");
    if hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        app_guid(&hex)
    } else {
        id.to_string()
    }
}

/// The messages in the reply of the device message queue. Members can be
/// null (a file which is no app has no app details); a reply that cannot be
/// read is an error, not an empty queue.
fn queue(v: &Value) -> Result<Vec<Message>> {
    if !v.is_object() {
        bail!("the reply is not an object");
    }
    let list = match member(v, "messages") {
        Value::Null => return Ok(vec![]),
        m => m.as_array().context("messages is not a list")?,
    };
    list.iter()
        .map(|m| {
            let meta = member(m, "metaData");
            let app = member(meta, "appDetails");
            Ok(Message {
                message_id: number(m, "messageId")?.context("a message without messageId")?,
                message_type: text(m, "messageType")?,
                device_xml_data_type: text(m, "deviceXmlDataType")?,
                meta_data: if meta.is_null() {
                    None
                } else {
                    Some(MetaData {
                        message_url: text(meta, "messageUrl")?,
                        absolute: flag(meta, "absolute")?,
                        app_details: if app.is_null() { None } else { Some(AppDetails { id: same_guid(&text(app, "id")?) }) },
                    })
                },
            })
        })
        .collect()
}

/// The apps in the reply of the store's update check. An entry without an
/// app id or a version is an error: it would read as "no update".
fn store_items(v: &Value) -> Result<Vec<IqItem>> {
    v.as_array()
        .context("the reply is not a list")?
        .iter()
        .map(|i| {
            Ok(IqItem {
                app_id: same_guid(&text(i, "appId")?),
                name: text(i, "name")?,
                kind: text(i, "type")?,
                // Only shown.
                size: number(i, "size").ok().flatten().unwrap_or(0),
                latest_internal_version_number: number(i, "latestInternalVersionNumber")?.context("an app without latestInternalVersionNumber")?,
                latest_version_name: text(i, "latestVersionName")?,
                permissions_changed: flag(i, "permissionsChanged")?,
            })
        })
        .map(|i| i.and_then(|i| if i.app_id.is_empty() { bail!("an app without appId") } else { Ok(i) }))
        .collect()
}

/// Whether the store queued every app it was asked to install.
fn all_queued(v: &Value) -> Result<()> {
    for s in v.as_array().context("install apps: the reply is not a list")? {
        if number(s, "status").ok().flatten() != Some(200) {
            bail!("Garmin refused {}: status {}", member(s, "appId"), member(s, "status"));
        }
    }
    Ok(())
}

/// Where the file of a message is.
fn address(m: &MetaData) -> Result<String> {
    if m.message_url.is_empty() {
        bail!("Garmin's message has no address for its file");
    }
    Ok(if m.absolute || m.message_url.starts_with("http") {
        m.message_url.clone()
    } else {
        format!("{CONNECT}/{}", m.message_url.trim_start_matches('/'))
    })
}

/// The upload places in the reply of the upload configuration service.
fn locations(v: &Value) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for t in member(v, "dataTypes").as_array().into_iter().flatten() {
        for l in member(t, "uploadLocations").as_array().into_iter().flatten() {
            if let Some(u) = member(l, "url").as_str() {
                out.push((member(t, "dataTypeName").as_str().unwrap_or("").to_string(), u.to_string(), member(l, "requiresAuthentication").as_bool().unwrap_or(true)));
            }
        }
    }
    out
}

/// A reply as JSON; null when it is empty or something else than JSON. JSON
/// that cannot be read is an error, as it can hold a refusal.
fn optional_reply(content_type: &str, body: &[u8]) -> Result<Value> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    match serde_json::from_slice(body) {
        Err(e) if content_type.to_ascii_lowercase().contains("json") => Err(e.into()),
        r => Ok(r.unwrap_or_default()),
    }
}

/// Whether the reply to a registration says that the watch is retired.
fn retired(v: &Value) -> bool {
    member(v, "deviceStatus").as_str() == Some("retired")
}

/// Whether the reply to an upload says that Connect already had the file
/// (failure codes 202 and 408). Any other failure is an error, also next to
/// one of these.
fn already_there(v: &Value) -> Result<bool> {
    let fails = member(member(v, "detailedImportResult"), "failures").as_array().map_or(&[][..], |f| f);
    let mut dup = false;
    for m in fails.iter().flat_map(|f| member(f, "messages").as_array().into_iter().flatten()) {
        if !matches!(number(m, "code"), Ok(Some(202 | 408))) {
            return Err(Refused(member(m, "content").as_str().unwrap_or("no reason given").to_string()).into());
        }
        dup = true;
    }
    if !fails.is_empty() && !dup {
        return Err(Refused("no reason given".into()).into());
    }
    Ok(dup)
}

/// Where Connect says how far an activity it accepted is, and how long to
/// wait between two questions.
fn processing(h: &ureq::http::HeaderMap) -> Option<(String, Duration)> {
    let at = h.get("location")?.to_str().ok().filter(|l| l.contains("activity-service"))?;
    let ms = h.get("location-in-milliseconds").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).filter(|ms| *ms > 0).unwrap_or(1000);
    Some((at.to_string(), Duration::from_millis(ms)))
}

/// Connect refused the file itself, so that another one may still go.
#[derive(Debug)]
pub struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Connect did not take the file: {}", self.0)
    }
}

impl std::error::Error for Refused {}

/// Whether an error of `upload` is about the one file: a refusal in the reply
/// or a status Express counts as one (400, 406, 413 and 415).
pub fn about_the_file(e: &anyhow::Error) -> bool {
    e.is::<Refused>() || matches!(e.downcast_ref::<HttpStatus>(), Some(HttpStatus(400 | 406 | 413 | 415, _)))
}

/// An HTTP status from a Garmin service (401 means signing in again).
#[derive(Debug)]
pub struct HttpStatus(pub u16, pub String);

impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            401 => write!(f, "{}: Garmin did not accept the sign-in, sign in again", self.1),
            s => write!(f, "{}: HTTP {s}", self.1),
        }
    }
}

impl std::error::Error for HttpStatus {}

fn status_error(e: ureq::Error, what: &str) -> anyhow::Error {
    let what = what.split('?').next().unwrap_or(what).to_string();
    match e {
        ureq::Error::StatusCode(s) => HttpStatus(s, what).into(),
        e => anyhow::Error::from(e).context(what),
    }
}

/// Where the token is kept: GarminSyncData/garmin-auth.bin, encrypted with
/// Windows DPAPI for the current user, so a copy of the folder does not carry
/// a usable token to another account or PC. On macOS it is in the user's
/// login Keychain instead (service GarminSync, account garmin-auth).
#[cfg(not(target_os = "macos"))]
fn auth_file() -> Result<std::path::PathBuf> {
    Ok(crate::paths::data_dir()?.join("garmin-auth.bin"))
}

#[cfg(not(target_os = "macos"))]
pub fn load_auth() -> Option<Auth> {
    let b = std::fs::read(auth_file().ok()?).ok()?;
    serde_json::from_slice(&unprotect(&b).ok()?).ok()
}

#[cfg(not(target_os = "macos"))]
pub fn save_auth(a: &Auth) -> Result<()> {
    std::fs::write(auth_file()?, protect(&serde_json::to_vec(a)?)?).context("garmin-auth.bin")
}

#[cfg(not(target_os = "macos"))]
pub fn sign_out() -> Result<()> {
    match std::fs::remove_file(auth_file()?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(target_os = "macos")]
const KEYCHAIN: (&str, &str) = ("GarminSync", "garmin-auth");

#[cfg(target_os = "macos")]
pub fn load_auth() -> Option<Auth> {
    let b = security_framework::passwords::get_generic_password(KEYCHAIN.0, KEYCHAIN.1).ok()?;
    serde_json::from_slice(&b).ok()
}

#[cfg(target_os = "macos")]
pub fn save_auth(a: &Auth) -> Result<()> {
    security_framework::passwords::set_generic_password(KEYCHAIN.0, KEYCHAIN.1, &serde_json::to_vec(a)?).context("Keychain")
}

#[cfg(target_os = "macos")]
pub fn sign_out() -> Result<()> {
    match security_framework::passwords::delete_generic_password(KEYCHAIN.0, KEYCHAIN.1) {
        // errSecItemNotFound: not signed in
        Err(e) if e.code() != -25300 => Err(anyhow::Error::new(e).context("Keychain")),
        _ => Ok(()),
    }
}

#[cfg(windows)]
fn dpapi(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::*;
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if encrypt {
            CryptProtectData(&input, windows::core::w!("GarminSync"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        Ok(v)
    }
}

#[cfg(windows)]
fn protect(b: &[u8]) -> Result<Vec<u8>> {
    dpapi(b, true)
}

#[cfg(windows)]
fn unprotect(b: &[u8]) -> Result<Vec<u8>> {
    dpapi(b, false)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn protect(_: &[u8]) -> Result<Vec<u8>> {
    bail!("the sign-in is kept only on Windows (DPAPI)")
}

#[cfg(not(any(windows, target_os = "macos")))]
fn unprotect(_: &[u8]) -> Result<Vec<u8>> {
    bail!("the sign-in is kept only on Windows (DPAPI)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_the_rfc5849_example() {
        // RFC 5849 section 1.2 (the photos.example.net request).
        let h = oauth_header(
            "GET",
            "http://photos.example.net/photos?file=vacation.jpg&size=original",
            &[],
            ("dpf43f3p2l4k3l03", "kd94hf93k423kf44"),
            Some(("nnch734d00sl2jdk", "pfkkdhi9sl3r4s00")),
            "kllo9940pd9333jh",
            1191242096,
        );
        assert!(h.contains("oauth_signature=\"tR3%2BTy81lMeYAr%2FFid0kMTYa%2FWM%3D\""), "{h}");
    }

    #[test]
    fn finds_the_ticket_and_its_service() {
        let mut w = TicketWatch::default();
        assert!(w.navigated("https://sso.garmin.com/mobile/sso/en_GB/sign-in?clientId=X&service=https%3A%2F%2Fa.example%2Fdone").is_none());
        let (t, s) = w.navigated("https://a.example/done?ticket=ST-123-abc").unwrap();
        assert_eq!((t.as_str(), s.as_str()), ("ST-123-abc", "https://a.example/done"));
        assert!(w.navigated("https://a.example/done?ticket=ST-123-abc").is_none());
        let mut w = TicketWatch::default();
        let (_, s) = w.navigated("https://b.example/end?x=1&ticket=ST-9").unwrap();
        assert_eq!(s, "https://b.example/end?x=1");
    }

    #[test]
    fn reads_the_upload_places_as_the_service_writes_them() {
        // The service's own spelling, in capitals, and the one of Connect.
        let v = serde_json::json!({"DataTypes": [
            {"DataTypeName": "FIT_TYPE_4", "ExpectedSources": [], "ShouldDelete": false, "UploadLocations": [
                {"RequiresAuthentication": true, "RequiresUserConsent": false, "Url": "https://a.example/upload/activity", "RequiredConsentTypes": [], "AuthenticationType": 2}]},
            {"DataTypeName": "KPI", "UploadLocations": [{"RequiresAuthentication": false, "Url": "https://a.example/kpi"}]}
        ], "UnitTypeName": "fitness"});
        let want = [("FIT_TYPE_4", "https://a.example/upload/activity", true), ("KPI", "https://a.example/kpi", false)];
        let got = locations(&v);
        assert_eq!(got.iter().map(|(t, u, s)| (t.as_str(), u.as_str(), *s)).collect::<Vec<_>>(), want);
        let v = serde_json::json!({"dataTypes": [{"dataTypeName": "FIT_TYPE_4", "uploadLocations": [{"url": "https://a.example/x", "requiresAuthentication": true}]}]});
        assert_eq!(locations(&v).len(), 1);
    }

    #[test]
    fn reads_the_matches_as_connect_writes_them() {
        let v = serde_json::json!({"matches": {"1000000001": {"match": {"activityId": "10000000000"}}, "1000000002": {"match": {"activityId": 7}}, "1000000003": {"isNew": true}}});
        assert_eq!([1_000_000_001, 1_000_000_002, 1_000_000_003, 1_000_000_004].map(|i| matched(&v, i)), [Some(10_000_000_000), Some(7), None, None]);
    }

    #[test]
    fn waits_only_for_an_activity() {
        let mut h = ureq::http::HeaderMap::new();
        assert!(processing(&h).is_none());
        h.insert("location", "https://a.example/activity-service/activity/status/1/2".parse().unwrap());
        assert_eq!(processing(&h).unwrap().1, Duration::from_millis(1000));
        h.insert("location-in-milliseconds", "250".parse().unwrap());
        assert_eq!(processing(&h).unwrap().1, Duration::from_millis(250));
        // No time to wait would ask without a pause.
        h.insert("location-in-milliseconds", "0".parse().unwrap());
        assert_eq!(processing(&h).unwrap().1, Duration::from_millis(1000));
        h.insert("location", "https://a.example/other".parse().unwrap());
        assert!(processing(&h).is_none());
    }

    #[test]
    fn reads_the_queue_with_null_members() {
        let v = serde_json::json!({"serviceHost": null, "messages": [
            {"messageId": 1, "messageType": "courses", "deviceXmlDataType": null, "metaData": null},
            {"messageId": "2", "messageType": null, "deviceXmlDataType": "FIT_TYPE_6", "metaData": {"messageUrl": "a/2", "absolute": null, "appDetails": null}},
            {"MessageId": 3, "MessageType": "app", "DeviceXmlDataType": "IQWatchApps", "MetaData":
                {"MessageUrl": "https://a.example/3", "Absolute": true, "AppDetails": {"Id": "4FE33CE0112233445566778899AABBCC"}}}
        ]});
        let q = queue(&v).unwrap();
        assert_eq!(q.iter().map(|m| m.message_id).collect::<Vec<_>>(), [1, 2, 3]);
        assert!(q[0].meta_data.is_none());
        let m = q[2].meta_data.as_ref().unwrap();
        assert!(m.absolute);
        assert_eq!(m.app_details.as_ref().unwrap().id, "4fe33ce0-1122-3344-5566-778899aabbcc");
    }

    #[test]
    fn an_unreadable_queue_is_not_an_empty_one() {
        assert!(queue(&serde_json::json!({"messages": null})).unwrap().is_empty());
        assert!(queue(&serde_json::json!({"messages": "later"})).is_err());
        assert!(queue(&serde_json::json!({"messages": [{"messageId": {}}]})).is_err());
        assert!(queue(&serde_json::json!([])).is_err());
    }

    #[test]
    fn a_message_without_an_address_is_an_error() {
        assert!(address(&MetaData::default()).is_err());
        let m = MetaData { message_url: "/a/2".into(), ..Default::default() };
        assert_eq!(address(&m).unwrap(), format!("{CONNECT}/a/2"));
    }

    #[test]
    fn reads_the_store_items_in_any_spelling() {
        let id = "4fe33ce0-1122-3344-5566-778899aabbcc";
        let v = serde_json::json!([
            {"appId": id, "name": null, "type": "watch-app", "size": -1, "latestInternalVersionNumber": "12", "latestVersionName": null, "permissionsChanged": null},
            {"AppId": "4FE33CE0112233445566778899AABBCC", "Name": "Clock", "Type": 1, "Size": 5, "LatestInternalVersionNumber": 13, "LatestVersionName": "1.3", "PermissionsChanged": true}
        ]);
        let i = store_items(&v).unwrap();
        assert_eq!(i.iter().map(|i| (i.app_id.as_str(), i.latest_internal_version_number, i.size, i.permissions_changed)).collect::<Vec<_>>(), [(id, 12, 0, false), (id, 13, 5, true)]);
        assert!(store_items(&serde_json::json!([])).unwrap().is_empty());
        assert!(store_items(&serde_json::json!([{"appId": id}])).is_err());
        assert!(store_items(&serde_json::json!([{"latestInternalVersionNumber": 1}])).is_err());
    }

    #[test]
    fn reads_the_install_status_in_any_spelling() {
        assert!(all_queued(&serde_json::json!([{"appId": "a", "status": 200}, {"AppId": "b", "Status": "200"}])).is_ok());
        assert!(all_queued(&serde_json::json!([{"appId": "a", "status": 200}, {"appId": "b", "status": 404}])).is_err());
        assert!(all_queued(&serde_json::json!([{"appId": "a"}])).is_err());
    }

    #[test]
    fn only_a_duplicate_is_already_there() {
        let reply = |m: Value| serde_json::json!({"detailedImportResult": {"successes": [], "failures": [{"messages": m}]}});
        assert!(!already_there(&Value::Null).unwrap());
        assert!(!already_there(&serde_json::json!({"detailedImportResult": {"failures": []}})).unwrap());
        assert!(already_there(&reply(serde_json::json!([{"code": 202, "content": "Duplicate"}]))).unwrap());
        assert!(already_there(&reply(serde_json::json!([{"code": "408", "content": "Duplicate"}]))).unwrap());
        let e = already_there(&reply(serde_json::json!([{"code": 202, "content": "Duplicate"}, {"code": 500, "content": "Broken file"}]))).unwrap_err();
        assert!(e.to_string().contains("Broken file"), "{e}");
        assert!(about_the_file(&e));
        for (status, file) in [(400, true), (413, true), (401, false), (412, false), (500, false)] {
            assert_eq!(about_the_file(&HttpStatus(status, "upload".into()).into()), file, "{status}");
        }
        assert!(already_there(&reply(serde_json::json!([]))).is_err());
    }

    #[test]
    fn a_broken_reply_is_not_an_empty_one() {
        assert!(optional_reply("application/json", b"").unwrap().is_null());
        assert!(optional_reply("text/plain", b"OK").unwrap().is_null());
        assert_eq!(optional_reply("application/json;charset=UTF-8", b"{\"a\": 1}").unwrap()["a"], 1);
        assert!(optional_reply("application/json;charset=UTF-8", b"{\"detailedImportResult\": {\"fail").is_err());
    }

    #[test]
    fn sees_a_retired_watch_in_the_registration() {
        assert!(retired(&serde_json::json!({"unitId": 1, "deviceStatus": "retired"})));
        assert!(!retired(&serde_json::json!({"unitId": 1, "deviceStatus": "active"})));
        assert!(!retired(&serde_json::json!({"unitId": 1, "deviceStatus": null})));
        assert!(!retired(&Value::Null));
    }

    #[test]
    fn formats_app_guids() {
        assert_eq!(app_guid("4FE33CE0112233445566778899AABBCC"), "4fe33ce0-1122-3344-5566-778899aabbcc");
        assert!(is_builtin("C0FFEE15600D200A0000000000000000"));
        assert!(looks_like_guid("01234567-89ab-cdef-0123-456789abcdef"));
        assert!(!looks_like_guid("Mihai"));
        assert_eq!(decode("a%2Fb+c"), "a/b c");
    }
}

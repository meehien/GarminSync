#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! GarminSync desktop app (Windows only): the same core as the CLI behind a
//! frameless Tauri window. Long jobs run on worker threads and report through
//! "progress" events. The device list is pushed as "devices" whenever Windows
//! reports a change, and "apps" when a watched app folder changes.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use garminsync_core::device_xml::DeviceXml;
use garminsync_core::mtp;
use garminsync_core::{ciq, connect, paths, updates};

#[derive(Serialize, Clone)]
struct Devices {
    watches: Vec<Watch>,
    /// Garmin devices connected in Garmin USB mode: the app cannot reach them
    /// until the watch is switched to MTP.
    garmin_mode: usize,
    /// Watches seen before which are not connected now.
    known: Vec<Known>,
}

#[derive(Serialize, Clone)]
struct Watch {
    id: String,
    name: String,
    serial: String,
}

/// A watch remembered in settings.json so that it is shown while it is away.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct Known {
    serial: String,
    name: String,
    last_seen: u64,
}

#[derive(Serialize)]
struct Info {
    description: String,
    part_number: String,
    software: String,
    capacity: Option<u64>,
    free: Option<u64>,
    parts: usize,
}

#[derive(Serialize, Clone)]
struct UpdateList {
    offers: Vec<updates::Offer>,
    /// "universal", or the service's map type when GarminSync can not update
    /// this watch's maps yet.
    maps: String,
    /// Why the Connect IQ apps were not checked (not signed in, or the
    /// error), empty when they were.
    apps_note: String,
    /// Why the maps were not checked (the map service's error), empty when
    /// they were.
    maps_note: String,
    /// Whether the watch is registered in Garmin Connect, which only the
    /// Connect IQ updates need (None: not asked, as there are none).
    registered: Option<bool>,
    /// Offers to install without asking: files the installed maps need
    /// that are missing and were not put back before.
    auto_repair: Vec<String>,
    /// How many Connect IQ store apps were checked.
    apps_checked: usize,
}

fn lang_of(st: &State<'_, AppState>) -> String {
    st.settings.lock().unwrap().language.clone().unwrap_or_else(|| "en_GB".into())
}

/// The signed-in Connect client, or why there is none.
fn connect(lang: &str) -> Result<connect::Connect, String> {
    let keys = garminsync_core::keys::load();
    if !keys.has_oauth() {
        return Err("Garmin's service keys are missing: import them in Settings".into());
    }
    let auth = connect::load_auth().ok_or("not signed in to Garmin (Settings)")?;
    Ok(connect::Connect::new(&keys, &auth, lang))
}

/// The installed Connect IQ store apps (UUID hex, OUT.BIN version, name).
fn store_apps(dev: &mtp::Device) -> Result<Vec<(String, u64, String)>, String> {
    let out = dev.read_path("GARMIN/Apps/OUT.BIN").map_err(err)?;
    Ok(garminsync_core::installed::entries(&out)
        .map_err(err)?
        .into_iter()
        .filter(|e| e.ciq && !connect::is_builtin(&e.uuid))
        .map(|e| (e.uuid, e.version, e.name))
        .collect())
}

/// Newer versions of the watch's store apps, as offers.
/// The Connect IQ updates of the watch, how many store apps were checked,
/// and whether the watch is registered to the account (only asked when
/// there are updates: installing them needs it, checking does not).
fn app_offers(dev: &mtp::Device, xml: &DeviceXml, lang: &str) -> Result<(Vec<updates::Offer>, usize, Option<bool>), String> {
    let conn = connect(lang)?;
    let apps = store_apps(dev)?;
    let list: Vec<(String, u64)> = apps.iter().map(|(u, v, _)| (u.clone(), *v)).collect();
    let items = conn.iq_updates(&xml.part_number, &list).map_err(err)?;
    let offers = items
        .into_iter()
        .filter_map(|i| {
            let (_, v, name) = apps.iter().find(|(u, _, _)| connect::app_guid(u) == i.app_id.to_ascii_lowercase())?;
            (i.latest_internal_version_number != 0 && i.latest_internal_version_number != *v).then(|| updates::Offer {
                key: format!("app:{}", i.app_id.to_ascii_lowercase()),
                map: false,
                name: if i.name.is_empty() { name.clone() } else { i.name.clone() },
                part: "Connect IQ".into(),
                installed: Some(v.to_string()),
                offered: i.latest_version_name.clone(),
                action: updates::Action::Update,
                size: i.size,
                target: String::new(),
                notes: if i.permissions_changed { vec!["This version asks for new permissions.".into()] } else { vec![] },
                removable: false,
                info: None,
                needed_by: vec![],
                missing: false,
                shares_with: vec![],
            })
        })
        .collect::<Vec<_>>();
    let registered = if offers.is_empty() { None } else { conn.registered(&xml.unit_id).ok() };
    Ok((offers, apps.len(), registered))
}

#[derive(Serialize, Clone)]
struct Progress {
    job: String,
    stage: String,
    part: String,
    done: u64,
    total: u64,
    message: String,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct Settings {
    backup_folder: Option<String>,
    language: Option<String>,
    app_folders: Vec<String>,
    known: Vec<Known>,
    window: Option<Place>,
    activity_folder: Option<String>,
    auto_save_activities: bool,
    /// What GarminSync installed, by app UUID, so that a changed build in a
    /// folder can be offered as an update.
    installed_builds: std::collections::HashMap<String, InstalledBuild>,
    /// Files the maps need that GarminSync put back by itself, as
    /// "<unit id>|<offer key>". A file is put back automatically only once, so
    /// that GarminSync and the watch do not undo each other; the entry goes
    /// when the file is on the watch again.
    auto_repaired: Vec<String>,
    /// Activities put back on a watch from the activity folder, as
    /// "<unit id>|<file name>".
    restored: Vec<String>,
    /// GarminSync's own installation id for Garmin's upload settings
    /// (Express sends its installation GUID).
    client_guid: String,
    /// Serials of connected watches removed from the list: they stay out of
    /// it until they are unplugged, and come back at the next connection.
    hidden: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct InstalledBuild {
    md5: String,
    size: u64,
    path: String,
    at: u64,
}

/// Where the window was on its monitor, in logical pixels (physical pixels
/// divided by the monitor's scale), so that the same place and size can be
/// used on another monitor with another scale.
#[derive(Serialize, Deserialize, Clone, Copy, Default)]
#[serde(default)]
struct Place {
    /// Offset of the window from the top left corner of its monitor.
    dx: f64,
    dy: f64,
    width: f64,
    height: f64,
    maximized: bool,
}

struct AppState {
    data: Result<PathBuf, String>,
    settings: Mutex<Settings>,
    _watch: Mutex<Option<mtp::DeviceWatch>>,
    folders: Mutex<Option<notify::RecommendedWatcher>>,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn save(st: &AppState, s: &Settings) -> Result<(), String> {
    let p = st.data.clone()?.join("settings.json");
    std::fs::write(&p, serde_json::to_vec_pretty(s).map_err(err)?).map_err(err)
}

fn emit(app: &AppHandle, job: &str, stage: &str, part: &str, done: u64, total: u64, message: &str) {
    let _ = app.emit(
        "progress",
        Progress { job: job.into(), stage: stage.into(), part: part.into(), done, total, message: message.into() },
    );
}

/// What identifies a watch: the serial number in a WPD device id
/// (usb#vid_091e&pid_535b#<serial>#{...}), or the product of a USB drive.
fn serial_of(id: &str) -> String {
    mtp::watch_key(id)
}

/// Removes a watch from the list: GarminSync forgets it, and a connected one
/// stays out of the list until it is plugged in again. Nothing on the watch
/// changes.
#[tauri::command]
fn forget_watch(app: AppHandle, st: State<'_, AppState>, serial: String) -> Result<Devices, String> {
    {
        let mut s = st.settings.lock().unwrap();
        s.known.retain(|k| k.serial != serial);
        let connected = mtp::devices().map_err(err)?.iter().any(|d| serial_of(&d.id) == serial);
        if connected && !s.hidden.contains(&serial) {
            s.hidden.push(serial);
        }
        save(&st, &s)?;
    }
    list_devices(&app)
}

/// Lists the watches and remembers each one with the time it was seen.
fn list_devices(app: &AppHandle) -> Result<Devices, String> {
    let watches: Vec<Watch> = mtp::devices()
        .map_err(err)?
        .into_iter()
        .filter(|d| mtp::is_garmin(&d.id))
        .map(|d| Watch { serial: serial_of(&d.id), name: mtp::watch_name(&d.id, &d.name), id: d.id })
        .collect();
    let st = app.state::<AppState>();
    let mut s = st.settings.lock().unwrap();
    // A removed watch is shown again once it was unplugged and comes back.
    s.hidden.retain(|h| watches.iter().any(|w| w.serial == *h));
    let watches: Vec<Watch> = watches.into_iter().filter(|w| !s.hidden.contains(&w.serial)).collect();
    for w in &watches {
        match s.known.iter_mut().find(|k| k.serial == w.serial) {
            Some(k) => {
                k.name = w.name.clone();
                k.last_seen = now();
            }
            None => s.known.push(Known { serial: w.serial.clone(), name: w.name.clone(), last_seen: now() }),
        }
    }
    let _ = save(&st, &s);
    let known = s.known.iter().filter(|k| !watches.iter().any(|w| w.serial == k.serial)).cloned().collect();
    Ok(Devices { watches, garmin_mode: mtp::garmin_mode_count(), known })
}

/// GarminDevice.xml of each connected watch as read first in the connection.
/// The watch rewrites the file after it connects (on some connections, a few
/// seconds in, with the map element files added), and a read during the
/// rewrite fails with E_FAIL. The jobs that run on connect therefore use this
/// copy; the update check reads the file again and falls back to it.
static XMLS: std::sync::OnceLock<Mutex<std::collections::HashMap<String, DeviceXml>>> = std::sync::OnceLock::new();

fn xmls() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, DeviceXml>> {
    XMLS.get_or_init(Default::default).lock().unwrap()
}

fn read_xml_fresh(dev: &mtp::Device, id: &str) -> Result<DeviceXml, String> {
    let read = dev
        .read_path("GARMIN/GarminDevice.xml")
        .map_err(err)
        .and_then(|raw| DeviceXml::parse(&String::from_utf8_lossy(&raw)).map_err(err));
    match read {
        Ok(x) => {
            xmls().insert(id.to_string(), x.clone());
            Ok(x)
        }
        Err(e) => xmls().get(id).cloned().ok_or(e),
    }
}

fn read_xml(dev: &mtp::Device, id: &str) -> Result<DeviceXml, String> {
    let cached = xmls().get(id).cloned();
    match cached {
        Some(x) => Ok(x),
        None => read_xml_fresh(dev, id),
    }
}

#[tauri::command]
fn data_dir(st: State<AppState>) -> Result<String, String> {
    st.data.clone().map(|d| d.display().to_string())
}

#[tauri::command]
fn get_settings(st: State<AppState>) -> Settings {
    st.settings.lock().unwrap().clone()
}

#[tauri::command]
fn set_backup_folder(st: State<AppState>, folder: String) -> Result<(), String> {
    let mut s = st.settings.lock().unwrap();
    s.backup_folder = Some(folder);
    save(&st, &s)
}

#[tauri::command]
async fn devices(app: AppHandle) -> Result<Devices, String> {
    tauri::async_runtime::spawn_blocking(move || list_devices(&app)).await.map_err(err)?
}

#[tauri::command]
async fn device_info(id: String) -> Result<Info, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        let st = dev.storage().map_err(err)?;
        let props = dev.properties(&st.id).map_err(err)?;
        let num = |k: &str| props.iter().find(|(n, _)| n == k).and_then(|(_, v)| v.parse().ok());
        Ok(Info {
            description: x.description.clone(),
            part_number: x.part_number.clone(),
            software: x
                .parts
                .iter()
                .find(|p| p.part_number == x.part_number)
                .and_then(|p| p.version.as_ref().map(|v| v.to_string()))
                .unwrap_or(x.software_version.clone()),
            capacity: num("storage.capacity"),
            free: num("storage.free_bytes"),
            parts: x.parts.len(),
        })
    })
    .await
    .map_err(err)?
}

fn check_for(id: &str, language: &str, write: bool) -> Result<(mtp::Device, updates::Service, updates::Check), String> {
    let dev = mtp::Device::open(id, write).map_err(err)?;
    let x = read_xml_fresh(&dev, id)?;
    let svc = updates::Service::new(language);
    let mut check = updates::Check::run(&svc, &x).map_err(err)?;
    // A file that can not be read here leaves its part offered, as before.
    let _ = garminsync_core::install::mark_present(&dev, &mut check);
    // Without the listing no needed file counts as missing.
    let _ = garminsync_core::install::look_at_map_files(&dev, &mut check);
    Ok((dev, svc, check))
}

#[tauri::command]
async fn check_updates(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<UpdateList, String> {
    let lang = st.settings.lock().unwrap().language.clone().unwrap_or_else(|| "en_GB".into());
    tauri::async_runtime::spawn_blocking(move || {
        let (dev, _, c) = check_for(&id, &lang, false)?;
        let maps = c.map_service();
        let mut offers = c.offers();
        let auto_repair = {
            let st = app.state::<AppState>();
            let mut s = st.settings.lock().unwrap();
            let unit = format!("{}|", c.xml.unit_id);
            let missing: Vec<String> = offers.iter().filter(|o| o.missing).map(|o| o.key.clone()).collect();
            let before = s.auto_repaired.len();
            s.auto_repaired.retain(|k| !k.starts_with(&unit) || missing.iter().any(|m| *k == format!("{unit}{m}")));
            if s.auto_repaired.len() != before {
                let _ = save(&st, &s);
            }
            missing.into_iter().filter(|m| !s.auto_repaired.contains(&format!("{unit}{m}"))).collect()
        };
        let (apps_note, apps_checked, registered) = match app_offers(&dev, &c.xml, &lang) {
            Ok((a, n, r)) => {
                offers.extend(a);
                (String::new(), n, r)
            }
            Err(e) => (e, 0, None),
        };
        Ok(UpdateList { offers, maps, apps_note, maps_note: c.map_error.clone().unwrap_or_default(), auto_repair, apps_checked, registered })
    })
    .await
    .map_err(err)?
}

#[derive(Serialize)]
struct Account {
    user: String,
    at: u64,
}

/// The signed-in account. A name saved as a GUID (Connect's displayName,
/// kept by the first build of the sign-in) is looked up again once.
#[tauri::command]
async fn account(st: State<'_, AppState>) -> Result<Option<Account>, String> {
    let lang = lang_of(&st);
    tauri::async_runtime::spawn_blocking(move || {
        let Some(mut a) = connect::load_auth() else { return Ok(None) };
        if connect::looks_like_guid(&a.user) {
            if let Ok(name) = connect::Connect::new(&garminsync_core::keys::load(), &a, &lang).account_name() {
                a.user = name;
                connect::save_auth(&a).map_err(err)?;
            }
        }
        Ok(Some(Account { user: a.user, at: a.at }))
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn sign_out() -> Result<(), String> {
    connect::sign_out().map_err(err)
}

/// Opens Garmin's sign-in page in its own window, with a new browser profile
/// each time (Express also clears its cookies first). The page's navigations
/// give the service ticket, which is traded for the Connect token; the
/// window then closes and "account" reports the result. The command is
/// async because a window built in a synchronous command deadlocks on
/// Windows (it stays white and does not respond).
#[tauri::command]
async fn sign_in(app: AppHandle, st: State<'_, AppState>) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("sso") {
        let _ = w.set_focus();
        return Ok(());
    }
    let lang = lang_of(&st);
    let keys = garminsync_core::keys::load();
    if !keys.has_oauth() {
        return Err("Garmin's service keys are missing: import them in Settings first.".into());
    }
    #[cfg(not(target_os = "macos"))]
    let profile = paths::data_dir().map_err(err)?.join("webview-sso");
    #[cfg(not(target_os = "macos"))]
    let _ = std::fs::remove_dir_all(&profile);
    let url: tauri::Url = connect::sign_in_url(&lang).parse().map_err(err)?;
    let watch = Mutex::new(connect::TicketWatch::default());
    let h = app.clone();
    let b = tauri::WebviewWindowBuilder::new(&app, "sso", tauri::WebviewUrl::External(url))
        .title("Sign in to Garmin")
        .inner_size(460.0, 760.0);
    // A new profile each time: a folder of its own on Windows; on macOS,
    // where WebKit has no profile folders, a private session that keeps
    // nothing.
    #[cfg(not(target_os = "macos"))]
    let b = b.data_directory(profile);
    #[cfg(target_os = "macos")]
    let b = b.incognito(true);
    b.on_navigation(move |u| {
            // Only host and path go to the log: the query holds the ticket.
            emit(&h, "sign-in", "page", &format!("{}{}", u.host_str().unwrap_or(""), u.path()), 0, 0, "");
            if let Some((ticket, service)) = watch.lock().unwrap().navigated(u.as_str()) {
                let (h, keys, lang) = (h.clone(), keys.clone(), lang.clone());
                std::thread::spawn(move || {
                    let r = connect::Connect::sign_in(&keys, &ticket, &service, &lang).and_then(|a| connect::save_auth(&a).map(|_| a));
                    if let Some(w) = h.get_webview_window("sso") {
                        let _ = w.close();
                    }
                    let _ = match r {
                        Ok(a) => h.emit("account", serde_json::json!({ "user": a.user, "at": a.at })),
                        Err(e) => h.emit("account", serde_json::json!({ "error": format!("{e:#}") })),
                    };
                });
            }
            true
        })
        .build()
        .map_err(err)?;
    Ok(())
}

/// Whether the watch is registered to the signed-in account in Connect.
#[tauri::command]
async fn device_registered(st: State<'_, AppState>, id: String) -> Result<bool, String> {
    let lang = lang_of(&st);
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        connect(&lang)?.registered(&x.unit_id).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Registers the watch to the signed-in account (asked each time).
#[tauri::command]
async fn register_device(st: State<'_, AppState>, id: String) -> Result<(), String> {
    let lang = lang_of(&st);
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        connect(&lang)?.register(&x.raw).map_err(err)
    })
    .await
    .map_err(err)?
}

/// A map's coverage image as a data URL, downloaded once into
/// GarminSyncData/cache/previews.
#[tauri::command]
async fn map_preview(url: String) -> Result<String, String> {
    use md5::{Digest, Md5};
    tauri::async_runtime::spawn_blocking(move || {
        if !url.starts_with("https://download.garmin.com/") {
            return Err("not a Garmin preview".to_string());
        }
        let ext = if url.to_ascii_lowercase().ends_with(".jpg") || url.to_ascii_lowercase().ends_with(".jpeg") { "jpeg" } else { "png" };
        let dir = paths::cache_dir().map_err(err)?.join("previews");
        let file = dir.join(format!("{}.{ext}", hex::encode(Md5::digest(url.as_bytes()))));
        let bytes = match std::fs::read(&file) {
            Ok(b) => b,
            Err(_) => {
                let b = ureq::get(&url).call().map_err(err)?.body_mut().with_config().limit(16 << 20).read_to_vec().map_err(err)?;
                std::fs::create_dir_all(&dir).map_err(err)?;
                std::fs::write(&file, &b).map_err(err)?;
                b
            }
        };
        Ok(format!("data:image/{ext};base64,{}", updates::base64_encode(&bytes)))
    })
    .await
    .map_err(err)?
}

/// Removes an installed Garmin map (its tiles and unlock file).
#[tauri::command]
async fn remove_map(app: AppHandle, st: State<'_, AppState>, id: String, key: String) -> Result<(), String> {
    let lang = st.settings.lock().unwrap().language.clone().unwrap_or_else(|| "en_GB".into());
    tauri::async_runtime::spawn_blocking(move || {
        let (dev, _, check) = check_for(&id, &lang, true)?;
        for f in garminsync_core::install::remove_map(&dev, &check, &key).map_err(err)? {
            emit(&app, "maps", "deleted", &f, 1, 1, "");
        }
        Ok(())
    })
    .await
    .map_err(err)?
}

/// Installs the offers named by `keys` (software parts and maps).
#[tauri::command]
async fn install(app: AppHandle, st: State<'_, AppState>, id: String, keys: Vec<String>) -> Result<(), String> {
    use garminsync_core::install::{Progress as P, install};
    let lang = st.settings.lock().unwrap().language.clone().unwrap_or_else(|| "en_GB".into());
    tauri::async_runtime::spawn_blocking(move || {
        let salt = garminsync_core::keys::load().download_salt;
        if salt.is_empty() && keys.iter().any(|k| k.starts_with("map:") || k.starts_with("file:")) {
            return Err("Map downloads need Garmin's service keys: import them in Settings first.".to_string());
        }
        let (dev, svc, check) = check_for(&id, &lang, true)?;
        let mut progress = |p: P| match p {
            P::Download { part, done, total } => emit(&app, "install", "download", part, done, total, ""),
            P::Transfer { part, done, total } => emit(&app, "install", "transfer", part, done, total, ""),
            P::Installed { part } => emit(&app, "install", "installed", part, 1, 1, ""),
        };
        install(&dev, &svc, &check, &keys, &salt, &mut progress).map_err(err)?;
        // Missing files that were put back now are not put back by themselves again.
        let repaired: Vec<String> =
            check.offers().into_iter().filter(|o| o.missing && keys.contains(&o.key)).map(|o| format!("{}|{}", check.xml.unit_id, o.key)).collect();
        if !repaired.is_empty() {
            let st = app.state::<AppState>();
            let mut s = st.settings.lock().unwrap();
            for r in repaired {
                if !s.auto_repaired.contains(&r) {
                    s.auto_repaired.push(r);
                }
            }
            let _ = save(&st, &s);
        }
        // Store apps: the versions to ask for come from the store's update check.
        let apps: Vec<&String> = keys.iter().filter(|k| k.starts_with("app:")).collect();
        if !apps.is_empty() {
            let conn = connect(&lang)?;
            let installed: Vec<(String, u64)> = store_apps(&dev)?.into_iter().map(|(u, v, _)| (u, v)).collect();
            let latest: Vec<(String, u64)> = conn
                .iq_updates(&check.xml.part_number, &installed)
                .map_err(err)?
                .into_iter()
                .map(|i| (i.app_id.to_ascii_lowercase(), i.latest_internal_version_number))
                .filter(|(g, _)| apps.iter().any(|k| k.as_str() == format!("app:{g}")))
                .collect();
            garminsync_core::install::update_apps(&dev, &conn, &check.xml, &latest, &mut progress).map_err(err)?;
        }
        emit(&app, "install", "done", "", 1, 1, "Disconnect the watch: it installs system software after that.");
        Ok(())
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn backup(app: AppHandle, id: String, folder: String, system_only: bool) -> Result<String, String> {
    use garminsync_core::dump;
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        let kind = if system_only { "system" } else { "full" };
        let name: String = x.description.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let out = PathBuf::from(&folder).join(format!("backup_{name}_{kind}_{}", now()));
        let mut files = 0u64;
        dump::dump(&dev, &out, &dump::Options { skip_existing: false, system_only }, &mut |line| {
            if line.starts_with("FILE ") {
                files += 1;
                emit(&app, "backup", "file", "", files, 0, line.splitn(4, ' ').nth(3).unwrap_or(""));
            } else if line.starts_with("ERROR") {
                emit(&app, "backup", "error", "", files, 0, line);
            }
        })
        .map_err(err)?;
        emit(&app, "backup", "done", "", files, files, &out.display().to_string());
        Ok(out.display().to_string())
    })
    .await
    .map_err(err)?
}

/// Watches the app folders and sends "apps" when a .prg or .iq in them changes.
fn watch_folders(app: &AppHandle, folders: &[String]) {
    use notify::{RecursiveMode, Watcher};
    let h = app.clone();
    let w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(e) = res {
            let relevant = e.paths.iter().any(|p| {
                matches!(p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase()).as_deref(), Some("prg" | "iq"))
            });
            if relevant {
                let _ = h.emit("apps", ());
            }
        }
    });
    let st = app.state::<AppState>();
    let mut slot = st.folders.lock().unwrap();
    *slot = None;
    if let Ok(mut w) = w {
        for f in folders {
            let _ = w.watch(std::path::Path::new(f), RecursiveMode::Recursive);
        }
        *slot = Some(w);
    }
}

#[tauri::command]
fn set_app_folders(app: AppHandle, st: State<AppState>, folders: Vec<String>) -> Result<(), String> {
    let mut s = st.settings.lock().unwrap();
    s.app_folders = folders.clone();
    save(&st, &s)?;
    drop(s);
    watch_folders(&app, &folders);
    Ok(())
}

#[derive(Serialize)]
struct AppScan {
    found: Vec<ciq::Found>,
    /// Why the folder scan stopped early (too many files or too deep).
    stopped: Option<String>,
    /// Connect IQ apps installed on the watch, from GARMIN/Apps/OUT.BIN.
    installed: Vec<garminsync_core::installed::InstalledApp>,
    /// .prg files still in GARMIN/Apps (copied, not installed yet, or kept
    /// there by older watches); these can be deleted directly.
    prg_files: Vec<FileRef>,
    /// Installed apps an IN.BIN on the watch removes when it is disconnected.
    pending_removal: Vec<String>,
    /// Every app, glance, watch face, music provider and activity in OUT.BIN.
    entries: Vec<garminsync_core::installed::Entry>,
    /// (uuid, kind, in_menu) that an IN.BIN on the watch changes.
    pending_menu: Vec<(String, u64, bool)>,
}

#[derive(Serialize, Clone)]
struct FileRef {
    id: String,
    name: String,
    path: String,
    size: u64,
}

#[tauri::command]
async fn scan_apps(st: State<'_, AppState>, id: String) -> Result<AppScan, String> {
    let folders: Vec<PathBuf> = st.settings.lock().unwrap().app_folders.iter().map(PathBuf::from).collect();
    tauri::async_runtime::spawn_blocking(move || {
        // Read-write: listing the hidden folder of the installed apps needs it.
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        let watch = ciq::Watch { part_number: &x.part_number, description: &x.description };
        let mut scan = ciq::scan(&folders, &watch, &ciq::devices(false));
        if ciq::has_unknown_ids(&scan) {
            scan = ciq::scan(&folders, &watch, &ciq::devices(true));
        }
        let ciq::Scan { found, stopped } = scan;
        let mut prg_files = Vec::new();
        if let Some(a) = dev.find("GARMIN/Apps").map_err(err)? {
            for o in dev.children(&a.id).map_err(err)? {
                if !o.is_folder && o.name.to_ascii_lowercase().ends_with(".prg") {
                    prg_files.push(FileRef { path: format!("GARMIN/Apps/{}", o.name), id: o.id, name: o.name, size: o.size.unwrap_or(0) });
                }
            }
        }
        let out_bin = dev.read_path("GARMIN/Apps/OUT.BIN").ok();
        let installed = out_bin.as_deref().map(|b| garminsync_core::installed::parse(b).unwrap_or_default()).unwrap_or_default();
        let in_bin = dev.read_path("GARMIN/Apps/IN.BIN").ok();
        let (pending_removal, pending_menu) = match (&out_bin, &in_bin) {
            (Some(o), Some(i)) => garminsync_core::installed::pending_changes(o, i).unwrap_or_default(),
            _ => (Vec::new(), Vec::new()),
        };
        // An app whose file is gone is removed at the next disconnect, also
        // when IN.BIN does not list it (music providers).
        let mut pending_removal = pending_removal;
        if let Some(o) = &out_bin {
            for u in garminsync_core::install::removed_apps(&dev, &x, o).unwrap_or_default() {
                if !pending_removal.contains(&u) {
                    pending_removal.push(u);
                }
            }
        }
        let entries = out_bin.as_deref().map(|b| garminsync_core::installed::entries(b).unwrap_or_default()).unwrap_or_default();
        Ok(AppScan { found, stopped, installed, prg_files, pending_removal, entries, pending_menu })
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn install_app(app: AppHandle, st: State<'_, AppState>, id: String, path: String) -> Result<String, String> {
    let folders: Vec<PathBuf> = st.settings.lock().unwrap().app_folders.iter().map(PathBuf::from).collect();
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        let watch = ciq::Watch { part_number: &x.part_number, description: &x.description };
        let f = ciq::scan(&folders, &watch, &ciq::devices(false))
            .found
            .into_iter()
            .find(|f| f.path == PathBuf::from(&path))
            .ok_or_else(|| format!("{path} is no longer in the app folders"))?;
        let (name, bytes) = ciq::payload(&f, &x.part_number).map_err(err)?;
        let total = bytes.len() as u64;
        let digest = {
            use md5::Digest;
            hex::encode(md5::Md5::digest(&bytes))
        };
        dev.replace_file("GARMIN/Apps", &name, total, &mut &bytes[..], &mut |done| {
            emit(&app, "app", "transfer", &name, done, total, "")
        })
        .map_err(err)?;
        if let Some(u) = &f.uuid {
            let st = app.state::<AppState>();
            let mut s = st.settings.lock().unwrap();
            s.installed_builds.insert(u.clone(), InstalledBuild { md5: digest, size: total, path: path.clone(), at: now() });
            let _ = save(&st, &s);
        }
        emit(&app, "app", "done", &name, total, total, &format!("{name} is on the watch. Disconnect it to use it."));
        Ok(name)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn get_keys() -> garminsync_core::keys::GarminKeys {
    garminsync_core::keys::load()
}

#[tauri::command]
fn set_keys(keys: garminsync_core::keys::GarminKeys) -> Result<(), String> {
    garminsync_core::keys::save(&keys).map_err(err)
}

/// Imports the keys from an installed Garmin Express (the default folder, or
/// `dir`), saves and returns them.
#[tauri::command]
fn import_keys(dir: Option<String>) -> Result<garminsync_core::keys::GarminKeys, String> {
    use garminsync_core::keys;
    let dir = PathBuf::from(dir.unwrap_or_else(|| keys::EXPRESS_DIR.to_string()));
    let k = keys::import_from_express(&dir, &keys::load()).map_err(err)?;
    keys::save(&k).map_err(err)?;
    Ok(k)
}

/// Asks the watch to remove installed apps: writes GARMIN/Apps/IN.BIN, the
/// list of apps to keep, which the watch applies when it is disconnected.
#[tauri::command]
async fn remove_apps(id: String, uuids: Vec<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        garminsync_core::install::remove_apps(&dev, &x, &uuids).map_err(err)?;
        Ok(())
    })
    .await
    .map_err(err)?
}

/// Changes which apps the watch keeps and which are in its menus (IN.BIN).
#[tauri::command]
async fn change_apps(id: String, changes: Vec<garminsync_core::installed::Change>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        use garminsync_core::installed::Change;
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        // A removal deletes the app's file as well (install::remove_apps).
        let uninstall: Vec<String> = changes.iter().filter_map(|c| if let Change::Uninstall { uuid } = c { Some(uuid.clone()) } else { None }).collect();
        if !uninstall.is_empty() {
            let x = read_xml(&dev, &id)?;
            garminsync_core::install::remove_apps(&dev, &x, &uninstall).map_err(err)?;
        }
        let out = dev.read_path("GARMIN/Apps/OUT.BIN").map_err(err)?;
        let pending = dev.read_path("GARMIN/Apps/IN.BIN").ok();
        let req = garminsync_core::installed::change_request(&out, pending.as_deref(), &changes).map_err(err)?;
        dev.replace_file("GARMIN/Apps", "IN.BIN", req.len() as u64, &mut &req[..], &mut |_| {}).map(|_| ()).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Drops the changes waiting for the watch to be disconnected (deletes IN.BIN).
#[tauri::command]
async fn cancel_app_changes(id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        if let Some(o) = dev.find("GARMIN/Apps/IN.BIN").map_err(err)? {
            dev.delete(&o.id).map_err(err)?;
        }
        Ok(())
    })
    .await
    .map_err(err)?
}

/// Deletes files on the watch by object id (e.g. a .prg left in GARMIN/Apps,
/// music, a map added by the user). The caller decides what may be deleted;
/// maps are checked again here.
#[tauri::command]
async fn delete_files(id: String, ids: Vec<String>) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let mut n = 0;
        for o in &ids {
            dev.delete(o).map_err(err)?;
            n += 1;
        }
        Ok(n)
    })
    .await
    .map_err(err)?
}

const AUDIO: &[&str] = &["mp3", "m4a", "m4b", "aac", "wav", "adts"];

#[derive(Serialize)]
struct Track {
    id: String,
    /// Music, Podcasts or Audiobooks.
    section: String,
    /// Path below the section folder.
    path: String,
    size: u64,
}

#[derive(Serialize)]
struct MusicList {
    tracks: Vec<Track>,
    free: Option<u64>,
    playlists: Vec<Playlist>,
}

#[derive(Serialize)]
struct Playlist {
    /// The file name on the watch, e.g. Running.m3u8.
    file_name: String,
    /// Its tracks, "/" separated paths from the storage root.
    tracks: Vec<String>,
}

/// The folder playlists go in: the MEDIA_PLAYLIST data type of the XML.
fn playlist_dir(dev: &mtp::Device, id: &str) -> String {
    read_xml(dev, id)
        .ok()
        .and_then(|x| x.input("MEDIA_PLAYLIST").map(|t| t.path.trim_end_matches('/').to_string()))
        .unwrap_or_else(|| "Music".into())
}

fn storage_free(dev: &mtp::Device) -> Option<u64> {
    dev.free_bytes()
}

#[tauri::command]
async fn music_list(id: String) -> Result<MusicList, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let mut tracks = Vec::new();
        for section in ["Music", "Podcasts", "Audiobooks"] {
            for (p, o) in dev.walk(section).map_err(err)? {
                let ext = p.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                if !o.is_folder && AUDIO.contains(&ext.as_str()) {
                    tracks.push(Track { id: o.id, section: section.into(), path: p, size: o.size.unwrap_or(0) });
                }
            }
        }
        tracks.sort_by(|a, b| (&a.section, &a.path).cmp(&(&b.section, &b.path)));
        let mut playlists = Vec::new();
        if let Some(d) = dev.find(&playlist_dir(&dev, &id)).map_err(err)? {
            for o in dev.children(&d.id).map_err(err)? {
                let ext = o.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                if !o.is_folder && (ext == "m3u8" || ext == "m3u") {
                    let mut b = Vec::new();
                    dev.read_to(&o.id, &mut b, &mut |_| {}).map_err(err)?;
                    playlists.push(Playlist { file_name: o.name, tracks: garminsync_core::playlist::tracks(&b) });
                }
            }
        }
        playlists.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
        Ok(MusicList { tracks, free: storage_free(&dev), playlists })
    })
    .await
    .map_err(err)?
}

/// Writes a playlist (replacing one of the same name). `old` is the file of
/// a playlist being renamed, deleted once the new one is written.
#[tauri::command]
async fn playlist_save(id: String, name: String, tracks: Vec<String>, old: Option<String>) -> Result<String, String> {
    use garminsync_core::playlist;
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let dir = playlist_dir(&dev, &id);
        let file = playlist::file_name(&name);
        let b = playlist::m3u8(&tracks);
        dev.replace_file(&dir, &file, b.len() as u64, &mut &b[..], &mut |_| {}).map_err(err)?;
        if let Some(old) = old.filter(|o| !o.eq_ignore_ascii_case(&file)) {
            if let Some(o) = dev.find(&format!("{dir}/{old}")).map_err(err)? {
                dev.delete(&o.id).map_err(err)?;
            }
        }
        Ok(file)
    })
    .await
    .map_err(err)?
}

/// Deletes a playlist file; its tracks stay on the watch.
#[tauri::command]
async fn playlist_delete(id: String, file_name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let dir = playlist_dir(&dev, &id);
        let o = dev.find(&format!("{dir}/{file_name}")).map_err(err)?.ok_or("the playlist is not on the watch")?;
        dev.delete(&o.id).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Local audio files to copy: the files given, and the audio files in the
/// folders given, each with the path it gets below the section folder (a
/// folder keeps its own name and sub-folders).
fn audio_sources(paths: &[String]) -> Vec<(PathBuf, String)> {
    fn walk(dir: &std::path::Path, rel: &str, out: &mut Vec<(PathBuf, String)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                walk(&p, &format!("{rel}/{name}"), out);
            } else if AUDIO.contains(&p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase().as_str()) {
                out.push((p, format!("{rel}/{name}")));
            }
        }
    }
    let mut out = Vec::new();
    for s in paths {
        let p = PathBuf::from(s);
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if p.is_dir() {
            walk(&p, &name, &mut out);
        } else if AUDIO.contains(&p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase().as_str()) {
            out.push((p, name));
        }
    }
    out
}

/// Copies local files to the watch with progress, each to `dir/rel`.
fn copy_to_watch(app: &AppHandle, dev: &mtp::Device, job: &str, dir: &str, files: &[(PathBuf, String)]) -> Result<usize, String> {
    let total: u64 = files.iter().map(|(p, _)| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum();
    let mut done = 0u64;
    for (i, (src, rel)) in files.iter().enumerate() {
        let size = std::fs::metadata(src).map_err(err)?.len();
        let (sub, name) = rel.rsplit_once('/').map(|(a, b)| (format!("{dir}/{a}"), b.to_string())).unwrap_or((dir.to_string(), rel.clone()));
        let mut f = std::fs::File::open(src).map_err(err)?;
        let label = format!("{} ({}/{})", name, i + 1, files.len());
        dev.replace_file(&sub, &name, size, &mut f, &mut |n| emit(app, job, "transfer", &label, done + n, total, "")).map_err(err)?;
        done += size;
    }
    emit(app, job, "done", "", total, total, &format!("{} file(s) copied to the watch", files.len()));
    Ok(files.len())
}

#[tauri::command]
async fn music_add(app: AppHandle, id: String, paths: Vec<String>, section: String) -> Result<usize, String> {
    if !["Music", "Podcasts", "Audiobooks"].contains(&section.as_str()) {
        return Err(format!("unknown section {section}"));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let files = audio_sources(&paths);
        if files.is_empty() {
            return Err("no MP3, M4A, M4B, AAC or WAV files in what was chosen".into());
        }
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        copy_to_watch(&app, &dev, "music", &section, &files)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn maps_list(id: String) -> Result<(Vec<garminsync_core::maps::MapFile>, Option<u64>), String> {
    use garminsync_core::maps::{MapFile, header_name};
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        let g = dev.find("GARMIN").map_err(err)?.ok_or("no GARMIN folder")?;
        let files = dev.children(&g.id).map_err(err)?;
        let gma: Vec<String> = files.iter().filter(|o| o.name.to_ascii_lowercase().ends_with(".gma")).map(|o| o.name.to_ascii_lowercase()).collect();
        let mut maps = Vec::new();
        for o in files.iter().filter(|o| !o.is_folder && o.name.to_ascii_lowercase().ends_with(".img")) {
            let stem = o.name[..o.name.len() - 4].to_ascii_lowercase();
            let part = x.parts.iter().find(|p| p.file_name.eq_ignore_ascii_case(&o.name));
            let locked = gma.contains(&format!("{stem}.gma"));
            let name = dev.read_head(&o.id, 0x84).ok().and_then(|h| header_name(&h));
            maps.push(MapFile {
                file_name: o.name.clone(),
                id: o.id.clone(),
                name,
                size: o.size.unwrap_or(0),
                part_number: part.map(|p| p.part_number.clone()),
                version: part.and_then(|p| p.version.as_ref().map(|v| v.to_string())),
                garmin: part.is_some() || locked,
                locked,
            });
        }
        maps.sort_by(|a, b| b.size.cmp(&a.size));
        Ok((maps, storage_free(&dev)))
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn map_add(app: AppHandle, id: String, paths: Vec<String>) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let g = dev.find("GARMIN").map_err(err)?.ok_or("no GARMIN folder")?;
        let taken: Vec<String> = dev.children(&g.id).map_err(err)?.into_iter().map(|o| o.name.to_ascii_lowercase()).collect();
        let mut files = Vec::new();
        for p in &paths {
            let src = PathBuf::from(p);
            let head = std::fs::read(&src).map_err(err).map(|b| b.into_iter().take(0x84).collect::<Vec<u8>>())?;
            if garminsync_core::maps::header_name(&head).is_none() {
                return Err(format!("{p} is not a Garmin map (.img)"));
            }
            // Never replace a file already on the watch: give the new map a free name.
            let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("map".into());
            let mut name = format!("{stem}.img");
            let mut n = 1;
            while taken.contains(&name.to_ascii_lowercase()) || files.iter().any(|(_, f): &(PathBuf, String)| f.eq_ignore_ascii_case(&name)) {
                name = format!("{stem}_{n}.img");
                n += 1;
            }
            files.push((src, name));
        }
        copy_to_watch(&app, &dev, "maps", "GARMIN", &files)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn map_delete(id: String, file_name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        if x.parts.iter().any(|p| p.file_name.eq_ignore_ascii_case(&file_name)) {
            return Err(format!("{file_name} is a Garmin map and is managed by Garmin's updates"));
        }
        let stem = file_name.rsplit_once('.').map(|(a, _)| a).unwrap_or(&file_name);
        if dev.find(&format!("GARMIN/{stem}.gma")).map_err(err)?.is_some() {
            return Err(format!("{file_name} is an unlocked Garmin map"));
        }
        let o = dev.find(&format!("GARMIN/{file_name}")).map_err(err)?.ok_or("not on the watch")?;
        dev.delete(&o.id).map_err(err)
    })
    .await
    .map_err(err)?
}

#[derive(Serialize, Clone)]
struct Activity {
    name: String,
    size: u64,
    id: String,
    summary: Option<garminsync_core::fit::Summary>,
    saved: bool,
    /// False for an activity that is only in the activity folder.
    on_watch: bool,
    /// GarminSync already put it back on this watch.
    restored: bool,
}

/// Summaries already read, so a FIT file is read from the watch only once.
fn activity_cache(st: &AppState) -> std::collections::HashMap<String, garminsync_core::fit::Summary> {
    st.data
        .as_ref()
        .ok()
        .and_then(|d| std::fs::read(d.join("activity-cache.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

#[tauri::command]
async fn activities_list(app: AppHandle, id: String) -> Result<Vec<Activity>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let mut cache = activity_cache(&st);
        let folder = st.settings.lock().unwrap().activity_folder.clone();
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let mut out = Vec::new();
        for (p, o) in dev.walk("GARMIN/Activity").map_err(err)? {
            if o.is_folder || !p.to_ascii_lowercase().ends_with(".fit") {
                continue;
            }
            let size = o.size.unwrap_or(0);
            let key = format!("2:{}:{}", o.name, size);
            let summary = match cache.get(&key) {
                Some(s) => Some(s.clone()),
                None => {
                    let mut buf = Vec::new();
                    let s = dev.read_to(&o.id, &mut buf, &mut |_| {}).ok().and_then(|_| garminsync_core::fit::summary(&buf).ok());
                    if let Some(s) = &s {
                        cache.insert(key, s.clone());
                    }
                    s
                }
            };
            let saved = folder.as_ref().is_some_and(|f| std::fs::metadata(PathBuf::from(f).join(&o.name)).map(|m| m.len() == size).unwrap_or(false));
            out.push(Activity { name: o.name, size, id: o.id, summary, saved, on_watch: true, restored: false });
        }
        // Activities saved on the PC that the watch no longer has can be put
        // back (see activities_restore).
        if let Some(f) = &folder {
            let unit = read_xml(&dev, &id).map(|x| x.unit_id).unwrap_or_default();
            let restored = st.settings.lock().unwrap().restored.clone();
            let entries = std::fs::read_dir(f).map(|d| d.flatten().collect::<Vec<_>>()).unwrap_or_default();
            for e in entries {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.to_ascii_lowercase().ends_with(".fit") || out.iter().any(|a| a.on_watch && a.name.eq_ignore_ascii_case(&name)) {
                    continue;
                }
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                let key = format!("2:{name}:{size}");
                let summary = match cache.get(&key) {
                    Some(s) => Some(s.clone()),
                    None => {
                        let s = std::fs::read(e.path()).ok().and_then(|b| garminsync_core::fit::summary(&b).ok());
                        if let Some(s) = &s {
                            cache.insert(key, s.clone());
                        }
                        s
                    }
                };
                // Only activities (FIT file type 4): the folder may hold other FIT files.
                if summary.as_ref().and_then(|s| s.file_type) != Some(4) {
                    continue;
                }
                // The same activity under another name: a watch names what it
                // takes in its own way, so one restored from another watch
                // is matched by the time it was recorded.
                let created = summary.as_ref().and_then(|s| s.created);
                if created.is_some() && out.iter().any(|a| a.on_watch && a.summary.as_ref().and_then(|s| s.created) == created) {
                    continue;
                }
                let restored = restored.contains(&format!("{unit}|{name}"));
                out.push(Activity { name, size, id: String::new(), summary, saved: true, on_watch: false, restored });
            }
        }
        if let Ok(d) = &st.data {
            let _ = std::fs::write(d.join("activity-cache.json"), serde_json::to_vec(&cache).unwrap_or_default());
        }
        out.sort_by(|a, b| b.summary.as_ref().and_then(|s| s.start).cmp(&a.summary.as_ref().and_then(|s| s.start)).then(b.name.cmp(&a.name)));
        Ok(out)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn set_activity_folder(st: State<AppState>, folder: Option<String>, auto_save: bool) -> Result<(), String> {
    let mut s = st.settings.lock().unwrap();
    s.activity_folder = folder;
    s.auto_save_activities = auto_save;
    save(&st, &s)
}

/// Copies the activities that are not in the activity folder yet (or the ones
/// named) from the watch to it.
#[tauri::command]
async fn activities_save(app: AppHandle, id: String, names: Option<Vec<String>>) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let folder = st.settings.lock().unwrap().activity_folder.clone().ok_or("choose an activity folder first")?;
        let folder = PathBuf::from(folder);
        std::fs::create_dir_all(&folder).map_err(err)?;
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let todo: Vec<(String, mtp::Object)> = dev
            .walk("GARMIN/Activity")
            .map_err(err)?
            .into_iter()
            .filter(|(p, o)| !o.is_folder && p.to_ascii_lowercase().ends_with(".fit"))
            .filter(|(_, o)| names.as_ref().is_none_or(|n| n.contains(&o.name)))
            .filter(|(_, o)| std::fs::metadata(folder.join(&o.name)).map(|m| Some(m.len()) != o.size).unwrap_or(true))
            .collect();
        let total: u64 = todo.iter().map(|(_, o)| o.size.unwrap_or(0)).sum();
        let mut done = 0u64;
        for (i, (_, o)) in todo.iter().enumerate() {
            let part = folder.join(format!("{}.part", o.name));
            let mut f = std::io::BufWriter::new(std::fs::File::create(&part).map_err(err)?);
            let label = format!("{} ({}/{})", o.name, i + 1, todo.len());
            dev.read_to(&o.id, &mut f, &mut |n| emit(&app, "activities", "transfer", &label, done + n, total, "")).map_err(err)?;
            drop(f);
            std::fs::rename(&part, folder.join(&o.name)).map_err(err)?;
            done += o.size.unwrap_or(0);
        }
        emit(&app, "activities", "done", "", total, total, &format!("{} activit(ies) saved to {}", todo.len(), folder.display()));
        Ok(todo.len())
    })
    .await
    .map_err(err)?
}

/// Which activities Connect already has, by FIT time_created: the activity
/// id, or null when Connect does not have it.
#[tauri::command]
async fn activities_connect(st: State<'_, AppState>, id: String, created: Vec<u32>) -> Result<std::collections::HashMap<String, Option<u64>>, String> {
    let lang = lang_of(&st);
    tauri::async_runtime::spawn_blocking(move || {
        let conn = connect(&lang)?;
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let unit = read_xml(&dev, &id)?.unit_id;
        drop(dev);
        let m = conn.activity_matches(&unit, &created).map_err(err)?;
        Ok(m.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    })
    .await
    .map_err(err)?
}

/// Uploads activities from the watch to Garmin Connect, to the addresses
/// Garmin's upload settings give for activities (FIT_TYPE_4). Returns the
/// result per file: "uploaded" or "already in Connect".
#[tauri::command]
async fn activities_upload(app: AppHandle, id: String, names: Vec<String>) -> Result<Vec<(String, String)>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let lang = lang_of(&st);
        let guid = {
            let mut s = st.settings.lock().unwrap();
            if s.client_guid.is_empty() {
                use md5::{Digest, Md5};
                let h = hex::encode(Md5::digest(format!("{:?}{}", std::time::SystemTime::now(), std::process::id())));
                s.client_guid = format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]);
                save(&st, &s)?;
            }
            s.client_guid.clone()
        };
        let conn = connect(&lang)?;
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let unit = read_xml(&dev, &id)?.unit_id;
        let places: Vec<(String, bool)> =
            conn.upload_locations(&unit, &guid).map_err(err)?.into_iter().filter(|(t, ..)| t == "FIT_TYPE_4").map(|(_, u, s)| (u, s)).collect();
        if places.is_empty() {
            return Err("Garmin's upload settings for this watch have no place for activities".into());
        }
        let files = dev.walk("GARMIN/Activity").map_err(err)?;
        let mut out = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let Some((_, o)) = files.iter().find(|(_, o)| o.name.eq_ignore_ascii_case(name)) else { continue };
            let mut data = Vec::new();
            dev.read_to(&o.id, &mut data, &mut |_| {}).map_err(err)?;
            let mut took = false;
            for (url, signed) in &places {
                took |= conn.upload(url, *signed, &data).map_err(err)?;
            }
            emit(&app, "upload", "transfer", name, i as u64 + 1, names.len() as u64, "");
            out.push((name.clone(), if took { "uploaded" } else { "already in Connect" }.to_string()));
        }
        Ok(out)
    })
    .await
    .map_err(err)?
}

/// Puts activities from the activity folder back on the watch: the watch
/// takes activity files (FIT type 4) in from GARMIN/NewFiles when it is
/// disconnected, as GarminDevice.xml says. What was restored is kept per
/// watch so it is not sent twice.
#[tauri::command]
async fn activities_restore(app: AppHandle, id: String, names: Vec<String>) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let folder = st.settings.lock().unwrap().activity_folder.clone().ok_or("no activity folder chosen")?;
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let unit = read_xml(&dev, &id)?.unit_id;
        let files: Vec<(PathBuf, String)> = names.iter().map(|n| (PathBuf::from(&folder).join(n), n.clone())).collect();
        let n = copy_to_watch(&app, &dev, "restore", "GARMIN/NewFiles", &files)?;
        let mut s = st.settings.lock().unwrap();
        for name in &names {
            let k = format!("{unit}|{name}");
            if !s.restored.contains(&k) {
                s.restored.push(k);
            }
        }
        save(&st, &s)?;
        Ok(n)
    })
    .await
    .map_err(err)?
}

/// Saves the courses and workouts of the watch into Courses and Workouts in
/// the activity folder: the folders GarminDevice.xml gives for FIT file
/// types 6 (course) and 5 (workout) going out of the watch. Files the folder
/// has already (same name and size) are left out. Returns (courses,
/// workouts) saved.
#[tauri::command]
async fn fit_save(app: AppHandle, id: String) -> Result<(usize, usize), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let folder = PathBuf::from(st.settings.lock().unwrap().activity_folder.clone().ok_or("choose an activity folder first")?);
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let x = read_xml(&dev, &id)?;
        let mut todo: Vec<(usize, PathBuf, mtp::Object)> = Vec::new();
        for (k, (kind, sub)) in [("FIT_TYPE_6", "Courses"), ("FIT_TYPE_5", "Workouts")].into_iter().enumerate() {
            let out = folder.join(sub);
            let dirs: Vec<&str> =
                x.data_types.iter().filter(|t| t.name == kind && matches!(t.direction.as_str(), "OutputFromUnit" | "InputOutput")).map(|t| t.path.as_str()).collect();
            for d in dirs {
                for (p, o) in dev.walk(d).map_err(err)? {
                    if o.is_folder || !p.to_ascii_lowercase().ends_with(".fit") {
                        continue;
                    }
                    if std::fs::metadata(out.join(&o.name)).map(|m| Some(m.len()) == o.size).unwrap_or(false) {
                        continue;
                    }
                    todo.push((k, out.clone(), o));
                }
            }
        }
        let total: u64 = todo.iter().map(|(_, _, o)| o.size.unwrap_or(0)).sum();
        let mut done = 0u64;
        let mut counts = (0, 0);
        for (i, (k, out, o)) in todo.iter().enumerate() {
            std::fs::create_dir_all(out).map_err(err)?;
            let part = out.join(format!("{}.part", o.name));
            let mut f = std::io::BufWriter::new(std::fs::File::create(&part).map_err(err)?);
            let label = format!("{} ({}/{})", o.name, i + 1, todo.len());
            dev.read_to(&o.id, &mut f, &mut |n| emit(&app, "fit", "transfer", &label, done + n, total, "")).map_err(err)?;
            drop(f);
            std::fs::rename(&part, out.join(&o.name)).map_err(err)?;
            done += o.size.unwrap_or(0);
            if *k == 0 { counts.0 += 1 } else { counts.1 += 1 }
        }
        Ok(counts)
    })
    .await
    .map_err(err)?
}

/// Deletes activities from the watch (GARMIN/Activity) by file name, e.g.
/// to make room on the small drive of a Venu Sq. Returns how many went.
#[tauri::command]
async fn activities_delete(app: AppHandle, id: String, names: Vec<String>) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let todo: Vec<mtp::Object> = dev
            .walk("GARMIN/Activity")
            .map_err(err)?
            .into_iter()
            .map(|(_, o)| o)
            .filter(|o| !o.is_folder && names.iter().any(|n| n.eq_ignore_ascii_case(&o.name)))
            .collect();
        for (i, o) in todo.iter().enumerate() {
            dev.delete(&o.id).map_err(err)?;
            emit(&app, "activities", "deleted", &o.name, i as u64 + 1, todo.len() as u64, "");
        }
        Ok(todo.len())
    })
    .await
    .map_err(err)?
}

/// Sends courses and workouts (.fit) to the watch; it imports them from
/// GARMIN/NewFiles when it is disconnected.
#[tauri::command]
async fn send_fit(app: AppHandle, id: String, paths: Vec<String>) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut files = Vec::new();
        for p in &paths {
            let src = PathBuf::from(p);
            let b = std::fs::read(&src).map_err(err)?;
            if b.len() < 12 || &b[8..12] != b".FIT" {
                return Err(format!("{p} is not a FIT file"));
            }
            files.push((src.clone(), src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
        }
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        copy_to_watch(&app, &dev, "send", "GARMIN/NewFiles", &files)
    })
    .await
    .map_err(err)?
}

/// Opens the window on the monitor under the mouse cursor, at the place and
/// size it had on its monitor last time (kept inside this monitor), or in its
/// middle on the first start.
fn place_window(w: &tauri::WebviewWindow) {
    let monitor = w
        .cursor_position()
        .ok()
        .and_then(|c| w.monitor_from_point(c.x, c.y).ok().flatten())
        .or_else(|| w.primary_monitor().ok().flatten());
    let Some(m) = monitor else { return };
    let (scale, origin, area) = (m.scale_factor(), *m.position(), *m.size());
    let saved = w.state::<AppState>().settings.lock().unwrap().window;
    let p = saved.unwrap_or(Place { dx: -1.0, dy: -1.0, width: 520.0, height: 820.0, maximized: false });
    let pw = ((p.width * scale) as i32).min(area.width as i32);
    let ph = ((p.height * scale) as i32).min(area.height as i32);
    let (x, y) = if p.dx < 0.0 {
        ((area.width as i32 - pw) / 2, (area.height as i32 - ph) / 2)
    } else {
        (
            ((p.dx * scale) as i32).clamp(0, area.width as i32 - pw),
            ((p.dy * scale) as i32).clamp(0, area.height as i32 - ph),
        )
    };
    let _ = w.set_size(tauri::PhysicalSize::new(pw as u32, ph as u32));
    let _ = w.set_position(tauri::PhysicalPosition::new(origin.x + x, origin.y + y));
    if p.maximized {
        let _ = w.maximize();
    }
}

/// Keeps the window's place on its monitor in the settings in memory; it is
/// written to settings.json when the window closes. A minimised window is
/// left out (Windows moves it far off screen), and a maximised one keeps the
/// place it had before so that it restores to that.
fn remember_place(h: &AppHandle) {
    let Some(w) = h.get_webview_window("main") else { return };
    if w.is_minimized().unwrap_or(false) {
        return;
    }
    let maximized = w.is_maximized().unwrap_or(false);
    let st = h.state::<AppState>();
    let mut s = st.settings.lock().unwrap();
    let mut p = s.window.unwrap_or_default();
    p.maximized = maximized;
    if !maximized {
        if let (Ok(pos), Ok(size), Ok(Some(m))) = (w.outer_position(), w.inner_size(), w.current_monitor()) {
            let scale = m.scale_factor();
            p.dx = (pos.x - m.position().x) as f64 / scale;
            p.dy = (pos.y - m.position().y) as f64 / scale;
            p.width = size.width as f64 / scale;
            p.height = size.height as f64 / scale;
        }
    }
    s.window = Some(p);
}

fn main() {
    let data = paths::data_dir().map_err(err);
    let settings: Settings = data
        .as_ref()
        .ok()
        .and_then(|d| std::fs::read(d.join("settings.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            data: data.clone(),
            settings: Mutex::new(settings),
            _watch: Mutex::new(None),
            folders: Mutex::new(None),
        })
        .setup(move |app| {
            // Frameless: the title bar is part of the page. With the shadow
            // Windows 11 draws the rounded corners and the border, and the dark
            // theme makes that border the dark one Explorer has. The web view
            // keeps its profile in GarminSyncData as well so that nothing goes
            // to %LOCALAPPDATA%.
            let b = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
                .title("GarminSync")
                .theme(Some(tauri::Theme::Dark))
                .visible(false)
                .inner_size(520.0, 820.0)
                .min_inner_size(440.0, 600.0);
            #[cfg(not(target_os = "macos"))]
            let b = {
                let mut b = b.decorations(false).shadow(true);
                if let Ok(d) = &data {
                    b = b.data_directory(d.join("webview"));
                }
                b
            };
            // macOS: the window's own buttons over the page's title bar, and
            // WebKit's data where macOS keeps it for the app.
            #[cfg(target_os = "macos")]
            let b = b
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                .hidden_title(true)
                // in the middle of the page's 38 px toolbar (mac.css)
                .traffic_light_position(tauri::LogicalPosition::new(16.0, 19.0));
            let w = b.build()?;
            place_window(&w);
            let h = app.handle().clone();
            w.on_window_event(move |e| match e {
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => remember_place(&h),
                tauri::WindowEvent::CloseRequested { .. } => {
                    let st = h.state::<AppState>();
                    let s = st.settings.lock().unwrap();
                    let _ = save(&st, &s);
                }
                _ => {}
            });
            w.show()?;
            let h = app.handle().clone();
            if let Ok(w) = mtp::watch_devices(move || {
                if let Ok(d) = list_devices(&h) {
                    xmls().retain(|id, _| d.watches.iter().any(|w| &w.id == id));
                    let _ = h.emit("devices", d);
                }
            }) {
                *app.state::<AppState>()._watch.lock().unwrap() = Some(w);
            }
            let folders = app.state::<AppState>().settings.lock().unwrap().app_folders.clone();
            watch_folders(app.handle(), &folders);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            data_dir,
            forget_watch,
            fit_save,
            activities_delete,
            get_settings,
            set_backup_folder,
            set_app_folders,
            devices,
            device_info,
            check_updates,
            install,
            remove_map,
            map_preview,
            account,
            sign_in,
            sign_out,
            device_registered,
            register_device,
            backup,
            scan_apps,
            install_app,
            delete_files,
            remove_apps,
            get_keys,
            set_keys,
            import_keys,
            change_apps,
            cancel_app_changes,
            music_list,
            playlist_save,
            playlist_delete,
            music_add,
            maps_list,
            map_add,
            map_delete,
            activities_list,
            set_activity_folder,
            activities_save,
            send_fit,
            activities_restore,
            activities_connect,
            activities_upload,
        ])
        .run(tauri::generate_context!())
        .expect("GarminSync failed to start");
}

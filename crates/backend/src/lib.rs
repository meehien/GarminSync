//! What the GarminSync app does: the watch list, the update check and
//! install, apps, music, maps, activities, backup, the Garmin account and the
//! settings. The app (crates/app) calls these functions and only draws the
//! window. The functions block: the app runs them on worker threads. Long jobs report through
//! [`Events::progress`], the device list comes through [`Events::devices`]
//! whenever the system reports a change, and [`Events::apps`] says that a
//! watched app folder changed.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use garminsync_core::device_xml::DeviceXml;
use garminsync_core::mtp;
use garminsync_core::{ciq, connect, paths, updates};

pub use garminsync_core;

/// What the backend tells the app without being asked.
pub trait Events: Send + Sync {
    fn progress(&self, p: Progress);
    fn devices(&self, d: Devices);
    /// A .prg or .iq file in a watched app folder changed.
    fn apps(&self);
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Devices {
    pub watches: Vec<Watch>,
    /// Garmin devices connected in Garmin USB mode: the app cannot reach them
    /// until the watch is switched to MTP.
    pub garmin_mode: usize,
    /// Watches seen before which are not connected now.
    pub known: Vec<Known>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Watch {
    pub id: String,
    pub name: String,
    pub serial: String,
}

/// A watch remembered in settings.json so that it is shown while it is away.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Known {
    pub serial: String,
    pub name: String,
    pub last_seen: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Info {
    pub description: String,
    pub part_number: String,
    pub software: String,
    pub capacity: Option<u64>,
    pub free: Option<u64>,
    pub parts: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct UpdateList {
    pub offers: Vec<updates::Offer>,
    /// "universal", or the service's map type when GarminSync can not update
    /// this watch's maps yet.
    pub maps: String,
    /// Why the Connect IQ apps were not checked (not signed in, or the
    /// error), empty when they were.
    pub apps_note: String,
    /// Why the maps were not checked (the map service's error), empty when
    /// they were.
    pub maps_note: String,
    /// Whether the watch is registered in Garmin Connect, which only the
    /// Connect IQ updates need (None: not asked, as there are none).
    pub registered: Option<bool>,
    /// How many Connect IQ store apps were checked.
    pub apps_checked: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Progress {
    pub job: String,
    pub stage: String,
    pub part: String,
    pub done: u64,
    pub total: u64,
    pub message: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub backup_folder: Option<String>,
    pub language: Option<String>,
    pub app_folders: Vec<String>,
    pub known: Vec<Known>,
    pub window: Option<Place>,
    pub activity_folder: Option<String>,
    pub auto_save_activities: bool,
    /// What GarminSync installed, by app UUID, so that a changed build in a
    /// folder can be offered as an update.
    pub installed_builds: HashMap<String, InstalledBuild>,
    /// Activities put back on a watch from the activity folder, as
    /// "<unit id>|<file name>".
    pub restored: Vec<String>,
    /// GarminSync's own installation id for Garmin's upload settings
    /// (Express sends its installation GUID).
    pub client_guid: String,
    /// Serials of connected watches removed from the list: they stay out of
    /// it until they are unplugged, and come back at the next connection.
    pub hidden: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct InstalledBuild {
    pub md5: String,
    pub size: u64,
    pub path: String,
    pub at: u64,
}

/// Where the window was on its monitor, in logical pixels (physical pixels
/// divided by the monitor's scale), so that the same place and size can be
/// used on another monitor with another scale.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
#[serde(default)]
pub struct Place {
    /// Offset of the window from the top left corner of its monitor.
    pub dx: f64,
    pub dy: f64,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

impl Place {
    /// The place on the first start: no offset (the middle of the monitor), 520 x 820.
    pub const FIRST: Place = Place { dx: -1.0, dy: -1.0, width: 520.0, height: 820.0, maximized: false };

    /// The window's place on a monitor at `origin` of `area` physical pixels
    /// with `scale`: the saved size and offset, kept inside the monitor, or
    /// its middle when there is no offset. Returns (x, y, width, height) in
    /// physical pixels.
    pub fn on_monitor(&self, origin: (i32, i32), area: (u32, u32), scale: f64) -> (i32, i32, u32, u32) {
        let pw = ((self.width * scale) as i32).min(area.0 as i32);
        let ph = ((self.height * scale) as i32).min(area.1 as i32);
        let (x, y) = if self.dx < 0.0 {
            ((area.0 as i32 - pw) / 2, (area.1 as i32 - ph) / 2)
        } else {
            (((self.dx * scale) as i32).clamp(0, area.0 as i32 - pw), ((self.dy * scale) as i32).clamp(0, area.1 as i32 - ph))
        };
        (origin.0 + x, origin.1 + y, pw as u32, ph as u32)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Account {
    pub user: String,
    pub at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppScan {
    pub found: Vec<ciq::Found>,
    /// Why the folder scan stopped early (too many files or too deep).
    pub stopped: Option<String>,
    /// Connect IQ apps installed on the watch, from GARMIN/Apps/OUT.BIN.
    pub installed: Vec<garminsync_core::installed::InstalledApp>,
    /// .prg files still in GARMIN/Apps (copied, not installed yet, or kept
    /// there by older watches); these can be deleted directly.
    pub prg_files: Vec<FileRef>,
    /// Installed apps an IN.BIN on the watch removes when it is disconnected.
    pub pending_removal: Vec<String>,
    /// Every app, glance, watch face, music provider and activity in OUT.BIN.
    pub entries: Vec<garminsync_core::installed::Entry>,
    /// (uuid, kind, in_menu) that an IN.BIN on the watch changes.
    pub pending_menu: Vec<(String, u64, bool)>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FileRef {
    pub id: String,
    pub name: String,
    pub path: String,
    pub size: u64,
}

pub const AUDIO: &[&str] = &["mp3", "m4a", "m4b", "aac", "wav", "adts"];

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Track {
    pub id: String,
    /// Music, Podcasts or Audiobooks.
    pub section: String,
    /// Path below the section folder.
    pub path: String,
    pub size: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MusicList {
    pub tracks: Vec<Track>,
    pub free: Option<u64>,
    pub playlists: Vec<Playlist>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Playlist {
    /// The file name on the watch, e.g. Running.m3u8.
    pub file_name: String,
    /// Its tracks, "/" separated paths from the storage root.
    pub tracks: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Activity {
    pub name: String,
    pub size: u64,
    pub id: String,
    pub summary: Option<garminsync_core::fit::Summary>,
    pub saved: bool,
    /// False for an activity that is only in the activity folder.
    pub on_watch: bool,
    /// GarminSync already put it back on this watch.
    pub restored: bool,
}

/// What the sign-in window needs: Garmin's sign-in page, and what turns the
/// ticket it gives into the Connect token ([`Backend::sign_in_finish`]).
pub struct SignIn {
    pub url: String,
}

pub fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What identifies a watch: the serial number in a WPD device id
/// (usb#vid_091e&pid_535b#<serial>#{...}), or the product of a USB drive.
fn serial_of(id: &str) -> String {
    mtp::watch_key(id)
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

/// GarminDevice.xml of each connected watch as read first in the connection.
/// The watch rewrites the file after it connects (on some connections, a few
/// seconds in, with the map element files added), and a read during the
/// rewrite fails with E_FAIL. The jobs that run on connect therefore use this
/// copy; the update check reads the file again and falls back to it.
static XMLS: OnceLock<Mutex<HashMap<String, DeviceXml>>> = OnceLock::new();

fn xmls() -> std::sync::MutexGuard<'static, HashMap<String, DeviceXml>> {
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

/// The folder playlists go in: the MEDIA_PLAYLIST data type of the XML.
fn playlist_dir(dev: &mtp::Device, id: &str) -> String {
    read_xml(dev, id)
        .ok()
        .and_then(|x| x.input("MEDIA_PLAYLIST").map(|t| t.path.trim_end_matches('/').to_string()))
        .unwrap_or_else(|| "Music".into())
}

/// Local audio files to copy: the files given, and the audio files in the
/// folders given, each with the path it gets below the section folder (a
/// folder keeps its own name and sub-folders).
fn audio_sources(paths: &[String]) -> Vec<(PathBuf, String)> {
    fn is_audio(p: &std::path::Path) -> bool {
        AUDIO.contains(&p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase().as_str())
    }
    fn walk(dir: &std::path::Path, rel: &str, out: &mut Vec<(PathBuf, String)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                walk(&p, &format!("{rel}/{name}"), out);
            } else if is_audio(&p) {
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
        } else if is_audio(&p) {
            out.push((p, name));
        }
    }
    out
}

/// One GarminSync: its settings in GarminSyncData and what it watches.
pub struct Backend {
    data: Result<PathBuf, String>,
    settings: Mutex<Settings>,
    watch: Mutex<Option<mtp::DeviceWatch>>,
    folders: Mutex<Option<notify::RecommendedWatcher>>,
    events: OnceLock<Arc<dyn Events>>,
}

impl Backend {
    /// Reads settings.json from GarminSyncData. Nothing is watched until
    /// [`Backend::start`].
    pub fn new() -> Arc<Self> {
        let data = paths::data_dir().map_err(err);
        let settings: Settings = data
            .as_ref()
            .ok()
            .and_then(|d| std::fs::read(d.join("settings.json")).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Arc::new(Backend {
            data,
            settings: Mutex::new(settings),
            watch: Mutex::new(None),
            folders: Mutex::new(None),
            events: OnceLock::new(),
        })
    }

    /// Starts sending events: the device list on every change Windows (or
    /// libusb) reports, and changes in the app folders.
    pub fn start(self: &Arc<Self>, events: Arc<dyn Events>) {
        let _ = self.events.set(events);
        let b = Arc::downgrade(self);
        if let Ok(w) = mtp::watch_devices(move || {
            let Some(b) = b.upgrade() else { return };
            if let Ok(d) = b.list_devices() {
                xmls().retain(|id, _| d.watches.iter().any(|w| &w.id == id));
                if let Some(e) = b.events.get() {
                    e.devices(d);
                }
            }
        }) {
            *self.watch.lock().unwrap() = Some(w);
        }
        let folders = self.settings.lock().unwrap().app_folders.clone();
        self.watch_folders(&folders);
    }

    fn lang(&self) -> String {
        self.settings.lock().unwrap().language.clone().unwrap_or_else(|| "en_GB".into())
    }

    fn save(&self, s: &Settings) -> Result<(), String> {
        let p = self.data.clone()?.join("settings.json");
        std::fs::write(&p, serde_json::to_vec_pretty(s).map_err(err)?).map_err(err)
    }

    /// Writes the settings in memory to settings.json (the window's place is
    /// kept only in memory until then).
    pub fn save_settings(&self) -> Result<(), String> {
        let s = self.settings.lock().unwrap();
        self.save(&s)
    }

    /// Sends a progress event, e.g. from a window of the app.
    pub fn emit(&self, job: &str, stage: &str, part: &str, done: u64, total: u64, message: &str) {
        if let Some(e) = self.events.get() {
            e.progress(Progress { job: job.into(), stage: stage.into(), part: part.into(), done, total, message: message.into() });
        }
    }

    pub fn data_dir(&self) -> Result<String, String> {
        self.data.clone().map(|d| d.display().to_string())
    }

    pub fn get_settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    /// The window's place saved last time.
    pub fn window_place(&self) -> Option<Place> {
        self.settings.lock().unwrap().window
    }

    /// Keeps the window's place in the settings in memory; it is written to
    /// settings.json when the window closes.
    pub fn set_window_place(&self, p: Place) {
        self.settings.lock().unwrap().window = Some(p);
    }

    pub fn set_backup_folder(&self, folder: String) -> Result<(), String> {
        let mut s = self.settings.lock().unwrap();
        s.backup_folder = Some(folder);
        self.save(&s)
    }

    /// Removes a watch from the list: GarminSync forgets it, and a connected
    /// one stays out of the list until it is plugged in again. Nothing on the
    /// watch changes.
    pub fn forget_watch(&self, serial: String) -> Result<Devices, String> {
        {
            let mut s = self.settings.lock().unwrap();
            s.known.retain(|k| k.serial != serial);
            let connected = mtp::devices().map_err(err)?.iter().any(|d| serial_of(&d.id) == serial);
            if connected && !s.hidden.contains(&serial) {
                s.hidden.push(serial);
            }
            self.save(&s)?;
        }
        self.list_devices()
    }

    /// Lists the watches and remembers each one with the time it was seen.
    pub fn list_devices(&self) -> Result<Devices, String> {
        let watches: Vec<Watch> = mtp::devices()
            .map_err(err)?
            .into_iter()
            .filter(|d| mtp::is_garmin(&d.id))
            .map(|d| Watch { serial: serial_of(&d.id), name: mtp::watch_name(&d.id, &d.name), id: d.id })
            .collect();
        let mut s = self.settings.lock().unwrap();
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
        let _ = self.save(&s);
        let known = s.known.iter().filter(|k| !watches.iter().any(|w| w.serial == k.serial)).cloned().collect();
        Ok(Devices { watches, garmin_mode: mtp::garmin_mode_count(), known })
    }

    pub fn device_info(&self, id: &str) -> Result<Info, String> {
        let dev = mtp::Device::open(id, false).map_err(err)?;
        let x = read_xml(&dev, id)?;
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
    }

    pub fn check_updates(&self, id: &str) -> Result<UpdateList, String> {
        let lang = self.lang();
        let (dev, _, c) = check_for(id, &lang, false)?;
        let maps = c.map_service();
        let mut offers = c.offers();
        let (apps_note, apps_checked, registered) = match app_offers(&dev, &c.xml, &lang) {
            Ok((a, n, r)) => {
                offers.extend(a);
                (String::new(), n, r)
            }
            Err(e) => (e, 0, None),
        };
        Ok(UpdateList { offers, maps, apps_note, maps_note: c.map_error.clone().unwrap_or_default(), apps_checked, registered })
    }

    /// The signed-in account. A name saved as a GUID (Connect's displayName,
    /// kept by the first build of the sign-in) is looked up again once.
    pub fn account(&self) -> Result<Option<Account>, String> {
        let lang = self.lang();
        let Some(mut a) = connect::load_auth() else { return Ok(None) };
        if connect::looks_like_guid(&a.user) {
            if let Ok(name) = connect::Connect::new(&garminsync_core::keys::load(), &a, &lang).account_name() {
                a.user = name;
                connect::save_auth(&a).map_err(err)?;
            }
        }
        Ok(Some(Account { user: a.user, at: a.at }))
    }

    /// The bytes of the downloads kept (installs that did not finish, map pictures).
    pub fn downloads_size(&self) -> Result<u64, String> {
        garminsync_core::cache::size().map_err(err)
    }

    /// Deletes them all; the bytes freed.
    pub fn clear_downloads(&self) -> Result<u64, String> {
        garminsync_core::cache::clear().map_err(err)
    }

    pub fn sign_out(&self) -> Result<(), String> {
        connect::sign_out().map_err(err)
    }

    /// What a sign-in window opens: Garmin's sign-in page. Fails without the
    /// service keys.
    pub fn sign_in_start(&self) -> Result<SignIn, String> {
        if !garminsync_core::keys::load().has_oauth() {
            return Err("Garmin's service keys are missing: import them in Settings first.".into());
        }
        Ok(SignIn { url: connect::sign_in_url(&self.lang()) })
    }

    /// Trades the service ticket the sign-in page gave for the Connect token
    /// and keeps it (encrypted) in GarminSyncData.
    pub fn sign_in_finish(&self, ticket: &str, service: &str) -> Result<Account, String> {
        let keys = garminsync_core::keys::load();
        let a = connect::Connect::sign_in(&keys, ticket, service, &self.lang()).and_then(|a| connect::save_auth(&a).map(|_| a)).map_err(err)?;
        Ok(Account { user: a.user, at: a.at })
    }

    /// Whether the watch is registered to the signed-in account in Connect.
    pub fn device_registered(&self, id: &str) -> Result<bool, String> {
        let lang = self.lang();
        let dev = mtp::Device::open(id, false).map_err(err)?;
        let x = read_xml(&dev, id)?;
        connect(&lang)?.registered(&x.unit_id).map_err(err)
    }

    /// Registers the watch to the signed-in account (asked each time).
    pub fn register_device(&self, id: &str) -> Result<(), String> {
        let lang = self.lang();
        let dev = mtp::Device::open(id, false).map_err(err)?;
        let x = read_xml(&dev, id)?;
        connect(&lang)?.register(&x.raw).map_err(err)
    }

    /// A map's coverage image (its bytes and "png" or "jpeg"), downloaded
    /// once into GarminSyncData/cache/previews.
    pub fn map_preview_image(&self, url: &str) -> Result<(Vec<u8>, &'static str), String> {
        use md5::{Digest, Md5};
        if !url.starts_with("https://download.garmin.com/") {
            return Err("not a Garmin preview".to_string());
        }
        let lower = url.to_ascii_lowercase();
        let ext = if lower.ends_with(".jpg") || lower.ends_with(".jpeg") { "jpeg" } else { "png" };
        let dir = paths::cache_dir().map_err(err)?.join("previews");
        let file = dir.join(format!("{}.{ext}", hex::encode(Md5::digest(url.as_bytes()))));
        let bytes = match std::fs::read(&file) {
            Ok(b) => b,
            Err(_) => {
                let b = ureq::get(url).call().map_err(err)?.body_mut().with_config().limit(16 << 20).read_to_vec().map_err(err)?;
                std::fs::create_dir_all(&dir).map_err(err)?;
                std::fs::write(&file, &b).map_err(err)?;
                b
            }
        };
        Ok((bytes, ext))
    }

    /// A map's coverage image as a data URL.
    pub fn map_preview(&self, url: &str) -> Result<String, String> {
        let (bytes, ext) = self.map_preview_image(url)?;
        Ok(format!("data:image/{ext};base64,{}", updates::base64_encode(&bytes)))
    }

    /// Removes an installed Garmin map (its tiles and unlock file).
    pub fn remove_map(&self, id: &str, key: &str) -> Result<(), String> {
        let (dev, _, check) = check_for(id, &self.lang(), true)?;
        for f in garminsync_core::install::remove_map(&dev, &check, key).map_err(err)? {
            self.emit("maps", "deleted", &f, 1, 1, "");
        }
        Ok(())
    }

    /// Installs the offers named by `keys` (software parts and maps).
    pub fn install(&self, id: &str, keys: &[String]) -> Result<(), String> {
        use garminsync_core::install::{Progress as P, install};
        let lang = self.lang();
        let salt = garminsync_core::keys::load().download_salt;
        if salt.is_empty() && keys.iter().any(|k| k.starts_with("map:") || k.starts_with("file:")) {
            return Err("Map downloads need Garmin's service keys: import them in Settings first.".to_string());
        }
        let (dev, svc, check) = check_for(id, &lang, true)?;
        let mut progress = |p: P| match p {
            P::Download { part, done, total } => self.emit("install", "download", part, done, total, ""),
            P::Transfer { part, done, total } => self.emit("install", "transfer", part, done, total, ""),
            P::Installed { part } => self.emit("install", "installed", part, 1, 1, ""),
        };
        install(&dev, &svc, &check, keys, &salt, &mut progress).map_err(err)?;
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
        self.emit("install", "done", "", 1, 1, "Disconnect the watch: it installs system software after that.");
        Ok(())
    }

    pub fn backup(&self, id: &str, folder: &str, system_only: bool) -> Result<String, String> {
        use garminsync_core::dump;
        let dev = mtp::Device::open(id, false).map_err(err)?;
        let x = read_xml(&dev, id)?;
        let kind = if system_only { "system" } else { "full" };
        let name: String = x.description.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let out = PathBuf::from(folder).join(format!("backup_{name}_{kind}_{}", now()));
        let mut files = 0u64;
        dump::dump(&dev, &out, &dump::Options { skip_existing: false, system_only }, &mut |line| {
            if line.starts_with("FILE ") {
                files += 1;
                self.emit("backup", "file", "", files, 0, line.splitn(4, ' ').nth(3).unwrap_or(""));
            } else if line.starts_with("ERROR") {
                self.emit("backup", "error", "", files, 0, line);
            }
        })
        .map_err(err)?;
        self.emit("backup", "done", "", files, files, &out.display().to_string());
        Ok(out.display().to_string())
    }

    /// Watches the app folders and sends "apps" when a .prg or .iq in them changes.
    fn watch_folders(self: &Self, folders: &[String]) {
        use notify::{RecursiveMode, Watcher};
        let events = self.events.get().cloned();
        let w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(e) = res {
                let relevant = e.paths.iter().any(|p| {
                    matches!(p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase()).as_deref(), Some("prg" | "iq"))
                });
                if relevant {
                    if let Some(ev) = &events {
                        ev.apps();
                    }
                }
            }
        });
        let mut slot = self.folders.lock().unwrap();
        *slot = None;
        if let Ok(mut w) = w {
            for f in folders {
                let _ = w.watch(std::path::Path::new(f), RecursiveMode::Recursive);
            }
            *slot = Some(w);
        }
    }

    pub fn set_app_folders(&self, folders: Vec<String>) -> Result<(), String> {
        {
            let mut s = self.settings.lock().unwrap();
            s.app_folders = folders.clone();
            self.save(&s)?;
        }
        self.watch_folders(&folders);
        Ok(())
    }

    pub fn scan_apps(&self, id: &str) -> Result<AppScan, String> {
        let folders: Vec<PathBuf> = self.settings.lock().unwrap().app_folders.iter().map(PathBuf::from).collect();
        // Read-write: listing the hidden folder of the installed apps needs it.
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let x = read_xml(&dev, id)?;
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
        let (mut pending_removal, pending_menu) = match (&out_bin, &in_bin) {
            (Some(o), Some(i)) => garminsync_core::installed::pending_changes(o, i).unwrap_or_default(),
            _ => (Vec::new(), Vec::new()),
        };
        // An app whose file is gone is removed at the next disconnect, also
        // when IN.BIN does not list it (music providers).
        if let Some(o) = &out_bin {
            for u in garminsync_core::install::removed_apps(&dev, &x, o).unwrap_or_default() {
                if !pending_removal.contains(&u) {
                    pending_removal.push(u);
                }
            }
        }
        let entries = out_bin.as_deref().map(|b| garminsync_core::installed::entries(b).unwrap_or_default()).unwrap_or_default();
        Ok(AppScan { found, stopped, installed, prg_files, pending_removal, entries, pending_menu })
    }

    pub fn install_app(&self, id: &str, path: &str) -> Result<String, String> {
        let folders: Vec<PathBuf> = self.settings.lock().unwrap().app_folders.iter().map(PathBuf::from).collect();
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let x = read_xml(&dev, id)?;
        let watch = ciq::Watch { part_number: &x.part_number, description: &x.description };
        let f = ciq::scan(&folders, &watch, &ciq::devices(false))
            .found
            .into_iter()
            .find(|f| f.path == PathBuf::from(path))
            .ok_or_else(|| format!("{path} is no longer in the app folders"))?;
        let (name, bytes) = ciq::payload(&f, &x.part_number).map_err(err)?;
        let total = bytes.len() as u64;
        let digest = {
            use md5::Digest;
            hex::encode(md5::Md5::digest(&bytes))
        };
        dev.replace_file("GARMIN/Apps", &name, total, &mut &bytes[..], &mut |done| self.emit("app", "transfer", &name, done, total, ""))
            .map_err(err)?;
        if let Some(u) = &f.uuid {
            let mut s = self.settings.lock().unwrap();
            s.installed_builds.insert(u.clone(), InstalledBuild { md5: digest, size: total, path: path.to_string(), at: now() });
            let _ = self.save(&s);
        }
        self.emit("app", "done", &name, total, total, &format!("{name} is on the watch. Disconnect it to use it."));
        Ok(name)
    }

    pub fn get_keys(&self) -> garminsync_core::keys::GarminKeys {
        garminsync_core::keys::load()
    }

    pub fn set_keys(&self, keys: &garminsync_core::keys::GarminKeys) -> Result<(), String> {
        garminsync_core::keys::save(keys).map_err(err)
    }

    /// Imports the keys from an installed Garmin Express (the default folder,
    /// or `dir`), saves and returns them.
    pub fn import_keys(&self, dir: Option<String>) -> Result<garminsync_core::keys::GarminKeys, String> {
        use garminsync_core::keys;
        let dir = PathBuf::from(dir.unwrap_or_else(|| keys::EXPRESS_DIR.to_string()));
        let k = keys::import_from_express(&dir, &keys::load()).map_err(err)?;
        keys::save(&k).map_err(err)?;
        Ok(k)
    }

    /// Asks the watch to remove installed apps: writes GARMIN/Apps/IN.BIN, the
    /// list of apps to keep, which the watch applies when it is disconnected.
    pub fn remove_apps(&self, id: &str, uuids: &[String]) -> Result<(), String> {
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let x = read_xml(&dev, id)?;
        garminsync_core::install::remove_apps(&dev, &x, uuids).map_err(err)?;
        Ok(())
    }

    /// Changes which apps the watch keeps and which are in its menus (IN.BIN).
    pub fn change_apps(&self, id: &str, changes: &[garminsync_core::installed::Change]) -> Result<(), String> {
        use garminsync_core::installed::Change;
        let dev = mtp::Device::open(id, true).map_err(err)?;
        // A removal deletes the app's file as well (install::remove_apps).
        let uninstall: Vec<String> = changes.iter().filter_map(|c| if let Change::Uninstall { uuid } = c { Some(uuid.clone()) } else { None }).collect();
        if !uninstall.is_empty() {
            let x = read_xml(&dev, id)?;
            garminsync_core::install::remove_apps(&dev, &x, &uninstall).map_err(err)?;
        }
        let out = dev.read_path("GARMIN/Apps/OUT.BIN").map_err(err)?;
        let pending = garminsync_core::install::pending_list(&dev).map_err(err)?;
        let req = garminsync_core::installed::change_request(&out, pending.as_deref(), changes).map_err(err)?;
        dev.replace_file("GARMIN/Apps", "IN.BIN", req.len() as u64, &mut &req[..], &mut |_| {}).map(|_| ()).map_err(err)
    }

    /// Drops the changes waiting for the watch to be disconnected (deletes IN.BIN).
    pub fn cancel_app_changes(&self, id: &str) -> Result<(), String> {
        let dev = mtp::Device::open(id, true).map_err(err)?;
        if let Some(o) = dev.find("GARMIN/Apps/IN.BIN").map_err(err)? {
            dev.delete(&o.id).map_err(err)?;
        }
        Ok(())
    }

    /// Deletes files on the watch by object id (e.g. a .prg left in
    /// GARMIN/Apps, music, a map added by the user). The caller decides what
    /// may be deleted.
    pub fn delete_files(&self, id: &str, ids: &[String]) -> Result<usize, String> {
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let mut n = 0;
        for o in ids {
            dev.delete(o).map_err(err)?;
            n += 1;
        }
        Ok(n)
    }

    pub fn music_list(&self, id: &str) -> Result<MusicList, String> {
        let dev = mtp::Device::open(id, false).map_err(err)?;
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
        if let Some(d) = dev.find(&playlist_dir(&dev, id)).map_err(err)? {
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
        Ok(MusicList { tracks, free: dev.free_bytes(), playlists })
    }

    /// Writes a playlist (replacing one of the same name). `old` is the file
    /// of a playlist being renamed, deleted once the new one is written.
    pub fn playlist_save(&self, id: &str, name: &str, tracks: &[String], old: Option<String>) -> Result<String, String> {
        use garminsync_core::playlist;
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let dir = playlist_dir(&dev, id);
        let file = playlist::file_name(name);
        let b = playlist::m3u8(tracks);
        dev.replace_file(&dir, &file, b.len() as u64, &mut &b[..], &mut |_| {}).map_err(err)?;
        if let Some(old) = old.filter(|o| !o.eq_ignore_ascii_case(&file)) {
            if let Some(o) = dev.find(&format!("{dir}/{old}")).map_err(err)? {
                dev.delete(&o.id).map_err(err)?;
            }
        }
        Ok(file)
    }

    /// Deletes a playlist file; its tracks stay on the watch.
    pub fn playlist_delete(&self, id: &str, file_name: &str) -> Result<(), String> {
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let dir = playlist_dir(&dev, id);
        let o = dev.find(&format!("{dir}/{file_name}")).map_err(err)?.ok_or("the playlist is not on the watch")?;
        dev.delete(&o.id).map_err(err)
    }

    /// Copies local files to the watch with progress, each to `dir/rel`.
    fn copy_to_watch(&self, dev: &mtp::Device, job: &str, dir: &str, files: &[(PathBuf, String)]) -> Result<usize, String> {
        let total: u64 = files.iter().map(|(p, _)| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum();
        let mut done = 0u64;
        for (i, (src, rel)) in files.iter().enumerate() {
            let size = std::fs::metadata(src).map_err(err)?.len();
            let (sub, name) = rel.rsplit_once('/').map(|(a, b)| (format!("{dir}/{a}"), b.to_string())).unwrap_or((dir.to_string(), rel.clone()));
            let mut f = std::fs::File::open(src).map_err(err)?;
            let label = format!("{} ({}/{})", name, i + 1, files.len());
            dev.replace_file(&sub, &name, size, &mut f, &mut |n| self.emit(job, "transfer", &label, done + n, total, "")).map_err(err)?;
            done += size;
        }
        self.emit(job, "done", "", total, total, &format!("{} file(s) copied to the watch", files.len()));
        Ok(files.len())
    }

    pub fn music_add(&self, id: &str, paths: &[String], section: &str) -> Result<usize, String> {
        if !["Music", "Podcasts", "Audiobooks"].contains(&section) {
            return Err(format!("unknown section {section}"));
        }
        let files = audio_sources(paths);
        if files.is_empty() {
            return Err("no MP3, M4A, M4B, AAC or WAV files in what was chosen".into());
        }
        let dev = mtp::Device::open(id, true).map_err(err)?;
        self.copy_to_watch(&dev, "music", section, &files)
    }

    pub fn maps_list(&self, id: &str) -> Result<(Vec<garminsync_core::maps::MapFile>, Option<u64>), String> {
        use garminsync_core::maps::{MapFile, header_name};
        let dev = mtp::Device::open(id, false).map_err(err)?;
        let x = read_xml(&dev, id)?;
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
        Ok((maps, dev.free_bytes()))
    }

    pub fn map_add(&self, id: &str, paths: &[String]) -> Result<usize, String> {
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let g = dev.find("GARMIN").map_err(err)?.ok_or("no GARMIN folder")?;
        let taken: Vec<String> = dev.children(&g.id).map_err(err)?.into_iter().map(|o| o.name.to_ascii_lowercase()).collect();
        let mut files: Vec<(PathBuf, String)> = Vec::new();
        for p in paths {
            let src = PathBuf::from(p);
            let head = std::fs::read(&src).map_err(err).map(|b| b.into_iter().take(0x84).collect::<Vec<u8>>())?;
            if garminsync_core::maps::header_name(&head).is_none() {
                return Err(format!("{p} is not a Garmin map (.img)"));
            }
            // Never replace a file already on the watch: give the new map a free name.
            let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("map".into());
            let mut name = format!("{stem}.img");
            let mut n = 1;
            while taken.contains(&name.to_ascii_lowercase()) || files.iter().any(|(_, f)| f.eq_ignore_ascii_case(&name)) {
                name = format!("{stem}_{n}.img");
                n += 1;
            }
            files.push((src, name));
        }
        self.copy_to_watch(&dev, "maps", "GARMIN", &files)
    }

    pub fn map_delete(&self, id: &str, file_name: &str) -> Result<(), String> {
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let x = read_xml(&dev, id)?;
        if x.parts.iter().any(|p| p.file_name.eq_ignore_ascii_case(file_name)) {
            return Err(format!("{file_name} is a Garmin map and is managed by Garmin's updates"));
        }
        let stem = file_name.rsplit_once('.').map(|(a, _)| a).unwrap_or(file_name);
        if dev.find(&format!("GARMIN/{stem}.gma")).map_err(err)?.is_some() {
            return Err(format!("{file_name} is an unlocked Garmin map"));
        }
        let o = dev.find(&format!("GARMIN/{file_name}")).map_err(err)?.ok_or("not on the watch")?;
        dev.delete(&o.id).map_err(err)
    }

    /// Summaries already read, so a FIT file is read from the watch only once.
    fn activity_cache(&self) -> HashMap<String, garminsync_core::fit::Summary> {
        self.data
            .as_ref()
            .ok()
            .and_then(|d| std::fs::read(d.join("activity-cache.json")).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .map(|mut c: HashMap<String, garminsync_core::fit::Summary>| {
                // the entries of an older version do not have everything
                c.retain(|k, _| k.starts_with("3:"));
                c
            })
            .unwrap_or_default()
    }

    pub fn activities_list(&self, id: &str) -> Result<Vec<Activity>, String> {
        let mut cache = self.activity_cache();
        let folder = self.settings.lock().unwrap().activity_folder.clone();
        let dev = mtp::Device::open(id, false).map_err(err)?;
        let mut out = Vec::new();
        for (p, o) in dev.walk("GARMIN/Activity").map_err(err)? {
            if o.is_folder || !p.to_ascii_lowercase().ends_with(".fit") {
                continue;
            }
            let size = o.size.unwrap_or(0);
            let key = format!("3:{}:{}", o.name, size);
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
        // Activities saved on the computer that the watch no longer has can
        // be put back (see activities_restore).
        if let Some(f) = &folder {
            let unit = read_xml(&dev, id).map(|x| x.unit_id).unwrap_or_default();
            let restored = self.settings.lock().unwrap().restored.clone();
            let entries = std::fs::read_dir(f).map(|d| d.flatten().collect::<Vec<_>>()).unwrap_or_default();
            for e in entries {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.to_ascii_lowercase().ends_with(".fit") || out.iter().any(|a| a.on_watch && a.name.eq_ignore_ascii_case(&name)) {
                    continue;
                }
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                let key = format!("3:{name}:{size}");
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
        if let Ok(d) = &self.data {
            let _ = std::fs::write(d.join("activity-cache.json"), serde_json::to_vec(&cache).unwrap_or_default());
        }
        out.sort_by(|a, b| b.summary.as_ref().and_then(|s| s.start).cmp(&a.summary.as_ref().and_then(|s| s.start)).then(b.name.cmp(&a.name)));
        Ok(out)
    }

    pub fn set_activity_folder(&self, folder: Option<String>, auto_save: bool) -> Result<(), String> {
        let mut s = self.settings.lock().unwrap();
        s.activity_folder = folder;
        s.auto_save_activities = auto_save;
        self.save(&s)
    }

    /// Copies the activities that are not in the activity folder yet (or the
    /// ones named) from the watch to it.
    pub fn activities_save(&self, id: &str, names: Option<Vec<String>>) -> Result<usize, String> {
        let folder = self.settings.lock().unwrap().activity_folder.clone().ok_or("choose an activity folder first")?;
        let folder = PathBuf::from(folder);
        std::fs::create_dir_all(&folder).map_err(err)?;
        let dev = mtp::Device::open(id, false).map_err(err)?;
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
            dev.read_to(&o.id, &mut f, &mut |n| self.emit("activities", "transfer", &label, done + n, total, "")).map_err(err)?;
            drop(f);
            std::fs::rename(&part, folder.join(&o.name)).map_err(err)?;
            done += o.size.unwrap_or(0);
        }
        self.emit("activities", "done", "", total, total, &format!("{} activit(ies) saved to {}", todo.len(), folder.display()));
        Ok(todo.len())
    }

    /// Which activities Connect already has, by FIT time_created: the
    /// activity id, or None when Connect does not have it. `list` has the
    /// time_created of each and the watch that recorded it; without one it
    /// is the watch `id`.
    pub fn activities_connect(&self, id: &str, list: &[(u32, Option<u32>)]) -> Result<HashMap<String, Option<u64>>, String> {
        let conn = connect(&self.lang())?;
        let dev = mtp::Device::open(id, false).map_err(err)?;
        let unit = read_xml(&dev, id)?.unit_id;
        drop(dev);
        let mut by_watch: std::collections::BTreeMap<String, Vec<u32>> = Default::default();
        for (created, by) in list {
            by_watch.entry(by.map_or_else(|| unit.clone(), |b| b.to_string())).or_default().push(*created);
        }
        let mut out = HashMap::new();
        for (watch, created) in by_watch {
            out.extend(conn.activity_matches(&watch, &created).map_err(err)?.into_iter().map(|(k, v)| (k.to_string(), v)));
        }
        Ok(out)
    }

    /// Uploads activities from the watch to Garmin Connect, to the addresses
    /// Garmin's upload settings give for activities (FIT_TYPE_4). Returns the
    /// result per file: "uploaded" or "already in Connect".
    pub fn activities_upload(&self, id: &str, names: &[String]) -> Result<Vec<(String, String)>, String> {
        let lang = self.lang();
        let guid = {
            let mut s = self.settings.lock().unwrap();
            if s.client_guid.is_empty() {
                use md5::{Digest, Md5};
                let h = hex::encode(Md5::digest(format!("{:?}{}", std::time::SystemTime::now(), std::process::id())));
                s.client_guid = format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]);
                self.save(&s)?;
            }
            s.client_guid.clone()
        };
        let conn = connect(&lang)?;
        let dev = mtp::Device::open(id, false).map_err(err)?;
        let unit = read_xml(&dev, id)?.unit_id;
        let places: Vec<(String, bool)> =
            conn.upload_locations(&unit, &guid).map_err(err)?.into_iter().filter(|(t, ..)| t == "FIT_TYPE_4").map(|(_, u, s)| (u, s)).collect();
        if places.is_empty() {
            return Err("Garmin's upload settings for this watch have no place for activities".into());
        }
        let files = dev.walk("GARMIN/Activity").map_err(err)?;
        let mut out = Vec::new();
        let mut refused: Vec<String> = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let Some((_, o)) = files.iter().find(|(_, o)| o.name.eq_ignore_ascii_case(name)) else { continue };
            let mut data = Vec::new();
            dev.read_to(&o.id, &mut data, &mut |_| {}).map_err(err)?;
            let mut took = false;
            let mut why = None;
            for (url, signed) in &places {
                match conn.upload(url, *signed, &data) {
                    Ok(t) => took |= t,
                    Err(e) if connect::about_the_file(&e) => why = Some(err(e)),
                    Err(e) => return Err(err(e)),
                }
            }
            // A file Connect refuses does not keep the others.
            if let Some(e) = why {
                self.emit("upload", "error", name, 0, 0, &format!("error: {name}: {e}"));
                refused.push(format!("{name}: {e}"));
                continue;
            }
            self.emit("upload", "transfer", name, i as u64 + 1, names.len() as u64, "");
            out.push((name.clone(), if took { "uploaded" } else { "already in Connect" }.to_string()));
        }
        if let Some(first) = refused.first() {
            return Err(format!("{} of {} not uploaded, {first}", refused.len(), refused.len() + out.len()));
        }
        Ok(out)
    }

    /// Puts activities from the activity folder back on the watch: the watch
    /// takes activity files (FIT type 4) in from GARMIN/NewFiles when it is
    /// disconnected, as GarminDevice.xml says. What was restored is kept per
    /// watch so it is not sent twice.
    pub fn activities_restore(&self, id: &str, names: &[String]) -> Result<usize, String> {
        let folder = self.settings.lock().unwrap().activity_folder.clone().ok_or("no activity folder chosen")?;
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let unit = read_xml(&dev, id)?.unit_id;
        let files: Vec<(PathBuf, String)> = names.iter().map(|n| (PathBuf::from(&folder).join(n), n.clone())).collect();
        let n = self.copy_to_watch(&dev, "restore", "GARMIN/NewFiles", &files)?;
        let mut s = self.settings.lock().unwrap();
        for name in names {
            let k = format!("{unit}|{name}");
            if !s.restored.contains(&k) {
                s.restored.push(k);
            }
        }
        self.save(&s)?;
        Ok(n)
    }

    /// Saves the courses and workouts of the watch into Courses and Workouts
    /// in the activity folder: the folders GarminDevice.xml gives for FIT file
    /// types 6 (course) and 5 (workout) going out of the watch. Files the
    /// folder has already (same name and size) are left out. Returns
    /// (courses, workouts) saved.
    pub fn fit_save(&self, id: &str) -> Result<(usize, usize), String> {
        let folder = PathBuf::from(self.settings.lock().unwrap().activity_folder.clone().ok_or("choose an activity folder first")?);
        let dev = mtp::Device::open(id, false).map_err(err)?;
        let x = read_xml(&dev, id)?;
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
            dev.read_to(&o.id, &mut f, &mut |n| self.emit("fit", "transfer", &label, done + n, total, "")).map_err(err)?;
            drop(f);
            std::fs::rename(&part, out.join(&o.name)).map_err(err)?;
            done += o.size.unwrap_or(0);
            if *k == 0 {
                counts.0 += 1
            } else {
                counts.1 += 1
            }
        }
        Ok(counts)
    }

    /// Deletes activities from the watch (GARMIN/Activity) by file name, e.g.
    /// to make room on the small drive of a Venu Sq. Returns how many went.
    pub fn activities_delete(&self, id: &str, names: &[String]) -> Result<usize, String> {
        let dev = mtp::Device::open(id, true).map_err(err)?;
        let todo: Vec<mtp::Object> = dev
            .walk("GARMIN/Activity")
            .map_err(err)?
            .into_iter()
            .map(|(_, o)| o)
            .filter(|o| !o.is_folder && names.iter().any(|n| n.eq_ignore_ascii_case(&o.name)))
            .collect();
        for (i, o) in todo.iter().enumerate() {
            dev.delete(&o.id).map_err(err)?;
            self.emit("activities", "deleted", &o.name, i as u64 + 1, todo.len() as u64, "");
        }
        Ok(todo.len())
    }

    /// Sends courses and workouts (.fit) to the watch; it imports them from
    /// GARMIN/NewFiles when it is disconnected.
    pub fn send_fit(&self, id: &str, paths: &[String]) -> Result<usize, String> {
        let mut files = Vec::new();
        for p in paths {
            let src = PathBuf::from(p);
            let b = std::fs::read(&src).map_err(err)?;
            if b.len() < 12 || &b[8..12] != b".FIT" {
                return Err(format!("{p} is not a FIT file"));
            }
            files.push((src.clone(), src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
        }
        let dev = mtp::Device::open(id, true).map_err(err)?;
        self.copy_to_watch(&dev, "send", "GARMIN/NewFiles", &files)
    }
}

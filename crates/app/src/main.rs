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
use garminsync_core::{ciq, paths, updates};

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
struct Row {
    part: String,
    description: String,
    installed: Option<String>,
    offered: Option<String>,
    action: String,
    size: i64,
    target: String,
    changelog: Vec<String>,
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

/// The serial number in a WPD device id: usb#vid_091e&pid_535b#<serial>#{...}.
fn serial_of(id: &str) -> String {
    id.split('#').nth(2).unwrap_or(id).to_ascii_lowercase()
}

/// Lists the watches and remembers each one with the time it was seen.
fn list_devices(app: &AppHandle) -> Result<Devices, String> {
    let watches: Vec<Watch> = mtp::devices()
        .map_err(err)?
        .into_iter()
        .filter(|d| d.id.to_lowercase().contains("vid_091e"))
        .map(|d| Watch { serial: serial_of(&d.id), id: d.id, name: d.name })
        .collect();
    let st = app.state::<AppState>();
    let mut s = st.settings.lock().unwrap();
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

fn read_xml(dev: &mtp::Device) -> Result<DeviceXml, String> {
    let raw = dev.read_path("GARMIN/GarminDevice.xml").map_err(err)?;
    DeviceXml::parse(&String::from_utf8_lossy(&raw)).map_err(err)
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
        let x = read_xml(&dev)?;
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

fn plan_for(id: &str, language: &str) -> Result<(mtp::Device, Vec<updates::PlanItem>), String> {
    let dev = mtp::Device::open(id, true).map_err(err)?;
    let x = read_xml(&dev)?;
    let reply = updates::query(&x, language).map_err(err)?;
    Ok((dev, updates::plan(&x, &reply)))
}

#[tauri::command]
async fn check_updates(st: State<'_, AppState>, id: String) -> Result<Vec<Row>, String> {
    let lang = st.settings.lock().unwrap().language.clone().unwrap_or_else(|| "en_GB".into());
    tauri::async_runtime::spawn_blocking(move || {
        let (_, plan) = plan_for(&id, &lang)?;
        Ok(plan
            .into_iter()
            .filter(|i| i.update.file_type == "Firmware")
            .map(|i| {
                let (d, f) = i.update.target();
                Row {
                    part: i.update.part_number.clone(),
                    description: i.update.description.clone(),
                    installed: i.installed.as_ref().map(|v| v.to_string()),
                    offered: i.offered.as_ref().map(|v| v.to_string()),
                    action: format!("{:?}", i.action),
                    size: i.update.files.iter().map(|f| f.size).sum(),
                    target: format!("{d}/{f}"),
                    changelog: i.update.changelog.clone(),
                }
            })
            .collect())
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn install(app: AppHandle, st: State<'_, AppState>, id: String, parts: Vec<String>) -> Result<(), String> {
    use garminsync_core::install::{Progress as P, install};
    let lang = st.settings.lock().unwrap().language.clone().unwrap_or_else(|| "en_GB".into());
    tauri::async_runtime::spawn_blocking(move || {
        let (dev, plan) = plan_for(&id, &lang)?;
        let items: Vec<&updates::PlanItem> = plan
            .iter()
            .filter(|i| i.action == updates::Action::Update)
            .filter(|i| parts.iter().any(|p| i.update.part_number.trim_end_matches("-META") == p))
            .collect();
        install(&dev, &items, &mut |p| match p {
            P::Download { part, done, total } => emit(&app, "install", "download", part, done, total, ""),
            P::Transfer { part, done, total } => emit(&app, "install", "transfer", part, done, total, ""),
            P::Installed { part } => emit(&app, "install", "installed", part, 1, 1, ""),
        })
        .map_err(err)?;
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
        let x = read_xml(&dev)?;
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
    /// GARMIN/Apps/*.prg on the watch. Newer watches move installed apps into
    /// storage that MTP does not show, so this can be empty.
    on_watch: Vec<String>,
}

#[tauri::command]
async fn scan_apps(st: State<'_, AppState>, id: String) -> Result<AppScan, String> {
    let folders: Vec<PathBuf> = st.settings.lock().unwrap().app_folders.iter().map(PathBuf::from).collect();
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, false).map_err(err)?;
        let x = read_xml(&dev)?;
        let found = ciq::scan(&folders, &ciq::Watch { part_number: &x.part_number, description: &x.description });
        let on_watch = match dev.find("GARMIN/Apps").map_err(err)? {
            Some(a) => dev
                .children(&a.id)
                .map_err(err)?
                .into_iter()
                .filter(|o| !o.is_folder && o.name.to_ascii_lowercase().ends_with(".prg"))
                .map(|o| o.name)
                .collect(),
            None => Vec::new(),
        };
        Ok(AppScan { found, on_watch })
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn install_app(app: AppHandle, st: State<'_, AppState>, id: String, path: String) -> Result<String, String> {
    let folders: Vec<PathBuf> = st.settings.lock().unwrap().app_folders.iter().map(PathBuf::from).collect();
    tauri::async_runtime::spawn_blocking(move || {
        let dev = mtp::Device::open(&id, true).map_err(err)?;
        let x = read_xml(&dev)?;
        let watch = ciq::Watch { part_number: &x.part_number, description: &x.description };
        let f = ciq::scan(&folders, &watch)
            .into_iter()
            .find(|f| f.path == PathBuf::from(&path))
            .ok_or_else(|| format!("{path} is no longer in the app folders"))?;
        let (name, bytes) = ciq::payload(&f, &x.part_number).map_err(err)?;
        let total = bytes.len() as u64;
        dev.replace_file("GARMIN/Apps", &name, total, &mut &bytes[..], &mut |done| {
            emit(&app, "app", "transfer", &name, done, total, "")
        })
        .map_err(err)?;
        emit(&app, "app", "done", &name, total, total, &format!("{name} is on the watch. Disconnect it to use it."));
        Ok(name)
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
            // Frameless: the title bar is part of the page. The web view keeps
            // its profile in GarminSyncData as well so that nothing goes to %LOCALAPPDATA%.
            let mut b = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
                .title("GarminSync")
                .decorations(false)
                .shadow(true)
                .visible(false)
                .inner_size(520.0, 820.0)
                .min_inner_size(440.0, 600.0);
            if let Ok(d) = &data {
                b = b.data_directory(d.join("webview"));
            }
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
            get_settings,
            set_backup_folder,
            set_app_folders,
            devices,
            device_info,
            check_updates,
            install,
            backup,
            scan_apps,
            install_app,
        ])
        .run(tauri::generate_context!())
        .expect("GarminSync failed to start");
}

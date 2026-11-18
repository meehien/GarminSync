#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! GarminSync desktop app (Windows only): the same core as the CLI behind a Tauri window.
//! Long jobs run on worker threads and report through "progress" events;
//! the device list is pushed as "devices" whenever Windows reports a change.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use garminsync_core::mtp;
use garminsync_core::device_xml::DeviceXml;
use garminsync_core::{paths, updates};

#[derive(Serialize, Clone)]
struct Devices {
    watches: Vec<Watch>,
    /// Garmin devices connected in Garmin USB mode: the app cannot reach them
    /// until the watch is switched to MTP.
    garmin_mode: usize,
}

#[derive(Serialize, Clone)]
struct Watch {
    id: String,
    name: String,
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
}

struct AppState {
    data: Result<PathBuf, String>,
    settings: Mutex<Settings>,
    _watch: Mutex<Option<mtp::DeviceWatch>>,
}

fn settings_path(st: &AppState) -> Result<PathBuf, String> {
    st.data.clone().map(|d| d.join("settings.json"))
}

fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

fn emit(app: &AppHandle, job: &str, stage: &str, part: &str, done: u64, total: u64, message: &str) {
    let _ = app.emit(
        "progress",
        Progress { job: job.into(), stage: stage.into(), part: part.into(), done, total, message: message.into() },
    );
}

fn list_devices() -> Result<Devices, String> {
    let watches = mtp::devices()
        .map_err(err)?
        .into_iter()
        .filter(|d| d.id.to_lowercase().contains("vid_091e"))
        .map(|d| Watch { id: d.id, name: d.name })
        .collect();
    Ok(Devices { watches, garmin_mode: mtp::garmin_mode_count() })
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
fn set_settings(st: State<AppState>, settings: Settings) -> Result<(), String> {
    let p = settings_path(&st)?;
    std::fs::write(&p, serde_json::to_vec_pretty(&settings).map_err(err)?).map_err(err)?;
    *st.settings.lock().unwrap() = settings;
    Ok(())
}

#[tauri::command]
async fn devices() -> Result<Devices, String> {
    tauri::async_runtime::spawn_blocking(list_devices).await.map_err(err)?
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
            software: x.parts.iter().find(|p| p.part_number == x.part_number)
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
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let kind = if system_only { "system" } else { "full" };
        let name: String = x.description.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let out = PathBuf::from(&folder).join(format!("backup_{name}_{kind}_{stamp}"));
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
        })
        .setup(move |app| {
            // The web view keeps its profile in GarminSyncData as well so that nothing goes to %LOCALAPPDATA%.
            let mut b = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
                .title("GarminSync")
                .inner_size(1100.0, 720.0)
                .min_inner_size(820.0, 560.0);
            if let Ok(d) = &data {
                b = b.data_directory(d.join("webview"));
            }
            b.build()?;
            {
                let h = app.handle().clone();
                let w = mtp::watch_devices(move || {
                    if let Ok(d) = list_devices() {
                        let _ = h.emit("devices", d);
                    }
                });
                if let Ok(w) = w {
                    *app.state::<AppState>()._watch.lock().unwrap() = Some(w);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            data_dir,
            get_settings,
            set_settings,
            devices,
            device_info,
            check_updates,
            install,
            backup,
        ])
        .run(tauri::generate_context!())
        .expect("GarminSync failed to start");
}

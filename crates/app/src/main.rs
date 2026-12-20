#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! GarminSync desktop app with the Svelte page in a frameless Tauri window.
//! What it does with the watch is in crates/backend (shared with the Slint
//! app): the commands here call it on worker threads and pass its events on
//! to the page as "progress", "devices" and "apps".

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Emitter, Manager, State};

use garminsync_backend::garminsync_core::{connect, installed, keys, maps, paths};
use garminsync_backend::{Account, Activity, AppScan, Backend, Devices, Events, Info, MusicList, Place, Progress, Settings, UpdateList, err};

type St<'a> = State<'a, Arc<Backend>>;

/// Runs a backend call on a worker thread: `blocking!(st, |b| b.call(..))`.
macro_rules! blocking {
    ($st:expr, |$b:ident| $body:expr) => {{
        let $b = $st.inner().clone();
        tauri::async_runtime::spawn_blocking(move || $body).await.map_err(err)?
    }};
}

/// The backend's events, sent to the page.
struct TauriEvents(AppHandle);

impl Events for TauriEvents {
    fn progress(&self, p: Progress) {
        let _ = self.0.emit("progress", p);
    }
    fn devices(&self, d: Devices) {
        let _ = self.0.emit("devices", d);
    }
    fn apps(&self) {
        let _ = self.0.emit("apps", ());
    }
}

#[tauri::command]
fn forget_watch(st: St, serial: String) -> Result<Devices, String> {
    st.forget_watch(serial)
}

#[tauri::command]
fn data_dir(st: St) -> Result<String, String> {
    st.data_dir()
}

#[tauri::command]
fn get_settings(st: St) -> Settings {
    st.get_settings()
}

#[tauri::command]
fn set_backup_folder(st: St, folder: String) -> Result<(), String> {
    st.set_backup_folder(folder)
}

#[tauri::command]
async fn devices(st: St<'_>) -> Result<Devices, String> {
    blocking!(st, |b| b.list_devices())
}

#[tauri::command]
async fn device_info(st: St<'_>, id: String) -> Result<Info, String> {
    blocking!(st, |b| b.device_info(&id))
}

#[tauri::command]
async fn check_updates(st: St<'_>, id: String) -> Result<UpdateList, String> {
    blocking!(st, |b| b.check_updates(&id))
}

#[tauri::command]
async fn account(st: St<'_>) -> Result<Option<Account>, String> {
    blocking!(st, |b| b.account())
}

#[tauri::command]
fn sign_out(st: St) -> Result<(), String> {
    st.sign_out()
}

/// Opens Garmin's sign-in page in its own window, with a new browser profile
/// each time (Express also clears its cookies first). The page's navigations
/// give the service ticket, which is traded for the Connect token; the
/// window then closes and "account" reports the result. The command is
/// async because a window built in a synchronous command deadlocks on
/// Windows (it stays white and does not respond).
#[tauri::command]
async fn sign_in(app: AppHandle, st: St<'_>) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("sso") {
        let _ = w.set_focus();
        return Ok(());
    }
    let start = st.sign_in_start()?;
    #[cfg(not(target_os = "macos"))]
    let profile = paths::data_dir().map_err(err)?.join("webview-sso");
    #[cfg(not(target_os = "macos"))]
    let _ = std::fs::remove_dir_all(&profile);
    let url: tauri::Url = start.url.parse().map_err(err)?;
    let watch = Mutex::new(connect::TicketWatch::default());
    let h = app.clone();
    let backend = st.inner().clone();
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
        backend.emit("sign-in", "page", &format!("{}{}", u.host_str().unwrap_or(""), u.path()), 0, 0, "");
        if let Some((ticket, service)) = watch.lock().unwrap().navigated(u.as_str()) {
            let (h, backend) = (h.clone(), backend.clone());
            std::thread::spawn(move || {
                let r = backend.sign_in_finish(&ticket, &service);
                if let Some(w) = h.get_webview_window("sso") {
                    let _ = w.close();
                }
                let _ = match r {
                    Ok(a) => h.emit("account", serde_json::json!({ "user": a.user, "at": a.at })),
                    Err(e) => h.emit("account", serde_json::json!({ "error": e })),
                };
            });
        }
        true
    })
    .build()
    .map_err(err)?;
    Ok(())
}

#[tauri::command]
async fn device_registered(st: St<'_>, id: String) -> Result<bool, String> {
    blocking!(st, |b| b.device_registered(&id))
}

#[tauri::command]
async fn register_device(st: St<'_>, id: String) -> Result<(), String> {
    blocking!(st, |b| b.register_device(&id))
}

#[tauri::command]
async fn map_preview(st: St<'_>, url: String) -> Result<String, String> {
    blocking!(st, |b| b.map_preview(&url))
}

#[tauri::command]
async fn remove_map(st: St<'_>, id: String, key: String) -> Result<(), String> {
    blocking!(st, |b| b.remove_map(&id, &key))
}

#[tauri::command]
async fn install(st: St<'_>, id: String, keys: Vec<String>) -> Result<(), String> {
    blocking!(st, |b| b.install(&id, &keys))
}

#[tauri::command]
async fn backup(st: St<'_>, id: String, folder: String, system_only: bool) -> Result<String, String> {
    blocking!(st, |b| b.backup(&id, &folder, system_only))
}

#[tauri::command]
fn set_app_folders(st: St, folders: Vec<String>) -> Result<(), String> {
    st.set_app_folders(folders)
}

#[tauri::command]
async fn scan_apps(st: St<'_>, id: String) -> Result<AppScan, String> {
    blocking!(st, |b| b.scan_apps(&id))
}

#[tauri::command]
async fn install_app(st: St<'_>, id: String, path: String) -> Result<String, String> {
    blocking!(st, |b| b.install_app(&id, &path))
}

#[tauri::command]
fn get_keys(st: St) -> keys::GarminKeys {
    st.get_keys()
}

#[tauri::command]
fn set_keys(st: St, keys: keys::GarminKeys) -> Result<(), String> {
    st.set_keys(&keys)
}

#[tauri::command]
fn import_keys(st: St, dir: Option<String>) -> Result<keys::GarminKeys, String> {
    st.import_keys(dir)
}

#[tauri::command]
async fn remove_apps(st: St<'_>, id: String, uuids: Vec<String>) -> Result<(), String> {
    blocking!(st, |b| b.remove_apps(&id, &uuids))
}

#[tauri::command]
async fn change_apps(st: St<'_>, id: String, changes: Vec<installed::Change>) -> Result<(), String> {
    blocking!(st, |b| b.change_apps(&id, &changes))
}

#[tauri::command]
async fn cancel_app_changes(st: St<'_>, id: String) -> Result<(), String> {
    blocking!(st, |b| b.cancel_app_changes(&id))
}

#[tauri::command]
async fn delete_files(st: St<'_>, id: String, ids: Vec<String>) -> Result<usize, String> {
    blocking!(st, |b| b.delete_files(&id, &ids))
}

#[tauri::command]
async fn music_list(st: St<'_>, id: String) -> Result<MusicList, String> {
    blocking!(st, |b| b.music_list(&id))
}

#[tauri::command]
async fn playlist_save(st: St<'_>, id: String, name: String, tracks: Vec<String>, old: Option<String>) -> Result<String, String> {
    blocking!(st, |b| b.playlist_save(&id, &name, &tracks, old))
}

#[tauri::command]
async fn playlist_delete(st: St<'_>, id: String, file_name: String) -> Result<(), String> {
    blocking!(st, |b| b.playlist_delete(&id, &file_name))
}

#[tauri::command]
async fn music_add(st: St<'_>, id: String, paths: Vec<String>, section: String) -> Result<usize, String> {
    blocking!(st, |b| b.music_add(&id, &paths, &section))
}

#[tauri::command]
async fn maps_list(st: St<'_>, id: String) -> Result<(Vec<maps::MapFile>, Option<u64>), String> {
    blocking!(st, |b| b.maps_list(&id))
}

#[tauri::command]
async fn map_add(st: St<'_>, id: String, paths: Vec<String>) -> Result<usize, String> {
    blocking!(st, |b| b.map_add(&id, &paths))
}

#[tauri::command]
async fn map_delete(st: St<'_>, id: String, file_name: String) -> Result<(), String> {
    blocking!(st, |b| b.map_delete(&id, &file_name))
}

#[tauri::command]
async fn activities_list(st: St<'_>, id: String) -> Result<Vec<Activity>, String> {
    blocking!(st, |b| b.activities_list(&id))
}

#[tauri::command]
fn set_activity_folder(st: St, folder: Option<String>, auto_save: bool) -> Result<(), String> {
    st.set_activity_folder(folder, auto_save)
}

#[tauri::command]
async fn activities_save(st: St<'_>, id: String, names: Option<Vec<String>>) -> Result<usize, String> {
    blocking!(st, |b| b.activities_save(&id, names))
}

#[tauri::command]
async fn activities_connect(st: St<'_>, id: String, created: Vec<u32>) -> Result<HashMap<String, Option<u64>>, String> {
    blocking!(st, |b| b.activities_connect(&id, &created))
}

#[tauri::command]
async fn activities_upload(st: St<'_>, id: String, names: Vec<String>) -> Result<Vec<(String, String)>, String> {
    blocking!(st, |b| b.activities_upload(&id, &names))
}

#[tauri::command]
async fn activities_restore(st: St<'_>, id: String, names: Vec<String>) -> Result<usize, String> {
    blocking!(st, |b| b.activities_restore(&id, &names))
}

#[tauri::command]
async fn fit_save(st: St<'_>, id: String) -> Result<(usize, usize), String> {
    blocking!(st, |b| b.fit_save(&id))
}

#[tauri::command]
async fn activities_delete(st: St<'_>, id: String, names: Vec<String>) -> Result<usize, String> {
    blocking!(st, |b| b.activities_delete(&id, &names))
}

#[tauri::command]
async fn send_fit(st: St<'_>, id: String, paths: Vec<String>) -> Result<usize, String> {
    blocking!(st, |b| b.send_fit(&id, &paths))
}

/// Opens the window on the monitor under the mouse cursor, at the place and
/// size it had on its monitor last time (kept inside this monitor), or in its
/// middle on the first start.
fn place_window(w: &tauri::WebviewWindow, b: &Backend) {
    let monitor = w
        .cursor_position()
        .ok()
        .and_then(|c| w.monitor_from_point(c.x, c.y).ok().flatten())
        .or_else(|| w.primary_monitor().ok().flatten());
    let Some(m) = monitor else { return };
    let p = b.window_place().unwrap_or(Place::FIRST);
    let (x, y, pw, ph) = p.on_monitor((m.position().x, m.position().y), (m.size().width, m.size().height), m.scale_factor());
    let _ = w.set_size(tauri::PhysicalSize::new(pw, ph));
    let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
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
    let b = h.state::<Arc<Backend>>();
    let mut p = b.window_place().unwrap_or_default();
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
    b.set_window_place(p);
}

fn main() {
    let backend = Backend::new();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(backend.clone())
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
                if let Ok(d) = paths::data_dir() {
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
            place_window(&w, &backend);
            let h = app.handle().clone();
            w.on_window_event(move |e| match e {
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => remember_place(&h),
                tauri::WindowEvent::CloseRequested { .. } => {
                    let _ = h.state::<Arc<Backend>>().save_settings();
                }
                _ => {}
            });
            w.show()?;
            backend.start(Arc::new(TauriEvents(app.handle().clone())));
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

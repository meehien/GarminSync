//! What the window asks of GarminSync: the backend (crates/backend), or for
//! the checks of the window the answers of build/ui-mock-data.json
//! (src/mock.rs). The calls block: the window runs them on worker threads
//! (src/ctl.rs, `call`).

use std::collections::HashMap;
use std::sync::Arc;

use garminsync_backend::garminsync_core::{installed::Change, keys::GarminKeys, maps::MapFile};
use garminsync_backend::{Account, Activity, AppScan, Backend, Devices, Events, Info, MusicList, Settings, UpdateList};

pub type R<T> = Result<T, String>;

pub trait Api: Send + Sync {
    fn start(&self, events: Arc<dyn Events>);
    fn save_settings(&self) -> R<()>;
    fn window_place(&self) -> Option<garminsync_backend::Place>;
    fn set_window_place(&self, p: garminsync_backend::Place);
    fn data_dir(&self) -> R<String>;
    /// The bytes of the downloads kept, and deleting them (the bytes freed).
    fn downloads_size(&self) -> R<u64>;
    fn clear_downloads(&self) -> R<u64>;
    fn get_settings(&self) -> Settings;
    fn set_backup_folder(&self, folder: String) -> R<()>;
    fn forget_watch(&self, serial: String) -> R<Devices>;
    fn devices(&self) -> R<Devices>;
    fn device_info(&self, id: &str) -> R<Info>;
    fn check_updates(&self, id: &str) -> R<UpdateList>;
    fn account(&self) -> R<Option<Account>>;
    /// Garmin's sign-in page, or why there is none (no service keys).
    fn sign_in_start(&self) -> R<String>;
    /// Trades the ticket of the sign-in page for the Connect token.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    fn sign_in_finish(&self, ticket: &str, service: &str) -> R<Account>;
    fn sign_out(&self) -> R<()>;
    fn device_registered(&self, id: &str) -> R<bool>;
    fn register_device(&self, id: &str) -> R<()>;
    /// The image's bytes and its kind (png, jpeg or svg+xml).
    fn map_preview(&self, url: &str) -> R<(Vec<u8>, String)>;
    fn remove_map(&self, id: &str, key: &str) -> R<()>;
    fn install(&self, id: &str, keys: &[String]) -> R<()>;
    fn backup(&self, id: &str, folder: &str, system_only: bool) -> R<String>;
    fn set_app_folders(&self, folders: Vec<String>) -> R<()>;
    fn scan_apps(&self, id: &str) -> R<AppScan>;
    fn install_app(&self, id: &str, path: &str) -> R<String>;
    fn get_keys(&self) -> GarminKeys;
    fn set_keys(&self, keys: &GarminKeys) -> R<()>;
    fn import_keys(&self, dir: Option<String>) -> R<GarminKeys>;
    fn change_apps(&self, id: &str, changes: &[Change]) -> R<()>;
    fn cancel_app_changes(&self, id: &str) -> R<()>;
    fn delete_files(&self, id: &str, ids: &[String]) -> R<usize>;
    fn music_list(&self, id: &str) -> R<MusicList>;
    fn playlist_save(&self, id: &str, name: &str, tracks: &[String], old: Option<String>) -> R<String>;
    fn playlist_delete(&self, id: &str, file_name: &str) -> R<()>;
    fn music_add(&self, id: &str, paths: &[String], section: &str) -> R<usize>;
    fn maps_list(&self, id: &str) -> R<(Vec<MapFile>, Option<u64>)>;
    fn map_add(&self, id: &str, paths: &[String]) -> R<usize>;
    fn map_delete(&self, id: &str, file_name: &str) -> R<()>;
    fn activities_list(&self, id: &str) -> R<Vec<Activity>>;
    fn set_activity_folder(&self, folder: Option<String>, auto_save: bool) -> R<()>;
    fn activities_save(&self, id: &str, names: Option<Vec<String>>) -> R<usize>;
    fn activities_connect(&self, id: &str, list: &[(u32, Option<u32>)]) -> R<HashMap<String, Option<u64>>>;
    fn activities_upload(&self, id: &str, names: &[String]) -> R<Vec<(String, String)>>;
    fn activities_restore(&self, id: &str, names: &[String]) -> R<usize>;
    fn fit_save(&self, id: &str) -> R<(usize, usize)>;
    fn activities_delete(&self, id: &str, names: &[String]) -> R<usize>;
    fn send_fit(&self, id: &str, paths: &[String]) -> R<usize>;
}

/// The real GarminSync.
pub struct Real(pub Arc<Backend>);

impl Api for Real {
    fn start(&self, events: Arc<dyn Events>) {
        self.0.start(events)
    }
    fn save_settings(&self) -> R<()> {
        self.0.save_settings()
    }
    fn window_place(&self) -> Option<garminsync_backend::Place> {
        self.0.window_place()
    }
    fn set_window_place(&self, p: garminsync_backend::Place) {
        self.0.set_window_place(p)
    }
    fn data_dir(&self) -> R<String> {
        self.0.data_dir()
    }
    fn downloads_size(&self) -> R<u64> {
        self.0.downloads_size()
    }
    fn clear_downloads(&self) -> R<u64> {
        self.0.clear_downloads()
    }
    fn get_settings(&self) -> Settings {
        self.0.get_settings()
    }
    fn set_backup_folder(&self, folder: String) -> R<()> {
        self.0.set_backup_folder(folder)
    }
    fn forget_watch(&self, serial: String) -> R<Devices> {
        self.0.forget_watch(serial)
    }
    fn devices(&self) -> R<Devices> {
        self.0.list_devices()
    }
    fn device_info(&self, id: &str) -> R<Info> {
        self.0.device_info(id)
    }
    fn check_updates(&self, id: &str) -> R<UpdateList> {
        self.0.check_updates(id)
    }
    fn account(&self) -> R<Option<Account>> {
        self.0.account()
    }
    fn sign_in_start(&self) -> R<String> {
        self.0.sign_in_start().map(|s| s.url)
    }
    fn sign_in_finish(&self, ticket: &str, service: &str) -> R<Account> {
        self.0.sign_in_finish(ticket, service)
    }
    fn sign_out(&self) -> R<()> {
        self.0.sign_out()
    }
    fn device_registered(&self, id: &str) -> R<bool> {
        self.0.device_registered(id)
    }
    fn register_device(&self, id: &str) -> R<()> {
        self.0.register_device(id)
    }
    fn map_preview(&self, url: &str) -> R<(Vec<u8>, String)> {
        self.0.map_preview_image(url).map(|(b, k)| (b, k.to_string()))
    }
    fn remove_map(&self, id: &str, key: &str) -> R<()> {
        self.0.remove_map(id, key)
    }
    fn install(&self, id: &str, keys: &[String]) -> R<()> {
        self.0.install(id, keys)
    }
    fn backup(&self, id: &str, folder: &str, system_only: bool) -> R<String> {
        self.0.backup(id, folder, system_only)
    }
    fn set_app_folders(&self, folders: Vec<String>) -> R<()> {
        self.0.set_app_folders(folders)
    }
    fn scan_apps(&self, id: &str) -> R<AppScan> {
        self.0.scan_apps(id)
    }
    fn install_app(&self, id: &str, path: &str) -> R<String> {
        self.0.install_app(id, path)
    }
    fn get_keys(&self) -> GarminKeys {
        self.0.get_keys()
    }
    fn set_keys(&self, keys: &GarminKeys) -> R<()> {
        self.0.set_keys(keys)
    }
    fn import_keys(&self, dir: Option<String>) -> R<GarminKeys> {
        self.0.import_keys(dir)
    }
    fn change_apps(&self, id: &str, changes: &[Change]) -> R<()> {
        self.0.change_apps(id, changes)
    }
    fn cancel_app_changes(&self, id: &str) -> R<()> {
        self.0.cancel_app_changes(id)
    }
    fn delete_files(&self, id: &str, ids: &[String]) -> R<usize> {
        self.0.delete_files(id, ids)
    }
    fn music_list(&self, id: &str) -> R<MusicList> {
        self.0.music_list(id)
    }
    fn playlist_save(&self, id: &str, name: &str, tracks: &[String], old: Option<String>) -> R<String> {
        self.0.playlist_save(id, name, tracks, old)
    }
    fn playlist_delete(&self, id: &str, file_name: &str) -> R<()> {
        self.0.playlist_delete(id, file_name)
    }
    fn music_add(&self, id: &str, paths: &[String], section: &str) -> R<usize> {
        self.0.music_add(id, paths, section)
    }
    fn maps_list(&self, id: &str) -> R<(Vec<MapFile>, Option<u64>)> {
        self.0.maps_list(id)
    }
    fn map_add(&self, id: &str, paths: &[String]) -> R<usize> {
        self.0.map_add(id, paths)
    }
    fn map_delete(&self, id: &str, file_name: &str) -> R<()> {
        self.0.map_delete(id, file_name)
    }
    fn activities_list(&self, id: &str) -> R<Vec<Activity>> {
        self.0.activities_list(id)
    }
    fn set_activity_folder(&self, folder: Option<String>, auto_save: bool) -> R<()> {
        self.0.set_activity_folder(folder, auto_save)
    }
    fn activities_save(&self, id: &str, names: Option<Vec<String>>) -> R<usize> {
        self.0.activities_save(id, names)
    }
    fn activities_connect(&self, id: &str, list: &[(u32, Option<u32>)]) -> R<HashMap<String, Option<u64>>> {
        self.0.activities_connect(id, list)
    }
    fn activities_upload(&self, id: &str, names: &[String]) -> R<Vec<(String, String)>> {
        self.0.activities_upload(id, names)
    }
    fn activities_restore(&self, id: &str, names: &[String]) -> R<usize> {
        self.0.activities_restore(id, names)
    }
    fn fit_save(&self, id: &str) -> R<(usize, usize)> {
        self.0.fit_save(id)
    }
    fn activities_delete(&self, id: &str, names: &[String]) -> R<usize> {
        self.0.activities_delete(id, names)
    }
    fn send_fit(&self, id: &str, paths: &[String]) -> R<usize> {
        self.0.send_fit(id, paths)
    }
}

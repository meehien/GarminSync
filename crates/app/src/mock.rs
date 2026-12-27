//! Stand-in for the backend, for the checks of the window
//! (build/slint-shots.sh): the answers of build/ui-mock-data.json, shaped
//! like a real fenix 9 with updates, maps, music, apps and activities.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::api::{Api, R};
use garminsync_backend::garminsync_core::{installed::Change, keys::GarminKeys, maps::MapFile};
use garminsync_backend::{Account, Activity, AppScan, Devices, Events, Info, MusicList, Place, Progress, Settings, UpdateList};

/// How a view's check wants the mock to behave.
#[derive(Default)]
pub struct Flags {
    /// Watches in Garmin USB mode.
    pub garmin_mode: usize,
    /// Install fails with an E_FAIL.
    pub fail: bool,
    /// Install never ends (the progress view sends its own events).
    pub hang: bool,
    /// No watch connected; the known ones stay in the list.
    pub no_watch: bool,
    /// The keys of the last install.
    pub installed: Option<Vec<String>>,
    /// The kept downloads were cleared.
    pub cleared: bool,
}

pub struct Mock {
    data: Value,
    forgotten: Mutex<Vec<String>>,
    pub flags: Mutex<Flags>,
    events: Mutex<Option<Arc<dyn Events>>>,
}

impl Mock {
    pub fn load(path: &str) -> Result<Arc<Self>, String> {
        let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let data = serde_json::from_slice(&b).map_err(|e| format!("{path}: {e}"))?;
        Ok(Arc::new(Mock { data, forgotten: Mutex::new(vec![]), flags: Mutex::new(Flags::default()), events: Mutex::new(None) }))
    }

    fn get<T: DeserializeOwned>(&self, cmd: &str) -> R<T> {
        serde_json::from_value(self.data.get(cmd).cloned().unwrap_or(Value::Null)).map_err(|e| format!("mock {cmd}: {e}"))
    }

    /// Sends a progress event as the backend would (the progress view).
    pub fn send(&self, p: Progress) {
        if let Some(e) = self.events.lock().unwrap().as_ref() {
            e.progress(p);
        }
    }
}

impl Api for Mock {
    fn start(&self, events: Arc<dyn Events>) {
        *self.events.lock().unwrap() = Some(events);
    }
    fn save_settings(&self) -> R<()> {
        Ok(())
    }
    fn window_place(&self) -> Option<Place> {
        None
    }
    fn set_window_place(&self, _: Place) {}
    fn data_dir(&self) -> R<String> {
        self.get("data_dir")
    }
    fn downloads_size(&self) -> R<u64> {
        if self.flags.lock().unwrap().cleared { Ok(0) } else { self.get("downloads_size") }
    }
    fn clear_downloads(&self) -> R<u64> {
        let n = self.downloads_size()?;
        self.flags.lock().unwrap().cleared = true;
        Ok(n)
    }
    fn get_settings(&self) -> Settings {
        self.get("get_settings").unwrap_or_default()
    }
    fn set_backup_folder(&self, _: String) -> R<()> {
        Ok(())
    }
    fn forget_watch(&self, serial: String) -> R<Devices> {
        self.forgotten.lock().unwrap().push(serial);
        self.devices()
    }
    fn devices(&self) -> R<Devices> {
        let mut d: Devices = self.get("devices")?;
        let f = self.forgotten.lock().unwrap();
        let none = self.flags.lock().unwrap().no_watch;
        d.watches.retain(|w| !f.contains(&w.serial) && !none);
        d.known.retain(|k| !f.contains(&k.serial));
        d.garmin_mode = self.flags.lock().unwrap().garmin_mode;
        Ok(d)
    }
    fn device_info(&self, _: &str) -> R<Info> {
        self.get("device_info")
    }
    fn check_updates(&self, _: &str) -> R<UpdateList> {
        self.get("check_updates")
    }
    fn account(&self) -> R<Option<Account>> {
        self.get("account")
    }
    fn sign_in_start(&self) -> R<String> {
        Err("no sign-in in the mock".into())
    }
    fn sign_in_finish(&self, _: &str, _: &str) -> R<Account> {
        Err("no sign-in in the mock".into())
    }
    fn sign_out(&self) -> R<()> {
        Ok(())
    }
    fn device_registered(&self, _: &str) -> R<bool> {
        Ok(false)
    }
    fn register_device(&self, _: &str) -> R<()> {
        Ok(())
    }
    fn map_preview(&self, _: &str) -> R<(Vec<u8>, String)> {
        // a data URL: data:image/<kind>;base64,<data>
        let url: String = self.get("map_preview")?;
        let (head, b64) = url.split_once(',').ok_or("mock map_preview")?;
        let kind = head.trim_start_matches("data:image/").trim_end_matches(";base64").to_string();
        Ok((base64_decode(b64), kind))
    }
    fn remove_map(&self, _: &str, _: &str) -> R<()> {
        Ok(())
    }
    fn install(&self, _: &str, keys: &[String]) -> R<()> {
        let (fail, hang) = {
            let mut f = self.flags.lock().unwrap();
            f.installed = Some(keys.to_vec());
            (f.fail, f.hang)
        };
        if fail {
            return Err("create folder MEDIA: Unspecified error (0x80004005)".into());
        }
        if hang {
            // as a promise that never resolves: the worker thread waits for good
            loop {
                std::thread::park();
            }
        }
        Ok(())
    }
    fn backup(&self, _: &str, folder: &str, _: bool) -> R<String> {
        Ok(folder.to_string())
    }
    fn set_app_folders(&self, _: Vec<String>) -> R<()> {
        Ok(())
    }
    fn scan_apps(&self, _: &str) -> R<AppScan> {
        self.get("scan_apps")
    }
    fn install_app(&self, _: &str, path: &str) -> R<String> {
        Ok(path.rsplit(['/', '\\']).next().unwrap_or(path).to_string())
    }
    fn get_keys(&self) -> GarminKeys {
        self.get("get_keys").expect("mock get_keys")
    }
    fn set_keys(&self, _: &GarminKeys) -> R<()> {
        Ok(())
    }
    fn import_keys(&self, _: Option<String>) -> R<GarminKeys> {
        self.get("get_keys")
    }
    fn change_apps(&self, _: &str, _: &[Change]) -> R<()> {
        Ok(())
    }
    fn cancel_app_changes(&self, _: &str) -> R<()> {
        Ok(())
    }
    fn delete_files(&self, _: &str, ids: &[String]) -> R<usize> {
        Ok(ids.len())
    }
    fn music_list(&self, _: &str) -> R<MusicList> {
        self.get("music_list")
    }
    fn playlist_save(&self, _: &str, name: &str, _: &[String], _: Option<String>) -> R<String> {
        Ok(format!("{name}.m3u8"))
    }
    fn playlist_delete(&self, _: &str, _: &str) -> R<()> {
        Ok(())
    }
    fn music_add(&self, _: &str, paths: &[String], _: &str) -> R<usize> {
        Ok(paths.len())
    }
    fn maps_list(&self, _: &str) -> R<(Vec<MapFile>, Option<u64>)> {
        self.get("maps_list")
    }
    fn map_add(&self, _: &str, paths: &[String]) -> R<usize> {
        Ok(paths.len())
    }
    fn map_delete(&self, _: &str, _: &str) -> R<()> {
        Ok(())
    }
    fn activities_list(&self, _: &str) -> R<Vec<Activity>> {
        self.get("activities_list")
    }
    fn set_activity_folder(&self, _: Option<String>, _: bool) -> R<()> {
        Ok(())
    }
    fn activities_save(&self, _: &str, names: Option<Vec<String>>) -> R<usize> {
        Ok(names.map(|n| n.len()).unwrap_or(0))
    }
    fn activities_connect(&self, _: &str, list: &[(u32, Option<u32>)]) -> R<HashMap<String, Option<u64>>> {
        // the first one is not in Connect, the others are
        Ok(list.iter().enumerate().map(|(i, (c, _))| (c.to_string(), if i == 0 { None } else { Some(1000 + i as u64) })).collect())
    }
    fn activities_upload(&self, _: &str, names: &[String]) -> R<Vec<(String, String)>> {
        Ok(names.iter().map(|n| (n.clone(), "uploaded".to_string())).collect())
    }
    fn activities_restore(&self, _: &str, names: &[String]) -> R<usize> {
        Ok(names.len())
    }
    fn fit_save(&self, _: &str) -> R<(usize, usize)> {
        self.get("fit_save")
    }
    fn activities_delete(&self, _: &str, names: &[String]) -> R<usize> {
        Ok(names.len())
    }
    fn send_fit(&self, _: &str, paths: &[String]) -> R<usize> {
        Ok(paths.len())
    }
}

fn base64_decode(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for v in s.bytes().filter_map(val) {
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

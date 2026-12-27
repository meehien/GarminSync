//! The app's state and what it does: each step, its questions and its notes
//! in the output panel. The functions are async on
//! Slint's event loop; calls to the backend run on worker threads (`call`).
//! After each change `render` (src/view.rs) puts the state into the window.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

use futures_channel::oneshot;
use slint::ComponentHandle;

use crate::api::{Api, R};
use crate::fmt::{fmt_size, plural};
use crate::{AppWindow, files};
use garminsync_backend::garminsync_core::installed::Change;
use garminsync_backend::garminsync_core::keys::GarminKeys;
use garminsync_backend::garminsync_core::maps::MapFile;
use garminsync_backend::garminsync_core::updates::{Action, Offer};
use garminsync_backend::{Account, Activity, AppScan, Devices, Info, MusicList, Playlist, Progress, Settings, UpdateList};

/// The Connect IQ Store app, which Garmin Express does not remove either.
pub const CIQ_STORE: &str = "7cd38736510a448088010dfe2f5944af";

/// What the computer is called in the texts.
pub const HOST: &str = if cfg!(target_os = "macos") { "Mac" } else { "PC" };

pub struct DialogReq {
    pub title: String,
    pub text: String,
    pub ok: String,
    pub cancel: String,
    pub danger: bool,
    /// The starting text of a text question.
    pub input: Option<String>,
    tx: Option<oneshot::Sender<Option<String>>>,
}

/// The progress of a whole install: the events come per file (its download,
/// then its copy to the watch), so each phase adds up the files it has
/// finished. A file starts when the bytes done go back or the size changes.
/// Every item counts twice (downloaded and copied), store apps once as only
/// their copy reports progress.
#[derive(Default)]
pub struct Run {
    pub total: u64,
    pub count: usize,
    pub finished: usize,
    pub done: u64,
    base: HashMap<String, u64>,
    last: HashMap<String, (u64, u64, String)>,
}

#[derive(Default)]
pub struct State {
    pub devices: Devices,
    pub selected: Option<String>,
    pub info: Option<Info>,
    pub tab: String,
    pub upd: Option<UpdateList>,
    pub checking: bool,
    pub apps: Option<AppScan>,
    pub scanning: bool,
    pub busy: Option<Progress>,
    pub log: Vec<String>,
    pub output_open: bool,
    pub error: String,
    pub settings: Settings,
    pub data_dir: String,
    /// The bytes of the downloads kept, read when Settings opens.
    pub downloads: u64,
    pub show_more: bool,
    pub maximized: bool,
    pub music: Option<MusicList>,
    pub music_section: String,
    pub music_sel: HashSet<String>,
    pub maps: Option<Vec<MapFile>>,
    pub maps_free: Option<u64>,
    pub activities: Option<Vec<Activity>>,
    pub show_hidden: bool,
    pub show_activities: bool,
    pub show_settings: bool,
    pub keys: Option<GarminKeys>,
    pub account: Option<Account>,
    pub keys_edit: bool,
    pub keys_show: bool,
    /// What was installed or removed in this connection: the watch takes it
    /// in (and updates GarminDevice.xml) only once it is disconnected, so
    /// until then a check still reports the old state. Keyed "<device
    /// id>|<offer key>".
    pub pending: HashMap<String, String>,
    /// The map whose details are open, and the coverage images loaded so far
    /// (None: it could not be loaded).
    pub open_map: Option<String>,
    pub previews: HashMap<String, Option<slint::Image>>,
    pub big_preview: bool,
    pub open_list: Option<String>,
    /// Garmin Connect's answer per activity name: its activity id, None when
    /// Connect does not have it, absent when not asked (not signed in).
    pub in_connect: HashMap<String, Option<u64>>,
    /// Reads that failed because the watch was still updating its files
    /// after connecting (WPD gives only E_FAIL then). They run again when the
    /// user asks or opens their tab, not on a timer.
    pub busy_reads: Vec<String>,
    pub dialog: Option<DialogReq>,
    pub run: Option<Run>,
}

impl State {
    pub fn pend(&self, o: &Offer) -> Option<&String> {
        self.pending.get(&format!("{}|{}", self.selected.as_deref().unwrap_or(""), o.key))
    }
    pub fn offers(&self) -> &[Offer] {
        self.upd.as_ref().map(|u| &u.offers[..]).unwrap_or(&[])
    }
    pub fn updates_only(&self) -> Vec<&Offer> {
        self.offers().iter().filter(|o| o.action == Action::Update && self.pend(o).is_none()).collect()
    }
    pub fn garmin_maps(&self) -> Vec<&Offer> {
        self.offers().iter().filter(|o| o.map && matches!(o.action, Action::Update | Action::Reinstall)).collect()
    }
    pub fn new_maps(&self) -> Vec<&Offer> {
        self.offers().iter().filter(|o| o.action == Action::Available).collect()
    }
    pub fn reinstalls(&self) -> Vec<&Offer> {
        let mut r: Vec<&Offer> = self.offers().iter().filter(|o| o.action == Action::Reinstall).collect();
        // maps first
        r.sort_by_key(|o| !o.map);
        r
    }
    /// Connect IQ updates come through Garmin Connect, which needs the watch
    /// registered; Install all leaves them out while it is not, and their own
    /// button asks to register first. Nothing else needs a registration.
    pub fn needs_reg(&self, o: &Offer) -> bool {
        o.key.starts_with("app:") && self.upd.as_ref().and_then(|u| u.registered) == Some(false)
    }
    pub fn install_all(&self) -> Vec<&Offer> {
        self.updates_only().into_iter().filter(|o| !self.needs_reg(o)).collect()
    }
    pub fn download_size(&self) -> u64 {
        self.install_all().iter().map(|o| o.size).sum()
    }
    pub fn tracks_selected(&self) -> Vec<&garminsync_backend::Track> {
        self.music.as_ref().map(|m| m.tracks.iter().filter(|t| self.music_sel.contains(&t.id)).collect()).unwrap_or_default()
    }
    pub fn on_watch(&self) -> Vec<&Activity> {
        self.activities.as_ref().map(|a| a.iter().filter(|a| a.on_watch).collect()).unwrap_or_default()
    }
    pub fn unsaved(&self) -> Vec<&Activity> {
        self.activities.as_ref().map(|a| a.iter().filter(|a| a.on_watch && !a.saved).collect()).unwrap_or_default()
    }
    pub fn not_in_connect(&self) -> Vec<&Activity> {
        self.on_watch().into_iter().filter(|a| matches!(self.in_connect.get(&a.name), Some(None))).collect()
    }
    /// Every activity in the folder this watch does not have, e.g. to bring
    /// the activities of another watch over.
    pub fn restorable(&self) -> Vec<&Activity> {
        self.activities.as_ref().map(|a| a.iter().filter(|a| !a.on_watch && !a.restored).collect()).unwrap_or_default()
    }
    /// An app found in a folder: installed if the watch lists its UUID, an
    /// update if its build differs from the installed one (by the MD5
    /// recorded when GarminSync installed it, else by the size the watch
    /// lists), and waiting if a .prg with its name sits in GARMIN/Apps.
    pub fn installed_state(&self, f: &garminsync_backend::garminsync_core::ciq::Found) -> Option<&'static str> {
        let apps = self.apps.as_ref()?;
        if apps.prg_files.iter().any(|p| p.name.to_lowercase() == format!("{}.prg", f.name).to_lowercase()) {
            return Some("waiting");
        }
        let uuid = f.uuid.as_ref()?;
        let e = apps.entries.iter().find(|e| e.ciq && &e.uuid == uuid && !apps.pending_removal.contains(&e.uuid))?;
        if let (Some(rec), Some(md5)) = (self.settings.installed_builds.get(uuid), &f.md5) {
            return Some(if &rec.md5 == md5 { "installed" } else { "update" });
        }
        if f.build_size.is_some_and(|b| e.size != 0 && e.size != b) {
            return Some("update");
        }
        Some("installed")
    }
    /// The badges count the apps whose build in a folder differs from the watch's.
    pub fn app_updates(&self) -> usize {
        self.apps.as_ref().map(|a| a.found.iter().filter(|f| self.installed_state(f) == Some("update")).count()).unwrap_or(0)
    }
    pub fn pending_menu(&self, e: &garminsync_backend::garminsync_core::installed::Entry) -> Option<bool> {
        self.apps.as_ref()?.pending_menu.iter().find(|p| p.0 == e.uuid && p.1 == e.kind).map(|p| p.2)
    }
    pub fn shown_in_menu(&self, e: &garminsync_backend::garminsync_core::installed::Entry) -> bool {
        self.pending_menu(e).unwrap_or(e.in_menu)
    }
}

/// Playlists name tracks by their path from the storage root.
pub fn track_path(t: &garminsync_backend::Track) -> String {
    format!("{}/{}", t.section, t.path)
}

pub fn list_name(p: &Playlist) -> String {
    let n = &p.file_name;
    let l = n.to_lowercase();
    if l.ends_with(".m3u8") {
        n[..n.len() - 5].to_string()
    } else if l.ends_with(".m3u") {
        n[..n.len() - 4].to_string()
    } else {
        n.clone()
    }
}

/// Apps, glances and activities are menu entries: the watch lists them only
/// while they are in its menus.
pub fn menu_kind(kind: u64) -> bool {
    kind == 1 || kind == 2 || kind == 8
}

/// Removing an app, a watch face or a music provider removes the app; a
/// glance (also that of a Connect IQ app) is only taken out of the glance
/// loop and can be shown again, the app stays.
pub fn removes_app(e: &garminsync_backend::garminsync_core::installed::Entry) -> bool {
    e.ciq && e.kind != 2
}

pub struct Ctl {
    pub api: Arc<dyn Api>,
    pub ui: slint::Weak<AppWindow>,
    pub st: RefCell<State>,
    /// Backend calls still running, and who waits for none to be left (the
    /// checks of the window).
    calls: Cell<usize>,
    idle: RefCell<Vec<oneshot::Sender<()>>>,
    dialog_open: RefCell<Vec<oneshot::Sender<()>>>,
}

thread_local! {
    static CTL: RefCell<Option<Rc<Ctl>>> = const { RefCell::new(None) };
}

/// The controller of the window, on the thread of the event loop.
pub fn ctl() -> Rc<Ctl> {
    CTL.with(|c| c.borrow().clone().expect("controller"))
}

/// Runs `f` with the controller on the event loop's thread (from any thread).
pub fn later(f: impl FnOnce(Rc<Ctl>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || f(ctl()));
}

pub fn spawn(f: impl Future<Output = ()> + 'static) {
    let _ = slint::spawn_local(f);
}

impl Ctl {
    pub fn install(api: Arc<dyn Api>, ui: &AppWindow) -> Rc<Ctl> {
        let c = Rc::new(Ctl {
            api,
            ui: ui.as_weak(),
            st: RefCell::new(State { tab: "overview".into(), music_section: "Music".into(), ..Default::default() }),
            calls: Cell::new(0),
            idle: RefCell::new(vec![]),
            dialog_open: RefCell::new(vec![]),
        });
        CTL.with(|x| *x.borrow_mut() = Some(c.clone()));
        c
    }

    /// Runs a backend call on a worker thread.
    pub fn call<T: Send + 'static>(self: &Rc<Self>, f: impl FnOnce(&dyn Api) -> R<T> + Send + 'static) -> impl Future<Output = R<T>> + 'static {
        let api = self.api.clone();
        let (tx, rx) = oneshot::channel();
        self.calls.set(self.calls.get() + 1);
        std::thread::spawn(move || {
            let _ = tx.send(f(&*api));
        });
        let me = self.clone();
        async move {
            let r = rx.await.unwrap_or_else(|_| Err("the worker stopped".into()));
            me.calls.set(me.calls.get() - 1);
            if me.calls.get() == 0 {
                // the waiters run after the caller has used the result
                let w: Vec<_> = me.idle.borrow_mut().drain(..).collect();
                spawn(async move {
                    for t in w {
                        let _ = t.send(());
                    }
                });
            }
            r
        }
    }

    /// Resolves once no backend call is running (for the checks).
    pub async fn settled(self: &Rc<Self>) {
        loop {
            if self.calls.get() == 0 {
                // let what the last result started run first
                flush().await;
                if self.calls.get() == 0 {
                    return;
                }
            }
            let (tx, rx) = oneshot::channel();
            self.idle.borrow_mut().push(tx);
            let _ = rx.await;
        }
    }

    /// Resolves once a question is open (for the checks).
    pub async fn dialog_opened(self: &Rc<Self>) {
        if self.st.borrow().dialog.is_some() {
            return;
        }
        let (tx, rx) = oneshot::channel();
        self.dialog_open.borrow_mut().push(tx);
        let _ = rx.await;
    }

    pub fn render(&self) {
        if let Some(ui) = self.ui.upgrade() {
            crate::view::render(&self.st.borrow(), &ui);
        }
    }

    /// Only the status bar and the output panel (progress events).
    pub fn render_status(&self) {
        if let Some(ui) = self.ui.upgrade() {
            crate::view::render_status(&self.st.borrow(), &ui);
        }
    }

    fn sel(&self) -> Option<String> {
        self.st.borrow().selected.clone()
    }

    pub fn note(&self, text: &str) {
        let t = chrono::Local::now().format("%H:%M:%S");
        let mut s = self.st.borrow_mut();
        if s.log.len() >= 200 {
            let cut = s.log.len() - 199;
            s.log.drain(..cut);
        }
        s.log.push(format!("{t} {text}"));
    }

    /// Shows an error with the action it came from, e.g. "maps: ...".
    pub fn fail(&self, e: &str, what: &str) {
        let error = if what.is_empty() { e.to_string() } else { format!("{what}: {e}") };
        self.note(&format!("error: {error}"));
        self.st.borrow_mut().error = error;
    }

    /// A failed read: a busy watch is noted for a later read, anything else
    /// is an error.
    fn fail_read(&self, e: &str, what: &str) {
        if e.contains("0x80004005") {
            {
                let mut s = self.st.borrow_mut();
                if !s.busy_reads.iter().any(|w| w == what) {
                    s.busy_reads.push(what.to_string());
                }
            }
            self.note(&format!("{what}: the watch did not answer (it updates its files after connecting)"));
        } else {
            self.fail(e, what);
        }
    }

    fn load(self: &Rc<Self>, what: &str) {
        let c = self.clone();
        match what {
            "load music" => spawn(async move { c.load_music().await }),
            "load maps" => spawn(async move { c.load_maps().await }),
            "load activities" => spawn(async move { c.load_activities().await }),
            "scan apps" => spawn(async move { c.scan_apps().await }),
            "update check" => spawn(async move { c.check().await }),
            _ => {}
        }
    }

    pub fn read_again(self: &Rc<Self>, list: Vec<String>) {
        self.st.borrow_mut().busy_reads.retain(|w| !list.contains(w));
        for w in &list {
            self.load(w);
        }
    }

    /// GarminSync's own question box, in the app's style. Resolves to the
    /// text for a text question (None when cancelled), else to Some("") for
    /// the main button.
    pub async fn ask(self: &Rc<Self>, text: &str, title: &str, ok: &str, danger: bool, input: Option<&str>) -> Option<String> {
        let (tx, rx) = oneshot::channel();
        self.st.borrow_mut().dialog = Some(DialogReq {
            title: title.into(),
            text: text.into(),
            ok: ok.into(),
            cancel: "Cancel".into(),
            danger,
            input: input.map(String::from),
            tx: Some(tx),
        });
        if let Some(ui) = self.ui.upgrade() {
            ui.set_dialog_value(input.unwrap_or("").into());
        }
        self.render();
        for w in self.dialog_open.borrow_mut().drain(..) {
            let _ = w.send(());
        }
        rx.await.ok().flatten()
    }

    pub async fn confirm(self: &Rc<Self>, text: &str, title: &str, ok: &str, danger: bool) -> bool {
        self.ask(text, title, ok, danger, None).await.is_some()
    }

    pub fn close_dialog(&self, answer: bool) {
        let value = self.ui.upgrade().map(|u| u.get_dialog_value().to_string()).unwrap_or_default();
        let d = self.st.borrow_mut().dialog.take();
        self.render();
        if let Some(mut d) = d {
            let r = match &d.input {
                None => answer.then(String::new),
                Some(_) => {
                    let v = value.trim().to_string();
                    (answer && !v.is_empty()).then_some(v)
                }
            };
            if let Some(tx) = d.tx.take() {
                let _ = tx.send(r);
            }
        }
    }

    pub fn set_devices(self: &Rc<Self>, d: Devices) {
        let before: Vec<String> = self.st.borrow().devices.watches.iter().map(|w| w.id.clone()).collect();
        let now: Vec<String> = d.watches.iter().map(|w| w.id.clone()).collect();
        if before != now {
            self.note(&format!("{} watch(es) connected", d.watches.len()));
        }
        let reselect = {
            let mut s = self.st.borrow_mut();
            s.pending.retain(|k, _| d.watches.iter().any(|w| k.starts_with(&format!("{}|", w.id))));
            let sel = s.selected.clone();
            s.devices = d;
            if !s.devices.watches.iter().any(|w| Some(&w.id) == sel.as_ref()) { Some(s.devices.watches.first().map(|w| w.id.clone())) } else { None }
        };
        match reselect {
            Some(id) => {
                let c = self.clone();
                spawn(async move { c.select(id).await });
            }
            None => self.render(),
        }
    }

    /// Takes a watch off the list; a connected one comes back when it is
    /// plugged in again.
    pub async fn forget_watch(self: Rc<Self>, serial: String) {
        let (name, connected) = {
            let s = self.st.borrow();
            match s.devices.watches.iter().find(|w| w.serial == serial) {
                Some(w) => (w.name.clone(), true),
                None => (s.devices.known.iter().find(|k| k.serial == serial).map(|k| k.name.clone()).unwrap_or_default(), false),
            }
        };
        let text = if connected {
            format!("Remove {name} from the list? It stays off the list until you unplug it and plug it in again. Nothing on the watch changes.")
        } else {
            format!("Remove {name} from the list? It comes back when you connect it again. Nothing on the watch changes.")
        };
        if !self.confirm(&text, "Remove watch", "Remove", true).await {
            return;
        }
        match self.call(move |a| a.forget_watch(serial)).await {
            Ok(d) => {
                self.set_devices(d);
                self.note(&format!("removed {name} from the list"));
            }
            Err(e) => self.fail(&e, "remove watch"),
        }
        self.render();
    }

    pub async fn refresh(self: &Rc<Self>) {
        match self.call(|a| a.devices()).await {
            Ok(d) => self.set_devices(d),
            Err(e) => {
                self.fail(&e, "refresh");
                self.render();
            }
        }
    }

    pub async fn select(self: Rc<Self>, id: Option<String>) {
        {
            let mut s = self.st.borrow_mut();
            s.selected = id.clone();
            s.busy_reads.clear();
            s.info = None;
            s.upd = None;
            s.apps = None;
            s.music = None;
            s.maps = None;
            s.activities = None;
            s.music_sel.clear();
            s.error.clear();
        }
        self.render();
        let Some(id) = id else { return };
        let i = id.clone();
        match self.call(move |a| a.device_info(&i)).await {
            Ok(info) => {
                if self.sel().as_ref() != Some(&id) {
                    return;
                }
                self.note(&format!("{}: software {}", info.description, info.software));
                self.st.borrow_mut().info = Some(info);
            }
            Err(e) => {
                self.fail(&e, "device");
                self.render();
                return;
            }
        }
        self.render();
        // As Express does, check for updates and look at the app folders as
        // soon as a watch is there. The reads queue up in the backend (one
        // MTP session at a time).
        self.load("update check");
        self.load("scan apps");
        self.load("load music");
        self.load("load maps");
        let c = self.clone();
        spawn(async move {
            c.clone().load_activities().await;
            let go = {
                let s = c.st.borrow();
                s.settings.auto_save_activities && s.settings.activity_folder.is_some() && !s.unsaved().is_empty()
            };
            if go {
                c.save_activities(None).await;
            }
        });
    }

    pub async fn load_music(self: Rc<Self>) {
        let Some(id) = self.sel() else { return };
        let i = id.clone();
        match self.call(move |a| a.music_list(&i)).await {
            Ok(m) if self.sel().as_ref() == Some(&id) => self.st.borrow_mut().music = Some(m),
            Ok(_) => {}
            Err(e) => self.fail_read(&e, "load music"),
        }
        self.render();
    }

    pub async fn add_music(self: Rc<Self>, folder: bool) {
        let paths = if folder { files::folders().await } else { files::files("Audio", &["mp3", "m4a", "m4b", "aac", "wav"], None).await };
        if paths.is_empty() {
            return;
        }
        let (id, section) = {
            let s = self.st.borrow();
            (s.selected.clone().unwrap_or_default(), s.music_section.clone())
        };
        self.job("music", move |a| a.music_add(&id, &paths, &section).map(|_| ())).await;
        self.load_music().await;
    }

    pub async fn remove_tracks(self: Rc<Self>) {
        let ids: Vec<String> = self.st.borrow().tracks_selected().iter().map(|t| t.id.clone()).collect();
        if ids.is_empty() || !self.confirm(&format!("Remove {} file(s) from the watch?", ids.len()), "Remove music", "Remove", true).await {
            return;
        }
        let id = self.sel().unwrap_or_default();
        let n = ids.len();
        match self.call(move |a| a.delete_files(&id, &ids)).await {
            Ok(_) => self.note(&format!("removed {n} music file(s)")),
            Err(e) => self.fail(&e, "remove tracks"),
        }
        self.st.borrow_mut().music_sel.clear();
        self.load_music().await;
    }

    pub async fn load_maps(self: Rc<Self>) {
        let Some(id) = self.sel() else { return };
        let i = id.clone();
        match self.call(move |a| a.maps_list(&i)).await {
            Ok((m, free)) if self.sel().as_ref() == Some(&id) => {
                let mut s = self.st.borrow_mut();
                s.maps = Some(m);
                s.maps_free = free;
            }
            Ok(_) => {}
            Err(e) => self.fail_read(&e, "load maps"),
        }
        self.render();
    }

    pub async fn add_map(self: Rc<Self>) {
        let paths = files::files("Garmin maps", &["img"], None).await;
        if paths.is_empty() {
            return;
        }
        let id = self.sel().unwrap_or_default();
        self.job("maps", move |a| a.map_add(&id, &paths).map(|_| ())).await;
        self.load_maps().await;
    }

    pub async fn toggle_map(self: Rc<Self>, key: String) {
        let url = {
            let mut s = self.st.borrow_mut();
            s.open_map = if s.open_map.as_ref() == Some(&key) { None } else { Some(key.clone()) };
            let url = s.offers().iter().find(|o| o.key == key).and_then(|o| o.info.as_ref()).map(|i| i.preview_url.clone()).unwrap_or_default();
            (s.open_map.is_some() && !url.is_empty() && !s.previews.contains_key(&key)).then_some(url)
        };
        self.render();
        let Some(url) = url else { return };
        let r = self.call(move |a| a.map_preview(&url)).await;
        let img = match r.and_then(|(b, kind)| crate::fmt::image(&b, &kind)) {
            Ok(i) => Some(i),
            Err(e) => {
                self.note(&format!("map preview: {e}"));
                None
            }
        };
        self.st.borrow_mut().previews.insert(key, img);
        self.render();
    }

    pub async fn remove_garmin_map(self: Rc<Self>, key: String) {
        let Some(o) = self.st.borrow().offers().iter().find(|o| o.key == key).cloned() else { return };
        let shared = if o.shares_with.is_empty() {
            String::new()
        } else {
            format!(
                " It shares files with {}: those stay, and if the watch deletes them anyway when it is disconnected, Updates lists them to put back.",
                o.shares_with.join(", ")
            )
        };
        let text = format!("Remove {} ({}) from the watch?{shared} The map can be installed again from this tab at any time.", o.name, fmt_size(Some(o.size)));
        if !self.confirm(&text, "Remove map", "Remove", true).await {
            return;
        }
        {
            let mut s = self.st.borrow_mut();
            s.error.clear();
            s.output_open = true;
            s.busy = Some(Progress { job: "maps".into(), stage: "start".into(), part: o.name.clone(), ..Default::default() });
        }
        self.render();
        let id = self.sel().unwrap_or_default();
        let (i, k) = (id.clone(), key.clone());
        match self.call(move |a| a.remove_map(&i, &k)).await {
            Ok(()) => {
                self.st.borrow_mut().pending.insert(format!("{id}|{key}"), "removed".into());
                self.note(&format!("removed map {}", o.name));
            }
            Err(e) => self.fail(&e, "remove map"),
        }
        self.st.borrow_mut().busy = None;
        self.load_maps().await;
    }

    pub async fn remove_map(self: Rc<Self>, file_name: String) {
        let name = self.st.borrow().maps.as_ref().and_then(|m| m.iter().find(|m| m.file_name == file_name)).and_then(|m| m.name.clone());
        if !self.confirm(&format!("Remove {} from the watch?", name.unwrap_or(file_name.clone())), "Remove map file", "Remove", true).await {
            return;
        }
        let id = self.sel().unwrap_or_default();
        let f = file_name.clone();
        match self.call(move |a| a.map_delete(&id, &f)).await {
            Ok(()) => self.note(&format!("removed map {file_name}")),
            Err(e) => self.fail(&e, "remove map"),
        }
        self.load_maps().await;
    }

    pub async fn load_activities(self: Rc<Self>) {
        let Some(id) = self.sel() else { return };
        let i = id.clone();
        match self.call(move |a| a.activities_list(&i)).await {
            Ok(a) if self.sel().as_ref() == Some(&id) => self.st.borrow_mut().activities = Some(a),
            Ok(_) => return,
            Err(e) => {
                self.fail_read(&e, "load activities");
                self.render();
                return;
            }
        }
        self.render();
        self.load_connect_state().await;
    }

    pub async fn load_connect_state(self: Rc<Self>) {
        let list: Vec<(String, (u32, Option<u32>))> = {
            let s = self.st.borrow();
            if s.account.is_none() || s.activities.is_none() {
                return;
            }
            s.on_watch().iter().filter_map(|a| a.summary.as_ref().and_then(|x| Some((a.name.clone(), (x.created?, x.recorded_by))))).collect()
        };
        if list.is_empty() {
            return;
        }
        let id = self.sel().unwrap_or_default();
        let asked: Vec<(u32, Option<u32>)> = list.iter().map(|(_, c)| *c).collect();
        match self.call(move |a| a.activities_connect(&id, &asked)).await {
            Ok(m) => self.st.borrow_mut().in_connect = list.into_iter().map(|(n, (c, _))| (n, m.get(&c.to_string()).copied().flatten())).collect(),
            Err(e) => self.fail(&e, "Connect activities"),
        }
        self.render();
    }

    pub async fn upload_activities(self: Rc<Self>, names: Vec<String>) {
        let id = self.sel().unwrap_or_default();
        let c = self.clone();
        self.job_with("upload", move |a| a.activities_upload(&id, &names), move |r| {
            for (n, what) in r {
                c.note(&format!("{n}: {what}"));
            }
        })
        .await;
        self.load_connect_state().await;
    }

    pub async fn restore_all(self: Rc<Self>) {
        let (names, name) = {
            let s = self.st.borrow();
            let name = s.devices.watches.iter().find(|w| Some(&w.id) == s.selected.as_ref()).map(|w| w.name.clone()).unwrap_or("the watch".into());
            (s.restorable().iter().map(|a| a.name.clone()).collect::<Vec<_>>(), name)
        };
        let n = names.len();
        let text = format!(
            "Put {n} activit{} from the activity folder on {name}? These are the ones it does not have; it takes them in when you disconnect it.",
            if n == 1 { "y" } else { "ies" }
        );
        if !self.confirm(&text, "Restore activities", "Restore", false).await {
            return;
        }
        self.restore_activities(names).await;
    }

    /// Deletes activities from the watch, after saying how many of them the
    /// activity folder does not have.
    pub async fn delete_activities(self: Rc<Self>, names: Vec<String>) {
        let unsaved_n = self.st.borrow().activities.as_ref().map(|a| a.iter().filter(|a| names.contains(&a.name) && !a.saved).count()).unwrap_or(0);
        let n = names.len();
        let what = if n == 1 { "this activity".to_string() } else { format!("{n} activities") };
        let warn = if unsaved_n > 0 {
            let who = if unsaved_n == n { if n == 1 { "It is".to_string() } else { "They are".to_string() } } else { format!("{unsaved_n} of them are") };
            let (it, them) = if unsaved_n == 1 { ("it is", "it") } else { ("they are", "them") };
            format!(" {who} not saved to the {HOST}, so {it} gone for good unless Garmin Connect has {them}.")
        } else {
            " The activity folder keeps the saved copies.".to_string()
        };
        if !self.confirm(&format!("Delete {what} from the watch?{warn}"), "Delete activities", "Delete", true).await {
            return;
        }
        let id = self.sel().unwrap_or_default();
        let c = self.clone();
        self.job_with("delete", move |a| a.activities_delete(&id, &names), move |d| {
            c.note(&format!("{d} activit{} deleted from the watch", if d == 1 { "y" } else { "ies" }));
        })
        .await;
        self.clone().load_activities().await;
        // The free space on the watch's card.
        let id = self.sel().unwrap_or_default();
        if let Ok(i) = self.call(move |a| a.device_info(&id)).await {
            self.st.borrow_mut().info = Some(i);
            self.render();
        }
    }

    pub async fn restore_activities(self: Rc<Self>, names: Vec<String>) {
        let id = self.sel().unwrap_or_default();
        let n = names.len();
        self.job("restore", move |a| a.activities_restore(&id, &names).map(|_| ())).await;
        self.note(&format!(
            "{n} activit{} put in GARMIN/NewFiles: the watch takes {} in when it is disconnected",
            if n == 1 { "y" } else { "ies" },
            if n == 1 { "it" } else { "them" }
        ));
        self.load_activities().await;
    }

    pub async fn choose_activity_folder(self: Rc<Self>) {
        let start = self.st.borrow().settings.activity_folder.clone();
        let Some(f) = files::folder(start).await else { return };
        let auto = self.st.borrow().settings.auto_save_activities;
        let g = f.clone();
        if let Err(e) = self.call(move |a| a.set_activity_folder(Some(g), auto)).await {
            self.fail(&e, "activity folder");
        }
        self.st.borrow_mut().settings.activity_folder = Some(f);
        self.load_activities().await;
    }

    pub async fn set_auto_save(self: Rc<Self>, v: bool) {
        let folder = self.st.borrow().settings.activity_folder.clone();
        if let Err(e) = self.call(move |a| a.set_activity_folder(folder, v)).await {
            self.fail(&e, "activity folder");
        }
        self.st.borrow_mut().settings.auto_save_activities = v;
        self.render();
    }

    pub async fn save_activities(self: Rc<Self>, names: Option<Vec<String>>) {
        if self.st.borrow().settings.activity_folder.is_none() {
            self.clone().choose_activity_folder().await;
        }
        if self.st.borrow().settings.activity_folder.is_none() {
            return;
        }
        let id = self.sel().unwrap_or_default();
        self.job("activities", move |a| a.activities_save(&id, names).map(|_| ())).await;
        self.load_activities().await;
    }

    async fn save_playlist(self: &Rc<Self>, name: String, tracks: Vec<String>, old: Option<String>) {
        let id = self.sel().unwrap_or_default();
        let n = tracks.len();
        let c = self.clone();
        self.job_with("playlist", move |a| a.playlist_save(&id, &name, &tracks, old), move |file| {
            c.note(&format!("playlist {file}: {n} track{}", plural(n)));
        })
        .await;
        self.clone().load_music().await;
    }

    pub async fn new_playlist(self: Rc<Self>) {
        let (n, tracks) = {
            let s = self.st.borrow();
            let t = s.tracks_selected();
            (t.len(), t.iter().map(|t| track_path(t)).collect::<Vec<_>>())
        };
        let text = format!("A playlist of the {n} selected track{}. Name:", plural(n));
        if let Some(name) = self.ask(&text, "New playlist", "Create", false, Some("")).await {
            self.save_playlist(name, tracks, None).await;
        }
    }

    fn playlist(&self, file: &str) -> Option<Playlist> {
        self.st.borrow().music.as_ref()?.playlists.iter().find(|p| p.file_name == file).cloned()
    }

    pub async fn add_to_playlist(self: Rc<Self>, file: String) {
        let Some(p) = self.playlist(&file) else { return };
        let add: Vec<String> = {
            let s = self.st.borrow();
            s.tracks_selected().iter().map(|t| track_path(t)).filter(|x| !p.tracks.iter().any(|t| t.to_lowercase() == x.to_lowercase())).collect()
        };
        let mut all = p.tracks.clone();
        all.extend(add);
        self.save_playlist(list_name(&p), all, Some(p.file_name.clone())).await;
    }

    pub async fn change_playlist(self: Rc<Self>, file: String, i: usize, how: &str) {
        let Some(p) = self.playlist(&file) else { return };
        let mut t = p.tracks.clone();
        if how == "remove" {
            if i < t.len() {
                t.remove(i);
            }
        } else if i > 0 && i < t.len() {
            t.swap(i - 1, i);
        }
        self.save_playlist(list_name(&p), t, Some(p.file_name.clone())).await;
    }

    pub async fn rename_playlist(self: Rc<Self>, file: String) {
        let Some(p) = self.playlist(&file) else { return };
        let old = list_name(&p);
        if let Some(name) = self.ask("New name:", "Rename playlist", "Rename", false, Some(&old)).await {
            if name != old {
                self.save_playlist(name, p.tracks.clone(), Some(p.file_name.clone())).await;
            }
        }
    }

    pub async fn delete_playlist(self: Rc<Self>, file: String) {
        let Some(p) = self.playlist(&file) else { return };
        let text = format!("Delete the playlist {}? Its tracks stay on the watch.", list_name(&p));
        if !self.confirm(&text, "Delete playlist", "Delete", true).await {
            return;
        }
        let id = self.sel().unwrap_or_default();
        self.job("playlist", move |a| a.playlist_delete(&id, &file)).await;
        self.load_music().await;
    }

    /// The courses and workouts of the watch go into the activity folder,
    /// from where Send can put them on another watch.
    pub async fn save_fit(self: Rc<Self>) {
        if self.st.borrow().settings.activity_folder.is_none() {
            self.clone().choose_activity_folder().await;
        }
        let Some(folder) = self.st.borrow().settings.activity_folder.clone() else { return };
        let id = self.sel().unwrap_or_default();
        let c = self.clone();
        self.job_with("fit", move |a| a.fit_save(&id), move |(cs, ws)| {
            c.note(&if cs + ws > 0 {
                format!("{cs} course{} and {ws} workout{} saved to {folder}", plural(cs), plural(ws))
            } else {
                "the folder has the watch's courses and workouts already".to_string()
            });
        })
        .await;
    }

    pub async fn send_fit(self: Rc<Self>) {
        let start = self.st.borrow().settings.activity_folder.clone();
        let paths = files::files("Courses and workouts", &["fit"], start).await;
        if paths.is_empty() {
            return;
        }
        let id = self.sel().unwrap_or_default();
        self.job("send", move |a| a.send_fit(&id, &paths).map(|_| ())).await;
    }

    async fn change_apps(self: &Rc<Self>, changes: Vec<Change>, what: String) {
        let id = self.sel().unwrap_or_default();
        match self.call(move |a| a.change_apps(&id, &changes)).await {
            Ok(()) => self.note(&format!("{what}: applied when the watch is disconnected")),
            Err(e) => self.fail(&e, "change apps"),
        }
        self.clone().scan_apps().await;
    }

    fn entry(&self, uuid: &str, kind: u64) -> Option<garminsync_backend::garminsync_core::installed::Entry> {
        self.st.borrow().apps.as_ref()?.entries.iter().find(|e| e.uuid == uuid && e.kind == kind).cloned()
    }

    pub async fn toggle_menu(self: Rc<Self>, uuid: String, kind: u64) {
        let Some(e) = self.entry(&uuid, kind) else { return };
        let shown = self.st.borrow().shown_in_menu(&e);
        let what = format!("{}: {}", if shown { "take out of the menu" } else { "add to the menu" }, e.name);
        self.change_apps(vec![Change::Menu { uuid: e.uuid.clone(), kind: e.kind, in_menu: !shown }], what).await;
    }

    pub async fn entry_action(self: Rc<Self>, uuid: String, kind: u64) {
        let Some(e) = self.entry(&uuid, kind) else { return };
        if removes_app(&e) {
            let text = format!(
                "Remove {} from the watch? Its file is deleted now and the watch drops the app, with its data, when you disconnect it. To have it back, install it again.",
                e.name
            );
            if !self.confirm(&text, "Remove app", "Remove", true).await {
                return;
            }
            self.change_apps(vec![Change::Uninstall { uuid: e.uuid.clone() }], format!("remove {}", e.name)).await;
        } else {
            self.toggle_menu(uuid, kind).await;
        }
    }

    pub async fn cancel_changes(self: Rc<Self>) {
        let id = self.sel().unwrap_or_default();
        match self.call(move |a| a.cancel_app_changes(&id)).await {
            Ok(()) => self.note("pending app changes cancelled"),
            Err(e) => self.fail(&e, "cancel changes"),
        }
        self.scan_apps().await;
    }

    pub async fn remove_prg(self: Rc<Self>, file_id: String) {
        let Some(f) = self.st.borrow().apps.as_ref().and_then(|a| a.prg_files.iter().find(|p| p.id == file_id).cloned()) else { return };
        if !self.confirm(&format!("Delete {} from GARMIN/Apps?", f.name), "Delete file", "Delete", true).await {
            return;
        }
        let id = self.sel().unwrap_or_default();
        let ids = vec![f.id.clone()];
        match self.call(move |a| a.delete_files(&id, &ids)).await {
            Ok(_) => self.note(&format!("deleted {}", f.path)),
            Err(e) => self.fail(&e, "remove prg"),
        }
        self.scan_apps().await;
    }

    pub async fn load_keys(self: Rc<Self>) {
        if let Ok(k) = self.call(|a| Ok(a.get_keys())).await {
            self.st.borrow_mut().keys = Some(k);
        }
        self.render();
    }

    pub async fn import_keys(self: Rc<Self>, pick: bool) {
        self.st.borrow_mut().error.clear();
        let mut dir = None;
        if pick {
            dir = files::folder(None).await;
            if dir.is_none() {
                return;
            }
        }
        match self.call(move |a| a.import_keys(dir)).await {
            Ok(k) => {
                self.note(&format!("keys imported from {}", k.source));
                self.st.borrow_mut().keys = Some(k);
            }
            Err(e) => self.fail(&e, "import keys"),
        }
        self.render();
    }

    /// Opens Garmin's sign-in page in a window of its own (src/sso.rs), or
    /// brings that window to the front when it is open.
    pub async fn sign_in(self: Rc<Self>) {
        if crate::sso::is_open() {
            crate::sso::to_front();
            return;
        }
        let opened = match self.call(|a| a.sign_in_start()).await {
            Ok(url) => crate::sso::open(&url).await,
            Err(e) => Err(e),
        };
        match opened {
            Ok(()) => {
                self.st.borrow_mut().output_open = true;
                self.note("sign-in window opened");
            }
            Err(e) => self.fail(&e, "sign-in"),
        }
        self.render();
    }

    /// What the sign-in window reported: the account, or the error.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub fn signed_in(self: &Rc<Self>, r: Result<Account, String>) {
        match r {
            Err(e) => self.fail(&e, "sign-in"),
            Ok(a) => {
                self.note(&format!("signed in to Garmin as {}", a.user));
                self.st.borrow_mut().account = Some(a);
                let c = self.clone();
                spawn(async move { c.check().await });
                let c = self.clone();
                spawn(async move { c.load_connect_state().await });
            }
        }
        self.render();
    }

    /// Settings opens at once, with the size of the downloads as last read.
    pub async fn load_downloads(self: Rc<Self>) {
        match self.call(|a| a.downloads_size()).await {
            Ok(n) => self.st.borrow_mut().downloads = n,
            Err(e) => self.fail(&e, "downloads"),
        }
        self.render();
    }

    /// Deletes the kept downloads. Not while something runs: an install
    /// reads its files from there.
    pub async fn clear_downloads(self: Rc<Self>) {
        if self.st.borrow().busy.is_some() {
            return;
        }
        match self.call(|a| a.clear_downloads()).await {
            Ok(n) => self.note(&format!("downloads cleared, {} freed", fmt_size(Some(n)))),
            Err(e) => self.fail(&e, "clear downloads"),
        }
        self.load_downloads().await;
    }

    pub async fn sign_out(self: Rc<Self>) {
        match self.call(|a| a.sign_out()).await {
            Ok(()) => {
                self.st.borrow_mut().account = None;
                self.note("signed out of Garmin");
            }
            Err(e) => self.fail(&e, "sign-out"),
        }
        self.render();
    }

    pub async fn save_keys(self: Rc<Self>) {
        let Some(k) = self.st.borrow().keys.clone() else { return };
        match self.call(move |a| a.set_keys(&k)).await {
            Ok(()) => {
                self.st.borrow_mut().keys_edit = false;
                self.note("keys saved");
            }
            Err(e) => self.fail(&e, "save keys"),
        }
        self.render();
    }

    /// Runs a long job with the output panel open and the busy state set.
    async fn job(self: &Rc<Self>, name: &str, run: impl FnOnce(&dyn Api) -> R<()> + Send + 'static) {
        self.job_with(name, run, |()| {}).await
    }

    async fn job_with<T: Send + 'static>(self: &Rc<Self>, name: &str, run: impl FnOnce(&dyn Api) -> R<T> + Send + 'static, then: impl FnOnce(T)) {
        {
            let mut s = self.st.borrow_mut();
            s.error.clear();
            s.output_open = true;
            s.busy = Some(Progress { job: name.into(), stage: "start".into(), ..Default::default() });
        }
        self.render();
        match self.call(run).await {
            Ok(v) => then(v),
            Err(e) => self.fail(&e, name),
        }
        self.st.borrow_mut().busy = None;
        self.render();
    }

    pub async fn check(self: Rc<Self>) {
        let Some(id) = self.sel() else { return };
        self.st.borrow_mut().checking = true;
        self.render();
        let i = id.clone();
        let r = self.call(move |a| a.check_updates(&i)).await;
        if self.sel().as_ref() != Some(&id) {
            self.st.borrow_mut().checking = false;
            return;
        }
        match r {
            Ok(u) => {
                let n = u.offers.iter().filter(|o| o.action == Action::Update).count();
                self.note(&format!("{n} updates, {} items checked", u.offers.len()));
                // Files the installed maps need that the watch deleted (it
                // does so for the files of a removed map, shared ones
                // included) are listed with Put back; nothing is written to
                // the watch unless asked.
                self.st.borrow_mut().upd = Some(u);
            }
            Err(e) => {
                // A failed check says nothing about the watch: an earlier
                // result must not stay up as if it were this one's.
                self.st.borrow_mut().upd = None;
                self.fail_read(&e, "update check");
            }
        }
        self.st.borrow_mut().checking = false;
        self.render();
    }

    fn count_run(&self, p: &Progress) {
        let mut s = self.st.borrow_mut();
        let Some(run) = s.run.as_mut() else { return };
        if p.job != "install" {
            return;
        }
        if p.stage == "installed" {
            run.finished += 1;
        }
        if p.stage != "download" && p.stage != "transfer" {
            return;
        }
        if let Some((done, total, part)) = run.last.get(&p.stage).cloned() {
            if p.done < done || p.total != total || p.part != part {
                *run.base.entry(p.stage.clone()).or_default() += total;
            }
        }
        run.last.insert(p.stage.clone(), (p.done, p.total, p.part.clone()));
        run.done = ["download", "transfer"].iter().map(|s| run.base.get(*s).copied().unwrap_or(0) + run.last.get(*s).map(|l| l.0).unwrap_or(0)).sum();
    }

    /// Installs offers. Maps are large and change what is on the watch, so
    /// they are confirmed first.
    pub async fn install_offers(self: Rc<Self>, mut list: Vec<Offer>) {
        let id = self.sel().unwrap_or_default();
        if list.iter().any(|o| o.key.starts_with("app:")) {
            // Connect IQ updates come through Garmin Connect, so the watch
            // has to be registered to the account; asked each time it is not.
            let i = id.clone();
            match self.call(move |a| a.device_registered(&i)).await {
                Ok(true) => {}
                Ok(false) => {
                    let user = self.st.borrow().account.as_ref().map(|a| a.user.clone());
                    let text = format!(
                        "This watch is not registered to {} in Garmin Connect. App updates come through Connect, so it has to be. Register it now?",
                        user.clone().unwrap_or("your Garmin account".into())
                    );
                    if !self.confirm(&text, "Register watch", "Register", false).await {
                        list.retain(|o| !o.key.starts_with("app:"));
                        if list.is_empty() {
                            return;
                        }
                    } else {
                        let i = id.clone();
                        match self.call(move |a| a.register_device(&i)).await {
                            Ok(()) => self.note(&format!("watch registered to {}", user.unwrap_or("the Garmin account".into()))),
                            Err(e) => {
                                self.fail(&e, "registration");
                                self.render();
                                return;
                            }
                        }
                    }
                }
                Err(e) => {
                    self.fail(&e, "registration");
                    self.render();
                    return;
                }
            }
        }
        let maps_in: Vec<&Offer> = list.iter().filter(|o| o.map).collect();
        let has_maps = !maps_in.is_empty();
        if has_maps {
            if self.st.borrow().keys.as_ref().is_none_or(|k| k.download_salt.is_empty()) {
                self.fail("Map downloads need Garmin's service keys: import them in Settings first.", "");
                self.render();
                return;
            }
            let what = maps_in.iter().map(|o| format!("{} ({})", o.name, fmt_size(Some(o.size)))).collect::<Vec<_>>().join(", ");
            if !self.confirm(&format!("{what}: download from Garmin and write to the watch?"), "Install maps", "Install", false).await {
                return;
            }
        }
        {
            let mut s = self.st.borrow_mut();
            s.error.clear();
            s.output_open = true;
            s.run = Some(Run {
                total: list.iter().map(|o| o.size * if o.key.starts_with("app:") { 1 } else { 2 }).sum(),
                count: list.len(),
                ..Default::default()
            });
            s.busy = Some(Progress { job: "install".into(), stage: "start".into(), total: 1, ..Default::default() });
        }
        self.render();
        let keys: Vec<String> = list.iter().map(|o| o.key.clone()).collect();
        let i = id.clone();
        match self.call(move |a| a.install(&i, &keys)).await {
            Ok(()) => {
                {
                    let mut s = self.st.borrow_mut();
                    for o in &list {
                        s.pending.insert(format!("{id}|{}", o.key), "installed".into());
                    }
                }
                Box::pin(self.clone().check()).await;
                if has_maps {
                    let c = self.clone();
                    spawn(async move { c.load_maps().await });
                }
            }
            Err(e) => self.fail(&e, "install"),
        }
        {
            let mut s = self.st.borrow_mut();
            s.busy = None;
            s.run = None;
        }
        // an install that failed keeps its files, one that finished deleted them
        self.load_downloads().await;
    }

    pub async fn scan_apps(self: Rc<Self>) {
        let Some(id) = self.sel() else { return };
        self.st.borrow_mut().scanning = true;
        self.render();
        let i = id.clone();
        match self.call(move |a| a.scan_apps(&i)).await {
            Ok(a) if self.sel().as_ref() == Some(&id) => self.st.borrow_mut().apps = Some(a),
            Ok(_) => {}
            Err(e) => self.fail_read(&e, "scan apps"),
        }
        self.st.borrow_mut().scanning = false;
        self.render();
    }

    pub async fn add_folder(self: Rc<Self>) {
        let Some(f) = files::folder(None).await else { return };
        let mut folders = self.st.borrow().settings.app_folders.clone();
        if folders.contains(&f) {
            return;
        }
        folders.push(f.clone());
        let g = folders.clone();
        if let Err(e) = self.call(move |a| a.set_app_folders(g)).await {
            self.fail(&e, "app folders");
        }
        self.st.borrow_mut().settings.app_folders = folders;
        self.note(&format!("app folder added: {f}"));
        self.scan_apps().await;
    }

    pub async fn remove_folder(self: Rc<Self>, f: String) {
        let folders: Vec<String> = self.st.borrow().settings.app_folders.iter().filter(|x| **x != f).cloned().collect();
        let g = folders.clone();
        if let Err(e) = self.call(move |a| a.set_app_folders(g)).await {
            self.fail(&e, "app folders");
        }
        self.st.borrow_mut().settings.app_folders = folders;
        self.scan_apps().await;
    }

    pub async fn install_app(self: Rc<Self>, path: String) {
        let Some(f) = self.st.borrow().apps.as_ref().and_then(|a| a.found.iter().find(|f| f.path.to_string_lossy() == path).cloned()) else { return };
        {
            let mut s = self.st.borrow_mut();
            s.error.clear();
            s.busy = Some(Progress { job: "app".into(), stage: "start".into(), part: f.name.clone(), total: f.size, ..Default::default() });
        }
        self.render();
        let id = self.sel().unwrap_or_default();
        let p = path.clone();
        match self.call(move |a| a.install_app(&id, &p)).await {
            Ok(name) => {
                self.note(&format!("installed {name} from {}", f.file_name));
                if let Ok(s) = self.call(|a| Ok(a.get_settings())).await {
                    self.st.borrow_mut().settings = s;
                }
                let c = self.clone();
                spawn(async move { c.scan_apps().await });
            }
            Err(e) => self.fail(&e, "install app"),
        }
        self.st.borrow_mut().busy = None;
        self.render();
    }

    pub async fn choose_backup_folder(self: Rc<Self>) {
        let start = self.st.borrow().settings.backup_folder.clone();
        if let Some(f) = files::folder(start).await {
            let g = f.clone();
            if let Err(e) = self.call(move |a| a.set_backup_folder(g)).await {
                self.fail(&e, "backup folder");
            }
            self.st.borrow_mut().settings.backup_folder = Some(f);
        }
        self.render();
    }

    pub async fn run_backup(self: Rc<Self>, system_only: bool) {
        if self.st.borrow().settings.backup_folder.is_none() {
            self.clone().choose_backup_folder().await;
        }
        let Some(folder) = self.st.borrow().settings.backup_folder.clone() else { return };
        let id = self.sel().unwrap_or_default();
        let c = self.clone();
        self.job_with("backup", move |a| a.backup(&id, &folder, system_only), move |out| c.note(&format!("backup saved to {out}"))).await;
    }

    /// The first steps when the window opens.
    pub async fn startup(self: Rc<Self>) {
        match self.call(|a| a.data_dir()).await {
            Ok(d) => self.st.borrow_mut().data_dir = d,
            Err(e) => self.fail(&format!("settings cannot be saved: {e}"), ""),
        }
        if let Ok(s) = self.call(|a| Ok(a.get_settings())).await {
            self.st.borrow_mut().settings = s;
        }
        let c = self.clone();
        spawn(async move { c.load_keys().await });
        if let Ok(a) = self.call(|a| a.account()).await {
            self.st.borrow_mut().account = a;
        }
        self.refresh().await;
    }

    /// A progress event of the backend.
    pub fn on_progress(&self, p: Progress) {
        self.count_run(&p);
        // The sign-in window's pages go to the output only (host and path).
        if p.job == "sign-in" {
            self.note(&format!("sign-in page: {}", p.part));
            return self.render_status();
        }
        if p.stage == "deleted" {
            self.note(&format!("deleted {}", p.part));
            return self.render_status();
        }
        // Only a running action shows progress: an event that arrives after
        // its command has returned must not leave the app busy.
        let installed = p.stage == "installed";
        let error = p.stage == "error";
        let done = p.stage == "done" && !p.message.is_empty();
        let (part, message) = (p.part.clone(), p.message.clone());
        {
            let mut s = self.st.borrow_mut();
            if s.busy.is_some() {
                s.busy = Some(p);
            }
        }
        if installed {
            self.note(&format!("installed {part}"));
        }
        if error || done {
            self.note(&message);
        }
        self.render_status();
    }

    /// Opens a tab, and reads again what failed for it while the watch was busy.
    pub fn open_tab(self: &Rc<Self>, tab: &str) {
        let again: Vec<String> = {
            let mut s = self.st.borrow_mut();
            s.tab = tab.to_string();
            let reads: &[&str] = match tab {
                "music" => &["load music"],
                "maps" => &["load maps", "update check"],
                "activities" => &["load activities"],
                "apps" => &["scan apps"],
                "updates" => &["update check"],
                _ => &[],
            };
            reads.iter().filter(|w| s.busy_reads.iter().any(|b| b == *w)).map(|w| w.to_string()).collect()
        };
        if !again.is_empty() {
            self.read_again(again);
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_scroll_y(0.0);
        }
        self.render();
    }
}

/// Resolves after what is queued on the event loop now has run.
pub async fn flush() {
    let (tx, rx) = oneshot::channel::<()>();
    let _ = slint::invoke_from_event_loop(move || {
        let _ = tx.send(());
    });
    let _ = rx.await;
}

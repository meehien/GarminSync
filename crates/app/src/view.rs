//! The window's properties from the app's state: what each tab shows, block
//! by block (ui/blocks.slint), with its texts, conditions and buttons. The
//! ids of the blocks and buttons are what src/actions.rs answers.

use std::rc::Rc;

use slint::{ModelRc, SharedString, VecModel};

use crate::ctl::{CIQ_STORE, HOST, State, list_name, menu_kind, removes_app, track_path};
use crate::fmt::{fmt_day, fmt_dur, fmt_km, fmt_size, fmt_time, plural};
use crate::{AppWindow, Block, Button, Chip, Dialog, End, Fact, Kind, OutLine, Row, TabItem, Tile, TrackItem, WatchCard};
use garminsync_backend::garminsync_core::ciq::Fit;
use garminsync_backend::garminsync_core::installed::Entry;
use garminsync_backend::garminsync_core::updates::{Action, Offer};

const MAC: bool = cfg!(target_os = "macos");

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(v)))
}

fn s(t: impl AsRef<str>) -> SharedString {
    t.as_ref().into()
}

/// A section heading: upper case on Windows (VS Code's section titles), as
/// written on macOS.
fn h2(t: &str) -> String {
    if MAC { t.to_string() } else { t.to_uppercase() }
}

fn btn(id: &str, text: &str) -> Button {
    Button { id: s(id), text: s(text), enabled: true, ..Default::default() }
}

trait ButtonExt {
    fn primary(self, on: bool) -> Self;
    fn enabled(self, on: bool) -> Self;
    fn tip(self, t: &str) -> Self;
    fn icon(self, i: &str) -> Self;
}

impl ButtonExt for Button {
    fn primary(mut self, on: bool) -> Self {
        self.primary = on;
        self
    }
    fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    fn tip(mut self, t: &str) -> Self {
        self.tip = s(t);
        self
    }
    fn icon(mut self, i: &str) -> Self {
        self.icon = s(i);
        self
    }
}

fn chip(text: &str, tone: i32) -> Chip {
    Chip { text: s(text), tone, tip: SharedString::new() }
}

fn chip_tip(text: &str, tone: i32, tip: &str) -> Chip {
    Chip { text: s(text), tone, tip: s(tip) }
}

fn end_chip(chip: Chip) -> End {
    End { is_chip: true, chip, button: Button::default() }
}

fn end_btn(button: Button) -> End {
    End { is_chip: false, chip: Chip::default(), button }
}

/// Buttons at the end of a row.
fn bs(v: Vec<Button>) -> ModelRc<End> {
    model(v.into_iter().map(end_btn).collect())
}

/// Chips at the end of a row.
fn cs(v: Vec<Chip>) -> ModelRc<End> {
    model(v.into_iter().map(end_chip).collect())
}

fn row(key: &str, title: &str) -> Row {
    Row { key: s(key), title: s(title), icon_size: 18.0, check: -1, toggle: -1, ..Default::default() }
}

fn block(kind: Kind, id: &str) -> Block {
    Block { kind, id: s(id), ..Default::default() }
}

fn sect(id: &str, title: &str, buttons: Vec<Button>) -> Block {
    Block { title: s(h2(title)), buttons: model(buttons), ..block(Kind::Sect, id) }
}

fn list(id: &str, rows: Vec<Row>) -> Block {
    Block { rows: model(rows), ..block(Kind::List, id) }
}

fn empty(text: &str, tone: i32) -> Block {
    Block { text: s(text), tone, ..block(Kind::Empty, "") }
}

fn note(text: &str) -> Block {
    Block { text: s(text), ..block(Kind::Note, "") }
}

fn join(parts: &[String]) -> String {
    parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
}

pub fn render(st: &State, ui: &AppWindow) {
    ui.set_is_maximized(st.maximized);
    let cur = st.selected.as_deref();
    let mut cards: Vec<WatchCard> = st
        .devices
        .watches
        .iter()
        .map(|w| {
            let sel = Some(w.id.as_str()) == cur;
            let info = st.info.as_ref().filter(|_| sel);
            WatchCard {
                id: s(&w.id),
                serial: s(&w.serial),
                name: s(match info {
                    Some(i) => i.description.replace(" - inReach,", "").replace(", ", " "),
                    None => w.name.clone(),
                }),
                meta: s(match info {
                    Some(i) => format!("MTP · {}", i.software),
                    None => "MTP".into(),
                }),
                dot: true,
                sub: s(info.and_then(|i| i.capacity.map(|c| format!("{} free of {}", fmt_size(i.free), fmt_size(Some(c))))).unwrap_or_default()),
                bar: info.and_then(|i| i.capacity.filter(|c| *c > 0).map(|c| (c - i.free.unwrap_or(0)) as f32 / c as f32)).unwrap_or(-1.0),
                sel: sel && !st.show_settings,
                off: false,
                forget_enabled: !(st.busy.is_some() && sel),
                forget_label: s(format!("Remove {} from the list", w.name)),
            }
        })
        .collect();
    cards.extend(st.devices.known.iter().map(|k| WatchCard {
        id: s(""),
        serial: s(&k.serial),
        name: s(&k.name),
        meta: s("not connected"),
        dot: false,
        sub: s(format!("last seen {}", fmt_day(k.last_seen as i64))),
        bar: -1.0,
        sel: false,
        off: true,
        forget_enabled: true,
        forget_label: s(format!("Remove {} from the list", k.name)),
    }));
    ui.set_no_watches(cards.is_empty());
    ui.set_empty_text(s(format!("Connect a watch with its USB cable. It appears here as soon as {} sees it.", if MAC { "macOS" } else { "Windows" })));
    ui.set_watches(model(cards));
    ui.set_garmin_mode(st.devices.garmin_mode > 0);

    let show_tabs = !st.show_settings && cur.is_some();
    ui.set_show_tabs(show_tabs);
    ui.set_tab(s(&st.tab));
    let updates_n = st.updates_only().len();
    let app_n = st.app_updates();
    let badge = |n: usize| if n > 0 { s(n.to_string()) } else { SharedString::new() };
    let tabs = [
        ("overview", "Overview", "overview", 0),
        ("updates", "Updates", "update", updates_n),
        ("apps", "Apps", "apps", app_n),
        ("music", "Music", "music", 0),
        ("maps", "Maps", "map", 0),
        ("activities", "Activities", "activity", 0),
        ("backup", "Backup", "backup", 0),
    ];
    ui.set_tabs(model(tabs.iter().map(|(id, label, icon, n)| TabItem { id: s(id), label: s(label), icon: s(icon), badge: badge(*n) }).collect()));

    let error = (!st.error.is_empty()).then(|| Block { text: s(&st.error), ..block(Kind::Error, "error") });
    let blocks = if st.show_settings {
        // above the settings: the page is longer than the window
        error.into_iter().chain(settings(st)).collect()
    } else if cur.is_none() {
        vec![Block { text: s("No watch connected"), ..block(Kind::Welcome, "") }]
    } else {
        let mut b = match st.tab.as_str() {
            "updates" => updates(st),
            "apps" => apps(st),
            "backup" => backup(st),
            "music" => music(st),
            "maps" => maps(st),
            "activities" => activities(st),
            _ => overview(st),
        };
        b.extend(error);
        b
    };
    ui.set_blocks(model(blocks));

    ui.set_settings_on(st.show_settings);
    let d = st.dialog.as_ref();
    ui.set_dialog(Dialog {
        open: d.is_some(),
        title: s(d.map(|d| d.title.as_str()).unwrap_or("")),
        text: s(d.map(|d| d.text.as_str()).unwrap_or("")),
        ok: s(d.map(|d| d.ok.as_str()).unwrap_or("")),
        cancel: s(d.map(|d| d.cancel.as_str()).unwrap_or("")),
        danger: d.is_some_and(|d| d.danger),
        has_input: d.is_some_and(|d| d.input.is_some()),
    });
    render_status(st, ui);
}

/// The status bar and the output panel.
pub fn render_status(st: &State, ui: &AppWindow) {
    let current = st.devices.watches.iter().find(|w| Some(&w.id) == st.selected.as_ref());
    ui.set_status_name(s(current.map(|w| w.name.split(" - ").next().unwrap_or("").to_string()).unwrap_or_default()));
    ui.set_status_text(s(if current.is_some() { "Connected over MTP" } else { "" }));
    ui.set_busy(st.busy.is_some());
    let pct = busy_pct(st);
    ui.set_pct(pct.map(|p| p as f32 / 100.0).unwrap_or(-1.0));
    let text = busy_text(st);
    ui.set_busy_text(s(match pct {
        Some(p) => format!("{text} {p}%"),
        None => text,
    }));
    ui.set_output_open(st.output_open);
    let lines: Vec<OutLine> = st
        .log
        .iter()
        .rev()
        .map(|l| OutLine {
            text: s(l),
            err: l.split_once(' ').is_some_and(|(_, r)| r.starts_with("error: ")),
        })
        .collect();
    ui.set_out_lines(model(lines));
}

pub fn busy_text(st: &State) -> String {
    let Some(b) = &st.busy else { return String::new() };
    match b.job.as_str() {
        "install" => {
            let n = st.run.as_ref().filter(|r| r.count > 1).map(|r| format!(" · {} of {}", (r.finished + 1).min(r.count), r.count)).unwrap_or_default();
            format!("{} {}{n}", if b.stage == "download" { "Downloading" } else { "Copying" }, b.part)
        }
        "app" => format!("Installing {}", b.part),
        "backup" => format!("Backing up · {} files", b.done),
        _ if !b.part.is_empty() => format!("Copying {}", b.part),
        _ => "Working".into(),
    }
}

pub fn busy_pct(st: &State) -> Option<u64> {
    let b = st.busy.as_ref()?;
    match &st.run {
        Some(r) if b.job == "install" && r.total > 0 => Some((100 * r.done / r.total).min(100)),
        _ if b.total > 0 => Some(((100 * b.done) as f64 / b.total as f64).round() as u64),
        _ => None,
    }
}

fn settings(st: &State) -> Vec<Block> {
    let mut out = vec![sect("settings", "Settings", vec![btn("done", "Done")])];
    let mut r1 = row("backup", "Backup folder");
    r1.sub = s(st.settings.backup_folder.as_deref().unwrap_or("not chosen"));
    r1.sub_mono = true;
    r1.ends = bs(vec![btn("change-backup", "Change")]);
    let mut r2 = row("folders", "App folders");
    r2.sub = s(format!("{} folder(s), set in the Apps tab", st.settings.app_folders.len()));
    let mut r3 = row("data", "Settings and downloads");
    r3.sub = s(&st.data_dir);
    r3.sub_mono = true;
    let mut r4 = row("downloads", "Downloads");
    r4.sub = s(if st.downloads == 0 {
        "Nothing kept. A download is deleted once it is installed.".to_string()
    } else {
        format!("{} kept: files of installs that did not finish, and map pictures", fmt_size(Some(st.downloads)))
    });
    r4.ends = bs(vec![btn("clear-downloads", "Clear").enabled(st.downloads > 0 && st.busy.is_none())]);
    let mut r5 = row("version", "Version");
    r5.sub = s(env!("CARGO_PKG_VERSION"));
    out.push(list("settings", vec![r1, r2, r3, r4, r5]));
    out.push(note(if MAC {
        "GarminSync keeps its settings in that folder and its downloads in the Caches folder of your Library; the Garmin sign-in goes to the Keychain."
    } else {
        "GarminSync is portable: everything it keeps is in that folder next to the program. Copy the folder to move it."
    }));
    out.push(sect("account", "Garmin account", vec![match &st.account {
        Some(_) => btn("sign-out", "Sign out"),
        None => btn("sign-in", "Sign in…").primary(true),
    }]));
    let mut a = row("account", st.account.as_ref().map(|a| a.user.as_str()).unwrap_or("Not signed in"));
    a.sub2 = s(match &st.account {
        Some(acc) => format!("Signed in {}. Needed for Connect IQ app updates.", fmt_day(acc.at as i64)),
        None if MAC => "Signing in opens Garmin's own sign-in page in a window. GarminSync keeps only the token it gives, in your login Keychain.".into(),
        None => "Signing in opens Garmin's own sign-in page in a window. GarminSync keeps only the token it gives, encrypted for your Windows account, in GarminSyncData.".into(),
    });
    out.push(list("account", vec![a]));
    out.push(sect("keys", "Garmin service keys", vec![
        btn("keys-show", if st.keys_show { "Hide" } else { "Show" }),
        btn("keys-edit", if st.keys_edit { "Cancel" } else { "Edit" }),
    ]));
    if let Some(k) = &st.keys {
        let fields = [
            ("consumer_key", "OAuth1 consumer key", &k.consumer_key),
            ("consumer_secret", "OAuth1 consumer secret", &k.consumer_secret),
            ("download_salt", "Download token salt", &k.download_salt),
            ("client_id", "Client id", &k.client_id),
            ("sso_app_id", "SSO app id", &k.sso_app_id),
            ("di_client_id", "DI client id", &k.di_client_id),
            ("upload_client_id", "Upload client id", &k.upload_client_id),
        ];
        let rows = fields
            .iter()
            .map(|(key, label, v)| {
                let mut r = row(key, label);
                if st.keys_edit {
                    r.input = true;
                    r.input_text = s(v);
                } else {
                    let secret = key.starts_with("consumer") || *key == "download_salt";
                    r.sub = s(if secret { mask(v, st.keys_show) } else { v.to_string() });
                    r.sub_mono = true;
                }
                r
            })
            .collect();
        out.push(list("keys", rows));
        let mut b = vec![];
        if st.keys_edit {
            b.push(btn("save", "Save").primary(true));
        }
        if !MAC {
            b.push(btn("import", "Import from Garmin Express"));
        }
        b.push(btn("import-folder", "Import from folder…"));
        out.push(Block { buttons: model(b), ..block(Kind::Actions, "keys") });
        out.push(note(&format!(
            "{}These are the values Garmin's services expect from the Express client, the same for every installation. They are needed for signing in and for map downloads, and they stay in garmin-keys.json in the folder above.",
            if k.source.is_empty() { "Not imported yet. ".to_string() } else { format!("From {}. ", k.source) }
        )));
    }
    out
}

fn mask(v: &str, show: bool) -> String {
    if v.is_empty() {
        "not set".into()
    } else if show {
        v.into()
    } else {
        let n = v.chars().count();
        if n <= 6 {
            "•".repeat(n)
        } else {
            let c: Vec<char> = v.chars().collect();
            format!("{}…{}", c[..3].iter().collect::<String>(), c[n - 2..].iter().collect::<String>())
        }
    }
}

fn tile(id: &str, icon: &str, title: &str, badge: usize, big: &str, tone: i32, sub: &str) -> Tile {
    Tile { id: s(id), icon: s(icon), title: s(title), badge: if badge > 0 { s(badge.to_string()) } else { s("") }, big: s(big), tone, sub: s(sub) }
}

fn overview(st: &State) -> Vec<Block> {
    let upd_only = st.updates_only();
    let app_n = st.app_updates();
    let mut t = vec![];
    t.push(match &st.upd {
        None => tile("updates", "update", "Updates", upd_only.len(), if st.checking { "Checking…" } else { "–" }, 1, "Software and maps"),
        Some(_) if !upd_only.is_empty() => {
            let names: Vec<&str> = upd_only.iter().map(|o| o.name.as_str()).take(2).collect();
            tile("updates", "update", "Updates", upd_only.len(), &fmt_size(Some(st.download_size())), 0, &names.join(", "))
        }
        Some(u) => tile("updates", "update", "Updates", 0, "Up to date", 2, &format!("{} items checked", u.offers.len())),
    });
    let folders = st.settings.app_folders.len();
    t.push(if folders == 0 {
        tile("apps", "apps", "Apps", app_n, "No folders", 1, "Add a folder with .prg or .iq files")
    } else if let Some(a) = &st.apps {
        let fitting = a.found.iter().filter(|f| f.fit == Fit::Exact).count();
        tile("apps", "apps", "Apps", app_n, &format!("{fitting} for this watch"), 0, &format!("{} found in {folders} folder(s)", a.found.len()))
    } else {
        tile("apps", "apps", "Apps", app_n, "Looking…", 1, " ")
    });
    t.push(match &st.music {
        Some(m) => {
            let size: u64 = m.tracks.iter().map(|t| t.size).sum();
            let n = m.tracks.len();
            tile("music", "music", "Music", 0, &format!("{n} track{}", plural(n)), 0, &if n > 0 { format!("{} on the watch", fmt_size(Some(size))) } else { "Add files or folders".into() })
        }
        None => tile("music", "music", "Music", 0, "Looking…", 1, " "),
    });
    let gm = st.garmin_maps();
    let nm = st.new_maps();
    t.push(if st.upd.as_ref().is_some_and(|u| u.maps == "universal") {
        let other = st.maps.as_ref().map(|m| format!("{} other file(s)", m.iter().filter(|m| !m.garmin).count())).unwrap_or_default();
        let more = if nm.is_empty() { String::new() } else { format!("{} more to add", nm.len()) };
        tile("maps", "map", "Maps", 0, &format!("{} Garmin map{}", gm.len(), plural(gm.len())), 0, &join(&[more, other]))
    } else if let Some(m) = &st.maps {
        let size: u64 = m.iter().map(|m| m.size).sum();
        let first = m.iter().find_map(|m| m.name.clone()).unwrap_or_default();
        tile("maps", "map", "Maps", 0, &format!("{} map{}", m.len(), plural(m.len())), 0, &format!("{} · {first}", fmt_size(Some(size))))
    } else {
        tile("maps", "map", "Maps", 0, "Looking…", 1, " ")
    });
    let unsaved = st.unsaved().len();
    let folder = st.settings.activity_folder.is_some();
    t.push(match &st.activities {
        Some(_) => tile(
            "activities",
            "activity",
            "Activities",
            if folder { unsaved } else { 0 },
            &format!("{} on the watch", st.on_watch().len()),
            0,
            &if folder { format!("{unsaved} not saved to the {HOST}") } else { "Choose a folder to save them".into() },
        ),
        None => tile("activities", "activity", "Activities", if folder { unsaved } else { 0 }, "Looking…", 1, " "),
    });
    t.push(tile("backup", "backup", "Backup", 0, "Back up", 0, "System files or everything"));
    vec![Block { tiles: model(t), ..block(Kind::Tiles, "overview") }]
}

fn offer_row(st: &State, o: &Offer) -> Row {
    let pend = st.pend(o);
    let app = o.key.starts_with("app:");
    let mut r = row(&o.key, &o.name);
    r.icon = s(if o.map { "map" } else if app { "apps" } else { "update" });
    r.accent = o.action == Action::Update && pend.is_none();
    r.sub = s(format!("{} · {}", o.part, fmt_size(Some(o.size))));
    r.sub_mono = true;
    r.sub_tip = s(&o.target);
    if !o.needed_by.is_empty() {
        r.sub2 = s(if o.needed_by.len() > 3 {
            format!("Needed by {} and {} more", o.needed_by[..3].join(", "), o.needed_by.len() - 3)
        } else {
            format!("Needed by {}", o.needed_by.join(", "))
        });
    }
    if !o.notes.is_empty() {
        r.sub3 = s(o.notes.iter().take(3).cloned().collect::<Vec<_>>().join(" "));
    }
    let busy = st.busy.is_some();
    if let Some(p) = pend {
        r.ends = model(vec![end_chip(chip_tip(&format!("{p}, applied at disconnect"), 1, "The watch takes it in when it is disconnected"))]);
    } else {
        let needs_reg = st.needs_reg(o);
        let state = if o.missing {
            chip_tip("missing", 2, "An installed map needs this file and it is not on the watch")
        } else if needs_reg {
            chip_tip("not registered", 2, "Connect IQ updates come through Garmin Connect, which needs the watch registered to your account")
        } else {
            let text = if app {
                format!("update to {}", o.offered)
            } else if o.action == Action::Update {
                format!("{} → {}", o.installed.as_deref().unwrap_or("new"), o.offered)
            } else {
                o.offered.clone()
            };
            chip(&text, if o.action == Action::Update { 3 } else { 0 })
        };
        // Each update can be installed on its own; the header installs them all.
        let text = if o.missing {
            "Put back"
        } else if needs_reg {
            "Register…"
        } else if o.action == Action::Reinstall {
            "Reinstall"
        } else {
            "Install"
        };
        r.ends = model(vec![end_chip(state), end_btn(btn("install", text).enabled(!busy))]);
    }
    r
}

fn updates(st: &State) -> Vec<Block> {
    let mut out = vec![];
    let only = st.updates_only();
    let all = st.install_all();
    let busy = st.busy.is_some();
    let mut b = vec![btn("check", if st.checking { "Checking…" } else { "Check" }).enabled(!st.checking && !busy)];
    if !all.is_empty() {
        b.push(btn("install-all", &format!("Install all · {}", fmt_size(Some(st.download_size())))).primary(true).enabled(!busy));
    }
    out.push(sect("updates", &if st.upd.is_some() { format!("Updates · {}", only.len()) } else { "Updates".into() }, b));
    let Some(u) = &st.upd else { return out };
    if !only.is_empty() {
        out.push(list("updates", only.iter().map(|o| offer_row(st, o)).collect()));
    } else {
        out.push(empty("Everything on the watch is current: software and maps.", 1));
    }
    if !u.maps_note.is_empty() {
        out.push(note(&format!("Maps not checked, Garmin's map service did not answer ({}); check again later.", u.maps_note)));
    }
    if !u.apps_note.is_empty() {
        out.push(note(&format!("Connect IQ apps not checked: {}.", u.apps_note)));
    } else if u.apps_checked > 0 {
        let any = u.offers.iter().any(|o| o.key.starts_with("app:"));
        out.push(note(&format!(
            "Connect IQ: {} app{} from the store checked{}.",
            u.apps_checked,
            plural(u.apps_checked),
            if any { "" } else { ", all current" }
        )));
    }
    if !matches!(u.maps.as_str(), "universal" | "legacy" | "none") && u.maps_note.is_empty() {
        out.push(empty(&format!("This watch gets its maps from Garmin's older map service ({}), which GarminSync does not support yet.", u.maps), 2));
    }
    out.push(Block { text: s("Show what can be reinstalled (maps are added and removed in Maps)"), checked: st.show_more, ..block(Kind::Check, "show-more") });
    if st.show_more {
        let r = st.reinstalls();
        if !r.is_empty() {
            out.push(sect("reinstalls", &format!("On the watch · {}", r.len()), vec![]));
            out.push(list("updates", r.iter().map(|o| offer_row(st, o)).collect()));
        }
    }
    out
}

fn entry_row(st: &State, e: &Entry) -> Row {
    let apps = st.apps.as_ref().unwrap();
    let busy = st.busy.is_some();
    let mut r = row(&format!("{}|{}", e.uuid, e.kind), &e.name);
    r.icon = s(match e.kind {
        7 => "music",
        8 => "activity",
        3 => "watch",
        _ => "apps",
    });
    r.accent = e.ciq;
    r.sub = s(join(&[
        if e.ciq { "Connect IQ".into() } else { "built-in".into() },
        if e.ciq { format!("version {}", e.version) } else { String::new() },
        if e.ciq { fmt_size(Some(e.size)) } else { String::new() },
    ]));
    let store_remove = || btn("noop", "Remove").enabled(false).tip("Garmin Express does not remove the Connect IQ Store either");
    if apps.pending_removal.contains(&e.uuid) {
        r.ends = cs(vec![chip("removed when disconnected", 2)]);
    } else if let Some(shown) = st.pending_menu(e) {
        let what = if e.kind == 2 {
            if shown { "shown" } else { "hidden" }
        } else if shown {
            "added"
        } else {
            "taken out"
        };
        r.ends = cs(vec![chip(&format!("{what} when disconnected"), 2)]);
    } else if e.ciq && menu_kind(e.kind) && !e.in_menu && e.kind != 2 {
        r.ends = bs(vec![
            btn("menu", "Add").enabled(!busy).tip("Puts it back into the watch's menu"),
            if e.uuid == CIQ_STORE { store_remove() } else { btn("entry", "Remove").enabled(!busy).tip("Removes the app from the watch") },
        ]);
    } else if e.uuid == CIQ_STORE {
        r.ends = bs(vec![store_remove()]);
    } else if removes_app(e) {
        r.ends = bs(vec![btn("entry", "Remove").enabled(!busy).tip("Removes the app from the watch")]);
    } else if e.in_menu {
        r.ends = bs(vec![btn("entry", if e.kind == 2 { "Hide" } else { "Remove" }).enabled(!busy).tip(if e.kind == 2 {
            "Takes it out of the glance loop; the app stays and the glance can be shown again"
        } else {
            "Takes it out of the watch's menu; it can be added again"
        })]);
    } else {
        r.ends = bs(vec![btn("entry", if e.kind == 2 { "Show" } else { "Add" }).enabled(!busy)]);
    }
    r
}

fn apps(st: &State) -> Vec<Block> {
    let busy = st.busy.is_some();
    let mut out = vec![sect("apps", "App folders", vec![btn("add-folder", "Add folder…").icon("folder")])];
    for f in &st.settings.app_folders {
        out.push(Block { text: s(f), title: s("watched"), tip: s(f), ..block(Kind::Folder, &format!("folder\u{1}{f}")) });
    }
    if st.settings.app_folders.is_empty() {
        out.push(empty("Add a folder that holds Connect IQ apps (.prg builds or .iq packages), e.g. a project's bin folder.", 0));
    } else {
        out.push(Block { text: s(if st.scanning { "looking…" } else { "" }), ..sect("found", "Found in folders", vec![]) });
        if let Some(stopped) = st.apps.as_ref().and_then(|a| a.stopped.clone()) {
            out.push(empty(&format!("Search {stopped}."), 2));
        }
        match &st.apps {
            Some(a) if !a.found.is_empty() => {
                let rows = a
                    .found
                    .iter()
                    .map(|f| {
                        let mut r = row(&f.path.to_string_lossy(), &f.name);
                        r.icon = s(if f.app_type.as_deref() == Some("watchface") { "watch" } else { "apps" });
                        r.accent = f.fit == Fit::Exact;
                        r.sub = s(join(&[
                            f.app_type.clone().unwrap_or_default(),
                            format!(".{}", f.kind),
                            fmt_size(Some(f.size)),
                            f.modified.map(|m| format!("{} {}", fmt_day(m as i64), fmt_time(m as i64))).unwrap_or_default(),
                        ]));
                        r.chips_below = model(vec![match f.fit {
                            Fit::Exact => chip(&format!("built for this watch ({})", f.built_for), 1),
                            Fit::Other => chip(&format!("built for {}", f.built_for), 2),
                            _ if f.built_for == "no device in its name" => chip("no device in its name", 0),
                            _ => chip_tip(
                                &format!("built for {}, a device GarminSync can not name", f.built_for),
                                0,
                                &format!("Neither the Connect IQ SDK on this {HOST} nor Garmin's device list knows this device id"),
                            ),
                        }]);
                        r.ends = bs(vec![match st.installed_state(f) {
                            Some("installed") => btn("noop", "Installed").enabled(false),
                            Some("update") => btn("install-app", "Update").primary(true).enabled(!busy).tip("This build differs from the one on the watch"),
                            Some("waiting") => btn("noop", "Waiting for disconnect").enabled(false).tip("In GARMIN/Apps: the watch installs it when it is disconnected"),
                            _ if f.kind == "iq" && f.fit != Fit::Exact => btn("noop", "No build").enabled(false),
                            _ => btn("install-app", if matches!(f.fit, Fit::Other | Fit::Unknown) { "Install anyway" } else { "Install" })
                                .primary(f.fit == Fit::Exact)
                                .enabled(!busy),
                        }]);
                        r
                    })
                    .collect();
                out.push(list("found", rows));
            }
            Some(_) => out.push(empty("No .prg or .iq files in these folders.", 0)),
            None => {}
        }
    }
    let on_watch_note = st
        .apps
        .as_ref()
        .map(|a| format!("{} Connect IQ · {} built-in in the menus", a.installed.len(), a.entries.iter().filter(|e| e.kind != 8 && e.in_menu && !e.ciq).count()))
        .unwrap_or_default();
    out.push(Block { text: s(on_watch_note), ..sect("on-watch", "On the watch", vec![]) });
    let Some(a) = &st.apps else { return out };
    if !a.prg_files.is_empty() {
        let rows = a
            .prg_files
            .iter()
            .map(|f| {
                let mut r = row(&f.id, &f.name);
                r.icon = s("apps");
                r.sub = s(format!("{} · in GARMIN/Apps, installed when the watch is disconnected", fmt_size(Some(f.size))));
                r.ends = bs(vec![btn("remove-prg", "Remove").enabled(!busy)]);
                r
            })
            .collect();
        out.push(list("prg", rows));
    }
    let pending = a.pending_removal.len() + a.pending_menu.len();
    if pending > 0 {
        let tip = if a.pending_removal.is_empty() { "Undoes the menu changes" } else { "Undoes the menu changes; a removed app's file is already deleted" };
        out.push(Block {
            text: s(format!("{pending} change{} waiting: the watch applies them when you disconnect it.", plural(pending))),
            buttons: model(vec![btn("cancel-changes", "Cancel changes").enabled(!busy).tip(tip)]),
            ..block(Kind::Pending, "apps")
        });
    }
    out.push(note("The order of the menus is set on the watch or in Garmin Connect on the phone, which change it through the watch's own settings. GarminSync does not set it."));
    // Apps, glances and activities are in the lists only when they are in
    // the watch's menus (the app drawer, the glance loop); the rest,
    // Connect IQ apps included, are listed apart. Watch faces and music
    // providers are no menu entries, so they are always listed. The watch
    // lists an app and its glance as two entries and orders them in two
    // menus, so the list shows each kind in a group of its own.
    let menu_apps: Vec<&Entry> = a.entries.iter().filter(|e| e.kind != 8 && (!menu_kind(e.kind) || e.in_menu)).collect();
    for (kind, title) in [(1, "Apps"), (2, "Glances"), (7, "Music providers")] {
        let group: Vec<&&Entry> = menu_apps.iter().filter(|e| e.kind == kind).collect();
        if !group.is_empty() {
            out.push(Block { text: s(format!("{title} · {}", group.len())), ..block(Kind::Subhead, "") });
            out.push(list("entries", group.iter().map(|e| entry_row(st, e)).collect()));
        }
    }
    let faces: Vec<&&Entry> = menu_apps.iter().filter(|e| e.kind == 3).collect();
    if !faces.is_empty() {
        out.push(sect("faces", &format!("Watch faces · {}", faces.len()), vec![]));
        out.push(list("entries", faces.iter().map(|e| entry_row(st, e)).collect()));
    }
    let activities: Vec<&Entry> = a.entries.iter().filter(|e| e.kind == 8 && e.in_menu).collect();
    out.push(Block { text: s(format!("{} Activities in the menu ({})", if st.show_activities { "▾" } else { "▸" }, activities.len())), ..block(Kind::Fold, "activities") });
    if st.show_activities {
        out.push(list("entries", activities.iter().map(|e| entry_row(st, e)).collect()));
    }
    let hidden: Vec<&Entry> = a.entries.iter().filter(|e| menu_kind(e.kind) && !e.in_menu).collect();
    out.push(Block { text: s(format!("{} Not in the menus ({})", if st.show_hidden { "▾" } else { "▸" }, hidden.len())), ..block(Kind::Fold, "hidden") });
    if st.show_hidden {
        out.push(list("entries", hidden.iter().map(|e| entry_row(st, e)).collect()));
    }
    out
}

fn backup(st: &State) -> Vec<Block> {
    let busy = st.busy.is_some();
    let mut a = row("system", "System backup");
    a.sub2 = s("Settings, logs and Garmin's own files. No music, maps, activities or health data.");
    a.ends = bs(vec![btn("backup-system", "Back up").primary(true).enabled(!busy)]);
    let mut b = row("full", "Everything");
    b.sub2 = s("All files on the watch, which can take an hour or more.");
    b.ends = bs(vec![btn("backup-full", "Back up").enabled(!busy)]);
    let mut c = row("folder", "Folder");
    c.sub = s(st.settings.backup_folder.as_deref().unwrap_or("not chosen"));
    c.sub_mono = true;
    c.ends = bs(vec![btn("change-backup", "Change")]);
    vec![sect("backup", "Backup", vec![]), list("backup", vec![a, b, c])]
}

fn music(st: &State) -> Vec<Block> {
    let busy = st.busy.is_some();
    let mut out = vec![];
    let size: u64 = st.music.as_ref().map(|m| m.tracks.iter().map(|t| t.size).sum()).unwrap_or(0);
    let title = match &st.music {
        Some(m) => join(&["Music".into(), format!("{} files", m.tracks.len()), fmt_size(Some(size))]),
        None => "Music".into(),
    };
    out.push(sect("music", &title, vec![btn("add-files", "Add files…").enabled(!busy), btn("add-folder", "Add folder…").enabled(!busy)]));
    let free = st.music.as_ref().and_then(|m| m.free).map(|f| format!("{} free", fmt_size(Some(f)))).unwrap_or_default();
    out.push(Block {
        options: model(vec![s("Music"), s("Podcasts"), s("Audiobooks")]),
        selected: s(&st.music_section),
        text: s(join(&["new files go here".into(), free])),
        ..block(Kind::Seg, "section")
    });
    let Some(m) = &st.music else { return out };
    let selected = st.tracks_selected();
    if !m.tracks.is_empty() {
        let rows = m
            .tracks
            .iter()
            .map(|t| {
                let name = t.path.rsplit('/').next().unwrap_or(&t.path);
                let dir = t.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                let mut r = row(&t.id, name);
                r.check = st.music_sel.contains(&t.id) as i32;
                r.icon = s("music");
                r.icon_size = 16.0;
                r.sub = s(format!("{}/{dir} · {}", t.section, fmt_size(Some(t.size))));
                r.link = true;
                r
            })
            .collect();
        out.push(list("tracks", rows));
        let n = selected.len();
        out.push(Block {
            buttons: model(vec![btn("remove-tracks", &format!("Remove {} selected", if n > 0 { n.to_string() } else { String::new() }).replace("  ", " "))
                .enabled(n > 0 && !busy)]),
            ..block(Kind::Actions, "music")
        });
    } else {
        out.push(empty("No music, podcasts or audiobooks on the watch. Add MP3, M4A, M4B, AAC or WAV files; a folder keeps its name and sub-folders.", 0));
    }
    let n = selected.len();
    out.push(sect("playlists", &format!("Playlists · {}", m.playlists.len()), vec![btn(
        "new-playlist",
        &format!("New playlist from {} selected", if n > 0 { n.to_string() } else { "the".into() }),
    )
    .enabled(n > 0 && !busy)
    .tip("Tick tracks above first")]));
    if m.playlists.is_empty() {
        out.push(empty("No playlists. Tick tracks above and make one; the watch shows it under its music playlists.", 0));
        return out;
    }
    let on_watch: std::collections::HashSet<String> = m.tracks.iter().map(|t| track_path(t).to_lowercase()).collect();
    let rows = m
        .playlists
        .iter()
        .map(|p| {
            let missing = p.tracks.iter().filter(|t| !on_watch.contains(&t.to_lowercase())).count();
            let mut r = row(&p.file_name, &list_name(p));
            r.icon = s("music");
            r.icon_size = 16.0;
            r.sub = s(format!(
                "{} track{}{}",
                p.tracks.len(),
                plural(p.tracks.len()),
                if missing > 0 { format!(" · {missing} not on the watch") } else { String::new() }
            ));
            r.link = true;
            r.expanded = st.open_list.as_ref() == Some(&p.file_name);
            let mut b = vec![];
            if n > 0 {
                b.push(btn("add-to-playlist", &format!("Add {n}")).enabled(!busy));
            }
            b.push(btn("rename-playlist", "Rename").enabled(!busy));
            b.push(btn("delete-playlist", "Delete").enabled(!busy));
            r.ends = bs(b);
            if r.expanded {
                r.detail = 2;
                r.tracks = model(
                    p.tracks
                        .iter()
                        .enumerate()
                        .map(|(i, t)| TrackItem {
                            num: s((i + 1).to_string()),
                            text: s(t.rsplit('/').next().unwrap_or(t)),
                            tip: s(t),
                            gone: !on_watch.contains(&t.to_lowercase()),
                            up: i > 0,
                            enabled: !busy,
                        })
                        .collect(),
                );
            }
            r
        })
        .collect();
    out.push(list("playlists", rows));
    out
}

/// Names for the kinds of files a map is made of; kinds not listed keep
/// Garmin's name.
fn part_name(k: &str) -> &str {
    match k {
        "PreProgrammedNamedMaps" => "map",
        "SubRegionDEMMaps" => "elevation",
        "TopoActiveInstaSearch" => "search index",
        "Etyp" => "element types",
        "BaseMaps" => "base map",
        k => k,
    }
}

fn source_name(x: &str) -> &str {
    match x {
        "osm" => "OpenStreetMap",
        "software_map_download" => "Garmin",
        x => x,
    }
}

fn map_hint(o: &Offer) -> &'static str {
    let kind = o.info.as_ref().map(|i| i.kind.as_str()).unwrap_or("");
    if o.name.to_lowercase().contains("ski") {
        "Ski runs and lifts, used by the ski activities."
    } else if kind == "Golf" {
        "Golf course maps for the golf activity."
    } else if kind == "Base maps" {
        "The world map the watch always shows under the others. Garmin does not let it be removed."
    } else if kind == "TopoActive" {
        "Topographic map with roads, trails and elevation for navigation and routing in this region. The watch only needs the regions you go to, so install one before a trip and remove it after if space is short."
    } else {
        ""
    }
}

fn map_row(st: &State, o: &Offer) -> Row {
    let busy = st.busy.is_some();
    let pend = st.pend(o);
    let mut r = row(&o.key, &o.name);
    r.icon = s("map");
    r.accent = o.action == Action::Update && pend.is_none();
    r.sub = s(join(&[
        o.installed.clone().unwrap_or(o.offered.clone()),
        fmt_size(Some(o.size)),
        o.info.as_ref().map(|i| i.region.clone()).unwrap_or_default(),
    ]));
    r.sub_mono = true;
    r.link = true;
    r.link_tip = s("Show what this map is");
    r.expanded = st.open_map.as_ref() == Some(&o.key);
    if let Some(p) = pend {
        r.ends = model(vec![end_chip(chip_tip(&format!("{p}, applied at disconnect"), 1, "The watch takes it in when it is disconnected"))]);
    } else if o.action == Action::Available {
        r.ends = bs(vec![btn("install", "Install").enabled(!busy)]);
    } else {
        let mut e = vec![];
        if o.action == Action::Update {
            e.push(end_btn(btn("install", &format!("Update to {}", o.offered)).primary(true).enabled(!busy)));
        }
        if o.removable {
            e.push(end_btn(btn("remove-map", "Remove").enabled(!busy)));
        } else if !o.key.starts_with("rmu:") {
            e.push(end_chip(chip_tip("built in", 0, "Garmin does not allow removing this map")));
        }
        r.ends = model(e);
    }
    if let (true, Some(info)) = (r.expanded, &o.info) {
        r.detail = 1;
        match st.previews.get(&o.key) {
            Some(Some(img)) => {
                r.image = img.clone();
                r.has_image = true;
                r.image_big = st.big_preview;
            }
            Some(None) => {}
            None if !info.preview_url.is_empty() => r.image_note = s("Loading the coverage…"),
            None => {}
        }
        let version = match &o.installed {
            Some(i) if *i != o.offered => format!("{i} on the watch, {} offered", o.offered),
            _ => o.offered.clone(),
        };
        let size = fmt_size(Some(o.size))
            + &match (o.action == Action::Available, st.maps_free) {
                (true, Some(free)) if o.size > free => " (more than the free space)".to_string(),
                (true, Some(free)) => format!(" ({} free)", fmt_size(Some(free))),
                _ => String::new(),
            };
        let facts = [
            ("Type", info.kind.clone()),
            ("Region", info.region.clone()),
            ("Version", version),
            ("Size", size),
            ("Contains", info.parts.iter().map(|(k, n)| format!("{} {}", part_name(k), fmt_size(Some(*n)))).collect::<Vec<_>>().join(", ")),
            ("Data", info.source.split(", ").filter(|x| !x.is_empty()).map(source_name).collect::<Vec<_>>().join(", ")),
            ("Shares files with", o.shares_with.join(", ")),
            (
                "Removable",
                if o.action == Action::Available {
                    String::new()
                } else if o.removable {
                    "yes".into()
                } else {
                    "no, Garmin keeps it on the watch".into()
                },
            ),
        ];
        r.facts = model(facts.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| Fact { k: s(k), v: s(v) }).collect());
        r.hint = s(map_hint(o));
    }
    r
}

fn maps(st: &State) -> Vec<Block> {
    let busy = st.busy.is_some();
    let gm = st.garmin_maps();
    let nm = st.new_maps();
    let mut out = vec![];
    let title = match &st.upd {
        Some(u) if u.maps == "legacy" => format!("Garmin map updates · {}", gm.len()),
        Some(_) => format!("Garmin maps · {} on the watch", gm.len()),
        None => "Garmin maps".into(),
    };
    out.push(sect("maps", &title, vec![btn("check", if st.checking { "Checking…" } else { "Check" }).enabled(!st.checking && !busy)]));
    if let Some(free) = st.maps_free {
        let legacy = st.upd.as_ref().is_some_and(|u| u.maps == "legacy");
        out.push(note(&if legacy {
            format!("{} free on the watch. This watch gets its maps from Garmin's older map service, which lists the updates of the maps on the watch; each update replaces the map's old files. Adding and removing maps is not part of that service. Click a map's name for what it covers.", fmt_size(Some(free)))
        } else {
            format!("{} free on the watch. Remove takes a map off the watch and Install brings it back at any time; maps marked built in stay. Files a map shares with other maps are kept, and if the watch deletes them when it is disconnected, Updates lists them to put back. Click a map's name for what it covers.", fmt_size(Some(free)))
        }));
    }
    match &st.upd {
        None => out.push(empty(if st.checking { "Asking Garmin's map service…" } else { "Check to see the Garmin maps for this watch." }, 0)),
        Some(u) if u.maps == "none" => out.push(empty("This watch has no maps.", 0)),
        Some(u) if !u.maps_note.is_empty() => out.push(empty(&format!("Garmin's map service did not answer ({}); check again later.", u.maps_note), 2)),
        Some(u) if u.maps != "universal" && u.maps != "legacy" => {
            out.push(empty(&format!("This watch gets its maps from Garmin's older map service ({}), which GarminSync does not support yet.", u.maps), 2))
        }
        Some(_) => {
            out.push(list("maps", gm.iter().map(|o| map_row(st, o)).collect()));
            if !nm.is_empty() {
                out.push(sect("new-maps", &format!("Maps you can add · {}", nm.len()), vec![]));
                out.push(list("maps", nm.iter().map(|o| map_row(st, o)).collect()));
            }
        }
    }
    let other: Option<Vec<_>> = st.maps.as_ref().map(|m| m.iter().filter(|m| !m.garmin).collect());
    let title = match &other {
        Some(o) => format!("Other map files · {}", o.len()),
        None => "Other map files".into(),
    };
    out.push(sect("other-maps", &title, vec![btn("add-map", "Add map file…").enabled(!busy)]));
    match other {
        Some(o) if !o.is_empty() => {
            let rows = o
                .iter()
                .map(|m| {
                    let mut r = row(&m.file_name, m.name.as_deref().unwrap_or(&m.file_name));
                    r.icon = s("map");
                    r.accent = true;
                    r.sub = s(format!("{} · {}", m.file_name, fmt_size(Some(m.size))));
                    r.sub_mono = true;
                    r.ends = bs(vec![btn("remove-file", "Remove").enabled(!busy)]);
                    r
                })
                .collect();
            out.push(list("other-maps", rows));
        }
        Some(_) => out.push(empty("Your own .img maps (e.g. from OpenStreetMap) go here.", 0)),
        None => out.push(empty("Reading the maps on the watch…", 0)),
    }
    out
}

fn activities(st: &State) -> Vec<Block> {
    let busy = st.busy.is_some();
    let on_watch = st.on_watch();
    let unsaved = st.unsaved();
    let nic = st.not_in_connect();
    let restorable = st.restorable();
    let mut out = vec![];
    let mut b = vec![];
    if !nic.is_empty() {
        b.push(btn("upload-all", &format!("Upload {}", nic.len())).enabled(!busy).tip("Uploads the activities Garmin Connect does not have"));
    }
    if !restorable.is_empty() {
        b.push(btn("restore-all", &format!("Restore {}", restorable.len())).enabled(!busy).tip("Puts every saved activity this watch does not have on it, e.g. from another watch"));
    }
    if !on_watch.is_empty() {
        b.push(btn("delete-all", "Delete all").enabled(!busy).tip("Deletes every activity from the watch"));
    }
    b.push(
        btn("save-new", &format!("Save new to {HOST}"))
            .primary(true)
            .enabled(!(busy || (st.activities.is_some() && unsaved.is_empty() && st.settings.activity_folder.is_some())))
            .tip("Copies the activities the activity folder does not have yet"),
    );
    let title = if st.activities.is_some() { format!("Activities · {} on the watch", on_watch.len()) } else { "Activities".into() };
    out.push(sect("activities", &title, b));
    let mut f = row("folder", "Activity folder");
    f.sub = s(st.settings.activity_folder.as_deref().unwrap_or("not chosen"));
    f.sub_mono = true;
    f.ends = bs(vec![btn("change-folder", "Change")]);
    let mut a = row("auto", "Save new activities when the watch connects");
    a.sub = s("Copies FIT files that are not in the folder yet");
    a.toggle = st.settings.auto_save_activities as i32;
    let mut c = row("fit", "Courses and workouts");
    c.sub2 = s("Save copies the watch's into the activity folder; Send puts .fit files on a watch, which takes them in at disconnect");
    c.ends = bs(vec![btn("save-fit", "Save").enabled(!busy), btn("send-fit", "Send…").enabled(!busy)]);
    out.push(list("activity-settings", vec![f, a, c]));
    match &st.activities {
        Some(list_) if !list_.is_empty() => {
            let rows = list_
                .iter()
                .map(|x| {
                    let sm = x.summary.as_ref();
                    let start = sm.and_then(|s| s.start).map(|t| format!("{} {}", fmt_day(t as i64), fmt_time(t as i64))).unwrap_or_default();
                    let mut r = row(&x.name, &join(&[sm.and_then(|s| s.sport.clone()).unwrap_or("Activity".into()), start]));
                    r.icon = s("activity");
                    r.accent = x.on_watch && !x.saved;
                    r.sub = s(join(&[
                        fmt_dur(sm.and_then(|s| s.timer.or(s.elapsed))),
                        fmt_km(sm.and_then(|s| s.distance)),
                        sm.and_then(|s| s.avg_hr).map(|h| format!("{h} bpm")).unwrap_or_default(),
                        fmt_size(Some(x.size)),
                    ]));
                    let mut e = vec![];
                    if !x.on_watch {
                        if x.restored {
                            e.push(end_chip(chip_tip("restored", 1, "Put in GARMIN/NewFiles; the watch takes it in when it is disconnected")));
                        } else {
                            e.push(end_chip(chip(&format!("only on the {HOST}"), 0)));
                            e.push(end_btn(btn("restore", "Restore").enabled(!busy).tip("Puts the saved file back on the watch")));
                        }
                    } else {
                        match st.in_connect.get(&x.name) {
                            Some(Some(_)) => e.push(end_chip(chip_tip("in Connect", 1, "Garmin Connect has this activity"))),
                            Some(None) => e.push(end_btn(btn("upload", "Upload").enabled(!busy))),
                            None => {}
                        }
                        e.push(if x.saved { end_chip(chip("saved", 1)) } else { end_btn(btn("save", "Save").enabled(!busy)) });
                        r.trail = btn("delete", "").icon("trash").enabled(!busy).tip("Delete from the watch");
                    }
                    r.ends = model(e);
                    r
                })
                .collect();
            out.push(list("activities", rows));
        }
        Some(_) => out.push(empty("No activities on the watch right now.", 0)),
        None => {}
    }
    if st.activities.is_some() && st.account.is_none() {
        out.push(note("Sign in to Garmin (Settings) to see which activities Garmin Connect has and to upload the others."));
    }
    out
}

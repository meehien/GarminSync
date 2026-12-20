#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! GarminSync-Slint: GarminSync with its window drawn by Slint, with the same
//! functions and look as the Tauri app (crates/app) and the same backend
//! (crates/backend). The window is in ui/*.slint, the app's logic in
//! src/ctl.rs (the script of App.svelte) and src/view.rs (its markup).
//!
//! GARMINSYNC_MOCK=<json> answers from that file instead of the watch
//! (build/ui-mock-data.json); with GARMINSYNC_SHOT=<view> and
//! GARMINSYNC_SHOTS=<folder> the app draws that view of the checks into
//! <folder>/<view>.png and ends (build/slint-shots.sh).

mod actions;
mod api;
mod ctl;
mod files;
mod fmt;
mod mock;
mod shots;
mod sso;
mod view;
mod window;

use std::sync::Arc;

use slint::ComponentHandle;

use api::Api;
use ctl::{Ctl, later, spawn};
use garminsync_backend::{Devices, Events, Progress};

slint::include_modules!();

/// The backend's events, handed to the event loop.
struct SlintEvents;

impl Events for SlintEvents {
    fn progress(&self, p: Progress) {
        later(move |c| c.on_progress(p));
    }
    fn devices(&self, d: Devices) {
        later(move |c| c.set_devices(d));
    }
    fn apps(&self) {
        later(|c| spawn(async move { c.scan_apps().await }));
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--views") {
        // the views of the checks, for build/slint-shots.sh
        return println!("{}", shots::VIEWS.join(" "));
    }
    let mock = std::env::var("GARMINSYNC_MOCK").ok().map(|p| mock::Mock::load(&p).unwrap_or_else(|e| panic!("{e}")));
    let shot = std::env::var("GARMINSYNC_SHOT").ok();
    let api: Arc<dyn Api> = match &mock {
        Some(m) => m.clone(),
        None => Arc::new(api::Real(garminsync_backend::Backend::new())),
    };
    if let Err(e) = window::select_backend(&api, shot.is_none()) {
        eprintln!("GarminSync: no window system ({e})");
        std::process::exit(1);
    }
    let ui = AppWindow::new().expect("the window");
    ui.global::<Css>().set_mac(cfg!(target_os = "macos"));
    let c = Ctl::install(api.clone(), &ui);
    actions::wire(&c, &ui);
    window::wire(&ui, api.clone());
    c.render();
    api.start(Arc::new(SlintEvents));
    if let (Some(view), Some(m)) = (&shot, &mock) {
        shots::prepare(m, view);
    }
    let k = c.clone();
    spawn(async move { k.startup().await });
    let failed = std::rc::Rc::new(std::cell::Cell::new(false));
    if let (Some(view), Some(m)) = (shot, mock) {
        let (k, f) = (c.clone(), failed.clone());
        spawn(async move {
            f.set(!shots::run(&k, &m, &view).await);
            let _ = slint::quit_event_loop();
        });
    }
    ui.run().expect("the event loop");
    if failed.get() {
        std::process::exit(1);
    }
}

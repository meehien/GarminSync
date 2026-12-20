#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! GarminSync-SignIn: Garmin's sign-in page in a window, for the Slint app,
//! which has no web view of its own. It uses the same GarminSyncData as the
//! app (both programs sit in the same folder), opens the page with a new
//! browser profile each time (Express also clears its cookies first), and
//! trades the service ticket the page's navigations give for the Connect
//! token, which the backend keeps. The app reads one line per event from its
//! standard output:
//!
//!   PAGE <host><path>    a page the window went to (the query holds the ticket: left out)
//!   ACCOUNT <json>       signed in: {"user": ..., "at": ...}
//!   ERROR <text>         the sign-in failed
//!
//! Closing the window without signing in ends it with no ACCOUNT line.

use std::io::Write;

fn say(line: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{line}");
    let _ = o.flush();
}

/// Host and path of a URL, without its query and fragment.
fn host_path(url: &str) -> &str {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    rest.split(['?', '#']).next().unwrap_or(rest)
}

#[cfg(any(windows, target_os = "macos"))]
fn main() {
    use std::sync::Mutex;
    use garminsync_backend::garminsync_core::connect::TicketWatch;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::WindowBuilder;

    let backend = garminsync_backend::Backend::new();
    let start = match backend.sign_in_start() {
        Ok(s) => s,
        Err(e) => return say(&format!("ERROR {e}")),
    };
    let event_loop = EventLoopBuilder::<()>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = match WindowBuilder::new()
        .with_title("Sign in to Garmin")
        .with_inner_size(tao::dpi::LogicalSize::new(460.0, 760.0))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => return say(&format!("ERROR sign-in window: {e}")),
    };
    // A new profile each time: a folder of its own in GarminSyncData on
    // Windows; on macOS, where WebKit has no profile folders, a private
    // session that keeps nothing.
    #[cfg(not(target_os = "macos"))]
    let profile = garminsync_backend::garminsync_core::paths::data_dir().ok().map(|d| d.join("webview-sso"));
    #[cfg(not(target_os = "macos"))]
    if let Some(p) = &profile {
        let _ = std::fs::remove_dir_all(p);
    }
    #[cfg(target_os = "macos")]
    let profile: Option<std::path::PathBuf> = None;
    let mut context = wry::WebContext::new(profile);
    let watch = Mutex::new(TicketWatch::default());
    let b = backend.clone();
    let builder = wry::WebViewBuilder::new_with_web_context(&mut context).with_url(&start.url).with_navigation_handler(move |url: String| {
        say(&format!("PAGE {}", host_path(&url)));
        if let Some((ticket, service)) = watch.lock().unwrap().navigated(&url) {
            let (b, proxy) = (b.clone(), proxy.clone());
            std::thread::spawn(move || {
                match b.sign_in_finish(&ticket, &service) {
                    Ok(a) => say(&format!("ACCOUNT {}", serde_json::json!({ "user": a.user, "at": a.at }))),
                    Err(e) => say(&format!("ERROR {e}")),
                }
                let _ = proxy.send_event(());
            });
        }
        true
    });
    #[cfg(target_os = "macos")]
    let builder = builder.with_incognito(true);
    let _webview = match builder.build(&window) {
        Ok(w) => w,
        Err(e) => return say(&format!("ERROR sign-in page: {e}")),
    };
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } | Event::UserEvent(()) => *flow = ControlFlow::Exit,
            _ => {}
        }
    });
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    let _ = host_path;
    say("ERROR the sign-in window needs Windows or macOS");
}

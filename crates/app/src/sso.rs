//! Signing in: Garmin's sign-in page in a window of the app (SignInWindow in
//! ui/app.slint) with the system's web view inside it, WebView2 on Windows
//! and WKWebView on macOS, put there by wry. The page gets a new browser
//! profile each time (Express also clears its cookies first): a folder of
//! its own in GarminSyncData on Windows, a private session on macOS. The
//! page's navigations give the service ticket (TicketWatch), which the
//! backend trades for the Connect token and keeps; the window then closes.
//! Only host and path of the pages go to the output, as the query holds the
//! ticket.
//!
//! The system's browser can not do this: Garmin's server sends the page with
//! the ticket to a Garmin address it chooses for the Express client, where
//! the app would never see it.

/// Host and path of a URL, without its query and fragment.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn host_path(url: &str) -> &str {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    rest.split(['?', '#']).next().unwrap_or(rest)
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use std::cell::RefCell;

    use slint::ComponentHandle;
    use slint::winit_030::WinitWindowAccessor;

    use super::host_path;
    use crate::SignInWindow;
    use crate::ctl::{later, spawn};
    use garminsync_backend::Progress;
    use garminsync_backend::garminsync_core::connect::TicketWatch;

    struct Open {
        win: SignInWindow,
        view: wry::WebView,
        _context: Box<wry::WebContext>,
    }

    thread_local! {
        static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    }

    pub fn is_open() -> bool {
        OPEN.with(|o| o.borrow().is_some())
    }

    pub fn to_front() {
        OPEN.with(|o| {
            if let Some(o) = o.borrow().as_ref() {
                let _ = o.win.show();
                let _ = o.view.focus();
            }
        });
    }

    /// The web view over the whole window.
    fn bounds(win: &SignInWindow) -> wry::Rect {
        let s = win.window().size();
        wry::Rect {
            position: wry::dpi::PhysicalPosition::new(0, 0).into(),
            size: wry::dpi::PhysicalSize::new(s.width, s.height).into(),
        }
    }

    /// Closes the window and its web view.
    pub fn close() {
        if let Some(o) = OPEN.with(|o| o.borrow_mut().take()) {
            drop(o.view);
            let _ = o.win.hide();
        }
    }

    /// Opens the window and puts the page into it once the system's window
    /// exists (Slint makes it after `show`, on its event loop).
    pub async fn open(url: &str) -> Result<(), String> {
        let win = SignInWindow::new().map_err(|e| e.to_string())?;
        win.show().map_err(|e| e.to_string())?;
        let native = win.window().winit_window().await.map_err(|e| format!("sign-in window: {e}"))?;
        #[cfg(not(target_os = "macos"))]
        let profile = garminsync_backend::garminsync_core::paths::data_dir().ok().map(|d| d.join("webview-sso"));
        #[cfg(not(target_os = "macos"))]
        if let Some(p) = &profile {
            let _ = std::fs::remove_dir_all(p);
        }
        #[cfg(target_os = "macos")]
        let profile: Option<std::path::PathBuf> = None;
        let mut context = Box::new(wry::WebContext::new(profile));
        let watch = RefCell::new(TicketWatch::default());
        let builder = wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_url(url)
            .with_bounds(bounds(&win))
            .with_navigation_handler(move |u: String| {
                let page = host_path(&u).to_string();
                // the check of the window (GARMINSYNC_SHOT=sign-in-page): the page loaded
                if std::env::var("GARMINSYNC_SHOT").as_deref() == Ok("sign-in-page") {
                    println!("sign-in-page ok {page}");
                    let _ = slint::quit_event_loop();
                }
                let ticket = watch.borrow_mut().navigated(&u);
                later(move |c| {
                    c.on_progress(Progress { job: "sign-in".into(), stage: "page".into(), part: page, ..Default::default() });
                    if let Some((ticket, service)) = ticket {
                        spawn(async move {
                            let r = c.call(move |a| a.sign_in_finish(&ticket, &service)).await;
                            close();
                            c.signed_in(r);
                        });
                    }
                });
                true
            });
        #[cfg(target_os = "macos")]
        let builder = builder.with_incognito(true);
        let view = builder.build_as_child(&*native).map_err(|e| format!("sign-in page: {e}"))?;
        win.on_resized(|| {
            OPEN.with(|o| {
                if let Some(o) = o.borrow().as_ref() {
                    let _ = o.view.set_bounds(bounds(&o.win));
                }
            })
        });
        // closing the window ends the sign-in; the web view goes with it
        win.window().on_close_requested(|| {
            spawn(async { close() });
            slint::CloseRequestResponse::HideWindow
        });
        OPEN.with(|o| *o.borrow_mut() = Some(Open { win, view, _context: context }));
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub fn is_open() -> bool {
        false
    }
    pub fn to_front() {}
    pub async fn open(_: &str) -> Result<(), String> {
        Err("the sign-in window needs Windows or macOS".into())
    }
}

pub use imp::{is_open, open, to_front};

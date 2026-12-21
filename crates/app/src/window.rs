//! The window: frameless on Windows, where the
//! title bar is part of the window and Windows 11 draws the rounded corners,
//! the shadow and (with the dark theme) the dark border of Explorer; on macOS
//! the window's own buttons over a toolbar with no title of its own. It opens
//! on the monitor under the mouse cursor, at the place and size it had on its
//! monitor last time.

use std::sync::Arc;

use slint::ComponentHandle;
use slint::winit_030::winit;
use slint::winit_030::{EventResult, WinitWindowAccessor};

use crate::AppWindow;
use crate::api::Api;
use crate::ctl::ctl;
use garminsync_backend::Place;

/// Picks the winit backend (SLINT_BACKEND chooses the renderer) with the
/// window attributes above. `place`: put the window where it was.
pub fn select_backend(api: &Arc<dyn Api>, place: bool) -> Result<(), slint::PlatformError> {
    let saved = api.window_place();
    let name = std::env::var("SLINT_BACKEND").unwrap_or_else(|_| "winit".into());
    slint::BackendSelector::new()
        .backend_name(name)
        .with_winit_window_attributes_hook(move |a| {
            let a = a.with_theme(Some(winit::window::Theme::Dark));
            // the sign-in window (src/sso.rs) is an ordinary window
            if a.title != "GarminSync" {
                return a;
            }
            #[cfg(windows)]
            let a = {
                use winit::platform::windows::WindowAttributesExtWindows;
                a.with_undecorated_shadow(true)
            };
            #[cfg(target_os = "macos")]
            let a = {
                use winit::platform::macos::WindowAttributesExtMacOS;
                a.with_titlebar_transparent(true).with_fullsize_content_view(true).with_title_hidden(true)
            };
            if !place {
                return a;
            }
            match first_place(saved.unwrap_or(Place::FIRST)) {
                Some((x, y, w, h, max)) => a
                    .with_position(winit::dpi::PhysicalPosition::new(x, y))
                    .with_inner_size(winit::dpi::PhysicalSize::new(w, h))
                    .with_maximized(max),
                None => a,
            }
        })
        .select()
}

/// Where the window opens: on the monitor under the cursor (Windows). None where the monitor is not known before the window
/// exists: the system places it.
#[cfg(windows)]
fn first_place(p: Place) -> Option<(i32, i32, u32, u32, bool)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe {
        let mut c = POINT::default();
        GetCursorPos(&mut c).ok()?;
        let m = MonitorFromPoint(c, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut info).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        let scale = if GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() { dx as f64 / 96.0 } else { 1.0 };
        let r = info.rcMonitor;
        let (x, y, w, h) = p.on_monitor((r.left, r.top), ((r.right - r.left) as u32, (r.bottom - r.top) as u32), scale);
        Some((x, y, w, h, p.maximized))
    }
}

#[cfg(not(windows))]
fn first_place(_: Place) -> Option<(i32, i32, u32, u32, bool)> {
    None
}

/// The title bar, the caption buttons and the edges of the window.
pub fn wire(ui: &AppWindow, api: Arc<dyn Api>) {
    let w = ui.as_weak();
    ui.on_drag(move || {
        if let Some(ui) = w.upgrade() {
            ui.window().with_winit_window(|w| w.drag_window());
        }
    });
    let w = ui.as_weak();
    ui.on_resize(move |d| {
        use winit::window::ResizeDirection as R;
        let dir = [R::North, R::NorthEast, R::East, R::SouthEast, R::South, R::SouthWest, R::West, R::NorthWest][(d.clamp(0, 7)) as usize];
        if let Some(ui) = w.upgrade() {
            ui.window().with_winit_window(|w| w.drag_resize_window(dir));
        }
    });
    let w = ui.as_weak();
    ui.on_minimize(move || {
        if let Some(ui) = w.upgrade() {
            ui.window().set_minimized(true);
        }
    });
    let w = ui.as_weak();
    ui.on_toggle_maximize(move || {
        if let Some(ui) = w.upgrade() {
            let m = ui.window().is_maximized();
            ui.window().set_maximized(!m);
        }
    });
    let a = api.clone();
    ui.on_close_window(move || {
        let _ = a.save_settings();
        let _ = slint::quit_event_loop();
    });
    let a = api.clone();
    ui.window().on_close_requested(move || {
        let _ = a.save_settings();
        slint::CloseRequestResponse::HideWindow
    });
    // Keeps the window's place on its monitor in the settings in memory; it
    // is written to settings.json when the window closes. A minimised window
    // is left out (Windows moves it far off screen), and a maximised one
    // keeps the place it had before so that it restores to that.
    ui.window().on_winit_window_event(move |sw, e| {
        if matches!(e, winit::event::WindowEvent::Moved(_) | winit::event::WindowEvent::Resized(_)) {
            let maximized = sw.is_maximized();
            let c = ctl();
            if c.st.borrow().maximized != maximized {
                c.st.borrow_mut().maximized = maximized;
                c.render();
            }
            let minimized = sw.is_minimized();
            if !minimized {
                let mut p = api.window_place().unwrap_or_default();
                p.maximized = maximized;
                if !maximized {
                    sw.with_winit_window(|w| {
                        if let (Ok(pos), Some(m)) = (w.outer_position(), w.current_monitor()) {
                            let size = w.inner_size();
                            let scale = m.scale_factor();
                            p.dx = (pos.x - m.position().x) as f64 / scale;
                            p.dy = (pos.y - m.position().y) as f64 / scale;
                            p.width = size.width as f64 / scale;
                            p.height = size.height as f64 / scale;
                        }
                    });
                }
                api.set_window_place(p);
            }
        }
        EventResult::Propagate
    });
}

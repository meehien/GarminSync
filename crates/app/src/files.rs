//! The file and folder dialogs of the system (rfd), in front of the window.
//! Linux, where the app is only built for its checks, has none: the pickers
//! return nothing there.

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use slint::ComponentHandle;

    fn dialog(start: Option<String>) -> rfd::AsyncFileDialog {
        let mut d = rfd::AsyncFileDialog::new();
        if let Some(ui) = crate::ctl::ctl().ui.upgrade() {
            d = d.set_parent(&ui.window().window_handle());
        }
        if let Some(s) = start {
            d = d.set_directory(s);
        }
        d
    }

    fn paths(v: Option<Vec<rfd::FileHandle>>) -> Vec<String> {
        v.unwrap_or_default().iter().map(|f| f.path().display().to_string()).collect()
    }

    pub async fn files(filter: &str, exts: &[&str], start: Option<String>) -> Vec<String> {
        paths(dialog(start).add_filter(filter, exts).pick_files().await)
    }

    pub async fn folders() -> Vec<String> {
        paths(dialog(None).pick_folders().await)
    }

    pub async fn folder(start: Option<String>) -> Option<String> {
        dialog(start).pick_folder().await.map(|f| f.path().display().to_string())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub async fn files(_: &str, _: &[&str], _: Option<String>) -> Vec<String> {
        vec![]
    }
    pub async fn folders() -> Vec<String> {
        vec![]
    }
    pub async fn folder(_: Option<String>) -> Option<String> {
        None
    }
}

pub use imp::{files, folder, folders};

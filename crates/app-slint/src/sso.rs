//! Signing in: Garmin's sign-in page needs a web view, which this app does
//! not have, so it opens in GarminSync-SignIn, the program next to this one
//! (crates/sign-in). That program trades the page's ticket for the token
//! and keeps it in GarminSyncData itself; this side reads what it reports
//! on its standard output: PAGE <host><path>, ACCOUNT <json>, ERROR <text>.

use std::io::BufRead;
use std::process::{Command, Stdio};

use crate::ctl::later;
use garminsync_backend::Account;

/// Starts the sign-in window. Its reports arrive on the event loop.
pub fn start() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let name = if cfg!(windows) { "GarminSync-SignIn.exe" } else { "GarminSync-SignIn" };
    let path = exe.with_file_name(name);
    let mut child = Command::new(&path).stdout(Stdio::piped()).stdin(Stdio::null()).spawn().map_err(|e| format!("{}: {e}", path.display()))?;
    let out = child.stdout.take().ok_or("no output of the sign-in window")?;
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(page) = line.strip_prefix("PAGE ") {
                let page = page.to_string();
                later(move |c| {
                    c.on_progress(garminsync_backend::Progress { job: "sign-in".into(), stage: "page".into(), part: page, ..Default::default() })
                });
            } else if let Some(json) = line.strip_prefix("ACCOUNT ") {
                let r = serde_json::from_str::<Account>(json).map_err(|e| e.to_string());
                later(move |c| c.signed_in(r));
            } else if let Some(e) = line.strip_prefix("ERROR ") {
                let e = e.to_string();
                later(move |c| c.signed_in(Err(e)));
            }
        }
        let _ = child.wait();
        later(|c| c.st.borrow_mut().sso = false);
    });
    Ok(())
}

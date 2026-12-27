//! The checks of the window: a view per screen and step that matters, each
//! with the steps to get there and what it must show, against the mock data
//! of build/ui-mock-data.json (src/mock.rs). The app runs
//! one view (GARMINSYNC_SHOT), saves the window as <GARMINSYNC_SHOTS>/<view>.png
//! and reports "<view> ok" or "<view> ERRORS: ...". The steps press the
//! window's buttons through the callbacks the buttons call (Act.button and
//! the others), find rows and buttons in the blocks the window shows, and
//! answer the questions of the dialog.

use std::rc::Rc;
use std::sync::Arc;

use slint::{ComponentHandle, Model};

use crate::ctl::{Ctl, flush};
use crate::mock::Mock;
use crate::{Act, Block, Kind, Row};
use garminsync_backend::Progress;

pub const VIEWS: &[&str] = &[
    "overview", "updates", "install-one", "register", "updates-more", "apps-hidden", "apps", "music", "playlists", "playlist-new",
    "maps", "dialog", "map-info", "activities", "fit-save", "delete-activities", "restore-all", "backup", "settings", "garmin-mode",
    "forget", "progress", "error", "missing-file", "no-watch", "clear-downloads", "error-dismissed",
];

/// What the mock does for a view, set before the window starts.
pub fn prepare(m: &Mock, view: &str) {
    let mut f = m.flags.lock().unwrap();
    f.garmin_mode = (view == "garmin-mode") as usize;
    f.fail = matches!(view, "error" | "error-dismissed");
    f.hang = view == "progress";
    f.no_watch = view == "no-watch";
}

fn blocks(c: &Ctl) -> Vec<Block> {
    c.ui.upgrade().map(|u| u.get_blocks().iter().collect()).unwrap_or_default()
}

fn rows(c: &Ctl) -> Vec<(String, Row)> {
    blocks(c).into_iter().flat_map(|b| b.rows.iter().map(move |r| (b.id.to_string(), r)).collect::<Vec<_>>()).collect()
}

/// The row whose title has `title`, with its block.
fn row(c: &Ctl, title: &str) -> Result<(String, Row), String> {
    rows(c).into_iter().find(|(_, r)| r.title.contains(title)).ok_or(format!("no row \"{title}\""))
}

/// Presses the button with `text` in the row titled `title`.
async fn press_in_row(c: &Rc<Ctl>, title: &str, text: &str) -> Result<(), String> {
    let (block, r) = row(c, title)?;
    let b = r.ends.iter().filter(|e| !e.is_chip).map(|e| e.button).find(|b| b.text.contains(text)).ok_or(format!("no {text} in row {title}"))?;
    if !b.enabled {
        return Err(format!("{text} in row {title} is disabled"));
    }
    c.ui.upgrade().expect("window").global::<Act>().invoke_button(block.into(), r.key, b.id);
    flush().await;
    Ok(())
}

/// Presses the button with `text` of a section heading or a row of buttons.
async fn press(c: &Rc<Ctl>, text: &str) -> Result<(), String> {
    let (block, b) = blocks(c)
        .into_iter()
        .filter(|b| matches!(b.kind, Kind::Sect | Kind::Actions | Kind::Pending))
        .flat_map(|b| b.buttons.iter().map(move |x| (b.id.clone(), x)).collect::<Vec<_>>())
        .find(|(_, x)| x.text.contains(text))
        .ok_or(format!("no button {text}"))?;
    if !b.enabled {
        return Err(format!("{text} is disabled"));
    }
    c.ui.upgrade().expect("window").global::<Act>().invoke_button(block, "".into(), b.id);
    flush().await;
    Ok(())
}

async fn tab(c: &Rc<Ctl>, t: &str) {
    c.open_tab(t);
    c.settled().await;
}

fn want(ok: bool, what: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(what.to_string()) }
}

fn has_row(c: &Ctl, title: &str) -> bool {
    row(c, title).is_ok()
}

/// The open question's text, after it opened.
async fn dialog(c: &Rc<Ctl>) -> String {
    c.dialog_opened().await;
    flush().await;
    c.ui.upgrade().map(|u| u.get_dialog().text.to_string()).unwrap_or_default()
}

async fn answer(c: &Rc<Ctl>, yes: bool) {
    if let Some(u) = c.ui.upgrade() {
        u.invoke_dialog_answer(yes);
    }
    flush().await;
    flush().await;
}

async fn steps(c: &Rc<Ctl>, m: &Arc<Mock>, view: &str) -> Result<(), String> {
    c.settled().await;
    match view {
        "overview" => want(blocks(c).iter().any(|b| b.kind == Kind::Tiles && b.tiles.iter().any(|t| t.tone == 0 && t.id == "updates")), "no Updates tile"),
        "updates" => {
            tab(c, "updates").await;
            want(has_row(c, "System Software Bundle"), "no updates listed")
        }
        "install-one" => {
            // A row's own button installs only that update.
            tab(c, "updates").await;
            press_in_row(c, "System Software Bundle", "Install").await?;
            c.settled().await;
            let keys = m.flags.lock().unwrap().installed.clone().unwrap_or_default();
            want(keys.len() == 1, &format!("installed {}", keys.join(", ")))
        }
        "register" => {
            // A Connect IQ update of an unregistered watch: Install all leaves it out, its own button asks.
            tab(c, "updates").await;
            let all = blocks(c).iter().flat_map(|b| b.buttons.iter().collect::<Vec<_>>()).find(|b| b.primary).map(|b| b.text.to_string()).unwrap_or_default();
            want(all.contains("124.2 MB"), &format!("Install all: {all}"))?;
            press_in_row(c, "Weather Radar", "Register").await?;
            let t = dialog(c).await;
            want(t.contains("not registered"), &format!("dialog: {t}"))
        }
        "updates-more" => {
            tab(c, "updates").await;
            c.ui.upgrade().expect("window").global::<Act>().invoke_toggle("show-more".into(), true);
            flush().await;
            want(has_row(c, "TopoActive Central Europe"), "no TopoActive Central Europe")
        }
        "apps-hidden" => {
            tab(c, "apps").await;
            want(has_row(c, "ECG App"), "no ECG App")?;
            // The Connect IQ Store is not in the app drawer: it is listed apart, under the fold, with Add.
            want(!has_row(c, "Connect IQ Store"), "Connect IQ Store is in the menu list")?;
            c.ui.upgrade().expect("window").global::<Act>().invoke_fold("hidden".into());
            flush().await;
            let (_, r) = row(c, "Connect IQ Store")?;
            want(r.ends.iter().any(|e| !e.is_chip && e.button.text == "Add"), "Connect IQ Store has no Add")
        }
        "apps" => {
            tab(c, "apps").await;
            want(has_row(c, "IntervalTimer"), "no IntervalTimer")
        }
        "music" => {
            tab(c, "music").await;
            want(rows(c).iter().any(|(_, r)| r.sub.contains("Running Mix")), "no Running Mix")
        }
        "playlists" => {
            tab(c, "music").await;
            let (block, r) = row(c, "Long run")?;
            c.ui.upgrade().expect("window").global::<Act>().invoke_open(block.into(), r.key);
            flush().await;
            want(row(c, "Long run")?.1.tracks.row_count() == 3, "the playlist's tracks are not shown")
        }
        "playlist-new" => {
            tab(c, "music").await;
            let (block, r) = row(c, "01 Intro.mp3")?;
            c.ui.upgrade().expect("window").global::<Act>().invoke_open(block.into(), r.key);
            flush().await;
            press(c, "New playlist from").await?;
            let _ = dialog(c).await;
            want(c.ui.upgrade().is_some_and(|u| u.get_dialog().has_input), "no name field")?;
            c.ui.upgrade().unwrap().set_dialog_value("Tempo".into());
            Ok(())
        }
        "maps" => {
            tab(c, "maps").await;
            want(has_row(c, "OSM Wales"), "no OSM Wales")?;
            want(has_row(c, "TopoActive Japan"), "no TopoActive Japan")
        }
        "dialog" => {
            tab(c, "maps").await;
            press_in_row(c, "TopoActive Central Europe", "Remove").await?;
            let t = dialog(c).await;
            want(t.contains("Remove TopoActive Central Europe"), &format!("dialog: {t}"))
        }
        "map-info" => {
            tab(c, "maps").await;
            let (block, r) = row(c, "TopoActive Japan")?;
            c.ui.upgrade().expect("window").global::<Act>().invoke_open(block.into(), r.key);
            c.settled().await;
            want(row(c, "TopoActive Japan")?.1.has_image, "no coverage picture")
        }
        "activities" => {
            tab(c, "activities").await;
            let (_, r) = row(c, "Hiking")?;
            let chips: Vec<String> = r.ends.iter().filter(|e| e.is_chip).map(|e| e.chip.text.to_string()).collect();
            want(chips == ["in Connect", "saved"], &format!("Hiking shows {chips:?}"))
        }
        "fit-save" => {
            // Save copies the watch's courses and workouts into the activity folder.
            tab(c, "activities").await;
            press_in_row(c, "Courses and workouts", "Save").await?;
            c.settled().await;
            flush().await;
            want(c.st.borrow().log.iter().any(|l| l.contains("2 courses and 1 workout saved")), "no note of the saved courses")
        }
        "delete-activities" => {
            // Delete all asks first and says how many are not saved; an older activity shows its year.
            tab(c, "activities").await;
            want(has_row(c, "Hiking"), "no Hiking")?;
            want(has_row(c, "2024"), "no year on the older activity")?;
            press(c, "Delete all").await?;
            let t = dialog(c).await;
            want(t.contains("2 of them are not saved"), &format!("dialog: {t}"))
        }
        "restore-all" => {
            // The two activities only on the computer go to the watch with one button, after the question.
            tab(c, "activities").await;
            press(c, "Restore 2").await?;
            let t = dialog(c).await;
            want(t.contains("Put 2 activities"), &format!("dialog: {t}"))
        }
        "backup" => {
            tab(c, "backup").await;
            want(has_row(c, "System backup"), "no System backup")
        }
        "settings" => {
            c.ui.upgrade().unwrap().invoke_toggle_settings();
            flush().await;
            want(row(c, "Version")?.1.sub == env!("CARGO_PKG_VERSION"), "not the version of the build")?;
            want(has_row(c, "OAuth1 consumer key"), "no keys")
        }
        "clear-downloads" => {
            // Clear deletes the kept downloads and says how much that freed; there is nothing to clear after it.
            c.ui.upgrade().unwrap().invoke_toggle_settings();
            c.settled().await;
            flush().await;
            want(row(c, "Downloads")?.1.sub.contains("3.3 GB"), "no size of the downloads")?;
            press_in_row(c, "Downloads", "Clear").await?;
            c.settled().await;
            flush().await;
            want(m.flags.lock().unwrap().cleared, "not cleared")?;
            want(c.st.borrow().log.iter().any(|l| l.contains("3.3 GB freed")), "no note of the space freed")?;
            want(row(c, "Downloads")?.1.ends.iter().all(|e| !e.button.enabled), "Clear is still enabled")
        }
        "garmin-mode" => want(c.ui.upgrade().is_some_and(|u| u.get_garmin_mode()), "no note of the Garmin USB mode"),
        "forget" => {
            // The x of a watch that is not connected removes it after the question.
            c.ui.upgrade().unwrap().invoke_forget("0000bbbb".into());
            let t = dialog(c).await;
            want(t.contains("fenix 6 Pro Solar"), &format!("dialog: {t}"))?;
            answer(c, true).await;
            c.settled().await;
            let cards: Vec<String> = c.ui.upgrade().unwrap().get_watches().iter().map(|w| w.name.to_string()).collect();
            want(!cards.iter().any(|n| n.contains("fenix 6")), &format!("still listed: {}", cards.join(", ")))
        }
        "progress" => {
            tab(c, "updates").await;
            press(c, "Install all").await?;
            // the maps in the list are asked first
            let _ = dialog(c).await;
            answer(c, true).await;
            want(c.st.borrow().busy.is_some(), "not busy")?;
            // Per file events as the install sends them: each file's bytes
            // start at 0 again. The bar of the whole install may only go up.
            let mut ev = vec![];
            for (part, files) in [("System Software", vec![78000000u64, 726701]), ("Etyp DA69900.sid", vec![1735829]), ("Garmin Ski Map", vec![43700000])] {
                for stage in ["download", "transfer"] {
                    for total in &files {
                        for f in [0.0, 0.5, 1.0] {
                            ev.push(Progress { job: "install".into(), stage: stage.into(), part: part.into(), done: (*total as f64 * f).round() as u64, total: *total, message: String::new() });
                        }
                    }
                }
                ev.push(Progress { job: "install".into(), stage: "installed".into(), part: part.into(), done: 1, total: 1, message: String::new() });
            }
            let n = ev.len() - 10;
            let mut last = -1i64;
            for e in ev.into_iter().take(n) {
                let what = format!("{} {} {}/{}", e.part, e.stage, e.done, e.total);
                m.send(e);
                flush().await;
                let t = c.ui.upgrade().unwrap().get_busy_text().to_string();
                let pct: i64 = t.rsplit(' ').next().and_then(|p| p.strip_suffix('%')).and_then(|p| p.parse().ok()).ok_or(format!("no % in {t}"))?;
                want(pct >= last, &format!("progress went back from {last}% to {pct}% at {what}"))?;
                last = pct;
            }
            want(last >= 40, &format!("progress only reached {last}%"))
        }
        "error" => {
            tab(c, "updates").await;
            press(c, "Install all").await?;
            // The list has maps, so the download is asked first.
            let _ = dialog(c).await;
            answer(c, true).await;
            c.settled().await;
            want(blocks(c).iter().any(|b| b.kind == Kind::Error), "no error box")?;
            // The error is also a line of its own in the output, in red, to copy from.
            want(c.ui.upgrade().unwrap().get_out_lines().iter().any(|l| l.err), "no red line in the output")
        }
        "error-dismissed" => {
            // The x of the error box takes it away, on the tab and in Settings; its line stays in the output.
            tab(c, "updates").await;
            press(c, "Install all").await?;
            let _ = dialog(c).await;
            answer(c, true).await;
            c.settled().await;
            c.ui.upgrade().unwrap().invoke_toggle_settings();
            c.settled().await;
            want(blocks(c).first().is_some_and(|b| b.kind == Kind::Error), "no error box above the settings")?;
            c.ui.upgrade().expect("window").global::<Act>().invoke_button("error".into(), "".into(), "dismiss".into());
            flush().await;
            want(blocks(c).iter().all(|b| b.kind != Kind::Error), "the error box is still in Settings")?;
            c.ui.upgrade().unwrap().invoke_toggle_settings();
            flush().await;
            want(blocks(c).iter().all(|b| b.kind != Kind::Error), "the error box is still on the tab")?;
            want(c.ui.upgrade().unwrap().get_out_lines().iter().any(|l| l.err), "no red line in the output")
        }
        "missing-file" => {
            // A file the maps need and the watch does not have is listed with Put back; nothing goes to the watch
            // unless asked (#61).
            tab(c, "updates").await;
            let installed = m.flags.lock().unwrap().installed.clone();
            want(installed.is_none(), &format!("installed without being asked: {installed:?}"))?;
            let (_, r) = row(c, "Etyp DA69900.sid")?;
            want(r.ends.iter().any(|e| !e.is_chip && e.button.text == "Put back"), "no Put back for the missing file")
        }
        "no-watch" => {
            // the window without a watch: the watches seen before, the empty page and the status bar
            want(blocks(c).iter().any(|b| b.kind == Kind::Welcome), "no empty page")
        }
        v => Err(format!("unknown view {v}")),
    }
}

/// Runs a view's steps and saves the window. Returns whether it passed.
pub async fn run(c: &Rc<Ctl>, m: &Arc<Mock>, view: &str) -> bool {
    let r = steps(c, m, view).await;
    flush().await;
    let dir = std::env::var("GARMINSYNC_SHOTS").unwrap_or(".".into());
    let saved = save(c, &format!("{dir}/{view}.png"));
    let errs: Vec<String> = [r.err(), saved.err()].into_iter().flatten().collect();
    if errs.is_empty() {
        println!("{view} ok");
    } else {
        println!("{view} ERRORS: {}", errs.join(" | "));
    }
    errs.is_empty()
}

fn save(c: &Ctl, path: &str) -> Result<(), String> {
    let ui = c.ui.upgrade().ok_or("no window")?;
    let shot = ui.window().take_snapshot().map_err(|e| format!("snapshot: {e}"))?;
    image::RgbaImage::from_raw(shot.width(), shot.height(), shot.as_bytes().to_vec())
        .ok_or("snapshot size")?
        .save(path)
        .map_err(|e| format!("{path}: {e}"))
}

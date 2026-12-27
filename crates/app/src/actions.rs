//! What the buttons of the window do: the callbacks of ui/app.slint and of
//! Act (ui/blocks.slint), by the ids src/view.rs gives the blocks, rows and
//! buttons.

use std::rc::Rc;

use crate::ctl::{Ctl, spawn};
use crate::{Act, AppWindow};
use slint::ComponentHandle;

pub fn wire(c: &Rc<Ctl>, ui: &AppWindow) {
    let act = ui.global::<Act>();
    let k = c.clone();
    act.on_button(move |block, row, id| button(&k, &block, &row, &id));
    let k = c.clone();
    act.on_open(move |block, row| {
        let (block, row) = (block.to_string(), row.to_string());
        match block.as_str() {
            // a click on a track's line ticks it
            "tracks" => {
                {
                    let mut s = k.st.borrow_mut();
                    if !s.music_sel.remove(&row) {
                        s.music_sel.insert(row);
                    }
                }
                k.render();
            }
            "playlists" => {
                {
                    let mut s = k.st.borrow_mut();
                    s.open_list = if s.open_list.as_ref() == Some(&row) { None } else { Some(row) };
                }
                k.render();
            }
            "maps" => {
                let k = k.clone();
                spawn(async move { k.toggle_map(row).await });
            }
            _ => {}
        }
    });
    let k = c.clone();
    act.on_check(move |block, row, on| match block.as_str() {
        "tracks" => {
            {
                let mut s = k.st.borrow_mut();
                if on {
                    s.music_sel.insert(row.to_string());
                } else {
                    s.music_sel.remove(row.as_str());
                }
            }
            k.render();
        }
        "activity-settings" if row == "auto" => {
            let k = k.clone();
            spawn(async move { k.set_auto_save(on).await });
        }
        _ => {}
    });
    let k = c.clone();
    act.on_edit(move |block, row, text| {
        if block != "keys" {
            return;
        }
        // the keys being edited; the view is not drawn again while typing
        let mut s = k.st.borrow_mut();
        if let Some(keys) = s.keys.as_mut() {
            let v = text.to_string();
            match row.as_str() {
                "consumer_key" => keys.consumer_key = v,
                "consumer_secret" => keys.consumer_secret = v,
                "download_salt" => keys.download_salt = v,
                "client_id" => keys.client_id = v,
                "sso_app_id" => keys.sso_app_id = v,
                "di_client_id" => keys.di_client_id = v,
                "upload_client_id" => keys.upload_client_id = v,
                _ => {}
            }
        }
    });
    let k = c.clone();
    act.on_tile(move |t| k.open_tab(&t));
    let k = c.clone();
    act.on_seg(move |_, o| {
        k.st.borrow_mut().music_section = o.to_string();
        k.render();
    });
    let k = c.clone();
    act.on_fold(move |id| {
        {
            let mut s = k.st.borrow_mut();
            match id.as_str() {
                "activities" => s.show_activities = !s.show_activities,
                "hidden" => s.show_hidden = !s.show_hidden,
                _ => {}
            }
        }
        k.render();
    });
    let k = c.clone();
    act.on_toggle(move |id, on| {
        if id == "show-more" {
            k.st.borrow_mut().show_more = on;
            k.render();
        }
    });
    let k = c.clone();
    act.on_track(move |row, i, how| {
        let k = k.clone();
        let (row, how) = (row.to_string(), how.to_string());
        spawn(async move { k.change_playlist(row, i.max(0) as usize, &how).await });
    });
    let k = c.clone();
    act.on_picture(move |_| {
        {
            let mut s = k.st.borrow_mut();
            s.big_preview = !s.big_preview;
        }
        k.render();
    });

    let k = c.clone();
    ui.on_select_watch(move |id| {
        k.st.borrow_mut().show_settings = false;
        let id = id.to_string();
        if id.is_empty() || k.st.borrow().selected.as_ref() == Some(&id) {
            k.render();
            return;
        }
        let k = k.clone();
        spawn(async move { k.select(Some(id)).await });
    });
    let k = c.clone();
    ui.on_forget(move |serial| {
        let k = k.clone();
        spawn(async move { k.forget_watch(serial.to_string()).await });
    });
    let k = c.clone();
    ui.on_tab_clicked(move |t| k.open_tab(&t));
    let k = c.clone();
    ui.on_toggle_output(move || {
        {
            let mut s = k.st.borrow_mut();
            s.output_open = !s.output_open;
        }
        k.render_status();
    });
    let k = c.clone();
    ui.on_busy_clicked(move || {
        {
            let mut s = k.st.borrow_mut();
            s.output_open = !s.output_open;
        }
        k.render_status();
    });
    let k = c.clone();
    ui.on_toggle_settings(move || {
        {
            let mut s = k.st.borrow_mut();
            s.show_settings = !s.show_settings;
        }
        k.render();
        if k.st.borrow().show_settings {
            let k = k.clone();
            spawn(async move { k.load_downloads().await });
        }
    });
    let k = c.clone();
    ui.on_dialog_answer(move |a| k.close_dialog(a));
}

fn button(c: &Rc<Ctl>, block: &str, row: &str, id: &str) {
    let c = c.clone();
    let (block, row, id) = (block.to_string(), row.to_string(), id.to_string());
    let offer = |c: &Rc<Ctl>, key: &str| c.st.borrow().offers().iter().find(|o| o.key == key).cloned();
    // the uuid and kind of an entry row ("<uuid>|<kind>")
    let entry = |row: &str| {
        let (u, k) = row.rsplit_once('|').unwrap_or((row, "0"));
        (u.to_string(), k.parse::<u64>().unwrap_or(0))
    };
    if let Some(folder) = block.strip_prefix("folder\u{1}") {
        let f = folder.to_string();
        return spawn(async move { c.remove_folder(f).await });
    }
    match (block.as_str(), id.as_str()) {
        (_, "noop") => {}
        // the output keeps the error's line
        ("error", "dismiss") => {
            c.st.borrow_mut().error.clear();
            c.render();
        }
        ("settings", "done") => {
            c.st.borrow_mut().show_settings = false;
            c.render();
        }
        ("settings", "clear-downloads") => spawn(async move { c.clear_downloads().await }),
        (_, "change-backup") => spawn(async move { c.choose_backup_folder().await }),
        ("account", "sign-in") => spawn(async move { c.sign_in().await }),
        ("account", "sign-out") => spawn(async move { c.sign_out().await }),
        ("keys", "keys-show") => {
            {
                let mut s = c.st.borrow_mut();
                s.keys_show = !s.keys_show;
            }
            c.render();
        }
        ("keys", "keys-edit") => {
            let editing = c.st.borrow().keys_edit;
            c.st.borrow_mut().keys_edit = !editing;
            if editing {
                // Cancel: the keys as they are saved
                spawn(async move { c.load_keys().await });
            } else {
                c.render();
            }
        }
        ("keys", "save") => spawn(async move { c.save_keys().await }),
        ("keys", "import") => spawn(async move { c.import_keys(false).await }),
        ("keys", "import-folder") => spawn(async move { c.import_keys(true).await }),
        (_, "check") => spawn(async move { c.check().await }),
        ("updates", "install-all") => {
            let list: Vec<_> = c.st.borrow().install_all().into_iter().cloned().collect();
            spawn(async move { c.install_offers(list).await })
        }
        (_, "install") => {
            if let Some(o) = offer(&c, &row) {
                spawn(async move { c.install_offers(vec![o]).await })
            }
        }
        ("maps", "remove-map") => spawn(async move { c.remove_garmin_map(row).await }),
        ("other-maps", "remove-file") => spawn(async move { c.remove_map(row).await }),
        ("other-maps", "add-map") => spawn(async move { c.add_map().await }),
        ("apps", "add-folder") => spawn(async move { c.add_folder().await }),
        ("found", "install-app") => spawn(async move { c.install_app(row).await }),
        ("prg", "remove-prg") => spawn(async move { c.remove_prg(row).await }),
        ("apps", "cancel-changes") => spawn(async move { c.cancel_changes().await }),
        ("entries", "menu") => {
            let (u, k) = entry(&row);
            spawn(async move { c.toggle_menu(u, k).await })
        }
        ("entries", "entry") => {
            let (u, k) = entry(&row);
            spawn(async move { c.entry_action(u, k).await })
        }
        ("backup", "backup-system") => spawn(async move { c.run_backup(true).await }),
        ("backup", "backup-full") => spawn(async move { c.run_backup(false).await }),
        ("music", "add-files") => spawn(async move { c.add_music(false).await }),
        ("music", "add-folder") => spawn(async move { c.add_music(true).await }),
        ("music", "remove-tracks") => spawn(async move { c.remove_tracks().await }),
        ("playlists", "new-playlist") => spawn(async move { c.new_playlist().await }),
        ("playlists", "add-to-playlist") => spawn(async move { c.add_to_playlist(row).await }),
        ("playlists", "rename-playlist") => spawn(async move { c.rename_playlist(row).await }),
        ("playlists", "delete-playlist") => spawn(async move { c.delete_playlist(row).await }),
        ("activities", "upload-all") => {
            let names = c.st.borrow().not_in_connect().iter().map(|a| a.name.clone()).collect();
            spawn(async move { c.upload_activities(names).await })
        }
        ("activities", "restore-all") => spawn(async move { c.restore_all().await }),
        ("activities", "delete-all") => {
            let names = c.st.borrow().on_watch().iter().map(|a| a.name.clone()).collect();
            spawn(async move { c.delete_activities(names).await })
        }
        ("activities", "save-new") => spawn(async move { c.save_activities(None).await }),
        ("activity-settings", "change-folder") => spawn(async move { c.choose_activity_folder().await }),
        ("activity-settings", "save-fit") => spawn(async move { c.save_fit().await }),
        ("activity-settings", "send-fit") => spawn(async move { c.send_fit().await }),
        ("activities", "upload") => spawn(async move { c.upload_activities(vec![row]).await }),
        ("activities", "save") => spawn(async move { c.save_activities(Some(vec![row])).await }),
        ("activities", "restore") => spawn(async move { c.restore_activities(vec![row]).await }),
        ("activities", "delete") => spawn(async move { c.delete_activities(vec![row]).await }),
        _ => c.note(&format!("no action for {block}/{id}")),
    }
}

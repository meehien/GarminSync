// Stand-in for the Tauri backend so the built UI can be checked in a browser
// (build/ui-shots.js). Data shaped like a real Fenix 9 with two updates.
let cbs = {}, n = 0;
const rows = [
  { part: "006-V4955-00", description: "fenix 9 Pro Solar, 47mm - System Software Bundle", installed: "6.74", offered: "6.80", action: "Update", size: 78726701, target: "Garmin/GUPDATE.GSP", changelog: [] },
  { part: "006-DB658-00", description: "Audio Prompt Bundle Schema 3 extended", installed: "2.12", offered: "2.20", action: "Update", size: 147348855, target: "GARMIN/PROMPTS/prompt_bundle.hvm", changelog: [] },
  { part: "006-DA790-03", description: "DB, ASR Model, English (UK)", installed: "1.22", offered: "1.22", action: "Current", size: 1901676, target: "Garmin/ASR/Updates/en_GB.srd", changelog: [] },
  { part: "006-D8352-00", description: "Exercise to muscle mapping", installed: "3.02", offered: "3.01", action: "Current", size: 82082, target: "Garmin/NewFiles/MusclMap.fit", changelog: [] },
];
window.__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
  transformCallback: (cb) => { const id = ++n; cbs[id] = cb; return id; },
  unregisterCallback: () => {},
  invoke: async (cmd, args) => {
    switch (cmd) {
      case "devices": return { watches: [{ id: "usb#vid_091e&pid_535b#0000aaaa#{x}", name: "fenix 9 Pro - inReach, 47mm", serial: "0000aaaa" }], garmin_mode: window.GARMIN_MODE || 0,
        known: [{ serial: "0000bbbb", name: "fenix 6 Pro Solar", last_seen: 1793000000 }] };
      case "scan_apps": return { on_watch: [], found: [
        { path: "C:\\dev\\face\\bin\\ClassicAnalog-fenix9prosolar47mm.prg", file_name: "ClassicAnalog-fenix9prosolar47mm.prg", name: "ClassicAnalog", kind: "prg", app_type: null, fit: "probable", built_for: "fenix9prosolar47mm", size: 18444, modified: 1795002360 },
        { path: "C:\\dev\\apps\\IntervalTimer.iq", file_name: "IntervalTimer.iq", name: "IntervalTimer", kind: "iq", app_type: "watch-app", fit: "exact", built_for: "this watch, in a package for 41 devices", size: 412000, modified: 1794000000 },
        { path: "C:\\dev\\apps\\OldField-fenix6pro.prg", file_name: "OldField-fenix6pro.prg", name: "OldField", kind: "prg", app_type: null, fit: "other", built_for: "fenix6pro", size: 22000, modified: 1790000000 } ] };
      case "device_info": return { description: "fenix 9 Pro - inReach, Solar, 47mm", part_number: "006-B4955-00", software: "6.74", capacity: 62318149632, free: 27119222784, parts: 168 };
      case "check_updates": return rows;
      case "get_settings": return { backup_folder: "D:\\Backups\\Garmin", app_folders: ["D:\\Tools\\Podman\\data\\home\\claude\\work\\outputs\\tools\\garmin-watchface\\bin", "C:\\dev\\apps"] };
      case "data_dir": return "D:\\Tools\\GarminSync\\GarminSyncData";
      case "set_settings": return null;
      case "plugin:event|listen": return 1;
      default: return null;
    }
  },
};

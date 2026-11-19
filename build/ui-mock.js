// Stand-in for the Tauri backend so the built UI can be checked in a browser
// (build/ui-shots.js). Data shaped like a real Fenix 9 with two updates.
let cbs = {}, n = 0;
const forgotten = [];
const mockDevices = () => ({
  watches: [{ id: "usb#vid_091e&pid_535b#0000aaaa#{x}", name: "fenix 9 Pro - inReach, 47mm", serial: "0000aaaa" }].filter((w) => !forgotten.includes(w.serial)),
  garmin_mode: window.GARMIN_MODE || 0,
  known: [{ serial: "0000bbbb", name: "fenix 6 Pro Solar", last_seen: 1793000000 }].filter((k) => !forgotten.includes(k.serial)),
});
// The handlers of "progress", so that a check can send events (mockEmit).
const progressHandlers = [];
window.mockEmit = (payload) => progressHandlers.forEach((h) => cbs[h]?.({ event: "progress", id: 0, payload }));
const offer = (o) => ({ map: false, installed: null, notes: [], target: "", needed_by: [], missing: false, shares_with: [], removable: !!o.map, key: o.map ? `map:${o.part}` : o.part, ...o });
const updateList = { maps: "universal", registered: false, apps_note: "", auto_repair: [], apps_checked: 6, offers: [
  offer({ part: "006-V4955-00", name: "fenix 9 Pro Solar, 47mm - System Software Bundle", installed: "6.74", offered: "6.80", action: "Update", size: 78726701, target: "Garmin/GUPDATE.GSP" }),
  offer({ part: "006-DA699-00", name: "Etyp DA69900.sid", offered: "2.70", action: "Update", size: 1735829, target: "Garmin/SID/DA69900.sid", needed_by: ["TopoActive Central Europe", "TopoActive Western Europe", "TopoActive Eastern Europe", "TopoActive North Africa"], missing: true }),
  offer({ part: "006-D7672-14", map: true, name: "Garmin Ski Map", installed: "26.20", offered: "2026.30", action: "Update", size: 43700000, target: "Garmin/gmapski.img" }),
  offer({ part: "Connect IQ", key: "app:4fe33ce0-1122-3344-5566-778899aabbcc", name: "Weather Radar", installed: "41", offered: "2.4.0", action: "Update", size: 182000 }),
  offer({ part: "006-F0114-00", map: true, name: "Base maps", installed: "9.10", offered: "9.10", action: "Reinstall", size: 53891072, removable: false }),
  offer({ part: "006-DA681-02", map: true, name: "TopoActive Japan", offered: "2026.10", action: "Available", size: 1457900000, info: { kind: "TopoActive", region: "Japan", product: "Japan Topo Active", parts: [["PreProgrammedNamedMaps", 941408256], ["TopoActiveInstaSearch", 69393089], ["SubRegionDEMMaps", 86751232], ["PreProgrammedRDA", 358645760], ["Etyp", 1735829]], preview_url: "https://download.garmin.com/x/image.png", source: "osm" } }),
  offer({ part: "006-D9486-08", map: true, name: "TopoActive Central Europe", installed: "26.11", offered: "2026.11", action: "Reinstall", size: 5264500000, shares_with: ["TopoActive Eastern Europe", "TopoActive Western Europe"] }),
  offer({ part: "006-D8352-00", name: "Exercise to muscle mapping", installed: "3.02", offered: "3.01", action: "Reinstall", size: 82082 }),
] };
window.__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
  transformCallback: (cb) => { const id = ++n; cbs[id] = cb; return id; },
  unregisterCallback: () => {},
  invoke: async (cmd, args) => {
    switch (cmd) {
      case "devices": return mockDevices();
      case "forget_watch": forgotten.push(args.serial); return mockDevices();
      case "music_list": return { free: 27119222784, tracks: [
        { id: "m1", section: "Music", path: "Running Mix/01 Intro.mp3", size: 6200000 },
        { id: "m2", section: "Music", path: "Running Mix/02 Tempo.mp3", size: 7400000 },
        { id: "m3", section: "Podcasts", path: "Security Now/SN-1050.mp3", size: 58000000 } ],
        playlists: [{ file_name: "Long run.m3u8", tracks: ["Music/Running Mix/02 Tempo.mp3", "Music/Running Mix/01 Intro.mp3", "Music/Old/03 Gone.mp3"] }] };
      case "maps_list": return [[
        { file_name: "D7754120A.img", id: "x1", name: "TopoActive Europe, West 2026.12", size: 3947036672, part_number: "006-D7754-12", version: "26.11", garmin: true, locked: false },
        { file_name: "D6184190A.img", id: "x2", name: "TopoActive Europe, East 2026.11", size: 3402039296, part_number: "006-D6184-19", version: "26.11", garmin: true, locked: false },
        { file_name: "D7672140A.img", id: "x3", name: null, size: 43632640, part_number: "006-D7672-14", version: "26.20", garmin: true, locked: true },
        { file_name: "osm-wales.img", id: "x4", name: "OSM Wales 2026-11", size: 210000000, part_number: null, version: null, garmin: false, locked: false } ], 27119222784];
      case "activities_list": return [
        { name: "2026-11-17-07-12-03.fit", size: 412000, id: "a1", saved: false, on_watch: true, restored: false, summary: { start: 1794899523, created: 1163834723, sport: "Running", elapsed: 3020, timer: 2950, distance: 8420, avg_hr: 148 } },
        { name: "2026-11-15-10-01-44.fit", size: 1210000, id: "a2", saved: true, on_watch: true, restored: false, summary: { start: 1794733304, created: 1163668504, sport: "Hiking", elapsed: 11800, timer: 10900, distance: 14310, avg_hr: 121 } },
        { name: "2026-10-02-09-30-00.fit", size: 980000, id: "", saved: true, on_watch: false, restored: false, summary: { start: 1791019800, created: 1159955000, sport: "Cycling", elapsed: 7200, timer: 6900, distance: 41200, avg_hr: 131 } },
        { name: "2024-07-19-12-55-04.fit", size: 300000, id: "a3", saved: false, on_watch: true, restored: false, summary: { start: 1721390104, created: 1090325304, sport: "Walking", elapsed: 1800, timer: 1750, distance: 2100, avg_hr: 101 } },
        { name: "2026-09-20-17-45-10.fit", size: 640000, id: "", saved: true, on_watch: false, restored: false, summary: { start: 1789926310, created: 1158861510, sport: "Running", elapsed: 2700, timer: 2650, distance: 7300, avg_hr: 152 } } ];
      case "scan_apps": return { prg_files: [], pending_removal: ["be81"], pending_menu: [["c0ffee15600d200a", 2, false]],
        entries: [
          { uuid: "c0ffee15600d20d7", kind: 1, name: "ECG App", in_menu: true, ciq: false, version: 0, size: 0 },
          { uuid: "c0ffee15600d200a", kind: 2, name: "Weather", in_menu: true, ciq: false, version: 0, size: 0 },
          { uuid: "c0ffee15600d200a", kind: 1, name: "Weather", in_menu: true, ciq: false, version: 0, size: 0 },
          { uuid: "7cd38736510a448088010dfe2f5944af", kind: 1, name: "Connect IQ Store", in_menu: false, ciq: true, version: 71, size: 463749 },
          { uuid: "be81", kind: 1, name: "WhatsApp", in_menu: true, ciq: true, version: 49, size: 670485 },
          { uuid: "38b3", kind: 3, name: "Classic Analog", in_menu: false, ciq: true, version: 0, size: 18444 },
          { uuid: "c682", kind: 7, name: "Amazon Music", in_menu: false, ciq: true, version: 55, size: 293429 },
          { uuid: "c0ffee15600d5400", kind: 8, name: "Run", in_menu: true, ciq: false, version: 0, size: 0 },
          { uuid: "c0ffee15600d2161", kind: 1, name: "Messenger Calls", in_menu: false, ciq: false, version: 0, size: 0 } ],
        installed: [
        { uuid: "7cd3", name: "Connect IQ Store", kind: 1, version: 71, file_name: "4FE33CE", size: 463749 },
        { uuid: "be81", name: "WhatsApp", kind: 1, version: 49, file_name: "GBHN1507", size: 670485 },
        { uuid: "c682", name: "Amazon Music", kind: 7, version: 55, file_name: "GBHN1258", size: 293429 } ], found: [
        { path: "C:\\dev\\face\\bin\\ClassicAnalog-fenix9prosolar47mm.prg", file_name: "ClassicAnalog-fenix9prosolar47mm.prg", name: "ClassicAnalog", kind: "prg", app_type: null, fit: "exact", built_for: "fenix® 9 Pro - Solar 47 mm", size: 18610, modified: 1795002360, uuid: "38b3", md5: "bb", build_size: 18610 },
        { path: "C:\\dev\\apps\\IntervalTimer.iq", file_name: "IntervalTimer.iq", name: "IntervalTimer", kind: "iq", app_type: "watch-app", fit: "exact", built_for: "fenix® 9 Pro - Solar 47 mm, in a package for 41 devices", size: 412000, modified: 1794000000 },
        { path: "C:\\dev\\apps\\OldField-fenix6pro.prg", file_name: "OldField-fenix6pro.prg", name: "OldField", kind: "prg", app_type: null, fit: "unknown", built_for: "fenix6pro", size: 22000, modified: 1790000000 } ] };
      case "device_info": return { description: "fenix 9 Pro - inReach, Solar, 47mm", part_number: "006-B4955-00", software: "6.74", capacity: 62318149632, free: 27119222784, parts: 168 };
      case "check_updates": return updateList;
      case "get_settings": return { backup_folder: "D:\\Backups\\Garmin", activity_folder: "D:\\Sport\\Activities", app_folders: ["D:\\Tools\\Podman\\data\\home\\claude\\work\\outputs\\tools\\garmin-watchface\\bin", "C:\\dev\\apps"] };
      case "map_preview": return "data:image/svg+xml;base64," + btoa('<svg xmlns="http://www.w3.org/2000/svg" width="300" height="300"><rect width="300" height="300" fill="#ddd"/><path d="M200 40 L240 120 L180 200 L120 260 L150 180 Z" fill="#60b8db"/></svg>');
      case "activities_connect": return Object.fromEntries((args.created || []).map((c, i) => [String(c), i === 0 ? null : 1000 + i]));
      case "account": return { user: "M", at: 1795000000 };
      case "get_keys": return { client_id: "EXPRESS", sso_app_id: "GARMIN_EXPRESS", di_client_id: "EXPRESS_PC", upload_client_id: "express-windows", consumer_key: "00000000-0000-0000-0000-000000000000", consumer_secret: "mock-secret-value-for-screenshots", download_salt: "mocksalt", source: "Garmin Express 7.29.1.0" };
      case "data_dir": return "D:\\Tools\\GarminSync\\GarminSyncData";
      case "set_settings": return null;
      case "fit_save": return [2, 1];
      case "activities_delete": return args.names.length;
      case "install": window.mockInstalled = args.keys; if (window.MOCK_FAIL) throw "create folder MEDIA: Unspecified error (0x80004005)"; return window.MOCK_PROGRESS ? new Promise(() => {}) : null;
      case "plugin:event|listen": if (args.event === "progress") progressHandlers.push(args.handler); return 1;
      default: return null;
    }
  },
};

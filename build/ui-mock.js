// Stand-in for the Tauri backend so the built UI can be checked in a browser
// (build/ui-shots.js). The answers are in build/ui-mock-data.json (shaped like
// a real fenix 9 with two updates), which ui-shots.js puts in MOCK_DATA; the
// Slint app's checks use the same file (crates/app-slint/src/mock.rs).
const data = window.MOCK_DATA;
let cbs = {}, n = 0;
const forgotten = [];
const mockDevices = () => ({
  watches: data.devices.watches.filter((w) => !forgotten.includes(w.serial)),
  garmin_mode: window.GARMIN_MODE || 0,
  known: data.devices.known.filter((k) => !forgotten.includes(k.serial)),
});
// The handlers of "progress", so that a check can send events (mockEmit).
const progressHandlers = [];
window.mockEmit = (payload) => progressHandlers.forEach((h) => cbs[h]?.({ event: "progress", id: 0, payload }));
window.__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
  transformCallback: (cb) => { const id = ++n; cbs[id] = cb; return id; },
  unregisterCallback: () => {},
  invoke: async (cmd, args) => {
    switch (cmd) {
      case "devices": return mockDevices();
      case "forget_watch": forgotten.push(args.serial); return mockDevices();
      case "device_info": case "check_updates": case "music_list": case "maps_list": case "activities_list": case "scan_apps":
      case "get_settings": case "account": case "get_keys": case "data_dir": case "map_preview": case "fit_save":
        return structuredClone(data[cmd]);
      case "activities_connect": return Object.fromEntries((args.created || []).map((c, i) => [String(c), i === 0 ? null : 1000 + i]));
      case "set_settings": return null;
      case "activities_delete": return args.names.length;
      case "install": window.mockInstalled = args.keys; if (window.MOCK_FAIL) throw "create folder MEDIA: Unspecified error (0x80004005)"; return window.MOCK_PROGRESS ? new Promise(() => {}) : null;
      case "plugin:event|listen": if (args.event === "progress") progressHandlers.push(args.handler); return 1;
      default: return null;
    }
  },
};

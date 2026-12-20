<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { open } from "@tauri-apps/plugin-dialog";
  import Icon from "./Icon.svelte";

  const win = getCurrentWindow();
  // On macOS the window keeps its own title bar buttons (traffic lights) over
  // the page's title bar, so the page leaves room for them and has no caption
  // buttons of its own.
  const mac = /Macintosh/.test(navigator.userAgent);
  // what the texts call this computer
  const host = mac ? "Mac" : "PC";

  let devices = $state({ watches: [], garmin_mode: 0, known: [] });
  let selected = $state(null);
  let info = $state(null);
  let tab = $state("overview");
  let upd = $state(null);
  let checking = $state(false);
  let apps = $state(null);
  let scanning = $state(false);
  let busy = $state(null);
  let log = $state([]);
  let outputOpen = $state(false);
  let error = $state("");
  let settings = $state({ app_folders: [] });
  let dataDir = $state("");
  let showMore = $state(false);
  let maximized = $state(false);
  let music = $state(null);
  let musicSection = $state("Music");
  let musicSel = $state({});
  let maps = $state(null);
  let mapsFree = $state(null);
  let activities = $state(null);
  let showHidden = $state(false);
  let showActivities = $state(false);
  let showSettings = $state(false);
  let keys = $state(null);
  let account = $state(null);
  let keysEdit = $state(false);
  let keysShow = $state(false);

  const tabs = [
    ["overview", "Overview", "overview"],
    ["updates", "Updates", "update"],
    ["apps", "Apps", "apps"],
    ["music", "Music", "music"],
    ["maps", "Maps", "map"],
    ["activities", "Activities", "activity"],
    ["backup", "Backup", "backup"],
  ];

  const fmtSize = (b) =>
    b == null ? "" : b >= 1e9 ? (b / 1e9).toFixed(1) + " GB" : b >= 1e6 ? (b / 1e6).toFixed(1) + " MB" : Math.max(1, Math.round(b / 1e3)) + " kB";
  // The year only when it is not this one.
  const fmtDay = (s) => {
    const d = new Date(s * 1000);
    return d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: d.getFullYear() === new Date().getFullYear() ? undefined : "numeric" });
  };
  const fmtTime = (s) => new Date(s * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const fmtDur = (s) => (s == null ? "" : s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor((s % 3600) / 60)).padStart(2, "0")} h` : `${Math.round(s / 60)} min`);
  const fmtKm = (m) => (m == null || m === 0 ? "" : (m / 1000).toFixed(m >= 10000 ? 1 : 2) + " km");

  let current = $derived(devices.watches.find((w) => w.id === selected));
  // What was installed or removed in this connection: the watch takes it in
  // (and updates GarminDevice.xml) only once it is disconnected, so until then
  // a check still reports the old state. Keyed "<device id>|<offer key>".
  let pending = $state({});
  // The map whose details are open, and the coverage images loaded so far.
  let openMap = $state(null);
  let previews = $state({});
  let bigPreview = $state(false);
  const pend = (o) => pending[`${selected}|${o.key}`];
  let updatesOnly = $derived(upd ? upd.offers.filter((o) => o.action === "Update" && !pend(o)) : []);
  let garminMaps = $derived(upd ? upd.offers.filter((o) => o.map && (o.action === "Update" || o.action === "Reinstall")) : []);
  let newMaps = $derived(upd ? upd.offers.filter((o) => o.action === "Available") : []);
  let reinstalls = $derived(upd ? upd.offers.filter((o) => o.action === "Reinstall").sort((a, b) => b.map - a.map) : []);
  // Connect IQ updates come through Garmin Connect, which needs the watch
  // registered; Install all leaves them out while it is not, and their own
  // button asks to register first. Nothing else needs a registration.
  const needsReg = (o) => o.key.startsWith("app:") && upd?.registered === false;
  let installAll = $derived(updatesOnly.filter((o) => !needsReg(o)));
  let downloadSize = $derived(installAll.reduce((a, o) => a + o.size, 0));
  let fitting = $derived(apps ? apps.found.filter((f) => f.fit === "exact") : []);
  let shownApps = $derived(apps ? apps.found : []);
  let tracks = $derived(music ? music.tracks : []);
  let musicSize = $derived(music ? music.tracks.reduce((a, t) => a + t.size, 0) : 0);
  let selectedTracks = $derived(music ? music.tracks.filter((t) => musicSel[t.id]) : []);
  // Playlists name tracks by their path from the storage root.
  const trackPath = (t) => `${t.section}/${t.path}`;
  let onWatchPaths = $derived(new Set(music ? music.tracks.map((t) => trackPath(t).toLowerCase()) : []));
  let openList = $state(null);
  const listName = (p) => p.file_name.replace(/\.m3u8?$/i, "");
  let unsaved = $derived(activities ? activities.filter((a) => a.on_watch && !a.saved) : []);
  let onWatch = $derived(activities ? activities.filter((a) => a.on_watch) : []);
  // Garmin Connect's answer per activity name: its activity id, null when
  // Connect does not have it, absent when not asked (not signed in).
  let inConnect = $state({});
  let notInConnect = $derived(onWatch.filter((a) => inConnect[a.name] === null));
  // The watch's own list (OUT.BIN): what is in its menus, as Garmin Express shows it.
  const CIQ_STORE = "7cd38736510a448088010dfe2f5944af";
  const kindLabel = (e) =>
    e.kind === 7 ? "music provider" : e.kind === 3 ? "watch face" : e.kind === 8 ? "activity" : (e.ciq ? "" : "built-in ") + (e.kind === 2 ? "glance" : "app");
  const pendingMenu = (e) => apps?.pending_menu.find((p) => p[0] === e.uuid && p[1] === e.kind);
  const shownInMenu = (e) => (pendingMenu(e) ? pendingMenu(e)[2] : e.in_menu);
  let entries = $derived(apps?.entries ?? []);
  // Apps, glances and activities are in the lists only when they are in the
  // watch's menus (the app drawer, the glance loop); the rest, Connect IQ
  // apps included, are listed apart. Watch faces and music providers are no
  // menu entries, so they are always listed.
  const menuKind = (e) => e.kind === 1 || e.kind === 2 || e.kind === 8;
  let menuApps = $derived(entries.filter((e) => e.kind !== 8 && (!menuKind(e) || e.in_menu)));
  // The watch lists an app and its glance as two entries and orders them in
  // two menus, so the list shows each kind in a group of its own.
  const menuGroups = [
    [1, "Apps"],
    [2, "Glances"],
    [7, "Music providers"],
  ];
  let menuActivities = $derived(entries.filter((e) => e.kind === 8 && e.in_menu));
  let notInMenu = $derived(entries.filter((e) => menuKind(e) && !e.in_menu));
  // An app found in a folder: installed if the watch lists its UUID, an
  // update if its build differs from the installed one (by the MD5 recorded
  // when GarminSync installed it, else by the size the watch lists), and
  // waiting if a .prg with its name sits in GARMIN/Apps.
  const installedState = (f) => {
    if (apps?.prg_files.some((p) => p.name.toLowerCase() === (f.name + ".prg").toLowerCase())) return "waiting";
    const e = f.uuid && apps?.entries.find((e) => e.ciq && e.uuid === f.uuid && !apps.pending_removal.includes(e.uuid));
    if (!e) return null;
    const rec = settings.installed_builds?.[f.uuid];
    if (rec && f.md5) return rec.md5 === f.md5 ? "installed" : "update";
    if (f.build_size != null && e.size && e.size !== f.build_size) return "update";
    return "installed";
  };
  // The badges count the apps whose build in a folder differs from the watch's.
  let appUpdates = $derived(apps ? apps.found.filter((f) => installedState(f) === "update") : []);
  let pendingCount = $derived(apps ? apps.pending_removal.length + apps.pending_menu.length : 0);

  function note(text) {
    const t = new Date().toLocaleTimeString(undefined, { hour12: false });
    log = [...log.slice(-199), `${t} ${text}`];
  }

  // Reads that failed because the watch was still updating its files after
  // connecting (WPD gives only E_FAIL then). They run again when the user
  // asks or opens their tab, not on a timer.
  let busyReads = $state([]);

  // GarminSync's own question box, in the app's style (Windows' message box
  // looks foreign next to it). Resolves true for the main button.
  let dialog = $state(null);
  // With `input` (its starting text) it asks for a text and resolves to
  // it, or to null when cancelled.
  function askUser(text, { title = "GarminSync", ok = "OK", cancel = "Cancel", danger = false, input } = {}) {
    return new Promise((resolve) => (dialog = { title, text, ok, cancel, danger, input, value: input ?? "", resolve }));
  }
  function closeDialog(answer) {
    const d = dialog;
    dialog = null;
    if (d?.input === undefined) d?.resolve(answer);
    else d.resolve(answer && d.value.trim() ? d.value.trim() : null);
  }
  const loaders = { "load music": () => loadMusic(), "load maps": () => loadMaps(), "load activities": () => loadActivities(), "scan apps": () => scanApps(), "update check": () => check() };
  const tabReads = { music: ["load music"], maps: ["load maps", "update check"], activities: ["load activities"], apps: ["scan apps"], updates: ["update check"] };

  /// A failed read: a busy watch is noted for a later read, anything else is
  /// an error.
  function failRead(e, what) {
    if (String(e).includes("0x80004005")) {
      if (!busyReads.includes(what)) busyReads = [...busyReads, what];
      note(`${what}: the watch did not answer (it updates its files after connecting)`);
    } else fail(e, what);
  }

  function readAgain(list = busyReads) {
    busyReads = busyReads.filter((w) => !list.includes(w));
    for (const w of list) loaders[w]?.();
  }

  /// Shows an error with the action it came from, e.g. "maps: ...".
  function fail(e, what) {
    error = what ? `${what}: ${e}` : String(e);
    note("error: " + error);
  }

  function setDevices(d) {
    const before = devices.watches.map((w) => w.id).join();
    devices = d;
    if (d.watches.map((w) => w.id).join() !== before) note(`${d.watches.length} watch(es) connected`);
    pending = Object.fromEntries(Object.entries(pending).filter(([k]) => d.watches.some((w) => k.startsWith(w.id + "|"))));
    if (!d.watches.find((w) => w.id === selected)) select(d.watches[0]?.id ?? null);
  }

  // Takes a watch off the list; a connected one comes back when it is plugged
  // in again.
  async function forgetWatch(serial, name, connected) {
    const text = connected
      ? `Remove ${name} from the list? It stays off the list until you unplug it and plug it in again. Nothing on the watch changes.`
      : `Remove ${name} from the list? It comes back when you connect it again. Nothing on the watch changes.`;
    if (!(await askUser(text, { title: "Remove watch", ok: "Remove", danger: true }))) return;
    try {
      setDevices(await invoke("forget_watch", { serial }));
      note(`removed ${name} from the list`);
    } catch (e) {
      fail(e, "remove watch");
    }
  }

  async function refresh() {
    try {
      setDevices(await invoke("devices"));
    } catch (e) {
      fail(e, "refresh");
    }
  }

  async function select(id) {
    selected = id;
    busyReads = [];
    info = null;
    upd = null;
    apps = null;
    music = null;
    maps = null;
    activities = null;
    musicSel = {};
    error = "";
    if (!id) return;
    try {
      info = await invoke("device_info", { id });
      note(`${info.description}: software ${info.software}`);
    } catch (e) {
      fail(e, "device");
      return;
    }
    // As Express does, check for updates and look at the app folders as soon as a watch is there.
    // The reads queue up in the backend (one MTP session at a time).
    check();
    scanApps();
    loadMusic();
    loadMaps();
    loadActivities().then(() => {
      if (settings.auto_save_activities && settings.activity_folder && unsaved.length) saveActivities();
    });
  }

  async function loadMusic() {
    try {
      music = await invoke("music_list", { id: selected });
    } catch (e) {
      failRead(e, "load music");
    }
  }

  async function addMusic(folder) {
    const exts = ["mp3", "m4a", "m4b", "aac", "wav"];
    const picked = await open(folder ? { directory: true, multiple: true } : { multiple: true, filters: [{ name: "Audio", extensions: exts }] });
    const paths = picked ? (Array.isArray(picked) ? picked : [picked]) : [];
    if (!paths.length) return;
    await job("music", () => invoke("music_add", { id: selected, paths, section: musicSection }));
    loadMusic();
  }

  async function removeTracks() {
    const ids = selectedTracks.map((t) => t.id);
    if (!ids.length || !(await askUser(`Remove ${ids.length} file(s) from the watch?`, { title: "Remove music", ok: "Remove", danger: true }))) return;
    try {
      await invoke("delete_files", { id: selected, ids });
      note(`removed ${ids.length} music file(s)`);
    } catch (e) {
      fail(e, "remove tracks");
    }
    musicSel = {};
    loadMusic();
  }

  async function loadMaps() {
    try {
      [maps, mapsFree] = await invoke("maps_list", { id: selected });
    } catch (e) {
      failRead(e, "load maps");
    }
  }

  async function addMap() {
    const picked = await open({ multiple: true, filters: [{ name: "Garmin maps", extensions: ["img"] }] });
    const paths = picked ? (Array.isArray(picked) ? picked : [picked]) : [];
    if (!paths.length) return;
    await job("maps", () => invoke("map_add", { id: selected, paths }));
    loadMaps();
  }

  async function toggleMap(o) {
    openMap = openMap === o.key ? null : o.key;
    if (openMap && o.info?.preview_url && !previews[o.key]) {
      try {
        previews[o.key] = await invoke("map_preview", { url: o.info.preview_url });
      } catch (e) {
        previews[o.key] = "";
        note("map preview: " + e);
      }
    }
  }

  // Names for the kinds of files a map is made of; kinds not listed keep
  // Garmin's name.
  const partNames = {
    PreProgrammedNamedMaps: "map",
    SubRegionDEMMaps: "elevation",
    TopoActiveInstaSearch: "search index",
    Etyp: "element types",
    BaseMaps: "base map",
  };
  const sources = { osm: "OpenStreetMap", software_map_download: "Garmin" };
  function mapHint(o) {
    if (/ski/i.test(o.name)) return "Ski runs and lifts, used by the ski activities.";
    if (o.info?.kind === "Golf") return "Golf course maps for the golf activity.";
    if (o.info?.kind === "Base maps") return "The world map the watch always shows under the others. Garmin does not let it be removed.";
    if (o.info?.kind === "TopoActive") return "Topographic map with roads, trails and elevation for navigation and routing in this region. The watch only needs the regions you go to, so install one before a trip and remove it after if space is short.";
    return "";
  }

  async function removeGarminMap(o) {
    const shared = o.shares_with.length
      ? ` It shares files with ${o.shares_with.join(", ")}: those stay, and if the watch deletes them anyway when it is disconnected, GarminSync puts them back the next time it is connected.`
      : "";
    if (!(await askUser(`Remove ${o.name} (${fmtSize(o.size)}) from the watch?${shared} The map can be installed again from this tab at any time.`, { title: "Remove map", ok: "Remove", danger: true }))) return;
    error = "";
    outputOpen = true;
    busy = { job: "maps", stage: "start", part: o.name, done: 0, total: 0, message: "" };
    try {
      await invoke("remove_map", { id: selected, key: o.key });
      pending[`${selected}|${o.key}`] = "removed";
      note("removed map " + o.name);
    } catch (e) {
      fail(e, "remove map");
    }
    busy = null;
    loadMaps();
  }

  async function removeMap(m) {
    if (!(await askUser(`Remove ${m.name ?? m.file_name} from the watch?`, { title: "Remove map file", ok: "Remove", danger: true }))) return;
    try {
      await invoke("map_delete", { id: selected, fileName: m.file_name });
      note("removed map " + m.file_name);
    } catch (e) {
      fail(e, "remove map");
    }
    loadMaps();
  }

  async function loadActivities() {
    try {
      activities = await invoke("activities_list", { id: selected });
    } catch (e) {
      failRead(e, "load activities");
      return;
    }
    loadConnectState();
  }

  async function loadConnectState() {
    if (!account || !activities) return;
    const list = onWatch.filter((a) => a.summary?.created != null);
    if (!list.length) return;
    try {
      const m = await invoke("activities_connect", { id: selected, created: list.map((a) => a.summary.created) });
      inConnect = Object.fromEntries(list.map((a) => [a.name, m[String(a.summary.created)] ?? null]));
    } catch (e) {
      fail(e, "Connect activities");
    }
  }

  async function uploadActivities(names) {
    await job("upload", async () => {
      const r = await invoke("activities_upload", { id: selected, names });
      for (const [n, what] of r) note(`${n}: ${what}`);
    });
    loadConnectState();
  }

  // Every activity in the folder this watch does not have, e.g. to bring the
  // activities of another watch over.
  let restorable = $derived(activities ? activities.filter((a) => !a.on_watch && !a.restored) : []);
  async function restoreAll() {
    const n = restorable.length;
    const name = devices.watches.find((w) => w.id === selected)?.name ?? "the watch";
    if (!(await askUser(`Put ${n} activit${n === 1 ? "y" : "ies"} from the activity folder on ${name}? These are the ones it does not have; it takes them in when you disconnect it.`, { title: "Restore activities", ok: "Restore" }))) return;
    await restoreActivities(restorable.map((a) => a.name));
  }

  // Deletes activities from the watch, after saying how many of them the
  // activity folder does not have.
  async function deleteActivities(list) {
    const n = list.length;
    const unsavedN = list.filter((a) => !a.saved).length;
    const what = n === 1 ? "this activity" : `${n} activities`;
    const warn = unsavedN ? ` ${unsavedN === n ? (n === 1 ? "It is" : "They are") : `${unsavedN} of them are`} not saved to the ${host}, so ${unsavedN === 1 ? "it is" : "they are"} gone for good unless Garmin Connect has ${unsavedN === 1 ? "it" : "them"}.` : " The activity folder keeps the saved copies.";
    if (!(await askUser(`Delete ${what} from the watch?${warn}`, { title: "Delete activities", ok: "Delete", danger: true }))) return;
    await job("delete", async () => {
      const d = await invoke("activities_delete", { id: selected, names: list.map((a) => a.name) });
      note(`${d} activit${d === 1 ? "y" : "ies"} deleted from the watch`);
    });
    loadActivities();
    // The free space on the watch's card.
    try {
      info = await invoke("device_info", { id: selected });
    } catch {}
  }

  async function restoreActivities(names) {
    await job("restore", () => invoke("activities_restore", { id: selected, names }));
    note(`${names.length} activit${names.length === 1 ? "y" : "ies"} put in GARMIN/NewFiles: the watch takes ${names.length === 1 ? "it" : "them"} in when it is disconnected`);
    loadActivities();
  }

  async function chooseActivityFolder() {
    const f = await open({ directory: true, defaultPath: settings.activity_folder ?? undefined });
    if (!f) return;
    await invoke("set_activity_folder", { folder: f, autoSave: !!settings.auto_save_activities });
    settings = { ...settings, activity_folder: f };
    loadActivities();
  }

  async function setAutoSave(v) {
    await invoke("set_activity_folder", { folder: settings.activity_folder ?? null, autoSave: v });
    settings = { ...settings, auto_save_activities: v };
  }

  async function saveActivities(names) {
    if (!settings.activity_folder) await chooseActivityFolder();
    if (!settings.activity_folder) return;
    await job("activities", () => invoke("activities_save", { id: selected, names: names ?? null }));
    loadActivities();
  }

  async function savePlaylist(name, tracks, old) {
    await job("playlist", async () => {
      const file = await invoke("playlist_save", { id: selected, name, tracks, old: old ?? null });
      note(`playlist ${file}: ${tracks.length} track${tracks.length === 1 ? "" : "s"}`);
    });
    loadMusic();
  }

  async function newPlaylist() {
    const name = await askUser(`A playlist of the ${selectedTracks.length} selected track${selectedTracks.length === 1 ? "" : "s"}. Name:`, { title: "New playlist", ok: "Create", input: "" });
    if (name) await savePlaylist(name, selectedTracks.map(trackPath), null);
  }

  async function addToPlaylist(p) {
    const add = selectedTracks.map(trackPath).filter((x) => !p.tracks.some((t) => t.toLowerCase() === x.toLowerCase()));
    await savePlaylist(listName(p), [...p.tracks, ...add], p.file_name);
  }

  async function changePlaylist(p, i, how) {
    const t = [...p.tracks];
    if (how === "remove") t.splice(i, 1);
    else if (i > 0) [t[i - 1], t[i]] = [t[i], t[i - 1]];
    await savePlaylist(listName(p), t, p.file_name);
  }

  async function renamePlaylist(p) {
    const name = await askUser("New name:", { title: "Rename playlist", ok: "Rename", input: listName(p) });
    if (name && name !== listName(p)) await savePlaylist(name, p.tracks, p.file_name);
  }

  async function deletePlaylist(p) {
    if (!(await askUser(`Delete the playlist ${listName(p)}? Its tracks stay on the watch.`, { title: "Delete playlist", ok: "Delete", danger: true }))) return;
    await job("playlist", () => invoke("playlist_delete", { id: selected, fileName: p.file_name }));
    loadMusic();
  }

  // The courses and workouts of the watch go into the activity folder, from
  // where Send can put them on another watch.
  async function saveFit() {
    if (!settings.activity_folder) await chooseActivityFolder();
    if (!settings.activity_folder) return;
    await job("fit", async () => {
      const [c, w] = await invoke("fit_save", { id: selected });
      note(c + w ? `${c} course${c === 1 ? "" : "s"} and ${w} workout${w === 1 ? "" : "s"} saved to ${settings.activity_folder}` : "the folder has the watch's courses and workouts already");
    });
  }

  async function sendFit() {
    const picked = await open({ multiple: true, defaultPath: settings.activity_folder ?? undefined, filters: [{ name: "Courses and workouts", extensions: ["fit"] }] });
    const paths = picked ? (Array.isArray(picked) ? picked : [picked]) : [];
    if (!paths.length) return;
    await job("send", () => invoke("send_fit", { id: selected, paths }));
  }

  async function removeApp(a) {
    if (!(await askUser(`Remove ${a.name} from the watch? Its file is deleted now and the watch drops the app, with its data, when you disconnect it. To have it back, install it again.`, { title: "Remove app", ok: "Remove", danger: true }))) return;
    try {
      await invoke("remove_apps", { id: selected, uuids: [a.uuid] });
      note(`${a.name} will be removed when the watch is disconnected`);
    } catch (e) {
      fail(e, "remove app");
    }
    scanApps();
  }

  async function changeApps(changes, what) {
    try {
      await invoke("change_apps", { id: selected, changes });
      note(`${what}: applied when the watch is disconnected`);
    } catch (e) {
      fail(e, "change apps");
    }
    scanApps();
  }

  // Removing an app, a watch face or a music provider removes the app; a
  // glance (also that of a Connect IQ app) is only taken out of the glance
  // loop and can be shown again, the app stays.
  const removesApp = (e) => e.ciq && e.kind !== 2;
  const toggleMenu = (e) =>
    changeApps([{ op: "menu", uuid: e.uuid, kind: e.kind, in_menu: !shownInMenu(e) }], `${shownInMenu(e) ? "take out of the menu" : "add to the menu"}: ${e.name}`);
  async function entryAction(e) {
    if (removesApp(e)) {
      if (!(await askUser(`Remove ${e.name} from the watch? Its file is deleted now and the watch drops the app, with its data, when you disconnect it. To have it back, install it again.`, { title: "Remove app", ok: "Remove", danger: true }))) return;
      changeApps([{ op: "uninstall", uuid: e.uuid }], `remove ${e.name}`);
    } else {
      toggleMenu(e);
    }
  }

  async function cancelChanges() {
    try {
      await invoke("cancel_app_changes", { id: selected });
      note("pending app changes cancelled");
    } catch (e) {
      fail(e, "cancel changes");
    }
    scanApps();
  }

  async function removePrg(f) {
    if (!(await askUser(`Delete ${f.name} from GARMIN/Apps?`, { title: "Delete file", ok: "Delete", danger: true }))) return;
    try {
      await invoke("delete_files", { id: selected, ids: [f.id] });
      note("deleted " + f.path);
    } catch (e) {
      fail(e, "remove prg");
    }
    scanApps();
  }

  async function loadKeys() {
    keys = await invoke("get_keys");
  }

  async function importKeys(pick) {
    error = "";
    let dir = null;
    if (pick) {
      dir = await open({ directory: true, title: "Garmin Express folder" });
      if (!dir) return;
    }
    try {
      keys = await invoke("import_keys", { dir });
      note(`keys imported from ${keys.source}`);
    } catch (e) {
      fail(e, "import keys");
    }
  }

  async function signIn() {
    try {
      await invoke("sign_in");
      outputOpen = true;
      note("sign-in window opened");
    } catch (e) {
      fail(e, "sign-in");
    }
  }

  async function signOut() {
    try {
      await invoke("sign_out");
      account = null;
      note("signed out of Garmin");
    } catch (e) {
      fail(e, "sign-out");
    }
  }

  async function saveKeys() {
    try {
      await invoke("set_keys", { keys });
      keysEdit = false;
      note("keys saved");
    } catch (e) {
      fail(e, "save keys");
    }
  }

  const mask = (v) => (!v ? "not set" : keysShow ? v : v.length <= 6 ? "•".repeat(v.length) : `${v.slice(0, 3)}…${v.slice(-2)}`);

  /// Runs a long job with the output panel open and the busy state set.
  async function job(name, run) {
    error = "";
    outputOpen = true;
    busy = { job: name, stage: "start", part: "", done: 0, total: 0, message: "" };
    try {
      await run();
    } catch (e) {
      fail(e, name);
    }
    busy = null;
  }

  async function check() {
    if (!selected) return;
    checking = true;
    try {
      upd = await invoke("check_updates", { id: selected });
      note(`${upd.offers.filter((o) => o.action === "Update").length} updates, ${upd.offers.length} items checked`);
      // Files the installed maps need that the watch deleted (it does so for
      // the files of a removed map, shared ones included) go back by
      // themselves, once each; the install checks again afterwards.
      const repair = upd.offers.filter((o) => upd.auto_repair.includes(o.key));
      if (repair.length && !busy) {
        note(`putting back what the maps need: ${repair.map((o) => o.name).join(", ")}`);
        checking = false;
        await installOffers(repair);
        return;
      }
    } catch (e) {
      // A failed check says nothing about the watch: an earlier result must
      // not stay up as if it were this one's.
      upd = null;
      failRead(e, "update check");
    }
    checking = false;
  }

  /// Installs offers. Maps are large and change what is on the watch, so
  /// they are confirmed first.
  // The progress of a whole install: the events come per file (its download,
  // then its copy to the watch), so each phase adds up the files it has
  // finished. A file starts when the bytes done go back or the size changes.
  // Every item counts twice (downloaded and copied), store apps once as only
  // their copy reports progress.
  let run = $state(null);
  function startRun(list) {
    run = { total: list.reduce((a, o) => a + o.size * (o.key.startsWith("app:") ? 1 : 2), 0), count: list.length, finished: 0, done: 0, base: {}, last: {} };
  }
  function countRun(p) {
    if (!run || p.job !== "install") return;
    if (p.stage === "installed") run.finished += 1;
    if (p.stage !== "download" && p.stage !== "transfer") return;
    const l = run.last[p.stage];
    if (l && (p.done < l.done || p.total !== l.total || p.part !== l.part)) run.base[p.stage] = (run.base[p.stage] ?? 0) + l.total;
    run.last[p.stage] = { done: p.done, total: p.total, part: p.part };
    run.done = ["download", "transfer"].reduce((a, s) => a + (run.base[s] ?? 0) + (run.last[s]?.done ?? 0), 0);
  }

  async function installOffers(list) {
    const appsIn = list.filter((o) => o.key.startsWith("app:"));
    if (appsIn.length) {
      // Connect IQ updates come through Garmin Connect, so the watch has to be
      // registered to the account; asked each time it is not.
      try {
        if (!(await invoke("device_registered", { id: selected }))) {
          if (!(await askUser(`This watch is not registered to ${account?.user ?? "your Garmin account"} in Garmin Connect. App updates come through Connect, so it has to be. Register it now?`, { title: "Register watch", ok: "Register" }))) {
            list = list.filter((o) => !o.key.startsWith("app:"));
            if (!list.length) return;
          } else {
            await invoke("register_device", { id: selected });
            note("watch registered to " + (account?.user ?? "the Garmin account"));
          }
        }
      } catch (e) {
        fail(e, "registration");
        return;
      }
    }
    const mapsIn = list.filter((o) => o.map);
    if (mapsIn.length) {
      if (!keys?.download_salt) {
        fail("Map downloads need Garmin's service keys: import them in Settings first.");
        return;
      }
      const what = mapsIn.map((o) => `${o.name} (${fmtSize(o.size)})`).join(", ");
      if (!(await askUser(`${what}: download from Garmin and write to the watch?`, { title: "Install maps", ok: "Install" }))) return;
    }
    error = "";
    outputOpen = true;
    startRun(list);
    busy = { job: "install", stage: "start", part: "", done: 0, total: 1, message: "" };
    try {
      await invoke("install", { id: selected, keys: list.map((o) => o.key) });
      for (const o of list) pending[`${selected}|${o.key}`] = "installed";
      await check();
      if (mapsIn.length) loadMaps();
    } catch (e) {
      fail(e, "install");
    }
    busy = null;
    run = null;
  }

  async function scanApps() {
    if (!selected) return;
    scanning = true;
    try {
      apps = await invoke("scan_apps", { id: selected });
    } catch (e) {
      failRead(e, "scan apps");
    }
    scanning = false;
  }

  async function addFolder() {
    const f = await open({ directory: true });
    if (!f || settings.app_folders.includes(f)) return;
    const folders = [...settings.app_folders, f];
    await invoke("set_app_folders", { folders });
    settings = { ...settings, app_folders: folders };
    note("app folder added: " + f);
    scanApps();
  }

  async function removeFolder(f) {
    const folders = settings.app_folders.filter((x) => x !== f);
    await invoke("set_app_folders", { folders });
    settings = { ...settings, app_folders: folders };
    scanApps();
  }

  async function installApp(f) {
    error = "";
    busy = { job: "app", stage: "start", part: f.name, done: 0, total: f.size, message: "" };
    try {
      const name = await invoke("install_app", { id: selected, path: f.path });
      note(`installed ${name} from ${f.file_name}`);
      settings = await invoke("get_settings");
      scanApps();
    } catch (e) {
      fail(e, "install app");
    }
    busy = null;
  }

  async function chooseBackupFolder() {
    const f = await open({ directory: true, defaultPath: settings.backup_folder ?? undefined });
    if (f) {
      await invoke("set_backup_folder", { folder: f });
      settings = { ...settings, backup_folder: f };
    }
  }

  async function runBackup(systemOnly) {
    if (!settings.backup_folder) await chooseBackupFolder();
    if (!settings.backup_folder) return;
    error = "";
    outputOpen = true;
    busy = { job: "backup", stage: "start", part: "", done: 0, total: 0, message: "" };
    try {
      const out = await invoke("backup", { id: selected, folder: settings.backup_folder, systemOnly });
      note("backup saved to " + out);
    } catch (e) {
      fail(e, "backup");
    }
    busy = null;
  }

  $effect(() => {
    (async () => {
      try {
        dataDir = await invoke("data_dir");
      } catch (e) {
        fail("settings cannot be saved: " + e);
      }
      settings = await invoke("get_settings");
      loadKeys();
      account = await invoke("account");
      maximized = await win.isMaximized();
      await refresh();
    })();
    const subs = [
      listen("devices", (e) => setDevices(e.payload)),
      listen("apps", () => scanApps()),
      listen("account", (e) => {
        if (e.payload.error) fail(e.payload.error, "sign-in");
        else {
          account = e.payload;
          note(`signed in to Garmin as ${account.user}`);
          check();
          loadConnectState();
        }
      }),
      listen("progress", (e) => {
        const p = e.payload;
        countRun(p);
        // The sign-in window's pages go to the output only (host and path).
        if (p.job === "sign-in") return note("sign-in page: " + p.part);
        if (p.stage === "deleted") return note("deleted " + p.part);
        // Only a running action shows progress: an event that arrives after its
        // command has returned must not leave the app busy.
        if (busy) busy = p;
        if (p.stage === "installed") note("installed " + p.part);
        if (p.stage === "error") note(p.message);
        if (p.stage === "done" && p.message) note(p.message);
      }),
      win.onResized(async () => (maximized = await win.isMaximized())),
    ];
    return () => subs.forEach((s) => s.then((f) => f()));
  });

  let busyText = $derived(
    !busy
      ? ""
      : busy.job === "install"
        ? `${busy.stage === "download" ? "Downloading" : "Copying"} ${busy.part}${run?.count > 1 ? ` · ${Math.min(run.finished + 1, run.count)} of ${run.count}` : ""}`
        : busy.job === "app"
          ? `Installing ${busy.part}`
          : busy.job === "backup"
            ? `Backing up · ${busy.done} files`
            : busy.part
              ? `Copying ${busy.part}`
              : "Working",
  );
  let busyPct = $derived(
    busy?.job === "install" && run?.total > 0
      ? Math.min(100, Math.round((100 * run.done) / run.total))
      : busy && busy.total > 0
        ? Math.round((100 * busy.done) / busy.total)
        : null,
  );
</script>

<div class="frame">
  <!-- Title bar: drag area with the caption buttons of Windows 11 (46 x 32), or macOS's own buttons on the left. -->
  <header class="titlebar" class:mac data-tauri-drag-region>
    <div class="app" data-tauri-drag-region>
      <img src="/logo.svg" width="16" height="16" alt="" />
      <span data-tauri-drag-region>GarminSync</span>
    </div>
    <div class="center" data-tauri-drag-region>
    </div>
    {#if !mac}
      <div class="caps">
        <button aria-label="Minimise" onclick={() => win.minimize()}><Icon name="min" /></button>
        <button aria-label={maximized ? "Restore" : "Maximise"} onclick={() => win.toggleMaximize()}><Icon name={maximized ? "restore" : "max"} /></button>
        <button aria-label="Close" class="close" onclick={() => win.close()}><Icon name="close" /></button>
      </div>
    {/if}
  </header>

  <!-- Watches -->
  <section class="devices">
    {#each devices.watches as w (w.id)}
      <div class="devwrap">
      <button class="dev" class:sel={w.id === selected && !showSettings} onclick={() => { showSettings = false; if (w.id !== selected) select(w.id); }}>
        <span class="devicon"><Icon name="watch" size={22} /></span>
        <span class="dtext">
          <span class="name">{w.id === selected && info ? info.description.replace(" - inReach,", "").replace(/, /g, " ") : w.name}</span>
          <span class="meta"><span class="dot"></span>&nbsp;MTP{#if w.id === selected && info}&nbsp;·&nbsp;{info.software}{/if}</span>
          {#if w.id === selected && info?.capacity}
            <span class="meta">{fmtSize(info.free)} free of {fmtSize(info.capacity)}</span>
            <span class="bar"><i style="width:{(100 * (info.capacity - info.free)) / info.capacity}%"></i></span>
          {/if}
        </span>
      </button>
      <button class="forget" disabled={!!busy && w.id === selected} aria-label={`Remove ${w.name} from the list`} title="Remove from the list" onclick={() => forgetWatch(w.serial, w.name, true)}><Icon name="x" size={12} /></button>
      </div>
    {/each}
    {#each devices.known as k (k.serial)}
      <div class="devwrap">
      <div class="dev off">
        <span class="devicon"><Icon name="watch" size={22} /></span>
        <span class="dtext"><span class="name">{k.name}</span><span class="meta">not connected</span><span class="meta">last seen {fmtDay(k.last_seen)}</span></span>
      </div>
      <button class="forget" aria-label={`Remove ${k.name} from the list`} title="Remove from the list" onclick={() => forgetWatch(k.serial, k.name, false)}><Icon name="x" size={12} /></button>
      </div>
    {/each}
    {#if devices.watches.length === 0 && devices.known.length === 0}
      <div class="empty">Connect a watch with its USB cable. It appears here as soon as {mac ? "macOS" : "Windows"} sees it.</div>
    {/if}
    {#if devices.garmin_mode > 0}
      <div class="infocard">
        <strong>A watch is connecting in Garmin USB mode.</strong> It switches to MTP by itself in a moment.
        <span class="muted">If it stays here, its USB Mode is set to Garmin: accept the MTP prompt on the watch, or set System › USB Mode to MTP.</span>
      </div>
    {/if}
  </section>

  {#if showSettings}
    <main>
      <div class="content">
        <div class="sect"><h2>Settings</h2><button class="btn" onclick={() => (showSettings = false)}>Done</button></div>
        <div class="list">
          <div class="row2"><div><div class="t">Backup folder</div><div class="s mono">{settings.backup_folder ?? "not chosen"}</div></div><button class="btn" onclick={chooseBackupFolder}>Change</button></div>
          <div class="row2"><div><div class="t">App folders</div><div class="s">{settings.app_folders.length} folder(s), set in the Apps tab</div></div></div>
          <div class="row2"><div><div class="t">Settings and downloads</div><div class="s mono">{dataDir}</div></div></div>
        </div>
        <p class="muted small">{mac ? "GarminSync keeps its settings in that folder and its downloads in the Caches folder of your Library; the Garmin sign-in goes to the Keychain." : "GarminSync is portable: everything it keeps is in that folder next to the program. Copy the folder to move it."}</p>
        <div class="sect">
          <h2>Garmin account</h2>
          {#if account}<button class="btn" onclick={signOut}>Sign out</button>{:else}<button class="btn primary" onclick={signIn}>Sign in…</button>{/if}
        </div>
        <div class="list">
          <div class="row2"><div class="grow">
            <div class="t">{account ? account.user : "Not signed in"}</div>
            <div class="s">{account ? `Signed in ${fmtDay(account.at)}. Needed for Connect IQ app updates.` : mac ? "Signing in opens Garmin's own sign-in page in a window. GarminSync keeps only the token it gives, in your login Keychain." : "Signing in opens Garmin's own sign-in page in a window. GarminSync keeps only the token it gives, encrypted for your Windows account, in GarminSyncData."}</div>
          </div></div>
        </div>
        <div class="sect">
          <h2>Garmin service keys</h2>
          <div class="actions">
            <button class="btn" onclick={() => (keysShow = !keysShow)}>{keysShow ? "Hide" : "Show"}</button>
            <button class="btn" onclick={() => (keysEdit = !keysEdit)}>{keysEdit ? "Cancel" : "Edit"}</button>
          </div>
        </div>
        {#if keys}
          <div class="list">
            {#each [["consumer_key", "OAuth1 consumer key"], ["consumer_secret", "OAuth1 consumer secret"], ["download_salt", "Download token salt"], ["client_id", "Client id"], ["sso_app_id", "SSO app id"], ["di_client_id", "DI client id"], ["upload_client_id", "Upload client id"]] as [k, label]}
              <div class="row2">
                <div class="grow"><div class="t">{label}</div>
                  {#if keysEdit}<input class="keyinput mono" bind:value={keys[k]} spellcheck="false" />
                  {:else}<div class="s mono">{k.startsWith("consumer") || k === "download_salt" ? mask(keys[k]) : keys[k]}</div>{/if}
                </div>
              </div>
            {/each}
          </div>
          <div class="actions">
            {#if keysEdit}<button class="btn primary" onclick={saveKeys}>Save</button>{/if}
            <!-- reads an installed Garmin Express for Windows -->
            {#if !mac}<button class="btn" onclick={() => importKeys(false)}>Import from Garmin Express</button>{/if}
            <button class="btn" onclick={() => importKeys(true)}>Import from folder…</button>
          </div>
          <p class="muted small">{keys.source ? `From ${keys.source}. ` : "Not imported yet. "}These are the values Garmin's services expect from the Express client, the same for every installation. They are needed for signing in and for map downloads, and they stay in garmin-keys.json in the folder above.</p>
        {/if}
      </div>
    </main>
  {:else if !selected}
    <main><div class="welcome"><Icon name="watch" size={40} /><p>No watch connected</p></div></main>
  {:else}
    <nav class="tabs" role="tablist">
      {#each tabs as [t, label, icon]}
        <button role="tab" aria-selected={tab === t} class:on={tab === t} onclick={() => { tab = t; const again = (tabReads[t] ?? []).filter((w) => busyReads.includes(w)); if (again.length) readAgain(again); }}>
          <Icon name={icon} size={14} /><span>{label}</span>
          {#if t === "updates" && updatesOnly.length}<b class="n">{updatesOnly.length}</b>{/if}
          {#if t === "apps" && appUpdates.length}<b class="n">{appUpdates.length}</b>{/if}
        </button>
      {/each}
    </nav>

    <main>
      <div class="content">
        {#if tab === "overview"}
          <div class="grid">
            <button class="tile" onclick={() => (tab = "updates")}>
              <h3><Icon name="update" />Updates {#if updatesOnly.length}<b class="badge">{updatesOnly.length}</b>{/if}</h3>
              {#if upd === null}<div class="big muted">{checking ? "Checking…" : "–"}</div><div class="sub">Software and maps</div>
              {:else if updatesOnly.length}<div class="big">{fmtSize(downloadSize)}</div><div class="sub">{updatesOnly.map((o) => o.name).slice(0, 2).join(", ")}</div>
              {:else}<div class="big ok">Up to date</div><div class="sub">{upd.offers.length} items checked</div>{/if}
            </button>
            <button class="tile" onclick={() => (tab = "apps")}>
              <h3><Icon name="apps" />Apps {#if appUpdates.length}<b class="badge">{appUpdates.length}</b>{/if}</h3>
              {#if !settings.app_folders.length}<div class="big muted">No folders</div><div class="sub">Add a folder with .prg or .iq files</div>
              {:else if apps}<div class="big">{fitting.length} for this watch</div><div class="sub">{apps.found.length} found in {settings.app_folders.length} folder(s)</div>
              {:else}<div class="big muted">Looking…</div><div class="sub">&nbsp;</div>{/if}
            </button>
            <button class="tile" onclick={() => (tab = "music")}>
              <h3><Icon name="music" />Music</h3>
              {#if music}<div class="big">{music.tracks.length} track{music.tracks.length === 1 ? "" : "s"}</div><div class="sub">{music.tracks.length ? fmtSize(musicSize) + " on the watch" : "Add files or folders"}</div>
              {:else}<div class="big muted">Looking…</div><div class="sub">&nbsp;</div>{/if}
            </button>
            <button class="tile" onclick={() => (tab = "maps")}>
              <h3><Icon name="map" />Maps</h3>
              {#if upd?.maps === "universal"}<div class="big">{garminMaps.length} Garmin map{garminMaps.length === 1 ? "" : "s"}</div><div class="sub">{[newMaps.length ? `${newMaps.length} more to add` : "", maps ? `${maps.filter((m) => !m.garmin).length} other file(s)` : ""].filter(Boolean).join(" · ")}</div>
              {:else if maps}<div class="big">{maps.length} map{maps.length === 1 ? "" : "s"}</div><div class="sub">{fmtSize(maps.reduce((a, m) => a + m.size, 0))} · {maps.find((m) => m.name)?.name ?? ""}</div>
              {:else}<div class="big muted">Looking…</div><div class="sub">&nbsp;</div>{/if}
            </button>
            <button class="tile" onclick={() => (tab = "activities")}>
              <h3><Icon name="activity" />Activities {#if unsaved.length && settings.activity_folder}<b class="badge">{unsaved.length}</b>{/if}</h3>
              {#if activities}<div class="big">{onWatch.length} on the watch</div><div class="sub">{settings.activity_folder ? `${unsaved.length} not saved to the ${host}` : "Choose a folder to save them"}</div>
              {:else}<div class="big muted">Looking…</div><div class="sub">&nbsp;</div>{/if}
            </button>
            <button class="tile" onclick={() => (tab = "backup")}><h3><Icon name="backup" />Backup</h3><div class="big">Back up</div><div class="sub">System files or everything</div></button>
          </div>
        {:else if tab === "updates"}
          <div class="sect">
            <h2>Updates{#if upd}&nbsp;·&nbsp;{updatesOnly.length}{/if}</h2>
            <div class="actions">
              <button class="btn" disabled={checking || !!busy} onclick={check}>{checking ? "Checking…" : "Check"}</button>
              {#if installAll.length}<button class="btn primary" disabled={!!busy} onclick={() => installOffers(installAll)}>Install all · {fmtSize(downloadSize)}</button>{/if}
            </div>
          </div>
          {#if upd}
            {#if updatesOnly.length}
              <div class="list">
                {#each updatesOnly as o (o.key)}{@render offerRow(o)}{/each}
              </div>
            {:else}
              <div class="emptybox ok">Everything on the watch is current: software and maps.</div>
            {/if}
            {#if upd.maps_note}<div class="muted small">Maps not checked, Garmin's map service did not answer ({upd.maps_note}); check again later.</div>{/if}
            {#if upd.apps_note}<div class="muted small">Connect IQ apps not checked: {upd.apps_note}.</div>
            {:else if upd.apps_checked}<div class="muted small">Connect IQ: {upd.apps_checked} app{upd.apps_checked === 1 ? "" : "s"} from the store checked{upd.offers.some((o) => o.key.startsWith("app:")) ? "" : ", all current"}.</div>{/if}
            {#if upd.maps !== "universal" && upd.maps !== "legacy" && upd.maps !== "none" && !upd.maps_note}
              <div class="emptybox warnbox">This watch gets its maps from Garmin's older map service ({upd.maps}), which GarminSync does not support yet.</div>
            {/if}
            <label class="small muted"><input type="checkbox" bind:checked={showMore} /> Show what can be reinstalled (maps are added and removed in Maps)</label>
            {#if showMore}
              {#if reinstalls.length}
                <div class="sect"><h2>On the watch&nbsp;·&nbsp;{reinstalls.length}</h2></div>
                <div class="list">{#each reinstalls as o (o.key)}{@render offerRow(o)}{/each}</div>
              {/if}
            {/if}
          {/if}
        {:else if tab === "apps"}
          <div class="sect"><h2>App folders</h2><button class="btn" onclick={addFolder}><Icon name="folder" size={14} />Add folder…</button></div>
          {#each settings.app_folders as f (f)}
            <div class="folder"><Icon name="folder" /><span class="path" title={f}>{f}</span><span class="chip">watched</span><button class="iconbtn" aria-label="Remove folder" onclick={() => removeFolder(f)}><Icon name="x" size={14} /></button></div>
          {:else}
            <div class="emptybox">Add a folder that holds Connect IQ apps (.prg builds or .iq packages), e.g. a project's bin folder.</div>
          {/each}
          {#if settings.app_folders.length}
            <div class="sect"><h2>Found in folders</h2>{#if scanning}<span class="muted small">looking…</span>{/if}</div>
            {#if apps?.stopped}<div class="emptybox warnbox">Search {apps.stopped}.</div>{/if}
            {#if apps && shownApps.length}
              <div class="list">
                {#each shownApps as f (f.path)}
                  <div class="row">
                    <span class:accent={f.fit === "exact"}><Icon name={f.app_type === "watchface" ? "watch" : "apps"} size={18} /></span>
                    <div class="grow">
                      <div class="t">{f.name}</div>
                      <div class="s">{[f.app_type, "." + f.kind, fmtSize(f.size), f.modified ? `${fmtDay(f.modified)} ${fmtTime(f.modified)}` : ""].filter(Boolean).join(" · ")}</div>
                      <div class="chips">
                        {#if f.fit === "exact"}<span class="chip ok">built for this watch ({f.built_for})</span>
                        {:else if f.fit === "other"}<span class="chip warn">built for {f.built_for}</span>
                        {:else if f.built_for === "no device in its name"}<span class="chip">no device in its name</span>
                        {:else}<span class="chip" title="Neither the Connect IQ SDK on this {host} nor Garmin's device list knows this device id">built for {f.built_for}, a device GarminSync can not name</span>{/if}
                      </div>
                    </div>
                    {#if installedState(f) === "installed"}
                      <button class="btn" disabled>Installed</button>
                    {:else if installedState(f) === "update"}
                      <button class="btn primary" disabled={!!busy} onclick={() => installApp(f)} title="This build differs from the one on the watch">Update</button>
                    {:else if installedState(f) === "waiting"}
                      <button class="btn" disabled title="In GARMIN/Apps: the watch installs it when it is disconnected">Waiting for disconnect</button>
                    {:else if f.kind === "iq" && f.fit !== "exact"}
                      <button class="btn" disabled>No build</button>
                    {:else}
                      <button class="btn" class:primary={f.fit === "exact"} disabled={!!busy} onclick={() => installApp(f)}>{f.fit === "other" || f.fit === "unknown" ? "Install anyway" : "Install"}</button>
                    {/if}
                  </div>
                {/each}
              </div>
            {:else if apps}
              <div class="emptybox">No .prg or .iq files in these folders.</div>
            {/if}
          {/if}
          <div class="sect"><h2>On the watch</h2>{#if apps}<span class="muted small">{apps.installed.length} Connect IQ · {apps.entries.filter((e) => e.kind !== 8 && e.in_menu && !e.ciq).length} built-in in the menus</span>{/if}</div>
          {#if apps?.prg_files.length}
            <div class="list">
              {#each apps.prg_files as f (f.id)}
                <div class="row"><Icon name="apps" size={18} /><div class="grow"><div class="t">{f.name}</div><div class="s">{fmtSize(f.size)} · in GARMIN/Apps, installed when the watch is disconnected</div></div><button class="btn" disabled={!!busy} onclick={() => removePrg(f)}>Remove</button></div>
              {/each}
            </div>
          {/if}
          {#if pendingCount}
            <div class="pendingbar"><span>{pendingCount} change{pendingCount === 1 ? "" : "s"} waiting: the watch applies them when you disconnect it.</span><button class="btn" disabled={!!busy} onclick={cancelChanges} title={apps.pending_removal.length ? "Undoes the menu changes; a removed app's file is already deleted" : "Undoes the menu changes"}>Cancel changes</button></div>
          {/if}
          {#snippet entryRow(e)}
            <div class="row" data-kind={e.kind}>
              <span class:accent={e.ciq}><Icon name={e.kind === 7 ? "music" : e.kind === 8 ? "activity" : e.kind === 3 ? "watch" : "apps"} size={18} /></span>
              <div class="grow">
                <div class="t">{e.name}</div>
                <div class="s">{[e.ciq ? "Connect IQ" : "built-in", e.ciq ? `version ${e.version}` : "", e.ciq ? fmtSize(e.size) : ""].filter(Boolean).join(" · ")}</div>
              </div>
              {#if apps.pending_removal.includes(e.uuid)}<span class="chip warn">removed when disconnected</span>
              {:else if pendingMenu(e)}<span class="chip warn">{e.kind === 2 ? (pendingMenu(e)[2] ? "shown" : "hidden") : pendingMenu(e)[2] ? "added" : "taken out"} when disconnected</span>
              {:else if e.ciq && menuKind(e) && !e.in_menu && e.kind !== 2}<span class="btns"><button class="btn" disabled={!!busy} onclick={() => toggleMenu(e)} title="Puts it back into the watch's menu">Add</button>{#if e.uuid === CIQ_STORE}<button class="btn" disabled title="Garmin Express does not remove the Connect IQ Store either">Remove</button>{:else}<button class="btn" disabled={!!busy} onclick={() => entryAction(e)} title="Removes the app from the watch">Remove</button>{/if}</span>
              {:else if e.uuid === CIQ_STORE}<button class="btn" disabled title="Garmin Express does not remove the Connect IQ Store either">Remove</button>
              {:else if removesApp(e)}<button class="btn" disabled={!!busy} onclick={() => entryAction(e)} title="Removes the app from the watch">Remove</button>
              {:else if e.in_menu}<button class="btn" disabled={!!busy} onclick={() => entryAction(e)} title={e.kind === 2 ? "Takes it out of the glance loop; the app stays and the glance can be shown again" : "Takes it out of the watch's menu; it can be added again"}>{e.kind === 2 ? "Hide" : "Remove"}</button>
              {:else}<button class="btn" disabled={!!busy} onclick={() => entryAction(e)}>{e.kind === 2 ? "Show" : "Add"}</button>{/if}
            </div>
          {/snippet}
          {#if apps}
            <div class="muted small">The order of the menus is set on the watch or in Garmin Connect on the phone, which change it through the watch's own settings. GarminSync does not set it.</div>
            {#each menuGroups as [kind, title] (kind)}
              {@const group = menuApps.filter((e) => e.kind === kind)}
              {#if group.length}
                <div class="subhead">{title}&nbsp;·&nbsp;{group.length}</div>
                <div class="list">{#each group as e (e.uuid + e.kind)}{@render entryRow(e)}{/each}</div>
              {/if}
            {/each}
            {#if menuApps.some((e) => e.kind === 3)}
              <div class="sect"><h2>Watch faces&nbsp;·&nbsp;{menuApps.filter((e) => e.kind === 3).length}</h2></div>
              <div class="list">{#each menuApps.filter((e) => e.kind === 3) as e (e.uuid + e.kind)}{@render entryRow(e)}{/each}</div>
            {/if}
            <button class="fold" onclick={() => (showActivities = !showActivities)}>{showActivities ? "▾" : "▸"} Activities in the menu ({menuActivities.length})</button>
            {#if showActivities}<div class="list">{#each menuActivities as e (e.uuid + e.kind)}{@render entryRow(e)}{/each}</div>{/if}
            <button class="fold" onclick={() => (showHidden = !showHidden)}>{showHidden ? "▾" : "▸"} Not in the menus ({notInMenu.length})</button>
            {#if showHidden}<div class="list">{#each notInMenu as e (e.uuid + e.kind)}{@render entryRow(e)}{/each}</div>{/if}
          {/if}
        {:else if tab === "backup"}
          <div class="sect"><h2>Backup</h2></div>
          <div class="list">
            <div class="row2"><div><div class="t">System backup</div><div class="s">Settings, logs and Garmin's own files. No music, maps, activities or health data.</div></div><button class="btn primary" disabled={!!busy} onclick={() => runBackup(true)}>Back up</button></div>
            <div class="row2"><div><div class="t">Everything</div><div class="s">All files on the watch, which can take an hour or more.</div></div><button class="btn" disabled={!!busy} onclick={() => runBackup(false)}>Back up</button></div>
            <div class="row2"><div><div class="t">Folder</div><div class="s mono">{settings.backup_folder ?? "not chosen"}</div></div><button class="btn" onclick={chooseBackupFolder}>Change</button></div>
          </div>
        {:else if tab === "music"}
          <div class="sect">
            <h2>{["Music", music ? `${music.tracks.length} files` : "", music ? fmtSize(musicSize) : ""].filter(Boolean).join(" · ")}</h2>
            <div class="actions">
              <button class="btn" disabled={!!busy} onclick={() => addMusic(false)}>Add files…</button>
              <button class="btn" disabled={!!busy} onclick={() => addMusic(true)}>Add folder…</button>
            </div>
          </div>
          <div class="seg">
            {#each ["Music", "Podcasts", "Audiobooks"] as sct}
              <button class:on={musicSection === sct} onclick={() => (musicSection = sct)}>{sct}</button>
            {/each}
            <span class="muted small">{["new files go here", music?.free != null ? fmtSize(music.free) + " free" : ""].filter(Boolean).join(" · ")}</span>
          </div>
          {#if music}
            {#if tracks.length}
              <div class="list">
                {#each tracks as t (t.id)}
                  <label class="row pick"><input type="checkbox" bind:checked={musicSel[t.id]} /><Icon name="music" size={16} /><div class="grow"><div class="t">{t.path.split("/").pop()}</div><div class="s">{t.section}/{t.path.split("/").slice(0, -1).join("/")} · {fmtSize(t.size)}</div></div></label>
                {/each}
              </div>
              <div class="actions"><button class="btn" disabled={!selectedTracks.length || !!busy} onclick={removeTracks}>Remove {selectedTracks.length || ""} selected</button></div>
            {:else}
              <div class="emptybox">No music, podcasts or audiobooks on the watch. Add MP3, M4A, M4B, AAC or WAV files; a folder keeps its name and sub-folders.</div>
            {/if}
            <div class="sect">
              <h2>Playlists&nbsp;·&nbsp;{music.playlists.length}</h2>
              <button class="btn" disabled={!selectedTracks.length || !!busy} onclick={newPlaylist} title="Tick tracks above first">New playlist from {selectedTracks.length || "the"} selected</button>
            </div>
            {#if music.playlists.length}
              <div class="list">
                {#each music.playlists as p (p.file_name)}
                  {@const missing = p.tracks.filter((t) => !onWatchPaths.has(t.toLowerCase())).length}
                  <div class="row">
                    <Icon name="music" size={16} />
                    <button class="grow linkish" aria-expanded={openList === p.file_name} onclick={() => (openList = openList === p.file_name ? null : p.file_name)}>
                      <div class="t">{listName(p)}</div>
                      <div class="s">{p.tracks.length} track{p.tracks.length === 1 ? "" : "s"}{missing ? ` · ${missing} not on the watch` : ""}</div>
                    </button>
                    {#if selectedTracks.length}<button class="btn" disabled={!!busy} onclick={() => addToPlaylist(p)}>Add {selectedTracks.length}</button>{/if}
                    <button class="btn" disabled={!!busy} onclick={() => renamePlaylist(p)}>Rename</button>
                    <button class="btn" disabled={!!busy} onclick={() => deletePlaylist(p)}>Delete</button>
                  </div>
                  {#if openList === p.file_name}
                    <div class="tracks">
                      {#each p.tracks as t, i (t + i)}
                        <div class="trow" class:gone={!onWatchPaths.has(t.toLowerCase())}>
                          <span class="num">{i + 1}</span><span class="grow" title={t}>{t.split("/").pop()}</span>
                          {#if !onWatchPaths.has(t.toLowerCase())}<span class="chip warn">not on the watch</span>{/if}
                          <button class="iconbtn" aria-label="Move up" disabled={i === 0 || !!busy} onclick={() => changePlaylist(p, i, "up")}>↑</button>
                          <button class="iconbtn" aria-label="Remove from the playlist" disabled={!!busy} onclick={() => changePlaylist(p, i, "remove")}><Icon name="x" size={12} /></button>
                        </div>
                      {:else}<div class="muted small">Empty.</div>{/each}
                    </div>
                  {/if}
                {/each}
              </div>
            {:else}
              <div class="emptybox">No playlists. Tick tracks above and make one; the watch shows it under its music playlists.</div>
            {/if}
          {/if}
        {:else if tab === "maps"}
          <div class="sect">
            <h2>{upd?.maps === "legacy" ? `Garmin map updates · ${garminMaps.length}` : ["Garmin maps", upd ? `${garminMaps.length} on the watch` : ""].filter(Boolean).join(" · ")}</h2>
            <button class="btn" disabled={checking || !!busy} onclick={check}>{checking ? "Checking…" : "Check"}</button>
          </div>
          {#if mapsFree != null && upd?.maps === "legacy"}<div class="muted small">{fmtSize(mapsFree)} free on the watch. This watch gets its maps from Garmin's older map service, which lists the updates of the maps on the watch; each update replaces the map's old files. Adding and removing maps is not part of that service. Click a map's name for what it covers.</div>
          {:else if mapsFree != null}<div class="muted small">{fmtSize(mapsFree)} free on the watch. Remove takes a map off the watch and Install brings it back at any time; maps marked built in stay. Files a map shares with other maps are kept, and if the watch deletes them when it is disconnected, GarminSync puts them back at the next connection. Click a map's name for what it covers.</div>{/if}
          {#if !upd}
            <div class="emptybox">{checking ? "Asking Garmin's map service…" : "Check to see the Garmin maps for this watch."}</div>
          {:else if upd.maps === "none"}
            <div class="emptybox">This watch has no maps.</div>
          {:else if upd.maps_note}
            <div class="emptybox warnbox">Garmin's map service did not answer ({upd.maps_note}); check again later.</div>
          {:else if upd.maps !== "universal" && upd.maps !== "legacy"}
            <div class="emptybox warnbox">This watch gets its maps from Garmin's older map service ({upd.maps}), which GarminSync does not support yet.</div>
          {:else}
            <div class="list">{#each garminMaps as o (o.key)}{@render mapRow(o)}{/each}</div>
            {#if newMaps.length}
              <div class="sect"><h2>Maps you can add&nbsp;·&nbsp;{newMaps.length}</h2></div>
              <div class="list">{#each newMaps as o (o.key)}{@render mapRow(o)}{/each}</div>
            {/if}
          {/if}
          <div class="sect">
            <h2>{["Other map files", maps ? String(maps.filter((m) => !m.garmin).length) : ""].filter(Boolean).join(" · ")}</h2>
            <button class="btn" disabled={!!busy} onclick={addMap}>Add map file…</button>
          </div>
          {#if maps}
            {#if maps.some((m) => !m.garmin)}
              <div class="list">
                {#each maps.filter((m) => !m.garmin) as m (m.id)}
                  <div class="row">
                    <span class="accent"><Icon name="map" size={18} /></span>
                    <div class="grow">
                      <div class="t">{m.name ?? m.file_name}</div>
                      <div class="s mono">{[m.file_name, fmtSize(m.size)].join(" · ")}</div>
                    </div>
                    <button class="btn" disabled={!!busy} onclick={() => removeMap(m)}>Remove</button>
                  </div>
                {/each}
              </div>
            {:else}
              <div class="emptybox">Your own .img maps (e.g. from OpenStreetMap) go here.</div>
            {/if}
          {:else}
            <div class="emptybox">Reading the maps on the watch…</div>
          {/if}
        {:else if tab === "activities"}
          <div class="sect">
            <h2>{["Activities", activities ? `${onWatch.length} on the watch` : ""].filter(Boolean).join(" · ")}</h2>
            <div class="actions">
              {#if notInConnect.length}<button class="btn" disabled={!!busy} onclick={() => uploadActivities(notInConnect.map((a) => a.name))} title="Uploads the activities Garmin Connect does not have">Upload {notInConnect.length}</button>{/if}
              {#if restorable.length}<button class="btn" disabled={!!busy} onclick={restoreAll} title="Puts every saved activity this watch does not have on it, e.g. from another watch">Restore {restorable.length}</button>{/if}
              {#if onWatch.length}<button class="btn" disabled={!!busy} onclick={() => deleteActivities(onWatch)} title="Deletes every activity from the watch">Delete all</button>{/if}
              <button class="btn primary" disabled={!!busy || (activities && !unsaved.length && !!settings.activity_folder)} onclick={() => saveActivities()} title="Copies the activities the activity folder does not have yet">Save new to PC</button>
            </div>
          </div>
          <div class="list">
            <div class="row2"><div class="grow"><div class="t">Activity folder</div><div class="s mono">{settings.activity_folder ?? "not chosen"}</div></div><button class="btn" onclick={chooseActivityFolder}>Change</button></div>
            <label class="row2 pick"><div class="grow"><div class="t">Save new activities when the watch connects</div><div class="s">Copies FIT files that are not in the folder yet</div></div><input type="checkbox" checked={!!settings.auto_save_activities} onchange={(e) => setAutoSave(e.currentTarget.checked)} /></label>
            <div class="row2"><div class="grow"><div class="t">Courses and workouts</div><div class="s">Save copies the watch's into the activity folder; Send puts .fit files on a watch, which takes them in at disconnect</div></div><span class="btns"><button class="btn" disabled={!!busy} onclick={saveFit}>Save</button><button class="btn" disabled={!!busy} onclick={sendFit}>Send…</button></span></div>
          </div>
          {#if activities?.length}
            <div class="list">
              {#each activities as a (a.name)}
                <div class="row">
                  <span class:accent={a.on_watch && !a.saved}><Icon name="activity" size={18} /></span>
                  <div class="grow">
                    <div class="t">{[a.summary?.sport ?? "Activity", a.summary?.start ? `${fmtDay(a.summary.start)} ${fmtTime(a.summary.start)}` : ""].filter(Boolean).join(" · ")}</div>
                    <div class="s">{[fmtDur(a.summary?.timer ?? a.summary?.elapsed), fmtKm(a.summary?.distance), a.summary?.avg_hr ? `${a.summary.avg_hr} bpm` : "", fmtSize(a.size)].filter(Boolean).join(" · ")}</div>
                  </div>
                  {#if !a.on_watch}
                    {#if a.restored}<span class="chip ok" title="Put in GARMIN/NewFiles; the watch takes it in when it is disconnected">restored</span>
                    {:else}<span class="chip">only on the {host}</span><button class="btn" disabled={!!busy} onclick={() => restoreActivities([a.name])} title="Puts the saved file back on the watch">Restore</button>{/if}
                  {:else}
                    {#if typeof inConnect[a.name] === "number"}<span class="chip ok" title="Garmin Connect has this activity">in Connect</span>
                    {:else if inConnect[a.name] === null}<button class="btn" disabled={!!busy} onclick={() => uploadActivities([a.name])}>Upload</button>{/if}
                    {#if a.saved}<span class="chip ok">saved</span>{:else}<button class="btn" disabled={!!busy} onclick={() => saveActivities([a.name])}>Save</button>{/if}
                    <button class="iconbtn" disabled={!!busy} onclick={() => deleteActivities([a])} aria-label="Delete from the watch" title="Delete from the watch"><Icon name="trash" size={14} /></button>
                  {/if}
                </div>
              {/each}
            </div>
          {:else if activities}
            <div class="emptybox">No activities on the watch right now.</div>
          {/if}
          {#if activities && !account}
            <div class="muted small">Sign in to Garmin (Settings) to see which activities Garmin Connect has and to upload the others.</div>
          {/if}
        {/if}
        {#if error}<div class="errorbox"><strong>Something went wrong</strong><div class="mono">{error}</div></div>{/if}
      </div>
    </main>
  {/if}

  {#if outputOpen}
    <section class="output">
      <div class="ohead"><span>Output</span><button class="iconbtn" aria-label="Close output" onclick={() => (outputOpen = false)}><Icon name="x" size={14} /></button></div>
      {#if busy}<div class="prog"><i style="width:{busyPct ?? 100}%" class:ind={busyPct == null}></i></div>{/if}
      <div class="lines mono">{#each [...log].reverse() as l}<div class:err={/^\S+ error: /.test(l)}>{l}</div>{/each}</div>
    </section>
  {/if}

  <footer class="status">
    <div class="l">
      {#if current}<span class="acc"><Icon name="watch" size={13} />&nbsp;{current.name.split(" - ")[0]}</span>{:else}<span class="acc idle">No watch</span>{/if}
      {#if busy}<button class="sbtn" onclick={() => (outputOpen = !outputOpen)}><Icon name="sync" size={13} />&nbsp;{busyText}{#if busyPct != null}&nbsp;{busyPct}%{/if}</button>
      {:else}<span>{current ? "Connected over MTP" : ""}</span>{/if}
    </div>
    <div class="r">
      <button class="sbtn" aria-label="Output" class:on={outputOpen} onclick={() => (outputOpen = !outputOpen)}><Icon name="output" size={13} /></button>
      <button class="sbtn" aria-label="Settings" class:on={showSettings} onclick={() => (showSettings = !showSettings)}><Icon name="gear" size={13} /></button>
    </div>
  </footer>
</div>

{#if dialog}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="scrim" role="presentation" onkeydown={(e) => { if (e.key === "Escape") closeDialog(false); }}>
    <div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="dlg-title" aria-describedby="dlg-text">
      <h3 id="dlg-title">{dialog.title}</h3>
      <p id="dlg-text">{dialog.text}</p>
      {#if dialog.input !== undefined}
        <!-- svelte-ignore a11y_autofocus -->
        <input class="keyinput dlginput" bind:value={dialog.value} autofocus spellcheck="false" aria-labelledby="dlg-text" onkeydown={(e) => { if (e.key === "Enter") closeDialog(true); }} />
      {/if}
      <div class="actions">
        <button class="btn" onclick={() => closeDialog(false)}>{dialog.cancel}</button>
        <!-- svelte-ignore a11y_autofocus -->
        <button class="btn" class:primary={!dialog.danger} class:danger={dialog.danger} autofocus={dialog.input === undefined} onclick={() => closeDialog(true)}>{dialog.ok}</button>
      </div>
    </div>
  </div>
{/if}

{#snippet offerRow(o)}
  <div class="row">
    <span class:accent={o.action === "Update" && !pend(o)}><Icon name={o.map ? "map" : o.key.startsWith("app:") ? "apps" : "update"} size={18} /></span>
    <div class="grow"><div class="t">{o.name}</div><div class="s mono" title={o.target}>{[o.part, fmtSize(o.size)].join(" · ")}</div>
      {#if o.needed_by.length}<div class="s">Needed by {o.needed_by.length > 3 ? `${o.needed_by.slice(0, 3).join(", ")} and ${o.needed_by.length - 3} more` : o.needed_by.join(", ")}</div>{/if}
      {#if o.notes.length}<div class="s">{o.notes.slice(0, 3).join(" ")}</div>{/if}</div>
    {#if pend(o)}<span class="chip ok" title="The watch takes it in when it is disconnected">{pend(o)}, applied at disconnect</span>
    {:else}
      {#if o.missing}<span class="chip warn" title="An installed map needs this file and it is not on the watch">missing</span>
      {:else if needsReg(o)}<span class="chip warn" title="Connect IQ updates come through Garmin Connect, which needs the watch registered to your account">not registered</span>
      {:else}<span class="chip" class:info={o.action === "Update"}>{o.key.startsWith("app:") ? `update to ${o.offered}` : o.action === "Update" ? `${o.installed ?? "new"} → ${o.offered}` : o.offered}</span>{/if}
      <!-- Each update can be installed on its own; the header installs them all. -->
      <button class="btn" disabled={!!busy} onclick={() => installOffers([o])}>{o.missing ? "Put back" : needsReg(o) ? "Register…" : o.action === "Reinstall" ? "Reinstall" : "Install"}</button>
    {/if}
  </div>
{/snippet}

{#snippet mapRow(o)}
  <div class="row">
    <span class:accent={o.action === "Update" && !pend(o)}><Icon name="map" size={18} /></span>
    <button class="grow linkish" aria-expanded={openMap === o.key} onclick={() => toggleMap(o)} title="Show what this map is">
      <div class="t">{o.name}</div><div class="s mono">{[o.installed ?? o.offered, fmtSize(o.size), o.info?.region].filter(Boolean).join(" · ")}</div>
    </button>
    {#if pend(o)}<span class="chip ok" title="The watch takes it in when it is disconnected">{pend(o)}, applied at disconnect</span>
    {:else if o.action === "Available"}<button class="btn" disabled={!!busy} onclick={() => installOffers([o])}>Install</button>
    {:else}
      {#if o.action === "Update"}<button class="btn primary" disabled={!!busy} onclick={() => installOffers([o])}>Update to {o.offered}</button>{/if}
      {#if o.removable}<button class="btn" disabled={!!busy} onclick={() => removeGarminMap(o)}>Remove</button>{:else if !o.key.startsWith("rmu:")}<span class="chip" title="Garmin does not allow removing this map">built in</span>{/if}
    {/if}
  </div>
  {#if openMap === o.key && o.info}
    <div class="mapinfo">
      {#if previews[o.key]}<button class="linkish thumb" class:big={bigPreview} onclick={() => (bigPreview = !bigPreview)} title={bigPreview ? "Smaller" : "Larger"}><img src={previews[o.key]} alt={`Area covered by ${o.name}`} /></button>
      {:else if o.info.preview_url && previews[o.key] !== ""}<div class="muted small thumb">Loading the coverage…</div>{/if}
      <div class="facts">
        {#each [["Type", o.info.kind], ["Region", o.info.region], ["Version", o.installed && o.installed !== o.offered ? `${o.installed} on the watch, ${o.offered} offered` : o.offered], ["Size", fmtSize(o.size) + (o.action === "Available" && mapsFree != null ? (o.size > mapsFree ? " (more than the free space)" : ` (${fmtSize(mapsFree)} free)`) : "")], ["Contains", o.info.parts.map(([k, n]) => `${partNames[k] ?? k} ${fmtSize(n)}`).join(", ")], ["Data", o.info.source.split(", ").map((x) => sources[x] ?? x).join(", ")], ["Shares files with", o.shares_with.join(", ")], ["Removable", o.action === "Available" ? "" : o.removable ? "yes" : "no, Garmin keeps it on the watch"]].filter(([, v]) => v) as [k, v]}
          <span class="k">{k}</span><span>{v}</span>
        {/each}
      </div>
      {#if mapHint(o)}<p class="small muted">{mapHint(o)}</p>{/if}
    </div>
  {/if}
{/snippet}

<style>
  /* No border of its own: Windows 11 draws the rounded corners and the 1 px border of the window, as for Explorer. */
  .frame { height: 100%; display: flex; flex-direction: column; }
  .titlebar { height: 32px; flex: none; display: flex; align-items: center; background: var(--title); border-bottom: 1px solid var(--line); }
  .titlebar .app { display: flex; align-items: center; gap: 8px; padding: 0 10px; color: var(--strong); font-size: 12px; white-space: nowrap; }
  .center { flex: 1; display: flex; justify-content: center; min-width: 0; padding: 0 8px; }
  .caps { display: flex; height: 32px; }
  .caps button { width: 46px; border: 0; background: transparent; display: grid; place-items: center; cursor: default; }
  .caps button:hover { background: #2d2d2d; }
  .caps button.close:hover { background: #c42b1c; color: #fff; }

  .devices { flex: none; display: flex; flex-wrap: wrap; gap: 8px; padding: 12px; background: var(--side); border-bottom: 1px solid var(--line); }
  .devwrap { flex: 1 1 0; min-width: 0; display: flex; position: relative; }
  .devwrap > .dev { flex: 1; }
  /* No padding: a button's default padding pushed the icon off the middle of its highlight. */
  .forget { position: absolute; top: 4px; right: 4px; display: grid; place-items: center; width: 20px; height: 20px; padding: 0; border: 0; border-radius: 4px; background: transparent; color: var(--muted); opacity: 0; cursor: pointer; }
  .devwrap:hover .forget, .forget:focus-visible { opacity: 1; }
  .forget:hover { background: var(--hover); color: var(--text); }
  .dev { flex: 1 1 0; min-width: 0; display: flex; gap: 10px; align-items: center; text-align: left; padding: 8px 10px; border: 1px solid var(--line-2); border-radius: 6px; background: var(--panel); cursor: pointer; }
  .dev:hover { background: var(--hover); }
  .dev.sel { border-color: var(--accent); box-shadow: inset 0 0 0 1px var(--accent); }
  .dev.off { opacity: 0.55; cursor: default; }
  .devicon { color: var(--muted); display: grid; }
  .dev.sel .devicon { color: var(--accent-2); }
  .dtext { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .name { color: var(--strong); font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { color: var(--muted); font-size: 12px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .bar { display: block; height: 3px; background: var(--line-2); border-radius: 2px; margin-top: 4px; }
  .bar i { display: block; height: 100%; background: var(--accent-2); border-radius: 2px; }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--ok); display: inline-block; }
  .empty { color: var(--muted); padding: 6px 2px; }
  .infocard { flex: 1 0 100%; padding: 6px 10px; border: 1px dashed var(--line-2); border-radius: 6px; color: var(--text); font-size: 12px; line-height: 1.5; }
  .infocard strong { color: var(--accent-2); font-weight: 600; }
  .infocard .muted { display: block; }

  .tabs { flex: none; display: flex; padding: 0 6px; border-bottom: 1px solid var(--line); background: var(--bg); overflow-x: auto; scrollbar-width: none; }
  .tabs button { display: flex; align-items: center; gap: 5px; padding: 8px 7px; border: 0; border-bottom: 2px solid transparent; background: transparent; color: var(--muted); font-size: 12px; cursor: pointer; white-space: nowrap; }
  .tabs button:hover { color: var(--text); }
  .tabs button.on { color: var(--strong); border-bottom-color: var(--accent); }
  .n { font-size: 10px; padding: 0 5px; border-radius: 8px; background: var(--accent); color: #fff; font-weight: 600; }
  .n.grey { background: var(--line-2); color: var(--text); }
  @media (max-width: 620px) { .tabs button :global(svg) { display: none; } .tabs button { padding: 8px 6px; } }

  main { flex: 1; min-height: 0; overflow: auto; padding: 12px; }
  .content { max-width: 760px; margin: 0 auto; display: flex; flex-direction: column; gap: 10px; }
  .welcome { height: 100%; display: grid; place-content: center; justify-items: center; color: var(--muted); }
  .grid { display: grid; grid-template-columns: repeat(2, 1fr); gap: 8px; }
  @media (min-width: 900px) { .grid { grid-template-columns: repeat(3, 1fr); } }
  .tile { text-align: left; background: var(--panel); border: 1px solid var(--line-2); border-radius: 6px; padding: 12px 14px; display: flex; flex-direction: column; gap: 4px; cursor: pointer; min-width: 0; }
  .tile:hover { background: var(--hover); }
  .tile h3 { margin: 0 0 2px; font-size: 13px; color: var(--strong); display: flex; align-items: center; gap: 8px; font-weight: 600; }
  .tile .big { font-size: 17px; color: var(--strong); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tile .big.muted { color: var(--muted); }
  .tile .big.ok { color: var(--ok); }
  .tile .sub { color: var(--muted); font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .badge { font-size: 11px; padding: 0 6px; border-radius: 10px; background: var(--accent); color: #fff; margin-left: auto; }
  .badge.grey { background: var(--line-2); color: var(--text); }

  .sect { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 6px 8px; margin-top: 4px; }
  .sect h2 { margin: 0; white-space: nowrap; font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted); font-weight: 600; }
  .actions { display: flex; gap: 6px; }
  .list { border: 1px solid var(--line-2); border-radius: 6px; overflow: hidden; }
  .row, .row2 { display: flex; gap: 10px; align-items: center; padding: 8px 10px; border-bottom: 1px solid var(--line); background: var(--panel); }
  .row2 { justify-content: space-between; }
  .row:last-child, .row2:last-child { border-bottom: 0; }
  .row > span { color: var(--muted); display: grid; }
  .row > span.accent { color: var(--accent-2); }
  .grow { flex: 1; min-width: 0; }
  .t { color: var(--strong); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .s { color: var(--muted); font-size: 12px; overflow: hidden; text-overflow: ellipsis; }
  .chips { margin-top: 4px; display: flex; gap: 4px; }
  .row .btns, .row2 .btns { display: flex; flex-direction: row; align-items: center; gap: 6px; flex-shrink: 0; }
  .folder { display: flex; gap: 8px; align-items: center; padding: 6px 8px 6px 10px; border: 1px dashed var(--line-2); border-radius: 6px; color: var(--muted); font-size: 12px; }
  .folder .path { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; direction: rtl; text-align: left; }
  .iconbtn { border: 0; background: transparent; color: var(--muted); width: 22px; height: 22px; display: grid; place-items: center; border-radius: 4px; cursor: pointer; }
  .iconbtn:hover { background: var(--hover); color: var(--text); }
  .emptybox { padding: 10px 12px; border: 1px dashed var(--line-2); border-radius: 6px; color: var(--muted); font-size: 12px; }
  .emptybox.ok { color: var(--ok); border-color: #2f6b45; }
  .emptybox.warnbox { color: var(--warn); border-color: #6b5b00; }
  .errorbox { padding: 10px 12px; border: 1px solid var(--bad); border-radius: 6px; user-select: text; }
  .errorbox strong { color: var(--bad); }
  .small { font-size: 12px; }
  .seg { display: flex; align-items: center; gap: 8px; }
  .seg button { border: 1px solid var(--line-2); background: transparent; color: var(--muted); padding: 3px 10px; border-radius: 4px; font-size: 12px; cursor: pointer; }
  .seg button.on { background: #04395e; border-color: var(--accent); color: var(--strong); }
  .pick { cursor: pointer; }
  .subhead { margin: 6px 0 -2px; font-size: 12px; font-weight: 600; color: var(--text); }
  .scrim { position: fixed; inset: 0; z-index: 50; display: grid; place-items: center; padding: 16px; background: rgba(0, 0, 0, 0.55); }
  .dialog { width: min(400px, 100%); background: var(--panel, var(--bg)); border: 1px solid var(--line-2); border-radius: 8px; padding: 16px; box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5); }
  .dialog h3 { margin: 0 0 8px; font-size: 14px; font-weight: 600; color: var(--text); }
  .dialog p { margin: 0 0 16px; font-size: 13px; line-height: 1.5; color: var(--text); }
  .tracks { padding: 4px 12px 8px 40px; border-top: 1px solid var(--line); display: grid; gap: 2px; font-size: 12px; }
  .trow { display: flex; align-items: center; gap: 8px; min-height: 24px; }
  .trow .num { width: 20px; color: var(--muted); text-align: right; }
  .trow .grow { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .trow.gone .grow { color: var(--muted); }
  .dialog .dlginput { margin: 0 0 16px; }
  .dialog .actions { display: flex; justify-content: flex-end; gap: 8px; }
  .btn.danger { background: #a1260d; border-color: #a1260d; color: #fff; }
  .btn.danger:hover { background: #c42b1c; }
  .linkish { all: unset; cursor: pointer; flex: 1; min-width: 0; }
  .linkish:hover .t { text-decoration: underline; }
  .linkish:focus-visible { outline: 1px solid var(--accent); outline-offset: 2px; }
  .mapinfo { padding: 8px 12px 12px 42px; border-top: 1px solid var(--line); display: grid; grid-template-columns: 120px 1fr; gap: 8px 12px; align-items: start; }
  .mapinfo .thumb { grid-column: 1; flex: none; }
  .mapinfo .thumb.big { grid-column: 1 / -1; }
  .mapinfo img { display: block; width: 100%; border-radius: 4px; border: 1px solid var(--line-2); }
  .mapinfo .facts { grid-column: 2; display: grid; grid-template-columns: auto 1fr; gap: 2px 10px; font-size: 12px; min-width: 0; overflow-wrap: anywhere; }
  .mapinfo p { grid-column: 1 / -1; margin: 0; }
  .mapinfo .k { color: var(--muted); }
  .keyinput { width: 100%; margin-top: 4px; background: var(--bg); color: var(--text); border: 1px solid var(--line-2); border-radius: 4px; padding: 3px 6px; }
  .fold { align-self: flex-start; border: 0; background: transparent; color: var(--muted); font-size: 12px; cursor: pointer; padding: 2px 0; }
  .fold:hover { color: var(--text); }
  .pendingbar { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 8px 10px; border: 1px solid #6b5b00; border-radius: 6px; color: var(--warn); font-size: 12px; }
  .pick input { accent-color: var(--accent); }

  .output { flex: none; height: 150px; display: flex; flex-direction: column; border-top: 1px solid var(--line); background: var(--side); }
  .ohead { display: flex; justify-content: space-between; align-items: center; padding: 2px 6px 0 12px; font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--strong); }
  .prog { height: 2px; background: var(--line-2); margin: 2px 12px; }
  .prog i { display: block; height: 100%; background: var(--accent-2); transition: width 0.2s; }
  .prog i.ind { opacity: 0.4; }
  .lines { flex: 1; overflow: auto; padding: 2px 12px 6px; color: var(--muted); font-size: 11px; line-height: 1.6; user-select: text; }
  .lines .err { color: var(--bad); }

  .status { height: 22px; flex: none; display: flex; align-items: center; justify-content: space-between; background: var(--side); border-top: 1px solid var(--line); color: var(--muted); font-size: 12px; }
  .status .l, .status .r { display: flex; align-items: center; gap: 4px; height: 100%; min-width: 0; }
  .status .l > span:not(.acc) { padding: 0 6px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .acc { background: var(--accent); color: #fff; height: 100%; display: flex; align-items: center; padding: 0 8px; white-space: nowrap; }
  .acc.idle { background: var(--line-2); color: var(--text); }
  .sbtn { height: 100%; border: 0; background: transparent; color: var(--muted); display: flex; align-items: center; padding: 0 6px; cursor: pointer; white-space: nowrap; }
  .sbtn:hover, .sbtn.on { background: var(--hover); color: var(--text); }
</style>

<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";

  let devices = $state({ watches: [], garmin_mode: 0 });
  let selected = $state(null);
  let info = $state(null);
  let tab = $state("updates");
  let rows = $state(null);
  let checking = $state(false);
  let busy = $state(null); // { job, stage, part, done, total, message }
  let log = $state([]);
  let error = $state("");
  let settings = $state({});
  let dataDir = $state("");
  let showAll = $state(false);

  const fmtSize = (b) =>
    b == null ? "" : b >= 1e9 ? (b / 1e9).toFixed(1) + " GB" : b >= 1e6 ? (b / 1e6).toFixed(1) + " MB" : (b / 1e3).toFixed(0) + " kB";

  let updatesOnly = $derived(rows ? rows.filter((r) => r.action === "Update") : []);
  let shown = $derived(rows ? (showAll ? rows : updatesOnly) : []);
  let downloadSize = $derived(updatesOnly.reduce((a, r) => a + r.size, 0));

  async function refresh() {
    try {
      devices = await invoke("devices");
      if (!devices.watches.find((w) => w.id === selected)) select(devices.watches[0]?.id ?? null);
    } catch (e) {
      error = String(e);
    }
  }

  async function select(id) {
    selected = id;
    info = null;
    rows = null;
    if (!id) return;
    try {
      info = await invoke("device_info", { id });
    } catch (e) {
      error = String(e);
    }
  }

  async function check() {
    checking = true;
    error = "";
    try {
      rows = await invoke("check_updates", { id: selected });
    } catch (e) {
      error = String(e);
    }
    checking = false;
  }

  async function installAll() {
    error = "";
    log = [];
    busy = { job: "install", stage: "start", part: "", done: 0, total: 1, message: "" };
    try {
      await invoke("install", { id: selected, parts: updatesOnly.map((r) => r.part) });
      await check();
    } catch (e) {
      error = String(e);
    }
    busy = null;
  }

  async function chooseFolder() {
    const f = await open({ directory: true, defaultPath: settings.backup_folder ?? undefined });
    if (f) {
      settings = { ...settings, backup_folder: f };
      await invoke("set_settings", { settings });
    }
  }

  async function runBackup(systemOnly) {
    if (!settings.backup_folder) await chooseFolder();
    if (!settings.backup_folder) return;
    error = "";
    log = [];
    busy = { job: "backup", stage: "start", part: "", done: 0, total: 0, message: "" };
    try {
      const out = await invoke("backup", { id: selected, folder: settings.backup_folder, systemOnly });
      log = [...log, "Saved to " + out];
    } catch (e) {
      error = String(e);
    }
    busy = null;
  }

  $effect(() => {
    (async () => {
      try {
        dataDir = await invoke("data_dir");
      } catch (e) {
        error = "Settings cannot be saved: " + e;
      }
      settings = await invoke("get_settings");
      await refresh();
    })();
    const un1 = listen("devices", (e) => {
      devices = e.payload;
      if (!devices.watches.find((w) => w.id === selected)) select(devices.watches[0]?.id ?? null);
    });
    const un2 = listen("progress", (e) => {
      const p = e.payload;
      busy = p;
      if (p.stage === "installed") log = [...log, "Installed " + p.part];
      if (p.stage === "error") log = [...log, p.message];
      if (p.stage === "done" && p.message) log = [...log, p.message];
    });
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
    };
  });
</script>

<div class="shell">
  <aside>
    <div class="brand">
      <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><circle cx="12" cy="12" r="7" fill="var(--accent)" /><path d="M12 8v4h3" stroke="#fff" stroke-width="1.6" fill="none" stroke-linecap="round" /></svg>
      GarminSync
    </div>
    <div class="section-title">Watches</div>
    {#each devices.watches as w (w.id)}
      <button class="device" class:active={w.id === selected && tab !== "settings"} onclick={() => { if (tab === "settings") tab = "updates"; if (w.id !== selected) select(w.id); }}>
        <span class="dot"></span>
        <span class="dname">{w.name}</span>
      </button>
    {:else}
      <div class="empty muted">Connect a watch with its USB cable.</div>
    {/each}
    {#if devices.garmin_mode > 0}
      <div class="hint">
        <strong>A watch is in Garmin USB mode.</strong>
        Accept the MTP prompt on the watch, or set Settings › System › USB Mode to MTP.
      </div>
    {/if}
    <div class="grow"></div>
    <button class="navlink" class:active={tab === "settings"} onclick={() => (tab = "settings")}>Settings</button>
  </aside>

  <main>
    {#if tab === "settings"}
      <h1>Settings</h1>
      <div class="card">
        <div class="field">
          <div>Backup folder</div>
          <div><span class="mono">{settings.backup_folder ?? "not chosen"}</span> <button class="btn" onclick={chooseFolder}>Change</button></div>
        </div>
        <div class="field">
          <div>Settings and downloads</div>
          <div class="mono">{dataDir}</div>
        </div>
        <p class="muted small">GarminSync is portable: everything it keeps is in that folder next to the program. Copy the folder to move it.</p>
      </div>
    {:else if !selected}
      <div class="welcome">
        <h1>No watch connected</h1>
        <p class="muted">Plug in a Garmin watch. It appears here as soon as Windows sees it.</p>
      </div>
    {:else}
      <header class="watch">
        <div>
          <h1>{info?.description ?? devices.watches.find((w) => w.id === selected)?.name}</h1>
          <div class="muted">
            {#if info}Software {info.software} · {info.part_number} · {info.parts} installed parts{:else}Reading the watch…{/if}
          </div>
        </div>
        {#if info?.capacity}
          <div class="storage">
            <div class="bar"><div style="width:{(100 * (info.capacity - info.free)) / info.capacity}%"></div></div>
            <div class="muted small">{fmtSize(info.capacity - info.free)} used of {fmtSize(info.capacity)}</div>
          </div>
        {/if}
      </header>

      <nav class="tabs">
        {#each [["updates", "Updates"], ["backup", "Backup"], ["sync", "Activity sync"], ["maps", "Maps"]] as [t, label]}
          <button class:on={tab === t} onclick={() => (tab = t)}>{label}</button>
        {/each}
      </nav>

      {#if tab === "updates"}
        <div class="card">
          <div class="row">
            <div>
              {#if rows === null}
                <strong>Software and content updates</strong>
                <div class="muted">Asks Garmin's update service what is newer than what the watch has.</div>
              {:else if updatesOnly.length === 0}
                <strong class="ok">Everything is up to date</strong>
                <div class="muted">{rows.length} parts checked.</div>
              {:else}
                <strong>{updatesOnly.length} update{updatesOnly.length > 1 ? "s" : ""} available</strong>
                <div class="muted">{fmtSize(downloadSize)} to download.</div>
              {/if}
            </div>
            <div class="actions">
              <button class="btn" disabled={checking || busy} onclick={check}>{checking ? "Checking…" : "Check for updates"}</button>
              {#if updatesOnly.length > 0}
                <button class="btn primary" disabled={busy} onclick={installAll}>Install</button>
              {/if}
            </div>
          </div>
          {#if rows}
            <label class="small muted"><input type="checkbox" bind:checked={showAll} /> Show all parts</label>
            <table>
              <thead><tr><th>Part</th><th>On the watch</th><th>Offered</th><th>Size</th><th></th></tr></thead>
              <tbody>
                {#each shown as r (r.part)}
                  <tr>
                    <td><div>{r.description}</div><div class="muted mono">{r.part}</div></td>
                    <td class="mono">{r.installed ?? "–"}</td>
                    <td class="mono">{r.offered ?? "–"}</td>
                    <td class="mono">{fmtSize(r.size)}</td>
                    <td><span class="pill {r.action}">{r.action === "Update" ? "Update" : r.action === "NotInstalled" ? "Not installed" : "Current"}</span></td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        </div>
      {:else if tab === "backup"}
        <div class="card">
          <strong>Back up the watch</strong>
          <p class="muted">Copies files from the watch into <span class="mono">{settings.backup_folder ?? "a folder you choose"}</span>, with a manifest of every file's properties. Nothing on the watch changes.</p>
          <div class="actions">
            <button class="btn primary" disabled={busy} onclick={() => runBackup(true)}>System backup</button>
            <button class="btn" disabled={busy} onclick={() => runBackup(false)}>Everything</button>
            <button class="btn" onclick={chooseFolder}>Choose folder…</button>
          </div>
          <p class="muted small">System backup: settings, logs and Garmin's own files; no music, maps, activities or health data. Everything: all of it, which can take an hour or more.</p>
        </div>
      {:else}
        <div class="card">
          <strong>{tab === "sync" ? "Activity sync" : "Maps"}</strong>
          <p class="muted">Coming in a later version.</p>
        </div>
      {/if}
    {/if}

    {#if busy}
      <div class="card progress">
        <div class="row">
          <strong>
            {#if busy.job === "install"}{busy.stage === "download" ? "Downloading" : busy.stage === "transfer" ? "Copying to the watch" : "Installing"} {busy.part}
            {:else}Backing up: {busy.done} files{/if}
          </strong>
          {#if busy.total > 0}<span class="mono muted">{fmtSize(busy.done)} / {fmtSize(busy.total)}</span>{/if}
        </div>
        <div class="bar"><div style="width:{busy.total > 0 ? (100 * busy.done) / busy.total : 100}%" class:indeterminate={!busy.total}></div></div>
        {#if busy.job === "backup" && busy.message}<div class="muted mono small ellipsis">{busy.message}</div>{/if}
      </div>
    {/if}
    {#if log.length}
      <div class="card log">{#each log as l}<div>{l}</div>{/each}</div>
    {/if}
    {#if error}
      <div class="card error"><strong>Something went wrong</strong><div class="mono">{error}</div></div>
    {/if}
  </main>
</div>

<style>
  .shell { display: grid; grid-template-columns: 260px 1fr; height: 100%; }
  aside { background: var(--panel); border-right: 1px solid var(--line); padding: 18px 14px; display: flex; flex-direction: column; gap: 6px; }
  .brand { display: flex; align-items: center; gap: 8px; font-weight: 700; font-size: 16px; margin: 0 6px 18px; }
  .section-title { font-size: 11px; text-transform: uppercase; letter-spacing: 0.08em; color: var(--muted); margin: 4px 8px; }
  .device, .navlink { display: flex; align-items: center; gap: 10px; width: 100%; text-align: left; border: 0; background: transparent; color: var(--text); padding: 9px 10px; border-radius: 8px; cursor: pointer; }
  .device:hover, .navlink:hover { background: var(--panel-2); }
  .device.active, .navlink.active { background: var(--panel-2); font-weight: 600; }
  .dot { width: 8px; height: 8px; border-radius: 50%; background: var(--ok); flex: none; }
  .dname { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .empty { padding: 8px 10px; }
  .hint { margin-top: 10px; padding: 10px 12px; border-radius: 8px; background: color-mix(in srgb, var(--warn) 14%, transparent); font-size: 12.5px; line-height: 1.45; }
  .hint strong { display: block; }
  .grow { flex: 1; }
  main { padding: 26px 32px; overflow: auto; display: flex; flex-direction: column; gap: 16px; }
  h1 { font-size: 22px; margin: 0 0 4px; font-weight: 650; }
  .welcome { margin: auto; text-align: center; }
  header.watch { display: flex; justify-content: space-between; align-items: flex-end; gap: 24px; }
  .storage { width: 240px; }
  .bar { height: 6px; background: var(--panel-2); border-radius: 3px; overflow: hidden; margin-bottom: 6px; }
  .bar div { height: 100%; background: var(--accent); border-radius: 3px; transition: width 0.2s; }
  .bar div.indeterminate { opacity: 0.5; }
  .tabs { display: flex; gap: 4px; border-bottom: 1px solid var(--line); }
  .tabs button { border: 0; background: transparent; color: var(--muted); padding: 9px 14px; cursor: pointer; border-bottom: 2px solid transparent; margin-bottom: -1px; }
  .tabs button.on { color: var(--text); border-bottom-color: var(--accent); font-weight: 600; }
  .card { background: var(--panel); border: 1px solid var(--line); border-radius: var(--radius); padding: 18px 20px; box-shadow: var(--shadow); display: flex; flex-direction: column; gap: 10px; }
  .row { display: flex; justify-content: space-between; align-items: center; gap: 16px; }
  .actions { display: flex; gap: 8px; flex-wrap: wrap; }
  .ok { color: var(--ok); }
  table { width: 100%; border-collapse: collapse; }
  th { text-align: left; font-weight: 500; color: var(--muted); font-size: 12px; padding: 6px 8px; border-bottom: 1px solid var(--line); }
  td { padding: 8px; border-bottom: 1px solid var(--line); vertical-align: top; }
  tr:last-child td { border-bottom: 0; }
  .pill { font-size: 12px; padding: 2px 8px; border-radius: 999px; background: var(--panel-2); color: var(--muted); white-space: nowrap; }
  .pill.Update { background: color-mix(in srgb, var(--accent) 18%, transparent); color: var(--accent); }
  .small { font-size: 12.5px; }
  .field { display: grid; grid-template-columns: 200px 1fr; align-items: center; gap: 12px; padding: 6px 0; }
  .log { font-size: 13px; gap: 2px; }
  .error { border-color: var(--bad); }
  .error strong { color: var(--bad); }
  .ellipsis { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>

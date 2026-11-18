# Features

One row per feature, with the issue and branch it came from.

| Feature | State | Issue | Branch |
|---|---|---|---|
| Update check against Garmin's update service, part by part | done, tested on a fenix 9 Pro (6.74, 184 parts) | #1 | feat/1-updates-backup-app |
| Install of newer parts (MD5 checked download, safe replace on the watch) | done, write path tested on a fenix 9 Pro; no update was pending to install | #1 | feat/1-updates-backup-app |
| Firmware download without the watch (`fetch`) | done, fenix 9 Pro 6.74 bundle | #1 | feat/1-updates-backup-app |
| Backup over MTP, full or Garmin system files only, with a manifest of every file's properties | done, fenix 9 Pro | #1 | feat/1-updates-backup-app |
| Portable app (GarminSyncData next to the exe, WebView2 profile included) | done, checked on Windows 11 | #1 | feat/1-updates-backup-app |
| Device list from Windows notifications, hint for watches in Garmin USB mode | done; crash on every device change fixed, tested with replugs (`GarminSync-cli watch`) | #1, #2 | feat/1-updates-backup-app, fix/2-device-change-crash |
| New layout: narrow frameless window (VS Code Dark Modern), watches on top, Overview tiles and tabs, status bar with output panel | done, screenshots at 520x820; desktop check pending | #3 | feat/3-layout |
| Connect IQ apps from folders (.prg, .iq), fit for the watch, install into GARMIN/Apps | done, matching tested on a fenix 9 Pro; install pending | #4 | feat/3-layout |
| One watch session at a time (named mutex), no ERROR_BUSY when the app reads the watch for several things at once | done, 9 of 9 parallel reads on a fenix 9 Pro | #5 | fix/5-device-busy |
| Window opens on the monitor with the cursor, at its last place on its monitor (kept in settings.json) | done; desktop check pending | #6 | feat/6-window-place |
| Music | planned | | |
| Activity sync with Garmin Connect | planned | | |
| Map updates | planned | | |
| fenix 6 Pro | not tested yet | | |

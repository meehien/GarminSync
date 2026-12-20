# Features

One row per feature, with the issue and branch it came from.

| Feature | State | Issue | Branch |
|---|---|---|---|
| Update check against Garmin's update service | done, tested on a fenix 9 Pro (6.74, 184 parts); since #18 the service of Express 7.29 decides what is newer | #1 | feat/1-updates-backup-app |
| Install of newer parts (MD5 checked download, safe replace on the watch) | done, write path tested on a fenix 9 Pro; no update was pending to install | #1 | feat/1-updates-backup-app |
| Firmware download without the watch (`fetch`) | done, fenix 9 Pro 6.74 bundle | #1 | feat/1-updates-backup-app |
| Backup over MTP, full or Garmin system files only, with a manifest of every file's properties | done, fenix 9 Pro | #1 | feat/1-updates-backup-app |
| Portable app (GarminSyncData next to the exe, WebView2 profile included) | done, checked on Windows 11 | #1 | feat/1-updates-backup-app |
| Device list from Windows notifications, a note while a watch passes through Garmin USB mode | done; crash on every device change fixed, tested with replugs (`GarminSync-cli watch`); note reworded | #1, #2, #15 | feat/1-updates-backup-app, fix/2-device-change-crash, fix/15-garmin-mode-message |
| New layout: narrow frameless window (VS Code Dark Modern), watches on top, Overview tiles and tabs, status bar with output panel | done, screenshots at 520x820; desktop check pending | #3 | feat/3-layout |
| Connect IQ apps from folders (.prg, .iq), fit for the watch, install into GARMIN/Apps | done; installed ClassicAnalog.prg on a fenix 9 Pro | #4 | feat/3-layout |
| One watch session at a time (named mutex), no ERROR_BUSY when the app reads the watch for several things at once | done, 9 of 9 parallel reads on a fenix 9 Pro | #5 | fix/5-device-busy |
| Window opens on the monitor with the cursor, at its last place on its monitor (kept in settings.json) | done, confirmed on the desktop | #6 | feat/6-window-place |
| Apps installed on the watch (from GARMIN/Apps/OUT.BIN) | done, tested with a fenix 9 Pro's OUT.BIN | #7 | feat/7-device-content |
| Remove installed Connect IQ apps (keep list in GARMIN/Apps/IN.BIN) | done; same 227 entries as Express's IN.BIN for one removal, watch removed the app | #10 | feat/10-remove-apps |
| The watch's whole app list as in Express; built-ins taken out of the menus or put back; cancel pending changes | done; same IN.BIN entries as Express for Nutrition; desktop check pending | #11 | feat/11-full-app-list |
| Apps found in all sub-folders of an app folder (stops after 50000 entries or 12 levels), already installed apps shown as Installed | done, unit tests; desktop check pending | #14 | feat/13-app-order |
| Restore the order of apps and glances from an older OUT.BIN (CLI restore-order) | done; the fenix 9 Pro took the restored glance order | #13 | feat/13-app-order |
| Update offered when the build in an app folder differs from the installed one (MD5 recorded at install, else the size in OUT.BIN) | done, unit test with a real .iq; desktop check pending | #16 | feat/16-app-update |
| Music: list, add files and folders, remove | done; copying needs a desktop check | #7 | feat/7-device-content |
| Maps: list with names from the .img header, add and remove the user's own maps | done; Garmin map updates planned | #7 | feat/7-device-content |
| Activities: list with FIT summaries, save to a folder (also on connect), send courses and workouts | done; Garmin Connect upload planned | #7 | feat/7-device-content |
| App icon in the spirit of Garmin's delta, settings cog | done | #8 | feat/7-device-content |
| `GarminSync-cli put FILE DIR`: any file into a folder on the watch, safe replace (e.g. an app's settings into GARMIN/Apps/SETTINGS) | done; put, replace, read back and delete tested on a fenix 9 Pro | #12 | feat/12-put |
| Garmin's service keys in Settings (garmin-keys.json in GarminSyncData), imported from an installed Garmin Express or typed in; `GarminSync-cli import-keys`, `keys` | done; import checked with Express 7.29.1 | #17 | feat/17-garmin-keys |
| One Updates tab: software (device-software/v1/updates) and universal maps (update, add, reinstall with activation and unlocks); the CLI `check`/`update` the same | done; check verified live for a fenix 9 Pro (3 Etyp updates, 18 maps to add, 11 installed); Etyp updates and a map installed on the fenix 9 Pro | #18 | feat/18-updates-tab |
| No filter box in the title bar (the lists are short) | done | #19 | fix/19-filter-box |
| After an install or map removal the item shows "applied at disconnect" (the watch updates GarminDevice.xml only then); Apps badges count app updates only; errors name the action and the WPD step | done | #20 | fix/20-install-state |
| Maps tab: Garmin maps with update and remove (removable ones only, as Express), maps to add, own .img files | done; maps installed and removed on the fenix 9 Pro | #21 | fix/20-install-state |
| GarminDevice.xml read once per connection (the watch rewrites it after connect, a read during that fails); parts the XML leaves out count as current when the file on the watch has Garmin's size and MD5 | done; check with the short XML gives 0 updates on a fenix 9 Pro | #22 | fix/22-device-xml |
| Garmin sign-in in its own window (SSO ticket -> Connect OAuth1 token, DPAPI in GarminSyncData); Connect IQ store app updates through the device message queue; registration asked each time | sign-in works (ticket from sso.garmin.com/sso/embed); app update not run yet | #23 | feat/23-sign-in |
| Map details: type, region, version, size, files, data source, coverage picture (cached) | done in the UI mock | #24 | feat/23-sign-in |
| Busy state cleared after a map removal; reads that fail while the watch is busy after connecting run again when their tab is opened; account name instead of the Connect GUID | done | #25 | fix/25-busy-state |
| Files the installed maps need are checked at every check; missing ones (the watch deletes a removed map's files at disconnect, shared ones too) go back by themselves once each; Maps tab and remove dialog say what removal touches | done in the UI mock; on the watch DA69900.sid was put back by hand with the CLI | #26 | feat/26-map-files |
| Questions in a dialog of the app (dark, red button for removals) instead of Windows message boxes | done | #27 | fix/27-dialogs |
| Restore saved activities to the watch (GARMIN/NewFiles, FIT type 4 only, once per watch) | built; not run on the watch yet | #28 | feat/28-activities-connect |
| Connect status per activity (matchesByDeviceId), upload to the FIT_TYPE_4 upload places; store apps checked shown in Updates; CLI connect-status | built; account read works, rest not run with the watch yet | #29 | feat/28-activities-connect |
| Music playlists (.m3u8 as Express writes them): list, make from ticked tracks, add, reorder, remove, rename, delete | done in the UI mock; not run on the watch yet | #30 | feat/30-playlists |
| Builds matched to the watch by part number through a device table (SDK device files + the Connect IQ store list, cached), shown with the device name; unknown ids are not guessed | done; Authenticator, ClassicAnalog and Home match the fenix 9 Pro exactly | #31 | fix/31-device-names |
| Removing a Connect IQ app deletes its file in the hidden GARMIN/Apps/Media (Garmin vendor operation 0x9002) before IN.BIN, as Express does; CLI ls-id | done; Authenticator removed on the fenix 9 Pro | #32 | fix/32-remove-app-file |
| Drag apps, glances and activities into the order of the watch's menus (IN.BIN order, applied at disconnect; arrow keys on the handle); CLI installed --all | taken out again in #37 (the watch keeps its own order, Settings included); CLI installed --all stays | #33 | feat/33-menu-order |
| Glances have Hide and Show (not-in-menu flag); a Connect IQ app is removed only from its app row | done in the UI mock; Hide of a Connect IQ glance not run on the watch yet | #34 | fix/34-glance-hide |
| Music providers (e.g. Amazon Music) can be removed; an app whose file is gone shows as removed at the next disconnect | done; not run on the watch for a music provider yet | #35 | fix/35-remove-music-provider |
| Apps, glances and activities are listed only when they are in a menu; the rest (Connect IQ apps included) under Not in the menus, a Connect IQ app there with Add and Remove | done in the UI mock (view apps-hidden) | #36 | fix/36-drawer-list |
| No order is set from GarminSync: the Apps tab says the order of the menus is set on the watch or in Garmin Connect (real-time settings over Bluetooth) | done in the UI mock | #37 | fix/37-no-drag-order |
| fenix 6 Pro Solar (software 28.02) | connected over MTP: XML read, update check (Time Zone Map 41.00 -> 43.00), installs need #38; its maps come from the older map service, supported since #41 | #38, #41 | |
| A folder the watch hides (the Media folder of the apps) is found with the vendor listing before it would be created, so app updates write into it | done; Media found by the vendor listing on the fenix 6 Pro Solar, where the normal one leaves it out | #38 | fix/38-hidden-folder |
| Errors can be selected in the red box and are red lines in the output | done in the UI mock (view error) | #39 | fix/39-copy-errors |
| The title bar logo and every icon size show the same mark (tile, shaded triangle, sync ring from 24 px) | done | #40 | fix/40-icon-match |
| Maps of Garmin's older map service (LegacyRmu, or UniversalDetect without PreProgrammedNamedMaps): updates listed in Updates and Maps, installed as Express does (download, activate, delete the replaced files, write map, additions, unlocks, .express) | done; on the fenix 6 Pro Solar the Ski Map, the three CourseView maps and TopoActive Europe installed, its XML lists every file with the new version (also gmaprda1.img and gmaprda2.img) and the service offers no updates any more | #41 | feat/41-legacy-maps |
| One progress bar for the whole install (files added up per phase, item i of n in the status bar) | done in the UI mock (view progress) | #42 | fix/42-install-progress |
| Watches can be removed from the list (x on each card, asked first); a connected one stays off until it is plugged in again | done in the UI mock (view forget) | #43 | feat/43-forget-watch |
| `GarminSync-cli bench-write`: write speed to the watch per Write size | done; fenix 6 Pro Solar 9.4 MB/s for 64 KiB to 4 MiB alike (the watch's limit) | #44 | fix/44-write-speed |
| Restore every saved activity the watch does not have with one button (also matched by time_created, for activities from another watch) | done in the UI mock (view restore-all); not run on a watch yet | #45 | feat/45-restore-all |
| Courses and workouts of the watch saved into Courses and Workouts in the activity folder (FIT types 6 and 5 out of the watch), Send opens there | done in the UI mock (view fit-save); not run on a watch yet | #46 | feat/46-save-courses |
| Watches that connect as a USB drive (WPD volume with ven_garmin, e.g. the Venu Sq): listed by product name, update check; installs check the space first; watches without map data types say they have no maps | done; Venu Sq 2.70: check offers 5.10 and the Time Zone Map, the install stops on the 0.5 MB free | #47 | feat/47-usb-drive-watches |
| Delete activities from the watch (one, or all), asked first with how many are not saved; dates with the year when it is not this one | done in the UI mock (view delete-activities); not run on a watch yet | #48 | feat/48-delete-activities |
| A failing map service leaves the maps out of the check (note in Updates, Maps and the CLI), not the software; watches without map data types are not asked | done; Venu Sq check without the map service | #49 | fix/49-map-service-error |
| Each update has its own Install (Put back for a missing file, Reinstall), the top button installs all | done in the UI mock (view install-one) | #50 | feat/50-install-one |
| Registration asked only for Connect IQ updates (their own Register button); Install all leaves them out while the watch is not registered | done in the UI mock (view register) | #51 | fix/51-registration |
| Window corners and border from Windows 11 (no border of the page), dark theme for the dark border of Explorer | done; not seen on the desktop yet | #52 | fix/52-window-border |
| The x of a watch card in the middle of its highlight (no button padding) | done; measured in the UI (offset 2 px before, 0 now) | #53 | fix/53-forget-x |
| Busy update services (502-504) asked again up to 3 times; without unit info the software is still checked; a failed check clears the old result | done; unit test, fenix 9 Pro check | #54 | fix/54-busy-service |
| macOS app for Apple Silicon: MTP over USB (libusb built in, data phases sent as WPD sends them), files in ~/Library, sign-in in the Keychain, the look of a Mac app, built in Podman on the Mac with a .dmg | done; list, read, hidden folders, write, replace, rename, delete and an MD5 checked 5 MB write tested on a fenix 9 Pro from a MacBook Air M1 (macOS 15), 15 to 17 MB/s | #55 | feat/55-macos |
| The Mac app says where it keeps its files (Application Support, Caches, Keychain) and has no Import from Garmin Express, which reads Express for Windows; the watch list says macOS | done in the UI mock (MAC=1, view settings) | #58 | fix/58-mac-texts |

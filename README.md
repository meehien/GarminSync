# GarminSync

GarminSync is an open source replacement for Garmin Express on Windows and macOS (Apple Silicon) which connects to Garmin watches over USB. It updates them (system software, maps and Connect IQ apps), backs them up, manages their apps, music and activities, and uploads the activities to Garmin Connect. On Windows it runs as a portable app so it does not need an installer. On the Mac it is a normal app in /Applications. A Garmin account is only needed for what goes through Garmin Connect, i.e. the activities there and the updates of apps from the Connect IQ store.

It works with watches that connect over MTP (e.g. the fenix 6 and the fenix 9) and on Windows also with the ones that connect as a USB drive (e.g. the Venu Sq), since Garmin uses the same update service and the same file layout for all of them.

## What it does

- Checks Garmin's update services for the software of the watch (system software, sub-chip firmware, voice packs etc.) and for its maps, and installs what is newer. Maps which are not on the watch can be added from the same list and anything on it can be installed again.
- Lists the apps, glances and activities of the watch, takes them out of its menus or puts them back, and removes Connect IQ apps. Apps can be installed from folders with `.prg` and `.iq` files. With a Garmin account the apps from the Connect IQ store are updated as well, for which the watch has to be registered to the account (GarminSync asks before it does this).
- Saves the activities of the watch to a folder (also by itself when the watch is connected) and deletes them from the watch. The saved ones can be restored, also on another watch.
- Shows which activities Garmin Connect has and uploads the others.
- Sends courses and workouts to the watch and saves the ones it has.
- Adds and removes music, playlists and your own maps (`.img`).
- Backs up the watch: either only Garmin's own files (settings, logs, update metadata) or everything on it.
- Downloads firmware packages without touching the watch, e.g. to keep a copy of a version.
- Shows the watches as soon as the system sees them (no polling).

FEATURES.md has the list of what GarminSync does.

## How it works

Garmin Express 7.29 sends the watch's own `GARMIN/GarminDevice.xml` to two services on `omt.garmin.com`: `api/device-software/v1/updates` for the software and `api/maps/universal/update` for the maps. Neither needs an account, which means anyone can check what is available for a given watch. The service decides what is newer than the watch from the part numbers and versions in the XML, so GarminSync shows what it says and does not compare versions itself. The one exception is a part which the watch left out of the XML: it counts as current if its file on the watch has the size and MD5 of Garmin's file. Each software entry has the target path on the watch and the download URL with its MD5. A map comes as a set of files with their MD5s. Before writing the files of a map GarminSync asks the service to activate it for the watch because the reply has the unlock files (`.gma`) the watch needs to show the map. The map hosts only serve a file with a download token which Express computes with a salt from its own code (see below). The software downloads work without it. The maps of older watches (e.g. the fenix 6 Pro) come from another service on the same server (`MapUpdateService`), which also activates them before they are written. All downloads come straight from Garmin's servers as with Express and are checked against the MD5 before they go on the watch.

On Windows the watch is reached through Windows Portable Devices (WPD), i.e. the MTP stack that comes with Windows, so no driver is needed. macOS has no MTP stack of its own, so on the Mac GarminSync speaks MTP to the watch itself over USB (`crates/core/src/mtp_usb.rs`, libusb built into the binary) with the same calls and object ids as WPD. It sends its data the way WPD does as the fenix 9 does not answer otherwise: the 12 byte header of a data phase in a USB transfer of its own, then the data. A new file is first written under a temporary name and only then replaces the old one in order to leave the old file in place if a transfer fails half way. The files which a map update replaces under other names are deleted before the new ones are written if there is no space for both, and always with the older map service. This only starts once everything is downloaded and the map is activated. System software is installed by the watch itself after it is disconnected.

Each time it is connected the watch first shows up in Garmin USB mode for a moment and then switches to MTP by itself if its USB mode is set to MTP, so GarminSync only shows that the watch is connecting. If the USB mode is set to Garmin the watch waits for its MTP prompt to be accepted, as on the fenix 9 the PC can not switch it (Express can not do it either and logs that the device does not support remounting). This is the same on the Mac.

## Garmin Connect

Sign in (in Settings) opens Garmin's own sign-in page. GarminSync only reads the addresses of the pages, as the last one has a ticket which it trades at `connectapi.garmin.com` for the token that signs its later requests. This is how Express does it as well. On Windows the token is encrypted for the Windows account (DPAPI) and on the Mac it is in the login Keychain. Sign out deletes it.

An activity is looked up by the time it was recorded and by the watch that recorded it (both are in its FIT file), so one that was restored from another watch is found as well. For an upload the service on `omt.garmin.com` says where the activities of the watch go. Connect first takes the file and makes the activity from it afterwards, so GarminSync waits until this is done (30 s at most) before it looks the activity up again.

For the updates of Connect IQ apps GarminSync asks the store which of the installed apps have a newer version. Garmin then puts the files in the message queue of the watch in Connect, and GarminSync writes them to the watch from there.

## Garmin's keys

Signing in and the map downloads need values which Garmin gives the Express client (the OAuth1 consumer key/secret and the salt of the download token). They are the same for every installation of Express, however they are not in this repository. GarminSync reads them from an installed Express on Windows (Import from Garmin Express in Settings or `GarminSync-cli import-keys`) and keeps them in `GarminSyncData/garmin-keys.json`. They can also be typed in Settings. On the Mac the import does not work (it reads Express for Windows), so the keys are typed in Settings or `garmin-keys.json` is copied from a Windows install into `~/Library/Application Support/GarminSync`.

## Portable on Windows, the usual places on the Mac

On Windows GarminSync keeps its settings, the download cache and the WebView2 profile of its sign-in window in a `GarminSyncData` folder next to the program and writes nothing to `%APPDATA%` or `%LOCALAPPDATA%`, so copying the folder moves the app with its settings. The sign-in can not be read by another Windows account or on another PC, so there you sign in again. If `GarminSyncData` can not be written (for example on a read-only drive) the app says so instead of writing somewhere else.

A downloaded file is deleted once what it belongs to is installed. The files of an install that failed stay in the cache for the next try. Settings shows how much is kept there and Clear deletes all of it.

The folder has:

| File | What it is |
|---|---|
| `GarminSync.exe` | the app |
| `GarminSync-cli.exe` | the same functions from the command line |
| `WebView2Loader.dll` | loads the WebView2 runtime that comes with Windows 10 and 11 for the sign-in window; GarminSync.exe does not start without it |

On the Mac the app goes into /Applications, so it keeps its files where macOS apps do: the settings in `~/Library/Application Support/GarminSync`, the downloads in `~/Library/Caches/GarminSync` and the Garmin sign-in in the login Keychain (service GarminSync). The sign-in window is a private session which keeps nothing. The command line is `GarminSync.app/Contents/MacOS/GarminSync-cli`. The window has the look of a Mac app there: the window's own buttons in a toolbar, a segmented control for the tabs and Apple's system colours.

## The window

The window is drawn by Slint (slint.dev) instead of being a web page. The window and the code which fills it are in `crates/app`, and what the app does with the watch and with Garmin's services is in `crates/backend`. Up to #59 the window was a Svelte page in Tauri. The Slint window has the same functions, texts and look, as #57 built it as a copy of that page before the page went.

Garmin's sign-in page is the one web page left. It opens in a window of its own with the system's web view inside (WebView2 on Windows, WKWebView on the Mac), put there by wry (`crates/app/src/sso.rs`). The system's browser can not take its place, as Garmin's server sends the page with the ticket to a Garmin address it chooses for the Express client and the app would never see the ticket.

`build/slint-shots.sh OUT` checks the window. It draws each view of `crates/app/src/shots.rs` from the mock data of `build/ui-mock-data.json` under Xvfb, runs the checks of the view and saves a picture of it.

## Command line

```
GarminSync-cli devices                     list the MTP devices
GarminSync-cli check [--all]               what is newer on Garmin's servers (software and maps)
GarminSync-cli update [ITEM...] [--dry-run]   download and install updates (items as check lists them)
GarminSync-cli fetch OUT [PART...]         download parts into a folder, watch untouched
GarminSync-cli dump OUT [--system] [--resume]   copy the watch with every file's properties
GarminSync-cli apps FOLDER...              list the Connect IQ apps in folders and whether they fit the watch
GarminSync-cli install-app FILE            install a .prg, or the build for the watch from an .iq
GarminSync-cli installed [--all]           list the apps on the watch (--all: Garmin's own ones as well)
GarminSync-cli remove-app APP...           remove apps by name or UUID
GarminSync-cli restore-order OUT.BIN       put the menus back into the order of a backup
GarminSync-cli connect-status              account, registration, app updates and how many activities Connect has
GarminSync-cli ls PATH                     list what is below a folder on the watch
GarminSync-cli rm PATH                     delete a file on the watch
GarminSync-cli put FILE DIR                put a file into a folder on the watch (replaced only once complete)
GarminSync-cli import-keys [DIR]           take Garmin's keys from an installed Garmin Express
GarminSync-cli keys                        show the keys (secrets shortened)
GarminSync-cli write-test                  write, replace and delete a file in GARMIN/GarminSync-test
```

`GarminSync-cli help` lists the other commands, which are for looking into problems. `check` and `fetch` also take `--xml FILE` so they work from a saved `GarminDevice.xml` without a watch (and on Linux).

## Building

The Windows binaries are cross-compiled on Linux with MinGW (`x86_64-pc-windows-gnu`). `build/Containerfile` has everything needed (Rust, MinGW and Xvfb with fonts for the checks of the window):

```
podman build -t garminsync-build -f build/Containerfile build
podman run --rm -v "$PWD":/src garminsync-build sh -c '
  cargo test && cargo build --release --target x86_64-pc-windows-gnu --workspace'
```

The binaries end up in `$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release` (`/target` in the container). MinGW's windres puts the icon, the version information and the manifest (`crates/app/app.manifest`) into GarminSync.exe. `sh build/slint-shots.sh OUT` takes screenshots of the window against the mocked backend and fails if a view's check fails. `python3 build/make-icon.py` draws the icon.

The Mac app is built on the Mac itself, in Podman, so that the Mac gets nothing but the app. `build/build-macos.sh` takes the sources as a tar stream and the folder for the app:

```
git archive HEAD | sh build/build-macos.sh ~/Desktop
```

It needs Podman and the Command Line Tools (`xcode-select --install`). Rust cross-compiles to `aarch64-apple-darwin` with clang and ld64.lld against the SDK of the Command Line Tools, which is copied into a Podman volume as Apple allows its SDK only on Apple hardware (`build/Containerfile.macos`). The app is ad hoc signed with the Mac's own `codesign` and comes with `GarminSync-<version>-arm64.dmg` next to it. `GARMINSYNC_MTP_TRACE=1` makes the Mac build print every USB transfer to the watch.

Layout:

| Path | What it is |
|---|---|
| `crates/core` | device access (WPD on Windows, MTP over USB elsewhere), `GarminDevice.xml`, Garmin's update services, downloads, install, backup |
| `crates/cli` | `GarminSync-cli` |
| `crates/backend` | what the app does with the watch and with Garmin's services |
| `crates/app` | the app (Windows and macOS): the window in `ui/*.slint`, its state and steps in `src/ctl.rs`, what each tab shows in `src/view.rs`, the icon in `icons` |
| `build` | build containers (Windows and Mac), the icon and the checks of the window |

## Versions

The version is in `Cargo.toml`. The app shows it in Settings, `GarminSync-cli --version` prints it, and it is in the file properties of the Windows programs and in the name of the Mac installer. `CHANGELOG.md` says what is new in each one. A test fails if its first entry is not the version being built.

## Notes

GarminSync is not made by or affiliated with Garmin. The firmware and content packs are downloaded from Garmin's servers by each user, in the same way Express does it, so none of them are part of this repository. Backups and dumps hold personal data, the `.gitignore` keeps them out of the repository.

## Licence

GPL-3.0-or-later.

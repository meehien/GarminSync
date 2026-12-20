# GarminSync

GarminSync is an open source replacement for Garmin Express on Windows and macOS (Apple Silicon) which updates Garmin watches over USB (the system software and the content packs Garmin ships with it) and backs them up. On Windows it runs as a portable app so it does not need an installer or an account. On the Mac it is a normal app in /Applications.

I wrote it for a fenix 6 Pro and a fenix 9 Pro, however other watches that connect over MTP should work as well since Garmin uses the same update service and the same file layout for all of them.

## What it does

- Checks Garmin's update services for the software of the watch (system software, sub-chip firmware, voice packs etc.) and for its maps, and installs what is newer. Maps which are not on the watch can be added from the same list and anything on it can be installed again.
- Backs up the watch: either only Garmin's own files (settings, logs, update metadata) or everything on it.
- Downloads firmware packages without touching the watch, e.g. to keep a copy of a version.
- Shows the watches as soon as the system sees them (no polling).

Activity sync with Garmin Connect is not there yet as it needs a Garmin account. FEATURES.md has the list of what GarminSync does.

## How it works

Garmin Express 7.29 sends the watch's own `GARMIN/GarminDevice.xml` to two services on `omt.garmin.com`: `api/device-software/v1/updates` for the software and `api/maps/universal/update` for the maps. Neither needs an account, which means anyone can check what is available for a given watch. The service decides what is newer than the watch from the part numbers and versions in the XML, so GarminSync shows what it says and does not compare versions itself. Each software entry has the target path on the watch and the download URL with its MD5. A map comes as a set of files with their MD5s. Before writing the files of a map GarminSync asks the service to activate it for the watch because the reply has the unlock files (`.gma`) the watch needs to show the map. The map hosts only serve a file with a download token which Express computes with a salt from its own code (see below). The software downloads work without it. All downloads come straight from Garmin's servers as with Express and are checked against the MD5 before they go on the watch.

On Windows the watch is reached through Windows Portable Devices (WPD), i.e. the MTP stack that comes with Windows, so no driver is needed. macOS has no MTP stack of its own, so on the Mac GarminSync speaks MTP to the watch itself over USB (`crates/core/src/mtp_usb.rs`, libusb built into the binary) with the same calls and object ids as WPD. It sends its data the way WPD does as the fenix 9 does not answer otherwise: the 12 byte header of a data phase in a USB transfer of its own, then the data. A new file is first written under a temporary name and only then replaces the old one in order to leave the old file in place if a transfer fails half way. System software is installed by the watch itself after it is disconnected.

Each time it is connected the watch first shows up in Garmin USB mode for a moment and then switches to MTP by itself if its USB mode is set to MTP, so GarminSync only shows that the watch is connecting. If the USB mode is set to Garmin the watch waits for its MTP prompt to be accepted, as on the fenix 9 the PC can not switch it (Express can not do it either and logs that the device does not support remounting). This is the same on the Mac.

## Garmin's keys

Signing in and the map downloads need values which Garmin gives the Express client (the OAuth1 consumer key/secret and the salt of the download token). They are the same for every installation of Express, however they are not in this repository. GarminSync reads them from an installed Express on Windows (Import from Garmin Express in Settings or `GarminSync-cli import-keys`) and keeps them in `GarminSyncData/garmin-keys.json` where they can also be typed in. On the Mac the import does not work (it reads Express for Windows), so the keys are typed in Settings or `garmin-keys.json` is copied from a Windows install into `~/Library/Application Support/GarminSync`.

## Portable on Windows, the usual places on the Mac

On Windows GarminSync keeps its settings, the download cache and the WebView2 profile of its window in a `GarminSyncData` folder next to the program and writes nothing to `%APPDATA%` or `%LOCALAPPDATA%`, so copying the folder moves the app with its settings. If `GarminSyncData` can not be written (for example on a read-only drive) the app says so instead of writing somewhere else.

The folder has:

| File | What it is |
|---|---|
| `GarminSync.exe` | the app |
| `GarminSync-Slint.exe` | the app with its window drawn by Slint (see below) |
| `GarminSync-SignIn.exe` | Garmin's sign-in page for GarminSync-Slint |
| `GarminSync-cli.exe` | the same functions from the command line |
| `WebView2Loader.dll` | loads the WebView2 runtime that comes with Windows 10 and 11, for `GarminSync.exe` and `GarminSync-SignIn.exe` |

On the Mac the app goes into /Applications, so it keeps its files where macOS apps do: the settings in `~/Library/Application Support/GarminSync`, the downloads in `~/Library/Caches/GarminSync` and the Garmin sign-in in the login Keychain (service GarminSync). WebKit keeps the window's data in its own place for the app. The sign-in window is a private session which keeps nothing. The command line is `GarminSync.app/Contents/MacOS/GarminSync-cli`. The window has the look of a Mac app there (`ui/src/mac.css`): the window's own buttons in a toolbar, a segmented control for the tabs and Apple's system colours.

## The Slint version

GarminSync-Slint is the same app with its window drawn by Slint (slint.dev) instead of a web page. Its window therefore needs neither WebView2 nor WKWebView, and there is no page to build with Node. It does everything the Tauri app does and looks the same as both apps call the same backend (`crates/backend`). The build also takes the icons and colours of the Slint window from the Svelte page (`ui/src/Icon.svelte`, `app.css` and `mac.css`) in order to keep the two apps from drifting apart. Its texts, questions and steps are those of `App.svelte` so that someone who knows one of the apps finds the same things in the other.

Garmin's sign-in page is the one web page left. It opens in `GarminSync-SignIn`, a small program next to the app which uses the same `GarminSyncData`, keeps the token itself and only tells the app the name of the account. On Windows this is the only program of the two which needs `WebView2Loader.dll`.

`build/slint-shots.sh OUT` checks the window: it draws every view of `build/ui-shots.js` from the same mock data (`build/ui-mock-data.json`) under Xvfb, runs the same checks and saves a picture of each view.

## Command line

```
GarminSync-cli devices                     list the MTP devices
GarminSync-cli check [--all]               what is newer on Garmin's servers (software and maps)
GarminSync-cli update [ITEM...] [--dry-run]   download and install updates (maps as map:<part>)
GarminSync-cli fetch OUT [PART...]         download parts into a folder, watch untouched
GarminSync-cli dump OUT [--system] [--resume]   copy the watch with every file's properties
GarminSync-cli put FILE DIR                put a file into a folder on the watch (replaced only once complete)
GarminSync-cli import-keys [DIR]           take Garmin's keys from an installed Garmin Express
GarminSync-cli keys                        show the keys (secrets shortened)
GarminSync-cli write-test                  write, replace and delete a file in GARMIN/GarminSync-test
```

`check` and `fetch` also take `--xml FILE` so they work from a saved `GarminDevice.xml` without a watch (and on Linux).

## Building

The Windows binaries are cross-compiled on Linux with MinGW (`x86_64-pc-windows-gnu`). `build/Containerfile` has everything needed (Rust, MinGW, Node, Chromium and Xvfb):

```
podman build -t garminsync-build -f build/Containerfile build
podman run --rm -v "$PWD":/src garminsync-build sh -c '
  cd ui && npm install && npm run build && cd .. &&
  cargo test && cargo build --release --target x86_64-pc-windows-gnu --workspace'
```

The binaries end up in `$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release` (`/target` in the container). `node build/ui-shots.js OUT` takes screenshots of the UI against a mocked backend (`build/ui-mock.js`) and fails on any error in the page (`MAC=1` for the Mac look). `sh build/slint-shots.sh OUT` does the same for the Slint app. `python3 build/make-icon.py` draws the icon.

The Mac app is built on the Mac itself, in Podman, so that the Mac gets nothing but the app. `build/build-macos.sh` takes the sources as a tar stream and the folder for the app:

```
git archive HEAD | sh build/build-macos.sh ~/Desktop
```

It needs Podman and the Command Line Tools (`xcode-select --install`). Rust cross-compiles to `aarch64-apple-darwin` with clang and ld64.lld against the SDK of the Command Line Tools, which is copied into a Podman volume as Apple allows its SDK only on Apple hardware (`build/Containerfile.macos`). The app is ad hoc signed with the Mac's own `codesign` and comes with `GarminSync-<version>-arm64.dmg` next to it. `GARMINSYNC_MTP_TRACE=1` makes the Mac build print every USB transfer to the watch. With `SLINT=1` the script also builds `GarminSync Slint.app`.

Layout:

| Path | What it is |
|---|---|
| `crates/core` | device access (WPD on Windows, MTP over USB elsewhere), `GarminDevice.xml`, Garmin's update services, downloads, install, backup |
| `crates/cli` | `GarminSync-cli` |
| `crates/backend` | what the apps do with the watch and with Garmin's services, shared by both apps |
| `crates/app` | the Tauri app (Windows and macOS) |
| `ui` | the Tauri app's interface (Svelte) |
| `crates/app-slint` | the Slint app: the window in `ui/*.slint`, the logic of `App.svelte` in `src/ctl.rs` and `src/view.rs` |
| `crates/sign-in` | `GarminSync-SignIn` |
| `build` | build containers (Windows and Mac), icon and UI checks |

## Notes

GarminSync is not made by or affiliated with Garmin. The firmware and content packs are downloaded from Garmin's servers by each user, in the same way Express does it, so none of them are part of this repository. Backups and dumps hold personal data, the `.gitignore` keeps them out of the repository.

## Licence

GPL-3.0-or-later.

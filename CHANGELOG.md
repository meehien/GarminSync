# Versions

The number is in `Cargo.toml` and everything else takes it from there. The middle number goes up with a new function and the last one with a fix. The tag of a version is `v` and its number.

## 0.2.5 (2026-12-27)

Every reply of Garmin's services and every file written for the apps and playlists compared with Garmin Express (#71):

- Older map service: an entry of the watch without a file name can not make an update delete a folder; the map Garmin recommends is chosen as in Express; maps which have to be bought are not offered; a file without a download stops the install before the watch is changed.
- One odd map in a reply does not hide the others, and a reply which can not be read is an error instead of "no maps".
- Uploads: a file Connect refuses is listed with the reason and does not stop the others; a refused file does not show as already in Connect.
- Updates of Connect IQ apps work when other messages wait in the queue of the watch.
- Removing an app prepares the change before the file of the app is deleted, and changes which wait for a disconnect are kept.
- A watch which was retired in the account is set active when it is registered.
- Emoji in the name of a playlist are replaced as in Express.

## 0.2.4 (2026-12-27)

- Activities which are in Garmin Connect show as in Connect and are not offered for upload, also the ones recorded by another watch and restored on this one (#70).

## 0.2.3 (2026-12-27)

- `GarminSync-cli connect-status` works on watches with a folder among the activities, as the fenix 9 has (#68).

## 0.2.2 (2026-12-27)

- Activities can be uploaded to Garmin Connect: the upload stopped with "no place for activities" because the upload settings of the watch were not read correctly (#68).
- After an upload the activity shows as in Connect; GarminSync waits until Connect has processed it (#68).
- An error can be dismissed with its x, and errors also show in Settings (#69).

## 0.2.1 (2026-12-24)

- `GarminSync-cli.exe` has the icon and the version in its file properties, as `GarminSync.exe` (#67).

## 0.2.0 (2026-12-24)

- The window is drawn by the program itself (Slint) and no longer by a web page in WebView2 (#57, #59).
- Garmin's sign-in page opens in a window of GarminSync (#60).
- Nothing is written to the watch without being asked: missing map files are listed in Updates with Put back (#61).
- The files of a pending map update do not count as missing (#63).
- Put back activates the maps whose files it writes (#64).
- Downloads are deleted once they are installed, and Settings has a button for the ones left (#65).
- With no watch connected the empty page is in the middle of the window (#62).
- New icon (#66).
- Settings and `GarminSync-cli --version` show the version (#67).

## 0.1.0 (2026-12-20)

The first version for Windows and for the Mac, with its window in WebView2: updates, maps, backups, music, playlists, activities, Connect IQ apps and Garmin's sign-in. Every build up to this one had the number 0.1.0.

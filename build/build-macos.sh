#!/bin/sh
# Builds GarminSync.app for Apple Silicon on a Mac, everything in Podman: the Mac gets only the finished app, and
# GarminSync-<version>-arm64.dmg next to it (the app and a link to /Applications, to drag it there).
# Run it on the Mac with the sources as a tar stream on stdin and the folder for the app as its argument. In a
# checkout on the Mac:
#   git archive HEAD | sh build/build-macos.sh /Applications
# From a checkout on another machine, over ssh:
#   ssh mac 'cat > "$TMPDIR/build-macos.sh"' < build/build-macos.sh
#   git archive HEAD | ssh mac 'sh "$TMPDIR/build-macos.sh" /Applications'
# Needs: Podman (with its machine) and the Command Line Tools (xcode-select --install), whose macOS SDK is copied into
# the volume garminsync-mac-sdk (Apple's licence allows the SDK on Apple hardware only: the build runs on the Mac's own
# Podman machine). Also kept in Podman: the image garminsync-mac-build (build/Containerfile.macos) and the volumes
# garminsync-mac-src, -cargo, -npm and -target, all labelled owner=claude-remote; `podman volume rm` and
# `podman image rm` remove them.
# The app is ad-hoc signed with the Mac's own codesign (no developer certificate), which is all a locally built app
# needs to run. The Podman machine is started if it is stopped, and stopped again at the end.
# Env: PODMAN (default: podman on PATH, else Homebrew's or the podman.io installer's)
set -e
OUT=${1:?the folder for GarminSync.app}
P=${PODMAN:-$(command -v podman || ls /opt/homebrew/bin/podman /opt/podman/bin/podman /usr/local/bin/podman 2>/dev/null | head -1)}
[ -x "$P" ] || { echo "no podman found" >&2; exit 1; }
SDKS=$(xcode-select -p)/SDKs
[ -d "$SDKS" ] || SDKS=$(xcode-select -p)/Platforms/MacOSX.platform/Developer/SDKs
SDK=$(cd "$SDKS/MacOSX.sdk" 2>/dev/null && pwd -P) || { echo "no macOS SDK: xcode-select --install" >&2; exit 1; }
L="--label owner=claude-remote"
tmp=$(mktemp -d)
started=
cleanup() {
  rm -rf "$tmp"
  [ -n "$started" ] && "$P" machine stop >/dev/null 2>&1 || true
}
trap cleanup EXIT
if ! "$P" info >/dev/null 2>&1; then
  "$P" machine start >/dev/null
  started=1
fi
# the sources: kept in the system's temporary folder only while the build image is made from their Containerfile
cat > "$tmp/src.tar"
tar -xf "$tmp/src.tar" -C "$tmp" build/Containerfile.macos
"$P" build -q $L -t garminsync-mac-build -f "$tmp/build/Containerfile.macos" "$tmp/build" >/dev/null
"$P" image prune -f --filter label=owner=claude-remote >/dev/null
for v in garminsync-mac-sdk garminsync-mac-src garminsync-mac-cargo garminsync-mac-npm garminsync-mac-target; do
  "$P" volume exists $v || "$P" volume create $L $v >/dev/null
done
# the SDK, copied again only when the Command Line Tools have another one
if [ "$("$P" run --rm $L -v garminsync-mac-sdk:/sdk:ro garminsync-mac-build cat /sdk/.from 2>/dev/null)" != "$SDK" ]; then
  echo "copying $SDK into Podman"
  COPYFILE_DISABLE=1 tar -C "$SDK" -cf - . | "$P" run --rm -i $L -v garminsync-mac-sdk:/sdk garminsync-mac-build \
    sh -c "find /sdk -mindepth 1 -delete; tar -xf - -C /sdk 2>/dev/null; echo '$SDK' > /sdk/.from"
fi
"$P" run --rm -i $L -v garminsync-mac-src:/src garminsync-mac-build sh -c 'find /src -mindepth 1 -delete; tar -xf - -C /src' < "$tmp/src.tar"
# UI, then the app and the CLI; the app bundle is put together in /target/GarminSync.app and comes out as a tar stream
rm -rf "$tmp/app" && mkdir -p "$tmp/app"
"$P" run --rm $L -v garminsync-mac-src:/src -v garminsync-mac-sdk:/sdk:ro -v garminsync-mac-cargo:/usr/local/cargo/registry \
  -v garminsync-mac-npm:/root/.npm -v garminsync-mac-target:/target garminsync-mac-build sh -c '
    set -e
    cd /src/ui && npm ci --no-audit --no-fund --loglevel=error >/dev/null && npm run build >/dev/null
    cd /src && cargo build -q --release --target aarch64-apple-darwin -p garminsync-app -p garminsync-cli
    V=$(sed -n "s/^version = \"\(.*\)\"/\1/p" Cargo.toml | head -1)
    A=/target/GarminSync.app/Contents
    rm -rf /target/GarminSync.app && mkdir -p $A/MacOS $A/Resources
    cp /target/aarch64-apple-darwin/release/GarminSync /target/aarch64-apple-darwin/release/GarminSync-cli $A/MacOS/
    png2icns $A/Resources/GarminSync.icns crates/app/icons/icon.png >/dev/null
    cat > $A/Info.plist <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>org.garminsync.app</string>
  <key>CFBundleName</key><string>GarminSync</string>
  <key>CFBundleDisplayName</key><string>GarminSync</string>
  <key>CFBundleExecutable</key><string>GarminSync</string>
  <key>CFBundleIconFile</key><string>GarminSync</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$V</string>
  <key>CFBundleVersion</key><string>$V</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
    tar -C /target -cf - GarminSync.app' | tar -xf - -C "$tmp/app"
codesign --force --deep --sign - "$tmp/app/GarminSync.app"
V=$(/usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" "$tmp/app/GarminSync.app/Contents/Info.plist")
ln -s /Applications "$tmp/app/Applications"
hdiutil create -quiet -volname GarminSync -srcfolder "$tmp/app" -ov -format UDZO "$tmp/GarminSync-$V-arm64.dmg"
mkdir -p "$OUT"
rm -rf "$OUT/GarminSync.app"
mv "$tmp/app/GarminSync.app" "$tmp/GarminSync-$V-arm64.dmg" "$OUT/"
echo "built $OUT/GarminSync.app (the CLI is GarminSync.app/Contents/MacOS/GarminSync-cli) and $OUT/GarminSync-$V-arm64.dmg"

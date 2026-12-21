#!/bin/sh
# Screenshots and checks of the app's window: each view of crates/app/src/shots.rs against the mock data of
# build/ui-mock-data.json is a run of GarminSync under Xvfb with the software renderer, which saves OUT/<view>.png and
# prints "<view> ok" or "<view> ERRORS: ...". Run it in the build image (build/Containerfile) from the top of the
# repository:
#   sh build/slint-shots.sh OUT [VIEW...]
# Exits 1 if a view's check failed. SCALE=2 takes the pictures at twice the pixels.
set -e
OUT=${1:?the folder for the pictures}
shift
mkdir -p "$OUT"
cargo build -q -p garminsync-app
BIN=${CARGO_TARGET_DIR:-target}/debug/GarminSync
VIEWS=${*:-$("$BIN" --views)}
failed=0
for v in $VIEWS; do
  GARMINSYNC_MOCK=build/ui-mock-data.json GARMINSYNC_SHOT=$v GARMINSYNC_SHOTS=$OUT SLINT_BACKEND=winit-software \
    SLINT_SCALE_FACTOR=${SCALE:-1} xvfb-run -a -s "-screen 0 1600x1200x24" "$BIN" || failed=1
done
exit $failed

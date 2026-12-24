#!/bin/sh
#
# Opens the new app's real window and drives it with Tests/ui/*.js: the web view, the
# Rust behind it and files on disk. Not part of the pre-push hook, because a window
# appears and takes the keyboard for a few seconds, and it uses the clipboard.
#
# Settings go to a temporary folder. The password store is not touched.
#
# Usage: Scripts/ui-test.sh

set -eu
cd "$(dirname "$0")/.."

cargo build --locked --quiet -p adifmagic --features ui-test --target-dir target/ui-test

SCRATCH="$(mktemp -d)"
trap 'rm -rf "$SCRATCH"' EXIT INT TERM
# The app reports the real path; on a Mac the temporary folder is behind a link.
SCRATCH="$(cd "$SCRATCH" && pwd -P)"
# A Windows program does not know the shell's own way of writing paths.
if command -v cygpath >/dev/null; then SCRATCH="$(cygpath -m "$SCRATCH")"; fi
mkdir "$SCRATCH/out"

printf '%s\n%s\n%s\r\n%s\n%s\n' \
    'made for the test' '<EOH>' \
    '<CALL:5>W1ABC <BAND:3>20m <MODE:3>FT8 <QSO_DATE:8>20260210 <STATION_CALLSIGN:4>WW8L <EOR>
<CALL:5>K2XYZ <BAND:3>40m <MODE:2>CW <NOTES:8>one' \
    'two <QSO_DATE:8>20260209 <EOR>' \
    '<CALL:4>N0AA <BAND:2>6m <MODE:3>SSB <MY_SIG_INFO:7>US-9999 <COMMENT:0> <EOR>' \
    >"$SCRATCH/log.adi"
awk 'BEGIN { for (n = 0; n < 100000; n++) { call = "W" n; printf "<CALL:%d>%s <BAND:3>20m <MODE:3>FT8 <QSO_DATE:8>20260209 <RST:2>%02d <GRIDSQUARE:4>EN80<EOR>\n", length(call), call, n * 7 % 100 } }' \
    >"$SCRATCH/long.adi"

run() {
    sed "s|@FOLDER@|$SCRATCH|" "Tests/ui/$1.js" >"$SCRATCH/$1.js"
    ADIFMAGIC_UI_TEST="$SCRATCH/$1.js" ADIFMAGIC_SETTINGS="$SCRATCH/settings.json" \
        target/ui-test/debug/adifmagic "$SCRATCH/$2"
}

run scenario log.adi
echo
run long long.adi

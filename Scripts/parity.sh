#!/bin/sh
#
# Runs the Swift core and the Rust core over the same files and compares everything they
# do: parsing, warnings, columns, sorting, editing, find and replace, dedupe, stamping,
# and the bytes written back. The files are the fixtures plus thousands of damaged copies.
#
# This is what says the port is the same program (decision 20). It goes when the Swift
# app does. Needs a Mac, because the Swift half does.
#
# Usage: Scripts/parity.sh [count] [seed]

set -eu
cd "$(dirname "$0")/.."

COUNT="${1:-5000}"
SEED="${2:-1}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT INT TERM
mkdir "$WORK/in" "$WORK/swift" "$WORK/rust"

# Both halves build at once, then run at once: neither touches the other's files.
python3 Tests/parity/corpus.py fixtures "$WORK/in" "$COUNT" "$SEED" &
CORPUS=$!
swift build -c release --package-path Tests/parity --scratch-path .build/parity >"$WORK/swift.log" 2>&1 &
SWIFT=$!
cargo build --quiet --release --example parity
wait "$CORPUS"
wait "$SWIFT" || { cat "$WORK/swift.log" >&2; exit 1; }

BIN="$(swift build -c release --package-path Tests/parity --scratch-path .build/parity --show-bin-path)"
"$BIN/parity" "$WORK/in" "$WORK/swift" &
SWIFT=$!
target/release/examples/parity "$WORK/in" "$WORK/rust"
wait "$SWIFT"

FILES="$(ls "$WORK/in" | wc -l | tr -d ' ')"
OPENED="$(grep -L '^invalid' "$WORK"/swift/* | wc -l | tr -d ' ')"
if ! diff -r "$WORK/swift" "$WORK/rust" > "$WORK/diff"; then
    KEPT="${PARITY_KEEP:-}"
    if [ -n "$KEPT" ]; then rm -rf "$KEPT"; cp -R "$WORK" "$KEPT"; fi
    head -c 4000 "$WORK/diff"
    echo
    echo "Swift and Rust disagree on $(grep -c '^diff' "$WORK/diff") of $FILES files." >&2
    exit 1
fi
echo "Swift and Rust agree on all $FILES files ($OPENED opened, the rest refused alike)."

#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=${OUT:-target/sway-shots}
SIZE=${SIZE:-1280x800}
mkdir -p "$OUT"
cargo build --release -q -p vehiclebench-app
rt=$(mktemp -d /tmp/agent-wl.XXXX)
chmod 700 "$rt"
pids=()
cleanup() {
    kill "${pids[@]}" 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$rt"
}
trap cleanup EXIT
printf 'xwayland disable\noutput HEADLESS-1 resolution %s\ndefault_border none\n' "$SIZE" > "$rt/config"
E="env -i HOME=$rt PATH=$PATH XDG_RUNTIME_DIR=$rt"
$E WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 sway -c "$rt/config" >"$rt/sway.log" 2>&1 &
pids+=($!)
sleep 2
$E WAYLAND_DISPLAY=wayland-1 VEHICLEBENCH_TAB=tuning VEHICLEBENCH_TUNING=practice \
    target/release/vehiclebench-app >"$rt/app.log" 2>&1 &
app=$!
pids+=("$app")
sleep "${WAIT:-3}"
name="$OUT/tuning-practice-$SIZE.png"
$E WAYLAND_DISPLAY=wayland-1 grim "$name"
if kill -0 "$app" 2>/dev/null; then echo "app alive at capture"; else echo "app exited"; tail -5 "$rt/app.log"; fi
echo "$name"

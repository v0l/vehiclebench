#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=${OUT:-target/sway-shots}
SIZE=${SIZE:-1280x800}
PORT=${PORT:-35124}
mkdir -p "$OUT"
cargo build --release -q -p vehiclebench-app -p elm-sim
rt=$(mktemp -d /tmp/agent-wl.XXXX)
chmod 700 "$rt"
data="$rt/data"
pids=()
cleanup() {
    kill "${pids[@]}" 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$rt"
}
trap cleanup EXIT
printf 'xwayland disable\noutput HEADLESS-1 resolution %s\ndefault_border none\n' "$SIZE" > "$rt/config"
E="env -i HOME=$rt PATH=$PATH XDG_RUNTIME_DIR=$rt"
target/release/elm-sim --listen "127.0.0.1:$PORT" --profile genuine --moving >"$rt/sim.log" 2>&1 &
pids+=($!)
$E WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 sway -c "$rt/config" >"$rt/sway.log" 2>&1 &
pids+=($!)
sleep 2
run() {
    $E WAYLAND_DISPLAY=wayland-1 VEHICLEBENCH_DIR="$data" "$@" target/release/vehiclebench-app >"$rt/app.log" 2>&1 &
    app=$!
    pids+=("$app")
}
run VEHICLEBENCH_WIFI="127.0.0.1:$PORT" VEHICLEBENCH_CONNECT=1 VEHICLEBENCH_LIVE=1 VEHICLEBENCH_RECORD=1 VEHICLEBENCH_DEMO=1 VEHICLEBENCH_TAB=export
sleep 3
$E WAYLAND_DISPLAY=wayland-1 grim "$OUT/journey-1-trip-$SIZE.png"
sleep 4
$E WAYLAND_DISPLAY=wayland-1 grim "$OUT/journey-2-saved-$SIZE.png"
kill "$app"
wait "$app" 2>/dev/null || true
echo "files written by the app:"
ls -l "$data"
echo "--- csv"
head -4 "$data"/livedata-*.csv
echo "--- trip"
head -3 "$data"/trip-*.csv
echo "--- recording head"
log=$(ls "$data"/recording-*.log)
head -4 "$log"
echo "vin lines:"
grep -A3 '^> 0902' "$log" | head -4
run VEHICLEBENCH_REPLAY="$log" VEHICLEBENCH_CONNECT=1 VEHICLEBENCH_LIVE=1 VEHICLEBENCH_TAB="live data"
sleep 5
$E WAYLAND_DISPLAY=wayland-1 grim "$OUT/journey-3-replay-$SIZE.png"
echo "app alive: $(kill -0 "$app" 2>/dev/null && echo yes || echo no)"
echo "$OUT/journey-*-$SIZE.png"

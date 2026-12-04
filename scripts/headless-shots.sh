#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=${OUT:-target/sway-shots}
SIZE=${SIZE:-1280x800}
PROFILE=${PROFILE:-genuine}
TAB=${TAB:-connect}
PORT=${PORT:-35123}
mkdir -p "$OUT"
cargo build --release -q -p vehiclebench-app -p elm-sim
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
target/release/elm-sim --listen "127.0.0.1:$PORT" --profile "$PROFILE" --moving ${NETWORK:+--network "$NETWORK"} >"$rt/sim.log" 2>&1 &
pids+=($!)
$E WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 sway -c "$rt/config" >"$rt/sway.log" 2>&1 &
pids+=($!)
sleep 2
$E WAYLAND_DISPLAY=wayland-1 VEHICLEBENCH_WIFI="127.0.0.1:$PORT" VEHICLEBENCH_CONNECT=1 VEHICLEBENCH_LIVE=1 VEHICLEBENCH_TAB="$TAB" VEHICLEBENCH_CODING="${CODING:-}" \
    target/release/vehiclebench-app >"$rt/app.log" 2>&1 &
app=$!
pids+=("$app")
sleep "${WAIT:-4}"
name="$OUT/$PROFILE${NETWORK:+-$(basename "$NETWORK" .toml)}-${TAB// /-}-$SIZE"
$E WAYLAND_DISPLAY=wayland-1 grim "$name-a.png"
sleep 1
$E WAYLAND_DISPLAY=wayland-1 grim "$name-b.png"
if kill -0 "$app" 2>/dev/null; then echo "app alive at capture"; else echo "app exited"; tail -5 "$rt/app.log"; fi
echo "$name-a.png $name-b.png"

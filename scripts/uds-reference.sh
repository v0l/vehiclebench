#!/usr/bin/env bash
set -euo pipefail

repo=https://github.com/driftregion/iso14229
commit=d018adc7015a88d7a4f164418fcb7e7927e5aa77
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
cache=${UDS_REFERENCE_DIR:-$root/target/uds-reference}
s3_ms=${UDS_REFERENCE_S3_MS:-1500}

test_cmd=(cargo test -q -p vehiclebench --features reference-uds --test reference_uds)

build_server() {
    mkdir -p "$cache"
    if [ ! -f "$cache/src/iso14229.c" ]; then
        rm -rf "$cache/src"
        git init -q "$cache/src"
        git -C "$cache/src" fetch -q --depth 1 "$repo" "$commit"
        git -C "$cache/src" checkout -q FETCH_HEAD
    fi
    test "$(git -C "$cache/src" rev-parse HEAD)" = "$commit"
    ${CC:-cc} -DUDS_TP_ISOTP_SOCK -DUDS_LOG_LEVEL=UDS_LOG_NONE -I"$cache/src" \
        "$cache/src/iso14229.c" "$here/uds-reference/server.c" -o "$cache/server"
}

run_tests() {
    "$cache/server" vcan0 "$s3_ms" >"$cache/server.log" 2>&1 &
    server=$!
    trap 'kill $server 2>/dev/null || true' EXIT
    sleep 0.5
    kill -0 $server
    export VEHICLEBENCH_VCAN=vcan0
    export VEHICLEBENCH_UDS_REFERENCE_S3_MS=$s3_ms
    "${test_cmd[@]}" "$@"
}

if [ "${1:-}" = "--inside" ]; then
    shift
    export RUSTC_WRAPPER=
    ip link add vcan0 type vcan
    ip link set up vcan0
    run_tests "$@"
    exit
fi

build_server
"${test_cmd[@]}" --no-run

if [ "${1:-}" = "--sudo" ]; then
    shift
    ip link show vcan0 >/dev/null 2>&1 || sudo ip link add vcan0 type vcan
    sudo ip link set up vcan0
    run_tests "$@"
    exit
fi

exec unshare --user --map-root-user --net "$0" --inside "$@"

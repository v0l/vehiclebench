#!/usr/bin/env bash
set -euo pipefail

isotp_test=(cargo test -q -p isotp --features socketcan --test vcan)
net_test=(cargo test -q -p can-net-sim --features socketcan --test vcan)
cli_test=(cargo test -q -p vehiclebench --features socketcan --test vcan_cli)

run_tests() {
    export VEHICLEBENCH_VCAN=vcan0
    "${isotp_test[@]}" "$@"
    "${net_test[@]}" "$@"
    "${cli_test[@]}" "$@"
}

if [ "${1:-}" = "--inside" ]; then
    shift
    export RUSTC_WRAPPER=
    ip link add vcan0 type vcan
    ip link set up vcan0
    run_tests "$@"
    exit
fi

"${isotp_test[@]}" --no-run
"${net_test[@]}" --no-run
"${cli_test[@]}" --no-run

if [ "${1:-}" = "--sudo" ]; then
    shift
    ip link show vcan0 >/dev/null 2>&1 || sudo ip link add vcan0 type vcan
    sudo ip link set up vcan0
    run_tests "$@"
    exit
fi

exec unshare --user --map-root-user --net "$0" --inside "$@"

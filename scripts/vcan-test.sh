#!/usr/bin/env bash
set -euo pipefail

isotp_test=(cargo test -q -p isotp --features socketcan --test vcan)
cli_test=(cargo test -q -p diagbench --features socketcan --test vcan_cli)

if [ "${1:-}" != "--inside" ]; then
    "${isotp_test[@]}" --no-run
    "${cli_test[@]}" --no-run
    exec unshare --user --map-root-user --net "$0" --inside "$@"
fi
shift
export RUSTC_WRAPPER=
ip link add vcan0 type vcan
ip link set up vcan0
export DIAGBENCH_VCAN=vcan0
"${isotp_test[@]}" "$@"
"${cli_test[@]}" "$@"

#!/usr/bin/env bash
set -euo pipefail

if [ "${1:-}" != "--inside" ]; then
    exec unshare --user --map-root-user --net "$0" --inside "$@"
fi
shift
ip link add vcan0 type vcan
ip link set up vcan0
export DIAGBENCH_VCAN=vcan0
cargo test -p isotp --features socketcan --test vcan "$@"

#!/usr/bin/env bash
set -euo pipefail
export PATH="$PATH:/c/Windows/System32"

profile="${PROFILE:-debug}"
name="VehiclebenchHelperTest"
key="HKLM\\SOFTWARE\\PassThruSupport.04.04\\${name}"
target32=i686-pc-windows-msvc
out32="target/${target32}/${profile}"
out64="target/${profile}"
flag=""
[ "$profile" = release ] && flag="--release"

rustup target add "$target32"
cargo build --locked $flag --target "$target32" -p j2534-sim
cargo build --locked $flag --target "$target32" -p j2534 --bin j2534-helper
cargo build --locked $flag -p vehiclebench

cp "$out32/j2534-helper.exe" "$out64/j2534-helper.exe"
dll="$(cd "$out32" && pwd -W)\\j2534_sim.dll"

cleanup() {
  MSYS_NO_PATHCONV=1 reg delete "$key" /f /reg:32 >/dev/null 2>&1 || true
}
trap cleanup EXIT

MSYS_NO_PATHCONV=1 reg add "$key" /v Name /t REG_SZ /d "$name" /f /reg:32
MSYS_NO_PATHCONV=1 reg add "$key" /v Vendor /t REG_SZ /d "vehiclebench test" /f /reg:32
MSYS_NO_PATHCONV=1 reg add "$key" /v FunctionLibrary /t REG_SZ /d "$dll" /f /reg:32
MSYS_NO_PATHCONV=1 reg add "$key" /v ISO15765 /t REG_DWORD /d 1 /f /reg:32
MSYS_NO_PATHCONV=1 reg add "$key" /v ISO14230 /t REG_DWORD /d 1 /f /reg:32

vb="$out64/vehiclebench.exe"
"$vb" j2534 list | tee j2534-list.txt
grep -q "$name" j2534-list.txt
if grep "$name" j2534-list.txt | grep -qi "32 bit library"; then
  echo "the 32 bit device is listed as unusable"
  exit 1
fi
"$vb" --link "j2534:${name}" vin | tee j2534-vin-32.txt
grep -q "SIMPETROL00000001" j2534-vin-32.txt

"$vb" --link "j2534:${name}" kwp ecu-id 90 91 94 | tee j2534-kwp-32.txt
grep -q "SIMKLINE000000001" j2534-kwp-32.txt
grep -q "SIM-SW-0.1" j2534-kwp-32.txt

# diagbench

A bench-suite app for car diagnostics over Bluetooth, Wi-Fi and USB dongles (ELM327 and clones, K-line, CAN, J2534), with read and bi-directional functions.

Sources for fault codes, protocols and special functions are in `docs/sources.md`.

Licence: GPL-3.0-or-later.

## Crates

| Crate | What it does |
|---|---|
| `crates/link` | The `Link` trait (send bytes, read until a prompt or a timeout, set the timeout, close) and its transports: serial tty (USB and Bluetooth classic through `/dev/rfcommN`), Wi-Fi TCP, Bluetooth LE (feature `ble`), and an in-memory pipe for tests |
| `crates/elm` | ELM327 and STN command layer: init sequence, reply parsing, ISO-TP reassembly of multi-frame lines, adapter identification, clone checks, protocol detection, OBD-II reads |
| `crates/obd` | Generic OBD-II decoding: service 01 formulas, supported PID bitmaps, DTC bytes, VIN |
| `crates/elm-sim` | An ELM327 simulator with a scripted OBD-II car, in process or as a TCP server (`elm-sim`) |
| `crates/cli` | The `diagbench` command line tool |
| `crates/app` | The desktop and Android app on the egui_bench look: connect, codes, live data, vehicle, settings |

## What works

- `diagbench scan`: identifies the adapter (`ATZ`, `ATI`, `STI`, `STDI`, `STMFR`, `AT@1`, `ATRV`), runs the clone checks, finds the protocol with `ATSP0` and `ATDPN`, tests a multi-frame read (`0902`) and lists the supported service 01 PIDs from the 00, 20 and 40 bitmaps.
- `diagbench read-dtc`: stored (mode 03) and pending (mode 07) codes per ECU, on CAN and on K-line style replies.
- `diagbench live 0C 0D 05`: service 01 values with their formulas. `--count 0` keeps reading.
- `diagbench vin`: mode 09 PID 02, single and multi-frame.
- Clone detection, from `docs/sources/elm327_adapters.md`: a version string Elm Electronics never shipped (v1.5, v2.2 and so on), `AT@1` refused, `ATCTM1` refused by a chip that claims v2.1, a multi-frame answer that comes back short. STN chips are found by `STI`. A suspect adapter is reported, not refused: the command timeout is doubled and the failing checks are printed.
- An unknown device gives an error that lists each command sent and what came back.
- Clearing codes (mode 04) is not in the CLI. Writes come later, off by default.

Coverage is generic OBD-II only. No maker data is used.

## What is simulator only so far

Everything above runs in the tests against `elm-sim`, over the in-memory pipe, a loopback TCP socket and a pseudo terminal. Nothing has run against a real adapter or a real car yet. In particular these are unverified on hardware:

- the BLE transport and its layout detection (FFF0 with FFF1 and FFF2, 18F0 with 2AF0 and 2AF1, FFE0 with FFE1, Nordic UART, Microchip UART, then any service with one notify and one write characteristic), which comes from client code, not vendor documents;
- the Wi-Fi default 192.168.0.10 port 35000;
- the clone checks on a physical clone. The simulator "clone" profile reproduces the documented behaviour: it claims v2.1, refuses `AT@1` and `ATCTM1`, and drops consecutive frames of multi-frame answers;
- timing on slow K-line buses.

The parser fixtures in `crates/elm/tests/fixtures/elm327_datasheet.txt` are the worked examples from the ELM327 datasheet, with the page of each one.

## Pointing the CLI at a dongle

Build it with `cargo build --release`, or `cargo build --release --features ble` for Bluetooth LE (that needs `libdbus-1-dev`, `pkg-config` and a running BlueZ).

```
diagbench --link sim scan
diagbench --link sim:clone scan
diagbench --link sim:genuine:iso9141 read-dtc

diagbench --link /dev/ttyUSB0 scan
diagbench --link serial:/dev/ttyUSB0@115200 live 0C 0D 05

sudo rfcomm bind 0 AA:BB:CC:DD:EE:FF 1
diagbench --link /dev/rfcomm0 read-dtc

diagbench --link tcp scan
diagbench --link tcp:192.168.0.10:35000 vin

diagbench --link ble:vLinker scan
diagbench --link ble:AA:BB:CC:DD:EE:FF --ble-scan-s 10 scan
```

- USB: the adapter is a tty, usually `/dev/ttyUSB0` or `/dev/ttyACM0`. Your user needs to be in the `dialout` (or `uucp`) group. Cheap adapters run at 38400 baud, others at 115200.
- Bluetooth classic: pair the adapter (the PIN is usually 1234), then bind it to an rfcomm tty as above and use that path.
- Wi-Fi: join the adapter's own network, then `tcp` uses 192.168.0.10:35000. Give the address if yours differs.
- BLE: give the address or part of the advertised name. The service layout is found on its own.

`--verbose` prints every command and answer, `--timeout-ms` and `--search-timeout-ms` change how long to wait.

## Simulator

```
cargo run -p elm-sim -- --listen 127.0.0.1:35000 --profile clone --bus can11
diagbench --link tcp:127.0.0.1:35000 scan
```

Profiles: `genuine` (v2.1), `clone` (fake v2.1), `clone-v15`, `stn` (OBDLink MX+ style), `slow` (300 ms per answer, a new byte interrupts with `STOPPED`), `unknown` (answers everything with `ERROR`). Buses: `can11`, `can29`, `iso9141`, `none`. The car answers mode 01 (PIDs 00, 20, 40, 01, 04, 05, 0C, 0D, 0F, 11, 1C, 1F, 2F, 42), modes 03, 07 and 0A, mode 09 PIDs 00, 02, 04 and 06, and refuses mode 04 unless started with `--allow-clear`. `--moving` makes engine speed, speed, load and throttle change on every read.

## The app

```
cargo run --release -p diagbench-app
cargo run --release -p diagbench-app --features ble
```

- Connect: the built in simulator (pick its profile and bus), a USB or Bluetooth classic serial port (listed, or typed as a path, with the baud rate), a Wi-Fi address, or Bluetooth LE in a `ble` build. It shows the chip, what it says about itself, the battery voltage, the protocol and each clone check, and a clone warning in plain words.
- Codes: stored (mode 03), pending (mode 07) and permanent (mode 0A). Each code shows what its own structure says: system, standard or maker range, and for generic powertrain codes the group (fuel and air metering, ignition or misfire and so on). No text per code is shipped: `docs/sources/dtc_crosscheck.md` found no source we may copy. Clearing is a disabled key, writes come later.
- Live data: toggle any supported PID with a formula, values with units and a rolling chart.
- Vehicle: VIN with the maker and country where the shipped vPIC sample has its prefix, calibration ids (mode 09 PID 04) and CVNs (PID 06).
- Settings: answer and search timeouts, the live data pause, the LE scan time, and raw adapter detail under each error. They are kept between runs.

The link runs on its own thread. The window never waits on the adapter, and every error is a sentence saying what to do, with the raw exchange behind the details switch.

`DIAGBENCH_SIM=clone`, `DIAGBENCH_WIFI=127.0.0.1:35000`, `DIAGBENCH_CONNECT=1`, `DIAGBENCH_LIVE=1` and `DIAGBENCH_TAB=codes` start it already set up. `scripts/headless-shots.sh` runs the release build against `elm-sim` over TCP in a private headless sway and saves screenshots under `target/sway-shots` (`PROFILE`, `TAB`, `SIZE` pick what).

Android: `packaging/android/build.sh` builds a debug signed APK (`ABI=x86_64` for the emulator; `RELEASE=1` needs `KEYSTORE`, `KEYSTORE_PASS`, `KEY_ALIAS`). It runs and reads the simulator on the emulator. Serial ports, Bluetooth and settings storage are not wired on Android yet, so only the simulator and Wi-Fi work there, and there is no release job in CI.

## Development

```
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

No test needs hardware. CI runs the same on Linux (`.github/workflows/ci.yml`). The app tests (`crates/app/tests/ui.rs`) drive the real app against the simulator with egui_kittest and render it through wgpu, so they need a Vulkan driver (Mesa lavapipe on CI); screenshots at 1280x800 and 390x844 land in `target/screens`.

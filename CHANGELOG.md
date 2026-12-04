# Changelog

## Unreleased

- MCP server for agents: `vehiclebench mcp serve` over stdio or streamable HTTP (`--http`), read only tools, `--sim` for no car. See `docs/mcp.md` and `skills/vehiclebench/SKILL.md`.

## [0.1.0] - 2026-12-01

First public release.

- Transports for ELM327 and clone serial adapters (USB serial, Bluetooth classic through an rfcomm or COM port, Wi-Fi TCP, Bluetooth LE behind the `ble` feature), SocketCAN, slcan and gs_usb CAN interfaces, J2534 pass-thru libraries (32 bit ones through the helper process), XTOOL A30M and DoIP.
- OBD-II reads: fault codes with our own generic descriptions, freeze frames, readiness monitors, mode 06 test results, live data, VIN.
- UDS and KWP2000 clients: sessions, data identifiers, DTC read and clear, seed and key with a pluggable algorithm (none shipped).
- Module discovery over CAN and K-line, read only.
- Writes off by default: a per control unit confirmation token, a battery check and a positive reply before the app reports done. Verified-on records ship empty, so every function says it has not run on a real car.
- Calibration editing and ECU flash read and write against the simulator: stock backups, checksums, limits and read back after write. No maker seed and key ships, so a real control unit is refused.
- The desktop and Android app on the egui_bench look, with connect, modules, codes, readiness, live data, vehicle, logging, tuning, coding and flash tabs.
- Everything is tested against the shipped simulators (`elm-sim`, `can-net-sim`, `kline-sim`, `j2534-sim`, `xtool-sim`, `doip-sim`); see the README for what has not met hardware yet.

## Unreleased

- DoIP (ISO 13400) over Ethernet. `--link doip:ADDRESS`, `doip:auto` (UDP discovery first) and `doip:sim[:NETWORK]` work with every reading command: uds, the OBD commands and `modules`, which lists each module behind the gateway by logical address. `vehiclebench doip list` shows each vehicle's VIN, logical address and EID, and `vehiclebench doip sim` runs the gateway simulator. A refused routing activation names its code and what to do. The app's Connect has DoIP Ethernet with an address, a tester address, find vehicles and the simulator. Over DoIP vehiclebench only reads; clears, coding writes and flashing are refused. New crates `doip` and `doip-sim`.

- Module list and network map. `vehiclebench modules` (with `--map`, `--json`, `--csv`, `--report`, `--profile`) and the app's Modules tab find every control unit: the functional request on 7DF and 18DB33F1, then a paced sweep of 7E0 to 7E7 and 18DA xx F1, then each module's standard identity identifiers and fault count. Read only, guarded in code; the extended session only where a scan profile asks. Scan profiles in `data/scan` (generic examples, no maker data) name modules, buses and gateways. The app has a list sorted by address or faults, a topology map, a module page with identity, codes and live data, a stop key, and CSV and job sheet export. New crate `modules`; `can-net-sim` modules answer identity identifiers and can speak KWP on CAN, and the new `workshop` network has 29 modules on three buses.

- CAN interfaces without vendor drivers or SocketCAN. `--link slcan:COM5`, `--link slcan:/dev/ttyACM0[@BAUD][?bitrate=500000&listen]` speaks the Lawicel text protocol (`S`, `O`, `C`, `L`, `t`, `T`, `d`, `D`, `F`) to a CANable or WiCAN with slcan firmware. `--link gsusb:[SERIAL][?bitrate=500000&fd=2000000&listen&loopback]` speaks gs_usb (candleLight) over USB with nusb (WinUSB on Windows, usbfs on Linux, the USB host API on Android), sets the bit timing from the clock the device reports and offers CAN FD where the device does. Both are a `CanBus`, so ISO-TP, UDS and the OBD commands run on them, `vehiclebench monitor` prints frames and never transmits on a `listen` link, and `vehiclebench can list` shows the boards and ports. The app's Connect has CAN serial (slcan) and CAN USB (gs_usb). The new crates are `canif` and `canif-sim` (an slcan simulator on a pty and a gs_usb device simulator, both backed by `can-net-sim`).

- Renamed the CLI and app crates, binaries, window title, Android package (`io.v0l.vehiclebench`) and data folder (`~/vehiclebench`). The environment variables are `VEHICLEBENCH_*`.

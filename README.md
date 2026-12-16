# vehiclebench

A bench-suite app for working with a vehicle. It talks to Bluetooth, Wi-Fi and USB adapters (ELM327 and clones, K-line, CAN, J2534, XTOOL), reads fault codes and live data, records sessions, and runs read and bi-directional functions with writes off by default.

## Install

Windows is the first platform. Each release has `vehiclebench-TAG-x86_64-pc-windows-msvc.zip` and an `.msi` (unsigned, so SmartScreen warns on first run). Both hold `vehiclebench.exe` (the command line tool), `vehiclebench-app.exe` (the app), `elm-sim.exe`, `j2534_sim.dll` and `j2534-helper.exe` (the 32 bit helper for 32 bit J2534 DLLs). Then Android, then Linux and macOS from source.

From source on Windows you need Rust with the MSVC toolchain and the Visual Studio Build Tools:

```
cargo build --release --features ble
```

On Windows:

- Serial adapters are COM ports: USB ELM327 and KKL cables once their driver is installed, and Bluetooth classic adapters after pairing, since Windows gives each paired SPP device a COM port (Settings, Bluetooth and devices, More Bluetooth settings, COM Ports, Outgoing). Use `COM3` or `\\.\COM10`; vehiclebench adds the `\\.\` prefix itself for ports above COM9. The port list in the app shows the device's friendly name from Windows.
- J2534 devices are read from `HKLM\SOFTWARE\PassThruSupport.04.04` in both the 64 and the 32 bit registry views (name, vendor, `FunctionLibrary`, protocols). `vehiclebench j2534 list` and the app's Connect list them. Most vendor DLLs are 32 bit and cannot be loaded into the 64 bit vehiclebench: the listing marks them and says so, and loading one starts `j2534-helper.exe` (a 32 bit build, `i686-pc-windows-msvc`, shipped beside `vehiclebench.exe`), which loads the DLL and serves the PassThru calls over a local TCP socket, so `--link j2534:NAME` works for a 32 bit DLL. If the helper is missing the error says so; `VEHICLEBENCH_J2534_HELPER` points at it. `scripts/j2534-helper-test.sh` checks it with a 32 bit `j2534_sim.dll` under a temporary 32 bit registry key (the Windows CI job runs it).
- Bluetooth LE uses btleplug's WinRT backend (feature `ble`, on in the release build).
- SocketCAN does not exist on Windows. `--link socketcan:...` says so and points at J2534 or XTOOL.
- Settings and recordings live in `%APPDATA%\vehiclebench`. J2534 JSON descriptions can also go in `%APPDATA%\vehiclebench\passthru` or `%USERPROFILE%\.passthru`.
- Pseudo terminals do not exist, so the tests and tools that use a pty (`xtool-sim` on a pty, the K-line pulse test on a pty) run on Unix only. Everything else, including the J2534 tests against `j2534_sim.dll`, runs on Windows.

Sources for fault codes, protocols and special functions are in `docs/sources.md`.

Licence: GPL-3.0-or-later.

## Logging and settings

Diagnostics go through the `log` facade, with flexi_logger as the writer. The pick and the ones weighed against it:

| Candidate | Licence | Last release | Platforms | Build cost | What it adds |
|---|---|---|---|---|---|
| flexi_logger 0.32 (picked) | MIT OR Apache-2.0 | 0.32.1, 9 Dec 2026 | Linux, Windows, Android, macOS, everything the `log` crate runs on | two deps beyond `log` (jiff for timestamps, nu-ansi-term for colours) | size and time rotation with a kept count out of the box, file plus console duplicate, per level filtering |
| tracing-appender 0.2 | MIT | 0.2.6, 15 Dec 2026 | same | pulls all of `tracing` and its subscriber macros | rolling file appender, but it is a backend for `tracing`, not for `log`, and this repo logs through `log` everywhere |
| fern 0.7 | MIT | 0.7.1, 15 Dec 2024 | same | one dep | a simple writer with no rotation at all; rotation would be home made, which the rules forbid |

The log goes to a rotating file in the app data directory and to the console at warn and above. The level is set by `VEHICLEBENCH_LOG`, or by the `log.level` key in the settings store. Rotation size and kept count come from the same store. Every error is logged with its cause chain, a panic hook writes the backtrace, and every long operation logs start, end and duration at the transport and write layers (`crates/elm/src/logged.rs`).

The settings store is the source of truth for every setting the app and the CLI change at run time. A `settings.toml` file, if it exists and the store is empty, is read once as a seed and then left in place; nothing is ever written back into it. `vehiclebench config get|set|export|import` and `vehiclebench log path|tail|export|level` read and change it without the window, in text or `--json`.

## Crates

| Crate | What it does |
|---|---|
| `crates/link` | The `Link` trait (send bytes, read until a prompt or a timeout, set the timeout, close) and its transports: serial tty (USB and Bluetooth classic through `/dev/rfcommN` on Linux, `COMn` and `\\.\COMn` on Windows), Wi-Fi TCP, Bluetooth LE (feature `ble`), an in-memory pipe for tests, a recording wrapper that writes a session log, and for Android the RFCOMM and GATT packet carriers and the CDC ACM, FTDI, CH340 and CP210x USB serial drivers, reached through JNI |
| `crates/elm` | ELM327 and STN command layer: init sequence, reply parsing, ISO-TP reassembly of multi-frame lines, adapter identification, clone checks, protocol detection, OBD-II reads, `ElmTransport`, ISO-TP carried through the adapter (`ATSH`, `ATCP`, `ATCRA`, `ATCAF0`, `ATFCSH`, `ATFCSD`, `ATFCSM1`, `ATR0`), and `ElmKwp`, KWP2000 through the adapter on protocols 4 and 5 (`ATSP4`/`ATSP5`, `ATIIA`, `ATSI`/`ATFI`, `ATKW`, `ATSH 81 10 F1`, `ATPC`) |
| `crates/isotp` | ISO 15765-2: single, first, consecutive and flow control frames, block size, STmin, padding, 11 and 29 bit ids, physical and functional addressing, N_Bs and N_Cr timeouts. Runs on any `CanBus`: an in-process bus for tests, or Linux SocketCAN (feature `socketcan`) |
| `crates/uds` | ISO 14229 client: 0x10 session control, 0x3E tester present, 0x22 read data by identifier with the standard F1xx names, 0x19 read DTC information (0x01, 0x02, 0x04, 0x06, 0x0A), 0x14 clear framing (sent only through `crates/writes`), 0x27 seed and key with a pluggable key algorithm (none shipped), named negative response codes, 0x78 response pending |
| `crates/kwp` | KWP2000 (ISO 14230) over K-line: frame format and checksum, 5 baud init, fast init, P1 to P4 and W1 to W5 timing, services 0x1A, 0x21, 0x18, busy and pending answers, and the `KwpService` trait shared with `ElmKwp`. Write services are refused on every KWP request path. A dumb KKL cable driver is behind feature `kline`; it times every break level it drives |
| `crates/obd` | Generic OBD-II decoding: service 01 formulas, supported PID bitmaps, DTC bytes, VIN |
| `crates/elm-sim` | An ELM327 simulator with a scripted OBD-II car, a UDS ECU on CAN and a KWP2000 ECU on K-line (buses `kwp-5baud` and `kwp-fast`, through `kline-sim`), in process or as a TCP server (`elm-sim`), a CAN bus ECU server, and a replay mode for recorded session logs |
| `crates/can-net-sim` | A CAN network simulator: several control units from a TOML file on buses with real frame timing, arbitration, error states, ISO-TP and UDS timing, broadcasts, a gateway, a control protocol and a SocketCAN bridge |
| `crates/kline-sim` | A simulated K-line ECU for the `kwp` tests: both inits, key bytes, P3 checks, NRC 21 and 78 |
| `crates/j2534` | J2534 pass-thru devices: loads a J2534 library with `libloading` and wraps PassThruOpen, Connect, ReadMsgs, WriteMsgs, StartMsgFilter and Ioctl; finds installed devices in the Windows registry (`HKLM\SOFTWARE\PassThruSupport.04.04`, both views, with a check that the DLL is the same bitness as the process), `~/.passthru/*.json`, `/usr/share/passthru/*.json` and `/usr/share/passthru/0404/devices/*.toml`; carriers for ISO 15765 (flow control filters per ECU), raw CAN and ISO 9141 and ISO 14230 (the device does the fast or 5 baud init). Errors name the PassThru status code, the function and the device |
| `crates/j2534-sim` | A J2534 library (`j2534_sim.dll` on Windows, `libj2534_sim.so` on Linux, a cdylib) that answers from `can-net-sim` on CAN and ISO 15765 and from `kline-sim` on ISO 9141 and ISO 14230, so the whole J2534 path runs with no cable |
| `crates/xtool` | The XTOOL A30M vehicle interface, from our own notes in `docs/sources/xtool-a30m.md`: the `55 AA` host and `AA 55` answer frames (16 bit sequence, length and its complement, XOR check byte), the `CF 33` header with no acknowledge, the batch of sub-commands, typed sub-commands (`60 C9`, `60 20`, `60 C0`, `60 05`, `60 02`, `60 12`, `60 03`, `60 0E`, `61 17`, `61 18`, `61 05`, `61 04` with the packed 11 and 29 bit CAN layout), the acknowledge then data answer, the sequence echo check, resync on `AA 55`, the 6144 byte answer limit, and carriers for ISO 15765 (a `CanBus` under the ISO-TP channel) and KWP2000 on K-line. `60 C8`, `60 CA` and `60 FE` (boot loader, firmware block, work mode) are refused by the codec on every path |
| `crates/xtool-sim` | An A30M simulator (`xtool-sim`) on an in-memory pipe or a pseudo terminal, with `can-net-sim` on CAN and `kline-sim` on K-line behind it, an acknowledge for each frame and the sequence echo. `--lose-ack`, `--bad-check` and `--wrong-seq` (a frame number or `all`) put faults in |
| `crates/cli` | The `vehiclebench` command line tool |
| `crates/log` | The logging facade setup on the `log` crate with flexi_logger behind it: file plus rotating console, size rotation with a kept count, the crash hook, the startup block, tail and export helpers, and the settings store the log level and rotation come from |
| `crates/linkopen` | The link opener shared by the CLI and the MCP server: parses the `--link` strings and opens each one (simulators, replay, Wi-Fi, serial, BLE, SocketCAN, slcan, gs_usb, K-line, J2534, XTOOL, DoIP) and the OBD carriers built on them |
| `crates/mcp` | The MCP server (`vehiclebench mcp serve`, rmcp 3.2): read only tools for an agent over stdio or streamable HTTP, simulator mode, no GUI dependency. See `docs/mcp.md` |
| `crates/modules` | Module discovery, read only: who answers 7DF and 18DB33F1 (01 00 and 3E 00), a paced sweep of 7E0 to 7E7 and 18DA00F1 to 18DAFFF1 (3E 00, a short wait per address), then per module F187 F18A F18C F191 F195 F197 F190 (or KWP 1A 87 to 97, or 09 0A for OBD only modules) and the fault count (19 01, KWP 18 02, or mode 01 PID 01). A guard refuses any request that is not one of those reads; session 03 is sent only where a scan profile asks, with tester present, and the module goes back to 01. Scan profiles (`data/scan/*.toml`, generic examples only) add addresses, names, buses and gateways. Renders a table, a text map, CSV, JSON and a job sheet. Cancel and progress for the app |
| `crates/writes` | The one write gate every write goes through: OBD mode 04, UDS 0x14, and UDS 0x31 and 0x2E as framework only (no maker routines or identifiers shipped). A per ECU confirmation token with a fresh nonce that expires after 60 s, battery and session checks before sending, and "done" only from the ECU's positive reply. Also the verified-on records in `data/verified/*.toml` |
| `crates/app` | The desktop and Android app on the egui_bench look: connect, codes, live data, vehicle, settings |
| `crates/calib` | Calibration definitions as data, with no ECU traffic: scalars, curves, 2D and 3D maps, shared or own axes (stored, fixed or labels), u8 to u32, i8 to i32 and f32 in either byte order, row or column order, strides, bit masks, linear or formula scaling with its inverse, units, min and max, categories. Reads and writes a parameter in an image in memory with exact byte placement, refuses values outside the definition's limits or the storage type, and diffs two images through one definition. Safety rules before a save or flash (`docs/calibration-safety.md`): hard and soft limits from editable TOML limit kinds in `data/limits`, monotonic axes, typed confirmation before zeroing a protection map, per cell change against stock, neighbour jump warnings, crc32 and additive sum checksums (unknown families refused), and stock backups by hardware number, software number and VIN with SHA-256 tune records. Imports a user's TunerPro XDF (XML form) and RomRaider or ECUFlash XML (both element forms, with base and include roms); objects it cannot model (XDF patches, flipped tables, unknown type flags) are listed as skipped, never guessed. Our own definitions are TOML. No definition and no image is shipped: the test files in `crates/calib/tests/defs` are hand written and synthetic |

## Code descriptions

`data/dtc/generic.vldb` is a vbdb pack listing the generic codes that SAE J2012 2002 confirms. No source wording is stored in it: each row names a part, a fault and a place (bank, sensor, unit, cylinder, letter, number) as `part|fault|bank|sensor|unit|cylinder|letter|number|module`, and `obd::dtc_meaning` renders the sentence from our own vocabulary (`crates/obd/src/vocab.rs`). Codes outside the table, maker codes and reserved ranges fall back to system, range and group. `scripts/dtc/build_generic.py` rebuilds the pack from the J2012 scan and the Wal33D list fetched outside the repository (method in `docs/sources/dtc_crosscheck.md`), and `cargo run -p obd --example generic_codes` prints every rendered line. The pack ships inside the binary (`include_bytes!`, 64 KB), so the CLI needs no data folder for generic codes.

Maker wording comes from vbdb packs loaded at startup from the data folder (`docs/data/vbdb.md`): the CLI picks a make with `--make HYUNDAI`, the app with `VEHICLEBENCH_MAKE=HYUNDAI`. The picked make wins, then the shipped generic pack, then `generic.vldb` in the data folder, then the summary.

## What works

- `vehiclebench scan`: identifies the adapter (`ATZ`, `ATI`, `STI`, `STDI`, `STMFR`, `AT@1`, `ATRV`), runs the clone checks, finds the protocol with `ATSP0` and `ATDPN`, tests a multi-frame read (`0902`) and lists the supported service 01 PIDs from the 00, 20 and 40 bitmaps.
- `vehiclebench read-dtc`: stored (mode 03) and pending (mode 07) codes per ECU, on CAN and on K-line style replies, each with its description (see Code descriptions below). `freeze`, `uds dtc` and `kwp dtc` show the same line under each code.
- `vehiclebench live 0C 0D 05`: service 01 values with their formulas. `--count 0` keeps reading.
- `vehiclebench vin`: mode 09 PID 02, single and multi-frame.
- `vehiclebench freeze`: each stored code with the freeze frame it stored (mode 02 PID 02 names the code, the frame's own PID bitmaps say what was kept), frame by frame from 0. A frame whose code is no longer stored is listed after them.
- `vehiclebench readiness`: per control unit, the MIL, the stored code count, spark or compression ignition, and each monitor complete, not complete or not on this car, since the codes were cleared (mode 01 PID 01) and this drive cycle (PID 41, when supported).
- `vehiclebench tests`: mode 06 results. On CAN each result is a monitor id (MID), test id, unit and scaling id, value, min and max, scaled from the unit and scaling table and marked pass or FAIL. Test ids from 80 up are maker defined and shown by number. On older protocols the answer is a test id, a component id and one limit whose kind is in the top bit of the component id; the values stay raw with a note, as their scaling is set by the maker.
- `vehiclebench modules`: every control unit with its identity, fault count, protocol and bus, read only (see `crates/modules`). `--map` prints the buses and gateways as text, `--json` prints the scan alone on stdout, `--by-faults` sorts, `--csv FILE` and `--report FILE` save the list and a job sheet. `--profile` takes a shipped scan profile or a file; without it one is picked by simulator network or VIN, and `--no-profile` turns that off. `--wait-ms` sets the wait per swept address and `--no-sweep-29` skips the 256 address 29 bit sweep.
- Clone detection, from `docs/sources/elm327_adapters.md`: a version string Elm Electronics never shipped (v1.5, v2.2 and so on), `AT@1` refused, `ATCTM1` refused by a chip that claims v2.1, a multi-frame answer that comes back short. STN chips are found by `STI`. A suspect adapter is reported, not refused: the command timeout is doubled and the failing checks are printed.
- An unknown device gives an error that lists each command sent and what came back.
- `vehiclebench clear --ecu 7E0 --confirm 7E0`: OBD mode 04 to one control unit on CAN (the header is set to that ECU, not the broadcast address). It lists what is lost, says whether the function has a verified-on record, reads the battery with `ATRV` and refuses below 11.5 V or above 15.5 V, and reports "done" only on the positive reply 0x44. A negative or missing reply is "not done" with the NRC name. Without `--confirm`, or with another address, nothing is sent. K-line and J1850 clears are refused, as there a clear reaches every control unit.
- `vehiclebench uds read-did F190 F187 F18C F195`: standard data identifiers with their names, as text and hex. Several identifiers go in one request when asked together through the library.
- `vehiclebench uds dtc`: count and list by status mask with every status bit named, `--supported` (19 0A), `--snapshot P0300` (19 04) and `--extended P0300-00` (19 06).
- `vehiclebench uds session 3`: session control with the P2 and P2* the ECU reports, then F186 to show the active session.
- `vehiclebench uds clear --confirm 7E0`: service 14 through the same write gate. It also reads F186 and refuses outside the default and extended sessions. The battery comes from `ATRV`, or from F442 on SocketCAN. `--allow-ecu` still works as another name for `--confirm`. A plain UDS or OBD request for a write service (0x14, 0x2E, 0x2F, 0x31, 0x34 to 0x37, 0x3D, mode 04 and 08) is refused in the library before it is sent.
- Verified-on records: `data/verified/<function>.toml` holds, per function, the cars it was run on (ECU address or make and model, adapter, date, who). They ship empty, so the app and CLI say "never verified on a real car".
- `vehiclebench ecu read --out stock.bin`: reads the whole calibration flash of one control unit over UDS 0x23 in the programming session, after the seed and key, and writes the image, `stock.bin.toml` with the hardware number (F191), software number (F188), VIN and SHA-256 of both, and the stock backup under the data folder (`--backups DIR`), which is never replaced by a different image. `ecu tune --out tune.bin --set "Idle target=900"` makes a tune from that backup through the `calib` limits and checksums. `ecu write --tune tune.bin --confirm 7E0 --min-volts 12.5` flashes it: identity against the backup and the tune record, the tune's checksums and limits, the battery against the range you give (no default), the session, then erase (0x31), request download (0x34), transfer (0x36, a block with no answer is sent again), exit (0x37), the check routine (0x31), a read back compared byte for byte, and a reset. "Done" needs every positive reply and the read back. A failure after the erase says so and names the way back: retry, or `ecu restore --confirm 7E0`, which writes the stock backup the same way. Flash families are data in `data/flash`; the only one shipped is `simflash`, the simulator's, with the simulator's own key. No maker seed and key or memory layout is shipped, so a real control unit is refused. The flash function shows "never verified on a real car" until `data/verified/uds_flash.toml` has a record for the family.
- `uds` takes `--tx` and `--rx` for another ECU (default 7E0 and 7E8, or 18DA10F1 and 18DAF110 on 29 bit CAN) and `--p2-ms`.
- An NRC 0x78 answer extends the wait by P2* (taken from the session answer, at least 5 s) up to 30 s in all, and the CLI says how many came. When an ELM327 has already printed its prompt after a 0x78, the error says the adapter stopped listening, not that the ECU kept the request pending.
- `--record FILE` writes every line sent and read; `--link replay:FILE` and `elm-sim --replay FILE` play it back.
- The app has a Record switch in the header that writes the same log, with VINs and serial numbers scrubbed unless Settings turns that off. Connect with the recording link replays one. The export tab saves the picked live values as CSV (timestamp column, units in the header) and runs a trip log at a chosen interval.
- `vehiclebench kwp ecu-id 90 91 94`: KWP2000 service 1A with the option names. `kwp local-id 01 02`: service 21, bytes as sent (local identifiers are maker specific). `kwp dtc --status 00 --group FF00`: service 18 with each status byte. `--init fast` (default) or `--init 5baud`, `--ecu 10`, `--init-address 33`. Through an ELM327 the adapter does the init on protocol 5 (`ATFI`) or 4 (`ATSI`) and the requests go physical with `ATSH 81 10 F1`; with `--link kline:/dev/ttyUSB0` (feature `kline`) vehiclebench drives the KKL cable itself. NRC 21 is asked again, NRC 78 is counted, a wrong init says which to try.
- `vehiclebench --link kline:/dev/ttyUSB0 kwp pulse-test`: drives the 25 ms fast init pulse and the 5 baud address on the break line with no ECU, and prints how long each level was held as this computer saw it.

Coverage is generic OBD-II and standard UDS only. No maker data is used, no seed to key algorithm is shipped.

## What is simulator only so far

Verified on real devices, 7 Dec, Linux 6.12 desktop, no car and no bus (details in `docs/hardware/adapters.md`):

- vLinker FS (STN1170 v4.3.2, USB 0403:6015): `vehiclebench --link serial:PATH@115200 scan` ran ATZ, ATI, STI, STDI, STMFR, AT@1, ATRV and ATSP0, then `0100` gave UNABLE TO CONNECT. This proves serial access and the identification path only, not any OBD protocol.
- CANable2 (`16e7497-dirty github.com/normaldotcom/canable2.git`, slcan, CDC ACM): `V` and `E` answer. This firmware never acknowledges commands and has no loopback mode (only `M1` silent), so slcan loopback is NOT verified and `open_loopback` cannot work on it. Details and bytes in docs/hardware/adapters.md.

Everything above runs in the tests against `elm-sim`, over the in-memory pipe, a loopback TCP socket and a pseudo terminal. ISO-TP and the `uds` commands also run over a real Linux `vcan0` with SocketCAN (`scripts/vcan-test.sh`, which makes the interface in a user and network namespace, so it needs no root; in CI it uses `sudo`). Nothing has run against a real adapter, a real CAN bus or a real car yet. In particular these are unverified on hardware:

- Reading and flashing ECU memory: only the `flash` simulator network (`data/sim/flash.toml`, `--sim-flash-fault` puts in a dropped block, a power loss mid write, a refused erase or check, or a stuck byte) has been read and flashed. No real control unit, bootloader, block length or erase timing has been tried.
- the EV battery profiles `data/vehicles/kia-egmp.toml` and `vw-meb.toml` (`vehiclebench battery`, the Battery tab). Kia byte positions come from one community lineage, and the MEB layout is the VW e-Up one. Nothing was read from a real EV6 or Q4 e-tron, so both profiles are `confirmed = false`;
- the BLE transport and its layout detection (FFF0 with FFF1 and FFF2, 18F0 with 2AF0 and 2AF1, FFE0 with FFE1, Nordic UART, Microchip UART, then any service with one notify and one write characteristic), which comes from client code, not vendor documents;
- the Wi-Fi default 192.168.0.10 port 35000;
- the clone checks on a physical clone. The simulator "clone" profile reproduces the documented behaviour: it claims v2.1, refuses `AT@1` and `ATCTM1`, and drops consecutive frames of multi-frame answers;
- timing on slow K-line buses.
- ISO-TP through an ELM327: the simulator follows the datasheet for `ATCAF0`, `ATFCSM1`, `ATCRA` and `ATR0`, but sending a multi-frame request through a real chip (first frame, wait for the flow control, consecutive frames with responses off) has not been tried. Clones may not accept `ATFCSM1` or `ATCP`.
- UDS against any real ECU: the identifiers, status bytes and NRC handling are tested against the simulated ECU and against answers written from the public service layout, not against captures from a car. The logs in `tests/fixtures/*.log` were recorded from the simulator with `--record`.
- KWP2000 has run only against `kline-sim`, directly and through `elm-sim` on protocols 4 and 5. Unverified on hardware:
  - the break timing of USB serial chips. `kwp pulse-test` on a pseudo terminal holds every level within 1 ms of the target, but that measures the host around `TIOCSBRK` and `TIOCCBRK`, not the wire. FTDI, CH340 and CP210x each pass break to the chip through a USB control request, and the time from that request to the line moving, and whether a chip holds a break at all for 25 ms, is unknown. It needs a scope or logic analyser on the K-line of each chip while `pulse-test` runs;
  - the echo check and the W1 to W4 windows on a real KKL cable and ECU;
  - the ELM327 side: what a real chip prints for `ATFI`, `ATSI` and `ATKW` is taken from the datasheet (pages 17 to 39), and what clones do with `ATIIA`, `ATFI` and a physical `ATSH 81 xx F1` header is not known. An ELM327 sends at most 7 data bytes per request and hears only what arrives before its prompt, so a slow NRC 78 answer can be missed (the error says so);
  - any real ECU's key bytes, ECU id options, local identifiers and status bytes.
- SocketCAN on a physical interface such as `can0` (bit rate set with `ip link set can0 type can bitrate 500000`).
- slcan and gs_usb on a real CANable or WiCAN, on Linux, Windows (`ssh win`) and an Android tablet, in both firmwares, in loopback and on the bench with a vLinker FS: only `crates/canif-sim` has run, written from the Lawicel and Linux gs_usb driver structs, so a misreading of those would not show. The gs_usb open sequence fixture `tests/fixtures/gsusb_open_500k.txt` was produced by the simulator, not captured from hardware. Windows runs the build, the tests and `vehiclebench can list` (no board attached). On a 1280x800 Android 34 x86_64 tablet emulator the app starts on both CAN forms and a connect with nothing plugged in shows a clear message and does not crash; the Android USB host path with a real board, and the USB permission prompt, have not run. Replacing `tests/fixtures/gsusb_open_500k.txt` with a real capture waits for the board.
- J2534 on any real device (OpenPort 2.0, Mongoose and others), on Linux and on Windows: only `crates/j2534-sim` has been loaded (as `libj2534_sim.so` and as `j2534_sim.dll`). The registry reader, the 32 bit refusal, COM port naming and WinRT Bluetooth LE have run on no real dongle. The 64 bit layout of `PASSTHRU_MSG` follows the open OpenPort library's header (`unsigned long` fields, 32 bit on Windows); a library built with other field sizes would not match.
- The XTOOL A30M: everything runs only against `xtool-sim`, which was written from the same notes as the client, so it cannot catch a reading of the notes that is wrong. Each of these is one named constant or option in `crates/xtool`, so a live probe can fix it in one place:
  - the battery voltage scale of `60 20`, `VOLTAGE_VOLTS_PER_BIT` (1/256 V per bit, a guess: the notes' example `0C 1C` reads 12.1 V with it);
  - the unit of the four `60 03` times, `TIMING_UNIT_MS` (taken as milliseconds);
  - who splits ISO 15765 messages longer than 7 bytes, `FLOW_CONTROL_BY_VCI` (off: vehiclebench sends `60 0E 00` and does the first frame, flow control and consecutive frames itself, one `61 04` per CAN frame);
  - that protocol `07` with `60 12` at 500 or 250 kbit/s is plain ISO 15765, `PROTOCOL_CAN`, and that `01` (fast init flag `01`) and `02` are KWP2000 and ISO 9141, `PROTOCOL_KWP2000` and `PROTOCOL_ISO9141`;
  - that a setup sub-command answers one status byte, `00` for done (`SETUP_DONE`), that the control byte of `61 04` is `00` (`SEND_CONTROL`), that the 5 baud init answers `55 KB1 KB2`, and that the VCI sends CAN frames it hears after a send as frames of their own with the last sequence;
  - that the A30M speaks classic SPP at all (the notes point there; the BLE layout `FEE7` with `36F5` and `36F6` is known as well), and at what baud rate an rfcomm tty should be opened (115200, which does not matter for rfcomm);
  - the identity (`60 C1`) is not read: XTOOL's app decodes it with constants, and whether to read that routine is the user's decision. The firmware version (`60 C0`) is shown instead.

The parser fixtures in `crates/elm/tests/fixtures/elm327_datasheet.txt` are the worked examples from the ELM327 datasheet, with the page of each one.

## Pointing the CLI at a dongle

Build it with `cargo build --release`, `cargo build --release --features ble` for Bluetooth LE (on Linux that needs `libdbus-1-dev`, `pkg-config` and a running BlueZ; on Windows nothing extra), `--features socketcan` for SocketCAN (Linux only), or `--features kline` for a dumb KKL cable.

```
vehiclebench --link COM3 scan
vehiclebench --link serial:COM10@115200 live 0C 0D 05
vehiclebench j2534 list
vehiclebench --link j2534:sim vin
vehiclebench --link xtool:COM7 scan
```

On Linux:

```
vehiclebench --link sim scan
vehiclebench --link sim:clone scan
vehiclebench --link sim:genuine:iso9141 read-dtc

vehiclebench --link /dev/ttyUSB0 scan
vehiclebench --link serial:/dev/ttyUSB0@115200 live 0C 0D 05

sudo rfcomm bind 0 AA:BB:CC:DD:EE:FF 1
vehiclebench --link /dev/rfcomm0 read-dtc

vehiclebench --link tcp scan
vehiclebench --link tcp:192.168.0.10:35000 vin

vehiclebench --link ble:vLinker scan
vehiclebench --link ble:AA:BB:CC:DD:EE:FF --ble-scan-s 10 scan

vehiclebench --sim uds read-did F190 F187 F18C F195
vehiclebench --sim uds dtc --supported --extended P0300-00
vehiclebench --link /dev/ttyUSB0 uds --tx 7E1 session 3
vehiclebench --link socketcan:can0 uds read-did F190
vehiclebench --link slcan:/dev/ttyACM0 uds read-did F190
vehiclebench --link slcan:COM5?bitrate=250000 scan
vehiclebench --link gsusb: uds read-did F190
vehiclebench --link gsusb:?listen monitor --seconds 10
vehiclebench can list
vehiclebench --link sim --record session.log uds read-did F190
vehiclebench --link replay:session.log uds read-did F190

vehiclebench --link sim:genuine:kwp-fast kwp ecu-id 90 91 94
vehiclebench --link sim:genuine:kwp-5baud kwp --init 5baud dtc
vehiclebench --link sim-kline kwp local-id 01 02
vehiclebench --link /dev/ttyUSB0 kwp --ecu 10 ecu-id
vehiclebench --link kline:/dev/ttyUSB0 kwp --init 5baud dtc
vehiclebench j2534 list
vehiclebench --link j2534:sim scan
vehiclebench --link j2534:sim uds read-did F190
vehiclebench --link j2534:sim kwp ecu-id 90 91 94
vehiclebench --link j2534:sim kwp --init 5baud dtc
vehiclebench --link j2534:sim?network=car29 vin
vehiclebench --link j2534:OpenPort read-dtc
vehiclebench --link j2534:/usr/lib/j2534/libop20pt32.so@250000 uds read-did F190

sudo rfcomm bind 0 AA:BB:CC:DD:EE:FF 1
vehiclebench --link xtool:/dev/rfcomm0 scan
vehiclebench --link xtool:/dev/rfcomm0 read-dtc
vehiclebench --link xtool:/dev/rfcomm0 uds read-did F190
vehiclebench --link xtool:/dev/rfcomm0 kwp --init 5baud ecu-id
vehiclebench --link 'xtool:/dev/rfcomm0?can=250000' vin
vehiclebench --link xtool:ble:A30M- scan
vehiclebench --link xtool:sim:ev scan
```

- XTOOL A30M: `xtool:PATH` is the A30M bound to an rfcomm tty (its Bluetooth name starts `A30M-`), `xtool:ble:NAME` its LE variant in a `ble` build (service `FEE7`, 20 byte writes), and `xtool:sim[:NETWORK]` the built in `xtool-sim`. Every command works: the OBD commands and `uds` on ISO 15765 (11 bit then 29 bit, 500 then 250 kbit/s, or `?can=250000`), `kwp` on K-line with `--init fast` (protocol `01`) or `--init 5baud` (protocol `02`, the VCI does the init). `--verbose` prints every frame sent and read. To try it with no dongle, run `cargo run -p xtool-sim -- --network ev`, which prints a pseudo terminal path to use as `xtool:/dev/pts/N`. Nothing has been sent to a real A30M yet; see what is unverified above.

```

- J2534: `j2534:NAME` picks a device from `vehiclebench j2534 list` by name or vendor, `j2534:PATH` loads that `.so`, `@BITRATE` sets the CAN bit rate (default 500000) or the K-line baud rate (default 10400). Every command runs on it: the OBD commands and `uds` on the ISO 15765 channel (11 bit first, then 29 bit), `kwp` on ISO 14230 with `--init fast` or ISO 9141 with `--init 5baud`. `j2534:sim` is `libj2534_sim.so`, found beside the program (or set `VEHICLEBENCH_J2534_SIM_LIBRARY`); `?network=ev`, `allow_clear=1`, `refuse_clear=1` and `volts=11.0` set it up, joined with `;`. `VEHICLEBENCH_J2534_DIRS` adds folders to search for device files. Notes on the API, the Linux file conventions and the OpenPort 2.0 USB protocol are in `docs/sources/j2534.md`. No real J2534 device has been tried.

- USB: the adapter is a tty, usually `/dev/ttyUSB0` or `/dev/ttyACM0`. Your user needs to be in the `dialout` (or `uucp`) group. Cheap adapters run at 38400 baud, others at 115200.
- Bluetooth classic: pair the adapter (the PIN is usually 1234), then bind it to an rfcomm tty as above and use that path.
- Wi-Fi: join the adapter's own network, then `tcp` uses 192.168.0.10:35000. Give the address if yours differs.
- BLE: give the address or part of the advertised name. The service layout is found on its own.
- KKL cable: `kline:PATH` is a USB serial K-line cable with no chip of its own, such as the FTDI, CH340 or CP210x based "VAG KKL" cables. vehiclebench makes the init pulses with the serial break line and checks the echo of every byte it sends. An ELM327 on a serial port is `serial:PATH` or a bare path, and does the init itself.

`--verbose` prints every command and answer, `--timeout-ms` and `--search-timeout-ms` change how long to wait.

## Simulator

```
cargo run -p elm-sim -- --listen 127.0.0.1:35000 --profile clone --bus can11
vehiclebench --link tcp:127.0.0.1:35000 scan
```

Profiles: `genuine` (v2.1), `clone` (fake v2.1), `clone-v15`, `stn` (OBDLink MX+ style), `slow` (300 ms per answer, a new byte interrupts with `STOPPED`), `unknown` (answers everything with `ERROR`). Buses: `can11`, `can29`, `iso9141`, `kwp-5baud`, `kwp-fast`, `none`. The car answers mode 01 (PIDs 00, 20, 40, 01, 04, 05, 0C, 0D, 0F, 11, 1C, 1F, 2F, 42), modes 03, 07 and 0A, mode 09 PIDs 00, 02, 04 and 06, and refuses mode 04 unless started with `--allow-clear`. `--moving` makes engine speed, speed, load and throttle change on every read.

## The app

```
cargo run --release -p vehiclebench-app
cargo run --release -p vehiclebench-app --features ble
```

- Connect: the built in simulator (pick its profile and bus, or a CAN network: a shipped one or a file), one Bluetooth list (paired classic devices and LE adverts merged by address or name, with a badge; the carrier and the adapter type, XTOOL A30M or ELM327 or STN, are detected, and can be forced under advanced), one Serial list (USB and Bluetooth COM ports by their friendly name, same detection), a Wi-Fi address, one CAN group (SocketCAN interfaces read from /sys/class/net on Linux and Android, slcan and gs_usb adapters; the bit rate is set only where the app has the privilege), a J2534 pass-thru device on the desktop build, or `sim:ev` as a serial port for the simulated A30M. It shows the chip, what it says about itself, the battery voltage, the protocol and each clone check, and a clone warning in plain words.
- Modules: the first tab after Connect. Scan modules runs the discovery in `crates/modules` with a progress line and a stop key, then lists every module: address and response id, name (F197, else the scan profile's, else unknown module), part and software numbers, the fault count as a badge (amber for pending only, red for confirmed), protocol and bus. Sort by address or by faults. A profile module that did not answer stays listed, greyed, as no answer. Network map draws each bus as a line with its modules as boxes coloured by state, and the gateways between buses. Tapping a row or a box opens the module's identity, its codes (19 02, 18 02 or mode 03), and its OBD live values. Export saves the list as CSV and a Markdown job sheet with the VIN, date and adapter.
- Codes: stored (mode 03), pending (mode 07) and permanent (mode 0A), with the freeze frame (mode 02) under each stored code that has one. Each generic code confirmed in SAE J2012 2002 shows a description in our own words, such as `Bank 1 sensor 2 oxygen sensor: circuit voltage low`. Any other code shows what its own structure says: system, standard or maker range, and for generic powertrain codes the group. Clear codes is live once settings has Allow writes to the car on (off at every start). It opens a dialog that names the control unit, lists what is lost (codes, freeze frames, readiness monitors reset), says it was never verified on a real car, and sends only after the control unit's address is typed. The result card shows the ECU's own reply, and codes are read again after a confirmed clear.
- Readiness: per control unit the MIL, stored code count and how many monitors are ready, then each monitor complete or not since the clear and for this drive cycle.
- Tests: the mode 06 results per control unit with value, min, max and pass or FAIL.
- Live data: toggle any supported PID with a formula, values with units and a rolling chart.
- Vehicle: VIN with the maker and country where the shipped vPIC sample has its prefix, calibration ids (mode 09 PID 04), CVNs (PID 06) and every control unit that answered a scan, with the ones a network file names but that stayed silent.
- Tuning: a map editor for a calibration image and its definition (our TOML, a TunerPro XDF or RomRaider XML), with nothing sent to a car. The parameter tree is grouped by category, with search. Maps show axis labels and units and a colour scale, modified beside stock on a wide screen and one at a time on a phone; curves are a plot over the same table; scalars are a value with stock beside it; 3D maps page through their third axis. A cell, a row, a column, a block (shift click or shift and the arrow keys) or the whole map can be set, added to, multiplied, interpolated from its corners or smoothed, with undo and redo (Ctrl+Z, Ctrl+Y). Every edit runs the `crates/calib` checks while it is typed: an out of limit cell is marked red and the edit is refused; soft limit cells and a zeroed protection map are marked and need their typed confirmation on save. Compare lists every changed parameter with its smallest, largest and percent change, and the change in every cell. Save keeps the stock image under the ECU's hardware number, software number and VIN, corrects and verifies the checksums, and writes the image and its tune record (stock hash, definition hash, image hash, confirmations, every changed cell) to `tuning/tunes` in the data folder. The practice ECU (`data/tuning/practice.toml`, its image made by the app) is made up, for trying the editor.
- Flash: read a control unit's calibration flash to a file and keep it as the stock backup, flash a tune saved with its record (the Tuning tab saves them to `tuning/tunes`), or restore the backup, with the same checks as `vehiclebench ecu`. A stage rail and a progress bar follow the write; cancel works until the erase starts and is refused after it. Writes need the Allow writes switch, a lowest battery voltage picked on the tab, and the control unit's address typed in the dialog. A failed write shows the recovery and keys to retry or restore.
- Settings: answer and search timeouts, the live data pause, the LE scan time, raw adapter detail under each error, and the Allow writes to the car switch. Everything but the switch is kept between runs.

The link runs on its own thread. The window never waits on the adapter, and every error is a sentence saying what to do, with the raw exchange behind the details switch.

`VEHICLEBENCH_SIM=clone`, `VEHICLEBENCH_WIFI=127.0.0.1:35000`, `VEHICLEBENCH_J2534=sim`, `VEHICLEBENCH_XTOOL=sim:ev`, `VEHICLEBENCH_CONNECT=1`, `VEHICLEBENCH_LIVE=1`, `VEHICLEBENCH_TAB=codes` and `VEHICLEBENCH_TUNING=practice` start it already set up. `scripts/headless-shots.sh` runs the release build against `elm-sim` over TCP in a private headless sway and saves screenshots under `target/sway-shots` (`PROFILE`, `TAB`, `SIZE` and `NETWORK` pick what); `scripts/tuning-shot.sh` does the same for the Tuning tab with the practice ECU open.

Android: `packaging/android/build.sh` builds the APK: the Rust library through cargo-ndk, the Kotlin helper in `packaging/android/src` through kotlinc and d8, then aapt2, zipalign and apksigner. `ABI=x86_64` builds for the emulator. `RELEASE=1` makes a release build and needs `KEYSTORE`, `KEYSTORE_PASS`, `KEY_ALIAS` (and `KEY_PASS` if it differs), or `ALLOW_UNSIGNED=1` for an unsigned APK. `BUNDLE=1` (with `KEYSTORE`) also builds a signed `vehiclebench.aab`, using `BUNDLETOOL` (a bundletool jar, default `~/.cache/agentbench-android/bundletool.jar`). On Android the Connect page offers:

- Bluetooth classic: the adapters paired with the phone, opened as an RFCOMM socket on the serial port profile (UUID 00001101-0000-1000-8000-00805F9B34FB). On Android 12 and newer the app asks for Nearby devices (`BLUETOOTH_CONNECT` and `BLUETOOTH_SCAN`) when this link is picked, and shows an allow Bluetooth key until it is granted. A phone with no Bluetooth says so and keeps Connect off.
- USB: devices on the USB host port, with the chip named. CDC ACM, FTDI (0403:6001, 6006, 6014, 6015), CH340 (1a86:5523, 7522, 7523) and CP210x (10c4:ea60, ea61, ea70, ea71, ea80) are driven from Rust in `crates/link/src/usb_serial.rs`; Kotlin only moves the control and bulk transfers. A device without permission shows an allow USB key that opens the system prompt.
- Bluetooth LE: a scan lists what answers, and the same service layouts as the desktop `ble` build are tried (`crates/link/src/ble_layout.rs`), through the platform GATT API.
- Wi-Fi and the simulator, as on the desktop.

Settings are kept in `settings.toml` in the app's files dir (`/data/user/0/io.v0l.vehiclebench/files`). A debug build started with `--es fake HOST:PORT` adds a fake Bluetooth classic adapter, a fake LE adapter and one fake USB adapter per chip, each a TCP connection to `elm-sim`, so the whole JNI path runs on the emulator, which has no adapters:

```
cargo run -p elm-sim --release -- --listen 127.0.0.1:35111
ABI=x86_64 packaging/android/build.sh
adb -s emulator-5554 install -r target/android/vehiclebench.apk
adb -s emulator-5554 shell am start -n io.v0l.vehiclebench/.MainActivity --es fake 10.0.2.2:35111 --es link usb --es usb fake-usb-CH340 --es connect 1
```

Other launch extras: `link` (sim, wifi, bluetooth, ble, usb), `bluetooth`, `ble`, `usb`, `sim`, `network` (a shipped simulator network such as workshop), `wifi` (HOST:PORT), `tab`, `tuning=practice`, `connect=1` and `scan=1` (scan the modules once connected). A release build ignores `fake`.

A `v*` tag runs `.github/workflows/release.yml`, which builds the arm64 release APK and attaches it to a GitHub release. It signs with the repository secrets `SIGNING_KEYSTORE_BASE64`, `SIGNING_STORE_PASSWORD`, `SIGNING_KEY_PASSWORD` and `SIGNING_KEY_ALIAS`. Without them the job warns and ships an APK named `-unsigned`.

Bluetooth classic, LE and USB on Android have run only against the fakes above and the carrier tests in `crates/link/tests/carriers.rs`, not against a real adapter on a phone.

On CAN the same car has a UDS ECU at 7E0 and 7E8 (18DA10F1 and 18DAF110 on `can29`): default and extended sessions (programming is refused with NRC 22), a 5 s S3 timeout back to the default session, tester present, F190, F187, F18C (answered after one NRC 78), F195, F18B and F186, four DTCs with status bytes, a snapshot and extended data for P0300 (extended data after two NRC 78), seed and key on level 01 in the extended session with a test only key (each seed byte inverted), and clear refused with NRC 22 unless `elm-sim --allow-clear` (or `vehiclebench --sim-allow-clear`, or the app's simulator switch "the car accepts a clear"). F442 answers 12.6 V; `vehiclebench --sim-volts 11.0` changes it and the adapter's `ATRV`. `--link sim-can` puts that ECU on an in-process CAN bus with no ELM327 between.

On `kwp-5baud` (protocol 4, answers only the 5 baud init) and `kwp-fast` (protocol 5, answers only the fast init) the car has a KWP2000 ECU at address 10 (the `kline-sim` ECU behind the simulated adapter): key bytes 6B 8F, ECU id 90 (VIN `SIMKLINE000000001`), 91 and 94, local ids 01 and 02 (02 after one NRC 78), three codes with status bytes for service 18, and NRC 11 or 22 for writes. The adapter takes `ATFI`, `ATSI`, `ATIIA`, `ATKW`, `ATPC` and a three byte `ATSH`, puts the length in the format byte, and re-inits after 3 s without a request. `--link sim-kline` puts the same ECU on an in-process K-line with no ELM327 between, for the KKL cable path.

```
cargo run -p elm-sim -- --listen 127.0.0.1:35000 --replay tests/fixtures/uds_session_can11.log
```

plays a recorded log instead: each `>` line is a command, the `<` lines after it are the answer. A command the log does not hold gets `?`, and the names of the missed commands are printed when the client leaves.

## CAN network simulator

`crates/can-net-sim` puts several control units on one or more CAN buses, from a TOML file. Invented networks ship in `data/sim/`: `petrol` (engine and gearbox), `ev` (a gateway in front of five modules on a powertrain bus), `car29` (three modules on 29 bit ids), `kia-egmp` and `vw-meb` (a BMS each), and `workshop` (29 modules on three buses behind two gateways, some answering only a few identifiers, one KWP on CAN, one OBD only and one that never answers). Each module answers the standard identity identifiers it is given. None of it is maker data.

```
vehiclebench sim list
vehiclebench sim check data/sim/ev.toml
vehiclebench sim run petrol --ms 500
vehiclebench sim run ev --realtime --ms 60000 --control 127.0.0.1:35001

vehiclebench --sim-net ev scan
vehiclebench --sim-net data/sim/petrol.toml read-dtc
vehiclebench --sim-net car29 uds --tx 18DA40F1 read-did F187
vehiclebench --link sim-net-can:ev uds --tx 7E4 dtc

cargo run -p elm-sim -- --network data/sim/ev.toml --control 127.0.0.1:35001
cargo run -p elm-sim --features socketcan -- --network petrol --socketcan vcan0
```

`sim check` prints every problem with its line, for example `line 5: module "a": response_id "7XX" is not an 11 bit (7E0) or 29 bit (18DA10F1) CAN id`, and refuses a PID formula that disagrees with SAE J1979. `scan` lists every control unit that answered a functional `01 00` or `3E 00`, with what it speaks, and names the modules in the file that did not answer.

Through `elm-sim --network` the emulated ELM327 talks to the bus: `ATSH` picks one module (or the functional 7DF / 18DB33F1), `ATCRA`, `ATCF` and `ATCM` filter the answers, `ATST` sets the wait, flow control for long answers is sent like the chip does, and `ATMA` prints the broadcast traffic until a key is pressed. In the app, Connect, simulator, car picks a shipped network or opens a file, and Vehicle lists every module found.

`--control` takes one command per line and answers `ok ...` or `error ...`:

```
modules
set engine rpm 2500
release engine rpm
dtc add gearbox P0715 08
dtc clear engine
offline gearbox
online gearbox
load
time
```

### Writing a network file

```toml
[network]
name = "small"
description = "engine and gearbox"
seed = 7

[[bus]]
name = "main"
bitrate = 500000
[bus.errors]
drop_rate = 0.0
delay_rate = 0.0
delay_ms = 3
corrupt_rate = 0.0
sequence_rate = 0.0

[[module]]
name = "engine"
kind = "engine"
request_id = "7E0"
response_id = "7E8"
protocols = ["obd", "uds"]
sessions = [1, 3]
s3_ms = 5000
p2_ms = 50
p2_star_ms = 2000
answer_delay_ms = 2
pending_count = 1
pending_interval_ms = 400
refuse_clear = false
clear_needs_extended = false
vin = "SIMNET00000000001"
calibration_ids = ["SIMENG01"]

[module.security]
level = 1
algorithm = "xor"
constant = 0x5A5A5A5A
seed = 0x11223344
session = 3

[[module.signal]]
name = "rpm"
kind = "sine"
min = 800
max = 3000
period_ms = 4000

[[module.signal]]
name = "speed"
kind = "follows"
source = "rpm"
factor = 0.02

[[module.pid]]
pid = 0x0C
signal = "rpm"
bytes = 2
scale = 0.25

[[module.did]]
id = "F187"
text = "SIM-ENG-0001"

[[module.did]]
id = "F40C"
signal = "rpm"
bytes = 2
scale = 0.25

[[module.dtc]]
code = "P0301"
status = 0x2F
snapshot = "0101F40C1AF8"
freeze = [{ pid = 0x0C, value = 1726 }]
extended = [{ record = 1, hex = "05" }]

[module.readiness]
ignition = "spark"
supported = ["misfire", "fuel", "components", "catalyst", "evap", "oxygen sensor"]
incomplete = ["evap"]
this_cycle = ["evap", "catalyst"]

[[module.test]]
mid = 0x21
tid = 0x81
uas = 0x96
value = -12.5
min = -40
max = 50

[[module.broadcast]]
id = "0C9"
period_ms = 10
jitter_ms = 0.5
[[module.broadcast.signal]]
signal = "rpm"
start_bit = 0
length = 16
byte_order = "little"
scale = 0.25
```

- `kind`: engine, transmission, abs, airbag, body, gateway or other. `protocols`: obd, uds or both.
- Signals: `constant` (`value`), `ramp` and `sine` (`min`, `max`, `period_ms`, `phase_ms`), `random_walk` (`value`, `min`, `max`, `step`, `every_ms`, repeatable from the seed) and `follows` (`source` times `factor` plus `offset`).
- PIDs and signal DIDs encode `(value - offset) / scale` big endian in `bytes`. A DID takes one of `text`, `hex` or `signal`, and `extended_only` or `pending` (NRC 78 count) per DID.
- Security keys come only from the simulator algorithms `invert`, `xor`, `add` and `rotate` with the given `constant`.
- ISO-TP per module: `block_size`, `st_min`, `n_as_ms`, `n_bs_ms`, `n_cr_ms`, `max_wait`, `fc_waits` (WAIT frames it sends), `drop_flow_control`, `pad` and `padding`.
- A gateway module has `[module.gateway]` with `buses` (two names), `forward` (ids copied both ways), `delay_ms` and `diagnostics` (route the request and answer ids of the far side). `[network] tester_bus` names where the tester and the ELM327 sit.
- `online = false` starts a module silent.
- A DTC's `freeze` list is its OBD freeze frame: each stored code with one gets the next frame number (0, 1, ...), and mode 02 answers per frame. Each PID needs an SAE J1979 formula or a `[[module.pid]]` entry.
- `[module.readiness]`: `ignition` (spark or compression), `supported`, `incomplete` and, for PID 41, `this_cycle` (the monitors not complete this drive cycle). Monitors: misfire, fuel, components, then catalyst, heated catalyst, evap, secondary air, ac refrigerant, oxygen sensor, oxygen heater for spark, or nmhc catalyst, nox scr, boost pressure, exhaust sensor, pm filter for compression, and egr vvt for both. Without it an engine reports the usual spark set, all complete, and other modules only components. A clear marks every non continuous monitor not complete and drops the test results.
- `[[module.test]]`: a mode 06 result with `mid`, `tid`, `uas` (a unit and scaling id from the table in `crates/obd/src/tests06.rs`), and `value`, `min`, `max` in that unit. `sim check` refuses an unknown id or a value the id cannot carry.

### Timing model

The network runs on a virtual clock in nanoseconds. Each frame takes its real length at the bus bitrate: start of frame, arbitration field (11 or 29 bit), control, data, CRC 15, the stuff bits counted from the actual bits, CRC delimiter, ACK, end of frame and the 3 bit interframe space. A 0x7DF request `02 01 0C` padded with 0x55 is 115 bits, 230 us at 500 kbit/s; eight 0x00 bytes on 0x7E8 are 126 bits and eight 0xAA bytes 113 bits. Frames are serialised on one medium: a module waits while the bus is busy, and when several are ready the lowest id wins and the rest follow back to back. Bus load is busy time over elapsed time.

ISO-TP honours STmin and block size on both sides with the N_As, N_Bs and N_Cr timeouts and a limit on WAIT frames. UDS answers after `answer_delay_ms`, sends NRC 78 every `pending_interval_ms`, and the session falls back to default `s3_ms` after the last request with no tester present. Broadcasts are scheduled against the bus clock with jitter, slip when the bus is busy, and are replaced (an overrun) when the next period comes while the frame is still waiting. A corrupted frame ends in an error frame and is sent again; the transmit and receive error counters move the node to error passive (with the 8 bit suspend) and bus off above 255, and bus off recovers after 128 times 11 recessive bits. Drops, delays, corruption and ISO-TP sequence faults come from the seed, so a run repeats. Every frame is logged in candump format, `(seconds.micros) bus ID#DATA`.

The tests in `crates/can-net-sim/tests` check these numbers exactly on the virtual clock. `elm-sim`, the app, `vehiclebench --sim-net` and `sim run --realtime` pace the same clock to the wall clock; `scripts/vcan-test.sh` checks that on `vcan0` within 5 ms per period.

## Development

```
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
scripts/vcan-test.sh
```

No test needs hardware. CI runs the same on Linux (`.github/workflows/ci.yml`), with `scripts/vcan-test.sh --sudo` for the vcan step. The app tests (`crates/app/tests/ui.rs`) drive the real app against the simulator with egui_kittest and render it through wgpu, so they need a Vulkan driver (Mesa lavapipe on CI); screenshots at 1280x800 and 390x844 land in `target/screens`.

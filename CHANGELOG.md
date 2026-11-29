# Changelog

## Unreleased

- CAN interfaces without vendor drivers or SocketCAN. `--link slcan:COM5`, `--link slcan:/dev/ttyACM0[@BAUD][?bitrate=500000&listen]` speaks the Lawicel text protocol (`S`, `O`, `C`, `L`, `t`, `T`, `d`, `D`, `F`) to a CANable or WiCAN with slcan firmware. `--link gsusb:[SERIAL][?bitrate=500000&fd=2000000&listen&loopback]` speaks gs_usb (candleLight) over USB with nusb (WinUSB on Windows, usbfs on Linux, the USB host API on Android), sets the bit timing from the clock the device reports and offers CAN FD where the device does. Both are a `CanBus`, so ISO-TP, UDS and the OBD commands run on them, `vehiclebench monitor` prints frames and never transmits on a `listen` link, and `vehiclebench can list` shows the boards and ports. The app's Connect has CAN serial (slcan) and CAN USB (gs_usb). The new crates are `canif` and `canif-sim` (an slcan simulator on a pty and a gs_usb device simulator, both backed by `can-net-sim`).

- Renamed diagbench to vehiclebench: the CLI and app crates, binaries, window title, Android package (`io.v0l.vehiclebench`) and the data folder (`~/diagbench` moves to `~/vehiclebench` on first start). The `DIAGBENCH_*` environment variables are renamed `VEHICLEBENCH_*`; the old names are still read for one release.

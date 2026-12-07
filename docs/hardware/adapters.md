# Adapters checked on real hardware

Bench check of 7 Dec on the primary desktop (Debian, Linux 6.12.115, user in dialout and plugdev, no sudo, no chmod, no udev changes). No car, no CAN bus and no OBD socket was attached. Only /dev/ttyUSB0 and /dev/ttyACM0 were opened, by their /dev/serial/by-id names.

## vLinker FS

- USB 0403:6015 (FTDI FT231X class bridge, `ftdi_sio`), manufacturer `www.vgatemall.com`, product `vLinker FS`, serial D3C619P0, bcdDevice 1000, bus powered 90 mA, full speed.
- by-id name: `usb-www.vgatemall.com_vLinker_FS_D3C619P0-if00-port0`.
- FTDI latency timer: 16 ms (the driver default).
- Baud: answers at 115200 8N1. At 38400 and 9600 it gives no prompt within 5 s.

Commands run with `vehiclebench --link serial:PATH@115200 -v scan` (all read only), exact replies:

| Command | Reply | Simulator `stn` profile |
|---|---|---|
| `ATZ` | `ELM327 v2.3` | `ELM327 v1.4b` |
| `ATE0`, `ATL0`, `ATS0`, `ATH1` | `OK` | `OK` |
| `ATI` | `ELM327 v2.3` | `ELM327 v1.4b` |
| `STI` | `STN1170 v4.3.2` | `STN2232 v5.10.3` |
| `STDI` | `vLinker FS r2` | `OBDLink MX+ r3.2.1` |
| `STMFR` | `Vgate.com.cn` | `OBD Solutions LLC` |
| `AT@1` | `OBDII to RS232 Interpreter` | `OBDLink MX+` |
| `ATRV` | `--.-V` | `12.6V` |
| `ATSP0` | `OK` | `OK` |
| `0100` | `UNABLE TO CONNECT` | `UNABLE TO CONNECT` |

Reading: it is an STN1170 chip (OBDLink family command set), not a clone: it answers the ST commands and `AT@1`. With no car `ATRV` has no voltage (`--.-V`, the OBD pin 16 has no supply) and `0100` finds no protocol, which is the expected result. The real `ATRV` text `--.-V` is not a number: the client must treat it as no voltage reading. This only shows the adapter answers AT and ST commands. It is not proof that any OBD protocol works on a car.

`ATCTM1` was not sent (it is not in the scan). Nothing that writes configuration was sent.

## CANable2

- USB 16d0:117e, manufacturer `Openlight Labs`, product `CANable2 b158aa7 github.com/normaldotcom/canable2.git`, serial 209C36903945, bcdDevice 0200, bus powered 500 mA, full speed, class 02 (CDC ACM, `cdc_acm`) so it runs the slcan firmware, not gs_usb.
- by-id name: `usb-Openlight_Labs_CANable2_b158aa7_github.com_normaldotcom_canable2.git_209C36903945-if00`.
- `V` answers `16e7497-dirty github.com/normaldotcom/canable2.git\r` (a local build, the USB string says b158aa7).
- `v`, `N`, `F`, `C`, `S6`, `l`, `Z0` and a loopback frame `t1002AABB` all get no reply at all in 2 s, with `\r`, `\n` or `\r\n` endings, in the order C, S6, l then the frame. The cause is the firmware, not the port. Read from the source at commit b158aa7 (src/slcan.c, src/can.c of normaldotcom/canable2-fw): this firmware never sends the Lawicel CR or BEL acknowledgement. Only `V` (the version string plus CR) and `E` (`CANable Error Register: %X`, no terminator) write anything to USB. `O`, `C`, `S`, `M`, `A`, `Y` and frames return silently, and an unknown command such as `l`, `v`, `N`, `F` is dropped without a BEL. The firmware has no loopback mode at all: `M1` is FDCAN bus monitoring (silent) and anything else is normal mode. So `SlcanBus::open_loopback` can never work on it: `l` does not exist and `S6` is never acknowledged.
- Second run on the primary desktop, raw bytes, 3 s reads, port opened without and with DTR and RTS raised (same result both ways, ModemManager has `ID_MM_CANDIDATE=1` but `mmcli -L` lists no modem and nothing else held the port): settle 0.5 s `b''`; `V\r` -> `16e7497-dirty github.com/normaldotcom/canable2.git\r`; `C\r`, `S6\r`, `l\r`, `v\r`, `N\r` -> no bytes.
- Third run, 1.5 s per command, one at a time: `E\r` -> `CANable Error Register: 4` (no CR), then `C`, `S6`, `M1`, `O`, `l` -> no bytes, and `E` after each gave the same `CANable Error Register: 4`, so the commands are accepted silently but the register never changed. Sequence ended with `C` and the port closed. Silent mode (`M1`) was set before `O`; normal mode was never used.
- Frames could not be checked: with no loopback and no bus, silent mode has nothing to receive. The only way to loop frames back on this unit is normal mode with a bus, or a second node, which is not allowed on the bench until the user says a bus is attached.
- What the code can do: a firmware profile for this build (detected by the `V` reply having no `V` prefix and containing `canable2.git`) that sends `C`, `S<n>`, `M1`, `O` without waiting for an ack and checks health with `E`. That is a separate change, not made here.
- Test: `VEHICLEBENCH_SLCAN_PORT=PATH cargo test -p canif-sim --test real_port -- --nocapture`. It uses loopback mode only and is skipped when the variable is not set.

## Cross connect test, for the user

Not run, needs a cable the bench check cannot make. What is needed:

- an OBD-II connector breakout (or the 1 m pigtail) with pin 6 (CAN high), pin 14 (CAN low), pin 4 and 5 (grounds) and pin 16 (battery positive) on separate wires;
- CAN_H of the CANable2 to pin 6, CAN_L to pin 14, ground of the CANable2 to pin 5;
- 120 ohm across CAN_H and CAN_L at each end (about 60 ohm measured across the pair with power off);
- a bench supply of 12 V on pin 16 against pin 4, current limit 0.5 A.

Then: CANable2 in silent mode listening, vLinker running `ATSP6` and `0100`. Only after the user says a bus is attached is normal mode allowed.

## Android path, not run

No device is attached to Android. To check: install the app on the tablet, plug each adapter through a USB C host adapter (OTG), accept the USB permission prompt, then run Connect with the Serial list for the vLinker (FTDI through Android USB host, `usb_serial.rs`) and the CAN group for the CANable2 (CDC ACM, slcan). Record the same `scan` lines as above and compare.

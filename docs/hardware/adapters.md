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
- `v`, `N`, `F`, `C`, `S6`, `l`, `Z0` and a loopback frame `t1002AABB` all get no reply at all in 2 s, with `\r`, `\n` or `\r\n` endings, in the order C, S6, l then the frame. The firmware echoes nothing, so the repo's `SlcanBus::open_loopback` stops at `S6` with "did not answer". Loopback frames therefore could not be checked on this unit. Cause not known; it needs the user to reflash or try another terminal program, which is outside the bench rules.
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

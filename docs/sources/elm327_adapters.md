# ELM327 adapters: OBDLink (STN), vLinker, Vgate and clones

Checked on 26 Nov 2026. Nothing here is copied text. Only command names, numbers and addresses are recorded, in our own words.

Pages and repositories used:

- F1: OBDLink Family Reference and Programming Manual (FRPM, revision F, 78 pages, OBD Solutions), https://www.scantool.net/scantool/downloads/682/obdlink_frpm_f.pdf. Downloaded, text extracted, sections 3, 8 and 8.12 read. Copyright OBD Solutions, free to read. Read only for facts.
- V1: vLinker MC+ Quick Start Guide for iOS and Android, https://m.media-amazon.com/images/I/C1tbD6OTXLS.pdf (same text on https://cdn.webshopapp.com/shops/318249/files/433178297/vgate-vlinker-mc-handleiding.pdf and in the FCC filing https://fccid.io/2A45F-CV292/User-Manual/User-Manual-5736617). Read in full, it is a two page quick start.
- A1: fr3ts0n/AndrOBD (GPL-3.0), `BleCommService.java`, `BtCommService.java`, `res/xml/settings.xml`, cloned and read.
- E1: uholeschak/ediabaslib (GPL-3.0), `docs/AdapterTypes.md`, `docs/Replacement_firmware_for_ELM327.md`, `docs/Replace_Elm327_BT_Mini_Firmware.md`, `EdiabasLib/EdElmWifiInterface.cs`, cloned and read.
- H1: stgarrity/ha-obdlink (MIT), `src/obdlink_ble/protocol.py`, read.
- H2: tronikos/elm327_obdii (Apache-2.0) `README.md` and `transport_ble.py`, PaulJulius/obdscope (MIT) `transport.py`, Fiskeretta/fiskeretta-diagnostics (MIT) `core.py`, read.
- C1: SenseiIssei/Caruspex (MIT) `PLAN.md`, read. A claim list in a project plan, not a measurement.
- X1: Ircama/ELM327-emulator README (CC BY-NC-SA, read only for the port number it documents).

Nobody read a datasheet from Vgate for the BLE layout. Vgate's download centre (http://www.vgatemall.com/downloadcenter) answers but lists firmware packages, and the vLinker site vlinkerobd.com did not answer. The BLE rows for vLinker and Vgate therefore come from open source clients (A1, C1), two sources where marked. No adapter was in hand, so no row is measured on hardware.

## Wi-Fi TCP default (all ELM327 style Wi-Fi adapters)

| Fact | Value | Sources |
|---|---|---|
| Address | 192.168.0.10 | A1 `settings.xml` default, E1 `EdElmWifiInterface.cs` (`ElmIp`). Two sources agree |
| Port | 35000 | A1 `settings.xml` default, E1 `ElmPort = 35000`, X1 (documents 35000 as the most common). Three sources agree |
| Transport | plain TCP, the same text as serial, prompt `>` ends a reply | A1, E1 (both open it as a socket and speak the serial protocol) |
| Adapter access point | The adapter makes its own open or weakly protected network, the phone joins it | F1 says only that OBDLink MX Wi-Fi has WPA2 with AES (scantool.net MX Wi-Fi page, https://www.scantool.net/obdlink-mx-wifi/). The address and port for OBDLink MX Wi-Fi were not found in a vendor page: unchecked |
| Other default seen | 192.168.4.1 is the web page of an ESP8266 Wi-Fi adapter reflashed with Deep OBD firmware (E1 `Replace_Elm327_Wifi_Mini_Firmware.md`), not a normal adapter | E1 |

Make the address and port settings, not constants. Vendors can change them and the numbers above are defaults of cheap adapters.

## Bluetooth classic serial (all classic adapters)

| Fact | Value | Sources |
|---|---|---|
| Profile | Serial Port Profile (SPP), RFCOMM, service class UUID 00001101-0000-1000-8000-00805F9B34FB | A1 `BtCommService.java` (comment says modified to work with SPP devices) |
| Pairing code | 1234 for vLinker MC+ (BT 3.0 mode) | V1 |
| Pairing code, cheap clones | 1234, some labels say 0000 but the adapter takes only 1234 | E1 `Replace_Elm327_BT_Mini_Firmware.md` |
| Pairing code, OBDLink | not stated in F1. F1 only says the pairing mode is automatic or button triggered (`STBTPM`) | F1 section 8.12. PIN unchecked |
| Device name | vLinker MC+ shows `vLinker MC-Android` for classic and `vLinker MC-IOS` for BLE | V1 |
| Insecure RFCOMM | AndrOBD can open the secure or the insecure socket, a hint that some adapters pair badly | A1 |
| Baud rate behind the module | Cheap Bluetooth modules default to 38400, firmware variants to 115200 | E1 `Replace_Elm327_BT_Mini_Firmware.md` (0x04E2 is 38400, 0x01A1 is 115200). Matters only for the UART inside, not for the link |

## OBDLink and STN chips

Products from F1 section 3.1. Classic Bluetooth: MX+, MX, LX. BLE: CX and Carbyte. USB: EX, SX, CI, OBDLink. Wi-Fi: MX Wi-Fi (obsolete). Chips: STN1110, STN1130, STN1170, STN2100, STN2120, STN2230, STN2232, STN2255, STN2256, STN2310, STN2320 and others.

| Fact | Value | Sources |
|---|---|---|
| Command set | Full ELM327 AT set plus ST commands | F1 sections 7 and 8 |
| Device id | `STDI` prints the hardware id, for example `OBDLink MX+ r3.2.1`. `STI` prints the firmware id, for example `STN2232 v5.10.3`. `STIX` and `STDIX` print extended forms. `STMFR` prints the maker string, `STSN` the serial number | F1 table 13 |
| Counters | `STDICES` engine start count, `STDICPO` power on count, `STDITPO` power on timer | F1 table 13 |
| Raw send | `STPX` sends an arbitrary message. Parameters are single letter fields with a colon value, `d` (data) or `l` (data length) required, the rest default | F1 table 15 and section 8.6 (parameter detail not copied here) |
| Protocol | `STP`, `STPO`, `STPC`, `STPR`, `STPRS` set, open, close and read protocol. `STPBR` sets the OBD baud rate, `STPTO` the request timeout. `ATSP` protocol numbers stay valid | F1 table 15 |
| Filters | Current names: `STFPA` add pass filter, `STFBA` add block filter, `STFPC`, `STFBC`, `STFAC` clear. `STFA` turns on automatic filtering. Old names `STFAP`, `STFAB`, `STFCP`, `STFCA` are deprecated aliases | F1 tables 19 and 25 |
| CAN addressing | `STCAF` addressing format, `STCFCPA` and `STCFCPC` flow control address pairs, `STCMM` monitor mode, `STCSEGR` and `STCSEGT` segmentation, `STCTOR` timeouts | F1 table 17 |
| ISO specific | `STIFI` custom fast init, `STIIA` init address parity, `STITW` 5 baud timing, `STIP4` and `STIP1X` interbyte times | F1 table 16 |
| Monitoring | `STM` monitor with filters, `STMA` monitor all | F1 table 18 |
| Periodic messages | `STPPMA` add, `STPPMC` clear, `STPPMD` delete (tester present style traffic) | F1 table 23 |
| UART speed | `STBR` switch baud rate, `STSBR` the terminal friendly form, `STWBR` save it. Flow control `STUFC` on standalone chips only | F1 tables 12 and section 8.3 |
| Voltage | `STVR` reads volts, `STVCAL` calibrates | F1 table 14 |
| Bluetooth | `STBTI`, `STBTIX` modem info, `STBTDN` device name, `STBTPM` pairing mode (0 auto, 1 button), `STBTCOD` class of device (classic only). Changes need a power cycle | F1 section 8.12 |
| Bluetooth chips | Classic modem answers like `BT24H R15`. BLE modem answers like `DA14531 1.1.3` | F1 section 8.12 examples |
| BLE service layout | Service 0000FFF0-0000-1000-8000-00805F9B34FB, notify characteristic 0000FFF1, write characteristic 0000FFF2 (same base UUID) | H1 (an OBDLink BLE client), H2 and A1 `LE_NEXAS` (same layout for a different vendor). F1 does not list GATT UUIDs, so this is from client code only. Not measured on a CX |
| Wi-Fi default | OBDLink MX Wi-Fi: not found in F1 or the vendor page | unchecked |
| Version string | `ATI` returns an ELM327 style string set by `STSATI`. Do not use it. Use `STI` | F1 table 13 |

## vLinker (Vgate, MC+ and FS, FD and others)

| Fact | Value | Sources |
|---|---|---|
| Models in V1 | vLinker MC+ in a classic Bluetooth 3.0 form (Android) and a BLE 4.0 form (iOS), two products with different device names | V1 |
| Protocols stated | J1850 PWM and VPW, ISO 9141-2, ISO 14230-4 slow and fast, ISO 15765-4, J1939, ISO 11898 raw CAN, single wire CAN (GMLAN), medium speed CAN | V1 |
| Command set | ELM327 compatible. V1 lists apps (Car Scanner, OBD Fusion, FORScan, BimmerCode) rather than commands. Whether it has ST commands was not found in a vendor document. Claim in F1 only for OBDLink | V1 |
| BLE service layout | Service 000018F0-0000-1000-8000-00805F9B34FB, characteristic 00002AF0 for receive from the adapter, 00002AF1 for transmit to it | A1 `LE_VLINK_SVC`, `LE_VLINK_RX`, `LE_VLINK_TX`; H2 transport_ble.py says 18F0 is a common OBD adapter service; C1 lists vLinker with 18F0. Two sources, both client code |
| Classic Bluetooth | SPP, name `vLinker MC-Android`, pairing code 1234 | V1 |
| Wi-Fi default | not found for the vLinker Wi-Fi models (FCC id CV296 lists a Wi-Fi model, its manual is the same quick start without addresses). The shared default above is likely, unchecked | V1 |
| Power | Sleep mode about 3 mA, wakes on a button press | V1 |

## Vgate iCar Pro

| Fact | Value | Sources |
|---|---|---|
| BLE service layout | FFF0 service with FFF1 and FFF2, as the generic clone layout. Vgate manuals were not found with a GATT table | C1 lists Vgate iCar Pro BLE under the FFF0 and FFE0 profile group, H2 `obdscope` says most clone BLE adapters use FFF0 with FFF1 notify and FFF2 write. Unchecked for the iCar Pro itself |
| Classic Bluetooth | SPP, pairing code 1234 usual | E1 (clones in general). Not found in a Vgate page |
| Wi-Fi | iCar Pro Wi-Fi follows the shared default 192.168.0.10 port 35000 on the usual models. Unchecked for the model | A1, E1 |
| Command set | ELM327, ddt4all lists it as supported (see `docs/sources.md`) | ddt4all README |

## Common BLE clone layouts (what a client must try)

| Service | Notify or read | Write | Seen in |
|---|---|---|---|
| 0000FFF0 | 0000FFF1 | 0000FFF2 | OBDLink CX (H1), many clones (H2, A1) |
| 000018F0 | 00002AF0 | 00002AF1 | vLinker (A1, C1) |
| 0000FFE0 | 0000FFE1 (one characteristic for both) | same | HM-10 and CC254x modules, many clones (A1, H2) |
| 6E400001-B5A3-F393-E0A9-E50E24DCCA9E | 6E400003 | 6E400002 | Nordic UART style (A1) |
| 49535343-FE7D-4AE5-8FA9-9FAFD205E455 | 49535343-1E4D-4BD9-BA61-23C647249616 | 49535343-8841-43F4-A8D4-ECBE34729BB3 | Microchip transparent UART (A1) |

The rule for our transport: look for the known services, and if none match, take any non standard service that has one notify and one write characteristic (H2 `transport_ble.py` does this and skips the SIG services 1800, 1801, 180A, 180F, but keeps 18F0).

## How to detect a clone

Use these checks together. None is proof alone.

1. Version string. Elm Electronics shipped v1.0, 1.0a, 1.1, 1.2, 1.2a, 1.3, 1.3a, 1.4, 1.4b, 2.0 and 2.1 and never a v1.4a, v1.5 or v2.2 (datasheet, see `docs/sources.md`). `ELM327 v1.5` and `v2.2` are therefore not genuine. E1 `AdapterTypes.md` also says there are fake PIC18F25K80 chips that report 1.5. The vendor page https://www.elmelectronics.com/products/ics/obd/ (read 27 Nov 2026) names v2.3 as the current ELM327 firmware (new C0/C1, IA and FT commands), so v2.3 counts as genuine too. The v2.3 datasheet was not read.
2. Ask for `STI`. A genuine ELM327 answers `?`. An STN chip answers its firmware id (F1 table 13). A clone that answers `?` is either genuine or a plain clone, so this check finds STN chips, not clones.
3. Ask for `STDI` and `STMFR`. They name the OBDLink hardware (F1). A clone that copies the `ATI` string cannot copy these without being an STN.
4. `AT@1` prints a device description and `AT@2` a device identifier on STN chips (F1 table 1). Whether many clones answer `?` is a claim we could not source, the datasheet was not reopened in this pass. Unchecked.
5. Commands added in genuine v2.1 (`ATCTM1`, `ATCTM5`, response pending handling, per the datasheet note in `docs/sources.md`) are missing on older clone firmware. Probe and record the answer.
6. ARM based adapters are in most cases not fully ELM327 compatible (E1 `AdapterTypes.md`). They often fail on long multi frame answers, protocol auto detection and `ATSH` or `ATCRA` combinations. Run a short self test at connect: `ATZ`, `ATE0`, `ATL0`, `ATH1`, `ATSP0`, `0100`, a multi frame read (`0902`), and keep the set of commands that returned `OK`.
7. Fake FTDI FT232R chips on USB cables cause communication problems (E1 `AdapterTypes.md`). Check USB vendor and product ids against the FTDI list when the port is USB, and report a driver or timing problem as a clue, not as a verdict.
8. Voltage reading `ATRV` that is fixed or absent is a hint of a cheap build. Not backed by a source here, so use it as a log line only.

Detection results go in a log, not in a block. The app should degrade (smaller requests, longer timeouts) when a check fails and say which one.

## Open items

- Measure the BLE layouts and Wi-Fi defaults on real hardware for CX, MX+, MC+ and iCar Pro. No adapter was available.
- Find a vendor document with GATT tables for vLinker and Vgate. Vgate download centre firmware packages were not opened (they are programs, not read).
- Check items 4 and 8 of the clone list against a physical clone.

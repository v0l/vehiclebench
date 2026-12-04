# Sources

What we can get data from for fault codes, protocols and special functions.

Status values: `read` means someone read the repo or document and the licence for this note; `listed` means seen in a search result only; `unchecked` means nobody has looked. Licence is the repository licence. It does not cover data the repository only points at.

Use values: `ship` we may include the data in vehiclebench; `import` the user supplies the file and we parse it; `study` ideas and schema only, nothing copied; `no` do not use.

## Fault codes (read side)

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| Wal33D/dtc-database | `data/source-data/*.txt`, 18,821 lines in 37 files (`CODE - Description`): 9,417 in the generic files `p_`, `b_`, `c_`, `u_codes.txt`, 6,784 in 33 brand files and 2,620 in `other_codes.txt`. Last push 16 Feb 2026, 25 commits, two author names that are the same person. README says MIT and nothing else about origin. Provenance check: the first commit (21 Sep 2025) arrived with all data in one go, no history of where it came from; the only issue (#1, 4 Aug 2026, asks exactly this for commercial use) has no answer; no source list in any doc. Brand files are heavily duplicated (gm, chevy, gmc, buick, cadillac share 364 identical lines; ford and lincoln 384, ford and mercury 390), which points to a scraped web table keyed by brand name, not per brand authorship. A sample of 30 random manufacturer lines compared to mytrile/obd-trouble-codes: 5 identical, 17 same code with a different meaning, 8 absent, so the manufacturer meanings cannot be confirmed by a second source. `other_codes.txt` matches mytrile in 1,889 of 2,620 lines and `audi_codes.txt` holds cause lists instead of descriptions, so some of it is copied from consumer code sites | MIT (copyright line names the author only) | read (README, history, issue, all data files, 30 code sample, 200 code sample against SAE J2012 2002, see `docs/sources/dtc_crosscheck.md`) | generic p, b, c, u files: study. Pass 2 compared 200 codes with J2012 (2002, scan from archive.org, incorporated by reference in 40 CFR 86.1806-04): 54% match closely, 68% once bank and sensor location are ignored, but 7,870 of 9,415 codes are outside that edition and the origin is still unstated, so no move to ship. Brand files and `other_codes.txt`: no, origin unknown |
| mytrile/obd-trouble-codes | CSV, JSON and SQLite of 3,071 OBD-II codes with one description each. README points at obd-codes.com for more. Last work 2014 | MIT (copyright Dimitar Kostov, 2014) | read (README, LICENSE, CSV) | no for shipping: data source not stated and obd-codes.com is a copyrighted site. Second source for comparison only |
| todrobbins/dtcdb | `generic.csv`, 490 lines of generic P codes. README lists Wikipedia, SAE J1979, myscantool.com, a Delaware DMV PDF and a law.resource.org copy of J2012 as sources | MIT (copyright trobbins, 2013) | read (README, LICENSE, CSV) | study, mixed sources, not cleared |
| foerbsnavi/OBDex | Detailed generic OBD-II codes | NOASSERTION | listed | no until the licence is clear |
| SAE J2012 and ISO 15031-6 | The generic code definitions. The 2002 edition of J2012 (62 pages, scan) is public as a US federal incorporation by reference, `https://archive.org/details/gov.law.sae.j2012.2002` | published standards, SAE keeps the copyright, the code numbers are facts | read (J2012 2002 scan, OCR, 1,545 codes in common with Wal33D). ISO 15031-6 not opened | study. Code numbers may ship, descriptions must be our own wording |

## Protocol libraries (no car data)

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| pylessard/python-udsoncan | UDS ISO 14229 client in Python. Last push 26 Oct 2026 | MIT | listed, activity checked | study |
| driftregion/iso14229 | UDS server and client in C for embedded. Last push 29 Sep 2026 | MIT | listed, activity checked | study, and the CI reference server: `scripts/uds-reference.sh` fetches pinned commit d018adc, compiles it with our small `scripts/uds-reference/server.c` (the library plus a callback file of ours, built with `-DUDS_TP_ISOTP_SOCK` on Linux kernel ISO-TP sockets) and runs it on vcan0 in a user namespace so `crates/cli/tests/reference_uds.rs` (feature `reference-uds`) drives our client against code we did not write. Built into `target/`, never vendored, linked or shipped |
| zombieCraig/uds-server | UDS server simulator for SocketCAN | GPL-3.0 | considered, not used | rejected for CI. Same job as iso14229 but GPL, so it could only ever be run as a separate CI process; the MIT server covers the same services and is preferred |
| openxc/uds-c | UDS and OBD-II in C | BSD-3-Clause | listed | study |
| devcoons/iso15765-canbus | ISO 15765-2 transport in C | AGPL-3.0 | listed | study only, AGPL |
| aster94/Keyword-Protocol-2000 | KWP2000 | GPL-3.0 | listed | study |

## Diagnostic tools with ECU data formats

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| rnd-ash/OpenVehicleDiag | Rust, J2534 and SocketCAN. ECU JSON schema (`SCHEMA.md`). Converter for Mercedes CBF files. The README says the SMR parser was removed after a DMCA takedown notice. Dormant: last code commit Nov 2021 | GPL-3.0 | read (README, activity) | study the schema and J2534 handling |
| MC2k/OpenVehicleDiag (fork) | Adds Windows SLCAN transport, KWP2000 security access, ECU variant dropdown, battery voltage check. Five commits on 5 and 6 Sep 2026, AI-assisted (has `AGENTS.md`). Two ECU JSON files in the repo root: `EGS52.json` (14.5 MB, Mercedes transmission control unit, 6 variants, 108 fault codes in the first variant, German descriptions with broken text encoding) and `SLF211.json` (0.5 MB, vendor Temic, 3 variants, KWP2000 over LIN with 5 baud init). Both have exactly the output shape of the CBF converter in the same repo. No commit message, README or AGENTS.md says where they came from. A CBF file is a Mercedes DAS or Xentry dealer file, so these are most likely converted dealer data | GPL-3.0 (code only) | read (code, history, both JSON files opened) | code: study. JSON: no, do not copy. Origin unknown and likely dealer software. The repo licence does not clear data the author may not have owned |
| cedricp/ddt4all | Renault and Dacia ECU communication and parameter screens. Reads an `ecu.zip` database that is not in the repo. Active: last push 24 Nov 2026 | GPL-3.0 | read (README, activity) | import (user supplies `ecu.zip`) |
| uholeschak/ediabaslib | .NET replacement for BMW EDIABAS. Reads `.PRG` and `.GRP` files. Supports D-CAN, BMW-FAST, KWP2000, DS2, ISO 9141. Active: last push 26 Nov 2026 | GPL-3.0 | read (README, activity) | import (BMW files), study the transports |
| fr3ts0n/AndrOBD | Android OBD with any ELM327 adapter | GPL-3.0 | listed | study |
| bri3d/VW_Flash | Flashing VW AG control units over UDS | NOASSERTION | listed | study |
| ludwig-v/arduino-psa-diag | UDS and KWP frames over CAN for PSA and Stellantis | GPL-3.0 | listed | study |
| jakka351/OpenJ2534 | J2534 resources | GPL-3.0 | listed | study |
| Libre-Diagnosctic/libre-automotive-diagnostic | ELM327, OBD-II, DTCs | AGPL-3.0 | listed | study only, AGPL |
| UDSNexus/OpenVehicleDiag branches `egui_ecu_diag` and `inpa` | Plain fork of rnd-ash. Neither branch has a commit by the fork owner; all are by the upstream author. `egui_ecu_diag` is the Dec 2021 to Jun 2022 move of the UI from iced to egui 0.15, with a KWP UI and CAN tracer. `inpa` is the June 2021 `INPAParser` (a virtual machine for BMW INPA scripts, based on ediabaslib, no data files) and `SMRParser` (Mercedes SMR files with a Blowfish table, the part later removed by DMCA). Neither branch holds ECU data or a fault code list | GPL-3.0 | read (file trees and history of both branches) | no data. Study INPAParser design only. Do not copy SMRParser, it was taken down |

## CAN signal databases (DBC)

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| commaai/opendbc | CAN signal definitions for many cars, used by openpilot. 3,595 stars, last push 25 Nov 2026. 61 `.dbc` files in `opendbc/dbc` with 3,916 message definitions in total, covering Acura and Honda, BMW E9x, BYD, Cadillac, Chrysler and Stellantis (PSA AEE2010), Ford, GM, GWM, Hongqi, Hyundai and Kia, Luxgen, Mazda, Mercedes E350 2010, MG, Nissan, Opel, Rivian, Tesla, Toyota and Lexus, Volvo, VW (MLB, MQB, MQB EVO, PQ). `opendbc/car/uds.py` holds the standard UDS service and data identifier names, and each brand folder has firmware version query tables | MIT, one root `LICENSE` (copyright Comma.ai, 2020). No per file licence headers or notices in any `.dbc`. The signals were reverse engineered by the community with cabana; the repo does not state the capture sources from which data; no dealer files are involved | read (README, LICENSE, dbc folder, counts, uds.py) | ship a small sample (`data/samples/opendbc_toyota_prius_2010_pt.sample.dbc`, notes in `docs/sources/opendbc.md`), study the rest. This is broadcast signals on the bus, not diagnostic routines, and it is mostly ADAS and powertrain messages for openpilot supported cars |

## Standard-defined functions (no manufacturer data needed)

Checked on 26 Nov 2026 against public summaries. The standards themselves (ISO 14229-1, ISO 15031-5, SAE J1979) were not opened, they are paid documents and the ISO pages refuse automated readers. Only facts are recorded here: numbers and names. Pages used:

- W1: https://en.wikipedia.org/wiki/Unified_Diagnostic_Services (service list, negative response codes)
- W2: https://en.wikipedia.org/wiki/OBD-II_PIDs (OBD-II modes, PIDs, DTC byte format)
- P1: https://uds.readthedocs.io/en/stable/pages/knowledge_base/service.html (py-uds knowledge base: sub-functions, session types, reset types, IO control parameters, routine control types)
- O1: `opendbc/car/uds.py` in commaai/opendbc, read in a clone (data identifier names)

### ISO 14229 (UDS), W1 and P1

A request service id has bit 6 clear and the positive response is the service id plus 0x40. A negative response is 0x7F, the service id, and a negative response code (W1 lists them, for example 0x22 conditionsNotCorrect, 0x31 requestOutOfRange, 0x33 securityAccessDenied, 0x78 responsePending).

| SID | Service | Works without manufacturer data? |
|---|---|---|
| 0x10 | DiagnosticSessionControl: 0x01 default, 0x02 programming, 0x03 extended, 0x04 safety system, 0x40-0x5F manufacturer, 0x60-0x7E supplier (P1) | yes, the session numbers are standard. Which services an ECU allows in which session is not |
| 0x11 | ECUReset: 0x01 hard, 0x02 key off on, 0x03 soft, 0x04 and 0x05 rapid power shutdown (P1) | yes, support per ECU varies |
| 0x14 | ClearDiagnosticInformation with a 3 byte group: 0xFFFFFF all, 0xFFFF33 emissions, 0xFFFFD0 safety (P1) | yes |
| 0x19 | ReadDTCInformation, report types 0x01 count by status mask, 0x02 by status mask, 0x04 snapshot record, 0x06 extended data, 0x0A supported DTCs, 0x14 fault detection counter, 0x15 permanent (P1) | yes for the framing. DTC numbers above the emissions range are manufacturer defined, so a description needs manufacturer data |
| 0x22 | ReadDataByIdentifier | only for the standard identifiers below |
| 0x23 | ReadMemoryByAddress | framing yes, but memory maps are manufacturer data and this is a risky read |
| 0x24 | ReadScalingDataByIdentifier | yes, the ECU describes the scaling itself |
| 0x27 | SecurityAccess | framing yes, the seed to key algorithm is manufacturer secret |
| 0x28 | CommunicationControl | yes |
| 0x29 | Authentication | framing yes, certificates are manufacturer data |
| 0x2A | ReadDataByPeriodicIdentifier | yes |
| 0x2C | DynamicallyDefineDataIdentifier | yes |
| 0x2E | WriteDataByIdentifier | framing yes, identifiers are manufacturer data. A write, off by default |
| 0x2F | InputOutputControlByIdentifier: control parameter 0x00 return control to ECU, 0x01 reset to default, 0x02 freeze, 0x03 short term adjustment (P1) | framing yes, but the data identifiers of actuators are manufacturer data |
| 0x31 | RoutineControl: 0x01 start, 0x02 stop, 0x03 request results (P1) | framing yes, but the routine identifiers are manufacturer data (the one exception we saw named is 0xFF00 erase memory in O1, flashing only) |
| 0x34 to 0x38 | Download, upload, transfer data, transfer exit, file transfer | out of scope, flashing |
| 0x3D | WriteMemoryByAddress | out of scope |
| 0x3E | TesterPresent | yes |
| 0x83 | AccessTimingParameter, withdrawn in the 2020 edition (P1) | legacy only |
| 0x84 | SecuredDataTransmission | framing yes |
| 0x85 | ControlDTCSetting | yes |
| 0x86 | ResponseOnEvent | yes, rare |
| 0x87 | LinkControl (baud rate change) | yes, risky on a dongle |

Standard data identifiers (O1, matching the ISO 14229 table as far as the names go): 0xF180 boot software identification, 0xF181 application software identification, 0xF182 application data identification, 0xF186 active diagnostic session, 0xF187 spare part number, 0xF188 ECU software number, 0xF189 ECU software version, 0xF18A system supplier, 0xF18B ECU manufacturing date, 0xF18C ECU serial number, 0xF190 VIN, 0xF191 ECU hardware number, 0xF192 to 0xF195 supplier hardware and software numbers and versions, 0xF197 system name or engine type, 0xF199 programming date, 0xF19D ECU installation date, 0xF19E ODX file. These work with 0x22 on most UDS ECUs and need no manufacturer data. Range limits for manufacturer data identifiers and routine identifiers were checked in pass 2 against python-udsoncan, which cites ISO 14229:2006 Annex F: manufacturer data identifiers 0x0100 to 0xEFFF and 0xF010 to 0xF0FF, supplier 0xFD00 to 0xFEFF, manufacturer routines 0x0200 to 0xDFFF, supplier routines 0xF000 to 0xFEFF. One source only, 2006 edition, see `docs/sources/iso_checks.md`.

### ISO 15031 and SAE J1979 (OBD-II), W2

Ten services, hex 01 to 0A: 01 current data, 02 freeze frame, 03 stored DTCs, 04 clear DTCs and stored values, 05 oxygen sensor test results (non CAN only), 06 other monitor test results, 07 pending DTCs, 08 control of an on-board system, 09 vehicle information, 0A permanent DTCs. All ten need no manufacturer data. Services 01 and 02 share PIDs. PID 00, 20, 40, 60, 80, A0, C0 return a 4 byte bitmap of which of the next 32 PIDs are supported. W2 lists about 190 service 01 PIDs with formulas, for example 04 engine load (A*100/255), 05 coolant temperature (A-40), 0C engine speed ((256A+B)/4), 0D vehicle speed (A), 11 throttle position, 2F fuel level, 42 control module voltage, 5C oil temperature, A6 odometer. Mode 09 gives VIN (PID 02), calibration id (04), calibration verification number (06), ECU name (0A) and in-use performance tracking (08 spark, 0B diesel). PID 1C gives the OBD standard the vehicle claims (for example 6 is EOBD). A DTC is two bytes: the top two bits pick P, C, B or U, the next two bits are the second digit (0 to 3), then three hex digits. Mode 08 is the standard bi-directional function. We have no source here on how often cars implement it, so treat it as a probe. ISO 15031-6 (J2012) defines the generic code meanings and ISO 15031-5 the services. Part titles of ISO 15031 parts 1 to 7 are recorded in `docs/sources/iso_checks.md` from Wikipedia only, ISO's site blocks automated reads. They stay single source. Edition years are unchecked.

The legislated OBD data is also all that works on a car with no manufacturer data at all, so it is the first target for the app.

## Other fault code lists

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| tobyhattenburg-beep/obd-code-lookup | Single page web app with `obd-model.js`, no README, no licence file | none found | read (file list only) | no, no licence means all rights reserved |
| iam-oov/jeep-obd2 | Flutter app for Jeep with ELM327 Bluetooth. README names no data source for its fault code text | not read | read (README, file list) | no, nothing to ship. Useful only as an example of the Bluetooth Classic pairing problem with clones |

mytrile/obd-trouble-codes and todrobbins/dtcdb are in the fault code table at the top. Result of the search: no open dataset of manufacturer fault codes with a stated source turned up. The only shippable fault code text is what we write ourselves from the J2012 facts (code number and a short original description), or what the user imports from their own tool.

## ODX, PDX, CBF and SMR parsers

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| mercedes-benz/odxtools | Python library to read, write and check ODX and PDX (ISO 22901, ASAM MCD-2 D). `examples/data` holds small ODX communication parameter files (`ISO_15765_2.odx-cs` and others) and a made-up `somersault.pdx` ECU used in tests, not a real vehicle | MIT (SPDX header, copyright MBition GmbH) | read (README, LICENSE, example folder) | study, and the model for our PDX import. The example ECU is synthetic, so it is a good test fixture. No real maker ODX is included |
| jglim/CaesarSuite | .NET library and tools for Mercedes CBF files, reverse engineered from the vendor library `c32s.dll`. Trafo turns CBF into JSON. Diogenes does variant coding over J2534. UnlockECU is a separate project for seed to key | MIT | read (README, LICENSE) | study the CBF layout only. It is reverse engineered from a proprietary dealer library and the tool set includes security access unlocking, so we copy nothing from it |
| Venoe SVN mirror and tarun4494BB ODX parser | Two repos from a GitHub search, one a 2015 SVN mirror and one a student project | none stated | listed | no, no licence |

## Open DBC collections

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| joshwardell/model3dbc | `Model3CAN.dbc`, one Tesla Model 3 file. Last push Oct 2023, 420 stars | MIT (copyright Josh Wardell, 2019) | read (README, LICENSE, file list) | study, opendbc already has Tesla files |
| commaai/panda | Firmware for the panda CAN adapter, with safety code and a Python library | MIT | read (file list, LICENSE) | study the CAN adapter design |
| iDoka/awesome-canbus | Link list of CAN tools, DBC files and OBD-II tools, last push 16 Nov 2026. Its DBC sections list parsers and converters only, no data repository besides opendbc | CC0-1.0 | read (README, DBC sections in full) | study. Pass 2 opened 17 car DBC repositories found by GitHub search, see `docs/sources/dbc_repos.md`. Summary: only opendbc is licensed, maintained and has a stated origin. Nothing in DBC form holds routine or data identifiers. The BMW E9x merge lists 10 diagnostic response messages (ids only) |

## ELM327 and adapters

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| ELM Electronics ELM327 datasheet (`ELM327DS.pdf`, 94 pages, copyright 2005 to 2014) | The AT command set, protocol numbers, error messages and version history. The history lists v1.0, 1.0a, 1.1, 1.2, 1.2a, 1.3, 1.3a, 1.4, 1.4b, 2.0 and 2.1, and says Elm Electronics never made a v1.4a. It has no v1.5 | all rights reserved by Elm Electronics, free to read | read (downloaded, read the version history, command lists and copyright page) | study. Facts such as command names are fine, no text copied. Genuine v2.1 adds the CTM1 and CTM5 commands, response pending handling and the CAN frequency check |
| Clone quirks (see also the detection list in `docs/sources/elm327_adapters.md`) | An adapter that reports `ELM327 v1.5` or `v2.2` matches no Elm Electronics release in the datasheet, so the version string alone shows a clone. ediabaslib's adapter page says ARM based adapters are in most cases not fully compatible, recommends genuine 1.4b, 1.5 and 2.1 chips on the PIC18F25K80, and warns that fake FTDI FT232R chips cause communication problems. python-OBD's troubleshooting page shows a plain `ELM327 v2.1` reply. Which AT commands each clone lacks was not found in a primary source | docs only | read (datasheet, ediabaslib `AdapterTypes.md`, python-OBD docs) | study. Probe the adapter at connect time and record what fails, do not trust the string |
| Ircama/ELM327-emulator | Python ELM327 emulator with multi ECU simulation and OBDLink commands, default string `ELM327 v1.5`. A test target that needs no car | CC BY-NC-SA 4.0 | read (README, LICENSE) | no for copying code or data because of NonCommercial. A local test tool only |
| qadanm/elmulator | Bluetooth LE and TCP ELM327 emulator with a CI harness, 2 stars, last push 25 Nov 2026 | MIT (repository metadata) | listed | study |
| lbenthins/ecu-simulator | Simulates UDS and ISO-TP services for testing | MIT (repository metadata) | listed | study |
| brendan-w/python-OBD | OBD-II over ELM327 serial in Python, 1,335 stars, last push 7 Apr 2025 | GPL-2.0 | read (LICENSE, troubleshooting docs) | study. GPL-2.0 only, so not compatible with GPL-3.0 code |
| OBDLink FRPM (OBD Solutions, revision F, 78 pages) | Full ST command list: STI, STDI, STPX, filters (STFPA, STFBA, deprecated STFAP), CAN addressing, Bluetooth commands, device list | all rights reserved, free to read | read (downloaded, sections 3, 8, 8.12 read) | study. Notes in `docs/sources/elm327_adapters.md` |
| vLinker MC+ quick start (Vgate) | Protocol list, pairing code 1234, device names for classic and BLE. No command set and no GATT table | all rights reserved | read (two page PDF) | study |
| BLE layouts and Wi-Fi defaults | FFF0 with FFF1 and FFF2 (OBDLink CX, many clones), 18F0 with 2AF0 and 2AF1 (vLinker), FFE0 with FFE1 (HM-10 style). Wi-Fi 192.168.0.10 port 35000. From AndrOBD, ediabaslib and four client repos, no vendor GATT document found | GPL-3.0, MIT, Apache-2.0 client code, facts only | read (client source) | study. Not measured on hardware, see `docs/sources/elm327_adapters.md` |
| XTOOL Anyscan app (`com.xtooltech.XtoolAnyscan` 4.40.63, Google Play) | The A30M VCI protocol: SPP link, `55 AA` framing with an XOR check byte, the batch payload, box and bus sub-commands, firmware update path. Written up in our own words in `docs/sources/xtool-a30m.md` | XTOOL's proprietary app, studied for interoperability (EU 2009/24/EC Art. 6), nothing of theirs copied | read (static analysis of the Java side and the native `libxtool_r27d.so` and `libvin.so`; not run on a device) | study. Our description may ship. The identity answer is obfuscated with keys in the app and was not decoded |
| XTOOL A30M vehicle data packages (the app's update service, 126 zips, 6.93 GB, 3 Dec 2026) | The A30M's own vehicle coverage: per make data trees (EN_DATA.MDB, AUTOOL container files, libscan engines), 25 service function menus, 40 alias trees. The zips stay under `/mnt/data/tmp/xtool-a30m/db/`, outside the repository. Tree shape and counts recorded outside the repository | XTOOL's copyrighted data, downloaded through the app's own flow for the user's own device and account. The data engine inside is AUTOOL's LibDiag (`Copyright (c) 2010, AUTOOL CO.,LTD.` in `libscan.so`), so the pack format is a third party format inside XTOOL's packages. Nothing of the payload is copied into the repository or decoded | read (the zips, their MD5s against the update manifest and server ETags, the extracted trees, the container headers; the container bodies are not decoded) | ship the catalogue only (recorded outside the repository). The payload data itself: no until the AUTOOL container format is decoded and the licence question is settled. Import path (user supplies the zips) is the fallback |

## K-line, KWP2000 and J2534

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| fenugrec/freediag | C scantool and `libdiag`. Layers for ISO 9141, ISO 14230 (KWP2000) with fast init and 5 baud init, CAN, ELM and other adapter drivers. `doc_interfaces` holds adapter data sheets. 499 stars, last push Sep 2024 | GPL-3.0 | read (README, file list, init code) | study. The best open reference for slow init timing, not copyable into non GPL code |
| gmenounos/kw1281test | VW KW1281 and some KW2000 tool for dumb K-line cables. Reads fault codes, actuator tests, coding. Also reads and writes cluster EEPROMs and a radio SAFE code | MIT (LICENSE.txt) | read (README, LICENSE) | study the VAG K-line framing. Skip the EEPROM and SAFE code parts |
| jakka351/OpenJ2534 | Link list of J2534 resources, a copy of the SAE J2534 2002 PDF in the repo root, empty library and software indexes | GPL-3.0 for the repo, the PDF is a copyrighted standard | read (file list, LICENSE) | study as a link list. Do not copy the PDF |
| NikolaKozina/j2534 | J2534-1 library for the Tactrix Openport 2.0 over libusb, Linux and Windows, last push Oct 2025. The header has the API, the status codes and ioctl ids; the C file has the OpenPort USB text commands (`ati`, `ata`, `ato`, `att`, `atf` and the `ar` answers) | BSD-3-Clause | read (README, LICENSE, `j2534.h`, `j2534.c` at 22ae8e8, see `docs/sources/j2534.md`) | study. Closest thing to a vendor driver free J2534 on Linux. Numbers and command names only, no code copied |
| J2534 API and Linux discovery | The J2534-1 functions, message layout and numbers; three Linux conventions for finding libraries: `~/.passthru/*.json` (rnd-ash/OpenVehicleDiag code, txlogger docs), `/usr/share/passthru/*.json`, and `/usr/share/passthru/0404/devices/*.toml` (MCU-Innovations/opta-j2534-rs `LINUX.md`). rnd-ash/J2534-Rust holds the constants but has no licence file | GPL-3.0 (OpenVehicleDiag), none (J2534-Rust), docs | read (code and pages, see `docs/sources/j2534.md`). SAE J2534-1 itself not opened | study. Facts only: function names, numbers, file keys. `crates/j2534` and `crates/j2534-sim` are our own code |
| rnd-ash/Macchina-J2534 | J2534 drivers for Macchina hardware, last push Sep 2022 | none found | read (file list) | study, ask before any reuse |
| linux-can/can-utils | SocketCAN tools. The `LICENSES` folder has BSD-3-Clause and GPL-2.0-only plus a Linux syscall note, GitHub reports no single licence | mixed per file | read (LICENSES folder) | study. The ISO-TP tools are the reference for ISO-TP on Linux |
| AustinMurphy/OBD2-Scantool | Python OBD-II scantool, last push Mar 2023 | none stated | listed | no, no licence |
| provrb/obdium | OBD-II app over ELM327 with live data, fault codes and offline VIN decode, 497 stars, last push Sep 2026 | GPL-3.0 | listed | study |

## DoIP (ISO 13400-2)

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| Public summaries of ISO 13400-2: the scapy DoIP layer (`scapy/contrib/automotive/doip.py` and its docs page), the GSAS Engineering article "DoIP Explained" (Aug 2026, built from python-doipclient and the Wireshark dissector), the AutoST glossary entry, the Vector CANoe application note AN-IND-1-026 (address examples) | The 8 byte generic header (version, inverse, payload type, length), payload type numbers, the vehicle announcement layout (VIN 17, logical address 2, EID 6, GID 6, further action, optional sync byte), routing activation request and response layouts and the response codes 00 to 07, 10 and 11, diagnostic message with ack 8002 and nack 8003 and their codes, generic header nack codes, alive check 0007 and 0008, ports 13400 (UDP and TCP) and 3496 (TLS), tester addresses 0E00 to 0FFF, A_DoIP_Ctrl 2 s, initial inactivity 2 s, two byte examples (activation request, read VIN) | GPL-2.0 (scapy), articles copyrighted, numbers are facts | read (pages and source, see `docs/sources/doip.md`). ISO 13400-2 itself not opened, it is paid | study. Numbers and layouts only, every name and sentence in `crates/doip` is our own. The header tests use the two byte examples from the summaries |

## EV battery data identifiers (Kia E-GMP, VW Group)

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| JejuSoul/OBD-PIDs-for-HKMC-EVs | Torque PID CSVs for Hyundai and Kia EVs (Kona, Niro, Ioniq, Soul, Ray). `extendedpids/003_Kona&Niro_EV_BMS.csv` and `004_..._BMS_cell_data.csv` hold the BMS and cell PIDs on 7E4. 273 commits. No E-GMP folder | none stated (no licence file in the repo or the folder) | read (file tree only, the CSV bodies were not opened; the layout is known through the derived file below) | study. Ship only our own description of facts confirmed elsewhere |
| Esprit1st/Hyundai-Ioniq-5-Torque-Pro-PIDs | `TorqueIONIQ5AWD77kWh.csv`: Ioniq 5 (E-GMP) PIDs derived from the Kona and Niro CSV above, with 192 cell voltages over 220102, 220103, 220104, 22010A, 22010B, 22010C, 16 pack temperatures, SOC, SOH, cumulative counters and odometer on 7C6 | none stated | read (whole CSV) | study. Our own description in `docs/sources/ev_battery.md` and `data/vehicles/kia-egmp.toml` (DID, byte position, scale, unit only, our names). No text or file copied. Same lineage as JejuSoul, so byte positions have one lineage, not two |
| bobobo1618 note in stanleyhuangyc/Freematics issue 160 | A Kia EV6 owner: battery data is `220101` to ECU `7E4`, protocol ISO 15765-4 11 bit 500 kbit/s, ELM327 setup that works | forum post, facts only | read | confirms ECU, service and DID for the EV6 independent of the CSVs |
| CSS Electronics Kia EV6 UDS and DBC page | Names the EV6 signals decoded over UDS: SOC BMS and display, SOH, 20 cell voltages, five battery temperatures, current, DC voltage. No DIDs or scales on the page. The decoding rules come from an unnamed open source project | page text, rules licence not stated | read | corroborates the signal set only. No data taken |
| openvehicles/Open-Vehicle-Monitoring-System-3, `vehicle_vweup` (`vweup_obd.cpp`, `vweup_obd.h`) | VW e-Up, Citigo, Mii BMS (ECU 8C, request 7E5, answer 7ED): DIDs 1E3B pack voltage, 1E3D current, 028C absolute SOC, 1E33 and 1E34 max and min cell, 2A0B temperature, 74CB capacity, 1E32 counters, 02BD odometer, cell voltages from 1E40 | MIT (files carry the MIT text) | read (both files) | ship our own description of the layout. This is the MQB small car family, not MEB. Used as the VW Group BMS layout in `data/vehicles/vw-meb.toml`, marked unconfirmed on MEB |
| goingelectric.de OBD2 list for the e-Up | Names ECU 8C as header 7E5 and 7ED | CC BY-NC-SA, not ours to ship | read | no, cross check only |
| MEB (ID.3, ID.4, Q4 e-tron) BMS identifiers | Searched GitHub, OVMS, goingelectric and forums. No open list with DIDs and scales for MEB was found. The OVMS tree has no MEB module in the part of the listing that was read. vwidtalk and speakev threads exist but returned no text to an automated reader | not found | not found | the MEB profile carries the e-Up family layout flagged `confirmed = false` until a real Q4 e-tron is read |
| Car Scanner and Torque community CSVs | Many user CSVs | per file, mostly none | listed | no, unless a file states a licence |
| EVNotify | App and backend for EV data, uses OBD adapters | not read | unchecked | study |

## Community tools by brand

| Brand | Source | Licence | Use |
|---|---|---|---|
| BMW | uholeschak/ediabaslib (see tool table) | GPL-3.0 | import BMW files, study transports |
| Renault | cedricp/ddt4all (see tool table). README lists ELM327, Vlinker FS, Vgate iCar Pro, OBDLink SX and EX and ELS27 as supported adapters and says the database is an XML and ZIP `ecu.zip` that is not in the repo | GPL-3.0 | import, user supplies |
| VAG | gmenounos/kw1281test (MIT) and bri3d/VW_Flash (custom licence, listed only: flashing tools that mention RSA bypass and encryption, so no) | see rows | study the first, no for the second |
| PSA | ludwig-v/arduino-psa-diag, UDS and KWP frames over CAN, 242 stars, last push Jun 2025 | GPL-3.0 | study |
| Mercedes | jglim/CaesarSuite and rnd-ash/OpenVehicleDiag | MIT, GPL-3.0 | study only |

## Government and public datasets

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| NHTSA vPIC API and standalone database | VIN decoding built from the 565 submissions of makers: world manufacturer identifier (WMI) lists per maker with country, vehicle type and dates (for example `WVW`, `1VW`, `JTD`, `4T1`), plus model and body data. The FAQ page says the API is free, needs no registration and is part of the agency's Open Data work. The downloads page answered but was not read, so file formats are unknown | US government open data, no licence file, the FAQ states free use | read (FAQ page, one live API call for WMI lists) | ship a small WMI to maker and country table fetched from the API (sample `data/samples/nhtsa_vpic_wmi.csv`, notes `docs/sources/nhtsa_vpic.md`). It identifies vehicles, it holds no fault codes |
| Wal33D/nhtsa-vin-decoder | Wrapper for vPIC with an offline table of WMI codes | MIT (repository metadata), the data under it is NHTSA's | read (README top, LICENSE) | study. Fetch vPIC directly instead |
| NHTSA complaints, recalls and investigations downloads | Complaint, recall and investigation records | not read | unchecked. The nhtsa.gov datasets page refused automated reads (403) | no fault code data. Skip unless we want recall lookups |
| EU repair and maintenance information (RMI) | Regulation (EU) 2018/858 Articles 61 and 63 (read on the UK retained copy, EUR-Lex refuses automated reads): unrestricted access for independent operators including tool makers, reasonable fees, time based access by the hour, day, month and year. ACEA's list of 28 maker portal links was read and 17 landing pages opened. Each is a login or subscription portal. Table in `docs/sources/eu_rmi.md` | EU law. The information belongs to each maker and is paid or limited by site terms | read (articles 61 and 63, ACEA list, landing pages). No price, terms of use or export format found. No independent operator association list found | no data to ship. `import` where a user buys access and exports a file. Every portal is `no` for copying |

## Manufacturer data (not free)

| Source | Holds | Use |
|---|---|---|
| Renault DDT `ecu.zip` | Renault ECU definitions from dealer software | import, user supplies |
| BMW EDIABAS `.PRG` `.GRP` | BMW ECU job files from dealer software | import, user supplies |
| Mercedes CBF | Mercedes ECU definitions from DAS and Xentry | import, user supplies |
| VAG ODX and PDX | Volkswagen Group ECU definitions from ODIS | import, user supplies |
| Ross-Tech wiki and labels | Human-written VAG code and coding documentation | no, copyrighted |

## Not found

No open dataset of manufacturer routine identifiers or data identifiers turned up in searches of GitHub and the awesome-canbus list. If one exists, it was not found.

## What we can build with this

Per-source notes and samples: `docs/sources/nhtsa_vpic.md`, `docs/sources/opendbc.md`, `docs/sources/standard_obd_uds.md`, `docs/sources/elm327_adapters.md`, `docs/sources/eu_rmi.md`, `docs/sources/dbc_repos.md`, `docs/sources/iso_checks.md`, `docs/sources/dtc_crosscheck.md`, `docs/sources/j2534.md`, samples in `data/samples/`.

### Dongles

Covered: the ST command names for OBDLink chips, the Wi-Fi default 192.168.0.10 port 35000, the Bluetooth classic SPP profile and the four BLE service layouts to probe, plus a clone detection list. The transport can try the known layouts and fall back to any service with one notify and one write characteristic.

Not covered: GATT tables from a vendor document for vLinker and Vgate, the OBDLink pairing code, any measurement on real hardware.

### Read codes

Covered: all legislated OBD-II fault codes on any compliant car, services 03, 07 and 0A and clear with 04, with the DTC byte decoding from the standard. UDS fault reading through 0x19 and clearing through 0x14 on cars that speak UDS. Raw code numbers always show.

Not covered: manufacturer code text. Generic code text is not copied from any source. Wal33D's generic files were compared with SAE J2012 2002 (54% close match on 200 codes, 68% ignoring location) and stay `study`. What ships instead is `data/dtc/generic.vldb`: 1,988 generic code numbers that J2012 2002 confirms, each described by fields (part, fault, place) in a vbdb pack shipped with the binary and rendered as a sentence from our own vocabulary (`crates/obd/src/vocab.rs`), for example `Bank 1 sensor 2 oxygen sensor: circuit voltage low`. Other codes show system, range and group. No source holds manufacturer code text that we may ship; that comes only by user import from DDT, EDIABAS, ODX or CBF files.

### Live data

Covered: the standard service 01 PIDs and their formulas (about 190 listed on the public page, 20 in the sample), plus service 09 vehicle information (VIN, calibration id). Support is discovered per car from the PID 00, 20, 40 bitmaps. UDS standard identifiers 0xF180 to 0xF19D (software and hardware numbers, VIN) are readable with 0x22. Broadcast signals for a few dozen cars come from opendbc, if the user can sit on the bus.

Not covered: manufacturer PIDs and data identifiers (oil life, battery cell data, gear temperature, most diesel details). No open dataset of them was found. They come only from user imported ECU files.

### Standard bi-directional functions

Covered: the service framing for session control, ECU reset, clear DTC, control DTC setting, tester present, read scaling data, and the OBD-II mode 08 request. These work without manufacturer data and each can be tested on a simulator.

Not covered: the identifiers that make the framing useful. Input output control (0x2F) needs actuator data identifiers, routine control (0x31) needs routine identifiers, and neither has a public list. Mode 08 support in real cars is not measured by any source we read. Writes stay off by default.

### Manufacturer specific functions

Covered: only the import path. odxtools shows how to read ODX and PDX, ediabaslib reads BMW files, ddt4all reads the Renault `ecu.zip`, and the rnd-ash JSON schema is a model for our own format. Transport references exist for K-line (freediag, kw1281test) and J2534 (NikolaKozina/j2534).

Not covered: any shipped function for a named car. The two Mercedes JSON files in the MC2k fork must not be used. The user supplies dealer files and each function carries a verified-on record from a real car.

## Tuning: calibration definitions, checksums, flashing

Details, decisions and the build matrix are in `docs/sources/tuning.md`.

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| RomRaider and ECUFlash XML (`ecu_defs.dtd`) | Public DTD: table2d, table3d, parameter, switch, scales with storage type, endian and to_real and to_byte expressions, addresses. No checksum element | GPL-2.0 (RomRaider repo) | read (DTD, licence) | format: import, we write our own parser. Tool code: study |
| TunerPro XDF | XML tables, axes, embedded data with address, element size, strides, flags, MATH equations | closed freeware tool, no format licence | read (home, support and definitions pages, converter source). No specification found | format: import, learn from user files. No spec |
| ASAM MCD-2 MC (A2L) | Characteristics, axes, record layouts, compu methods, memory segments | ASAM standard, free for members | read (ASAM page, pyA2L README and licence). Spec text not opened | import (maker files). Own parser, no pyA2L code |
| christoph2/pyA2L | A2L 1.7.1 parser in Python. Last push 29 Nov 2026 | GPL-2.0 | read (README, LICENSE, API) | study |
| WinOLS OLS and KP | Project and map pack files. EVC page shows A2L, XDF and checksum plug-ins | closed, commercial | read (evc.de product page) | no |
| kmalinich/MSS52-XDF | One real XDF (BMW MSS52, 87 tables, 206 constants). Last push 9 Dec 2022 | MIT | read (whole file structure) | ship as a parser test fixture with its notice. Other public XDF repos have no licence: study |
| pylessard/python-udsoncan | Routine ids 0xFF00, 0xFF01, 0xFF02, 0xE200 and the annex F ranges | MIT | read (`Routine.py`) | study, standard ids may be implemented |
| RomRaider/SubaruDefs | Subaru definitions for RomRaider and ECUFlash. Last push 25 Jun 2024 | none | read (README, API) | import only, never ship |
| TunerPro definitions page | Community XDF and ADX files for many makes | none, community, unverified | read | import only, never ship |
| bri3d/a2l2xdf | A2L to XDF converter. Last push 18 Oct 2022 | none reported | read (source grep) | study |
| nyetlabs/ME7Sum | Check and fix Bosch ME7.1, 7.5, 7.2 checksums, offsets documented | README says BSD, no LICENSE file | read (README, API) | study the scheme, no code copy until a LICENSE exists |
| bri3d/VW_Flash | UDS flashing and checksum fix for Simos18, DQ250, DQ381, Haldex Gen5 | BSD-2-Clause | read (README, LICENSE) | study |
| driftregion/iso14229 header | UDS 0x23, 0x34, 0x35, 0x36, 0x37, 0x31 shapes, NRCs, with ISO 14229-1:2013 table references | MIT | read (`iso14229.h` parts) | study |
| ISO 14229-1 | Full service text, annex F routine ranges (the ranges and ids 0xFF00 to 0xFF02 are confirmed through udsoncan and VW_Flash) | paid | not opened | study via public summaries. Seed and key algorithms are maker data, no |

## To do

- Done: tuning sources (`docs/sources/tuning.md`). Open: a user supplied XDF or A2L, ISO 14229-1 text (paid), a LICENSE file for ME7Sum.

- Done: both fork branches and the MC2k fork (see table).
- Done: Wal33D provenance (see table).
- Done: opendbc coverage and licence (see table).
- Done: standard function list (see Standard-defined functions).
- Done: EU right to repair summary and maker portal list (`docs/sources/eu_rmi.md`). Open: the Annex X text, portal terms of use and one day price per maker, all behind logins or a blocked EUR-Lex.
- Done: OBDLink, vLinker and Vgate documents (`docs/sources/elm327_adapters.md`). Open: GATT tables from a vendor, measurement on hardware.
- Done: DBC repositories (`docs/sources/dbc_repos.md`).
- Done: ISO 15031 titles and UDS identifier ranges (`docs/sources/iso_checks.md`). Open: edition years, 2013 and 2020 range tables, SAE J2012 titles.
- Done: Wal33D cross-check (`docs/sources/dtc_crosscheck.md`) and our own descriptions for the confirmed codes (`data/dtc/generic.vldb`, see "Our own descriptions" in the cross-check). Open: P2605 is left out because its heater letter differs between the 2002 edition and later lists.

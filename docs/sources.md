# Sources

What we can get data from for fault codes, protocols and special functions.

Status values: `read` means someone read the repo or document and the licence for this note; `listed` means seen in a search result only; `unchecked` means nobody has looked. Licence is the repository licence. It does not cover data the repository only points at.

Use values: `ship` we may include the data in diagbench; `import` the user supplies the file and we parse it; `study` ideas and schema only, nothing copied; `no` do not use.

## Fault codes (read side)

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| Wal33D/dtc-database | `data/source-data/*.txt`, 18,821 lines in 37 files (`CODE - Description`): 9,417 in the generic files `p_`, `b_`, `c_`, `u_codes.txt`, 6,784 in 33 brand files and 2,620 in `other_codes.txt`. Last push 16 Feb 2026, 25 commits, two author names that are the same person. README says MIT and nothing else about origin. Provenance check: the first commit (21 Sep 2025) arrived with all data in one go, no history of where it came from; the only issue (#1, 4 Aug 2026, asks exactly this for commercial use) has no answer; no source list in any doc. Brand files are heavily duplicated (gm, chevy, gmc, buick, cadillac share 364 identical lines; ford and lincoln 384, ford and mercury 390), which points to a scraped web table keyed by brand name, not per brand authorship. A sample of 30 random manufacturer lines compared to mytrile/obd-trouble-codes: 5 identical, 17 same code with a different meaning, 8 absent, so the manufacturer meanings cannot be confirmed by a second source. `other_codes.txt` matches mytrile in 1,889 of 2,620 lines and `audi_codes.txt` holds cause lists instead of descriptions, so some of it is copied from consumer code sites | MIT (copyright line names the author only) | read (README, history, issue, all data files, 30 code sample) | generic p, b, c, u files: study, ship only after cross-checking against public J2012 facts; brand files and `other_codes.txt`: no, origin unknown |
| mytrile/obd-trouble-codes | CSV, JSON and SQLite of 3,071 OBD-II codes with one description each. README points at obd-codes.com for more. Last work 2014 | MIT (copyright Dimitar Kostov, 2014) | read (README, LICENSE, CSV) | no for shipping: data source not stated and obd-codes.com is a copyrighted site. Second source for comparison only |
| todrobbins/dtcdb | `generic.csv`, 490 lines of generic P codes. README lists Wikipedia, SAE J1979, myscantool.com, a Delaware DMV PDF and a law.resource.org copy of J2012 as sources | MIT (copyright trobbins, 2013) | read (README, LICENSE, CSV) | study, mixed sources, not cleared |
| foerbsnavi/OBDex | Detailed generic OBD-II codes | NOASSERTION | listed | no until the licence is clear |
| SAE J2012 and ISO 15031-6 | The generic code definitions | published standards, text is copyrighted, the code numbers are facts | unchecked | study |

## Protocol libraries (no car data)

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| pylessard/python-udsoncan | UDS ISO 14229 client in Python. Last push 26 Oct 2026 | MIT | listed, activity checked | study |
| driftregion/iso14229 | UDS server and client in C for embedded. Last push 29 Sep 2026 | MIT | listed, activity checked | study |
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
| commaai/opendbc | CAN signal definitions for many cars, used by openpilot. 3,595 stars, last push 25 Nov 2026. 61 `.dbc` files in `opendbc/dbc` with 3,916 message definitions in total, covering Acura and Honda, BMW E9x, BYD, Cadillac, Chrysler and Stellantis (PSA AEE2010), Ford, GM, GWM, Hongqi, Hyundai and Kia, Luxgen, Mazda, Mercedes E350 2010, MG, Nissan, Opel, Rivian, Tesla, Toyota and Lexus, Volvo, VW (MLB, MQB, MQB EVO, PQ). `opendbc/car/uds.py` holds the standard UDS service and data identifier names, and each brand folder has firmware version query tables | MIT, one root `LICENSE` (copyright Comma.ai, 2020). No per file licence headers or notices in any `.dbc`. The signals were reverse engineered from cars by the community, the repo does not say from which data; no dealer files are involved | read (README, LICENSE, dbc folder, counts, uds.py) | ship a small sample, study the rest. This is broadcast signals on the bus, not diagnostic routines, and it is mostly ADAS and powertrain messages for openpilot supported cars |

## Standard-defined functions (no manufacturer data needed)

Public ISO services that work across many cars: ISO 14229 Clear DTC (0x14), Read DTC (0x19), ECU Reset (0x11), Input/Output Control (0x2F), Routine Control (0x31), Read Data By Identifier (0x22) for the standardised identifiers. ISO 15031 and SAE J1979 for the legislated OBD-II modes. Status: unchecked, this list is from memory and must be checked against the standards before it drives code.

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

## To do

- Done: both fork branches and the MC2k fork (see table).
- Done: Wal33D provenance (see table).
- Done: opendbc coverage and licence (see table).
- Check the standard service list against ISO 14229 and ISO 15031.
- Look for EU right-to-repair published data (the EU type-approval repair and maintenance information portals).

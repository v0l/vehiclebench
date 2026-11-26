# Sources

What we can get data from for fault codes, protocols and special functions.

Status values: `read` means someone read the repo or document and the licence for this note; `listed` means seen in a search result only; `unchecked` means nobody has looked. Licence is the repository licence. It does not cover data the repository only points at.

Use values: `ship` we may include the data in diagbench; `import` the user supplies the file and we parse it; `study` ideas and schema only, nothing copied; `no` do not use.

## Fault codes (read side)

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| Wal33D/dtc-database | SQLite, about 28,000 codes: 9,415 generic SAE J2012 and about 9,400 manufacturer entries across 33 brands. Source is `data/source-data/*.txt`, one `CODE - Description` per line (per brand files such as `bmw_codes.txt`, `audi_codes.txt`). Last push 16 Feb 2026 | MIT | read (README, data files) | no provenance stated for the manufacturer entries, so ship the generic part and treat the brand files as unverified until their origin is known |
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
| rnd-ash/OpenVehicleDiag | Rust, J2534 and SocketCAN. ECU JSON schema (`SCHEMA.md`). Converter for Mercedes CBF files. Dormant: last code commit Nov 2021 | GPL-3.0 | read (README, activity) | study the schema and J2534 handling |
| MC2k/OpenVehicleDiag (fork) | Adds SLCAN, KWP2000 security access, ECU variant dropdown. Two large ECU JSON files (EGS52, SLF211) apparently converted from CBF. Created 5 Sep 2026, five commits, AI-assisted | GPL-3.0 | listed | study, check where the JSON data came from |
| cedricp/ddt4all | Renault and Dacia ECU communication and parameter screens. Reads an `ecu.zip` database that is not in the repo. Active: last push 24 Nov 2026 | GPL-3.0 | read (README, activity) | import (user supplies `ecu.zip`) |
| uholeschak/ediabaslib | .NET replacement for BMW EDIABAS. Reads `.PRG` and `.GRP` files. Supports D-CAN, BMW-FAST, KWP2000, DS2, ISO 9141. Active: last push 26 Nov 2026 | GPL-3.0 | read (README, activity) | import (BMW files), study the transports |
| fr3ts0n/AndrOBD | Android OBD with any ELM327 adapter | GPL-3.0 | listed | study |
| bri3d/VW_Flash | Flashing VW AG control units over UDS | NOASSERTION | listed | study |
| ludwig-v/arduino-psa-diag | UDS and KWP frames over CAN for PSA and Stellantis | GPL-3.0 | listed | study |
| jakka351/OpenJ2534 | J2534 resources | GPL-3.0 | listed | study |
| Libre-Diagnosctic/libre-automotive-diagnostic | ELM327, OBD-II, DTCs | AGPL-3.0 | listed | study only, AGPL |
| UDSNexus/OpenVehicleDiag branches `egui_ecu_diag` and `inpa` | Fork with two extra branches by an account that also holds CAN and DBC repositories | GPL-3.0 | listed | unchecked, read the branches |

## CAN signal databases (DBC)

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| commaai/opendbc | CAN signal definitions for many cars, used by openpilot. 3,595 stars, last push 25 Nov 2026 | MIT | listed, activity checked, contents not read | study, likely ship once the per-car coverage is checked. This is broadcast signals, not diagnostic routines |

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

- Read the two fork branches (`egui_ecu_diag`, `inpa`) and the MC2k code.
- Find where Wal33D's manufacturer entries come from. The repo does not say.
- Read the opendbc coverage list and its licence terms per file.
- Check the standard service list against ISO 14229 and ISO 15031.
- Look for EU right-to-repair published data (the EU type-approval repair and maintenance information portals).

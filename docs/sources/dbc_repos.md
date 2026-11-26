# DBC repositories

Checked on 26 Nov 2026. Every repository below was cloned (depth 1) and its file list, licence file and `.dbc` files were opened by me. A DBC file holds broadcast signals. A "diagnostic identifier" here means a message definition on a diagnostic CAN id (0x7DF, 0x7E0 to 0x7EF, 0x6xx diagnostic request and response pairs) or a message named OBD, UDS or Diag. Counts of messages are `BO_` lines. Counts were made by a grep, so treat the diagnostic column as approximate.

## awesome-canbus

https://github.com/iDoka/awesome-canbus (CC0-1.0), README read in full for the DBC sections. Its "DBC only" and "Formats" lists hold parsers and converters (cantools, canmatrix, dbcppp, Vector DBC and similar), and one tool that makes DBC files (cabana). It holds no car DBC data repository except commaai/opendbc (named as a project in its footer and in tool descriptions) and nberlette/bmw-dbc (named in the commaai links). So the parser repositories are not rows here, they carry no data. Car DBC repositories below come from GitHub searches for dbc, can, and car brand names, run on 26 Nov 2026.

## Results

| Repository | Cars and files | Messages | Diagnostic ids | Licence | Last push | Status | Use |
|---|---|---|---|---|---|---|---|
| commaai/opendbc | 61 files, see `docs/sources/opendbc.md` | 3,916 | Some: VW MQB has `Diagnose_01` and `OBD_01`, Cadillac CT6 has `Diag_Debug` frames. No UDS request tables in DBC form | MIT | 25 Nov 2026 | read (earlier pass) | ship sample, study the rest |
| nberlette/canbus | BMW E39 and E90, a generic OBD2 file, a J1939 file, a boilerplate. 5 `.dbc` files, 178 stars | 72 | Yes, one: `OBD2.dbc` defines id 2024 (0x7E8) as one OBD2 message, and the E90 file has `OBD_3EF` | MIT (`license.md`) | 22 Jul 2025 | read (file list, licence, DBC files) | study, the DBC files are small |
| nberlette/bmw-dbc | BMW E39 and E90, 2 files, 52 stars. The E90 file has the same content as in canbus. README credits an original KCD file by kmalinich | 69 | One: `OBD_3EF` | MIT | 31 Aug 2021 | read | study, a duplicate of the canbus files |
| Maseg535/E90-and-e8x-DBC-mega-merge-project | BMW E90, E8x and E9x K-CAN in one 386 message file. Built from dzid26/opendbc-BMW-E8x-E9x (MIT), nberlette/canbus and forum posts (bimmerforums, m5board, loopybunny.co.uk) and rusefi tables | 386 | Yes: 10 `DIAG_` messages (9 `DIAG_RESP_xxx`, 1 request, for example 0x612 DME, 0x640 CAS, 0x658 light module) with ISO-TP fields and a UDS service id signal. These describe the response ids only, not the services | MIT, derivative of MIT work. Forum sourced signals have no licence of their own, so provenance is mixed | 24 Nov 2026 | read (README, LICENSE, DBC) | study. The diagnostic address list for BMW E-series is useful as a fact (response id to ECU name). Copy nothing before the forum sources are cleared |
| tesLAXApp/tesLAX-DBCs | Tesla Model S, X and 3, one file per bus (PT, CH, VEH) and shared files. 10 files | 1,251 | Few: debug and warning matrices at 0x7E2 to 0x7EC (named `*_Debug_1Hz`, `*_warningMatrix*`). These sit on the 0x7xx range but are broadcasts | CC-BY-SA-4.0 | 20 Sep 2026 | read (README, LICENSE, file names, grep) | no for shipping, share alike. README says the author does not reverse engineer the signals themselves. Origin of the signals is not stated. Study only |
| onyx-m2/onyx-m2-dbc | Tesla Model 3, one file | 316 | One: `EPBR_info` at 0x7E8 | none in the repo, no licence file | 22 Apr 2024 | read (README, file list) | no. README says the file came from an unknown source |
| joshwardell/model3dbc | Tesla Model 3, one file (see Open DBC collections in `docs/sources.md`) | not counted here | not checked | MIT | 24 Oct 2023 | read (earlier pass) | study |
| smarteng21/SmartCarDBC | Smart ForTwo 450 and Roadster. 1 file | 16 | none | MIT | 8 Dec 2022 | read (README, LICENSE, file) | study, tiny |
| dpriskorn/kia_ceed_dbc | Kia Ceed 2007, one DBC, a signal CSV and a script that extracts streams from `.REF` files | 6 | none | MIT | 18 Jul 2026 | read (README, file list, file) | study, tiny |
| ukoda/NissanLeafCANData | Nissan Leaf ZE0, AZE0 and ZE1 captures. One DBC, `2011_ze0_ev_dala_0x11a_to_0x68c.dbc`, and raw logs | 29 | none | no licence file | 29 Oct 2026 | read (README, file list, DBC) | no, no licence. Captures may be useful to build simulator tests, ask the author |
| AsifAlfandi/Leaf-2025-SV-OpenDBC | Nissan Leaf 2025 student project, 1 DBC and hardware files | 32 | none | no licence file | 11 Nov 2026 | read (file list, DBC) | no, no licence |
| shemps/byd-atto3-openpilot-port | BYD Atto 3 port notes with 2 DBC files. | 33 | none | MIT | 24 Aug 2026 | read (file list, DBC, LICENSE) | study |
| BogGyver/opendbc | 2022 fork of commaai/opendbc, 121 DBC files, many are duplicates | 5,175 | 76 grep hits, mostly the same as upstream | MIT (upstream copy) | 30 Oct 2022 | read (file list, counts) | no. Old fork, use upstream |
| mcirish/TeslaModelS_RefreshCAN.dbc | Placeholder, two files with one message each | 2 | none | no licence | 8 Nov 2023 | read (file list, DBC) | no, empty |
| joaovorocha/ford-transit-can | Notes for a 2017 Ford Transit, no `.dbc` file at all | 0 | n/a | MIT | 9 Jun 2026 | read (file list) | no data in DBC form. Prose notes only |
| nathanjmassey/ford-fusion-hscan | Ford Fusion 2002 to 2012, one DBC with one message (id 0x433 door state). Done with a Bluetooth ELM327 at v2.2. README says nothing was decompiled or copied from diagnostic software | 1 | none, but README also describes reading stored fault counts through the ELM327 | CC-BY-4.0 | 8 Nov 2026 | read (README, LICENSE, DBC) | study. A good example of a documented, honest provenance. Data is tiny. Worth citing in our own docs |
| commaai/opendbc-data | Reports about the openpilot fleet (HTML), no DBC | 0 | n/a | none stated | 30 Aug 2026 | read (file list) | no, no DBC files in it |
| amund7/CANBUS-Analyzer | Analyzer for Scan My Tesla, no DBC files | 0 | n/a | none stated | 5 Jul 2024 | read (file list) | no |

Counts for other repositories in the search results (CAN_Commander, canmatrix, can-go, canpp, CanLab, cabana forks, parsers) were listed by name and star count only and not opened: they are tools, not DBC data. `ebroecker/canmatrix` (BSD-2-Clause, 1,095 stars, pushed 24 Nov 2026) and `eerimoq/cantools` are parsers and are useful as references when we write a DBC reader.

## Summary

- Only commaai/opendbc is a real, licensed, maintained data set. Everything else is a single car or a small set.
- The diagnostic content of DBC files is thin. Almost no file describes request and response services. The best find is the BMW E-series merge, which lists 10 diagnostic messages with the ECU names. Nothing in DBC form gives routine or data identifiers.
- Several files copy forum posts or unknown sources (onyx-m2-dbc, the BMW merge, tesLAX). Licence text on the repo does not clear the signal definitions inside. Ship only what has a stated capture origin, which today is only opendbc (stated as community reverse engineering with cabana, no dealer files).
- The commaai `opendbc/car/uds.py` firmware version query tables are the closest open data to diagnostic identifiers (read in the earlier pass).

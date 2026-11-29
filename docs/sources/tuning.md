# Tuning sources

Research for issue 1623, the first link of the tuning chain (goal g6, under the g4 safety rules). No code. Every claim below says whether the source was opened. A row is `read` only if it was. Dates are from the GitHub API on the day of the check.

Use values are the same as in `docs/sources.md`: `ship`, `import`, `study`, `no`.

## 1. Calibration definition formats

| Format | Describes | Documented | May we read it |
|---|---|---|---|
| RomRaider and ECUFlash XML | `ecu_defs.dtd` (opened, raw file from RomRaider/RomRaider) is the public schema. A `rom` has `idaddress`, `idstring`, `base`, `memmodel`, `flashmethod`, `caseid` and can inherit another rom (`abstract`). Tables: `table3d` (x and y axes, `sizex`, `sizey`, separate `xaddress`, `yaddress`), `table2d` (one axis, `size`, `axisaddress`), `parameter` (a scalar), `switch` and `switchgroup` (bit flags with `on` and `off` data). A `scale` has `storagetype` (uint8, int8, uint16, int16, float, hex, char), `endian` (big or little), and a `unit` with `to_real` and `to_byte` expressions, a display format and increments. Categories and a user level 1 to 5 group tables. Addresses are attributes. There is no checksum element in the DTD | Yes, the DTD is in the open repo with the GPL-2.0 tool. The DTD has no prose, so the meaning of `base` and the expression syntax come from reading the tool | Yes. A format is an interface. We write our own parser. The GPL-2.0 tool code is studied, not copied |
| TunerPro XDF | XML with `XDFHEADER`, `XDFTABLE`, `XDFAXIS`, `EMBEDDEDDATA`, `MATH`, `VAR`, `REGION`, `BASEOFFSET`. Read in a real file, `kmalinich/MSS52-XDF` `mss52.xdf` (MIT, XDF version 1.70, 387 KB, opened). Root `XDFFORMAT version`. `XDFHEADER` holds `flags`, `fileversion`, `deftitle`, `description` (compatible software ids), `author`, `BASEOFFSET offset subtract`, `DEFAULTS datasizeinbits sigdigits outputtype signed lsbfirst float`, `REGION type startaddress size name` and `CATEGORY index name`. Objects (counts in that file: 87 `XDFTABLE`, 206 `XDFCONSTANT`, 59 `XDFFUNCTION`, 26 `XDFFLAG`, 23 `XDFPATCH`): `XDFCONSTANT` (a scalar), `XDFTABLE` (`XDFAXIS id=x|y|z`), `XDFFUNCTION` (a curve), `XDFFLAG` (`mask` on a byte), `XDFPATCH` with `XDFPATCHENTRY name address datasize patchdata basedata`. Data location is `EMBEDDEDDATA mmedaddress mmedelementsizebits mmedrowcount mmedcolcount mmedmajorstridebits mmedminorstridebits mmedtypeflags` (0x01, 0x04 and 0x05 occur). Axis labels `indexcount`, `LABEL index value`, scaling `MATH equation` with `VAR id`, `units`, `decimalpl`, `datatype`, `unittype`, `outputtype`, `DALINK index`. Limits are `min` and `max` on a z axis and `rangelow` and `rangehigh` on constants. Byte order is the `lsbfirst` default and per object flags, not an element. The converter `bri3d/a2l2xdf` writes the same elements. **Checksums:** this file has no checksum element. The two checksums are plain `XDFCONSTANT` entries titled `Checksum, master` and `Checksum, slave` at 0x3FFC and 0x7FFC, 16 bit, so the file says where the checksum is but not how it is computed. The `willemml/xdftuneparser-rs` parser source (opened) names an `XDFCHECKSUM` element and skips it, but its sample XDF has none, so the checksum element is unconfirmed | No published specification found. tunerpro.net home and support pages (opened) say nothing about the XDF structure and note V6 definitions that use new XDF features do not open in older versions. The tool is closed source freeware | Yes to read user supplied files by what the files contain. The MIT file above can be a test fixture with its notice kept. The other XDF repos found (`saildot4k/MSS54-XDFs`, `Corbanistan/BMW-N54-Tuning-Resources`, `whalenlg/xdf_parser`, `willemml/xdftuneparser-rs`) have no licence, so study only. No specification means every flag needs a test against a known good file. Do not reverse engineer the closed tool binary |
| ASAM MCD-2 MC (A2L, ASAP2) | `MEASUREMENT`, `CHARACTERISTIC` (VALUE, CURVE, MAP, CUBOID, VAL_BLK, ASCII), `AXIS_DESCR` and `AXIS_PTS`, `RECORD_LAYOUT` (data types, byte order, element order), `COMPU_METHOD` and `COMPU_TAB` (raw to physical, linear and rational and table), `UNIT`, `FUNCTION`, `GROUP`, `MOD_PAR` (memory segments, version, EPK), `VARIANT_CODING`. Addresses are absolute ECU addresses. A checksum is described by `MOD_PAR` memory segments and the optional `CHECKSUM` keyword, not by the algorithm | ASAM page (opened, asam.net/standards/detail/mcd-2-mc) lists version 1.7.1 as free for members and viewable online. The grammar is public in practice through the pyA2L parser (GPL-2.0, supports 1.7.1, active, last push 25 Nov 2026, README opened). The specification text itself was not opened | Yes to read a user supplied file. We write our own parser from the grammar. Do not copy pyA2L code (GPL-2.0). A2L files from makers are maker data: import only |
| WinOLS OLS and KP | OLS is a WinOLS project (rom, maps found by the user, comments, versions). KP is a map pack, a list of map definitions that can be applied to other files | No public specification. EVC's product page (`https://www.evc.de/en/product/ols/`, opened) shows WinOLS as a commercial product with importers and exporters as plug-ins (Damos and A2L, xcal, xdf) and checksum plug-ins (Bosch MDG1, MED17 and EDC17, Siemens Tricore). So OLS and KP are closed, and WinOLS itself reads and writes A2L and XDF, which are the formats we handle | No. Closed format, no public spec, and packs circulate with unclear rights. Not planned. A user can export to a documented format instead |
| Bosch DAMOS, ODX, CDD, Vector formats | Maker or supplier calibration descriptions (DAMOS is Bosch, ODX is ISO 22901) | ODX is an ISO standard. DAMOS is not public. Not opened | ODX: see `docs/sources.md`. DAMOS: no, supplier data |
| Our own TOML (planned) | A small neutral format we own, converted from the formats above on import | Ours | ship |

What the three readable formats cover, side by side:

| Property | RomRaider and ECUFlash | XDF | A2L |
|---|---|---|---|
| 1D value and switch | parameter, switch | constant, flag | VALUE, VAL_BLK |
| 2D and 3D table | table2d, table3d | XDFTABLE with one or two axes | CURVE, MAP, CUBOID |
| Axis | inline address, static axis, size | XDFAXIS | AXIS_DESCR, shared AXIS_PTS |
| Scaling | to_real and to_byte expressions | MATH equation | COMPU_METHOD |
| Data type | storagetype | element size bits and flags | RECORD_LAYOUT |
| Endianness | endian per scale | flag bit | MOD_COMMON BYTE_ORDER and layout |
| Checksum | no | address only, as a constant (MSS52 file). No algorithm | not the algorithm |
| Limits (min and max) | not in the DTD | `min` and `max` on the z axis, `rangelow` and `rangehigh` on constants (read in a real file) | LOWER_LIMIT and UPPER_LIMIT on CHARACTERISTIC (from the A2L grammar, not opened in a file) |

## 2. Open definition collections

| Collection | What | Licence | Status | Decision |
|---|---|---|---|---|
| RomRaider/RomRaider `definitions/` | `cars_def.xml`, `log_defs.xml` (logger parameters), the DTDs `ecu_defs.dtd`, `logger.dtd`, `profile.dtd`, `cars_def.dtd`. The ECU rom definitions are not in this folder | GPL-2.0 (`license.txt` opened) | read | The DTDs are the format reference, study. Logger definitions: study, they cover Subaru and Mitsubishi style SSM and similar and need a licence reading per file before any copy |
| RomRaider/SubaruDefs | Subaru ECU definitions for RomRaider and ECUFlash, a fork of Merp/SubaruDefs. Last push 25 Jun 2024 | No licence file and the GitHub API reports none. README (opened) carries a risk disclaimer and no grant | read (README, API) | import only. With no licence nobody may copy it, so we do not ship it. A user may load their own copy |
| TunerPro definitions page | Community definitions for GM, Ford, BMW and others, filterable | No licence. Page (opened) says they are community contributed, from various sources, some unverified, used at your own risk, and the owner takes removals on request | read | import only. We do not mirror them |
| oldskulltuning.com, Gearhead-EFI, LS_Based_Engine_Repository, BMW-XDFs | Named by the TunerPro page as other sources | Not checked | listed | unchecked, so no |
| bri3d/a2l2xdf | A2L to XDF converter and `default.csv`. Last push 18 Oct 2022 | none reported by the API | read (source listing, grep of the XDF writer) | study the XDF structure only |
| Maker A2L, DAMOS, flash containers, dealer files | Calibration data of the makers | Maker copyright | not opened | no to ship. Leaked or cracked files never go in the repository (non goal). A user may import files they own |
| A definition we write ourselves from a car we own | For example the Kia EV6, VW Polo | Ours | none yet | ship, each with a verified-on record |

Rule: we ship the parser and our own definitions. A user imports third party definitions. Anything with no licence stays out of the repository.

## 3. Checksums

| Source | Holds | Licence | Status | Use |
|---|---|---|---|---|
| nyetlabs/ME7Sum (was nyetwurk) | C tool to check and correct Bosch ME7.1, ME7.5 (VAG) and ME7.2 (Porsche) images. README (opened) lists for Porsche ME7.2: two start-up word sums, a page sum of first and last words of 8 KB pages, a standard CRC32 over `0x10000-0x1FC03` stored at `0x1FC0E`, and two multipoint blocks. Offsets verified on 157 factory images. It warns never to use it on tuner modified files, some tuners change the checksums, and some files need two passes. The repo has no `LICENSE` file (404). The README says BSD and does not name a version | BSD by README text only, no licence file, API reports none. Last push 28 Nov 2026 | read (README, API, licence path) | study the scheme. Reimplementing the published offsets as facts is fine. Do not copy the C code until the licence file exists |
| bri3d/VW_Flash | UDS flasher for Simos18.1, 18.6, 18.10, DQ250-MQB, DQ381-MQB, Haldex Gen5. Fixes checksums for application and calibration blocks. Notes RSA bypass patches for some Simos units. Last push 3 Aug 2026 | BSD-2-Clause (LICENSE opened, copyright 2022 to 2024 Brian Ledbetter) | read (README, LICENSE) | study. Code may be reused with the notice kept, but the RSA bypass patches are not something we ship |
| RFC 1952, CRC-32 standard parameters | Standard CRC-32 (polynomial 0x04C11DB7, reflected) used inside ME7.2 | public algorithm | not opened | implement and test against known vectors |
| Additive word and byte sums | The ROMSYS sums above | facts about the layout | read (via ME7Sum README) | implement and test |
| Simos, EDC17, MED17, Marelli, Delphi | Several are checksum plus RSA signature or hash chains | Not found in a public description we opened | not opened | not documented well enough. Refuse to write, as g6 demands |

Documented well enough to implement and test now: Bosch ME7.1, ME7.5 and ME7.2 (public offsets, public tool, a corpus of factory images needed to test, which we do not have). Everything else is unverified.

Safety rules that follow from the ME7Sum warnings: verify the checksum of the original image before touching it, refuse an image whose checksums do not verify or that does not match a known software id, always take a full read first, and read back after the write.

The VW_Flash LICENSE file is BSD-2-Clause although the GitHub API reports NOASSERTION.

## 4. Reading and flashing over UDS (ISO 14229-1)

ISO 14229-1 is a paid standard and was not opened. What was opened is the MIT licensed `driftregion/iso14229` header (`iso14229.h`, line 195 and following, citing ISO 14229-1:2013 table numbers), which shows the shape of each service. The wire layouts below are the commonly published ones and agree with that header where it shows them.

| Service | Use | What the opened header confirms |
|---|---|---|
| 0x10 DiagnosticSessionControl | Switch to programming session (0x02) or extended (0x03) before any memory service | listed by udsoncan docs (opened) |
| 0x27 SecurityAccess | Seed request (odd subfunction) and key send (even). The algorithm is maker data | NRCs 0x33, 0x35, 0x36, 0x37 (denied, invalid key, attempts exceeded, delay not expired) are in the header |
| 0x23 ReadMemoryByAddress | `addressAndLengthFormatIdentifier` byte, then address and size | event `UDS_EVT_ReadMemByAddr` |
| 0x34 RequestDownload | `dataFormatIdentifier` (compression and encryption nibbles), `addressAndLengthFormatIdentifier`, address, size. Positive reply carries `maxNumberOfBlockLength` | `UDSRequestDownloadArgs_t`, `maxBlockLength` in the reply |
| 0x35 RequestUpload | Same layout as 0x34, the ECU sends data back through 0x36 | `UDSRequestUploadArgs_t` |
| 0x36 TransferData | `blockSequenceCounter` (starts at 1, wraps) then data of at most the block length | `xferBlockSequenceCounter`, NRC 0x73 wrong block sequence counter, NRC 0x71 suspended |
| 0x37 RequestTransferExit | Ends the transfer | `UDSRequestTransferExitArgs_t` |
| 0x31 RoutineControl | Subfunction (start 0x01, stop 0x02, results 0x03), 16 bit routine identifier, optional record | `UDSRoutineCtrlArgs_t` has `ctrlType`, `id`, option record |
| 0x11 ECUReset | Hard reset after the flash | not shown in the part read |

Routine identifiers, from two opened sources. `pylessard/python-udsoncan` `udsoncan/common/Routine.py` (MIT) defines `EraseMemory = 0xFF00`, `CheckProgrammingDependencies = 0xFF01`, `EraseMirrorMemoryDTCs = 0xFF02` and `DeployLoopRoutineID = 0xE200`, and maps ranges as in ISO 14229:2006 annex F: 0x0200 to 0xDFFF vehicle manufacturer specific, 0xE000 to 0xE1FF OBD test ids, 0xF000 to 0xFEFF system supplier specific. `bri3d/VW_Flash` `lib/flash_uds.py` (BSD-2-Clause, opened) calls `start_routine(Routine.EraseMemory, data=bytes([0x1, block_identifier]))` and `start_routine(Routine.CheckProgrammingDependencies)` after the blocks.

| Routine id | Meaning | Confirmed by |
|---|---|---|
| 0xFF00 | Erase memory | udsoncan constants and VW_Flash use. Two sources, but the record bytes (here `0x01` and a block number) are VW specific |
| 0xFF01 | Check programming dependencies | udsoncan constants and VW_Flash use. Two sources |
| 0xFF02 | Erase mirror memory DTCs | udsoncan only |
| 0x0202 | Check block (CRC32 and RSA signature) on VW Simos CBOOT, data `01, block id, 00, 04, checksum` | VW_Flash only, maker specific |
| 0x0203 | Check programming precondition on VW | VW_Flash only, maker specific |

The driftregion `iso14229` examples (opened listing) and header contain no routine id for erase or check, only the generic 0x31 handler, so they confirm the service but not the ids. The VW_Flash `docs/docs.md` (opened) describes the order: preconditions routine, erase block, RequestDownload, TransferData, exit, checksum routine, then a final programming complete routine, and says the real procedure is in the maker's ODX flash data, so ids are maker data. The two standard ids 0xFF00 and 0xFF01 may be implemented. Everything else is per ECU data with a verified-on record.

Typical bootloader session, from the services above: extended session, communication control and DTC setting off, programming session, security access, optional write of fingerprint (0x2E), erase routine, 0x34, 0x36 blocks, 0x37, check routine, ECU reset. Many VW AG and other makers add a signature or RSA check on the downloaded block. A client that cannot sign must stop.

Seed and key algorithms, RSA keys, bootloader images and signing tools are maker data. We do not ship them. A user supplied plug-in may provide an algorithm for an ECU the user owns (import only). Standard negative responses must be shown to the user, never hidden (non goal: no claiming success without the ECU's reply).

## 5. Legal notice, facts only

This is a factual summary for an honest in-app notice. It is not legal advice.

| Region | What the text says | Source and status |
|---|---|---|
| EU | Regulation (EC) 715/2007 Article 3(10) defines a defeat device as any element of design that senses temperature, vehicle speed, engine speed, gear, manifold vacuum or any other parameter to activate, modulate, delay or deactivate any part of the emission control system, reducing its effectiveness under conditions reasonably expected in normal use. Article 5(2): the use of defeat devices that reduce the effectiveness of emission control systems is prohibited, with exceptions for engine protection, engine starting and conditions covered by the test procedure. Article 13 requires Member States to set effective, proportionate and dissuasive penalties for infringements by manufacturers. The text binds manufacturers and type approval. A calibration that changes an approved vehicle can make the vehicle not match its type approval, which is enforced under national law | read, EUR-Lex HTML text of the Regulation (opened in a browser) |
| UK | Road Vehicles (Construction and Use) Regulations 1986, regulation 61A(3): no person shall use, or cause or permit to be used, on a road a vehicle first used on or after 1 January 2001 that does not meet its emission limit values, unless, among other conditions, the failure does not result from an alteration to the propulsion unit or exhaust system. MOT Inspection Manual for cars and light vans, section 8.2.2.1: a diesel particulate filter cut open and rewelded is rejected unless there is evidence of a valid reason, and evidence that a DPF has been tampered with is a major defect | read, legislation.gov.uk regulation 61A (first 8000 characters) and the gov.uk MOT manual section 8 |
| US | Clean Air Act section 203(a)(3), 42 U.S.C. 7522(a)(3): it is prohibited (A) to remove or render inoperative any emission device or element of design installed in compliance with the regulations, and for any person to knowingly do so after sale, and (B) to manufacture, sell or install any part whose principal effect is to bypass, defeat or render inoperative such a device where the person knows or should know. Civil penalties are under 42 U.S.C. 7524. The EPA page on case resolutions (opened) quotes $4,527 per tampering event or sale of a defeat device under 40 CFR 19.4. 40 CFR 1068.101(b) (opened) is the parallel text for nonroad engines and equipment and lists $4,454 per violation for anyone other than a manufacturer or dealer, both before later adjustments | read, Cornell LII 42 U.S.C. 7522 (first 24000 characters), eCFR 40 CFR 1068.101, EPA page |
| Ireland | Regulation (EU) 715/2007 is an EU regulation and applies directly in Ireland with no transposing act (the same text as the EU row, Articles 3(10), 5(2), 13). Road Traffic (Construction and Use of Vehicles) Regulations 2003, S.I. No. 5/2003 (opened in full on irishstatutebook.ie): it covers weights, dimensions, trailers, suspension, wheels and tyres, and permits. A search of its text finds no emission or exhaust provision, so it does not carry the rule. The NCT is run under the Road Traffic (National Car Test) Regulations. S.I. No. 4/2023, Road Traffic (National Car Test) (Amendment) Regulations 2023 (opened), carries the testing manual and says it amends Directive 2014/45/EU. Item 8.2.1.1 for petrol: (a) emission control system fitted by the manufacturer is absent, modified or obviously defective, and (b) exhaust system incomplete, bypassed, incorrectly assembled or unsafely modified. Item 8.2.2.1 for diesel: (a) the emission control system fitted by the manufacturer is absent, incomplete, incorrectly assembled or obviously defective. Item 8.2.1.2 includes OBD indicating significant malfunction. nct.ie (opened) states the NCT falls under Directive 2014/45 and aims to reduce harmful emissions. The manual lists a fail mark for each item, but I did not extract which are fail and which are advisory, and no penalty section for the owner was read | read (S.I. 5/2003, S.I. 4/2023, nct.ie). Gap: owner offence and penalty under the Road Traffic Acts, and the fail grading |

Notice the app can show, built from the above: changes to engine, emission or safety related calibration may make a vehicle fail an emissions test or stop it meeting its type approval, may be illegal to use on a public road, and the person who makes the change is responsible. Competition and off road use are treated differently in some regions. We do not give legal advice. Emission related maps (DPF, EGR, SCR or AdBlue, lambda, catalyst, evaporative) get an extra warning and are write protected by default.

## 6. What we can build

| Feature | What the data above covers | What it does not cover |
|---|---|---|
| Map viewing | Parse RomRaider and ECUFlash XML, XDF and A2L a user imports into one neutral model (tables, axes, scalings, data types, endianness, addresses). Show a rom through that model. Identify a rom by `idaddress` and `idstring` or A2L EPK | No shipped definitions that are licensed. No rom of any car without a user file. XDF specifics need real files to confirm. WinOLS formats |
| Map editing | Same model with bounds from A2L limits and XDF min and max. Write back to a file, not an ECU | Safe ranges per car. Checksum update for anything but the documented ME7 family. A user file may have wrong definitions (the TunerPro and SubaruDefs notices say so) |
| Limits and safeties | Our own policy rules (g4 and g6): full backup first, checksum verified before and after, unknown software id refused, read back after write, emission maps write protected, writes off by default | Real per ECU limits. A2L limits are the maker's authoring limits and may be absent. We have no source of safe values per engine |
| Datalogging | RomRaider `logger.dtd` and `log_defs.xml` show a logging definition model. Our standard OBD-II and UDS reads need no tuning data. Live data goes through the existing protocol layer | Manufacturer specific parameters addresses or DIDs for a given engine. Memory reads through 0x23 need the ECU to allow it, which needs seed and key |
| Flashing | UDS services in section 4 are public in outline, with an open implementation (iso14229, MIT) and VW_Flash (BSD-2-Clause) as study references. Our test plan can use a simulator | Seed and key, signing, bootloader images, erase and check routine ids and parameters, flash block layouts per ECU. Without them an unknown ECU is refused. No hardware verified record exists |

## Open items

- XDF `mmedtypeflags` bits as `crates/calib` reads them: 0x01 signed, 0x02 LSB first, 0x04 column major, 0x10000 float. Inferred, not from a specification: `bri3d/a2l2xdf` writes 0x02 with `lsbfirst="1"` defaults, 0x06 on z axes and adds 0x10000 for FLOAT32_IEEE; in the MSS52 file the signed bit 0x01 is set on 22 of the 87 z axes, 8 of them with a negative `min`, and 3 z axes with a negative `min` have no flags at all, so the file does not settle the bit. Any other bit makes the object skipped. Confirm each bit against a TunerPro reading of a known image.
- A licensed XDF or A2L of a car the user owns, for a fixture beyond the MIT MSS52 file (user supplied).
- ISO 14229-1 text, paid standard (user decision to buy). The public ids above come from udsoncan citing annex F.
- Irish owner offence and penalty under the Road Traffic Acts, and the NCT fail grading, were not extracted.
- Ask nyetlabs/ME7Sum for a LICENSE file before any code reuse (maintainer action).

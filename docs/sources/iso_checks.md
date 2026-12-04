# ISO and SAE number checks

Checked on 26 Nov 2026. Goal: confirm part titles and identifier range limits from public pages. The ISO catalogue (iso.org, 403), the ANSI webstore (403, Cloudflare challenge), Beuth and SIS (404 on the guessed urls) and the SAE pages (generic page title only, no content) refused or returned nothing useful. So every title below rests on Wikipedia, a secondary source, and every range on open source code that cites the 2006 edition of ISO 14229. Nothing was read from a standard.

Pages used:

- WK1: https://en.wikipedia.org/wiki/On-board_diagnostics, bibliography section (raw wikitext read through the `action=raw` form, which the site allows).
- WK2: https://en.wikipedia.org/wiki/ISO_15765-2 (raw text).
- WK3: https://en.wikipedia.org/wiki/OBD-II_PIDs (raw text, reference list).
- WK4: https://en.wikipedia.org/wiki/Unified_Diagnostic_Services (raw text).
- U1: pylessard/python-udsoncan (MIT, pushed 26 Oct 2026), `udsoncan/common/dids.py` and `udsoncan/common/Routine.py`, cloned and read. Both name the range tables as "ISO-14229:2006, Annex F".
- U2: https://uds.readthedocs.io/en/stable/pages/knowledge_base/service.html (py-uds knowledge base), read for session type, reset type, DTC extended record and event ranges.
- U3: https://udsoncan.readthedocs.io/en/latest/udsoncan/services.html, read for service parameter ranges.
- U4: richClubb/python-uds and driftregion/iso14229 cloned and searched for a second statement of the identifier ranges. Neither holds a range table (python-uds has only the 0xF180 example, iso14229 only 0xF190 in tests).

## ISO 15031 part titles

| Part | Title as listed on WK1 | Second source | State |
|---|---|---|---|
| ISO 15031 (whole) | Communication between vehicle and external equipment for emissions-related diagnostics. WK1 cites the 2010 edition | none | single secondary source |
| 15031-1 | General information and use case definition | none | single secondary source |
| 15031-2 | Guidance on terms, definitions, abbreviations and acronyms | none | single secondary source |
| 15031-3 | Diagnostic connector and related electrical circuits, specification and use | none | single secondary source |
| 15031-4 | External test equipment | none | single secondary source |
| 15031-5 | Emissions-related diagnostic services | WK3 describes J1979 as the services standard, the ISO title is not repeated | single secondary source |
| 15031-6 | Diagnostic trouble code definitions | none | single secondary source |
| 15031-7 | Data link security | none | single secondary source |

No catalogue page was readable, so edition years of each part stay unchecked. Part numbers and titles are safe to use in prose labelled "per Wikipedia". Do not quote them as ISO catalogue text.

Related standards (same checks):

| Standard | Title as seen | Source | State |
|---|---|---|---|
| ISO 15765-1 | General information and use case definition | WK2 | single source |
| ISO 15765-2 | Transport protocol and network layer services. Series headline: Road vehicles, Diagnostic communication over Controller Area Network (DoCAN). WK2 links the 2016 edition | WK2. WK1 lists the older wording "Network layer services" | two pages on the same wiki |
| ISO 15765-3 | Implementation of unified diagnostic services (UDS on CAN), replaced by ISO 14229-3 | WK2 | single source |
| ISO 15765-4 | Requirements for emissions-related systems. WK1 cites the 2005 edition | WK1, WK2 | two pages on the same wiki |
| ISO 14229-1 | Unified diagnostic services (UDS), Part 1: Application layer, 2020 edition | WK4 reference | single source |
| ISO 14230 | Keyword Protocol 2000: part 1 physical layer, 2 data link layer, 3 application layer, 4 requirements for emission-related systems | WK1 | single source |
| SAE J1979 | WK3 cites the 2017 edition titled "E/E Diagnostic Test Modes" and a "Digital Annex of E/E Diagnostic Test Modes" (J1979-DA) | WK3 | single source |
| SAE J2012 and J2012-DA | titles not found on a readable page | none | unchecked |

## UDS identifier range limits

U1 is code that states it follows ISO 14229:2006 Annex F. The 2013 and 2020 editions may differ. No second source holding a range table was found (U4). So the tables below are `single source, 2006 edition`, except where U2 is named.

### Data identifiers (2 bytes), U1

| Range | Meaning |
|---|---|
| 0x0000 to 0x00FF | reserved by ISO and SAE |
| 0x0100 to 0xEFFF | vehicle manufacturer specific |
| 0xF000 to 0xF00F | network configuration for tractor trailer applications |
| 0xF010 to 0xF0FF | vehicle manufacturer specific |
| 0xF100 to 0xF17F | identification option, vehicle manufacturer specific |
| 0xF180 to 0xF19F | standardised identification identifiers (boot and application software, fingerprints, session, spare part, supplier, dates, VIN at F190, hardware and software numbers, ODX file F19E, entity F19F). 0xF18F is reserved |
| 0xF1A0 to 0xF1EF | identification option, vehicle manufacturer specific |
| 0xF1F0 to 0xF1FF | identification option, system supplier specific |
| 0xF200 to 0xF2FF | periodic data identifiers (service 0x2A, first byte 0xF2, also in U2) |
| 0xF300 to 0xF3FF | dynamically defined data identifiers (U2 gives 0xF200 to 0xF3FF as the range for service 0x2C) |
| 0xF400 to 0xF5FF | OBD data identifiers |
| 0xF600 to 0xF7FF | OBD monitor data identifiers |
| 0xF800 to 0xF8FF | OBD info type identifiers |
| 0xF900 to 0xF9FF | tachograph |
| 0xFA00 to 0xFA0F | airbag deployment |
| 0xFA10 to 0xFAFF | safety system |
| 0xFB00 to 0xFCFF | reserved for legislative use |
| 0xFD00 to 0xFEFF | system supplier specific |
| 0xFF00 to 0xFFFF | reserved by ISO and SAE |

The earlier "not verified" note in `docs/sources.md` is answered as: manufacturer data identifiers are 0x0100 to 0xEFFF plus 0xF010 to 0xF0FF and the option sub ranges above, per U1. Marked single source, 2006 edition.

### Routine identifiers, U1

| Range | Meaning |
|---|---|
| 0x0000 to 0x00FF | reserved by ISO and SAE |
| 0x0100 to 0x01FF | tachograph test ids |
| 0x0200 to 0xDFFF | vehicle manufacturer specific |
| 0xE000 to 0xE1FF | OBD test ids |
| 0xE200 | deploy loop routine |
| 0xE201 to 0xE2FF | safety system routine ids |
| 0xE300 to 0xEFFF | reserved |
| 0xF000 to 0xFEFF | system supplier specific |
| 0xFF00 | erase memory |
| 0xFF01 | check programming dependencies |
| 0xFF02 | erase mirror memory DTCs |
| 0xFF03 to 0xFFFF | reserved |

0xFF00 as erase memory agrees with the opendbc `uds.py` value noted in the first pass. The rest is single source.

### Sub-function ranges seen in U2 (a knowledge base, not the standard)

| Item | Ranges |
|---|---|
| DiagnosticSessionControl types | 0x01 default, 0x02 programming, 0x03 extended, 0x04 safety system, 0x05 to 0x3F reserved, 0x40 to 0x5F vehicle manufacturer, 0x60 to 0x7E system supplier |
| ECUReset types | 0x01 to 0x05 standard, 0x06 to 0x3F reserved, 0x40 to 0x5F manufacturer, 0x60 to 0x7E supplier |
| ControlDTCSetting types | 0x01 on, 0x02 off, 0x40 to 0x5F manufacturer, 0x60 to 0x7E supplier |
| DTC extended data record numbers | 0x01 to 0x8F manufacturer, 0x90 to 0x9F regulated emissions OBD, 0xA0 to 0xEF regulated, 0xFE all regulated OBD, 0xFF all |
| Clear DTC groups | 0xFFFF33 emissions, 0xFFFFD0 safety, 0xFFFFFE VOBD, 0xFFFFFF all |
| ReadDTCInformation DTC format identifier | 0x00 SAE J2012-DA format 00, 0x01 ISO 14229-1, 0x02 SAE J1939-73, 0x03 ISO 11992-4, 0x04 J2012-DA format 04 |

The 0xFFFFFE group is new compared with the first pass.

## Still unchecked

- Edition years of each ISO 15031 part.
- Any range table from the 2013 or 2020 edition of ISO 14229-1.
- Titles of SAE J2012 and J2012-DA.
- Manufacturer code ranges for DTCs (P1xxx, P3xxx and so on).

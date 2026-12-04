# Standard OBD-II and UDS tables

Samples: `data/samples/standard_obd2_mode01_pids.csv` (20 service 01 PIDs) and `data/samples/standard_uds_dids.csv` (20 standard data identifiers).

## Fetch

- https://en.wikipedia.org/wiki/OBD-II_PIDs for services, PIDs, formulas and the DTC byte layout.
- https://en.wikipedia.org/wiki/Unified_Diagnostic_Services for service ids and negative response codes.
- https://uds.readthedocs.io/en/stable/pages/knowledge_base/service.html for sub-functions.
- `opendbc/car/uds.py` in commaai/opendbc for the data identifier names.

## Licence

The standards (SAE J1979, ISO 15031, ISO 14229) are copyrighted and paid. Service numbers, PID numbers, formulas and identifier numbers are facts and we record only those, in our own words. The Wikipedia pages are CC BY-SA, so do not copy their prose or tables whole. The py-uds documentation is not read for its licence yet, copy nothing from it beyond numbers.

## Watch for

- Wikipedia is a secondary source. Before a PID formula drives code, check it against a decoded real capture or a second tool (python-OBD or AndrOBD, both GPL, read only).
- The ISO pages refused automated reads, so exact ISO part titles are not verified.
- A formula given as `A*100/255` in the sample is our rewriting of the page, check units on each use.
- Which PIDs a car supports comes from the PID 00, 20, 40 bitmaps, not from this list.

## Freeze frames, readiness and mode 06

Used by `crates/obd/src/freeze.rs`, `monitors.rs` and `tests06.rs`. Read 2026-12 from public summaries only, never from the SAE text:

- Mode 02 request `02 PID frame`, answer `42 PID frame data`, PID 02 in a frame names the code that stored it: https://github.com/evrenonur/obd2-elm327-pid-reference (OBD2_Complete_PID_Reference_EN.md, section 6) and the Wikipedia OBD-II PIDs page (service 02).
- PID 01 and PID 41 layout (A7 MIL, A6 to A0 code count, B3 spark or compression, B2 to B0 supported and B6 to B4 incomplete for misfire, fuel and components, C supported and D incomplete per engine type group): python-OBD `obd/decoders.py` `status()` and `obd/codes.py` `BASE_TESTS`, `SPARK_TESTS`, `COMPRESSION_TESTS` (GPL, read only, names rewritten in our words), checked against the ELM327 datasheet example `41 01 81 07 65 04` (page 34).
- Mode 06 on CAN, 9 bytes per result (MID, TID, unit and scaling id, value, min, max as 16 bit big endian), the unit and scaling id table (SAE J1979 appendix, as numbers: scale, offset, signed and unit), the MID ranges and the standard test ids 01 to 0C: python-OBD `obd/UnitsAndScaling.py`, `obd/commands.py` (MONITOR_* commands) and `TEST_IDS` in `obd/codes.py`. These are numbers and short names, written again in our words. Id 2E (a yes or no flag) is left out and shown raw.
- Mode 06 before CAN (TID, CID, value, limit, limit kind in the top bit of the CID): the description in totalcardiagnostics.com "Mode $06 explained in detail" says only that TID and CID come before the results and that units are not standard; the byte layout and the limit kind bit are from general knowledge of ISO 15031-5 and are not checked against a capture. The app and CLI show these values raw with a note.

Watch for: none of these layouts has been checked against a real car. The UAS scale values come from one secondary source; check two of them (for example 0A and 96) against a second tool before relying on a printed unit.

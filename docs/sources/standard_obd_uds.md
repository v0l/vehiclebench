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

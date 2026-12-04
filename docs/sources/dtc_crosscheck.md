# Wal33D generic DTC files against SAE J2012 (2002)

Checked on 26 Nov 2026.

## Second source

SAE J2012 "Diagnostic Trouble Code Definitions", 2002 edition, 62 page scan, https://archive.org/details/gov.law.sae.j2012.2002 (mirror of https://law.resource.org/pub/us/cfr/ibr/005/). The cover page says it is incorporated by reference in 40 CFR 86.1806-04(h)(1)(iii), which gives it a stated origin. It does not give us a licence to copy. SAE keeps the copyright, so I read it only to compare facts and copied no text into the repository. It is a scan with no text layer, so I read it with OCR (tesseract, 300 dpi, sparse mode) and rebuilt rows by position. The OCR is noisy (accents inside words, dropped characters), so a mismatch can be an OCR error, and I report it as such.

The 2002 edition is old. ISO and SAE have since added codes and reworded entries.

## What was compared

- Wal33D/dtc-database `p_codes.txt`, `b_codes.txt`, `c_codes.txt`, `u_codes.txt`: 9,415 distinct codes (the earlier note said 9,417 lines, two are repeats).
- J2012 2002: 1,547 codes read from the tables (P0, P2 and P3 families plus a few B, C and U).
- Codes in both: 1,545. Only in J2012: 2 (OCR reading errors on the code column). Only in Wal33D: 7,870.
- Sample: 200 codes drawn at random (seed 1472) from the 1,545 common codes.

Wal33D covers 3,704 P0xxx, 3,495 P2xxx, 156 P3xxx and 32 P1xxx codes in its generic file. The 2002 standard has about 1,500 P codes. So most of Wal33D's file is outside the 2002 edition. It may come from later editions, or it may come from a scraped table. No source for those 7,870 codes could be checked against the 2002 text.

## Result on the 200

Text normalised: lower case, punctuation removed. Similarity is word overlap (Jaccard).

| Class | Count | Share |
|---|---|---|
| Identical after normalising | 75 | 37.5% |
| Overlap 0.8 or more (same words, small wording or OCR differences) | 33 | 16.5% |
| Overlap 0.5 to 0.8 | 76 | 38% |
| Overlap under 0.5 | 16 | 8% |

Both ends together (0.8 or more): 108 of 200, 54%.

The main reason for the middle class is layout, not meaning. J2012 keeps the location (Bank 1 Sensor 3) in its own column. Wal33D appends it to the text. After dropping bank, sensor and the letter or digit suffixes (A, B, 1, 2) from both sides the share at 0.8 or more rises to 137 of 200, 68.5%, and under 0.5 falls to 13.

## Kinds of mismatch seen

1. Location merged into the text: `O2 Sensor Circuit Low Voltage Bank 1 Sensor 2` against `O2 Sensor Circuit Low Voltage` in J2012. Most common.
2. Wording changes from later editions: `Turbocharger/Supercharger Wastegate Actuator A` against `Turbo/Super Charger Wastegate Solenoid "A"`; `EGR A Control Circuit/Open` against `Exhaust Gas Recirculation Control Circuit`; `Injector Circuit/Open Cylinder 10` against `Cylinder 10 Injector A Circuit`.
3. Added letter suffixes: `Cylinder 2 Injector A Circuit High` against `Cylinder 2 Injector Circuit High`.
4. Spelling and spacing: `Check Sum` against `Checksum`.
5. Lost words in Wal33D: `Not Programmed or Incompatible - ECM/PCM` in J2012 against `VIN Not Programmed or Incompatible - ECM/PCM`. This one points the other way, J2012 as read by OCR is shorter, so it may be an OCR row cut.
6. Code number conflicts that need a person with the page open: P0034 (Wal33D: turbocharger bypass valve circuit low, J2012 row read as heater control circuit low), P0261 (cylinder 1 against cylinder 4), U0117 (J2012 row read as "Reserved by Document"). These may be OCR row misalignment. They are listed so a reviewer can look at pages, not as proven errors.
7. Codes reserved or unnamed in 2002 but named in Wal33D (U0117 above, P3469): later edition additions, or nothing.
8. OCR damage in J2012 (`Enginé Shutetf Solerioid`, `Injectoy`, `Het Lamp`): not Wal33D errors.

## Decision

The generic files do not move to `ship` as text.

- Match is 54 to 69 percent depending on how strict the comparison is. It is a measure of wording, not of correctness. No row differs in meaning with certainty, but no row can be shown to be right where it differs, because the second source is old, scanned, and also copyrighted by SAE.
- Wal33D still has no stated origin for its text, and 7,870 of its 9,415 generic codes are outside the one source we could check.
- Code numbers are facts and can ship. Descriptions must be our own short wording written from the code structure (system, circuit, bank, sensor) or taken from a source with a clear licence.

So: generic p, b, c, u files stay `study`. What we may ship is the list of code numbers that J2012 2002 confirms (1,545 codes) with our own descriptions, to be written under a new task. A test must decode the code bytes (top two bits P, C, B or U) independent of any description.

## Not done

- OCR output was not checked by eye except page 12, which is a clean grid table and matches the rows read from it (P0142 to P0196).
- No second open source with a stated licence for code text was found. Searched: mytrile (origin unstated), todrobbins (mixed sources, lists J2012 copy as a source), AndrOBD `codes.properties` (GPL-3.0, 2,483 P entries, Weblate translated, origin of the English text not stated), python-OBD `codes.py` (GPL-2.0, 1,770 entries, derived from pyobd, origin not stated), Fiskeretta (Fisker only, from a manual the author keeps out of the repo).

## Our own descriptions

Built for issue #1598 by `scripts/dtc/j2012_rows.py` and `scripts/dtc/build_generic.py`, with the scan and the Wal33D files in a work folder outside the repository (`/mnt/data/tmp/dtc1598`).

Code list. The scan is read twice: tesseract (300 dpi, sparse mode, as above) and the archive's own text layer `sae.j2012.2002_djvu.xml`, which carries word positions. A row is a code in the code column with the words on its line. A row counts when its code is in a rising run on its page (drops OCR misreads of the code), it is not marked reserved, and its words match the Wal33D words for that code at 0.5 or more (word overlap after the same normalising, location removed, close spellings counted). The second OCR pass finds rows the first one missed, so 1,989 codes are confirmed, not 1,545. 25 of them first came out with a bank, sensor, cylinder or quoted letter that the scan and Wal33D disagreed on. Each row was cut from the 300 dpi page image and read by eye:

- 23 are OCR errors and the page agrees with the Wal33D place: P0042, P0053, P0132, P0150, P0153 (the second row read as P0153 is P0159), P0211, P0261, P0284, P0293, P0393 (the page 28 row is P0993), P0681, P2117, P2214 (the row read as P2214 on its first line is P2211), P2234, P2239, P2254, P2627, P2630, P3481, P3482, P3484, P3486, P3487. OCR split "11" into "1 1" or read "1" as "4".
- P2209: the page gives Bank 1 and no sensor, so the table keeps the bank and drops the sensor.
- P2605: left out. The page shows intake air heater "A" circuit open, with a footnote pointing to P0540 to P0543, while Wal33D (later editions) gives heater B. The code means a different heater in different editions, so no one description is right.

That leaves 1,988 in `data/dtc/generic.vldb`, one vbdb row per code as `part|fault|bank|sensor|unit|cylinder|letter|number|module`, shipped with the binary. The vocabulary (`crates/obd/src/vocab.rs`) holds the phrases.

Descriptions. The Wal33D line is parsed for structure only: which component, which fault, which bank, sensor, unit, cylinder, letter or number. Each component and fault maps to a key with our own short phrase (`oxygen_sensor` is "oxygen sensor", `slow_response` is "answers too slowly", `control_open` is "drive circuit open"). The table stores the keys and places, and the app renders the sentence. No source sentence is stored. `crates/obd/tests/generic.rs` checks that no rendered sentence equals the Wal33D text for its code, before and after removing the location; it reads the Wal33D files from `/mnt/data/tmp/dtc1598` or `WAL33D_DIR` and skips when they are absent.

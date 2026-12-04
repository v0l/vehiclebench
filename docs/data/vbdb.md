# vbdb: vehiclebench data pack format

A vbdb file is one read only container of keyed byte values, used for per make data packs (fault code text, live data parameters and similar). The reader is the `vehiclebench-db` crate (`crates/db`). Version 1 is described here.

## Why

Compiling large decoded data sets into the binary would make it multi gigabyte and tie every data update to an app release. A vbdb pack is loaded at run time instead: the index stays in memory, and a value is decompressed from disk only when asked for. Measured on synthetic data, zstd gives about 14 percent of the raw size.

## Licence gate

The format and reader hold no vendor data and carry no licence question. Packs built from vendor payload data are different. Nothing built from payload data ships, is attached to a release, or is committed to the repository until the data register (goal g1, `docs/sources.md`) records what we may do with that source. Until then `scripts/db/export_db.py` output stays on the developer machine outside the repository. Tests use only synthetic packs and the small TOML data already in the repository.

## Layout

All integers are little endian.

```
header          32 bytes
section table   section_count * 20 bytes
index           entry_count * 28 bytes
section data    zstd frames, back to back
```

Header:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | magic, the bytes `VBDB` |
| 4 | 4 | version, currently 1 |
| 8 | 4 | entry_count |
| 12 | 4 | section_count |
| 16 | 8 | file_len, the exact length of the whole file |
| 24 | 4 | tables_crc, CRC32 of the section table and index bytes |
| 28 | 4 | reserved, zero |

Section table entry:

| Offset | Size | Field |
|---|---|---|
| 0 | 8 | offset of the compressed frame in the file |
| 8 | 4 | packed_len |
| 12 | 4 | raw_len after decompression |
| 16 | 4 | crc32 of the compressed bytes |

Sections are contiguous. The first starts right after the index and the last ends at file_len.

Index entry, sorted by key bytes, strictly ascending:

| Offset | Size | Field |
|---|---|---|
| 0 | 16 | key, UTF-8, zero padded, 1 to 16 bytes |
| 16 | 4 | section number |
| 20 | 4 | value offset inside the decompressed section |
| 24 | 4 | value length |

Keys are fault codes such as `P0300` or a manufacturer code, or any short identifier. Values are opaque bytes; the pack owner decides the encoding (UTF-8 text for code descriptions).

The writer fills a section with consecutive values in key order until it reaches a target size (64 KiB by default), so neighbouring codes share a compression window.

## Reader rules

The reader refuses a file, with a named error, when:

- the magic is wrong (`BadMagic`)
- the version is not the one it supports (`UnsupportedVersion`, carries found and supported)
- the file is shorter or longer than file_len, or the tables do not fit (`Truncated`, `Corrupt`)
- tables_crc does not match (`Checksum`)
- sections are not contiguous, run past the file, or an index entry points at a missing section or outside its section (`Corrupt`)
- keys are empty or not strictly ascending (`Corrupt`)

Counts are checked with overflow safe arithmetic before anything is allocated, so a hostile header cannot force a large allocation or a panic. When a value is read, only that section's declared bytes are read from the file, its CRC is checked, and it is decompressed to exactly raw_len. A damaged section fails only the lookups that land in it. The most recently used section is cached.

Lookup is a binary search over the in memory index, with no serde and no per entry allocation until the value is returned.

Measured by `one_million_codes_lookup_and_memory` (1,000,000 synthetic keys, short values): 28.6 MB file, 28.0 MB resident index (28 bytes per key), 12.5 KB extra heap after 1,004 lookups (one cached section).

## Delivery tiers

1. Small configuration stays TOML in the repository.
2. Runtime data directory `~/vehiclebench/db/` (the app internal directory on Android) accepts `.vbdb` files, one per make.
3. Make packs as GitHub release assets, fetched with `egui_bench::update`, which already carries url, size and digest for release assets. A fetched pack is opened with the same reader, so a bad download is refused like any corrupt file. Tier 3 only applies to packs the register allows us to distribute.

Tiers 2 and 3 are not built yet. This slice is the format and the reader.

## The generic table and the make packs

`data/dtc/generic.vldb` holds one row per generic SAE code (`P`, `C`, `B`, `U`, ranges 0xxx to 3xxx) as `part|fault|bank|sensor|unit|cylinder|letter|number|module`. It ships inside the binary (`include_bytes!`, 64 KB) and `obd` renders the sentence from its own vocabulary, so the wording stays ours and no TOML parser runs at all. A bigger `generic.vbdb` in the data directory may cover codes the shipped pack lacks; it is looked up after the shipped pack. Per make packs hold manufacturer codes and only those generic rows where the make wording is meant to differ. A lookup asks the make pack first, then the shipped `data/dtc/generic.vldb`, then the `generic.vldb` in the data directory, then the system, range and group summary.

Because every make pack is a separate archive, zstd cannot share anything between them. The shared rows must not be stored per make at all. The export script (`scripts/db/export_dtcs.py`) drops a make's generic row when its text is the fleet majority wording for that code, so only real overrides stay in the make pack. On the decoded fleet this removes 45,513 of 81,037 generic rows (13,068 codes keep a real override) and shrinks the packed fleet by 3.8 percent on top of the generic table itself; with the 64,194 byte shipped `generic.vldb` instead of the vendor majority table, the whole fleet is 10.9 percent smaller than per make packs alone.

The shipped `data/dtc/generic.vldb` is our own wording (1,988 codes) and carries no licence question. The vendor text in the make packs and in the optional larger `generic.vldb` is payload derived, so it waits for the data register.

## Loading packs

The app and the CLI load the packs at startup from the data directory:

- `~/vehiclebench/db/` on Linux and macOS, `%APPDATA%\vehiclebench\db\` on Windows, and the same relative folder under `VEHICLEBENCH_DIR` when that variable is set.
- `generic.vldb` becomes the fallback table for codes the shipped pack lacks. Every other `.vbdb` file is a make pack, named after its make (`DG_HYUNDAI_...` gives `HYUNDAI`).
- Nothing is active until a make is picked: `--make HYUNDAI` on the CLI, `VEHICLEBENCH_MAKE=HYUNDAI` for the app, or `set_active_make` from code. A picked make wins over everything.
- A file the reader refuses is skipped, so a bad download costs nothing.

The make is not picked automatically yet. The VIN is read on connect and `crates/app/src/wmi.rs` can map a WMI to a maker name, but the sample WMI table in the repository has 20 rows and the vendor pack names (`BENZ`, `HYUNDAI`) are not NHTSA's wording, so a proper VIN to make mapping is its own data import.

`crates/db/tests/registry.rs` covers the lookup order, the make pick and activation, and `crates/obd/tests/make_pack.rs` covers the wiring through `dtc_meaning`. The app kittest `codes_show_the_make_pack_text_for_a_maker_code` shows a maker code with its pack text.

## Producing a pack outside the repository

```
scripts/db/export_db.py rows.jsonl make.vbdb
```

Input is JSON lines of `{"key": "P0300", "value": "text"}`. The script needs the `zstandard` Python module and writes the same layout as the Rust writer. The Rust `PackWriter` exists for tests and tooling; the app only reads.

`scripts/db/export_dtcs.py --out DIR` walks the decoded fleet under `/mnt/data/tmp/xtool-a30m/db/decoded`, writes one JSONL per make and a `generic.jsonl`, and prints what it dropped. Pack each JSONL with `export_db.py` afterwards. Both scripts write outside the repository.

## Limits of version 1

Keys are at most 16 bytes, a value and a section are at most 4 GiB minus one, and a pack holds at most 2^32 minus one entries. Changing any layout field bumps the version, and a reader refuses versions it does not know.

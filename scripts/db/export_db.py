#!/usr/bin/env python3
import argparse
import json
import struct
import sys
import zlib

import zstandard

MAGIC = b"VBDB"
VERSION = 1
KEY_WIDTH = 16
HEADER_LEN = 32
SECTION_ENTRY_LEN = 20


def build(entries, section_target=64 * 1024, level=19):
    entries = sorted(entries, key=lambda e: e[0])
    for (a, _), (b, _) in zip(entries, entries[1:]):
        if a == b:
            raise SystemExit(f"duplicate key {a!r}")
    comp = zstandard.ZstdCompressor(level=level)
    sections = []
    raw = bytearray()
    pending = 0
    index = bytearray()
    for key, value in entries:
        kb = key.encode()
        if not kb or len(kb) > KEY_WIDTH:
            raise SystemExit(f"bad key {key!r}")
        if pending and len(raw) + len(value) > section_target:
            sections.append((comp.compress(bytes(raw)), len(raw)))
            raw.clear()
            pending = 0
        pending += 1
        index += kb.ljust(KEY_WIDTH, b"\0")
        index += struct.pack("<III", len(sections), len(raw), len(value))
        raw += value
    if pending:
        sections.append((comp.compress(bytes(raw)), len(raw)))

    data_start = HEADER_LEN + len(sections) * SECTION_ENTRY_LEN + len(index)
    table = bytearray()
    at = data_start
    for packed, raw_len in sections:
        table += struct.pack("<QIII", at, len(packed), raw_len, zlib.crc32(packed))
        at += len(packed)
    tables_crc = zlib.crc32(bytes(index), zlib.crc32(bytes(table)))
    header = MAGIC + struct.pack(
        "<IIIQII", VERSION, len(entries), len(sections), at, tables_crc, 0
    )
    return header + bytes(table) + bytes(index) + b"".join(p for p, _ in sections)


def main():
    ap = argparse.ArgumentParser(
        description="Pack JSON lines of {\"key\": ..., \"value\": ...} into a vbdb file. "
        "Output must stay outside the repository until the data register allows it."
    )
    ap.add_argument("input", help="JSON lines file, or - for stdin")
    ap.add_argument("output", help="vbdb file to write")
    ap.add_argument("--section-target", type=int, default=64 * 1024)
    ap.add_argument("--level", type=int, default=19)
    args = ap.parse_args()
    src = sys.stdin if args.input == "-" else open(args.input, encoding="utf-8")
    entries = []
    for line in src:
        line = line.strip()
        if line:
            row = json.loads(line)
            entries.append((row["key"], row["value"].encode()))
    with open(args.output, "wb") as out:
        out.write(build(entries, args.section_target, args.level))


if __name__ == "__main__":
    main()

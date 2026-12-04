#!/usr/bin/env python3
"""Scan the extracted XTOOL Anyscan vehicle packages and write the vehiclebench
catalogue, recorded outside the repository with the rest of the vendor output.

Reads the tree left by the download and extraction (default
/mnt/data/tmp/xtool-a30m/db/extracted, override with the first argument) and records,
for every Vehicles/<region>/<make> tree and every version of it:

- the display name from en.cfg;
- the package zip the tree came from and its version string;
- whether the tree carries its own data (an .MDB) or is a link.txt alias of another tree;
- the count of the AUTOOL container files in each layer (XTOOL_00 modules, XTOOL_01,
  XTOOL_02, XTOOL_0001..0003, XTOOL0000 and numbered XTOOLnnnn.BIN at the version root);
- the size of the .MDB.

The .MDB, .tab and .bin payloads are the obfuscated AUTOOL containers and are not parsed
here; the catalogue records only the tree shape. Run from the repository root:

    python3 scripts/db/scan_packages.py /mnt/data/tmp/xtool-a30m/db/extracted
"""

import json
import os
import sys

DEFAULT = "/mnt/data/tmp/xtool-a30m/db/extracted"
OUT = "/mnt/data/tmp/xtool-a30m/db/packages.toml"


def read_name(rdir, mk):
    cfg = os.path.join(rdir, mk, "en.cfg")
    if os.path.exists(cfg):
        with open(cfg, "r", encoding="utf-8", errors="replace") as f:
            return " ".join(f.read().split())
    return ""


def count_layer(vdir, name):
    p = os.path.join(vdir, name)
    return len(os.listdir(p)) if os.path.isdir(p) else 0


def numbered_bins(vdir):
    n = 0
    for f in os.listdir(vdir):
        u = f.upper()
        if u.startswith("XTOOL") and u.endswith(".BIN") and len(u) == 13:
            n += 1
    return n


def mdb_size(vdir):
    for f in os.listdir(vdir):
        if f.upper().endswith(".MDB"):
            return os.path.getsize(os.path.join(vdir, f))
    return 0


def tree_kind(vdir):
    """Classify a version tree: data with an .MDB, service with zoo or link.json
    (a special function menu), alias when it only points at another tree."""
    names = os.listdir(vdir)
    if any(f.upper().endswith(".MDB") for f in names):
        return "data"
    if any(f.lower().startswith("zoo") or f == "link.json" for f in names):
        return "service"
    return "alias"


def link_of(vdir, mdir):
    for base in (vdir, mdir):
        lt = os.path.join(base, "link.txt")
        if os.path.exists(lt):
            with open(lt, "r", encoding="utf-8") as f:
                return f.read().strip()
    return None


def main():
    base = sys.argv[1] if len(sys.argv) > 1 else DEFAULT
    trees = []
    for pkg in sorted(os.listdir(base)):
        if not pkg.startswith("DG_"):
            continue
        vroot = os.path.join(base, pkg, "Vehicles")
        if not os.path.isdir(vroot):
            continue
        for region in sorted(os.listdir(vroot)):
            rdir = os.path.join(vroot, region)
            if not os.path.isdir(rdir):
                continue
            for mk in sorted(os.listdir(rdir)):
                mdir = os.path.join(rdir, mk)
                if not os.path.isdir(mdir):
                    continue
                versions = []
                for ver in sorted(os.listdir(mdir)):
                    vdir = os.path.join(mdir, ver)
                    if not os.path.isdir(vdir):
                        continue
                    link = link_of(vdir, mdir)
                    kind = tree_kind(vdir)
                    versions.append(
                        {
                            "ver": ver,
                            "kind": kind,
                            "link": link,
                            "mdb": mdb_size(vdir) if kind == "data" else 0,
                            "modules_x00": count_layer(vdir, "XTOOL_00"),
                            "x01": count_layer(vdir, "XTOOL_01"),
                            "x02": count_layer(vdir, "XTOOL_02"),
                            "x0001": count_layer(vdir, "XTOOL_0001"),
                            "x0002": count_layer(vdir, "XTOOL_0002"),
                            "x0003": count_layer(vdir, "XTOOL_0003"),
                            "x0000": count_layer(vdir, "XTOOL0000"),
                            "xbin": numbered_bins(vdir),
                        }
                    )
                trees.append(
                    {
                        "region": region,
                        "make": mk.removeprefix("DG_"),
                        "name": read_name(rdir, mk),
                        "pkg": pkg,
                        "versions": versions,
                    }
                )
    trees.sort(key=lambda t: (t["region"], t["make"]))
    with open(OUT, "w", encoding="utf-8") as f:
        f.write("# XTOOL Anyscan vehicle package catalogue, scanned from the A30M")
        f.write(" update list for the user's own device. It stays outside the repo.\n")
        f.write("# Source: the package zips under /mnt/data/tmp/xtool-a30m/db/files,")
        f.write(" regenerated with scripts/db/scan_packages.py.\n")
        f.write("# XTOOL's copyrighted data: this file holds the tree shape and counts only.\n")
        f.write("version = 1\n\n")
        json_toml = json.dumps(trees, indent=1)
        f.write("[[tree]]\n")
        first = True
        for t in trees:
            if not first:
                f.write("\n[[tree]]\n")
            first = False
            f.write(f'region = "{t["region"]}"\n')
            f.write(f'make = "{t["make"]}"\n')
            if t["name"]:
                f.write(f'name = "{t["name"]}"\n')
            f.write(f'pkg = "{t["pkg"]}"\n')
            for v in t["versions"]:
                f.write("\n[[tree.version]]\n")
                f.write(f'ver = "{v["ver"]}"\n')
                f.write(f'kind = "{v["kind"]}"\n')
                if v["link"]:
                    f.write(f'link = "{v["link"]}"\n')
                f.write(f'mdb_bytes = {v["mdb"]}\n')
                f.write(f'modules_x00 = {v["modules_x00"]}\n')
                f.write(f'x01 = {v["x01"]}\n')
                f.write(f'x02 = {v["x02"]}\n')
                f.write(f'x0001 = {v["x0001"]}\n')
                f.write(f'x0002 = {v["x0002"]}\n')
                f.write(f'x0003 = {v["x0003"]}\n')
                f.write(f'x0000 = {v["x0000"]}\n')
                f.write(f'xbin = {v["xbin"]}\n')
    own = sum(1 for t in trees for v in t["versions"] if v["kind"] == "data")
    print(f"{len(trees)} make trees, {sum(len(t['versions']) for t in trees)} versions, {own} with own data -> {OUT}")


if __name__ == "__main__":
    main()

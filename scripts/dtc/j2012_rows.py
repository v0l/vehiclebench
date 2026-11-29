import csv
import difflib
import glob
import html
import json
import re
import sys

CODE = re.compile(r"[PBCU][0-9][0-9A-F]{3}")
LOCATION = re.compile(r"\b(bank|sensor|cylinder)\s*\d+\b|\b[a-h]\b|\b\d+\b")


def words(path):
    out = []
    with open(path) as f:
        for r in csv.reader(f, delimiter="\t", quoting=csv.QUOTE_NONE):
            if len(r) < 12 or r[0] == "level" or not r[11].strip():
                continue
            out.append((int(r[6]), int(r[7]), int(r[8]), int(r[9]), r[11]))
    return out


def djvu_words(path):
    pages = []
    for chunk in open(path, encoding="utf-8", errors="replace").read().split("<OBJECT ")[1:]:
        ws = []
        for coords, text in re.findall(r'<WORD coords="([\d,]+)"[^>]*>([^<]*)</WORD>', chunk):
            c = [int(v) for v in coords.split(",")]
            ws.append((c[0], c[3], c[2] - c[0], c[1] - c[3], html.unescape(text)))
        pages.append(ws)
    return pages


def page_rows(page, ws):
    found = []
    for x, y, wd, h, t in ws:
        code = t.strip(" .,:;'\"-—–_~*")
        if not CODE.fullmatch(code) or not 150 < x < 450:
            continue
        mid = y + h / 2
        rest = sorted(
            (w for w in ws if abs(w[1] + w[3] / 2 - mid) < 18 and w[0] > x + wd),
            key=lambda w: w[0],
        )
        found.append({"page": page, "y": y, "code": code, "text": " ".join(w[4] for w in rest)})
    return found


def rows(folder):
    found = []
    for path in sorted(glob.glob(f"{folder}/pg/*.tsv")):
        page = int(re.search(r"(\d+)\.png", path).group(1))
        found += page_rows(page, words(path))
    for xml in glob.glob(f"{folder}/*_djvu.xml"):
        for i, ws in enumerate(djvu_words(xml)):
            found += page_rows(1000 + i + 1, ws)
    return found


def wal33d(folder):
    codes = {}
    for letter in "pbcu":
        with open(f"{folder}/{letter}_codes.txt", encoding="utf-8", errors="replace") as f:
            for line in f:
                m = re.match(r"([PBCU][0-9A-F]{4})\s*-\s*(.*)", line.strip())
                if m:
                    codes.setdefault(m.group(1), m.group(2))
    return codes


SAME = [
    (r"\bho2s\b|\b[o0]2 sensor", "oxygen sensor"),
    (r"\begr\b", "exhaust gas recirculation"),
    (r"\bevap\b", "evaporative emission"),
    (r"turbocharger ?/ ?supercharger", "turbo super charger"),
    (r"knock ?/ ?combustion vibration", "knock"),
    (r"\bcheck sum\b", "checksum"),
]


def normal(text):
    text = text.lower()
    for pattern, repl in SAME:
        text = re.sub(pattern, repl, text)
    text = re.sub(r"[^a-z0-9 ]", " ", text)
    return " ".join(text.split())


def bag(text):
    return {w for w in LOCATION.sub(" ", normal(text)).split() if len(w) > 1}


def close(word, others):
    return word in others or any(
        difflib.SequenceMatcher(None, word, o).ratio() >= 0.75 for o in others
    )


def overlap(ocr, clean):
    a, b = bag(ocr), bag(clean)
    if not a | b:
        return 0.0
    hit = sum(1 for w in b if close(w, a))
    return hit / max(len(a), len(b))


def longest_rising(idx, found):
    best = []
    for i in idx:
        run = max(
            (b for b in best if found[b[-1]]["code"] < found[i]["code"]),
            key=len,
            default=[],
        )
        best.append(run + [i])
    return max(best, key=len, default=[])


def in_order(found):
    ok = set()
    for page in {r["page"] for r in found}:
        idx = [i for i, r in enumerate(found) if r["page"] == page]
        ok.update(longest_rising(idx, found))
    return ok


def confirmed(work, threshold=0.5):
    scanned = rows(work)
    scanned.sort(key=lambda r: (r["page"], r["y"]))
    known = wal33d(work)
    ordered = in_order(scanned)
    found = {}
    for i, r in enumerate(scanned):
        if r["code"] not in known or i not in ordered:
            continue
        if re.search(r"reserved", r["text"], re.I):
            continue
        score = overlap(r["text"], known[r["code"]])
        if score >= threshold:
            found[r["code"]] = max(score, found.get(r["code"], 0.0))
    return found, known, scanned


if __name__ == "__main__":
    work = sys.argv[1]
    threshold = float(sys.argv[2]) if len(sys.argv) > 2 else 0.5
    found, known, scanned = confirmed(work, threshold)
    print(
        f"rows {len(scanned)}, codes read {len({r['code'] for r in scanned})}, confirmed {len(found)}",
        file=sys.stderr,
    )
    json.dump(sorted(found), sys.stdout)

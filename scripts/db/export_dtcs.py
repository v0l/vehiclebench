#!/usr/bin/env python3
"""Export decoded vendor DTC rows to vbdb JSONL files, one per make.

Input: the decoded AUTOOL containers under /mnt/data/tmp/xtool-a30m/db/decoded.
Output: one JSONL per make under /mnt/data/tmp/xtool-a30m/db/vbdb, plus
generic.jsonl with the vendor text for every generic-range code seen. Rows whose
normalized text equals the fleet majority wording for their code are dropped
from the make packs, because the lookup falls back to generic.vbdb.

Output stays outside the repository until the data register allows the source.
"""
import argparse
import collections
import json
import os
import re

BASE = '/mnt/data/tmp/xtool-a30m/db/decoded'


def fields(b):
    if len(b) < 2:
        return []
    nf = int.from_bytes(b[0:2], 'big')
    i = 2
    out = []
    for _ in range(nf):
        if i + 2 > len(b):
            break
        ln = int.from_bytes(b[i:i + 2], 'big')
        i += 2
        out.append(b[i:i + ln])
        i += ln
    return out


def is_en(t):
    return not re.search(r'[\u4e00-\u9fff]', t)


def is_code(t):
    return bool(re.match(r'^[PBCU][0-9A-F]{4}(-[A-Z0-9]{1,4})?$', t)) or \
        bool(re.match(r'^[A-Z0-9][A-Z0-9-]{3,15}$', t))


def is_id_text(t):
    if re.match(r'^[0-9A-F]{2,8}(,[0-9A-F]+)*$', t):
        return True
    if re.match(r'^[0-9, ]+$', t):
        return True
    if re.match(r'^[0-9A-Fa-f]{6,}$', t):
        return True
    return False


def is_generic(code):
    return len(code) == 5 and code[0] in 'PBCU' and code[1] in '0123'


def norm(t):
    return re.sub(r'[^a-z0-9]', '', t.lower())


def rows_from(sub):
    recs = sub.get('records') or []
    pls = sub.get('payloads') or []
    out = {}
    for i in range(min(len(recs), len(pls))):
        p = pls[i]
        if isinstance(p, str):
            p = bytes.fromhex(p)
        fs = fields(p)
        if len(fs) < 2:
            continue
        code = fs[0].rstrip(b'\x00').decode('gbk', 'replace').strip()
        text = fs[1].rstrip(b'\x00').decode('gbk', 'replace').strip()
        if is_code(code) and text and not is_id_text(text) and is_en(text):
            out[code] = text
    return out


def pack_key(f):
    parts = f[:-5].split('__')
    if len(parts) < 5 or parts[1] != 'Vehicles':
        return None
    return (parts[3], parts[2], parts[4])


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--out', default='/mnt/data/tmp/xtool-a30m/db/vbdb')
    args = ap.parse_args()

    per_pack = collections.defaultdict(dict)
    for f in sorted(os.listdir(BASE)):
        if not f.endswith('.json'):
            continue
        key = pack_key(f)
        if key is None:
            continue
        try:
            d = json.load(open(os.path.join(BASE, f)))
        except Exception:
            continue
        sf = d.get('subfiles')
        if sf:
            for s in sf:
                if 'DTC' not in s['name'].upper() and s['name'] not in (
                        'EN_DS.BIN', 'EN_XLS10.BIN'):
                    continue
                per_pack[key].update(rows_from(s))
        else:
            m = {}
            for p in d.get('payloads') or []:
                if isinstance(p, str):
                    p = bytes.fromhex(p)
                fs = fields(p)
                if len(fs) >= 2:
                    code = fs[0].rstrip(b'\x00').decode('gbk', 'replace').strip()
                    text = fs[1].rstrip(b'\x00').decode('gbk', 'replace').strip()
                    if is_code(code) and text and not is_id_text(text) and is_en(text):
                        m[code] = text
            per_pack[key].update(m)

    majority = {}
    counts = collections.defaultdict(collections.Counter)
    for rows in per_pack.values():
        for code, text in rows.items():
            if is_generic(code):
                counts[code][norm(text)] += 1
    for code, c in counts.items():
        majority[code] = c.most_common(1)[0][0]

    os.makedirs(args.out, exist_ok=True)
    rows_total = 0
    gen_rows = 0
    dropped = 0
    codes_total = set()
    for (make, region, ver), rows in sorted(per_pack.items()):
        if not rows:
            continue
        name = f'{make}_{ver.replace(".", "_")}_{region}.jsonl'
        with open(os.path.join(args.out, name), 'w', encoding='utf-8') as fh:
            for code in sorted(rows):
                text = rows[code]
                if is_generic(code) and majority.get(code) == norm(text):
                    gen_rows += 1
                    dropped += 1
                    continue
                fh.write(json.dumps({'key': code, 'value': text},
                                    ensure_ascii=False) + '\n')
                rows_total += 1
                codes_total.add(code)
        print(f'{name}: {len(rows) - sum(1 for c in rows if is_generic(c) and majority.get(c) == norm(rows[c]))} kept of {len(rows)}')

    with open(os.path.join(args.out, 'generic.jsonl'), 'w', encoding='utf-8') as fh:
        for code in sorted(majority):
            want = majority[code]
            texts = collections.Counter()
            for rows in per_pack.values():
                if code in rows and norm(rows[code]) == want:
                    texts[rows[code]] += 1
            text = texts.most_common(1)[0][0]
            fh.write(json.dumps({'key': code, 'value': text},
                                ensure_ascii=False) + '\n')

    print('make rows kept:', rows_total, 'dropped into generic:', dropped,
          'generic rows:', len(majority))


if __name__ == '__main__':
    main()

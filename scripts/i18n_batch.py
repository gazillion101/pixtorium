#!/usr/bin/env python3
"""Translating a .po file in batches (LC-8, LC-10).

  i18n_batch.py status TAG
      how many of the messages have a translation
  i18n_batch.py todo TAG [--max N] [--skip N] [--out FILE]
      the next N untranslated messages as JSON (stdout, or FILE)
  i18n_batch.py apply TAG FILE
      writes the translations in FILE into locales/TAG.po

A `todo` entry is {"ctx", "msgid", "plural", "refs"}. An `apply` file is a
JSON list of {"ctx", "msgid", "msgstr"} (one string) or {"ctx", "msgid",
"msgstrs": [...]} (one per plural form). Every entry is checked: the
{placeholders} must be the English ones (a plural form may leave out
{n}), a message that is not in the file or a plural count that does not
fit is refused, and nothing is written when any entry is refused.
"""

import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import i18n_extract as x  # noqa: E402


def load(tag):
    path = os.path.join(x.LOCALES, f"{tag}.po")
    with open(path, encoding="utf-8") as fh:
        return path, parse(fh.read())


def parse(text):
    entries = x.parse_po(text)
    header = next((e for e in entries if e["id"] == "" and e["ctx"] is None and not e["obsolete"]), None)
    return header, [e for e in entries if e is not header and e["id"] is not None]


def live(entries):
    return [e for e in entries if not e["obsolete"]]


def translated(e):
    return any(e["strs"].values())


def refs_by_key():
    return {(c, i): r for (c, i, _), r in x.collect().items()}


def write(tag, header, entries):
    """The file as merged_po writes it, with these entries' strings."""
    found = x.collect()
    n = x.nplurals(header["strs"].get(0, "")) if header else x.nplurals(x.LANGS[tag][1])
    head = x.po_header(tag) if not header else (
        "".join(c + "\n" for c in header["comments"]) + "msgid \"\"\n" + x.po_field("msgstr", header["strs"].get(0, ""))
    )
    old = {}
    for e in entries:
        old.setdefault((e["ctx"], e["id"]), e)
    out = [head]
    used = set()
    for key, refs in found.items():
        ctx, mid, _ = key
        e = old.get((ctx, mid))
        used.add((ctx, mid))
        out.append("\n" + x.entry_text(key, refs, e["strs"] if e else {}, n, e["flags"] if e else [], e["comments"] if e else []))
    for k, e in old.items():
        if k not in used and any(e["strs"].values()):
            out.append("\n" + x.entry_text((e["ctx"], e["id"], e["plural"]), [], e["strs"], n, e["flags"], e["comments"], obsolete=True))
    return "".join(out)


def cmd_status(tag):
    _, (header, entries) = load(tag)[0], load(tag)[1]
    es = live(entries)
    done = sum(1 for e in es if translated(e))
    print(f"{tag}: {done} of {len(es)} messages translated")


def cmd_todo(tag, count, skip, out):
    _, (header, entries) = load(tag)[0], load(tag)[1]
    refs = refs_by_key()
    todo = [e for e in live(entries) if not translated(e)][skip:skip + count]
    items = []
    for e in todo:
        r = refs.get((e["ctx"], e["id"]), [])
        item = {"ctx": e["ctx"], "msgid": e["id"], "plural": e["plural"], "refs": [str(a) for a in r[:2]]}
        items.append(item)
    text = json.dumps(items, ensure_ascii=False, indent=1)
    if out:
        with open(out, "w", encoding="utf-8") as fh:
            fh.write(text)
        print(f"{len(items)} messages in {out}")
    else:
        print(text)


def cmd_apply(tag, file):
    path, (header, entries) = load(tag)[0], load(tag)[1]
    with open(file, encoding="utf-8") as fh:
        items = json.load(fh)
    n = x.nplurals(header["strs"].get(0, "")) if header else x.nplurals(x.LANGS[tag][1])
    by_key = {(e["ctx"], e["id"]): e for e in entries if not e["obsolete"]}
    bad = []
    new = {}
    for it in items:
        key = (it.get("ctx"), it["msgid"])
        e = by_key.get(key)
        if e is None:
            bad.append(f"not in {tag}.po: {it['msgid']!r}")
            continue
        strs = it.get("msgstrs")
        if strs is None:
            strs = [it["msgstr"]]
        if e["plural"] is None and len(strs) != 1:
            bad.append(f"{it['msgid']!r}: not a plural message, give msgstr")
            continue
        if e["plural"] is not None and len(strs) != n:
            bad.append(f"{it['msgid']!r}: {n} plural forms needed, got {len(strs)}")
            continue
        want = x.placeholders(e["id"])
        for s in strs:
            if not s.strip():
                bad.append(f"{it['msgid']!r}: an empty translation")
                break
            got = x.placeholders(s)
            if e["plural"] is not None:
                ok = set(got) <= set(want) | set(x.placeholders(e["plural"])) and set(want) - {"n"} <= set(got)
            else:
                ok = got == want
            if not ok:
                bad.append(f"{it['msgid']!r}: placeholders {got}, the English {want}")
                break
        else:
            new[key] = {i: s for i, s in enumerate(strs)}
    if bad:
        print("nothing written; refused:")
        for b in bad[:40]:
            print(" -", b)
        if len(bad) > 40:
            print(f" … and {len(bad) - 40} more")
        sys.exit(1)
    for key, strs in new.items():
        by_key[key]["strs"] = strs
    with open(path, "w", encoding="utf-8") as fh:
        fh.write(write(tag, header, entries))
    print(f"{len(new)} translations written to {tag}.po")


def main(argv):
    if len(argv) >= 3 and argv[1] == "status":
        return cmd_status(argv[2])
    if len(argv) >= 3 and argv[1] == "todo":
        count, skip, out = 100, 0, None
        a = argv[3:]
        while a:
            if a[0] == "--max":
                count = int(a[1])
            elif a[0] == "--skip":
                skip = int(a[1])
            elif a[0] == "--out":
                out = a[1]
            a = a[2:]
        return cmd_todo(argv[2], count, skip, out)
    if len(argv) == 4 and argv[1] == "apply":
        return cmd_apply(argv[2], argv[3])
    print(__doc__)
    sys.exit(2)


if __name__ == "__main__":
    main(sys.argv)

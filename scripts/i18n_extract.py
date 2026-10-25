#!/usr/bin/env python3
"""The interface's translatable strings (docs/requirements/localization.md, LC-8).

Collects every string literal passed to tr(), tr_ctx(), tr_args(), tr_n(), tl(), tl_args(),
en_args(), en_n() and n_() in src/, and the operation catalog's text
(scripts/i18n_catalog.py), into locales/pixtorium.pot, with where each is used, and
merges the messages into each locales/<tag>.po: new ones are added
untranslated, translations already made are kept, and messages the code no
longer uses are kept at the end as obsolete (#~) entries, which nothing
reads.

    scripts/i18n_extract.py           write the .pot and merge the .po files
    scripts/i18n_extract.py --check   say what is out of date; exit 1 if anything is
"""

import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "src")
LOCALES = os.path.join(ROOT, "locales")
POT = os.path.join(LOCALES, "pixtorium.pot")

# tag: (English name, Plural-Forms), the standard gettext rules.
LANGS = {
    "es": ("Spanish", "nplurals=2; plural=(n != 1);"),
    "ru": (
        "Russian",
        "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);",
    ),
    "fr": ("French", "nplurals=2; plural=(n > 1);"),
    "de": ("German", "nplurals=2; plural=(n != 1);"),
    "it": ("Italian", "nplurals=2; plural=(n != 1);"),
    "ar": (
        "Arabic",
        "nplurals=6; plural=(n==0 ? 0 : n==1 ? 1 : n==2 ? 2 : n%100>=3 && n%100<=10 ? 3 : n%100>=11 ? 4 : 5);",
    ),
    "zh-Hans": ("Simplified Chinese", "nplurals=1; plural=0;"),
    "ja": ("Japanese", "nplurals=1; plural=0;"),
}

# The module that defines the calls; its examples are not messages.
SKIP = {os.path.join(SRC, "i18n.rs")}


# ---------------------------------------------------------------- Rust side


RAW = re.compile(r'r(#*)"')
CHAR = re.compile(r"'(\\.[^']*|[^\\'])'")


def strip_comments(text):
    """The source with its comments blanked (newlines kept, so line numbers
    stay), string literals untouched."""
    out = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif text.startswith("/*", i):
            j = text.find("*/", i + 2)
            j = n if j < 0 else j + 2
            out.append(re.sub(r"[^\n]", " ", text[i:j]))
            i = j
        elif c == "r" and RAW.match(text, i) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            m = RAW.match(text, i)
            close = '"' + m.group(1)
            j = text.find(close, i + len(m.group(0)))
            j = n if j < 0 else j + len(close)
            out.append(text[i:j])
            i = j
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            out.append(text[i : j + 1])
            i = j + 1
        elif c == "'":
            # A char literal ('"', '\'', 'x'); otherwise a lifetime.
            m = CHAR.match(text, i)
            if m:
                out.append(m.group(0))
                i += len(m.group(0))
            else:
                out.append(c)
                i += 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


LIT = r'(?:"(?:[^"\\]|\\.)*"|r#*".*?"#*)'
CALLS = [
    ("tr", re.compile(r"\btr\s*\(\s*(" + LIT + r")\s*,?\s*\)", re.S)),
    ("tr", re.compile(r"\bn_\s*\(\s*(" + LIT + r")\s*,?\s*\)", re.S)),
    ("tr", re.compile(r"\b(?:tr_args|en_args|default_name)\s*\(\s*(" + LIT + r")\s*,", re.S)),
    ("tr", re.compile(r"\btl(?:_args)?\s*\(\s*\w+\s*,\s*(" + LIT + r")\s*[,)]", re.S)),
    ("ctx", re.compile(r"\b(?:tr_ctx|nc_)\s*\(\s*(" + LIT + r")\s*,\s*(" + LIT + r")\s*,?\s*\)", re.S)),
    ("path", re.compile(r"(?<![.\w])(?:i18n::)?(?:p_|path)\s*\(\s*(" + LIT + r")\s*,?\s*\)", re.S)),
    ("plural", re.compile(r"\b(?:tr_n|en_n)\s*\(\s*(" + LIT + r")\s*,\s*(" + LIT + r")\s*,", re.S)),
    ("plural", re.compile(r"\btl_n\s*\(\s*\w+\s*,\s*(" + LIT + r")\s*,\s*(" + LIT + r")\s*,", re.S)),
]


def rust_string(lit):
    """The text of a Rust string literal."""
    m = re.match(r'r(#*)"(.*)"\1$', lit, re.S)
    if m:
        return m.group(2)
    body = lit[1:-1]
    out = []
    i = 0
    while i < len(body):
        c = body[i]
        if c != "\\":
            out.append(c)
            i += 1
            continue
        e = body[i + 1]
        if e == "\n":
            # A line continuation: the newline and the next line's indent go.
            i += 2
            while i < len(body) and body[i] in " \t\r\n":
                i += 1
            continue
        if e == "u":
            j = body.index("}", i)
            out.append(chr(int(body[i + 3 : j], 16)))
            i = j + 1
            continue
        if e == "x":
            out.append(chr(int(body[i + 2 : i + 4], 16)))
            i += 4
            continue
        out.append({"n": "\n", "t": "\t", "r": "\r", "0": "\0"}.get(e, e))
        i += 2
    return "".join(out)


def rust_files():
    for d, _, files in sorted(os.walk(SRC)):
        for f in sorted(files):
            p = os.path.join(d, f)
            if f.endswith(".rs") and p not in SKIP:
                yield p


def collect():
    """The messages, in order of first use: {(ctx, id, plural): [refs]}."""
    found = {}
    for path in rust_files():
        with open(path, encoding="utf-8") as fh:
            text = strip_comments(fh.read())
        rel = os.path.relpath(path, ROOT)
        hits = []
        for kind, rx in CALLS:
            for m in rx.finditer(text):
                line = text.count("\n", 0, m.start()) + 1
                if kind == "path":
                    for part in rust_string(m.group(1)).split(" › "):
                        hits.append((m.start(), (None, part, None), f"{rel}:{line}"))
                    continue
                if kind == "tr":
                    key = (None, rust_string(m.group(1)), None)
                elif kind == "ctx":
                    key = (rust_string(m.group(1)), rust_string(m.group(2)), None)
                else:
                    key = (None, rust_string(m.group(1)), rust_string(m.group(2)))
                hits.append((m.start(), key, f"{rel}:{line}"))
        for _, key, ref in sorted(hits):
            found.setdefault(key, []).append(ref)
    # The catalog's text, which the interface translates where it shows it.
    import i18n_catalog

    for ctx, msgid, ref in i18n_catalog.messages(strip_comments):
        found.setdefault((ctx, msgid, None), []).append(ref)
    return found


# ------------------------------------------------------------------ PO side


def po_unquote(s):
    s = s.strip()
    if s.startswith('"') and s.endswith('"'):
        s = s[1:-1]
    out, i = [], 0
    while i < len(s):
        c = s[i]
        if c == "\\" and i + 1 < len(s):
            e = s[i + 1]
            out.append({"n": "\n", "t": "\t", "r": "\r"}.get(e, e))
            i += 2
        else:
            out.append(c)
            i += 1
    return "".join(out)


def po_quote(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"').replace("\t", "\\t").replace("\r", "\\r").replace("\n", "\\n") + '"'


def po_field(keyword, s):
    """A keyword and its string; a text with line breaks is split after each."""
    parts = s.split("\n")
    if len(parts) > 2 or (len(parts) == 2 and parts[1]):
        lines = [p + "\n" for p in parts[:-1]] + ([parts[-1]] if parts[-1] else [])
        return f'{keyword} ""\n' + "\n".join(po_quote(p) for p in lines) + "\n"
    return f"{keyword} {po_quote(s)}\n"


def parse_po(text):
    """The entries of a PO file: dicts with ctx, id, plural, strs, flags,
    comments (translators'), obsolete."""
    entries = []
    cur = None
    field = None

    def new(obsolete):
        e = {"ctx": None, "id": None, "plural": None, "strs": {}, "flags": [], "comments": [], "obsolete": obsolete}
        entries.append(e)
        return e

    pending_flags, pending_comments = [], []
    for raw in text.splitlines():
        line = raw.strip()
        obsolete = False
        if line.startswith("#~"):
            obsolete = True
            line = line[2:].strip()
        if not line:
            continue
        if line.startswith("#,"):
            pending_flags += [f.strip() for f in line[2:].split(",") if f.strip()]
            continue
        if line.startswith("# ") or line == "#":
            pending_comments.append(line)
            continue
        if line.startswith("#"):
            continue
        if line.startswith('"'):
            s = po_unquote(line)
            if field == "ctx":
                cur["ctx"] += s
            elif field == "id":
                cur["id"] += s
            elif field == "plural":
                cur["plural"] += s
            elif isinstance(field, int):
                cur["strs"][field] += s
            continue
        kw, _, rest = line.partition(" ")
        value = po_unquote(rest)
        if kw == "msgctxt" or (kw == "msgid" and field != "ctx"):
            cur = new(obsolete)
            cur["flags"], cur["comments"] = pending_flags, pending_comments
            pending_flags, pending_comments = [], []
        if kw == "msgctxt":
            cur["ctx"], field = value, "ctx"
        elif kw == "msgid":
            cur["id"], field = value, "id"
        elif kw == "msgid_plural":
            cur["plural"], field = value, "plural"
        elif kw == "msgstr":
            cur["strs"][0], field = value, 0
        elif kw.startswith("msgstr["):
            i = int(kw[7:-1])
            cur["strs"][i], field = value, i
    return entries


def nplurals(header):
    m = re.search(r"nplurals\s*=\s*(\d+)", header)
    return int(m.group(1)) if m else 2


def placeholders(s):
    return sorted(re.findall(r"(?<!\{)\{([^{}]*)\}", s.replace("{{", "").replace("}}", "")))


# ------------------------------------------------------------------ writing


POT_HEADER = (
    "# Pixtorium's interface text, for translators.\n"
    "# scripts/i18n_extract.py writes this file from the code; do not edit it.\n"
    'msgid ""\n'
    'msgstr ""\n'
    '"Project-Id-Version: Pixtorium\\n"\n'
    '"MIME-Version: 1.0\\n"\n'
    '"Content-Type: text/plain; charset=UTF-8\\n"\n'
    '"Content-Transfer-Encoding: 8bit\\n"\n'
)


def po_header(tag):
    name, plural = LANGS[tag]
    return (
        f"# Pixtorium's interface in {name}.\n"
        "# scripts/i18n_extract.py adds new messages; translations go in msgstr.\n"
        'msgid ""\n'
        'msgstr ""\n'
        '"Project-Id-Version: Pixtorium\\n"\n'
        f'"Language: {tag}\\n"\n'
        '"MIME-Version: 1.0\\n"\n'
        '"Content-Type: text/plain; charset=UTF-8\\n"\n'
        '"Content-Transfer-Encoding: 8bit\\n"\n'
        f'"Plural-Forms: {plural}\\n"\n'
    )


def refs_comment(refs):
    lines, line = [], "#:"
    for r in refs:
        if len(line) + 1 + len(r) > 78 and line != "#:":
            lines.append(line)
            line = "#:"
        line += " " + r
    lines.append(line)
    return "\n".join(lines) + "\n"


def entry_text(key, refs, strs, n, flags=(), comments=(), obsolete=False):
    ctx, mid, plural = key
    s = "".join(c + "\n" for c in comments)
    if refs:
        s += refs_comment(refs)
    if flags:
        s += "#, " + ", ".join(flags) + "\n"
    body = ""
    if ctx is not None:
        body += po_field("msgctxt", ctx)
    body += po_field("msgid", mid)
    if plural is not None:
        body += po_field("msgid_plural", plural)
        for i in range(n):
            body += po_field(f"msgstr[{i}]", strs.get(i, ""))
    else:
        body += po_field("msgstr", strs.get(0, ""))
    if obsolete:
        body = "".join("#~ " + l + "\n" for l in body.splitlines())
    return s + body


def pot_text(found):
    out = [POT_HEADER]
    for key, refs in found.items():
        out.append("\n" + entry_text(key, refs, {}, 2))
    return "".join(out)


def merged_po(tag, existing_text, found):
    entries = parse_po(existing_text) if existing_text else []
    header = next((e for e in entries if e["id"] == "" and e["ctx"] is None and not e["obsolete"]), None)
    if header:
        lines = ["msgid \"\"\n", po_field("msgstr", header["strs"].get(0, ""))]
        head = "".join(c + "\n" for c in header["comments"]) + "".join(lines)
        n = nplurals(header["strs"].get(0, ""))
    else:
        head = po_header(tag)
        n = nplurals(LANGS[tag][1])
    old = {}
    for e in entries:
        if e is header or e["id"] is None:
            continue
        old.setdefault((e["ctx"], e["id"]), e)
    out = [head]
    used = set()
    for key, refs in found.items():
        ctx, mid, _ = key
        e = old.get((ctx, mid))
        strs = e["strs"] if e else {}
        flags = e["flags"] if e else []
        comments = e["comments"] if e else []
        used.add((ctx, mid))
        out.append("\n" + entry_text(key, refs, strs, n, flags, comments))
    for k, e in old.items():
        if k in used:
            continue
        # Kept for reference while the wording is translated anew.
        if any(e["strs"].values()):
            out.append("\n" + entry_text((e["ctx"], e["id"], e["plural"]), [], e["strs"], n, e["flags"], e["comments"], obsolete=True))
    return "".join(out)


# ------------------------------------------------------------------ checks


def problems(found=None):
    """What is out of date or wrong, as sentences."""
    found = collect() if found is None else found
    code = {(c, i) for (c, i, _) in found}
    plural_of = {(c, i): p for (c, i, p) in found}
    out = []
    try:
        with open(POT, encoding="utf-8") as fh:
            pot = {(e["ctx"], e["id"]) for e in parse_po(fh.read()) if e["id"] and not e["obsolete"]}
    except FileNotFoundError:
        pot = set()
    for k in sorted(code - pot, key=str):
        out.append(f"pixtorium.pot lacks {k[1]!r}: run scripts/i18n_extract.py")
    for tag in LANGS:
        path = os.path.join(LOCALES, f"{tag}.po")
        try:
            with open(path, encoding="utf-8") as fh:
                entries = parse_po(fh.read())
        except FileNotFoundError:
            out.append(f"{tag}.po is missing: run scripts/i18n_extract.py")
            continue
        live = [e for e in entries if e["id"] and not e["obsolete"]]
        have = {(e["ctx"], e["id"]) for e in live}
        for e in live:
            k = (e["ctx"], e["id"])
            if k not in code:
                out.append(f"{tag}.po has {e['id']!r}, which the code no longer uses: run scripts/i18n_extract.py")
                continue
            want = placeholders(e["id"])
            plural = plural_of.get(k) or e["plural"]
            for i, s in sorted(e["strs"].items()):
                if not s:
                    continue
                got = placeholders(s)
                if plural is not None:
                    # A plural form may leave out the count ("one file").
                    allowed = set(want) | set(placeholders(plural))
                    ok = set(got) <= allowed and set(want) - {"n"} <= set(got)
                else:
                    ok = got == want
                if not ok:
                    out.append(f"{tag}.po: the translation of {e['id']!r} has placeholders {got}, the English {want}")
        for k in sorted(code - have, key=str):
            out.append(f"{tag}.po lacks {k[1]!r}: run scripts/i18n_extract.py")
    return out


def main():
    found = collect()
    if "--check" in sys.argv[1:]:
        p = problems(found)
        for line in p:
            print(line)
        return 1 if p else 0
    os.makedirs(LOCALES, exist_ok=True)
    with open(POT, "w", encoding="utf-8") as fh:
        fh.write(pot_text(found))
    for tag in LANGS:
        path = os.path.join(LOCALES, f"{tag}.po")
        try:
            with open(path, encoding="utf-8") as fh:
                existing = fh.read()
        except FileNotFoundError:
            existing = ""
        with open(path, "w", encoding="utf-8") as fh:
            fh.write(merged_po(tag, existing, found))
    print(f"{len(found)} messages; locales/pixtorium.pot and {len(LANGS)} .po files written")
    return 0


if __name__ == "__main__":
    sys.exit(main())

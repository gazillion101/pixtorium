"""The operation catalog's text as the interface shows it (LC-1, LC-2).

The catalog (src/engine/catalog.rs, fx.rs, develop.rs) states each
operation's title, description, parameter names and help, and choices in
English for agents, which stay as they are. The interface shows them
through src/ui/catalog_ui.rs, translating at that point; this module reads
the same literals so scripts/i18n_extract.py can list what is shown. A
Rust test (catalog_ui: every_catalog_text_is_extracted) checks that what
the interface asks for is what is listed here.

Contexts (the PO files' msgctxt): "operation" for a title, "parameter" for
a parameter's label, "parameter help" for its explanation, "choice" for a
choice's label. A description has none: it is long enough to be unique.
"""

import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FILES = ["src/engine/catalog.rs", "src/engine/fx.rs", "src/engine/develop.rs"]
PEOPLE = "src/ui/catalog_ui.rs"

STR = r'"(?:[^"\\]|\\.)*"'


def label(name):
    """catalog_ui::label."""
    if name == "van_gogh":
        return "Van Gogh"
    if name == "cezanne":
        return "Cézanne"
    spelled = {
        "ceramc": "Ceramic", "leaves1": "Leaves 1", "leaves3": "Leaves 3",
        "trees1": "Trees 1", "trees3": "Trees 3", "y2k_flash": "Y2K flash",
        "cga": "CGA", "game_boy": "Game Boy", "floyd_steinberg": "Floyd-Steinberg", "rgb_8": "8 colors", "3d": "3D", "hand_drawn": "Hand-drawn",
    }
    if name in spelled:
        return spelled[name]
    if name in ("rgb", "hsv", "cmy", "cmyk"):
        return name.upper()
    s = name.replace("_", " ")
    if s and s[0].isascii():
        s = s[0].upper() + s[1:]
    return s


def for_people(desc):
    """catalog_ui::for_people for an operation with no text of its own."""
    out = ""
    start = True
    for c in desc:
        if start and c.isalpha():
            out += c.upper()
            start = False
        else:
            if c.isspace():
                start = start or (
                    out.endswith((".", "!", "?"))
                    and not any(out.endswith(a) for a in ("e.g.", "E.g.", "i.e.", "I.e."))
                )
            else:
                start = False
            out += c
    return out


def split_args(text, i):
    """The top-level arguments of the call whose '(' or '{' is at text[i],
    as (start, end) spans, and the index after its closing bracket."""
    depth = 0
    spans = []
    start = i + 1
    j = i
    n = len(text)
    while j < n:
        c = text[j]
        if c == '"':
            j += 1
            while text[j] != '"':
                j += 2 if text[j] == "\\" else 1
        elif c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
            if depth == 0:
                if text[start:j].strip():
                    spans.append((start, j))
                return spans, j + 1
        elif c == "," and depth == 1:
            spans.append((start, j))
            start = j + 1
        j += 1
    return spans, n


def literal(text):
    """The Rust string literal that is all of `text` (a line continuation
    joins lines), else None."""
    t = text.strip()
    if re.fullmatch(STR, t, re.S):
        from i18n_extract import rust_string

        return rust_string(t)
    return None


def strings_in(text):
    from i18n_extract import rust_string

    return [rust_string(m.group(0)) for m in re.finditer(STR, text, re.S)]


def consts(text):
    """Named string constants and string lists: {name: str | [str]}."""
    out = {}
    for m in re.finditer(r"\bconst\s+([A-Z_0-9]+)\s*:\s*&(?:'static\s+)?str\s*=\s*(" + STR + r")\s*;", text, re.S):
        out[m.group(1)] = literal(m.group(2))
    for m in re.finditer(r"\bconst\s+([A-Z_0-9]+)\s*:\s*&\[&str\]\s*=\s*&\[(.*?)\];", text, re.S):
        out[m.group(1)] = strings_in(m.group(2))
    return out


def resolve(arg, known):
    """A string argument: a literal or a constant's value."""
    s = literal(arg)
    if s is not None:
        return s
    v = known.get(arg.strip())
    return v if isinstance(v, str) else None


def options_of(arg, known):
    a = arg.strip().split("::")[-1]
    if a in known and isinstance(known[a], list):
        return known[a]
    if a.startswith("&["):
        return strings_in(a)
    return []


def people_names(text):
    """The operations with a text of their own in catalog_ui::people_text."""
    m = re.search(r"fn people_text\(.*?\n\}\n", text, re.S)
    return set(re.findall(r'^\s*"([a-z_0-9]+)"\s*=>', m.group(0), re.M)) if m else set()


def messages(strip_comments):
    """[(ctx, msgid, ref)] of the catalog's text."""
    out = []
    people = set()
    with open(os.path.join(ROOT, PEOPLE), encoding="utf-8") as fh:
        people = people_names(strip_comments(fh.read()))
    sources = []
    for rel in FILES:
        with open(os.path.join(ROOT, rel), encoding="utf-8") as fh:
            sources.append((rel, strip_comments(fh.read())))
    known = {}
    for _, t in sources:
        known.update(consts(t))
    # The look operation's choices are the built-in looks' names.
    with open(os.path.join(ROOT, "src/engine/looks.rs"), encoding="utf-8") as fh:
        known.update(consts(strip_comments(fh.read())))

    def add(rel, text, pos, ctx, msgid):
        if msgid:
            out.append((ctx, msgid, f"{rel}:{text.count(chr(10), 0, pos) + 1}"))

    for rel, text in sources:
        # Parameters: int("name", min, max, default, "help"), choice(...),
        # image(name, help), points(name, arity, max, help) ...
        for m in re.finditer(r"(?<![\w.])(int|float|color|choice|boolean|image|points)\(", text):
            if text[: m.start()].rstrip().endswith("fn"):
                continue
            spans, _ = split_args(text, m.end() - 1)
            args = [text[a:b] for a, b in spans]
            if len(args) < 2:
                continue
            name = literal(args[0])
            if name is None:
                continue
            add(rel, text, m.start(), "parameter", label(name))
            add(rel, text, m.start(), "parameter help", resolve(args[-1], known))
            if m.group(1) == "choice":
                for o in options_of(args[1], known):
                    add(rel, text, m.start(), "choice", label(o))
        # Parameters written out: Param { name: "x", kind: ..., help: "..." }.
        for m in re.finditer(r"\bParam\s*\{", text):
            spans, _ = split_args(text, m.end() - 1)
            fields = {}
            for a, b in spans:
                k, _, v = text[a:b].partition(":")
                fields[k.strip()] = v
            if "name" not in fields or "help" not in fields:
                continue
            name = literal(fields["name"])
            if name is None:
                continue
            add(rel, text, m.start(), "parameter", label(name))
            add(rel, text, m.start(), "parameter help", resolve(fields["help"], known))
            kind = fields.get("kind", "")
            if "Choice" in kind:
                om = re.search(r"options\s*:\s*", kind)
                if om:
                    rest = kind[om.end():]
                    if rest.startswith("&["):
                        _, end = split_args(rest, 1)
                        value = rest[:end]
                    else:
                        value = re.match(r"[\w:]+", rest).group(0)
                    for o in options_of(value, known):
                        add(rel, text, m.start(), "choice", label(o))
        # Operations: op(name, title, [group,] description, params) and
        # Operation { name, title, group, description, .. }.
        for m in re.finditer(r"(?<![\w.])op\(", text):
            if text[: m.start()].rstrip().endswith("fn"):
                continue
            spans, _ = split_args(text, m.end() - 1)
            args = [text[a:b] for a, b in spans]
            if len(args) < 4:
                continue
            name, title = literal(args[0]), literal(args[1])
            desc = literal(args[-2])
            if name is None or title is None:
                continue
            add(rel, text, m.start(), "operation", title)
            if name not in people:
                add(rel, text, m.start(), None, for_people(desc or ""))
        for m in re.finditer(r"\bOperation\s*\{", text):
            spans, _ = split_args(text, m.end() - 1)
            fields = {}
            for a, b in spans:
                k, _, v = text[a:b].partition(":")
                fields[k.strip()] = v
            name, title = literal(fields.get("name", "")), literal(fields.get("title", ""))
            if name is None or title is None:
                continue
            add(rel, text, m.start(), "operation", title)
            desc = literal(fields.get("description", "")) or ""
            if name not in people:
                add(rel, text, m.start(), None, for_people(desc))
    return out

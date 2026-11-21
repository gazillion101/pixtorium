#!/usr/bin/env python3
"""Regenerates the cut-down interface fonts in assets/fonts/ (LC-12, LC-13).

    python3 scripts/make_fonts.py [--cache DIR]

Downloads the upstream Noto fonts (SIL Open Font License 1.1) into DIR
(default: a temporary directory; the originals are never kept in the
repository), checks each against the SHA-256 recorded here, and cuts each
down to the characters the interface needs with fontTools (`pip install
fonttools`):

  noto-sc.otf   Simplified Chinese: GB2312 level 1 (3,755 hanzi) and its
                symbols, kana and Latin, fullwidth forms, general punctuation,
                and every character of locales/zh-Hans.po.
  noto-jp.otf   Japanese: JIS X 0208 level 1 kanji (2,965) and its symbols
                and kana, fullwidth forms, punctuation, and every character
                of locales/ja.po.
  noto-ar.ttf   Arabic: the Arabic block, Presentation Forms A and B (what
                src/arabic.rs emits), Arabic-Indic digits, punctuation.
  symbols-math.ttf, symbols2.ttf
                The symbols models write in their answers (LC-18), always
                loaded after the others: arrows, mathematical operators,
                primes, letterlike and technical symbols (Noto Sans Math);
                geometric shapes, miscellaneous symbols, dingbats (Noto Sans
                Symbols 2). symbols-math.ttf also draws the non-breaking
                hyphen as a hyphen and gives the variation selectors
                (U+FE00 to U+FE0F) an empty glyph that takes no room.
  noto-he.ttf   Hebrew: the Hebrew block and its presentation forms, for
                text layers (#645).
  names-sc.otf, names-ar.ttf
                The few glyphs of the names View › Language lists these
                languages by (简体中文, 日本語, العربية), always loaded, so the
                list reads before any language's own font is.

All three also carry ASCII. Layout tables are dropped, since the text is
joined and put in order before it is drawn (src/arabic.rs). The toolkit
shapes what it draws and takes any Arabic letter, the Presentation Forms
too, for text to join and turn round again, so each Arabic font also has
every form at a private-use code point (plane 15, the same glyph), which
the toolkit draws as it is: see `private_forms`, the mirror of `private` in
src/arabic.rs. The licenses are in assets/fonts/OFL-*.txt and NOTICE.
"""
import argparse, hashlib, pathlib, re, sys, tempfile, urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "fonts"

CJK = "https://raw.githubusercontent.com/notofonts/noto-cjk/Sans2.004"
NOTO = "https://raw.githubusercontent.com/notofonts/noto-fonts/ffebf8c1ee449e544955a7e813c54f9b73848eac"
AR_LIC = "https://raw.githubusercontent.com/notofonts/arabic/NotoSansArabic-v2.013/OFL.txt"

# output: (source url, locale tag whose characters are added)
SOURCES = {
    "noto-sc.otf": (f"{CJK}/Sans/SubsetOTF/SC/NotoSansSC-Regular.otf", "zh-Hans"),
    "noto-jp.otf": (f"{CJK}/Sans/SubsetOTF/JP/NotoSansJP-Regular.otf", "ja"),
    "noto-ar.ttf": (f"{NOTO}/unhinted/ttf/NotoSansArabic/NotoSansArabic-Regular.ttf", "ar"),
    "names-sc.otf": (f"{CJK}/Sans/SubsetOTF/SC/NotoSansSC-Regular.otf", None),
    "names-ar.ttf": (f"{NOTO}/unhinted/ttf/NotoSansArabic/NotoSansArabic-Regular.ttf", None),
    "symbols-math.ttf": (f"{NOTO}/unhinted/ttf/NotoSansMath/NotoSansMath-Regular.ttf", None),
    "symbols2.ttf": (f"{NOTO}/unhinted/ttf/NotoSansSymbols2/NotoSansSymbols2-Regular.ttf", None),
    "noto-he.ttf": (f"{NOTO}/unhinted/ttf/NotoSansHebrew/NotoSansHebrew-Regular.ttf", None),
}
LICENSES = {
    "OFL-NotoSansCJK.txt": f"{CJK}/LICENSE",
    "OFL-NotoSansArabic.txt": AR_LIC,
    "OFL-NotoSansSymbols.txt": f"{NOTO}/LICENSE",
    "OFL-NotoSansHebrew.txt": f"{NOTO}/LICENSE",
}
# The upstream files, pinned (`--print-hashes` shows the current ones).
SHA256 = {
    "NotoSansSC-Regular.otf": "faa6c9df652116dde789d351359f3d7e5d2285a2b2a1f04a2d7244df706d5ea9",
    "NotoSansJP-Regular.otf": "dff723ba59d57d136764a04b9b2d03205544f7cd785a711442d6d2d085ac5073",
    "NotoSansArabic-Regular.ttf": "95952171cbc85c19cbb7b22684c595b521e780134d45ea508c34ba872681731d",
    "NotoSansHebrew-Regular.ttf": "1db5088791a4a50a579bcb0c71b30876b83b89ca33cee32ec866e4c28c5ac60d",
    "NotoSansMath-Regular.ttf": "ff5e5e7638e05bf7bc159d8801a28a40eddf76c155bec4fee53150babd795e1a",
    "NotoSansSymbols2-Regular.ttf": "882d142b9a1ef3fd7fa4225dbe95c10fab6664206eb4964c8ff705a4f6d02988",
}


def fetch(url, cache):
    p = cache / url.rsplit("/", 1)[1]
    if not p.exists():
        print("downloading", url)
        urllib.request.urlretrieve(url, p)
    return p


def decode_range(codec, lo_hi_rows):
    """Characters of a double-byte set: rows (first bytes) lo..hi, cells A1..FE."""
    out = set()
    for row in lo_hi_rows:
        for cell in range(0xA1, 0xFF):
            try:
                out.add(bytes([row, cell]).decode(codec))
            except UnicodeDecodeError:
                pass
    return out


# Symbols the toolkit's own fonts draw (the check mark of "✔ Apply"); the
# subsets need not carry them.
BASE_FONT_SYMBOLS = "\u2714"


def po_chars(tag):
    """The characters of a language file's translations (its msgstr text)."""
    f = ROOT / "locales" / f"{tag}.po"
    out = set()
    if not f.exists():
        return out
    in_str = False
    for line in f.read_text(encoding="utf-8").splitlines():
        if line.startswith("msgstr"):
            in_str = True
        elif line.startswith("msg") or line.startswith("#") or not line.strip():
            in_str = False
        if in_str:
            out |= set(line.split('"', 1)[1] if '"' in line else "")
    return out - set(BASE_FONT_SYMBOLS)


COMMON = (
    set(map(chr, range(0x20, 0x7F)))
    | set(map(chr, range(0x2000, 0x2070)))  # general punctuation
    | set(map(chr, range(0x3000, 0x3040)))  # CJK symbols and punctuation
    | set(map(chr, range(0xFF00, 0xFFF0)))  # fullwidth forms
    | set("·×÷±°©®™€§«»‹›…—–‘’“”•")
)


NAMES_SC = "简体中文日本語"
NAMES_AR = "العربية"


def arabic_forms_of(letters):
    """The Presentation Forms-B characters that are forms of `letters`."""
    import unicodedata

    out = set(letters)
    for cp in range(0xFE70, 0xFEFD):
        d = unicodedata.decomposition(chr(cp)).split()
        if d and d[0].startswith("<") and any(chr(int(x, 16)) in letters for x in d[1:]):
            out.add(chr(cp))
    return out


def private_cp(cp):
    """Where the font also draws the form `cp` (the same as src/arabic.rs)."""
    if 0xFB50 <= cp <= 0xFDFF:
        return 0xF0000 + cp - 0xFB50
    if 0xFE70 <= cp <= 0xFEFF:
        return 0xF0300 + cp - 0xFE70
    return None


def private_forms(font):
    """Adds each Presentation Form's glyph at its private-use code point (a
    format 12 table, for code points past the first plane)."""
    from fontTools.ttLib.tables._c_m_a_p import CmapSubtable

    cmap = dict(font.getBestCmap())
    for cp, glyph in list(cmap.items()):
        p = private_cp(cp)
        if p is not None:
            cmap[p] = glyph
    table = CmapSubtable.newSubtable(12)
    table.platformID, table.platEncID, table.language = 3, 10, 0
    table.cmap = cmap
    font["cmap"].tables.append(table)


def chars(*ranges):
    return {chr(c) for lo, hi in ranges for c in range(lo, hi + 1)}


# LC-18: what each symbols font carries.
SYMBOLS_MATH = chars((0x2032, 0x2037), (0x2100, 0x214F), (0x2190, 0x21FF), (0x2200, 0x22FF),
                     (0x2300, 0x23FF), (0x27C0, 0x27EF), (0x27F0, 0x27FF), (0x2900, 0x297F),
                     (0x2980, 0x29FF), (0x2A00, 0x2AFF))
SYMBOLS2 = chars((0x2460, 0x24FF), (0x2500, 0x257F), (0x2580, 0x259F), (0x25A0, 0x25FF),
                 (0x2600, 0x26FF), (0x2700, 0x27BF), (0x2B00, 0x2BFF))
VARIATION_SELECTORS = range(0xFE00, 0xFE10)


def invisible_selectors(font):
    """Maps the non-breaking hyphen to the hyphen and the variation
    selectors to an empty glyph of no width (a model writes U+FE0F after
    an emoji; the toolkit would draw a box for it)."""
    from fontTools.ttLib.tables._g_l_y_f import Glyph

    order = font.getGlyphOrder()
    name = "selector.empty"
    if name not in order:
        font.setGlyphOrder(order + [name])
        font["glyf"][name] = Glyph()
        font["hmtx"][name] = (0, 0)
        font["maxp"].numGlyphs = len(font.getGlyphOrder())
    for table in font["cmap"].tables:
        if table.isUnicode():
            hyphen = table.cmap.get(0x2D) or table.cmap.get(0x2010)
            if hyphen:
                table.cmap[0x2011] = hyphen
            for cp in VARIATION_SELECTORS:
                table.cmap[cp] = name


def wanted(name):
    if name == "symbols-math.ttf":
        return set("-") | SYMBOLS_MATH
    if name == "symbols2.ttf":
        return SYMBOLS2
    if name == "names-sc.otf":
        return set(NAMES_SC)
    if name == "noto-he.ttf":
        # Hebrew: the letters, points and punctuation, and the
        # presentation forms (text layers, #645).
        return COMMON | set(map(chr, range(0x0590, 0x0600))) | set(map(chr, range(0xFB1D, 0xFB50)))
    if name == "names-ar.ttf":
        return arabic_forms_of(set(NAMES_AR))
    if name == "noto-sc.otf":
        # GB2312: rows A1-A9 symbols/kana/Latin/Greek/Cyrillic/pinyin, B0-D7 level 1.
        s = decode_range("gb2312", range(0xA1, 0xAA)) | decode_range("gb2312", range(0xB0, 0xD8))
        return COMMON | s | po_chars("zh-Hans")
    if name == "noto-jp.otf":
        # JIS X 0208 in EUC-JP: rows A1-A8 symbols/kana/Greek/Cyrillic, B0-CF level 1.
        s = decode_range("euc_jp", range(0xA1, 0xA9)) | decode_range("euc_jp", range(0xB0, 0xD0))
        return COMMON | s | po_chars("ja")
    # Arabic
    s = set(map(chr, range(0x0600, 0x0700)))
    s |= set(map(chr, range(0xFB50, 0xFE00))) | set(map(chr, range(0xFE70, 0xFF00)))
    s |= set(map(chr, range(0x0750, 0x0780)))
    return COMMON | s | po_chars("ar")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cache", type=pathlib.Path)
    ap.add_argument("--print-hashes", action="store_true")
    a = ap.parse_args()
    cache = a.cache or pathlib.Path(tempfile.mkdtemp(prefix="pixtorium-fonts-"))
    cache.mkdir(parents=True, exist_ok=True)
    from fontTools import subset
    from fontTools.ttLib import TTFont

    OUT.mkdir(parents=True, exist_ok=True)
    for lic, url in LICENSES.items():
        (OUT / lic).write_bytes(fetch(url, cache).read_bytes())
    for out, (url, _tag) in SOURCES.items():
        src = fetch(url, cache)
        h = hashlib.sha256(src.read_bytes()).hexdigest()
        want = SHA256[src.name]
        if a.print_hashes:
            print(src.name, h)
        elif want and h != want:
            sys.exit(f"{src.name}: sha256 {h} differs from the pinned {want}")
        chars = wanted(out)
        opts = subset.Options()
        opts.layout_features = []
        opts.hinting = False
        opts.desubroutinize = True
        opts.notdef_outline = True
        opts.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14]
        opts.drop_tables += ["GPOS", "GSUB", "GDEF", "STAT", "DSIG", "vhea", "vmtx", "VORG"]
        font = subset.load_font(str(src), opts)
        s = subset.Subsetter(opts)
        s.populate(text="".join(sorted(chars)))
        s.subset(font)
        if out.endswith("-ar.ttf"):
            private_forms(font)
        if out == "symbols-math.ttf":
            invisible_selectors(font)
        subset.save_font(font, str(OUT / out), opts)
        n = len(TTFont(OUT / out).getBestCmap())
        print(f"{out}: {(OUT / out).stat().st_size} bytes, {n} characters")


if __name__ == "__main__":
    main()

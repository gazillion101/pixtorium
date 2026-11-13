"""Tests of the cut-down interface fonts (LC-12, LC-13):
python3 -m unittest scripts/test_fonts.py (the gate runs it; needs fonttools)."""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
try:
    from fontTools.ttLib import TTFont
    import make_fonts as m
except ImportError:  # pragma: no cover
    TTFont = None


@unittest.skipIf(TTFont is None, "fonttools is not installed")
class TheFontsHaveWhatTheyAreCutFor(unittest.TestCase):
    def cmap(self, name):
        return set(map(chr, TTFont(m.OUT / name).getBestCmap()))

    def test_chinese_has_gb2312_level_one_and_its_translations(self):
        have = self.cmap("noto-sc.otf")
        level1 = m.decode_range("gb2312", range(0xB0, 0xD8))
        self.assertGreater(len(level1), 3700)
        self.assertEqual(sorted(level1 - have), [])
        self.assertEqual(sorted(m.po_chars("zh-Hans") - have - set("\n\r\t")), [])

    def test_japanese_has_jis_level_one_kanji_kana_and_its_translations(self):
        have = self.cmap("noto-jp.otf")
        level1 = m.decode_range("euc_jp", range(0xB0, 0xD0))
        self.assertGreater(len(level1), 2900)
        self.assertEqual(sorted(level1 - have), [])
        kana = set(map(chr, range(0x3041, 0x3094))) | set(map(chr, range(0x30A1, 0x30F7)))
        self.assertEqual(sorted(kana - have), [])
        self.assertEqual(sorted(m.po_chars("ja") - have - set("\n\r\t")), [])

    def test_a_character_outside_the_sets_is_not_there(self):
        self.assertNotIn("\U00020000", self.cmap("noto-sc.otf"))

    def test_arabic_has_the_presentation_forms_and_the_letters(self):
        have = self.cmap("noto-ar.ttf")
        for cp in list(range(0x621, 0x64B)) + list(range(0xFE80, 0xFEFD)):
            self.assertIn(chr(cp), have, hex(cp))

    def test_arabic_has_each_form_at_its_private_use_code_point(self):
        for name in ("noto-ar.ttf", "names-ar.ttf"):
            cmap = TTFont(m.OUT / name).getBestCmap()
            forms = [cp for cp in cmap if m.private_cp(cp) is not None]
            self.assertGreater(len(forms), 20 if name == "names-ar.ttf" else 150)
            for cp in forms:
                self.assertEqual(cmap.get(m.private_cp(cp)), cmap[cp], hex(cp))
        # The same code points src/arabic.rs puts out.
        self.assertEqual(m.private_cp(0xFE8F), 0xF031F)
        self.assertEqual(m.private_cp(0xFEFC), 0xF038C)
        self.assertIsNone(m.private_cp(0x628))

    def test_the_symbols_models_write_are_in_the_symbols_fonts(self):
        # LC-18: arrows, primes, the non-breaking hyphen, the selectors.
        math = self.cmap("symbols-math.ttf")
        for c in "→⇒⟶↔′″≈≤\u2011\ufe0f\ufe0e":
            self.assertIn(c, math, hex(ord(c)))
        glyphs = TTFont(m.OUT / "symbols-math.ttf").getBestCmap()
        self.assertEqual(glyphs[0x2011], glyphs[0x2D])
        shapes = self.cmap("symbols2.ttf")
        for c in "✓✗●▸□◆":
            self.assertIn(c, shapes, hex(ord(c)))

    def test_the_licenses_are_shipped(self):
        for f in ("OFL-NotoSansCJK.txt", "OFL-NotoSansArabic.txt", "OFL-NotoSansSymbols.txt"):
            self.assertIn("SIL OPEN FONT LICENSE", (m.OUT / f).read_text().upper())


if __name__ == "__main__":
    unittest.main()


class TheLicenseTextsTravelWithTheProgram(unittest.TestCase):
    """D-14: every package carries the texts of the font and icon licenses."""

    NAMES = ["Hack.txt", "UbuntuFontLicence-1.0.txt", "NotoEmoji-OFL.txt",
             "emoji-icon-font-MIT.txt", "Phosphor-Icons-MIT.txt",
             "OFL-NotoSansArabic.txt", "OFL-NotoSansCJK.txt", "OFL-NotoSansSymbols.txt"]

    def test_docs_into_puts_them_in_a_licenses_folder(self):
        import tempfile
        import package
        with tempfile.TemporaryDirectory() as d:
            package.docs_into(d)
            for name in ["README.md", "LICENSE", "NOTICE"]:
                self.assertTrue(os.path.isfile(os.path.join(d, name)), name)
            for name in self.NAMES:
                path = os.path.join(d, "licenses", name)
                self.assertTrue(os.path.getsize(path) > 500, name)

    def test_the_site_build_publishes_them(self):
        root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        script = open(os.path.join(root, "scripts", "build-site.sh")).read()
        self.assertIn('assets/licenses/*.txt assets/fonts/OFL-*.txt "$out/licenses/"', script)

    def test_notice_says_where_they_are(self):
        root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        notice = open(os.path.join(root, "NOTICE")).read()
        self.assertIn("licenses/ folder of every release package", notice)
        self.assertNotIn("the license texts are beside them", notice)

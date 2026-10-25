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

    def test_the_licenses_are_shipped(self):
        for f in ("OFL-NotoSansCJK.txt", "OFL-NotoSansArabic.txt"):
            self.assertIn("SIL OPEN FONT LICENSE", (m.OUT / f).read_text().upper())


if __name__ == "__main__":
    unittest.main()

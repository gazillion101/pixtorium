"""Tests of the translations' files and their script (LC-8):
python3 -m unittest scripts/test_i18n.py (the gate runs it)."""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import i18n_extract as x  # noqa: E402


class TheFilesMatchTheCode(unittest.TestCase):
    def test_no_po_file_is_out_of_date_or_has_wrong_placeholders(self):
        """A .po message the code no longer uses, a placeholder that
        differs from the English, or a message missing from the files."""
        self.assertEqual(x.problems(), [])

    def test_every_language_has_its_file_with_its_plural_rule(self):
        for tag, (_, plural) in x.LANGS.items():
            with open(os.path.join(x.LOCALES, f"{tag}.po"), encoding="utf-8") as fh:
                head = x.parse_po(fh.read())[0]
            self.assertEqual(head["id"], "", tag)
            self.assertIn(f"Plural-Forms: {plural}", head["strs"][0], tag)


class TheChecksCatchMistakes(unittest.TestCase):
    """problems() run against files written to a scratch folder."""

    def setUp(self):
        import tempfile

        self.dir = tempfile.TemporaryDirectory()
        self.saved = (x.LOCALES, x.POT)
        x.LOCALES = self.dir.name
        x.POT = os.path.join(self.dir.name, "pixtorium.pot")
        self.found = {
            (None, "Open…", None): ["src/a.rs:1"],
            (None, "Applied {name}", None): ["src/a.rs:2"],
            (None, "{n} layer", "{n} layers"): ["src/a.rs:3"],
        }
        with open(x.POT, "w", encoding="utf-8") as fh:
            fh.write(x.pot_text(self.found))
        for tag in x.LANGS:
            self.write(tag, x.merged_po(tag, "", self.found))

    def tearDown(self):
        x.LOCALES, x.POT = self.saved
        self.dir.cleanup()

    def write(self, tag, text):
        with open(os.path.join(x.LOCALES, f"{tag}.po"), "w", encoding="utf-8") as fh:
            fh.write(text)

    def read(self, tag):
        with open(os.path.join(x.LOCALES, f"{tag}.po"), encoding="utf-8") as fh:
            return fh.read()

    def test_fresh_files_have_no_problems(self):
        self.assertEqual(x.problems(self.found), [])

    def test_a_message_the_code_no_longer_uses_fails(self):
        self.write("de", self.read("de") + '\nmsgid "Gone"\nmsgstr "Weg"\n')
        p = x.problems(self.found)
        self.assertTrue(any("de.po has 'Gone'" in s for s in p), p)

    def test_a_placeholder_that_differs_fails(self):
        text = self.read("fr").replace(
            'msgid "Applied {name}"\nmsgstr ""', 'msgid "Applied {name}"\nmsgstr "Appliqué {nom}"'
        )
        self.write("fr", text)
        p = x.problems(self.found)
        self.assertTrue(any("fr.po" in s and "placeholders" in s for s in p), p)

    def test_a_plural_form_may_leave_out_the_count(self):
        text = self.read("ru").replace(
            'msgstr[0] ""\nmsgstr[1] ""\nmsgstr[2] ""',
            'msgstr[0] "один слой"\nmsgstr[1] "{n} слоя"\nmsgstr[2] "{n} слоёв"',
        )
        self.write("ru", text)
        self.assertEqual(x.problems(self.found), [])

    def test_merging_keeps_translations_and_sets_aside_unused_ones(self):
        text = self.read("es").replace('msgid "Open…"\nmsgstr ""', 'msgid "Open…"\nmsgstr "Abrir…"')
        self.write("es", text + '\nmsgid "Gone"\nmsgstr "Ido"\n')
        merged = x.merged_po("es", self.read("es"), self.found)
        self.assertIn('msgid "Open…"\nmsgstr "Abrir…"', merged)
        self.assertIn('#~ msgid "Gone"', merged)
        live = [e for e in x.parse_po(merged) if not e["obsolete"]]
        self.assertNotIn("Gone", [e["id"] for e in live])


class RustStrings(unittest.TestCase):
    def test_literals_are_read_as_rust_reads_them(self):
        self.assertEqual(x.rust_string(r'"a\"b\\c\n"'), 'a"b\\c\n')
        self.assertEqual(x.rust_string('"one \\\n        two"'), "one two")
        self.assertEqual(x.rust_string(r'"\u{201c}x\u{201d}"'), "“x”")
        self.assertEqual(x.rust_string('r#"{"a": 1}"#'), '{"a": 1}')

    def test_calls_in_comments_are_not_messages(self):
        src = 'let a = tr("Kept"); // tr("Comment")\n/* n_("Block") */ let c = \'"\'; tr_n("{n} x", "{n} xs", 2, &[]);'
        text = x.strip_comments(src)
        got = []
        for kind, rx in x.CALLS:
            for m in rx.finditer(text):
                got.append(x.rust_string(m.group(1)))
        self.assertEqual(sorted(got), ["Kept", "{n} x"])


if __name__ == "__main__":
    unittest.main()

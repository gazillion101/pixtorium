import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import req_coverage as m  # noqa: E402


class ReqCoverage(unittest.TestCase):
    def test_an_id_is_defined_at_the_start_of_an_item_only(self):
        text = "- **L-12 Layers.** see L-3\n**AS-118 State.**\n  - **UX-4a x**\nsee **F-9** later"
        self.assertEqual(m.DEFINED.findall(text), ['L-12', 'AS-118', 'UX-4a'])

    def test_a_citation_is_the_whole_id(self):
        # Not inside a longer word or number: "aL-3", "L-123xy".
        self.assertEqual(m.CITED.findall('L-1, L-12; (AS-118) aL-3 L-12b L-123xy'),
                         ['L-1', 'L-12', 'AS-118', 'L-12b'])

    def test_a_proposed_requirement_is_not_one_yet(self):
        self.assertTrue(m.proposed('- **AS-9 Something.** PROPOSED, for the owner to read.'))
        self.assertFalse(m.proposed('- **AS-9 Something.** It was proposed by the owner.'))
        self.assertTrue(m.proposed('- **AS-9 (withdrawn 2026-11-22).** It lost points.'))

    def test_the_spec_documents_hold_their_baseline(self):
        self.assertEqual(m.main(['--check']), 0)


if __name__ == '__main__':
    unittest.main()

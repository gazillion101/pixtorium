import os
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import psd_corpus as m  # noqa: E402

BASE = ['a.psd\tok\t4\t4\t2.00\t1.00\tmask', 'b.psd\tok\t4\t4\t0.00\t0.10\t',
        'c.psd\tnopreview\t4\t4\t\t\t', 'd.psd\terror\t0\t0\t\t\tLab']


class PsdCorpus(unittest.TestCase):
    def check(self, now):
        with tempfile.TemporaryDirectory() as d:
            base = os.path.join(d, 'base.tsv')
            open(base, 'w').write('\n'.join(BASE) + '\n')
            with mock.patch.object(m, 'BASELINE', m.pathlib.Path(base)), \
                    mock.patch.object(m, 'run', return_value=now):
                return m.check()

    def test_the_same_or_better_passes(self):
        self.assertEqual(self.check(BASE), 0)
        better = ['a.psd\tok\t4\t4\t0.50\t0.40\tmask'] + BASE[1:]
        self.assertEqual(self.check(better), 0)
        # Within the slack: noise is not a regression.
        self.assertEqual(self.check(['a.psd\tok\t4\t4\t2.40\t1.30\tmask'] + BASE[1:]), 0)

    def test_a_file_worse_or_no_longer_read_fails(self):
        self.assertEqual(self.check(['a.psd\tok\t4\t4\t3.00\t1.00\tmask'] + BASE[1:]), 1)
        self.assertEqual(self.check([BASE[0], 'b.psd\terror\t0\t0\t\t\tboom'] + BASE[2:]), 1)

    def test_the_pinned_files_name_their_source_and_hash(self):
        import json
        mf = json.loads(m.MANIFEST.read_text())
        self.assertGreater(len(mf['files']), 400)
        for f in mf['files'][:20]:
            self.assertEqual(len(f['sha256']), 64)
            self.assertIn(f['source'], mf['sources'])
        for s in mf['sources'].values():
            self.assertEqual(s['license'], 'MIT')
            self.assertEqual(len(s['commit']), 40)


if __name__ == '__main__':
    unittest.main()

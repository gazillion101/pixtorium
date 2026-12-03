"""ML-3: the licenses page lists every model, from the table the app is
checked against."""
import os
import re
import shutil
import sys
import tempfile
import unittest

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
sys.path.insert(0, os.path.join(ROOT, 'scripts'))
import licenses_page  # noqa: E402
import sitemap  # noqa: E402


class LicensesPage(unittest.TestCase):
    def build(self):
        site = tempfile.mkdtemp(prefix='pixtorium-licenses-')
        self.addCleanup(shutil.rmtree, site, True)
        os.makedirs(os.path.join(site, 'licenses'))
        for name in ('NOTICE.txt', 'Hack.txt', 'OFL-NotoSansJP.txt'):
            open(os.path.join(site, 'licenses', name), 'w').close()
        licenses_page.main(site)
        with open(os.path.join(site, 'licenses', 'index.html'), encoding='utf-8') as f:
            return site, f.read()

    def test_every_model_has_a_row_with_a_license_and_a_link(self):
        _, text = self.build()
        models = licenses_page.models()
        self.assertGreaterEqual(len(models), 8)
        for m in models:
            for k in ('id', 'name', 'use', 'license', 'by', 'link'):
                self.assertTrue(m[k].strip(), f'{m.get("id")}: {k}')
            self.assertTrue(m['link'].startswith('https://'), m['id'])
            self.assertIn(m['name'], text)
            self.assertIn(m['license'], text)
        self.assertEqual(len({m['id'] for m in models}), len(models))

    def test_it_links_the_notice_and_the_license_texts_and_has_no_script(self):
        _, text = self.build()
        self.assertIn('href="/licenses/NOTICE.txt"', text)
        self.assertIn('href="/licenses/Hack.txt"', text)
        self.assertIn('href="/licenses/OFL-NotoSansJP.txt"', text)
        self.assertNotIn('<script', text)
        self.assertEqual(text.count('<h1'), 1)
        self.assertEqual(len(re.findall(r'<th scope="col"', text)), 5)

    def test_the_notice_names_what_ships_and_what_is_downloaded(self):
        # The shipped NOTICE credits the programs beside the app and every
        # model of models.json by its name (the part before the first
        # parenthesis, without the model's suffix words).
        with open(os.path.join(ROOT, 'NOTICE'), encoding='utf-8') as f:
            notice = ' '.join(f.read().split())
        for part in ('llama-server', 'sd-server', 'stable-diffusion.cpp', 'ggml',
                     'FLUX.2 klein 4B', 'Qwen3 4B', 'Qwen3-VL 4B', 'Pixtorium Assistant 4B',
                     'Pixtorium Assistant 2B'):
            self.assertIn(part, notice, part)

    def test_the_sitemap_lists_it_once(self):
        site, _ = self.build()
        text = sitemap.sitemap(site)
        self.assertEqual(text.count('<loc>https://pixtorium.com/licenses/</loc>'), 1)


if __name__ == '__main__':
    unittest.main()

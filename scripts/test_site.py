"""Static checks of the landing page (site/index.html): W-6 and W-20."""
import os
import unittest
from html.parser import HTMLParser

PAGE = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'site', 'index.html')


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids, self.hrefs, self.external = set(), [], []
        self.tables = []   # per table: list of rows (cells per row)
        self._rows = None
        self._cells = None
        self.th_without_scope = 0
        self.compare_depth = 0
        self.in_compare = False

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if 'id' in a:
            self.ids.add(a['id'])
        if tag == 'section' and a.get('id') == 'compare':
            self.in_compare = True
        if tag == 'a' and a.get('href', '').startswith('#'):
            self.hrefs.append(a['href'][1:])
        for k in ('src', 'href'):
            v = a.get(k, '')
            if tag in ('script', 'link', 'img') and v.startswith(('http://', 'https://', '//')):
                self.external.append(v)
        if tag == 'table':
            self._rows = []
        if tag == 'tr' and self._rows is not None:
            self._cells = 0
        if tag in ('td', 'th') and self._cells is not None:
            self._cells += 1
            if tag == 'th' and 'scope' not in a:
                self.th_without_scope += 1

    def handle_endtag(self, tag):
        if tag == 'tr' and self._cells is not None:
            self._rows.append(self._cells)
            self._cells = None
        if tag == 'table' and self._rows is not None:
            self.tables.append((self.in_compare, self._rows))
            self._rows = None
        if tag == 'section':
            self.in_compare = False


def parse():
    p = Page()
    p.feed(open(PAGE, encoding='utf-8').read())
    return p


class SiteTests(unittest.TestCase):
    def test_every_anchor_link_has_its_section(self):
        p = parse()
        self.assertEqual([h for h in p.hrefs if h and h not in p.ids], [])

    def test_the_page_makes_no_third_party_requests(self):
        self.assertEqual(parse().external, [])

    def test_comparison_section_and_table(self):
        p = parse()
        self.assertIn('compare', p.ids)
        self.assertIn('compare', p.hrefs, 'a Compare link in the navigation')
        rows = [r for inside, r in p.tables if inside]
        self.assertEqual(len(rows), 1, 'one table in the comparison section')
        self.assertEqual(len(set(rows[0])), 1, f'every row has the same cells: {rows[0]}')
        self.assertGreaterEqual(rows[0][0], 5, 'Pixtorium and three others, with the row label')
        self.assertEqual(p.th_without_scope, 0, 'every header cell has a scope')

    def test_the_page_names_no_predecessor(self):
        # scripts/check_clean.py holds the names (encoded) and checks the
        # whole repository, this page included.
        import subprocess
        root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
        r = subprocess.run(['python3', 'scripts/check_clean.py'], capture_output=True, text=True, cwd=root)
        self.assertNotIn('site/index.html:', r.stdout)


if __name__ == '__main__':
    unittest.main()

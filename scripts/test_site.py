"""Static checks of the landing page (site/index.html): W-6 and W-20."""
import os
import re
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
            # A canonical address is not fetched (W-31).
            if tag == 'link' and a.get('rel') == 'canonical':
                continue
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



def tags(text):
    """A page's <title>, meta tags (by name or property) and links (by rel)."""
    import re
    out = {'title': re.search(r'<title>([^<]*)</title>', text).group(1)}
    for m in re.finditer(r'<meta (?:name|property)="([^"]+)" content="([^"]*)"', text):
        out[m.group(1)] = m.group(2)
    for m in re.finditer(r'<link rel="([^"]+)" href="([^"]*)"', text):
        out[m.group(1)] = m.group(2)
    return out


ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')


def built_sitemap(slugs):
    """The sitemap scripts/sitemap.py makes for a site with these topic
    pages, the download page, the release notes and the editor."""
    import sys
    import tempfile
    sys.path.insert(0, os.path.join(ROOT, 'scripts'))
    import sitemap
    with tempfile.TemporaryDirectory() as d:
        for name in slugs + ['download', 'release-notes', 'app']:
            os.makedirs(os.path.join(d, name))
            open(os.path.join(d, name, 'index.html'), 'w').close()
        os.makedirs(os.path.join(d, 'img'))
        return sitemap.sitemap(d)


class SearchTests(unittest.TestCase):
    """W-31 and W-32."""

    def check_page(self, text, url):
        t = tags(text)
        self.assertGreaterEqual(len(t['title']), 25, t['title'])
        self.assertLessEqual(len(t['title']), 95, t['title'])
        self.assertGreaterEqual(len(t['description']), 120, 'a description long enough to search on')
        self.assertGreaterEqual(t['keywords'].count(','), 5, 'keywords')
        self.assertEqual(t['canonical'], url)
        self.assertEqual(t['og:url'], url)
        self.assertEqual(t['og:image'], 'https://pixtorium.com/img/og.jpg')
        self.assertEqual(t['twitter:card'], 'summary_large_image')
        self.assertIn('Pixtorium', t['title'] + t['description'])

    def test_the_landing_page_can_be_found_and_previewed(self):
        import json
        import re
        text = open(PAGE, encoding='utf-8').read()
        self.check_page(text, 'https://pixtorium.com/')
        data = json.loads(re.search(r'<script type="application/ld\+json">(.*?)</script>', text, re.S).group(1))
        self.assertEqual(data['@type'], 'SoftwareApplication')
        self.assertEqual(data['offers']['price'], '0')
        for word in ('Windows', 'macOS', 'Linux'):
            self.assertIn(word, data['operatingSystem'])

    def test_the_preview_image_is_1200_by_630(self):
        from PIL import Image
        self.assertEqual(Image.open(os.path.join(ROOT, 'site', 'img', 'og.jpg')).size, (1200, 630))

    def test_the_editor_is_kept_out_of_search(self):
        t = tags(open(os.path.join(ROOT, 'index.html'), encoding='utf-8').read())
        self.assertEqual(t['robots'], 'noindex, follow')
        self.assertTrue(t['description'])

    def test_a_missing_page_has_its_own_page(self):
        """W-33: the page served for an address with nothing there."""
        text = open(os.path.join(ROOT, 'site', '404.html'), encoding='utf-8').read()
        t = tags(text)
        self.assertEqual(t['robots'], 'noindex, follow')
        self.assertIn('not found', t['title'].lower())
        # Served at any address: every link and file is from the root.
        for ref in re.findall(r'(?:href|src)="([^"]+)"', text):
            self.assertTrue(ref.startswith('/'), ref)

    def test_generated_pages_can_be_found_and_previewed(self):
        import sys
        sys.path.insert(0, os.path.join(ROOT, 'scripts'))
        import download_page
        self.check_page(download_page.head('Download Pixtorium for Windows, macOS and Linux',
                                           'x' * 130, 'download', '/download/', 'a, b'),
                        'https://pixtorium.com/download/')

    def test_every_topic_page_answers_its_search_and_is_linked(self):
        import sys
        sys.path.insert(0, os.path.join(ROOT, 'scripts'))
        import topic_pages
        landing = open(PAGE, encoding='utf-8').read()
        slugs = [p[0] for p in topic_pages.PAGES]
        sitemap = built_sitemap(slugs)
        self.assertGreaterEqual(len(slugs), 5)
        for p in topic_pages.PAGES:
            slug = p[0]
            text = topic_pages.page(*p)
            self.check_page(text, f'https://pixtorium.com/{slug}/')
            self.assertEqual(text.count('<h1>'), 1, slug)
            self.assertIn(f'/app/?from=topic-{slug}', text)
            for other in slugs:
                if other != slug:
                    self.assertIn(f'href="/{other}/"', text, f'{slug} links {other}')
            self.assertIn(f'href="/{slug}/"', landing, f'the landing page links {slug}')
            self.assertIn(f'https://pixtorium.com/{slug}/', sitemap, f'the sitemap lists {slug}')
            self.assertNotIn('one-time purchase', text, 'the desktop app is not sold yet')

    def test_the_sitemap_lists_every_page_but_the_editor(self):
        import re
        text = built_sitemap(['some-topic'])
        locs = re.findall(r'<loc>([^<]*)</loc>', text)
        self.assertEqual(locs, ['https://pixtorium.com/', 'https://pixtorium.com/download/',
                                'https://pixtorium.com/release-notes/', 'https://pixtorium.com/some-topic/'])
        self.assertEqual(text.count('<lastmod>'), 4, 'each with the date its source changed')


if __name__ == '__main__':
    unittest.main()

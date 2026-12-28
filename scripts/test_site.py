"""Static checks of the site: W-6, W-20, W-31 to W-38, built into a temporary
folder by the page builders, in every language."""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from html.parser import HTMLParser

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
sys.path.insert(0, os.path.join(ROOT, 'scripts'))
import download_page  # noqa: E402
import landing_page  # noqa: E402
import llms_txt  # noqa: E402
import site_i18n  # noqa: E402
import site_lang as L  # noqa: E402
import sitemap  # noqa: E402
import topic_pages  # noqa: E402

SITE = None
LANDING_SLUGS = list(L.TOPICS)


def setUpModule():
    """Builds the pages (the static files they link are copied too)."""
    global SITE
    SITE = tempfile.mkdtemp(prefix='pixtorium-site-test-')
    shutil.copytree(os.path.join(ROOT, 'site'), SITE, dirs_exist_ok=True,
                    ignore=shutil.ignore_patterns('_src', 'i18n', '404.html'))
    os.makedirs(os.path.join(SITE, 'app'))
    open(os.path.join(SITE, 'app', 'index.html'), 'w').close()
    L.clear_cache()
    landing_page.main(SITE)
    topic_pages.main(SITE)
    download_page.main(SITE)
    llms_txt.main(SITE)


def tearDownModule():
    shutil.rmtree(SITE, ignore_errors=True)


def read(tag, page=''):
    base = SITE if tag == 'en' else os.path.join(SITE, tag)
    with open(os.path.join(base, page, 'index.html'), encoding='utf-8') as f:
        return f.read()



def jpeg_size(data):
    """A JPEG's (width, height), from its first frame header; None if there
    is none."""
    if data[:2] != b'\xff\xd8':
        return None
    i = 2
    while i + 4 <= len(data):
        if data[i] != 0xff:
            return None
        marker = data[i + 1]
        length = int.from_bytes(data[i + 2:i + 4], 'big')
        # The frame headers (SOF0..SOF15, but not DHT, JPG and DAC).
        if 0xc0 <= marker <= 0xcf and marker not in (0xc4, 0xc8, 0xcc):
            h = int.from_bytes(data[i + 5:i + 7], 'big')
            w = int.from_bytes(data[i + 7:i + 9], 'big')
            return (w, h)
        i += 2 + length
    return None

class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids, self.hrefs, self.external, self.links = set(), [], [], []
        self.tables = []   # per table: (inside the comparison section, rows' cell counts)
        self._rows = None
        self._cells = None
        self.th_without_scope = 0
        self.in_compare = False
        self.inline_scripts = 0
        self.h1 = 0

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if 'id' in a:
            self.ids.add(a['id'])
        if tag == 'h1':
            self.h1 += 1
        if tag == 'section' and a.get('id') == 'compare':
            self.in_compare = True
        if tag == 'a' and a.get('href', '').startswith('#'):
            self.hrefs.append(a['href'][1:])
        if tag == 'a' and 'href' in a:
            self.links.append(a['href'])
        for k in ('src', 'href'):
            v = a.get(k, '')
            # A canonical or alternate address is not fetched (W-31).
            if tag == 'link' and a.get('rel') in ('canonical', 'alternate'):
                continue
            if tag in ('script', 'link', 'img') and v.startswith(('http://', 'https://', '//')):
                self.external.append(v)
        if tag == 'script' and 'src' not in a and a.get('type') != 'application/ld+json':
            self.inline_scripts += 1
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


def parse(text):
    p = Page()
    p.feed(text)
    return p


def tags(text):
    """A page's <title>, meta tags (by name or property) and links (by rel)."""
    out = {'title': re.search(r'<title>([^<]*)</title>', text).group(1)}
    for m in re.finditer(r'<meta (?:name|property)="([^"]+)" content="([^"]*)"', text):
        out[m.group(1)] = m.group(2)
    for m in re.finditer(r'<link rel="(canonical|icon|stylesheet)" href="([^"]*)"', text):
        out[m.group(1)] = m.group(2)
    return out


def alternates(text):
    return dict(re.findall(r'<link rel="alternate" hreflang="([^"]+)" href="([^"]*)"', text))


def all_pages():
    """(language, page) of every page the build made."""
    out = []
    for tag in L.TAGS:
        for page in [''] + LANDING_SLUGS + ['download']:
            base = SITE if tag == 'en' else os.path.join(SITE, tag)
            if os.path.isfile(os.path.join(base, page, 'index.html')):
                out.append((tag, page))
    return out


class LandingTests(unittest.TestCase):
    """W-6, W-20 for every language's landing page."""

    def test_every_anchor_link_has_its_section(self):
        for tag in L.TAGS:
            p = parse(read(tag))
            self.assertEqual([h for h in p.hrefs if h and h not in p.ids], [], tag)

    def test_the_pages_make_no_third_party_requests_and_run_no_inline_script(self):
        for tag, page in all_pages():
            p = parse(read(tag, page))
            self.assertEqual(p.external, [], (tag, page))
            self.assertEqual(p.inline_scripts, 0, (tag, page))
            self.assertEqual(p.h1, 1, (tag, page))

    def test_comparison_section_and_table(self):
        for tag in L.TAGS:
            p = parse(read(tag))
            self.assertIn('compare', p.ids, tag)
            self.assertIn('compare', p.hrefs, f'{tag}: a Compare link in the navigation')
            rows = [r for inside, r in p.tables if inside]
            self.assertEqual(len(rows), 1, f'{tag}: one table in the comparison section')
            self.assertEqual(len(set(rows[0])), 1, f'{tag}: every row has the same cells: {rows[0]}')
            self.assertGreaterEqual(rows[0][0], 5, 'Pixtorium and three others, with the row label')
            self.assertEqual(p.th_without_scope, 0, f'{tag}: every header cell has a scope')

    def test_the_pages_name_no_predecessor(self):
        # scripts/check_clean.py holds the names (encoded) and checks the
        # whole repository, the messages' files included.
        r = subprocess.run(['python3', 'scripts/check_clean.py'], capture_output=True, text=True, cwd=ROOT)
        self.assertNotIn('site/', r.stdout)

    def test_the_lineage_is_said_once_on_the_landing_page(self):
        # W-5: one sentence, in the About section, with the link (its
        # address kept in two parts: scripts/check_clean.py looks for the name).
        link = 'github.com/gazillion101/' + 'pic' + 'tureman'
        for tag in L.TAGS:
            self.assertEqual(read(tag).count(link), 1, tag)
            for page in LANDING_SLUGS + ['download']:
                self.assertNotIn(link, read(tag, page), (tag, page))


class MessageTests(unittest.TestCase):
    """W-34, W-38: the messages."""

    def test_every_language_has_every_message_and_keeps_its_markup(self):
        self.assertEqual(site_i18n.check(), [])

    def test_the_template_uses_only_messages_that_exist(self):
        t = open(os.path.join(L.SRC, 'index.html'), encoding='utf-8').read()
        en = L.load('en')
        self.assertEqual(sorted(k for k in L.keys_used(t) if k not in en), [])

    def test_a_translation_is_a_translation(self):
        """Most messages differ from the English (names and commands are the
        few that may not); the titles and descriptions always do."""
        en = L.load('en')
        for tag in L.TAGS[1:]:
            mine = L.load(tag)
            same = [k for k in en if mine.get(k) == en[k]]
            self.assertLess(len(same), len(en) * 0.08, f'{tag}: {same[:8]}')
            for k in ('site.title', 'site.description', 'site.keywords', 'og.title', 'hero.h1', 'hero.lead',
                      'topic.free-photoshop-alternative.title', 'dl.title', 'nf.title'):
                self.assertNotEqual(mine.get(k), en[k], f'{tag}: {k}')

    def test_the_languages_names_are_never_translated(self):
        names = {t: n for t, _, n, _, _ in L.LANGS}
        self.assertEqual(names['de'], 'Deutsch')
        self.assertEqual(names['zh'], '简体中文')
        for tag, page in all_pages():
            text = read(tag, page)
            for t, n in names.items():
                self.assertIn(f'>{n}</a>', text, (tag, page, t))

    def test_the_html_language_and_direction(self):
        for tag, page in all_pages():
            m = re.search(r'<html lang="([^"]+)" dir="([^"]+)">', read(tag, page))
            self.assertEqual(m.group(1), L.BY_TAG[tag][1])
            self.assertEqual(m.group(2), 'rtl' if tag == 'ar' else 'ltr', (tag, page))


class SearchTests(unittest.TestCase):
    """W-31, W-32, W-45."""

    def check_page(self, tag, page):
        text = read(tag, page)
        t = tags(text)
        url = L.url(tag, page)
        cjk = tag in ('zh', 'ja')
        where = (tag, page)
        self.assertGreaterEqual(len(t['title']), 12 if cjk else 25, (where, t['title']))
        self.assertLessEqual(len(t['title']), 100, (where, t['title']))
        self.assertGreaterEqual(len(t['description']), 50 if cjk else 120, (where, 'a description long enough to search on'))
        self.assertLessEqual(len(t['description']), 330, where)
        self.assertGreaterEqual(len(re.split(r'[,，、]', t['keywords'])), 6, (where, 'keywords'))
        self.assertEqual(t['canonical'], url, where)
        self.assertEqual(t['og:url'], url, where)
        self.assertEqual(t['og:image'], 'https://pixtorium.com/img/og.jpg', where)
        self.assertEqual(t['twitter:card'], 'summary_large_image', where)
        self.assertEqual(t['og:locale'], L.BY_TAG[tag][4], where)
        self.assertIn('Pixtorium', t['title'] + t['description'], where)
        # W-45: every language of the page, the page itself included, and
        # the default.
        alt = alternates(text)
        want = {L.BY_TAG[x][1]: L.url(x, page) for x in L.TAGS}
        want['x-default'] = L.url('en', page)
        self.assertEqual(alt, want, where)

    def test_every_page_can_be_found_and_previewed_in_every_language(self):
        pages = all_pages()
        self.assertGreaterEqual(len(pages), len(L.TAGS) * 6)
        for tag, page in pages:
            self.check_page(tag, page)

    def test_the_landing_page_describes_the_app_in_its_language(self):
        for tag in L.TAGS:
            text = read(tag)
            data = json.loads(re.search(r'<script type="application/ld\+json">(.*?)</script>', text, re.S).group(1))
            self.assertEqual(data['@type'], 'SoftwareApplication')
            self.assertEqual(data['offers']['price'], '0')
            self.assertEqual(data['inLanguage'], L.BY_TAG[tag][1])
            self.assertEqual(data['url'], L.url(tag))
            for word in ('Windows', 'macOS', 'Linux'):
                self.assertIn(word, data['operatingSystem'])
            self.assertEqual(data['description'], L.msg(tag, 'ld.description'))

    def test_the_landing_page_has_its_questions_as_structured_data(self):
        """W-40: a FAQPage after the app's block, in every language, with a
        question for each <details> of the page and plain text answers."""
        for tag in L.TAGS:
            text = read(tag)
            blocks = [json.loads(b) for b in re.findall(
                r'<script type="application/ld\+json">(.*?)</script>', text, re.S)]
            self.assertEqual([b['@type'] for b in blocks], ['SoftwareApplication', 'FAQPage'], tag)
            faq = blocks[1]
            self.assertEqual(faq['inLanguage'], L.BY_TAG[tag][1])
            faq_html = text[text.index('id="faq"'):text.index('id="about"')]
            shown = len(re.findall(r'<details', faq_html))
            self.assertEqual(len(faq['mainEntity']), shown, tag)
            self.assertGreaterEqual(shown, 7)
            for q in faq['mainEntity']:
                self.assertEqual(q['@type'], 'Question')
                self.assertEqual(q['acceptedAnswer']['@type'], 'Answer')
                for part, shortest in ((q['name'], 3), (q['acceptedAnswer']['text'], 20)):
                    self.assertGreater(len(part), shortest, (tag, part))
                    self.assertNotIn('<', part, tag)
                    self.assertNotIn('{{', part, tag)

    def test_llms_txt_is_the_site_in_plain_text(self):
        """W-40: the title, the summary, a link for each page and every
        question with its answer; the links go to pages that exist."""
        with open(os.path.join(SITE, 'llms.txt'), encoding='utf-8') as f:
            txt = f.read()
        self.assertTrue(txt.startswith('# Pixtorium\n\n> '), txt[:40])
        urls = re.findall(r'\]\((https://[^)]+)\)', txt)
        self.assertGreaterEqual(len(urls), len(L.TOPICS) + 3)
        for u in urls:
            self.assertTrue(u.startswith(L.ORIGIN + '/'), u)
            rel = u[len(L.ORIGIN) + 1:]
            self.assertTrue(os.path.isfile(os.path.join(SITE, rel, 'index.html')), u)
        for slug in L.TOPICS:
            self.assertIn(L.url('en', slug), txt)
        for q, a in landing_page.questions('en'):
            self.assertIn(f'### {q}', txt)
            self.assertIn(a, txt)
        self.assertNotIn('<', txt.replace('\n> ', ''), 'no markup')

    def test_the_preview_image_is_1200_by_630(self):
        with open(os.path.join(ROOT, 'site', 'img', 'og.jpg'), 'rb') as f:
            self.assertEqual(jpeg_size(f.read()), (1200, 630))

    def test_a_jpeg_size_is_read_from_its_frame_header(self):
        # SOI, an APP0 segment of 4 bytes, then SOF0 with height 2 and width 3.
        data = (b'\xff\xd8' + b'\xff\xe0\x00\x04ab'
                + b'\xff\xc0\x00\x0b\x08\x00\x02\x00\x03\x01\x01\x11\x00')
        self.assertEqual(jpeg_size(data), (3, 2))
        self.assertIsNone(jpeg_size(b'not a jpeg'))

    def test_the_editor_is_kept_out_of_search(self):
        t = tags(open(os.path.join(ROOT, 'index.html'), encoding='utf-8').read())
        self.assertEqual(t['robots'], 'noindex, follow')
        self.assertTrue(t['description'])

    def test_a_missing_page_has_its_own_page_in_every_language(self):
        """W-33."""
        text = open(os.path.join(SITE, '404.html'), encoding='utf-8').read()
        t = tags(text)
        self.assertEqual(t['robots'], 'noindex, follow')
        self.assertIn('not found', t['title'].lower())
        # Served at any address: every link and file is from the root.
        for ref in re.findall(r'(?:href|src)="([^"]+)"', text):
            self.assertTrue(ref.startswith('/'), ref)
        for tag in L.TAGS:
            self.assertIn(f'<h1>{L.msg(tag, "nf.title")}</h1>', text, tag)
        self.assertIn(f'<section class="hero wrap" lang="ar" dir="rtl">', text)

    def test_every_topic_page_answers_its_search_and_is_linked(self):
        landing = read('en')
        sm = sitemap.sitemap(SITE)
        self.assertGreaterEqual(len(LANDING_SLUGS), 5)
        for tag in L.TAGS:
            for slug in LANDING_SLUGS:
                text = read(tag, slug)
                self.assertIn(f'/app/?from=topic-{slug}' + ('' if tag == 'en' else f'&amp;lang={tag}'), text)
                for other in LANDING_SLUGS:
                    if other != slug:
                        self.assertIn(f'href="{L.path(tag, other)}"', text, f'{tag}/{slug} links {other}')
                self.assertIn(f'href="{L.path(tag, slug)}"', read(tag), f'the landing page links {slug}')
                self.assertIn(f'<loc>{L.url(tag, slug)}</loc>', sm, f'the sitemap lists {tag}/{slug}')
                self.assertNotIn('one-time purchase', text, 'the desktop app is not sold yet')
        self.assertIn(f'href="/{LANDING_SLUGS[0]}/"', landing)

    def test_the_paint_page_shows_a_photo_and_its_painting_in_every_language(self):
        """W-44: the comparison of a photo and the same photo painted, with
        its two pictures on disk, its credit and its text."""
        for img in ('paint-before.jpg', 'paint-after.jpg'):
            self.assertTrue(os.path.exists(os.path.join(ROOT, 'site', 'img', img)), img)
        for tag in L.TAGS:
            text = read(tag, 'paint-with-any-effect')
            self.assertEqual(text.count('class="compare"'), 1, tag)
            self.assertIn('/img/paint-before.jpg', text, tag)
            self.assertIn('/img/paint-after.jpg', text, tag)
            self.assertIn('class="credit"', text, tag)
            self.assertIn(L.msg(tag, 'topic.paint-with-any-effect.demo.left'), text, tag)
            # No other page has the comparison of paintings.
            self.assertNotIn('paint-after.jpg', read(tag, 'linux-image-editor'), tag)

    def test_the_compare_class_is_only_the_slider(self):
        """The `compare` class is the picture slider's (a black box with no
        line height and an absolute overlay): a section that used it for
        something else, as the landing page's table once did, drew its text
        on top of itself. Everything that has it is a slider."""
        for tag in L.TAGS:
            for slug in (None, *LANDING_SLUGS):
                text = read(tag, slug) if slug else read(tag)
                for m in re.finditer(r'<(\w+)[^>]*class="[^"]*\bcompare\b[^"]*"[^>]*>', text):
                    end = text.find('</div>', m.end())
                    self.assertTrue(
                        m.group(1) == 'div' and 'type="range"' in text[m.end():end],
                        f'{tag}/{slug}: {m.group(0)[:80]} is not a slider',
                    )

    def test_the_sitemap_lists_every_page_in_every_language_but_the_editor(self):
        text = sitemap.sitemap(SITE)
        locs = re.findall(r'<loc>([^<]*)</loc>', text)
        have_download = os.path.exists(os.path.join(ROOT, 'deploy', 'downloads.json'))
        pages = 1 + len(LANDING_SLUGS) + (1 if have_download else 0)
        self.assertEqual(len(locs), pages * len(L.TAGS) + 1, 'every page in every language, and the release notes')
        self.assertIn('https://pixtorium.com/release-notes/', locs)
        self.assertNotIn('https://pixtorium.com/es/release-notes/', locs)
        self.assertFalse([x for x in locs if '/app/' in x])
        self.assertEqual(len(set(locs)), len(locs))
        # Each URL names its alternates: every language and the default.
        for page in [''] + LANDING_SLUGS:
            block = re.search(rf'<loc>{re.escape(L.url("ja", page))}</loc>(.*?)</url>', text, re.S).group(1)
            self.assertEqual(block.count('rel="alternate"'), len(L.TAGS) + 1, page)
            self.assertIn(f'hreflang="zh-Hans" href="{L.url("zh", page)}"', block)
            self.assertIn(f'hreflang="x-default" href="{L.url("en", page)}"', block)
        self.assertEqual(text.count('<lastmod>'), len(locs), 'each with the date its source changed')

    def test_every_internal_link_goes_somewhere(self):
        for tag, page in all_pages():
            for href in parse(read(tag, page)).links:
                if not href.startswith('/') or href.startswith(('/app/', '/downloads/')):
                    continue
                target = href.split('?')[0].split('#')[0]
                f = os.path.join(SITE, target.lstrip('/'))
                ok = os.path.isfile(f) or os.path.isfile(os.path.join(f, 'index.html'))
                self.assertTrue(ok, f'{tag}/{page}: {href}')

    def test_every_page_lists_every_language(self):
        """W-36: the menu and the footer have all nine, in their own names."""
        for tag, page in all_pages():
            text = read(tag, page)
            self.assertIn('<details class="lang">', text)
            self.assertIn('class="langs"', text)
            for t in L.TAGS:
                self.assertEqual(text.count(f'href="{L.path(t, page)}" lang="{L.BY_TAG[t][1]}"'), 2, (tag, page, t))

    def test_the_release_notes_are_english_and_linked_from_every_language(self):
        text = read('en', 'release-notes')
        self.assertIn('<html lang="en"', text)
        self.assertEqual(alternates(text), {'en': 'https://pixtorium.com/release-notes/',
                                            'x-default': 'https://pixtorium.com/release-notes/'})
        for tag in L.TAGS:
            self.assertIn('href="/release-notes/"', read(tag))


class EditorLinkTests(unittest.TestCase):
    """W-39: a page in a language opens the editor in it."""

    def test_every_link_into_the_editor_names_the_pages_language(self):
        for tag, page in all_pages():
            links = [h for h in parse(read(tag, page)).links if h.startswith('/app/')]
            self.assertTrue(links, (tag, page))
            for h in links:
                self.assertIn('from=', h)
                if tag == 'en':
                    self.assertNotIn('lang=', h, (tag, page))
                else:
                    self.assertTrue(h.endswith(f'&lang={tag}'), (tag, page, h))


class FirstStartTests(unittest.TestCase):
    """D-5: the download page's first-start note follows which files the
    list records as signed (D-22)."""

    def page(self, windows, macos):
        files = [{'name': 'a.exe', 'system': 'windows', 'label': 'x64', 'size': 1, 'sha256': '0'},
                 {'name': 'b.exe', 'system': 'windows', 'label': 'ARM64', 'size': 1, 'sha256': '0'},
                 {'name': 'c.dmg', 'system': 'macos', 'label': 'Apple Silicon', 'size': 1, 'sha256': '0'},
                 {'name': 'd.deb', 'system': 'linux', 'label': 'deb', 'size': 1, 'sha256': '0'}]
        for x in files:
            flag = {'windows': windows, 'macos': macos}.get(x['system'])
            if flag is not None:
                x['signed'] = flag
        return download_page.download('en', {'version': '9.9.9', 'files': files})

    def test_nothing_signed_says_both_ask(self):
        text = self.page(False, False)
        self.assertIn('These builds are not yet signed', text)
        self.assertIn('Run anyway', text)
        self.assertIn('Open Anyway', text)
        self.assertNotIn('notarized', text)

    def test_a_list_from_before_signing_counts_as_unsigned(self):
        text = self.page(None, None)
        self.assertIn('These builds are not yet signed', text)
        self.assertIn('Open Anyway', text)

    def test_only_macos_signed_says_windows_asks_and_macos_opens(self):
        text = self.page(False, True)
        self.assertIn('The Windows installers are not yet signed', text)
        self.assertIn('Run anyway', text)
        self.assertNotIn('Open Anyway', text)
        self.assertIn('signed and notarized by Apple', text)

    def test_only_windows_signed_says_macos_asks(self):
        text = self.page(True, False)
        self.assertIn('The macOS app is not yet signed', text)
        self.assertNotIn('Run anyway', text)
        self.assertIn('Open Anyway', text)

    def test_everything_signed_asks_nothing(self):
        text = self.page(True, True)
        self.assertNotIn('not yet signed', text)
        self.assertNotIn('Run anyway', text)
        self.assertNotIn('Open Anyway', text)
        self.assertIn('signed and notarized by Apple', text)

    def test_a_system_is_signed_only_when_every_file_is(self):
        d = {'version': '1', 'files': [
            {'system': 'windows', 'signed': True}, {'system': 'windows', 'signed': False}]}
        self.assertFalse(download_page.signed(d, 'windows'))
        self.assertFalse(download_page.signed(d, 'macos'), 'no file at all')


class OfferTests(unittest.TestCase):
    """W-36: which language the bar offers (site/lang.js, run by node)."""

    def run_pick(self, languages, current):
        alt = {'en': '/', 'es': '/es/', 'ru': '/ru/', 'zh-Hans': '/zh/', 'ja': '/ja/', 'x-default': '/'}
        code = (f"const {{pick}}=require({json.dumps(os.path.join(ROOT, 'site', 'lang.js'))});"
                f"console.log(JSON.stringify(pick({json.dumps(languages)},{json.dumps(alt)},{json.dumps(current)})))")
        r = subprocess.run(['node', '-e', code], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        return json.loads(r.stdout)

    @unittest.skipUnless(shutil.which('node'), 'node is needed')
    def test_the_offer(self):
        self.assertEqual(self.run_pick(['es-MX', 'en'], 'en'), 'es')
        self.assertIsNone(self.run_pick(['en-US', 'es'], 'en'))
        self.assertEqual(self.run_pick(['zh-CN'], 'en'), 'zh-Hans')
        self.assertIsNone(self.run_pick(['zh-TW'], 'en'), 'Traditional is not offered Simplified')
        self.assertIsNone(self.run_pick(['zh-TW', 'zh', 'en'], 'en'), 'Chrome lists the bare zh after zh-TW')
        self.assertEqual(self.run_pick(['zh-HK', 'zh', 'ja'], 'en'), 'ja', 'the bare zh is Traditional too')
        self.assertEqual(self.run_pick(['zh-TW', 'zh-CN'], 'en'), 'zh-Hans', 'an explicit Simplified is offered')
        self.assertIsNone(self.run_pick(['ru'], 'ru'), 'already there')
        self.assertIsNone(self.run_pick(['pt-BR'], 'en'), 'a language the site does not have')
        self.assertEqual(self.run_pick(['fr', 'es'], 'en'), 'es', 'the first one the site has')


class PledgeTests(unittest.TestCase):
    """W-46: the pricing section lists what we promise, in every language."""

    def test_the_list_pads_by_the_start_of_the_line_so_arabic_is_not_overlapped(self):
        css = open(os.path.join(ROOT, 'site', 'style.css'), encoding='utf-8').read()
        rule = css[css.index('.pledge li {'):].split('}')[0]
        self.assertIn('padding-inline-start', rule)
        self.assertNotIn('padding-left', rule)

    def test_the_pledge_is_on_the_landing_page_in_every_language(self):
        html = open(os.path.join(ROOT, 'site', '_src', 'index.html'), encoding='utf8').read()
        langs = [f[:-5] for f in os.listdir(os.path.join(ROOT, 'site', 'i18n')) if f.endswith('.json')]
        self.assertGreaterEqual(len(langs), 8)
        for n in range(1, 8):
            self.assertIn('{{pledge.%d}}' % n, html)
            for lang in langs:
                msgs = json.load(open(os.path.join(ROOT, 'site', 'i18n', lang + '.json'), encoding='utf8'))
                self.assertTrue(msgs.get('pledge.%d' % n, '').strip(), f'{lang} lacks pledge.{n}')


class LanguageMenuTests(unittest.TestCase):
    """W-36: the language menu closes on Escape, outside clicks and when focus
    leaves it (site/lang.js, run by node against a minimal stand-in page)."""

    @unittest.skipUnless(shutil.which('node'), 'node is needed')
    def test_it_closes(self):
        code = r"""
const handlers = {}, docHandlers = {};
let focused = false;
const inside = {}, outside = {};
const summary = { focus() { focused = true; } };
const menu = {
  open: true,
  addEventListener(t, f) { handlers[t] = f; },
  contains(n) { return n === inside; },
  querySelector() { return summary; },
};
global.document = {
  querySelectorAll(sel) { return sel === 'details.lang' ? [menu] : []; },
  addEventListener(t, f) { docHandlers[t] = f; },
  documentElement: { lang: 'en' },
};
global.navigator = { languages: ['en'] };
global.localStorage = { getItem() { return null; } };
require(process.argv[1]);
const out = [];
handlers.keydown({ key: 'a' }); out.push(menu.open);
handlers.keydown({ key: 'Escape' }); out.push(menu.open, focused);
menu.open = true; docHandlers.click({ target: inside }); out.push(menu.open);
docHandlers.click({ target: outside }); out.push(menu.open);
menu.open = true; handlers.focusout({ relatedTarget: inside }); out.push(menu.open);
handlers.focusout({ relatedTarget: outside }); out.push(menu.open);
menu.open = true; handlers.focusout({ relatedTarget: null }); out.push(menu.open);
console.log(JSON.stringify(out));
"""
        r = subprocess.run(['node', '-e', code, os.path.join(ROOT, 'site', 'lang.js')],
                           capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        # a key other than Escape: open; Escape: closed, focus back on the
        # summary; click inside: open; outside: closed; focus moving within:
        # open; moving outside: closed; leaving the window (no target): open.
        self.assertEqual(json.loads(r.stdout), [True, False, True, True, False, True, False, True])


class ColorTests(unittest.TestCase):
    """W-6: the light theme's accent is readable on the page background."""

    @staticmethod
    def luminance(h):
        c = [int(h.lstrip('#')[i:i + 2], 16) / 255 for i in (0, 2, 4)]
        c = [x / 12.92 if x <= 0.03928 else ((x + 0.055) / 1.055) ** 2.4 for x in c]
        return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]

    def test_the_accent_has_aa_contrast_on_the_background(self):
        css = open(os.path.join(ROOT, 'site', 'style.css')).read()
        root = css[:css.index('@media')]
        accent = re.search(r'--accent:\s*(#[0-9a-fA-F]{6})', root).group(1)
        bg = re.search(r'--bg:\s*(#[0-9a-fA-F]{6})', root).group(1)
        a, b = sorted([self.luminance(accent), self.luminance(bg)], reverse=True)
        self.assertGreaterEqual((a + 0.05) / (b + 0.05), 4.5, (accent, bg))


class DownloadLayoutTests(unittest.TestCase):
    """W-6: the download page has no horizontal scroll on a phone."""

    def test_the_download_page_fits_a_phone(self):
        css = open(os.path.join(ROOT, 'site', 'style.css')).read()
        rule = lambda selector: re.search(r'(?m)^' + re.escape(selector) + r'\s*\{([^}]*)\}', css)
        # The command blocks scroll inside their box (the apt commands made
        # the page as wide as they are).
        self.assertIn('overflow-x: auto', rule('pre').group(1))
        # The file table's cells are its own, not the comparison tables'
        # narrow centered ones (a 67 px column for the file names).
        cells = rule('table.dl td').group(1)
        self.assertIn('width: auto', cells)
        self.assertIn('text-align: start', cells)
        self.assertRegex(css, r'(?m)^td \{[^}]*width: 6\.5rem', 'the comparison tables keep theirs')


if __name__ == '__main__':
    unittest.main()

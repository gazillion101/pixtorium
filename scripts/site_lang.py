#!/usr/bin/env python3
"""W-34 to W-38: the site in several languages.

Every page exists once per language, at /<lang>/<page>/ (English at the
root, as it always was). The words come from site/i18n/<lang>.json (one
flat dictionary of messages, the English one being the source); the
layout comes from the page's code or template. This module holds what the
page builders share: the languages, the messages, and the head, header,
footer and language links every page has.

A message may hold a little inline HTML (b, i, em, code, a, br), which a
translation keeps; a message used as an attribute or in the head
({{@key}} in a template) is plain text. {version} and {date} in a message
are filled in by the page that has them.
"""
import html
import json
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
I18N = os.path.join(ROOT, 'site', 'i18n')
SRC = os.path.join(ROOT, 'site', '_src')
SITE = os.path.join(ROOT, 'build', 'site')
ORIGIN = 'https://pixtorium.com'

# tag (also the folder and the messages file), html lang, the language's
# own name (never translated: it is how a person finds their language),
# direction, Open Graph locale.
LANGS = [
    ('en', 'en', 'English', 'ltr', 'en_US'),
    ('es', 'es', 'Español', 'ltr', 'es_ES'),
    ('ru', 'ru', 'Русский', 'ltr', 'ru_RU'),
    ('fr', 'fr', 'Français', 'ltr', 'fr_FR'),
    ('de', 'de', 'Deutsch', 'ltr', 'de_DE'),
    ('it', 'it', 'Italiano', 'ltr', 'it_IT'),
    ('ar', 'ar', 'العربية', 'rtl', 'ar_AR'),
    ('zh', 'zh-Hans', '简体中文', 'ltr', 'zh_CN'),
    ('ja', 'ja', '日本語', 'ltr', 'ja_JP'),
]
TAGS = [l[0] for l in LANGS]
BY_TAG = {l[0]: l for l in LANGS}

# The pages that are not the landing page, as the topic pages' slugs.
TOPICS = ['free-photoshop-alternative', 'paint-with-any-effect', 'ai-agent-image-editor',
          'remove-background-offline', 'linux-image-editor', 'hdr-photo-editor', 'faq']

# W-14: the editor is reached from every page with where the link was.
SHOT_ALT = {'looks': 'shot.looks', 'background': 'shot.background', 'grading': 'shot.grading'}


def load(tag):
    path = os.path.join(I18N, f'{tag}.json')
    if not os.path.exists(path):
        return {}
    with open(path, encoding='utf-8') as f:
        return json.load(f)


_cache = {}


def messages(tag):
    """The messages of a language, English filling what is not translated
    yet (a test fails on any language that leaves one out)."""
    if tag not in _cache:
        _cache[tag] = {**load('en'), **load(tag)}
    return _cache[tag]


def clear_cache():
    _cache.clear()


def prefix(tag):
    return '/' if tag == 'en' else f'/{tag}/'


def path(tag, page=''):
    """The address of a page in a language: '' is the landing page, else
    'download', a topic's slug or 'release-notes'."""
    return prefix(tag) + (f'{page}/' if page else '')


def url(tag, page=''):
    return ORIGIN + path(tag, page)


def app(tag, source):
    """The editor's address from a page (W-14), with the page's language
    (W-39): the editor opens in it, whatever the browser's language is."""
    return f'/app/?from={source}' + ('' if tag == 'en' else f'&amp;lang={tag}')


def msg(tag, key, **kw):
    """A message, with {name} placeholders filled."""
    s = messages(tag)[key]
    for k, v in kw.items():
        s = s.replace('{' + k + '}', str(v))
    return s


def attr(s):
    """Text for an attribute: & < > and the double quote escaped."""
    return html.escape(s, quote=False).replace('"', '&quot;')


def text(tag, key, **kw):
    """A message as text for an attribute or the head."""
    return attr(msg(tag, key, **kw))


VAR = re.compile(r'\{\{([@$]?)([\w.\-]+)\}\}')


def fill(template, tag, variables=None):
    """A template with its {{key}} messages, {{@key}} plain messages and
    {{$name}} values from `variables` put in."""
    variables = variables or {}

    def sub(m):
        kind, key = m.groups()
        if kind == '$':
            return variables[key]
        s = messages(tag)[key]
        return attr(s) if kind == '@' else s

    return VAR.sub(sub, template)


def keys_used(template):
    """The message keys a template uses."""
    return {k for kind, k in VAR.findall(template) if kind != '$'}


def plain_keys(template):
    """The keys a template uses as plain text (attributes)."""
    return {k for kind, k in VAR.findall(template) if kind == '@'}


def switcher(tag, page, have):
    """Links to the same page in the other languages, each in its own name.
    A language without this page links to its landing page."""
    items = []
    for t, _, name, _, _ in LANGS:
        target = path(t, page) if t in have else path(t)
        cur = ' aria-current="true"' if t == tag else ''
        items.append(f'<li><a href="{target}" lang="{BY_TAG[t][1]}" hreflang="{BY_TAG[t][1]}"{cur}>{name}</a></li>')
    return '\n          '.join(items)


GLOBE = ('<svg class="globe" viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" focusable="false">'
         '<circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="1.6"/>'
         '<path d="M3 12h18M12 3c2.6 2.6 3.9 5.6 3.9 9s-1.3 6.4-3.9 9c-2.6-2.6-3.9-5.6-3.9-9s1.3-6.4 3.9-9z" '
         'fill="none" stroke="currentColor" stroke-width="1.6"/></svg>')


def header(tag, page, have, nav, source):
    """The top bar: the brand, the page's navigation (a list of (href,
    message key)), the language menu and the button into the editor."""
    links = ''.join(f'\n        <a href="{h}">{msg(tag, k)}</a>' for h, k in nav)
    here = BY_TAG[tag][2]
    return f'''  <header class="top">
    <div class="wrap bar">
      <a class="brand" href="{path(tag)}"><img src="/icon-64.png" alt="" width="28" height="28">Pixtorium</a>
      <nav aria-label="Main">{links}
        <details class="lang">
          <summary aria-label="{text(tag, 'lang.label')}">{GLOBE}<span>{here}</span></summary>
          <ul>
          {switcher(tag, page, have)}
          </ul>
        </details>
        <a class="btn small" href="{app(tag, source)}">{msg(tag, 'cta.open')}</a>
      </nav>
    </div>
  </header>
'''


def footer(tag, page, have, landing=False):
    """The foot: copyright, the guides, the language links (plain links, so
    a crawler finds every language from every page)."""
    guides = ' ·\n      '.join(f'<a href="{path(tag, s)}">{msg(tag, f"topic.{s}.nav")}</a>' for s in TOPICS)
    notes = f' <a href="/release-notes/">{msg(tag, "nav.notes")}</a>.'
    langs = ' · '.join(f'<a href="{path(t, page) if t in have else path(t)}" lang="{BY_TAG[t][1]}" '
                       f'hreflang="{BY_TAG[t][1]}">{BY_TAG[t][2]}</a>' for t in TAGS)
    photos = (f'    <p class="muted small">{msg(tag, "foot.photos")}</p>\n' if landing else '')
    return f'''  <footer class="wrap foot">
    <p class="maker"><b>Pixtorium</b></p>
    <p>{msg(tag, 'foot.copy')}{notes}</p>
    <p class="guides">{msg(tag, 'foot.more')} {guides}</p>
    <p class="langs" role="navigation" aria-label="{text(tag, 'lang.label')}">{langs}</p>
{photos}  </footer>
'''


def head(tag, page, have, title, description, keywords, og_title=None, og_description=None,
         twitter_title=None, twitter_description=None, alt=None, ld=None, robots=None, extra_keywords=''):
    """A page's head (W-31, W-34): title, description, keywords, canonical
    address, the other languages, link previews."""
    lang = BY_TAG[tag]
    me = url(tag, page)
    e = attr
    out = [
        '<meta charset="utf-8">',
        '<meta name="viewport" content="width=device-width, initial-scale=1">',
        f'<title>{html.escape(title)}</title>',
        f'<meta name="description" content="{e(description)}">',
        f'<meta name="keywords" content="{e(keywords)}">',
    ]
    if robots:
        out.append(f'<meta name="robots" content="{robots}">')
    out += [
        '<meta name="color-scheme" content="light dark">',
        f'<link rel="canonical" href="{me}">',
    ]
    # W-45: every language of the page, and the default for the rest.
    for t in have:
        out.append(f'<link rel="alternate" hreflang="{BY_TAG[t][1]}" href="{url(t, page)}">')
    if 'en' in have:
        out.append(f'<link rel="alternate" hreflang="x-default" href="{url("en", page)}">')
    ot = og_title or title
    od = og_description or description
    out += [
        '<meta property="og:type" content="website">',
        '<meta property="og:site_name" content="Pixtorium">',
        f'<meta property="og:locale" content="{lang[4]}">',
    ]
    out += [f'<meta property="og:locale:alternate" content="{BY_TAG[t][4]}">' for t in have if t != tag]
    out += [
        f'<meta property="og:title" content="{e(ot)}">',
        f'<meta property="og:description" content="{e(od)}">',
        f'<meta property="og:url" content="{me}">',
        f'<meta property="og:image" content="{ORIGIN}/img/og.jpg">',
        '<meta property="og:image:width" content="1200">',
        '<meta property="og:image:height" content="630">',
    ]
    if alt:
        out.append(f'<meta property="og:image:alt" content="{e(alt)}">')
    out += [
        '<meta name="twitter:card" content="summary_large_image">',
        f'<meta name="twitter:title" content="{e(twitter_title or ot)}">',
        f'<meta name="twitter:description" content="{e(twitter_description or od)}">',
        f'<meta name="twitter:image" content="{ORIGIN}/img/og.jpg">',
    ]
    if alt:
        out.append(f'<meta name="twitter:image:alt" content="{e(alt)}">')
    if ld:
        out.append('<!-- W-31: what search engines read about the app (a data block; no script runs). -->')
        # One block for each kind of data (the app, then the questions).
        for block in (ld if isinstance(ld, list) else [ld]):
            out.append('<script type="application/ld+json">\n' + json.dumps(block, ensure_ascii=False, indent=2) + '\n</script>')
    out += [
        '<link rel="icon" href="/icon-32.png" sizes="32x32">',
        '<link rel="apple-touch-icon" href="/icon-180.png">',
        '<link rel="stylesheet" href="/style.css">',
        '<script src="/lang.js" defer></script>',
        '<script src="/compare.js" defer></script>',
    ]
    return '<head>\n  ' + '\n  '.join(out) + '\n</head>\n'


def compare(tag, over, under, alt_key, left_key, right_key, size=(1620, 1080)):
    """Two pictures to compare (site/compare.js): `over` shows to the left of
    the line, `under` to its right; the slider is an <input type="range"> so
    the keyboard works; without the script they stay split at the middle.
    The picture below is never clipped or transformed (a browser would show
    an HDR picture without its HDR then); the labels sit on the physical left
    and right whatever the page's direction."""
    w, h = size
    return (f'<div class="compare">\n'
            f'        <img class="under" src="{under}" width="{w}" height="{h}" loading="lazy" alt="{text(tag, alt_key)}">\n'
            f'        <img class="over" src="{over}" width="{w}" height="{h}" loading="lazy" alt="">\n'
            f'        <span class="tag l">{msg(tag, left_key)}</span><span class="tag r">{msg(tag, right_key)}</span>\n'
            f'        <input type="range" min="0" max="100" value="50" aria-label="{text(tag, "topic.hdr-photo-editor.demo.drag")}">\n'
            f'        <span class="cut" aria-hidden="true"></span>\n'
            f'      </div>')


def document(tag, head_html, body_html):
    lang = BY_TAG[tag]
    return (f'<!DOCTYPE html>\n<html lang="{lang[1]}" dir="{lang[3]}">\n{head_html}'
            f'<body>\n{body_html}</body>\n</html>\n')


def write(site, tag, page, content):
    folder = os.path.join(site, tag if tag != 'en' else '', page)
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, 'index.html'), 'w', encoding='utf-8') as f:
        f.write(content)


def have_all():
    return list(TAGS)

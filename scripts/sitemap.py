#!/usr/bin/env python3
"""W-30, W-45: build/site/sitemap.xml from the pages the build made: every
<page>/index.html except the editor's (W-31 keeps it out of search), in
every language it exists in, each with the other languages as alternates
and the date its source last changed in git."""
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import site_lang as L  # noqa: E402

ROOT = L.ROOT
SITE = L.SITE
LEFT_OUT = {'app'}


def changed(paths):
    """The date the latest of `paths` last changed in git (YYYY-MM-DD), or None."""
    r = subprocess.run(['git', 'log', '-1', '--format=%cs', '--'] + paths,
                       capture_output=True, text=True, cwd=ROOT)
    return r.stdout.strip() or None


def sources(page, tag):
    """What a page is made from."""
    own = f'site/i18n/{tag}.json'
    if page == '':
        return ['site/_src/index.html', own]
    if page == 'download':
        return ['deploy/downloads.json', own]
    if page == 'licenses':
        return ['assets/licenses/models.json', 'NOTICE']
    if page == 'release-notes':
        return ['CHANGELOG.md']
    return ['scripts/topic_pages.py', own]


def pages(site=SITE):
    """{page: [languages that have it]}: '' is the landing page."""
    found = {}
    for tag in L.TAGS:
        base = site if tag == 'en' else os.path.join(site, tag)
        if not os.path.isdir(base):
            continue
        if os.path.isfile(os.path.join(base, 'index.html')):
            found.setdefault('', []).append(tag)
        for name in sorted(os.listdir(base)):
            if name in LEFT_OUT or (tag == 'en' and name in L.TAGS):
                continue
            if os.path.isfile(os.path.join(base, name, 'index.html')):
                found.setdefault(name, []).append(tag)
    return found


def sitemap(site=SITE):
    rows = []
    for page, tags in pages(site).items():
        for tag in tags:
            day = changed(sources(page, tag))
            alt = ''
            if len(tags) > 1:
                alt = ''.join(f'\n    <xhtml:link rel="alternate" hreflang="{L.BY_TAG[t][1]}" href="{L.url(t, page)}"/>'
                              for t in tags)
                if 'en' in tags:
                    alt += f'\n    <xhtml:link rel="alternate" hreflang="x-default" href="{L.url("en", page)}"/>'
            rows.append(f'  <url>\n    <loc>{L.url(tag, page)}</loc>'
                        + (f'\n    <lastmod>{day}</lastmod>' if day else '') + alt + '\n  </url>\n')
    return ('<?xml version="1.0" encoding="UTF-8"?>\n'
            '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" '
            'xmlns:xhtml="http://www.w3.org/1999/xhtml">\n' + ''.join(rows) + '</urlset>\n')


def main():
    with open(os.path.join(SITE, 'sitemap.xml'), 'w', encoding='utf-8') as f:
        f.write(sitemap())


if __name__ == '__main__':
    sys.exit(main())

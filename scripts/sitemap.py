#!/usr/bin/env python3
"""W-30: build/site/sitemap.xml from the pages the build made: every
<page>/index.html except the editor's (W-31 keeps it out of search), each
with the date its source last changed in git."""
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SITE = os.path.join(ROOT, 'build', 'site')
# Where each page comes from; topic pages (W-32) from scripts/topic_pages.py.
SOURCES = {
    '/': 'site/index.html',
    '/download/': 'deploy/downloads.json',
    '/release-notes/': 'CHANGELOG.md',
}
LEFT_OUT = {'/app/'}


def changed(path):
    """The date `path` last changed in git (YYYY-MM-DD), or None."""
    r = subprocess.run(['git', 'log', '-1', '--format=%cs', '--', path],
                       capture_output=True, text=True, cwd=ROOT)
    return r.stdout.strip() or None


def pages(site=SITE):
    found = ['/']
    for name in sorted(os.listdir(site)):
        if os.path.isfile(os.path.join(site, name, 'index.html')):
            found.append(f'/{name}/')
    return [p for p in found if p not in LEFT_OUT]


def sitemap(site=SITE):
    rows = []
    for p in pages(site):
        day = changed(SOURCES.get(p, 'scripts/topic_pages.py'))
        rows.append(f'  <url><loc>https://pixtorium.com{p}</loc>'
                    + (f'<lastmod>{day}</lastmod>' if day else '') + '</url>\n')
    return ('<?xml version="1.0" encoding="UTF-8"?>\n'
            '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
            + ''.join(rows) + '</urlset>\n')


def main():
    with open(os.path.join(SITE, 'sitemap.xml'), 'w') as f:
        f.write(sitemap())


if __name__ == '__main__':
    sys.exit(main())

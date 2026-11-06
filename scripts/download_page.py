#!/usr/bin/env python3
"""D-7, W-34: build/site/download/index.html (and one per language) from
deploy/downloads.json (written by scripts/publish_downloads.sh); without the
list, no download page (and the landing page says "coming soon"). D-13:
build/site/release-notes/index.html from CHANGELOG.md, always, in English
(the notes are written once; every language links to it)."""
import html
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import repos as repos_text  # noqa: E402
import site_lang as L  # noqa: E402

ROOT = L.ROOT
SITE = L.SITE
LIST = os.path.join(ROOT, 'deploy', 'downloads.json')

# W-31: words every page can be found by, besides its own (English).
COMMON_KEYWORDS = ('Pixtorium, image editor, photo editor, free image editor, AI image editor, '
                   'Photoshop alternative, Windows, macOS, Linux')

# system, heading (a product name, the same everywhere), note message.
GROUPS = [('windows', 'Windows', 'dl.windows.note'),
          ('macos', 'macOS', 'dl.macos.note'),
          ('linux', 'Linux', 'dl.linux.note')]


# D-16 to D-18: the commands of the package channels (the same in every
# language).
APT = '''sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://pixtorium.com/downloads/apt/pixtorium.gpg | sudo tee /etc/apt/keyrings/pixtorium.gpg >/dev/null
echo "deb [signed-by=/etc/apt/keyrings/pixtorium.gpg] https://pixtorium.com/downloads/apt stable main" | sudo tee /etc/apt/sources.list.d/pixtorium.list
sudo apt update && sudo apt install pixtorium'''
DNF = '''sudo curl -fsSL https://pixtorium.com/downloads/rpm/pixtorium.repo -o /etc/yum.repos.d/pixtorium.repo
sudo dnf install pixtorium'''
PACMAN = repos_text.pacman_setup()
BREW = 'brew install --cask gazillion101/tap/pixtorium'


def entry_html(body):
    """A changelog entry's lead lines and its bullet points, as HTML."""
    lead, items = [], []
    for line in body.strip().splitlines():
        if line.startswith('- '):
            items.append(f'        <li>{html.escape(line[2:].strip())}</li>')
        elif line.strip() and not items:
            lead.append(html.escape(line.strip()))
    return lead, items


def whats_new(tag, version):
    """D-11: the version's entry in CHANGELOG.md (in English: it is written
    once), under a heading in the page's language ('' if none)."""
    path = os.path.join(ROOT, 'CHANGELOG.md')
    if not os.path.exists(path):
        return ''
    t = open(path, encoding='utf-8').read()
    m = re.search(rf'^## {re.escape(version)} — (\S+)\n(.*?)(?=^## |\Z)', t, re.M | re.S)
    if not m:
        return ''
    lead, items = entry_html(m.group(2))
    intro = f'      <p>{" ".join(lead)}</p>\n' if lead else ''
    return (f'    <section class="wrap">\n      <h2>{html.escape(L.msg(tag, "dl.whatsnew", version=version))}</h2>\n'
            f'      <div lang="en" dir="ltr">\n'
            f'      <p class="muted">{html.escape(m.group(1))}</p>\n{intro}'
            f'      <ul>\n' + '\n'.join(items) + '\n      </ul>\n      </div>\n    </section>\n')


def size(n):
    return f'{n / 1048576:.0f} MB'


def release_notes(site=SITE):
    """D-13: every version's entry of CHANGELOG.md, newest first."""
    tag = 'en'
    t = open(os.path.join(ROOT, 'CHANGELOG.md'), encoding='utf-8').read()
    out = []
    for m in re.finditer(r'^## (\S+) — (\S+)\n(.*?)(?=^## |\Z)', t, re.M | re.S):
        version, date, body = m.groups()
        lead, items = entry_html(body)
        out.append(f'    <section class="wrap" id="v{html.escape(version)}">\n'
                   f'      <h2>{html.escape(version)}</h2>\n      <p class="muted">{html.escape(date)}</p>\n'
                   + (f'      <p>{" ".join(lead)}</p>\n' if lead else '')
                   + '      <ul>\n' + '\n'.join(items) + '\n      </ul>\n    </section>\n')
    have = ['en']
    head = L.head(tag, 'release-notes', have, 'Pixtorium release notes',
                  'What is new in each version of Pixtorium, the free image editor you can talk to (open beta): new effects, frames, AI tools and fixes.',
                  'release notes, changelog, what is new, ' + COMMON_KEYWORDS)
    main = ('  <main>\n    <section class="hero wrap">\n      <p class="badge">Open beta</p>\n'
            '      <h1>Release notes</h1>\n      <p class="lead">What is new in each version. '
            '<a href="/download/">Download the latest</a>.</p>\n    </section>\n'
            + ''.join(out) + '  </main>\n')
    nav = [('/', 'nav.home'), ('/release-notes/', 'nav.notes')]
    page = L.document(tag, head, L.header(tag, 'release-notes', have, nav, 'notes') + main
                      + L.footer(tag, 'release-notes', have))
    L.write(site, tag, 'release-notes', page)


def signed(d, system):
    """D-5: every file of the system is recorded as signed (D-22); a list
    without the record is from before signing and counts as unsigned."""
    files = [x for x in d['files'] if x['system'] == system]
    return bool(files) and all(x.get('signed') for x in files)


def first_start(tag, d):
    """The paragraph saying which systems ask before the first start: both,
    one, or none (then nothing)."""
    unsigned = [s for s in ('windows', 'macos') if not signed(d, s)]
    if not unsigned:
        return ''
    key = 'dl.first.p' if len(unsigned) == 2 else f'dl.first.p.{unsigned[0]}'
    return f'      <p>{L.msg(tag, key)}</p>\n'


def download(tag, d):
    m = lambda k, **kw: L.msg(tag, k, **kw)
    v = html.escape(d['version'])
    rows = []
    for key, title, note in GROUPS:
        files = [x for x in d['files'] if x['system'] == key]
        if not files:
            continue
        rows.append(f'      <h3>{title}</h3>\n      <p class="muted">{html.escape(m(note))}</p>\n'
                    '      <table class="dl">\n')
        for x in files:
            name = html.escape(x['name'])
            rows.append(f'        <tr><td><a class="btn small" href="/downloads/{name}">'
                        f'{html.escape(x["label"])}</a></td><td>{name}</td>'
                        f'<td class="muted">{size(x["size"])}</td>'
                        f'<td class="sha"><code>{x["sha256"]}</code></td></tr>\n')
        rows.append('      </table>\n')
    first = f'''    <section class="wrap">
      <h2>{m('dl.first.h')}</h2>
{first_start(tag, d)}      <ul>
        <li>{m('dl.first.windows.signed' if signed(d, 'windows') else 'dl.first.windows')}</li>
        <li>{m('dl.first.macos.signed' if signed(d, 'macos') else 'dl.first.macos')}</li>
        <li>{m('dl.first.linux', version=v)}</li>
      </ul>
      <p class="muted">{m('dl.first.note')}</p>
    </section>
'''
    cli = f'''    <section class="wrap">
      <h2>{m('dl.cli.h')}</h2>
      <p>{m('dl.cli.p')}</p>
      <h3>Ubuntu, Debian</h3>
      <pre dir="ltr"><code>{html.escape(APT)}</code></pre>
      <h3>Fedora, RHEL</h3>
      <pre dir="ltr"><code>{html.escape(DNF)}</code></pre>
      <h3>Arch Linux</h3>
      <pre dir="ltr"><code>{html.escape(PACMAN)}</code></pre>
      <h3>macOS</h3>
      <pre dir="ltr"><code>{html.escape(BREW)}</code></pre>
    </section>
'''
    have = L.have_all()
    head = L.head(tag, 'download', have, m('dl.title'), m('dl.description', version=d['version']), m('dl.keywords'))
    main = f'''  <main>
    <section class="hero wrap">
      <p class="badge">{m('dl.badge', version=v)}</p>
      <h1>{m('dl.h1')}</h1>
      <p class="lead">{m('dl.lead')}</p>
    </section>
    <section class="wrap">
{"".join(rows)}    </section>
{whats_new(tag, d['version'])}{cli}{first}  </main>
'''
    nav = [(L.path(tag), 'nav.home'), ('/release-notes/', 'nav.notes')]
    return L.document(tag, head, L.header(tag, 'download', have, nav, 'download') + main
                      + L.footer(tag, 'download', have))


def main(site=SITE):
    release_notes(site)
    if not os.path.exists(LIST):
        return
    with open(LIST) as f:
        d = json.load(f)
    for tag in L.TAGS:
        L.write(site, tag, 'download', download(tag, d))


if __name__ == '__main__':
    sys.exit(main())

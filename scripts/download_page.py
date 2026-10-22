#!/usr/bin/env python3
"""D-7: build/site/download/index.html from deploy/downloads.json (written by
scripts/publish_downloads.sh), and the landing page's "coming soon" line
turned into a link to it; without the list, no download page. D-13:
build/site/release-notes/index.html from CHANGELOG.md, always."""
import html
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SITE = os.path.join(ROOT, 'build', 'site')
LIST = os.path.join(ROOT, 'deploy', 'downloads.json')

GROUPS = [
    ('windows', 'Windows', 'Windows 10 and 11. Choose ARM64 for a Snapdragon or other ARM laptop, x64 for the rest.'),
    ('macos', 'macOS', 'macOS 12 or later, on Apple Silicon (M1 and later). Not yet for Intel Macs.'),
    ('linux', 'Linux', 'x86-64. The .deb for Ubuntu 20.04+, Debian 11+ and their kin; the .rpm for Fedora, RHEL 8+ and openSUSE.'),
]

NOTES = '''
    <section class="wrap">
      <h2>Opening it the first time</h2>
      <p>These builds are not yet signed, so your system asks before the first start.</p>
      <ul>
        <li><b>Windows:</b> if SmartScreen says “Windows protected your PC”, choose
          <i>More info</i>, then <i>Run anyway</i>. The installer needs no administrator.</li>
        <li><b>macOS:</b> open the disk image and drag Pixtorium to Applications. The first
          time you open it, macOS refuses; open <i>System Settings › Privacy &amp; Security</i>,
          choose <i>Open Anyway</i> next to Pixtorium, and confirm.</li>
        <li><b>Linux:</b> install with your package manager, for example
          <code>sudo apt install ./pixtorium_VERSION_amd64.deb</code> or
          <code>sudo dnf install ./pixtorium-VERSION-1.x86_64.rpm</code>.</li>
      </ul>
      <p class="muted">The on-device AI downloads its model the first time you use it.
        On Linux, the built-in assistant model needs Ubuntu 22.04, Debian 12, Fedora 37 or
        later; on older systems, connect the assistant to Ollama or your own key.</p>
    </section>
'''


def whats_new(version):
    """D-11: the version's entry in CHANGELOG.md, as HTML ('' if none)."""
    import re
    path = os.path.join(ROOT, 'CHANGELOG.md')
    if not os.path.exists(path):
        return ''
    t = open(path).read()
    m = re.search(rf'^## {re.escape(version)} — (\S+)\n(.*?)(?=^## |\Z)', t, re.M | re.S)
    if not m:
        return ''
    lead, items = [], []
    for line in m.group(2).strip().splitlines():
        if line.startswith('- '):
            items.append(f'        <li>{html.escape(line[2:].strip())}</li>')
        elif line.strip() and not items:
            lead.append(html.escape(line.strip()))
    intro = f'      <p>{" ".join(lead)}</p>\n' if lead else ''
    return (f'    <section class="wrap">\n      <h2>What’s new in {html.escape(version)}</h2>\n'
            f'      <p class="muted">{html.escape(m.group(1))}</p>\n{intro}'
            f'      <ul>\n' + '\n'.join(items) + '\n      </ul>\n    </section>\n')


def size(n):
    return f'{n / 1048576:.0f} MB'


HEAD = '''<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>TITLE</title>
  <meta name="description" content="DESCRIPTION">
  <meta name="keywords" content="KEYWORDS">
  <meta name="color-scheme" content="light dark">
  <link rel="canonical" href="URL">
  <meta property="og:type" content="website">
  <meta property="og:site_name" content="Pixtorium">
  <meta property="og:title" content="TITLE">
  <meta property="og:description" content="DESCRIPTION">
  <meta property="og:url" content="URL">
  <meta property="og:image" content="https://pixtorium.com/img/og.jpg">
  <meta property="og:image:width" content="1200">
  <meta property="og:image:height" content="630">
  <meta name="twitter:card" content="summary_large_image">
  <meta name="twitter:title" content="TITLE">
  <meta name="twitter:description" content="DESCRIPTION">
  <meta name="twitter:image" content="https://pixtorium.com/img/og.jpg">
  <link rel="icon" href="/icon-32.png" sizes="32x32">
  <link rel="apple-touch-icon" href="/icon-180.png">
  <link rel="stylesheet" href="/style.css">
</head>
<body>
  <header class="top">
    <div class="wrap bar">
      <a class="brand" href="/"><img src="/icon-64.png" alt="" width="28" height="28">Pixtorium</a>
      <nav aria-label="Main">
        <a href="/">Home</a>
        <a href="/release-notes/">Release notes</a>
        <a class="btn small" href="/app/?from=FROM">Open the editor</a>
      </nav>
    </div>
  </header>
'''

FOOT = '''  <footer class="wrap foot">
    <p class="maker"><b>Pixtorium</b></p>
    <p>© 2026 Igor Plotnikov Pixtorium is in open beta: expect rough edges,
      and keep copies of anything precious.</p>
  </footer>
</body>
</html>
'''


# W-25: words every page can be found by, besides its own.
KEYWORDS = ('Pixtorium, image editor, photo editor, free image editor, AI image editor, '
            'Photoshop alternative, Windows, macOS, Linux')


def head(title, description, source, path, keywords=''):
    """A page's head: W-25's title, description, keywords, canonical address
    and link previews."""
    words = f'{keywords}, {KEYWORDS}' if keywords else KEYWORDS
    return (HEAD.replace('TITLE', html.escape(title))
            .replace('DESCRIPTION', html.escape(description))
            .replace('KEYWORDS', html.escape(words))
            .replace('URL', f'https://pixtorium.com{path}').replace('FROM', source))


def release_notes():
    """D-13: every version's entry of CHANGELOG.md, newest first."""
    import re
    t = open(os.path.join(ROOT, 'CHANGELOG.md')).read()
    out = []
    for m in re.finditer(r'^## (\S+) — (\S+)\n(.*?)(?=^## |\Z)', t, re.M | re.S):
        version, date, body = m.groups()
        lead, items = [], []
        for line in body.strip().splitlines():
            if line.startswith('- '):
                items.append(f'        <li>{html.escape(line[2:].strip())}</li>')
            elif line.strip() and not items:
                lead.append(html.escape(line.strip()))
        out.append(f'    <section class="wrap" id="v{html.escape(version)}">\n'
                   f'      <h2>{html.escape(version)}</h2>\n      <p class="muted">{html.escape(date)}</p>\n'
                   + (f'      <p>{" ".join(lead)}</p>\n' if lead else '')
                   + '      <ul>\n' + '\n'.join(items) + '\n      </ul>\n    </section>\n')
    page = (head('Pixtorium release notes', 'What is new in each version of Pixtorium, the free image editor you can talk to (open beta): new effects, frames, AI tools and fixes.', 'notes',
                 '/release-notes/', 'release notes, changelog, what is new')
            + '  <main>\n    <section class="hero wrap">\n      <p class="badge">Open beta</p>\n'
            '      <h1>Release notes</h1>\n      <p class="lead">What is new in each version. '
            '<a href="/download/">Download the latest</a>.</p>\n    </section>\n'
            + ''.join(out) + '  </main>\n' + FOOT)
    os.makedirs(os.path.join(SITE, 'release-notes'), exist_ok=True)
    with open(os.path.join(SITE, 'release-notes', 'index.html'), 'w') as f:
        f.write(page)


def main():
    release_notes()
    if not os.path.exists(LIST):
        return
    with open(LIST) as f:
        d = json.load(f)
    v = html.escape(d['version'])
    rows = []
    for key, title, note in GROUPS:
        files = [x for x in d['files'] if x['system'] == key]
        if not files:
            continue
        rows.append(f'      <h3>{title}</h3>\n      <p class="muted">{html.escape(note)}</p>\n'
                    '      <table class="dl">\n')
        for x in files:
            name = html.escape(x['name'])
            rows.append(f'        <tr><td><a class="btn small" href="/downloads/{name}">'
                        f'{html.escape(x["label"])}</a></td><td>{name}</td>'
                        f'<td class="muted">{size(x["size"])}</td>'
                        f'<td class="sha"><code>{x["sha256"]}</code></td></tr>\n')
        rows.append('      </table>\n')
    page = head('Download Pixtorium for Windows, macOS and Linux',
                f'Download Pixtorium {d["version"]}, the image editor you can talk to, for Windows (x64 and ARM64), macOS (Apple Silicon) and Linux (.deb and .rpm). On-device AI and an MCP server for AI agents. Open beta.',
                'download', '/download/',
                'download, image editor download, photo editor for Windows, photo editor for Mac, '
                'image editor for Linux, deb, rpm, Windows ARM64, Apple Silicon') + f'''  <main>
    <section class="hero wrap">
      <p class="badge">Open beta · version {v}</p>
      <h1>Download Pixtorium</h1>
      <p class="lead">The desktop app adds the on-device AI and the connection for
        your AI agents. It is in open beta: expect rough edges, and keep copies of
        pictures that matter.</p>
    </section>
    <section class="wrap">
{"".join(rows)}    </section>
{whats_new(d['version'])}{NOTES.replace("VERSION", v)}  </main>
''' + FOOT
    os.makedirs(os.path.join(SITE, 'download'), exist_ok=True)
    with open(os.path.join(SITE, 'download', 'index.html'), 'w') as f:
        f.write(page)
    index = os.path.join(SITE, 'index.html')
    with open(index) as f:
        t = f.read()
    old = '<span class="muted">Desktop app for Windows, macOS and Linux: coming soon</span>'
    assert old in t, 'the landing page lost its downloads line'
    t = t.replace(old, '<a class="btn ghost" href="/download/">Download for Windows, macOS or Linux</a>')
    with open(index, 'w') as f:
        f.write(t)


if __name__ == '__main__':
    sys.exit(main())

#!/usr/bin/env python3
"""ML-3: build/site/licenses/index.html: the models the app downloads (from
assets/licenses/models.json), the NOTICE, and the texts of the licenses of
the fonts and icons that ship with the editor. English only: a license page
is a reference."""
import html
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import site_lang as L  # noqa: E402

ROOT = L.ROOT
MODELS = os.path.join(ROOT, 'assets', 'licenses', 'models.json')


def models():
    with open(MODELS, encoding='utf-8') as f:
        return json.load(f)


def esc(s):
    return html.escape(s, quote=True)


def page(texts):
    """`texts`: the names of the license files shipped beside the page."""
    rows = ''.join(
        f'          <tr><th scope="row">{esc(m["name"])}</th><td>{esc(m["use"])}</td>'
        f'<td>{esc(m["license"])}</td><td>{esc(m["by"])}</td>'
        f'<td><a href="{esc(m["link"])}" rel="noopener">source</a></td></tr>\n'
        for m in models())
    files = ''.join(f'        <li><a href="/licenses/{esc(t)}">{esc(t)}</a></li>\n' for t in texts)
    head = ('<head>\n  <meta charset="utf-8">\n  <meta name="viewport" content="width=device-width, initial-scale=1">\n'
            '  <title>Licenses and credits · Pixtorium</title>\n'
            '  <meta name="description" content="The models, libraries, fonts and icons Pixtorium uses, with their licenses.">\n'
            '  <link rel="canonical" href="https://pixtorium.com/licenses/">\n'
            '  <meta name="color-scheme" content="light dark">\n'
            '  <link rel="icon" href="/icon-32.png" sizes="32x32">\n  <link rel="stylesheet" href="/style.css">\n</head>\n')
    body = ('  <header class="top">\n    <div class="wrap bar">\n'
            '      <a class="brand" href="/"><img src="/icon-64.png" alt="" width="28" height="28">Pixtorium</a>\n'
            '    </div>\n  </header>\n  <main>\n    <section class="wrap">\n'
            '      <h1>Licenses and credits</h1>\n'
            '      <p class="lead">Pixtorium is built on the work of others. Each model below is downloaded by the app from its publisher the first time you use the feature it belongs to, and runs on your computer. Your pictures are not sent anywhere to use them.</p>\n'
            '      <h2>Models</h2>\n      <div class="table-scroll">\n        <table>\n'
            '          <thead><tr><th scope="col">Model</th><th scope="col">Used for</th><th scope="col">License</th><th scope="col">By</th><th scope="col">Link</th></tr></thead>\n'
            f'          <tbody>\n{rows}          </tbody>\n        </table>\n      </div>\n'
            '      <h2>Everything else</h2>\n'
            '      <p>The program, its fonts, icons and libraries, with their licenses, are listed in <a href="/licenses/NOTICE.txt">NOTICE</a>. The full license texts of the fonts and icons:</p>\n'
            f'      <ul>\n{files}      </ul>\n    </section>\n  </main>\n')
    return L.document('en', head, body)


def main(site=L.SITE):
    folder = os.path.join(site, 'licenses')
    texts = sorted(f for f in os.listdir(folder) if f.endswith('.txt') and f != 'NOTICE.txt')
    with open(os.path.join(folder, 'index.html'), 'w', encoding='utf-8') as f:
        f.write(page(texts))


if __name__ == '__main__':
    sys.exit(main())

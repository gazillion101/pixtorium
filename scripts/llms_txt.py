#!/usr/bin/env python3
"""W-40: /llms.txt, the site in plain text for language models and the tools
that read pages for them (the llms.txt convention: a title, a summary, links
with a line each, then the facts). It is built from the English messages the
pages are built from, so it says what the pages say and no more."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import landing_page  # noqa: E402
import site_lang as L  # noqa: E402


def text(downloads=True):
    m = lambda k: landing_page.plain(L.msg('en', k))
    lines = [
        '# Pixtorium',
        '',
        f'> {m("site.description")}',
        '',
        m('ld.description'),
        '',
        f'Price: {m("ld.offer")}',
        '',
        '## Pages',
        '',
        f'- [Home]({L.url("en")}): what Pixtorium is, what it does, how it compares, questions',
    ]
    for slug in L.TOPICS:
        lines.append(f'- [{m(f"topic.{slug}.nav")}]({L.url("en", slug)}): {m(f"topic.{slug}.description")}')
    if downloads:
        lines.append(f'- [Download]({L.url("en", "download")}): the installers and the packages for each system')
    lines += [
        f'- [Release notes]({L.url("en", "release-notes")}): what changed in each version',
        '',
        '## Questions and answers',
    ]
    for q, a in landing_page.questions('en'):
        lines += ['', f'### {q}', '', a]
    lines.append('')
    return '\n'.join(lines)


def main(site=L.SITE):
    with open(os.path.join(site, 'llms.txt'), 'w', encoding='utf-8') as f:
        f.write(text())


if __name__ == '__main__':
    sys.exit(main())

#!/usr/bin/env python3
"""The site's messages (W-34): status, the next ones to translate, applying
translations with checks, and a check of everything.

  site_i18n.py status TAG
  site_i18n.py todo TAG [--max N] [--skip N] [--out FILE]
  site_i18n.py apply TAG FILE     FILE is a JSON object {key: translation}
  site_i18n.py check [TAG ...]    every language (or these) against English

A translation keeps the English message's {placeholders}, inline HTML tags
(the same tags, the same links) and, for a plain-text message (a page
title, a description, an attribute, a keyword list), has no HTML at all.
"""
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import site_lang as L  # noqa: E402

PLACEHOLDER = re.compile(r'\{(\w+)\}')
TAG = re.compile(r'<\s*/?\s*([a-zA-Z0-9]+)')
HREF = re.compile(r'href="([^"]*)"')

# Messages that are plain text: used in the head, in attributes, or written
# as text and escaped (a topic page's bullets and paragraphs).
PLAIN_PREFIXES = ('site.', 'og.', 'twitter.', 'ld.', 'topic.', 'shot.', 'dl.title', 'dl.description',
                  'dl.keywords', 'nf.description', 'lang.')
# ... except the topic page's navigation labels and the like, which are
# plain too; the exceptions are the few messages with inline HTML.
HTML_KEYS = set()


def is_plain(key):
    return key.startswith(PLAIN_PREFIXES) or key in L_plain_attrs()


_attrs = None


def L_plain_attrs():
    """Keys the landing template uses as attributes."""
    global _attrs
    if _attrs is None:
        t = open(os.path.join(L.SRC, 'index.html'), encoding='utf-8').read()
        _attrs = L.plain_keys(t)
    return _attrs


def problems(tag, key, en, tr):
    """What is wrong with a translation of `en` (a list of sentences)."""
    out = []
    if not tr.strip():
        return ['empty']
    if sorted(PLACEHOLDER.findall(en)) != sorted(PLACEHOLDER.findall(tr)):
        out.append(f'placeholders {sorted(PLACEHOLDER.findall(tr))}, the English {sorted(PLACEHOLDER.findall(en))}')
    if '{{' in tr or '}}' in tr:
        out.append('template braces')
    if is_plain(key):
        for ch in '<>&':
            if ch in tr and ch not in en:
                out.append(f'"{ch}" in a plain-text message (write it without)')
    else:
        if sorted(t.lower() for t in TAG.findall(en)) != sorted(t.lower() for t in TAG.findall(tr)):
            out.append(f'tags {sorted(TAG.findall(tr))}, the English {sorted(TAG.findall(en))}')
        if HREF.findall(en) != HREF.findall(tr):
            out.append(f'links {HREF.findall(tr)}, the English {HREF.findall(en)}')
    if key == 'site.title' or key.endswith('.title') and key.startswith('topic.'):
        if len(tr) > 100:
            out.append(f'a title of {len(tr)} characters (search engines cut it near 60; at most 100)')
    if key.endswith('description') and len(tr) > 330:
        out.append(f'a description of {len(tr)} characters (search engines show about 160; at most 330)')
    if key.endswith('keywords') and tr.count(',') + tr.count('，') + tr.count('、') < 5:
        out.append('keywords: a list of at least 6, separated by commas')
    return out


def load(tag):
    return L.load(tag)


def cmd_status(tag):
    en, mine = load('en'), load(tag)
    done = sum(1 for k in en if k in mine)
    print(f'{tag}: {done} of {len(en)} messages translated')


def hint(key):
    """A short note on what a message is, from its key."""
    if key == 'site.title':
        return 'the landing page title as search results show it; write it the way people in this language search'
    if key.endswith('.title') and key.startswith('topic.'):
        return 'this page title as search results show it; the search phrase people of this language use for this need'
    if key.endswith('description'):
        return 'the snippet search results show (about 160 characters is ideal, never over 330); say what the page answers'
    if key.endswith('keywords'):
        return 'comma separated search words and phrases people of this language would type (not a translation word for word)'
    if key.startswith('og.') or key.startswith('twitter.'):
        return 'link preview text (plain text)'
    if key.startswith('shot.') or key.endswith('.alt'):
        return 'alt text describing the screenshot (plain text)'
    if key.startswith('nav.'):
        return 'a short link in the top bar'
    if key.startswith('topic.') and key.endswith('.nav'):
        return 'a link label to that page (short)'
    if key.startswith('cmp.'):
        return 'a cell in the comparison table (short)'
    return ''


def cmd_todo(tag, count, skip, out):
    en, mine = load('en'), load(tag)
    todo = [k for k in en if k not in mine][skip:skip + count]
    items = [{'key': k, 'en': en[k], 'plain': is_plain(k), 'note': hint(k)} for k in todo]
    text = json.dumps(items, ensure_ascii=False, indent=1)
    if out:
        with open(out, 'w', encoding='utf-8') as f:
            f.write(text)
        print(f'{len(items)} messages in {out}')
    else:
        print(text)


def cmd_apply(tag, file):
    en, mine = load('en'), load(tag)
    with open(file, encoding='utf-8') as f:
        new = json.load(f)
    bad = []
    for k, v in new.items():
        if k not in en:
            bad.append(f'{k}: not a message')
            continue
        for p in problems(tag, k, en[k], v):
            bad.append(f'{k}: {p}')
    if bad:
        print('nothing written; refused:')
        for b in bad[:40]:
            print(' -', b)
        sys.exit(1)
    mine.update(new)
    ordered = {k: mine[k] for k in en if k in mine}
    with open(os.path.join(L.I18N, f'{tag}.json'), 'w', encoding='utf-8') as f:
        json.dump(ordered, f, ensure_ascii=False, indent=1)
        f.write('\n')
    print(f'{len(new)} translations written to {tag}.json')


def check(tags=None):
    """Everything wrong with the languages' files, as a list of lines."""
    en = load('en')
    out = []
    for tag in tags or [t for t in L.TAGS if t != 'en']:
        mine = load(tag)
        for k in en:
            if k not in mine:
                out.append(f'{tag}: missing {k}')
        for k, v in mine.items():
            if k not in en:
                out.append(f'{tag}: {k} is not a message')
                continue
            for p in problems(tag, k, en[k], v):
                out.append(f'{tag}: {k}: {p}')
    return out


def main(argv):
    if len(argv) >= 3 and argv[1] == 'status':
        return cmd_status(argv[2])
    if len(argv) >= 3 and argv[1] == 'todo':
        count, skip, out, a = 100, 0, None, argv[3:]
        while a:
            if a[0] == '--max':
                count = int(a[1])
            elif a[0] == '--skip':
                skip = int(a[1])
            elif a[0] == '--out':
                out = a[1]
            a = a[2:]
        return cmd_todo(argv[2], count, skip, out)
    if len(argv) == 4 and argv[1] == 'apply':
        return cmd_apply(argv[2], argv[3])
    if len(argv) >= 2 and argv[1] == 'check':
        lines = check(argv[2:] or None)
        print('\n'.join(lines) if lines else 'ok')
        return 1 if lines else 0
    print(__doc__)
    return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv))

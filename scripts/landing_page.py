#!/usr/bin/env python3
"""W-1, W-34: the landing page in every language (build/site/index.html,
build/site/<lang>/index.html) from site/_src/index.html and the messages in
site/i18n/, and the page for a missing address (W-33)."""
import html
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import site_lang as L  # noqa: E402

LIST = os.path.join(L.ROOT, 'deploy', 'downloads.json')

NAV = [('#features', 'nav.features'), ('#hdr', 'nav.hdr'), ('#agents', 'nav.agents'), ('#pricing', 'nav.pricing'),
       ('#compare', 'nav.compare'), ('#faq', 'nav.faq'), ('#about', 'nav.about')]


def ld(tag):
    """W-31: the app as structured data, in the page's language."""
    return {
        '@context': 'https://schema.org',
        '@type': 'SoftwareApplication',
        'name': 'Pixtorium',
        'url': L.url(tag),
        'inLanguage': L.BY_TAG[tag][1],
        'description': L.msg(tag, 'ld.description'),
        'applicationCategory': 'MultimediaApplication',
        'applicationSubCategory': 'Image editor',
        'operatingSystem': 'Web browser, Windows 10, Windows 11, macOS 12 or later, Linux',
        'downloadUrl': f'{L.ORIGIN}/download/' if tag == 'en' else L.url(tag, 'download'),
        'screenshot': f'{L.ORIGIN}/img/looks-2000.webp',
        'image': f'{L.ORIGIN}/img/og.jpg',
        'author': {'@type': 'Person', 'name': 'Igor Plotnikov'},
        'publisher': {'@type': 'Person', 'name': 'Igor Plotnikov'},
        'offers': {'@type': 'Offer', 'price': '0', 'priceCurrency': 'USD',
                   'description': L.msg(tag, 'ld.offer')},
    }


def plain(s):
    """A message as plain text: no tags, the entities read, one line."""
    return re.sub(r'\s+', ' ', html.unescape(re.sub(r'<[^>]+>', ' ', s))).strip()


def questions(tag):
    """The page's questions and answers as plain text, in the page's order:
    each <details> of the FAQ section in the template, its summary the
    question and its other messages (paragraphs and bullet points) the answer."""
    template = open(os.path.join(L.SRC, 'index.html'), encoding='utf-8').read()
    faq = template[template.index('id="faq"'):template.index('id="about"')]
    out = []
    for block in re.findall(r'<details.*?</details>', faq, re.S):
        keys = re.findall(r'\{\{([\w.\-]+)\}\}', block)
        question = next(k for k in keys if k.endswith('.s'))
        answer = ' '.join(plain(L.msg(tag, k)) for k in keys if k != question)
        out.append((plain(L.msg(tag, question)), answer))
    return out


def faq_ld(tag):
    """W-31: the Questions section as structured data (a FAQPage), so a
    search engine or an assistant reads the questions and their answers."""
    return {
        '@context': 'https://schema.org',
        '@type': 'FAQPage',
        'inLanguage': L.BY_TAG[tag][1],
        'mainEntity': [{'@type': 'Question', 'name': q,
                        'acceptedAnswer': {'@type': 'Answer', 'text': a}}
                       for q, a in questions(tag)],
    }


def landing(tag, downloads):
    have = L.have_all()
    template = open(os.path.join(L.SRC, 'index.html'), encoding='utf-8').read()
    if downloads:
        dl = f'<a class="btn ghost" href="{L.path(tag, "download")}">{L.msg(tag, "cta.download")}</a>'
    else:
        dl = f'<span class="muted">{L.msg(tag, "hero.soon")}</span>'
    main = L.fill(template, tag, {'downloads': dl, 'app_hero': L.app(tag, 'hero'),
                                 'app_pricing': L.app(tag, 'pricing'),
                                 'hdr_page': L.path(tag, 'hdr-photo-editor'),
                                 'faq_page': L.path(tag, 'faq'),
                                 'hdr_compare': L.compare(tag, '/img/hdr-sdr.jpg', '/img/hdr-photo.jpg',
                                                          'topic.hdr-photo-editor.demo.alt',
                                                          'topic.hdr-photo-editor.demo.left',
                                                          'topic.hdr-photo-editor.demo.right')})
    m = lambda k: L.msg(tag, k)
    head = L.head(tag, '', have, m('site.title'), m('site.description'), m('site.keywords'),
                  og_title=m('og.title'), og_description=m('og.description'),
                  twitter_description=m('twitter.description'), alt=m('og.alt'), ld=[ld(tag), faq_ld(tag)])
    body = (L.header(tag, '', have, NAV, 'nav') + '\n  ' + main + '\n\n'
            + L.footer(tag, '', have, landing=True))
    return L.document(tag, head, body)


def not_found():
    """W-33: one page for every missing address, so it speaks every
    language: the heading in each, the English first."""
    tag = 'en'
    blocks = []
    for t in L.TAGS:
        lang = L.BY_TAG[t]
        blocks.append(f'''    <section class="hero wrap" lang="{lang[1]}" dir="{lang[3]}">
      <h1>{L.msg(t, 'nf.title')}</h1>
      <p class="lead">{L.msg(t, 'nf.lead')}</p>
      <div class="cta">
        <a class="btn" href="{L.path(t)}">{L.msg(t, 'nf.home')}</a>
        <a class="btn" href="{L.app(t, '404')}">{L.msg(t, 'cta.open')}</a>
      </div>
    </section>
''')
    head = ('<head>\n  <meta charset="utf-8">\n  <meta name="viewport" content="width=device-width, initial-scale=1">\n'
            f'  <title>{L.text(tag, "nf.title")} · Pixtorium</title>\n'
            f'  <meta name="description" content="{L.text(tag, "nf.description")}">\n'
            '  <meta name="robots" content="noindex, follow">\n  <meta name="color-scheme" content="light dark">\n'
            '  <link rel="icon" href="/icon-32.png" sizes="32x32">\n  <link rel="stylesheet" href="/style.css">\n</head>\n')
    body = ('  <header class="top">\n    <div class="wrap bar">\n'
            '      <a class="brand" href="/"><img src="/icon-64.png" alt="" width="28" height="28">Pixtorium</a>\n'
            '    </div>\n  </header>\n  <main>\n' + ''.join(blocks) + '  </main>\n')
    return L.document(tag, head, body)


def main(site=L.SITE):
    downloads = os.path.exists(LIST)
    for tag in L.TAGS:
        L.write(site, tag, '', landing(tag, downloads))
    with open(os.path.join(site, '404.html'), 'w', encoding='utf-8') as f:
        f.write(not_found())


if __name__ == '__main__':
    sys.exit(main())

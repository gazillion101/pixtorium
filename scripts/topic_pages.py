#!/usr/bin/env python3
"""W-32, W-34: pages for what people search for (build/site/<slug>/index.html
and build/site/<lang>/<slug>/index.html), each answering one search with what
Pixtorium does, a screenshot and a way in; linked from each other and from
the landing page's footer. The text is in site/i18n/<lang>.json, as
topic.<slug>.title, .description, .keywords, .h1, .lead, and per section
.s<N>.h with .s<N>.p1 (one paragraph) or .s<N>.i1, .i2 … (bullet points)."""
import html
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import site_lang as L  # noqa: E402

# The screenshot each page shows (the HDR page shows its own comparison
# instead, W-42).
SHOTS = {
    'free-photoshop-alternative': 'looks',
    'paint-with-any-effect': 'looks',
    'ai-agent-image-editor': 'grading',
    'remove-background-offline': 'background',
    'linux-image-editor': 'looks',
    'hdr-photo-editor': None,
    # The questions people ask: a page of questions and answers, no picture.
    'faq': None,
}
assert list(SHOTS) == L.TOPICS


def sections(slug, tag='en'):
    """The page's sections: (heading key, [(kind, key)]) in order, from the
    English messages' keys (a test makes every language have the same)."""
    pat = re.compile(rf'^topic\.{re.escape(slug)}\.s(\d+)\.(h|p\d+|i\d+)$')
    found = {}
    for k in L.messages(tag):
        m = pat.match(k)
        if m:
            found.setdefault(int(m.group(1)), []).append((m.group(2), k))
    out = []
    for n in sorted(found):
        keys = dict(found[n])
        items = sorted((int(re.sub(r'\D', '', c)), c[0], k) for c, k in found[n] if c != 'h')
        out.append((keys['h'], [(kind, k) for _, kind, k in items]))
    return out


def demo(tag, slug):
    """A topic's picture to look at, where it has one: the HDR page's
    comparison to drag (site/compare.js; made by examples/hdr_site_images.rs),
    the Ultra HDR photo under the same picture without its HDR light."""
    if slug == 'paint-with-any-effect':
        # W-44: a photo and the same photo painted with Stroke painting
        # (site/img/paint-*.jpg, made by examples/paint_site_images.rs).
        k = f'topic.{slug}.demo.'
        t = lambda key: html.escape(L.msg(tag, k + key))
        screen = L.compare(tag, '/img/paint-after.jpg', '/img/paint-before.jpg', k + 'alt', k + 'left', k + 'right',
                           size=(1200, 899))
        return f'''    <section class="wrap paint-demo">
      <h2>{t('h')}</h2>
      {screen}
      <p>{t('p1')}</p>
      <p class="credit">{t('credit')}</p>
    </section>
'''
    if slug != 'hdr-photo-editor':
        return ''
    k = f'topic.{slug}.demo.'
    t = lambda key: html.escape(L.msg(tag, k + key))
    screen = L.compare(tag, '/img/hdr-sdr.jpg', '/img/hdr-photo.jpg', k + 'alt', k + 'left', k + 'right')
    return f'''    <section class="wrap hdr-demo">
      <h2>{t('hdr.h')}</h2>
      {screen}
      <p>{t('p1')}</p>
      <p class="hdr-yes">{t('yes')}</p>
      <p class="hdr-no">{t('no')}</p>
      <p>{t('room')}</p>
      <p>{t('where')}</p>
      <p class="credit">{t('credit')}</p>
    </section>
'''


def page(tag, slug):
    m = lambda k: L.msg(tag, k)
    t = lambda k: html.escape(L.msg(tag, k))
    k = f'topic.{slug}.'
    shot = SHOTS[slug]
    body = []
    for h, items in sections(slug):
        body.append(f'    <section class="wrap">\n      <h2>{t(h)}</h2>\n')
        if len(items) == 1 and items[0][0] == 'p':
            body.append(f'      <p>{t(items[0][1])}</p>\n')
        else:
            body.append('      <ul>\n' + ''.join(f'        <li>{t(key)}</li>\n' for _, key in items) + '      </ul>\n')
        body.append('    </section>\n')
    more = ''.join(f'        <li><a href="{L.path(tag, s)}">{m(f"topic.{s}.nav")}</a></li>\n'
                   for s in L.TOPICS if s != slug)
    have = L.have_all()
    title = f'{L.msg(tag, k + "title")} {m("topic.title_suffix")}'
    ld = None
    if slug == 'faq':
        # The questions as structured data (a FAQPage), as the landing page's.
        plain = lambda x: re.sub(r'\s+', ' ', re.sub(r'<[^>]+>', '', x)).strip()
        ld = [{'@context': 'https://schema.org', '@type': 'FAQPage', 'inLanguage': L.BY_TAG[tag][1],
               'mainEntity': [{'@type': 'Question', 'name': plain(L.msg(tag, h)),
                               'acceptedAnswer': {'@type': 'Answer',
                                                  'text': ' '.join(plain(L.msg(tag, key)) for _, key in items)}}
                              for h, items in sections(slug)]}]
    head = L.head(tag, slug, have, title, m(k + 'description'), m(k + 'keywords'), ld=ld)
    figure = f'''      <figure class="shot">
        <img src="/img/{shot}-2000.webp"
             srcset="/img/{shot}-1000.webp 1000w, /img/{shot}-2000.webp 2000w"
             sizes="(max-width: 1180px) 100vw, 1140px"
             width="2000" height="1134" alt="{L.text(tag, f'shot.{shot}.alt')}">
      </figure>
''' if shot else ''
    main = f'''  <main>
    <section class="hero wrap">
      <p class="badge">{m('topic.badge')}</p>
      <h1>{t(k + 'h1')}</h1>
      <p class="lead">{t(k + 'lead')}</p>
      <p><a class="btn" href="{L.app(tag, f'topic-{slug}')}">{m('cta.open')}</a>
        <a class="btn ghost" href="{L.path(tag, 'download')}">{m('cta.download')}</a></p>
{figure}    </section>
{demo(tag, slug)}{"".join(body)}    <section class="wrap">
      <h2>{m('topic.more')}</h2>
      <ul>
        <li><a href="{L.path(tag)}">{m('topic.home')}</a></li>
{more}      </ul>
    </section>
  </main>
'''
    nav = [(L.path(tag), 'nav.home'), ('/release-notes/', 'nav.notes')]
    return L.document(tag, head, L.header(tag, slug, have, nav, f'topic-{slug}') + main
                      + L.footer(tag, slug, have))


def main(site=L.SITE):
    for tag in L.TAGS:
        for slug in L.TOPICS:
            L.write(site, tag, slug, page(tag, slug))


if __name__ == '__main__':
    sys.exit(main())

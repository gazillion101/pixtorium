#!/usr/bin/env python3
"""W-26: pages for what people search for (build/site/<slug>/index.html),
each answering one search with what Pixtorium does, a screenshot and a way
in; linked from each other and from the landing page's footer."""
import html
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from download_page import FOOT, SITE, head  # noqa: E402

SHOTS = {
    'looks': ('looks', 'Pixtorium with a mountain landscape open and the Looks gallery showing the photo in a dozen styles: Vivid, Golden hour, Cinematic, Noir and more.'),
    'background': ('background', 'A profile portrait with its background removed, shown on a transparent checkerboard, and the Layers panel showing the layer\'s mask.'),
    'grading': ('grading', 'A photo being color graded in Pixtorium, with the adjustment\'s live preview.'),
}

# (slug, title, description, keywords, heading, lead, shot, sections)
# sections: (heading, paragraphs or a list of bullet points)
PAGES = [
    ('free-photoshop-alternative',
     'A free Photoshop alternative, in your browser or on your desktop',
     'Pixtorium is a free alternative to Photoshop: layers and masks, real photo adjustments, retouching, a few hundred effects and on-device AI. Opens PSD files with their layers. No account, no subscription; Windows, Mac, Linux and the web.',
     'free Photoshop alternative, Photoshop alternative, Photopea alternative, GIMP alternative, free photo editor, online photo editor, PSD editor, open PSD files, no subscription',
     'A free Photoshop alternative',
     'Pixtorium does the everyday work you would open Photoshop for: layers, masks, real photo adjustments, retouching and cut-outs, without the bloat and the learning curve. It is free in your browser with no account, it is not a Photoshop clone, and you can ask it for an edit in plain words.',
     'looks',
     [('What you get, free',
       ['Pixel, text and adjustment layers with masks, opacity and blend modes.',
        'Photoshop (PSD) files open with their layers, masks, shapes, fills and layer styles; anything approximated is named.',
        'Light, Levels, Curves, white balance, clarity, color grading and one-click looks, in a floating-point, linear-light pipeline.',
        'Retouching: the healing brush, red eye removal, dust and scratch removal.',
        'A few hundred filters and artistic effects, and you can paint any of them with the brush.',
        'Every step in History, ready to undo.']),
      ('How it differs from Photoshop',
       ['No subscription: the web editor is free; the desktop app will be a single purchase.',
        'No account: open the editor and start; your pictures stay on your computer.',
        'Ask in plain words, "make it warmer" or "crop to a square", and watch the assistant use the same tools you have.',
        'Runs on Linux as well as Windows and Mac, and in any modern browser.']),
      ('Simpler on purpose',
       ['Photoshop has grown over decades into a tool you have to study. Pixtorium is not trying to match it feature for feature: it does the work most people open an editor for (photos, cut-outs, creative effects) with nothing to learn first, and when you are not sure how, you just ask.'])]),
    ('paint-with-any-effect',
     'Paint with any filter or effect, exactly where you want it',
     'In Pixtorium the brush paints any of a few hundred effects: blur, sharpen, oil paint, watercolor, rain on glass, a swirl, a mosaic. Choose the brush, choose an effect, and paint it onto your photo. Free in your browser.',
     'paint with filters, paint effects, effect brush, filter brush, selective filter, oil paint effect, watercolor effect, artistic effects, photo effects, painterly effects',
     'Paint with any effect',
     'Most editors apply a filter to the whole picture, then make you mask it. In Pixtorium any effect is a brush: choose the Brush, choose a command from the menus, and paint the effect exactly where you want it.',
     'looks',
     [('What you can paint',
       ['Blur, sharpening, dodge and burn, for retouching by hand.',
        'Artistic effects: oil paint and gouache that respect the edges, watercolor that bleeds, impressionist and pointillist strokes.',
        'Distortions: rain on glass, swirls, pond ripples, reflections.',
        'Textures and tiles: mosaic, craquelure, slate.',
        'Color: any adjustment or look, a stroke at a time.']),
      ('How it works',
       ['Pick the Brush tool, then pick any command from Adjust, Filters, Enhance or Effects. The command\'s settings open in the panel; the brush paints its result onto the picture, with the size, hardness and strength you set. Every stroke can be undone.']),
      ('Where it comes from',
       ['Painting with effects goes back to the creative editors of the 90s, which Pixtorium is rooted in. It is rebuilt here for today\'s screens and pictures, alongside layers and real photo adjustments.'])]),
    ('ai-agent-image-editor',
     'An image editor your AI agent can drive (MCP)',
     'Pixtorium has a built-in MCP server: Claude Code, Codex, Claude Desktop or any MCP client can open your pictures, look at them, select, apply a few hundred operations, and save, while you watch every step in History. Local, on 127.0.0.1 only.',
     'MCP image editor, MCP server, image editing MCP, Claude Code image editing, Codex image editing, Claude Desktop, AI agent image editor, agentic image editing, automate photo editing, batch photo editing',
     'An image editor your AI agent can drive',
     'Pixtorium speaks MCP, the open protocol AI agents use for tools. Turn on Agents in the desktop app and an agent you already use works on the images you have open, step by step, while you watch, and every step can be undone.',
     'grading',
     [('What an agent can do',
       ['Open pictures, and look at them: it receives the image.',
        'Select: rectangles, the subject, an object it names.',
        'Apply any of a few hundred operations: adjustments, filters, artistic effects, frames, looks.',
        'Work with layers, undo and redo, and save or export.',
        'Longer jobs: "open these forty photos, straighten them and export them for the web".']),
      ('Connect it',
       ['Claude Code: claude mcp add -s user --transport http pixtorium http://127.0.0.1:8737/mcp',
        'Codex: codex mcp add pixtorium --url http://127.0.0.1:8737/mcp',
        'Claude Desktop: Agents › Add to Claude Desktop, one click.']),
      ('Private by design',
       ['The server listens on this computer only; nothing is exposed to the internet. The on-device models (subject selection, background and object removal, lens blur, enlarging) run on your computer, and the same History you see records what the agent did.'])]),
    ('remove-background-offline',
     'Remove a photo\'s background on your own computer, free',
     'Remove the background from a photo in one click with an AI model that runs on your own computer: nothing is uploaded. Pixtorium also removes objects, selects subjects and enlarges with on-device AI. Free download for Windows, Mac and Linux.',
     'remove background, background remover, remove background offline, remove background without uploading, AI background removal, cut out subject, transparent background, remove object from photo, private background remover',
     'Remove a background, offline',
     'Most background removers upload your photo to a server. Pixtorium\'s desktop app does it on your own computer, with an AI model that never sends anything anywhere: one click, and the subject is cut out on a layer with a mask you can refine.',
     'background',
     [('One click, then refine',
       ['Select subject or Remove background finds the subject and cuts it out.',
        'The result is a layer with a mask: refine the edge with a brush, or bring the background back at any time.',
        'Export it with a transparent background (PNG), or keep working on it in layers.']),
      ('More on-device AI',
       ['Remove object: select something, and it is filled in with what was behind it.',
        'Object selection: click an object and it is selected.',
        'Lens blur: add depth of field from the scene\'s depth.',
        'Enlarge (AI): upscale with sharp detail.']),
      ('What runs where',
       ['These models run in the desktop app (Windows, Mac, Linux); each downloads once, the first time you use it. The browser version has the rest of the editor, free, with no account; Select sky, Refine edge and batch processing are desktop-only for now too.'])]),
    ('linux-image-editor',
     'A modern image editor for Linux, with on-device AI',
     'Pixtorium is an image editor for Linux with native .deb and .rpm packages: layers, real photo adjustments, artistic effects you can paint with, on-device AI background and object removal, and an MCP server for AI agents. Ubuntu, Debian, Fedora, RHEL, openSUSE.',
     'Linux image editor, Linux photo editor, image editor for Ubuntu, image editor for Fedora, Photoshop for Linux, Photoshop alternative Linux, GIMP alternative, deb, rpm, AI image editor Linux',
     'An image editor for Linux',
     'Pixtorium runs natively on Linux, with the same features as on Windows and Mac: layers, real photo adjustments, a few hundred effects, and AI that runs on your own machine. It is not a Photoshop clone; it has a character of its own.',
     'looks',
     [('Install',
       ['A .deb for Ubuntu 20.04, Debian 11 and later, and an .rpm for Fedora, RHEL 8 and openSUSE (x86-64).',
        'It installs to /opt/pixtorium, with a menu entry, and pixtorium and pixtorium-mcp on the PATH.',
        'Or use it in the browser, free, with nothing to install.']),
      ('What it does',
       ['Layers with masks and blend modes; opens Photoshop (PSD) files with their layers.',
        'Real photo adjustments and one-click looks.',
        'On-device AI: remove backgrounds and objects, select subjects, enlarge.',
        'Ask for edits in plain words, with the built-in model, Ollama, LM Studio or llama.cpp, or your own key.',
        'An MCP server for AI agents, on 127.0.0.1 only.']),
      ('Good to know',
       ['Pixtorium is proprietary, not open source, and in open beta. The built-in assistant model needs Ubuntu 22.04, Debian 12, Fedora 37 or later; on older systems the assistant can use Ollama or a key.'])]),
]


def page(slug, title, description, keywords, h1, lead, shot, sections):
    name, alt = SHOTS[shot]
    body = []
    for heading, items in sections:
        body.append(f'    <section class="wrap">\n      <h2>{html.escape(heading)}</h2>\n')
        if len(items) == 1:
            body.append(f'      <p>{html.escape(items[0])}</p>\n')
        else:
            body.append('      <ul>\n' + ''.join(f'        <li>{html.escape(i)}</li>\n' for i in items) + '      </ul>\n')
        body.append('    </section>\n')
    more = ''.join(f'        <li><a href="/{s}/">{html.escape(h)}</a></li>\n'
                   for s, _, _, _, h, *_ in PAGES if s != slug)
    return (head(f'{title} | Pixtorium', description, f'topic-{slug}', f'/{slug}/', keywords)
            + f'''  <main>
    <section class="hero wrap">
      <p class="badge">Open beta · free in your browser</p>
      <h1>{html.escape(h1)}</h1>
      <p class="lead">{html.escape(lead)}</p>
      <p><a class="btn" href="/app/?from=topic-{slug}">Open the editor</a>
        <a class="btn ghost" href="/download/">Download for Windows, macOS or Linux</a></p>
      <figure class="shot">
        <img src="/img/{name}-2000.webp"
             srcset="/img/{name}-1000.webp 1000w, /img/{name}-2000.webp 2000w"
             sizes="(max-width: 1180px) 100vw, 1140px"
             width="2000" height="1134" alt="{html.escape(alt)}">
      </figure>
    </section>
{"".join(body)}    <section class="wrap">
      <h2>More about Pixtorium</h2>
      <ul>
        <li><a href="/">Pixtorium, the image editor you can talk to</a></li>
{more}      </ul>
    </section>
  </main>
''' + FOOT)


def main():
    for p in PAGES:
        os.makedirs(os.path.join(SITE, p[0]), exist_ok=True)
        with open(os.path.join(SITE, p[0], 'index.html'), 'w') as f:
            f.write(page(*p))


if __name__ == '__main__':
    sys.exit(main())

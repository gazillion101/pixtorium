# The website: pixtorium.com

Status: **done** (product owner, 2026-10-09: "we do need to have a decent
landing page. Host the app on /app/"; S3 chosen for hosting). Outside the
formal spec.

## Pages

- **W-1** `https://pixtorium.com/` is a landing page; `www.pixtorium.com`
  redirects to it. `http://` redirects to `https://`.
- **W-2** `https://pixtorium.com/app/` is the editor (the web build).
  `/app` without the slash goes to `/app/`.
- **W-3** The landing page says, truthfully and only about what exists:
  what Pixtorium is (an approachable, AI-native image editor); its main
  abilities (layers and PSD, photo adjustments and looks, retouching,
  on-device AI, asking in words, agents over MCP); that it is in open beta;
  what runs in the browser and what needs the desktop app (the on-device
  AI and the agents' connection are desktop-only today); privacy (images
  stay on your computer; no account); the web editor is free (said firmly, owner 2026-10-14: no account, no
  subscription, no trial), the desktop app a single purchase, never a
  subscription. One call
  to action: **Open the editor** (`/app/`). Desktop downloads are listed
  as coming soon until there are releases.
- **W-4** Real screenshots of the editor, made with photos whose license
  allows it (CC0 or public domain; credited on the page).
- **W-5** It names its lineage once, in About (owner, 2026-10-22): it is
  ideologically rooted in its predecessor, a popular image editor of the
  90s that Igor Plotnikov, Pixtorium's author, helped develop early in
  his career, linked to that
  editor's GitHub repository; the predecessor's company and other authors
  are not named. Copyright:
  "© 2026 Igor Plotnikov" (owner, 2026-12-28: the program is open source
  under Apache-2.0 and names no company), in the footer;
  the same line in the About box and the installers. Otherwise the page does
  not name or link a company: no "by …" tag next to the logo, no company link. One contact, the issues page of the public repository
  (github.com/gazillion101/pixtorium/issues), stays (owner, 2026-12-28; no mail address); it takes bug
  reports and ideas, and the page says individual help is a paid service
  (owner, 2026-12-28: support has to cost money).
- **W-6** Fast and plain: one HTML page, its own CSS, no scripts beyond a
  few lines of our own, no third-party requests (fonts, analytics,
  trackers). Works on phones (no horizontal scroll at 360 px, on every
  page: the download page's command blocks scroll inside their box, and
  its file table keeps its own cells, not the comparison tables' narrow
  centered ones; the page scrolled sideways by the width of the apt
  commands at every size, and on a phone the file names stood in a 67 px
  column, `the_download_page_fits_a_phone`), in light
  and dark mode, with readable contrast and alt text on every image.
  The navigation's anchor links jump to their section without animation
  (owner, 2026-10-13: in one browser profile the animated scroll was cut
  short and the links seemed dead), leaving room for the sticky header.

## Hosting

- **W-7** AWS: a private S3 bucket behind CloudFront (Origin Access
  Control), an ACM certificate for `pixtorium.com` and `www`, Route 53
  alias records. A CloudFront function maps directory URLs to their
  `index.html`, adds the `/app/` slash, and redirects `www`.
- **W-8** Security headers on every response: HSTS, `nosniff`,
  `Referrer-Policy: strict-origin-when-cross-origin`, frame embedding
  denied, and a Content-Security-Policy: scripts only from the site itself
  (plus WebAssembly), network requests only to the site, the assistant providers'
  APIs (Anthropic, OpenAI, Google, OpenRouter, DeepSeek, Alibaba, Moonshot,
  Z.ai) and a local assistant server; no inline scripts (the web
  build's start-up script is moved into a file). This keeps ST-9's promise
  that nothing else on the page can read a key kept in the browser.
- **W-9** `.wasm` is served as `application/wasm`; the content-hashed
  files of the app are cached for a year, the HTML is revalidated on each
  visit.
- **W-10** Deploys with `scripts/deploy.sh` from a developer's computer
  (changed 2026-10-11: Actions minutes ran out; the GitHub workflow is now
  manual-only). Before, from GitHub Actions on each push to `main`: build the
  web app with `/app/` as its base, the landing page, sync to S3 with
  `--delete`, invalidate CloudFront. AWS access through GitHub's OIDC (a
  role that may only write that bucket and invalidate that distribution),
  no long-lived keys.

## Visitor statistics (owner's request, 2026-10-11)

Who came and who opened the editor, from our own server logs: no scripts,
no cookies, no third party, nothing that can read an API key (storage.md
ST-9). Google Analytics and similar tools were considered and set aside for
that reason.

- **W-12 Logs.** CloudFront writes standard access logs to a private S3
  bucket (`pixtorium-logs-<account>`), kept 90 days, then deleted. Public
  access to the bucket stays blocked.
- **W-13 The privacy text is true.** The About section says the site sets no
  cookies and runs no analytics scripts, and that the web server keeps
  standard access logs (IP address, page, browser, referrer) for 90 days to
  count visits.
- **W-14 Where people click.** Every "Open the editor" link says where it
  is: `/app/?from=nav`, `?from=hero`, `?from=pricing` (the query changes
  nothing the visitor sees). Links from elsewhere may add `?ref=` or
  `utm_source=`, which the report shows.
- **W-15 The report.** `scripts/stats.py` reads the logs and produces a
  readable report (text, and a self-contained `build/stats.html`) for a
  period (default 30 days): visitors and page views per day; where they came
  from (referrer sites, `ref`/`utm_source`); desktop or phone, browser,
  system; rough place (the CloudFront location that served them); the
  funnel: landing visitors, who opened `/app/` and from which link, and who
  actually loaded the editor (its WebAssembly). Bots and crawlers are left
  out; `--exclude-ip` leaves out your own visits. Visitors are counted by a
  per-day hash of IP and browser that is never written to the report. A
  parser that is unit-tested on sample log lines.
- **W-16 Starting says what is happening.** The editor never sits on a
  black screen or an endless "Loading": while it downloads, the page shows
  how much has arrived ("Downloading Pixtorium… 2.1 of 14 MB"). When
  nothing arrives for 20 seconds it says the network may be blocking the
  download (some networks cut long downloads from foreign servers) and
  suggests another connection (mobile data) or a VPN, with Reload. When
  the editor has downloaded but has not started 25 seconds later, the page
  reloads once with `?webgl`; if that does not start either, it says
  Pixtorium could not start in this browser, with the browser and its
  graphics (WebGPU, WebGL 2) named, so a screenshot tells what failed.
  `/app/?webgl` uses WebGL only (no WebGPU), for browsers whose WebGPU
  hangs or crashes. Start errors appear in that message, never only in the
  console.
  The fallback reloads to `?webgl` itself, not `?webgl=`.

- **W-27 Downloads (owner's request, 2026-10-22).** The report counts the
  installers downloaded, from the same logs: a download counts once one
  visitor has received 95 % of the file that day (ranges add up), so
  stopped downloads and range retries do not inflate it. Per system
  (Windows x64, Windows ARM64, macOS, Linux .deb and .rpm), per file, per
  day, and where it was started: the download page, another page of the
  site, or the site (or ref tag) that linked to the file.
- **W-28 Countries.** Visitors and downloads per country, looked up on the
  computer that runs the report in DB-IP's free IP-to-country table
  (downloaded once a month to `~/.cache/pixtorium`; credited in the
  report, CC BY 4.0). No address leaves that computer or reaches the
  report.

- **W-29 The dashboard.** `scripts/stats.py --json DIR` also writes the
  report as small tables (totals, per day, countries, where visitors came
  from, which link opened the editor, downloads by system and by where they
  started, visitors' systems): counts only, no addresses. They feed a
  private dashboard for the owner on claude.ai ("Pixtorium visitors");
  refreshing it is running the script and attaching the new tables.

- **W-30 Search engines (owner's request, 2026-10-22).** The site is
  verified in Google Search Console by its file at the root
  (`google82f294a88e936e74.html`, as Google issued it). `robots.txt` lets
  every crawler in and names `sitemap.xml`, which the build makes
  (`scripts/sitemap.py`) from the pages it built: every page but the
  editor (W-31), each with the date its source last changed.

- **W-31 What search engines and link previews read (owner, 2026-10-22).**
  Every page has a title and a description written for searching (what
  the page answers, with the words people search with), keywords, a
  canonical address (so `?ref=` links count as the same page), and link
  previews (`og:` and `twitter:` tags with a 1200 × 630 JPEG,
  `img/og.jpg`, which every site shows). The landing page describes the app
  as structured data (schema.org `SoftwareApplication`, a JSON-LD data
  block: no script runs, W-8 holds). The editor (`/app/`) is kept out of
  search results (`noindex, follow`): it has nothing to read, and searches
  should land on the landing page.
- **W-32 Pages for what people search for (owner, 2026-10-22).** One page
  per search Pixtorium answers, built by `scripts/topic_pages.py`: a free
  Photoshop alternative, painting with any effect, an image editor an AI
  agent can drive (MCP), removing a background offline, an image editor
  for Linux, an editor for HDR photos (2026-11-02: opening an iPhone's or
  an Android phone's HDR photo with its HDR light, editing above white,
  saving an Ultra HDR JPEG; it says only what Pixtorium does, with no
  claim about other editors, and names what is not done yet, which from the
  release that has F-23 to F-28 is: AVIF in the browser editor, and HDR
  screens on Windows and Linux). Each has a heading and text answering that search, a
  screenshot (the HDR page shows its comparison, W-42, instead), the editor
  and the download, and links to the others; the
  landing page's footer links them all, and the sitemap lists them. They
  say only what the app does now (open beta, the desktop app free until it
  is sold).
- **W-42 The HDR page shows the difference (owner, 2026-11-03).** The HDR
  page has one picture to drag (`site/compare.js`; the slider is an
  `<input type="range">`, so the keyboard and screen readers work, and
  without the script the pictures stay split at the middle), made by
  `examples/hdr_site_images.rs` from the HDR sample (Poly Haven, CC0,
  credited): the Ultra HDR photo itself under the same picture without its
  HDR light, the line moving between them (the owner's M4 MacBook Air shows
  it; a picture made 3 stops darker, tried first to show a difference on any
  screen, was taken out at his word). With it: what to look for; what it
  means when the screen's own report (`@media (dynamic-range: high)`, no
  script) says HDR but nothing looks brighter (the browser does not show HDR
  photos yet); that how much brighter depends on the screen and on its
  brightness setting (the lower the brightness, the more room above white;
  a laptop screen has little); and where it works: Safari 26 or later on a
  Mac, iPhone or iPad, and Chrome or Edge 116 or later on a Mac or Windows
  PC, each on an HDR-capable screen; Firefox shows the plain picture for
  now. The HDR picture is never rounded, clipped or transformed (some
  browsers then show it without its HDR). Labels sit on the picture's
  physical left and right, also on the Arabic page. The claims about
  browsers are the ones the vendors' own notes and the standards' pages
  support, re-checked before each release (WebKit's Safari 26 notes;
  Chrome's and Edge's version 116; Firefox's open request). All eight
  languages. The text describes the release that has F-23 to F-28.
- **W-43 The landing page has an HDR section (owner, 2026-11-03: "I don't
  see anything related to HDR on the site").** Between "See it before you
  commit" and the agents section, in the page's language: a heading, two
  sentences (open an HDR photo with its highlights above white, edit it
  there, save a file that looks right on every screen; drag the line: on an
  HDR screen the city's lights shine brighter on the right), a link to the
  HDR page (W-32, W-42) and the comparison of W-42 with its two labels. The
  navigation has an entry for it. All eight languages.

## Questions (owner's request, 2026-10-13)

- **W-17 The two kinds of model are explained.** A **Questions** section
  (linked from the navigation) answers, in plain words and only with what
  exists: that the assistant uses two kinds of model, a *chat model* that
  reads the request, looks at the picture, decides and uses the editor's
  tools, and a *picture model* that paints when something is to be added
  or replaced (docs/requirements/assistant.md); that only the first is
  needed to ask in words, and that the generative commands (Generative
  fill, Generative expand, New from a description; AS-88) need only the
  second; where both are set (Assistant tab › model
  settings: the provider and key for chat, **Pictures** below it); the
  choices for each (chat: Automatic on the desktop, a provider with your
  own key, or a model server on your computer; pictures: Google Gemini or
  OpenAI with your key, or a server on your computer running
  stable-diffusion.cpp with FLUX.2 klein, with the command to start it);
  what they cost (a few cents a picture with a hosted picture model,
  nothing on your own computer; no subscription); and what leaves the
  computer (only the part being edited, to the provider you chose; nothing
  with local models); what the on-device models are for (each by name,
  purpose and size, downloaded once on first use, desktop only); and what
  MCP is and why one would connect an agent (Claude Code, Codex, Claude
  Desktop drive the editor through the same tools, on this computer only,
  with the same models). Plain HTML `<details>`, no scripts (W-6). The
  browser/desktop table has a row for the picture model.

- **W-18 The editor fits the window.** The canvas is pinned to the page's
  viewport (the page itself never scrolls). When the browser window is
  smaller than that viewport (a test browser emulating a larger screen, a
  window dragged smaller than the layout) the editor takes the window's
  size, so its right panel and bottom bar are not cut off with no way to
  reach them. In a normal window nothing changes. (`web/fit.js`, tested by
  `scripts/test_fit.py`.) Owner, 2026-10-14: "make sure that the wasm
  content fits the window".
- **W-19 An idle editor does not draw.** With nothing happening (the start
  screen, a picture open, an operation open and previewing) the web editor
  makes no draw calls: it paints when something changes and then waits. A
  window-title command sent every frame once kept it painting hundreds of
  times a second (UX-130). `scripts/web_smoke.mjs` loads the built site in
  headless Chrome, opens the sample and an operation, and fails above 8 draw
  calls a second at rest, on an error in the console, or if nothing is drawn;
  `scripts/gate.sh --web` builds the site and runs it.

- **W-20 A comparison.** The landing page has a **How it compares**
  section after Pricing (and a Compare link in the navigation): a table of
  Pixtorium, Photoshop, Affinity and Pixelmator Pro on what the editor
  costs, what generative AI costs, working without an account, running in
  the browser, running on Linux, and an agent driving it over MCP. Facts
  only, dated ("as of October 2026"), taken from the makers' own pages
  (Adobe's plans page, Apple's Pixelmator Pro page, the press on Affinity
  becoming free with a Canva account); a dash means "we found no such
  thing", said under the table with a contact address for corrections and
  a note that prices change. On a phone the table scrolls inside its box;
  the page does not.

- **W-21 Starts on a GPU with small textures.** The editor asks the
  graphics device for no more than it has: textures up to 8192 px where the
  GPU allows it, otherwise the GPU's own maximum (4096 on many Android
  tablets). It never fails to start because a fixed limit is higher than
  the device's; a picture bigger than the limit is shown scaled down, as
  any picture over the texture size already is, and so is an operation's
  live preview, also when it is redrawn after a change (the preview
  was uploaded at full size and crashed the editor, e.g. any slider on a
  5000-pixel photo on a 4096-pixel tablet). Owner, 2026-10-17: a
  friend's Android tablet stopped with "max_texture_dimension_2d 8192
  better than allowed 4096". The same rule holds on the desktop.

- **W-22 The web editor can be driven by tests.** The web app is
  one canvas, so a browser test could only click pixels. With `?driver`
  or `?test` in the address (`/app/?driver`), the editor installs the GUI
  driver of the desktop's `--driver` as `window.pixtorium`; without it
  nothing is installed and ordinary visitors pay nothing. Without it
  `window.pixtorium` is undefined (the canvas's id made it an
  element), so a script can tell whether the driver is on. The desktop
  build has no `window.pixtorium`. Every call returns a promise; nothing
  blocks the page. An action queues its input (real pointer and key
  events, as the desktop driver feeds) for the next frames and resolves
  once they were taken and the editor is idle (nothing being computed). A
  file chooser asked for without a real click or key press (as the
  driver's are) opens nothing, by the browser's rule, so the app says so
  and names the page's one file input, `input#pixtorium-file`, where a test
  can set files instead; a chooser closed without a choice leaves no input
  behind (each attempt added a hidden input and said nothing). Once
  the app has stopped (the "Pixtorium stopped working" banner), every call
  rejects at once with "pixtorium: the app stopped; reload the page" (
  calls waited 120 s and said "still busy"). In a hidden tab (which draws
  no frames) `state()` and `snapshot()` answer from the last frame instead
  of failing, and `state().assistant` lists the browser assistant's
  conversation as the desktop's does. `state()` has `placing`, true
  while a pasted or duplicated piece waits to be placed. A start
  that fails says why in the browser's words, not Rust's debug text.
  A malformed call rejects its promise with an Error whose message starts
  `pixtorium:`; it never stops the editor.
  A click on a widget aims at the part of it that can be hit (as its
  scroll area clips it); a widget scrolled out of view, or under an open
  menu or window, is refused with the reason instead of clicking whatever
  lies on top. The desktop's `--driver` does the same.
  - `snapshot()`: the accessibility tree as text, a ref per widget
    (`- button "File" [ref=e12]`), the same format as the desktop's
    `ui_snapshot`.
  - `click(target, {double, button, modifiers})`: `target` is a ref
    (`"e12"`), a label (`"File"`: the exact label first, else the
    smallest widget whose label contains it), or `{x, y}` in page points.
  - `type(text)`: types into the focused widget.
  - `key(combo)`: `"Escape"`, `"Ctrl+N"`, `"Shift+Ctrl+Z"` (Ctrl is Cmd
    on a Mac); an unknown key or modifier is an error.
  - `state()`: the editor's state as an object (open images, History,
    layers, tool, selection, open operation, message, busy).
  - `idle()`: resolves once queued input is taken and nothing is being
    computed.
  - `waitFor(text, timeoutMs = 10000)`: resolves once some widget shows
    the text.
  - `call(name, args)`: any other call of the desktop driver by its tool
    name and arguments (`ui_drag`, `ui_scroll`).
  `scripts/web_smoke.mjs` loads `/app/?driver`, checks that a snapshot
  lists the File menu, that clicking File lists "New…", that Escape
  closes it, and that malformed calls reject.

- **W-23 The web editor refuses what it cannot hold, and never crashes for
  memory.** A browser gives the editor at most 4 GB, and a picture
  takes about 55 bytes a pixel there once open (its layers, its undo, the
  copy on screen), so 100 megapixels, the desktop's limit, cannot fit. The
  web editor counts the memory it holds and, before a step that needs much
  more (a new or opened picture, a new or duplicated layer, an operation,
  a change of size), estimates what it needs; when that would pass 3 GB it
  does not start and says so: "There isn't enough memory left in the
  browser for this (about N MB more is needed). Close other images or
  layers you don't need, or use the desktop app for very large pictures."
  Nothing is lost, and the editor keeps working. The banner after a crash
  no longer promises that images are kept: it says to reload and that
  images kept in this browser will be offered back. The desktop is
  unchanged. Measured in headless Chrome: a new 12-megapixel picture holds
  468 MB, 35 megapixels 1.9 GB, each extra layer about 15 bytes a pixel.
  The page's WebAssembly memory only grows, and freed memory inside it
  does not hold a layer again (an edit's copies need whole pieces): a
  step is also refused when the memory the page has taken from the
  browser, plus what the step needs, would pass 4.19 GB, saying so ("The
  memory this page has taken from the browser is nearly full …Save what
  you need and reload the page"). Measured: duplicating the layers of a
  25-megapixel picture held 2.8 GB and had a 4.1 GB heap at the 10th, and
  the 11th trapped ("the app stopped"; `the_heap_that_only_grows_is_counted`,
  #605).
  An opened picture is judged by the size its file's header gives, before
  it is decoded: decoding a refused 10000 × 10000 PNG first had taken the
  page's memory to 973 MB, which a browser page never gives back.

- **W-35 The desktop editor refuses what the computer's free memory cannot
  hold, and gives back what it frees.** Before a step that needs much more
  memory (the same estimates as W-23), the desktop reads what the system
  has available (on Linux `MemAvailable`, and the control group's headroom
  when it has a limit; on macOS the free, inactive, purgeable and speculative
  pages; on Windows `GlobalMemoryStatusEx`'s available physical memory) and, when the step needs more than four fifths of
  it, does not start and says so: "There isn't enough free memory on this
  computer for this (about N MB more is needed, M MB is free). Close other
  images or layers you don't need." Where the free memory cannot be read
  (any other system) nothing is refused. Closing a picture returns its memory to the system
  (`malloc_trim` with glibc): after closing 400 pictures and several of 100
  megapixels the process still held 15 GB. Finding (stress test, #607): 15
  layers of a 100-megapixel picture and one more edit were killed by the
  operating system with no word; an edit counts three times its copies, the
  step's measured peak (a duplicated 100-megapixel layer stayed 1.2 GB and
  peaked at 3.8 GB)
  (`the_desktop_refuses_what_the_free_memory_cannot_hold`).

- **W-33 A missing page says so.** An address with nothing there (`/nope/`,
  `/img/nope.png`) answers 404 with the site's own page, "Page not found"
  (in every language of the site, W-34),
  linking the home page and the editor (made by `scripts/landing_page.py`, kept out of
  search), never the storage's error XML. The bucket is private (W-7), so
  S3 answers 403 for a key it does not have; CloudFront's custom error
  responses turn 403 and 404 into `/404.html` with status 404 (one-time
  setup in the distribution, deploy/README.md). Finding (web QA of 0.2.1):
  missing pages answered S3's AccessDenied XML with 403.

## Languages (owner's request, 2026-10-25)

Owner: "make it multilingual, and make it searchable in different
languages". The same nine languages as the app (localization.md): English,
Spanish, Russian, French, German, Italian, Arabic, Simplified Chinese and
Japanese.

- **W-34 One page per language.** The landing page, the download page and
  the six search pages (W-32) exist in every language, at
  `/<lang>/<page>/`: `/es/`, `/ru/`, `/fr/`, `/de/`, `/it/`, `/ar/`, `/zh/`
  (Simplified Chinese), `/ja/`; English stays where it was (`/`,
  `/download/`, `/free-photoshop-alternative/`…). Each is a page of its own
  (not a script that swaps the text), with `<html lang>` and `dir` set. The
  words are in one file per language, `site/i18n/<lang>.json`, a flat
  dictionary of messages (English is the source); the layout is in the
  template `site/_src/index.html` and the page builders
  (`scripts/site_lang.py`, `landing_page.py`, `topic_pages.py`,
  `download_page.py`). A test fails when a language lacks a message, has a
  different placeholder, tag or link than the English one, or leaves HTML in
  a plain-text message, and every page is checked in every language. The
  release notes stay in English (they are written once per release) and are
  linked from every language, which says so by marking them `lang="en"`.
  The editor (`/app/`) already follows the browser's language (LC-5). The
  missing-page page (W-33) answers in every language at once.
- **W-45 Searchable in each language.** What a search engine reads is
  written for that language, not translated word for word: every page's
  title, description and keywords use the phrases people of that language
  search with (a free Photoshop alternative, removing a background without
  uploading, an image editor for Linux), chosen by the translator and
  noted in `site/i18n/notes/<lang>.md`. Each page has a canonical address
  in its own language, `<link rel="alternate" hreflang>` for every language
  it exists in (and `x-default`, English), `og:locale` and its alternates,
  and the structured data (W-31) in the page's language with `inLanguage`.
  `sitemap.xml` lists every page in every language with its alternates
  (`xhtml:link`). Every page's footer links the page in every language, so
  a crawler finds them all from any of them. People are not redirected by
  their browser's language (a shared link must open the same page for
  everybody, and crawlers do not send one).
- **W-40 Readable by search engines and by language models.** The landing
  page, in every language, carries its Questions section as structured data
  too (schema.org `FAQPage`: each question and its answer as plain text, from
  the same messages the page shows), after the `SoftwareApplication` block
  (W-31). `/llms.txt` (English) is the site in plain text for language models
  and the tools that read pages for them: the title, a summary, a link with a
  line for each page (the landing pages, download, release notes) and every
  question with its answer, built from the pages' own messages so it says what
  the pages say. Neither is a ranking promise: they make the pages easy to
  read and to quote. Tests: every language's landing page has the FAQPage with
  as many questions as the page shows and no markup in the text; `llms.txt`
  names every landing page and every question and links only pages that exist.

- **W-41 The download page says when the browser is ahead.** While the
  editor in the browser has features the installers do not, a line under the
  lead says so ("a little ahead of these installers … newer installers are on
  the way"), in every language. It is removed when new installers are
  published. It was removed with 0.6.0 (the key `dl.ahead` and its line in
  scripts/download_page.py): a web-only release adds it back, with its
  translations, and the next installers remove it again.

- **W-36 Choosing the language.** The top bar has a language menu (a
  `<details>` element: it works without script, and `site/lang.js` also closes it
  on Escape, returning focus to its summary, on a click outside it and when
  focus leaves it) listing each language in its own name,
  never translated, with a globe in front, so a person who cannot read the
  current page can find it; choosing one opens the same page in that
  language (or that language's landing page where the page has no
  translation). On a page that is not in the language the browser prefers
  (and the site has), a thin bar offers that language by its own name, once
  (`site/lang.js`, scripts from the site only, W-8; dismissing it, or
  following it, is remembered in the browser, never in a cookie). Traditional
  Chinese is not offered Simplified, including through the bare `zh` that
  browsers list after zh-TW (zh-TW, zh, en); only an explicit zh-CN, zh-SG or
  zh-Hans asks for it.
- **W-37 Right to left.** Arabic pages are right to left (`dir="rtl"`): the
  layout mirrors (the style sheet uses start and end, not left and right),
  the language menu opens toward the page's inside, and Latin names and
  numbers inside Arabic text keep their order.
- **W-38 The translations.** Made with a language model by the guide in
  `site/i18n/notes/`, using the app's glossary for each language
  (`locales/glossary/`) so the site and the app use the same words, and
  reviewed by native speakers before a language is said to be finished (as
  LC-10). English product names, file formats, commands and prices stay as
  written; the lineage sentence (W-5) is translated whole.

- **W-39 The editor opens in the page's language (owner, 2026-10-25: "we
  want the editor in web starting from a spanish page be already in
  spanish").** Every link from a page in a language into the editor carries
  it, `/app/?from=hero&lang=es` (English pages carry none: the editor
  follows the browser, LC-5). The web editor reads `?lang=` at start; it is a
  choice, so it wins over the browser's language and over a language kept
  from before, and is kept like a choice made in View › Language. An unknown
  or Traditional-Chinese value is ignored. (`from` and `lang` change nothing
  else, W-14.) The web smoke test opens `/app/?lang=es` and checks the Move tool
  is "Mover (V)", and `?lang=ja` over a kept German.

## Acceptance

- **W-11** After a deploy: `/` and `/app/` answer 200 over HTTPS with the
  headers of W-8; `www` and `http` redirect; the editor loads and runs in a
  real browser with the CSP in force (no CSP errors in the console); the
  landing page has no horizontal scroll at 360 px; with the editor's
  download held up (`scripts/throttle-server.py` cuts it after 16 KB), the
  page says so within 20 seconds (W-16).

- **W-24 Heavy work runs in Web Workers.** A browser page has one
  thread for drawing and for work, so an operation on a photo-size
  picture froze it for seconds (6 s for a 24-megapixel picture), and so
  did keeping the session (4 s). Operations from the catalog (their
  previews and their Apply), the built-in commands, size and shape
  changes (and the Rotate and Size previews), a brush's effect, the
  assistant's operations (on a copy of the picture, as an outside
  agent's on the desktop; its next calls wait) and keeping the session
  run in Web Workers:
  a second, engine-only module (about 0.8 MB) that receives the task and
  its pixels as bytes and sends the result back; the page keeps drawing
  (no pause over half a second on 24 megapixels). Previews have a worker
  of their own (a newer preview replaces an unfinished one), Apply
  another, and the session a third, closed after each save so its memory
  is given back. The workers start loading with the editor. Where none
  can start, the work runs on the page, as before. A preview's picture is
  reduced for the screen as the picture's is (UX-161), not uploaded at
  full size. The desktop runs the same tasks on threads. When an
  assistant's or agent's operation comes back, its result is moved into
  the picture and the layers it replaces are moved into Undo, never
  copied on the page (two copies of a 24-megapixel picture paused the
  page for 120–750 ms; the longest pause is now under 70 ms on a quiet
  machine, issue #477). A picture going to a worker, and a result coming
  back, is copied in parts of 4 MB, one part per frame (copying 72 MB in
  one go kept the page from drawing for 90 ms and then again for 50 ms;
  #552): a message of no more than 4 MB is copied at once.

  Each worker is started with one object, as wasm-bindgen asks (started
  with the path alone it warned "using deprecated parameters for the
  initialization function" in the console for each worker).
- **W-25 The editor as one saved page.** `scripts/build-single-file.py`
  makes `build/pixtorium-single.html` from the site build: the page, its
  scripts and the editor's module (compressed, in the page), so the editor
  runs opened from disk with no server (a browser does not let a page from
  disk fetch the module). It has no Web Worker (W-24): operations run on the
  page. A browser too old for it (no DecompressionStream or WebAssembly)
  is told so in words, with the versions that work (Chrome or Edge 80,
  Firefox 113, Safari 16.4), not "DecompressionStream is not defined"
 .

- **W-26 The widgets are in the page's accessibility tree.** The
  web editor draws on one canvas, so a browser, a screen reader or a
  browser test saw one text box and nothing else. Every widget the
  desktop's accessibility tree has (menus, buttons, tabs, sliders, check
  boxes, text fields, labels) is also an element of the page, invisible
  and over the widget, with the same role and name (a slider's value too;
  checked, selected and disabled as they are), so `getByRole("button",
  { name: "Layers" })` finds the Layers tab and a screen reader reads it.
  The elements do not take the mouse: a pointer press goes to the canvas
  beneath, as before. Under test (`?driver` or `?test`, or a browser that
  says it is automated) they do, so a test's plain `click()` on one
  works: each pointer event is handed on to the canvas at once.
  Activating one without the mouse (a screen reader, or
  `dispatchEvent("click")`) clicks its widget. It is always on
  and costs a frame no measurable time.

- **W-44 A painted photo on the "Paint with any effect" page (owner,
  2026-11-04: "do them all": the site for Stroke painting, UX-349).** The page
  shows a photo and the same photo painted with Stroke painting at its
  defaults, in the comparison of W-42 (drag the line; labels Photo and Stroke
  painting; a description of what is on each side), with a line on how the
  effect paints and where the Gallery's Painted looks (UX-350) come from, and
  the photo's credit. The two pictures (site/img/paint-before.jpg and
  paint-after.jpg, 1200 pixels across) are made by
  `cargo run --release --example paint_site_images`. The effect is also a
  bullet of "What you can paint". All nine languages have every message.

- **W-46 The pledge (#630).** The pricing section of the landing page lists, in
  every language, what the product promises: pay once for the signed
  installers and never a subscription (owner, 2026-12-28: the code is open
  source and free to build; signing costs money, so signed builds are not
  free); nothing metered (on-device AI has no credits or daily limits;
  only a cloud picture model costs, paid to its provider); no watermark of
  ours and full resolution out; no ads, no upsells, no account in the browser;
  the desktop app works offline once a model is downloaded; open formats, no
  lock-in; open source, with a link to the repository. The speed claim (heavy effects 5 to 25 times faster on the desktop)
  stays in the lead above it. Each line is true of the product today; a line
  that stops being true is removed before the release.


- **W-47 The pledge reads right to left (QA 2026-11-11).** The check marks of
  the pledge list sit at the start of each line and the line's padding is on
  the start side (`padding-inline-start`), so in Arabic the marks are on the
  right and do not overlap the first letters (they did, with a left padding).

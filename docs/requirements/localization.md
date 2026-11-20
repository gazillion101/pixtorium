# Localization

Status: **specified** (owner, 2026-10-23: "Should we localize it?
Localization these days is very cheap"; first languages: Spanish, Russian,
French, German, Italian, Arabic, Simplified Chinese, Japanese). Outside the
formal spec (no rule changes); unit and e2e tests.

English stays the language the code is written in and the fallback for
anything not yet translated. Photoshop, Affinity and GIMP all follow the
system's language and let it be changed in their settings; so does
Pixtorium.

## What is translated, and what is not

- **LC-1 Everything a person reads is translated:** menus and their items,
  the toolbox's names and tooltips, the tool options bars, the Operation,
  Gallery, Layers, History and Assistant panels, every operation's title,
  parameter labels, choices and description as the panel shows them, the
  look names, dialogs, buttons, the status line's hints and messages,
  error messages, the welcome, the lessons' texts, Help › Keyboard
  shortcuts, About, and the History step names as shown.
- **LC-2 What agents and files read stays English:** the MCP tools, their
  descriptions and replies, operation names and parameter names (the
  catalog's ids), `list_operations`, the assistant's instructions to the
  model, macro files, saved settings, session files, file formats and
  logs. An agent sees the same Pixtorium whatever language the person
  chose. History steps are stored in English and shown translated, so a
  macro or an agent reading History is unaffected.
- **LC-3 The assistant answers in the person's language.** The
  instructions given to the model say which language the interface is in,
  and that the answer should be in that language unless the person writes
  in another (then in theirs). The tools it calls stay English (LC-2).
- **LC-4 Names people type stay as typed:** layer names, file names,
  macro and look names they saved. Default names Pixtorium gives ("Layer
  2", "Untitled", "Sample photo") are translated when made.

## Choosing the language

- **LC-5** The first time it runs, Pixtorium uses the system's language
  (the browser's on the web) if it is one of the languages it has, else
  English. View › Language lists each language in its own name
  (English, Español, Русский, Français, Deutsch, Italiano, العربية, 简体中文,
  日本語) with the system's choice marked "(system)" and the unreviewed ones "(beta)" (those two marks are the same in every interface language, not translated, so the list reads alike everywhere); choosing one changes
  the interface at once, without a restart, and is kept in the settings.
  Until one is chosen, it follows the system.
  The first-run welcome (UX-44) has the same choice, a drop-down of the
  languages in their own names at the top of every step, so a person who
  cannot read English can change the language before reading anything
  else; the welcome changes at once.
- **LC-6** Numbers, sizes and percentages keep the digits and decimal
  point people type in the number boxes (a period, as now); only the words
  around them are translated. **(ours: Photoshop formats numbers by
  locale; keeping one format keeps typed values and agents' values the
  same, and is revisited if users ask.)**

## The text

- **LC-7 Source strings are the keys.** The code passes the English text
  to a translation call (`tr("Open…")`, with named placeholders:
  `tr_args("Applied {name}", …)`, and a plural form where a count is
  said). A string with no translation shows in English, so the interface
  can be translated a part at a time and nothing is ever blank.
- **LC-8 Translations live in one file per language**, `locales/<tag>.po`
  (gettext PO, the format translators' tools such as Poedit and Weblate
  read; plural rules per language, which Russian and Arabic need). A
  script extracts every translatable string from the code into
  `locales/pixtorium.pot` and adds new messages to each `.po` file
  (`scripts/i18n_extract.py`); a test fails when a `.po` file has a message
  the code no longer uses, lacks one it uses, or has a placeholder that
  differs from the English one. The files are built into the program (on
  the web too) with only their translated messages.
- **LC-9 A pseudo-language** ("Pseudo", shown only in debug builds and
  tests) replaces each letter that has an accented form in the interface
  font with it and makes every string about 40% longer, inside brackets:
  `[Öpéñ…··]`; placeholders and shortcuts after a tab stay as they are. An
  e2e test runs the main screens in it and fails on any visible English
  text (a string not passed through `tr`) and on text running off the
  window (the tool options bar, which scrolls sideways when it is too long
  (UX-257), is checked for words only). A second test runs the menu bar,
  the status line, the dock's panels and the dialogs at six window widths
  from 640 to 1920 points and fails on text outside the window, words that
  overlap and an Apply out of reach (UX-265). This is how German's and
  Russian's longer words are found before they ship.
- **LC-10 Translations are made with a language model and reviewed by
  native speakers before a language is listed as finished.** Until then a
  language is marked "(beta)" in View › Language. A glossary per language
  (`locales/glossary/<tag>.md`) fixes the words for the core ideas (layer,
  selection, mask, brush, adjustment, operation, preview, History) so they
  are the same everywhere; where Photoshop has a published translation of
  a term, the glossary uses it.

## Scripts and fonts

- **LC-11 Latin and Cyrillic** (Spanish, French, German, Italian,
  Russian) need nothing new: the interface font has them.
- **LC-12 Chinese and Japanese** need a font with their characters. Noto
  Sans SC and Noto Sans JP (SIL Open Font License), cut down by
  `scripts/make_fonts.py` to GB2312 level 1 (3,755 hanzi) or JIS X 0208
  level 1 (2,965 kanji), their symbols and kana, fullwidth forms,
  punctuation, ASCII, and every character of the language's translations
  (about 4,700 and 3,800 characters; 0.87 MB and 0.92 MB), live in
  `assets/fonts/`. A test fails when a translation uses a character the
  font lacks (regenerate the fonts after translating). The font is added
  after the interface font when the language is chosen, at once, and
  dropped when another language is chosen. Desktop: all the fonts are in
  the program (about 1.9 MB; reading one costs microseconds, so
  nothing is measurable at start-up). Web: the font is fetched when the
  language needs it, from `/app/fonts/<name>-<hash>.otf` (a name with a
  hash of the content, cached for a year like the other hashed files), so
  people using other languages never download it; if the fetch fails the
  status line says the text may show as boxes and choosing the language
  again tries again. The text people type (layer names, text layers) is
  drawn with the system's fonts as before. The names View › Language
  lists the three languages by (简体中文, 日本語, العربية) are always
  drawable: a few glyphs of each are in the program in every language
  (8 KB). The fonts' licenses are in `assets/fonts/` and NOTICE.
- **LC-13 Arabic** is written right to left with letters joined. The
  interface toolkit does not lay text out right to left, so Pixtorium joins
  the letters and puts each line in reading order before drawing it, where a translation leaves
  `tr` (`src/arabic.rs`; cached by text, so it costs nothing per frame):
  each letter in its initial, medial, final or isolated form from the
  Presentation Forms blocks, with the lam-alef ligatures, then the line
  in visual order by the Unicode bidirectional rules for a right-to-left
  paragraph (a compact version: letters, numbers, separators, mirrored
  brackets). It is about 400 lines, with no dependencies, and adds a
  few KB to the program. Noto Sans Arabic (OFL), cut down to the Arabic
  block and Presentation Forms, is added like the Chinese and Japanese
  fonts. Vowel marks are not drawn (the toolkit cannot place them).
  The toolkit shapes what it draws itself, and takes Arabic letters,
  Presentation Forms included, for right-to-left text to join and turn round
  again: a line put in reading order here came out with its letters
  scrambled. So `tr` hands the toolkit each form at a private-use code point
  (plane 15) that the font also draws it at, a code point of no script that
  is drawn as it is, left to right, in the order given (LC-17). **Not done:** the layout stays left to right (menus on the left,
  sliders growing to the right, labels left-aligned) **(ours: a mirrored
  layout needs right-to-left support in the toolkit itself; it is
  revisited when the toolkit has it)**; and a paragraph that wraps onto
  several lines is put in order as one line, so its wrapped lines read in
  the wrong order (short labels, messages and one-line descriptions are
  right; long wrapped paragraphs need the toolkit's layout to be
  right-to-left too). Arabic is listed as "(beta)" until a native speaker
  has reviewed it with this layout.
- **LC-14** Text that mixes scripts (an English operation name inside an
  Arabic sentence, a file name) keeps each part readable in its own
  direction: Latin words and numbers keep their order inside the Arabic
  line, and the line is put in order after the names and numbers are
  filled in, so each lands where it reads right.
  A number that follows Latin letters belongs to their run (UAX #9 W7), so an
  address (`http://127.0.0.1:8737/mcp`), a command or "Pixtorium 0.5.0" keeps
  its order inside an Arabic line.

## Order of work

1. The framework: `tr`, the PO loader with plurals, View › Language, the
   pseudo-language and its test, the extraction script (LC-5, LC-7 to
   LC-9).
2. The strings, part by part: menus and toolbox; panels; operations'
   titles and labels; messages and hints; dialogs; the rest. Each part
   lands with the pseudo-language test covering it.
3. Spanish, French, German, Italian and Russian translations (LC-10, LC-11).
4. Chinese and Japanese with their font (LC-12).
5. Arabic with joining and reordering (LC-13, LC-14).
6. The site (pixtorium.com), separately.

## How the code does it

Conventions for step 2, so that the parts fit together (not requirements of
their own; the numbered rules above are).

- **Text made where it is shown:** `tr("Open…")`, `tr_args`, `tr_n` in the
  UI code. A message made once and kept (the status line's text, a notice)
  is made in the language of the moment, so it does not change when the
  language does.
- **Text stored in a table or constant:** written with `n_("…")` (or
  `nc_("context", "…")`), translated with `tr` where it is shown, so what
  is stored stays English (LC-2). A menu path such as
  `Layer › Layer mask › Invert` is written `p_("…")` and shown with
  `path(…)`: each part between the arrows is a message of its own.
- **The operation catalog** (`engine/catalog.rs`, `fx.rs`, `develop.rs`)
  stays English for agents (LC-2) and is translated only where the UI
  shows it, through `ui/catalog_ui.rs`: `ui_title(op)`, `ui_description(op)`
  (the text the panel shows, which is not the agent's description),
  `ui_label(param)`, `ui_help(param)`, `ui_choice(option)`. The extraction
  script reads the catalog's literals itself (`scripts/i18n_catalog.py`)
  with contexts `operation`, `parameter`, `parameter help` and `choice`;
  a unit test checks that everything the UI asks for is in the `.pot`.
  The classic commands' titles are `n_` in `Cmd::title()` and shown with
  `Cmd::ui_title()`.
- **History** keeps its steps in English (they are in macros, sessions and
  what agents read); the panel shows them through
  `catalog_ui::history_shown(step)`, which translates the operation's
  title, its settings and a look's name part by part.
- **What the engine says to a person** (errors, notes) is English text,
  which is also what agents read over MCP (LC-2). Where the text is made
  from parts, the engine makes it with `en_args(template, args)` (or
  `en_n` for a count): it returns the English text and remembers the
  template and its arguments. The UI shows it with `i18n::shown(text)`,
  which finds the template again and renders it in the current language;
  a text made any other way is translated as a whole if the code lists it
  with `n_`, else shown as it is. Agents never call `shown`.
  Where the UI is shown a text the engine made before the person's language
  was known to the engine (a worker's result, a stored note, a session's
  step), the text is translated by the whole when the code lists it with
  `n_` (static engine texts, such as the lock refusals), else it stays
  English: the remembered parts live in the process that made the text, so a
  text made in the web worker reaches the page as English.
- **Status line and notices** are made in the language of the moment
  (`tr`, `tr_args`) where the UI sets `message` or `notice`; the engine's
  text goes through `shown` at that point, never later, so a text is not
  translated twice. Logic never reads a translated text back (an open
  failure remembers what it said instead of searching the message for
  "Can't open").
- **Search words** of the command palette are `nc_("search words", …)`:
  translators give the words people of that language would type; the
  English words are searched too.
- **The pseudo-language test** (`tests/l10n.rs`) walks the menus, the tool
  bars, an open operation, the panels and the palette. English still on a
  screen is allowed only if it is a line of `tests/l10n_gaps.txt`; a line
  that no screen shows in English any more fails the test, so the list only
  shrinks, and it is empty when step 2 is done.
- **Default names** (LC-4): the engine makes them with
  `default_name("Layer {n}", args)` (and `default_text` for an operation's
  title as an adjustment layer's name). They are English unless made inside
  `i18n::as_person(|| …)`, which the interface's own actions use (a layer
  command, opening a file, a pasted or dropped picture, a sample, a new
  picture; a test opens a sample in the pseudo-language and looks at the
  Layers panel); what agents do over MCP is not
  run that way, so agents get "Layer 1" in any language (LC-2).
- **Engine errors are words too**: an error a person may read is made with
  `en_args("…", args)` (English for agents, shown translated by `shown`), not
  a plain string; a sweep of the source for `Err("…")` and `ok_or("…")` with
  English sentences outside tests finds none that reach a person (the rest
  are for agents or developers).
- **One sentence for agents and for people** (the assistant transcript's
  step words, "where it runs", the hardware advice) is written once with
  `tl(show, "…")`, `tl_args(show, "…", args)` and `tl_n(show, …)`: English
  for `step_words(..)`, translated for `step_words_shown(..)`.

- **LC-15 The tool strips fit every language.** In each of the eight
  languages, each tool's options strip keeps its words apart: they never
  overlap, and a strip longer than the window scrolls sideways (UX-276). A
  test presses each tool's key in each language at 1058 points wide and
  compares the words' places.
  The Assistant tab's introduction likewise keeps clear of its two buttons in
  every language (a test with a hosted provider and no key).
  So do the dock's Gallery, Layers, History and Assistant tabs and open
  operations (a test over a sample of them in every language).

- **LC-16 Every control is named in the interface's language.** The windows
  of Help › Keyboard shortcuts and Release notes have no toolkit title bar:
  they carry their own title and a close button named "Close" in the
  language, so no control is named in English in a translated window
  (the language test has no list of toolkit exceptions any more).

- **LC-17 Arabic is read as it is written.** Every word of an Arabic
  interface reads right: letters in the order and the forms of the writing
  (initial, medial, final, isolated, the lam-alef ligature), words in right
  to left order, Latin names, numbers and shortcuts in their own order
  inside the line. Every path a translation leaves by shapes it: the fixed
  texts, the texts known only while running, those with a context (an
  operation's title, a parameter's label, a look's name: these came out
  scrambled, the toolkit shaped the raw letters again), the filled
  templates and the counted forms (`every_translation_path_shapes_arabic`).
  A test lays out the words the toolkit is given and checks
  each form is drawn once, in the order given, as wide as it is on its own
  (`the_toolkit_draws_the_forms_in_the_order_given`; it fails when the
  toolkit joins or reverses them again); others check the fonts have every
  form at its private-use code point (`the_arabic_font_has_every_form_the_shaper_emits`,
  scripts/test_fonts.py).
- **LC-18 The symbols a model writes are drawn.** An assistant's reply (and
  any text the interface draws) shows the arrows (→ ⇒ ⟶), check and cross
  marks (✓ ✗), bullets and shapes (● ▸ □ ◆), math signs and primes (≈ ≤ ′ ″)
  and the other symbols models put in their answers as themselves, never as
  boxes, in every language. Two fonts cut from Noto Sans Math and Noto Sans
  Symbols 2 (SIL Open Font License; arrows, mathematical operators,
  letterlike and technical symbols; geometric shapes, miscellaneous symbols,
  dingbats) are always loaded, after all the others. The non-breaking hyphen
  is drawn as a hyphen, and the variation selectors a model puts after an
  emoji (U+FE00 to U+FE0F) take no room. A test lays out a line of these
  characters and finds no box (`the_symbols_a_model_writes_are_drawn`).
- **LC-19 Text in any of the languages is drawn in every interface
  language.** A request typed in Japanese, a reply in Chinese, an Arabic
  layer name: with an English (or any other) interface they are letters,
  not boxes. The interface language's own font comes first (a Japanese
  interface draws kanji the Japanese way); the other script fonts follow,
  then the symbols (LC-18). On the desktop all are in the program; on the
  web the font of a script the Assistant panel shows is fetched when that
  text first appears (`want_for`), as the interface's font is when the
  language is chosen (LC-12). A test draws replies in Chinese, Japanese,
  Arabic and Russian under six interface languages and finds no box
  (`a_reply_in_another_script_is_drawn_in_any_interface_language`).

- **LC-20 A screen reader reads the Arabic words (#668).** The forms
  LC-17 draws are private-use codes, no letters: the accessibility tree
  had them as every control's name, so a screen reader read nothing, and
  the GUI driver could not click "مساعدة". Each control's name, value and
  description in the tree is the text as written (the translation, or the
  filled template, as it was before shaping); a text put together after
  shaping is decoded letter by letter and put back in reading order. The
  drawing is unchanged. Tested: the File menu is found by "ملف" and opened
  in the Arabic interface, and no control in its tree is named in codes.
  A word shaped already that is put into a translated template ("More
  tools: {group}" with the group's translated name) is read back into
  letters before the whole is shaped: the line's reordering turned it round
  again, and the toolbox's tips drew the group's name backwards.


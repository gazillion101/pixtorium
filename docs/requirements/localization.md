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
  日本語) with the system's choice marked "(system)"; choosing one changes
  the interface at once, without a restart, and is kept in the settings.
  Until one is chosen, it follows the system.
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
  (UX-257), is checked for words only). This is how German's and Russian's
  longer words are found before they ship.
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
  interface toolkit draws neither, so Pixtorium joins the letters and puts
  each line in reading order before drawing it, where a translation leaves
  `tr` (`src/arabic.rs`; cached by text, so it costs nothing per frame):
  each letter in its initial, medial, final or isolated form from the
  Presentation Forms blocks, with the lam-alef ligatures, then the line
  in visual order by the Unicode bidirectional rules for a right-to-left
  paragraph (a compact version: letters, numbers, separators, mirrored
  brackets). It is about 400 lines, with no dependencies, and adds a
  few KB to the program. Noto Sans Arabic (OFL), cut down to the Arabic
  block and Presentation Forms (71 KB), is added like the Chinese and
  Japanese fonts. Vowel marks are not drawn (the toolkit cannot place
  them). **Not done:** the layout stays left to right (menus on the left,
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

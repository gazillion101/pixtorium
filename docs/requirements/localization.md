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
- **LC-12 Chinese and Japanese** need a font with their characters. A
  Noto Sans CJK font, cut down to the characters the translations use plus
  the common ones (about 3,500 per language), is added when the language
  is chosen: in the desktop app it is bundled; on the web it is fetched
  then, so people using other languages never download it. The text
  people type (layer names, text layers) uses the system's fonts as now.
- **LC-13 Arabic** is written right to left with letters joined. The
  interface toolkit draws neither, so Pixtorium joins the letters and puts
  each line in reading order before drawing it: labels, messages and
  descriptions read correctly. The layout itself stays left to right
  (menus on the left, sliders growing to the right) **(ours: a mirrored
  layout needs right-to-left support in the toolkit itself; it is
  revisited when the toolkit has it)**. Arabic is listed as "(beta)" until
  a native speaker has reviewed it with this layout.
- **LC-14** Text that mixes scripts (an English operation name inside an
  Arabic sentence, a file name) keeps each part readable in its own
  direction.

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

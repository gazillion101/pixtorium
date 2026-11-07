# Storage: settings and state that outlive the session

Status: **done** (agreed, product owner, 2026-10-09: "a permanent storage
for settings and states: a config file in the app, localStorage or
IndexedDB in the browser"). Checked in a real browser (Playwright): a
setting and an open image survive a reload; with storage blocked the
editor runs. Built differently from ST-3 in one detail: the desktop keeps
the session as one file (`session.bin`, each image as OpenRaster inside),
the same block the web keeps in IndexedDB. No layer rules change; unit tests, and a browser test of
the web build.

## What is kept

- **ST-1 Settings**: everything `pixtorium.ini` holds today (tools and
  their options, operation parameters, theme, the assistant's provider,
  address, model and key, the agents switch, recent files on the desktop)
  and your own looks.
- **ST-2 Session**: the open images, each with its layers, name, file,
  whether it had unsaved changes, and which one was active (not the undo
  history), so that a crash, a closed tab or a reload loses nothing
  (ST-7). Restored, an image is marked as changed only if it was; a file
  that is already open unchanged (given again as Pixtorium starts) is not
  opened a second time: the kept image replaces it when it had changes.

## Where

- **ST-3 Desktop**: files in the per-user settings folder, as now
  (`pixtorium.ini`, `looks.json`); the session in the data folder
  (`~/.local/share/pixtorium/session/` on Linux, the platform's equivalent
  elsewhere) as one OpenRaster file per image plus an index. Writes go to a
  temporary file and are renamed, so a crash never leaves half a file.
  `PIXTORIUM_SETTINGS` (tests, ad hoc runs) moves all of it beside that
  file, the window's own state too (its position and size, which eframe
  keeps in `app.ron`: found 2026-11-03, #568, when scratch windows rewrote
  the user's); with it unset the window's state is where eframe keeps it.
- **ST-4 Web**: the site's own browser storage. Settings and looks in
  `localStorage` (small, read at start-up), under `pixtorium:settings` and
  `pixtorium:looks`, in the same text formats as the desktop files. The
  session in IndexedDB (database `pixtorium`, store `session`), which holds
  large binary data; each image as OpenRaster bytes.
- **ST-5 One interface**: the editor reads and writes named items
  (`settings`, `looks`, the session) through one storage module; only that
  module knows files from browser storage.

## Behavior

- **ST-6 Settings** are saved when they change (as now), and read at
  start-up; nothing is asked.
- **ST-7 Session**: saved two seconds after the last change to any open
  image, and no later than four seconds after the first change not yet
  kept even while changes go on (continuous editing had kept nothing:
  leaving then lost every image, not only the last edit), and at once when
  the window is closed or the page is hidden (the web editor checks each
  frame, which keeps running while the page is hidden). On the desktop
  the session is encoded on a thread of its own whenever the window is in
  use, the toolkit's own periodic save included (that one encoded on the
  window's thread: with a 102-megapixel RAW open, every save after a change
  held the window for 48 s, so opening or closing a picture seemed to take
  a minute); only closing the window waits, for a save still being
  written and then for its own (`a_session_kept_in_the_background_is_whole_when_the_window_closes`).
  The kept copy's PNGs are written with the quick setting, not the one for
  files people keep: a 102-megapixel 16-bit RAW took 48 s to encode, and a
  20-megapixel 16-bit layer takes 3.1 s against 11 s for a quarter more
  bytes (`the_quick_copy_for_the_session_opens_the_same`, #601). At
  the next start, if a session was kept, the editor offers it back:
  "Restore N images from your last session?" (Restore / Discard). Closing
  an image removes it from the session; a session nobody restores is
  replaced by the next one. Images whose layers together exceed 400
  megapixels are not kept (named once). In the browser the session is
  made in a Web Worker of its own (W-24), which also stores it in the
  browser's storage itself (its bytes never cross to the page: copying
  and storing a 24-megapixel photo's session there paused the page for
  half a second after each change), closed after each save so its
  memory is given back, and the limit is 50 megapixels (made on the
  page, keeping a 24-megapixel photo froze it for 4 s, and a 50-megapixel
  one took the page's memory, which never shrinks back, to 3.3 GB).
  In the browser, closing the tab (or leaving the page) while an edit is
  not yet kept (its save has not started, or has not finished writing)
  makes the browser ask "Leave site? Changes you made may not be saved"; on
  Stay the save finishes, on Leave the person was told (the last
  edit before closing the tab was lost, because the browser does not wait
  for a write it starts as the page goes away). Once the edit is kept the
  page closes without a question.
- **ST-8 Failure**: storage that is missing, blocked (private browsing),
  full or failing never stops the editor; it says once that settings (or
  the session) cannot be kept here, and carries on. In the browser this
  covers storage that cannot be opened (private browsing, blocked) and a
  session write that fails later (the storage full), said in words: "Open
  images can't be kept here: the browser's storage for this site is full."
  A session that cannot be stored never makes leaving the page ask (ST-7)
  (the web said nothing and its writes waited for good).

## The assistant's key

- **ST-9** The key is kept with the settings: on the desktop in the user's
  own settings file (on Linux and macOS readable only by them); on the web
  in the site's `localStorage`, sent only to the provider the user chose.
  The assistant's settings have a **Forget key** button. The web page loads
  no scripts from elsewhere, so nothing else on the site can read it.
  Each provider has its own key and model (settings sections `KEYS` and
  `MODELS`, one entry per provider): switching providers never sends one
  provider's key to another. The first-run welcome is remembered as
  `ONBOARDING DONE=1`. A setting from before providers had presets
  (`openai` with another server's address) loads as a custom endpoint.

## Acceptance

- **ST-10** Unit tests: settings and looks round-trip through the storage
  module; a session of layered images round-trips; a damaged or missing
  item is ignored. A browser test of the web build: settings, a look and
  an open image survive a reload; with storage blocked the editor still
  runs.

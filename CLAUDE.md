# Pixtorium: notes for Claude

Pixtorium is an approachable, AI-native image editor in Rust (egui/eframe,
desktop and WebAssembly), proprietary, © Igor Plotnikov. Private repo
gazillion101/pixtorium.

## Rules

- The repository is meant to be public. Its lineage is said once, in the
  About box and the site's About section (owner, 2026-10-22: one sentence
  naming the predecessor, with a link to its GitHub repository). Nowhere
  else (code, comments, docs, tests, commit messages) names the products
  Pixtorium grew from or their authors, or tells how a feature was
  recovered: no engine versions, old program or library names, dialog ids,
  settings keys or offsets, no notes on how it used to work.
  Describe what the code does, plainly. `scripts/check_clean.py` checks this
  in the gate.
- The Agda spec in `spec/` is the product owner's: where a rule is open,
  choose what is consistent with the rest of Pixtorium and makes sense for
  the feature, and use Photoshop only as a tiebreak and for names (owner,
  2026-10-24, before that "copy Photoshop"); don't invent rules; the spec
  wins over code.
- Every change comes with tests: unit tests for logic, end-to-end tests
  (`tests/e2e_app.rs`, egui_kittest, by label and role) for UI behaviour.
- Keep the build clean: `cargo fmt`, `cargo clippy --all-targets -- -D
  warnings -A clippy::needless_range_loop`, and the web build
  `cargo build --target wasm32-unknown-unknown --lib`.
- Gating (owner, 2026-11-20): a change lands after `scripts/gate.sh --quick`
  exits 0; the full gate (`--all --web`) runs once a night on main
  (`scripts/nightly_gate.sh`, 06:45, result in
  reports/nightly-gate-latest.txt), and main is pushed after a passing
  night. One gate at a time.
- Full translation is mandatory before a release: every message in
  `locales/*.po` has a translation in all eight languages, and the site's
  `site/i18n/*.json` are complete. New or changed `tr()` text is translated
  in the same change that adds it, not left for later. `scripts/release.sh`
  refuses to run while `scripts/check_translated.py` finds a gap. Report the
  translation state to the owner before cutting a release.
- No subscriptions in the business model; pay once, prepaid credits only for
  cloud costs.

## Commands

```
cargo test                                   # unit, e2e, robustness, models (skip if not downloaded)
env -u LD_LIBRARY_PATH nix develop --command make spec-check   # Agda oracle conformance
                                              # about a minute and under 1 GB. Layer events in Oracle.agda
                                              # are a table (lTable), never one character-pattern clause each:
                                              # that took 30+ GB and hung the machine. Run heavy Agda under a
                                              # cap: systemd-run --user --scope -p MemoryMax=20G ...
                                              # A stale oracle (older than spec/*.agda) fails the run.
scripts/gate.sh --web                         # also builds the site and smoke-tests it in headless Chrome
node scripts/pixel_check.mjs [--update NAME]  # web screens against tests/screens baselines (in gate --web)
cargo run --release -- --driver 8790 [image]  # the app with the GUI driver
python3 scripts/adhoc.py start [image]        # app with driver on a free port, scratch settings
python3 scripts/i18n_extract.py               # after adding or changing tr() text: locales/*.pot, *.po
python3 scripts/psd_corpus.py check           # PSD import vs Photoshop's own pictures (corpus in /mnt/large)
python3 scripts/req_coverage.py --none        # which requirements no test or spec cites
```

## Testing the real window (GUI driver)

`pixtorium --driver PORT` serves MCP at http://127.0.0.1:PORT/mcp with the
editor's tools plus `ui_snapshot` (accessibility tree with refs),
`ui_click`, `ui_type`, `ui_press`, `ui_drag`, `ui_scroll`, `ui_screenshot`,
`ui_wait_for`, `ui_state`. Actions wait until the app is idle. `.mcp.json`
points Claude Code at port 8790. Explore with the driver; turn what you
find into an e2e test in `tests/e2e_app.rs`.

Never drive the user's own Pixtorium window or Ollama heavily; start a
separate instance with scratch settings (`scripts/adhoc.py start`).

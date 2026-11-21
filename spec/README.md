# Pixtorium formal specification

The Agda modules here are the authoritative statement of Pixtorium's rules
where a silent mistake would hurt users. Compiled, the spec is the **test
oracle**: `src/ui/spec_conformance.rs` draws random inputs with proptest and
asks the oracle, live, what the right answer is (method: the spec-oracle
skill of agda-guardrails).

| Module | Rules |
|---|---|
| `Selection.agda` | What the selection becomes after replace / add / subtract / intersect / invert; an empty result deselects |
| `History.agda` | Undo history: edits (pixels or selection), failed or no-op commands, undo, redo, the 50-step limit |
| `Layers.agda` | The layer stack, exhaustively: every layer command (structure, attributes, adjustments, looks, masks, text, moving), pixel edits and geometry, on every kind of layer (pixels, text, adjustment); kinds, masks, opacity, blend modes; which are history steps. Requirements: [docs/requirements/layers.md](../docs/requirements/layers.md) |
| `Panel.agda` | The docked operation panel: open, apply (pinned or not), a failed apply (stays open), cancel, Esc, switching images, the pin |
| `Assistant.agda` | The assistant's request loop: a content edit (remove, generate) is checked before the answer is accepted; the answer's record lists exactly the successful steps. Requirements: [docs/requirements/assistant.md](../docs/requirements/assistant.md) |
| `Crx.agda` | Canon CR3 sensor data (CRX): the box structure, the entropy code, quantization, the inverse wavelet and the mapping to the Bayer mosaic, stated for a decoder; checked against 15 public files. Requirement: [F-6h](../docs/requirements/formats.md); provenance: [docs/clean-room-crx.md](../docs/clean-room-crx.md). Not part of the oracle (`Main.agda` does not import it); type-check it alone with `agda --safe Crx.agda` |
| `Oracle.agda` | Wire adapter: parser, printer, vocabulary with completeness and round-trip proofs |
| `Main.agda` | IO boundary (the only module not `--safe`) |

Requirements come first ([docs/requirements](../docs/requirements/README.md)), then the spec, then the code (product owner, 2026-10-09). Decisions behind the rules (product owner, 2026-10-08): **copy Photoshop**
for selection combining, history and Esc; the docked panel with its pin;
the panel follows the active image like Photoshop's Properties panel. Two
readings of "copy Photoshop" are ours and marked in the modules: intersect
with no selection does nothing, and a command that changes nothing leaves
no history step, and a merged-down layer is shown (Photoshop's behavior
with a hidden lower layer was not checked).

## Checking

```sh
nix develop --command make spec-check   # type-check, compile, run the conformance tests
nix develop --command make typecheck    # Agda only
```

`cargo test` alone skips the conformance tests (with a note) when the
oracle has not been built; `make spec-check` refuses to skip.

The check is not left to memory: `scripts/gate.sh` runs it by itself with
`--all` and whenever a change touches the spec, its build, or code the
oracle checks (`scripts/gate_spec.py` lists those files), and
`scripts/release.sh` refuses to release a commit whose spec check fails.
From a clean checkout the oracle builds in about two minutes and under
1 GB (measured 2026-11-20: type check 26 s, compile 78 s, peak 686 MiB;
GHC at `-O0` saved memory but no time); the gate runs it under a 10 GB
memory cap.

## Relationship to the code

- **Spec wins.** When spec and code disagree, fix the code; changing a
  rule is a decision for the product owner, recorded in the module.
- Implemented by: `engine::workspace::{combine, invert}` and
  `ui::marquee::Selection` (selection), `engine::Document` and
  `ui::doc::Doc` (history), `ui::shell::panel_step` (panel),
  `engine::layers::Stack` (layers).
- Outside the spec, deliberately: soft edges (feathering), painting with
  the brush ("Use for brush" closes the panel), and the undo memory budget
  (very large images keep fewer than 50 steps).
- Also outside it (checked 2026-10-10, nothing to change): what pixels an
  operation produces (grain, glow, halation, looks: unit-tested in
  `ops::develop::film` and `engine::looks`), history step names ("Look:
  Matte": History is by label, abstractly), a look as N adjustment layers
  (`add-look` in `Layers.agda` takes the count, not the look), the
  assistant's providers and prompts (its loop's rules are in
  `Assistant.agda`), onboarding, and the web build's layout.

## What the oracle has caught

- Subtracting from no selection selected "everything but the shape"
  (engine); intersecting selected the shape.
- The engine kept History labels of steps it had dropped, and did not
  apply the step limit to selection changes at all.
- The app lost the redo steps when a command failed after an undo.
- At the 50-step limit, a failed command in the app pushed the oldest
  real step out of the history for good.
- A pixel edit that changed nothing (identity Levels) was a history step,
  in the app and in the engine.
- Flatten did nothing on a single hidden (or masked, text, …) layer.
- Add mask replaced an existing mask instead of being unavailable.
- Painting a text layer back to its old pixels (invert twice) left it
  editable as text; Match colors never made a text layer pixels; and
  geometry that changed nothing made every text layer pixels.
- Rotating a one-layer image with transparency turned the pixels but not
  the transparency (app only).

## Long runs

`scripts/spec_long.sh` runs the same properties with 100 times their cases
and command sequences three times as long (`PIXTORIUM_SPEC_SCALE`), on this
machine, never in CI. The last result is kept in
`reports/spec-long-latest.txt`, and the gate prints it. A failure's shrunk
case stays in `proptest-regressions/`; once fixed, it is added to "What the
oracle has caught" above.

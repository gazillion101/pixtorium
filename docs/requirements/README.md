# Pixtorium requirements

How features are made (product owner, 2026-10-09): **requirements first,
then the Agda specification, then the implementation.** A requirement says
what the user sees, for every case; where the rule is one a silent mistake
would hurt, the Agda modules in [`spec/`](../../spec/README.md) state it
formally and the conformance tests hold the code to it. Open questions are decided by
consistency with the rest of Pixtorium and by what makes sense for the
feature; Photoshop is a tiebreak and the source of names (owner,
2026-10-24; before that "copy Photoshop", 2026-10-08). Readings that are
ours are marked **(ours)**.

Requirement ids (`L-12`) are cited in the Agda modules and the tests.

| Document | Covers | Formal spec |
|---|---|---|
| [layers.md](layers.md) | The layer stack: every layer command on every kind of layer (pixels, text, adjustment), masks, opacity, blend modes, pixel edits, geometry, history | `spec/Layers.agda` (exhaustive) |
| [usability.md](usability.md) | The ad hoc usability pass: what was found, what was changed (UX-1 to UX-28), what is open | e2e and unit tests |
| [site.md](site.md) | pixtorium.com: landing page, the editor at /app/, AWS hosting and deploys | browser checks |
| [agents-connect.md](agents-connect.md) | Connecting Claude Code, Codex, Claude Desktop (stdio bridge); ChatGPT not reachable locally | unit and e2e tests |
| [brush.md](brush.md) | The brush's effect selector: common effects, recent ones, any operation | e2e tests |
| [move-tool.md](move-tool.md) | The Move tool: dragging, nudging and transforming layers | `spec/Layers.agda` (`offset`, `transform`) |
| [shapes.md](shapes.md) | The Shape tool: rectangles, ellipses, lines and arrows drawn on a layer | unit and e2e tests (a shape is a pixel edit, L-70: no spec change) |
| [localization.md](localization.md) | The interface in other languages: what is translated, choosing the language, fonts, right-to-left | unit and e2e tests |
| [psd-adjustments.md](psd-adjustments.md) | Photoshop adjustment layers on import | unit tests (numeric) |
| [psd-complete.md](psd-complete.md) | Photoshop fill layers, layer styles and the remaining adjustments (six new operations) | unit tests (numeric) |
| [storage.md](storage.md) | Settings, your looks and the open images kept between sessions (files on the desktop, browser storage on the web) | unit tests, browser test |
| [inpainting.md](inpainting.md) | Remove object on large areas | model tests (numeric) |
| [old-photo-repair.md](old-photo-repair.md) | Repair an old photo: the damage found, shown and corrected, then filled, nothing else changed (PROPOSED) | model, unit and e2e tests (planned) |
| [commands-audit.md](commands-audit.md) | Every command and operation: keep, merge or retire | — |
| [on-device-models.md](on-device-models.md) | Commercially licensed models run on the computer: object selection (SAM 2.1) and the rest of the On-device models milestone | unit, model and e2e tests |
| [training-data.md](training-data.md) | Free corpora whose terms allow training models we ship, and how each task would be trained (ML-4) | — |
| [competitor-gaps.md](competitor-gaps.md) | Effects and tools competitors and plugins have that we do not, with the issues and an order (research of 2026-11-04) | — |
| [layer-styles.md](layer-styles.md) | Layer styles: drop shadow, glows, bevel and emboss, stroke, overlays (#584) | `spec/Layers.agda` (the count and the commands), unit and e2e tests |
| [beauty.md](beauty.md) | Beauty and Reshape face: portrait retouch from on-device face points (Filters › Face & skin) | unit, model and e2e tests |
| [formats.md](formats.md) | Opening and saving files: orientation, animation, color profiles, formats we cannot read | unit tests |
| [geometry.md](geometry.md) | Resampling when rotating, straightening and resizing | unit tests (numeric) |
| [assistant.md](assistant.md) | The assistant's policy: tools for adjustments, on-device models to find and remove, a picture model to add or replace, a check after every content edit, and an honest record | `spec/Assistant.agda`, `spec/Layers.agda` (L-90) |
| [ai-enhance.md](ai-enhance.md) | AI photo enhancement: denoise, sharpen, upscale | model tests (numeric) |
| [distribution.md](distribution.md) | Desktop installers and downloads | scripts and release checks |
| [model-licenses.md](model-licenses.md) | The audit of every model's license and the rules for choosing models (ML-1 to ML-10) | — |
| [privacy.md](privacy.md) | What the program and the site say about privacy, and what keeps it true | unit and site tests |
| [region-edit.md](region-edit.md) | Edit the selection with AI, at full resolution | proposed |
| [styles-provenance.md](styles-provenance.md) | The painting styles: provenance and training | — |

Status words: **done** (implemented and tested), **specified** (spec and
tests exist, code may lag), **proposed** (awaiting the product owner).

# Edit the selection with AI, at full resolution

Status: **proposed** (issue #512; asked by a photographer on GitHub and
Reddit, 2026-10-28). Needs the owner's decision on the open points before
code. Outside the formal spec until it changes a layer rule.

## What exists

Edit › Generative fill… (AS-89) already is the command for a person: with a
selection it asks "What should be there?", sends the area and its mask to
the picture model chosen under Pictures (AS-31), and places the result as a
layer masked by the selection, one History step (AS-30). Agents get the two
halves, `generate_material` and `generate_place` (AS-33). The rest of the
photo is not touched, and a test shows it on a 24 MP picture (RE-2).

Decided by the owner (2026-10-28): the first version keeps the user's own
picture model (no on-device model) and places the model's result at the
model's resolution, saying so (RE-3 as "A"). Carrying the photo's own detail
over (RE-3 in full) is a follow-up.

## Requirements

- **RE-1 A command.** With a selection, **Edit › Edit selection with AI…**
  (also in the command search and the selection's context menu) asks for a
  prompt and runs it with the picture model chosen under **Pictures**
  (AS-31). With no selection it says to select first. It needs no chat.
- **RE-2 Only the selection changes.** The result is a new layer above the
  active one, masked by the selection (with its feather), so it can be
  hidden, moved or masked further. Every pixel outside the selection's mask
  is identical to before (a test compares them bit for bit on a 24 MP
  picture; it exists today for `generate_place` and for an operation on a
  selection). The picture keeps its size and color profile.
- **RE-3 Full resolution inside** (first version: honesty only; the
  detail carry-over below is the follow-up). When the area is longer than
  1024 pixels the command says, after placing, that the result is softer
  than the rest of the photo.
  **Option (owner, 2026-10-28): "Match the photo's grain in a large area"**
  in the Generative fill panel (off at first), and `match_grain` on
  `generate_place`. For an area the model saw scaled down to less than 0.75
  (longer than about 1400 pixels), the model's result gets the fine texture
  of the photo around the selection (the detail pass of Remove object, I-2),
  keeping its colors. Acceptance: the fine-detail energy inside is within
  25 % of the surroundings, nothing outside the selection changes, and a
  smaller area is left as the model made it.
  The full requirement: A selection larger than the model's
  working size is not simply scaled: the model's result gives structure and
  color, and the detail (grain, texture) of the original is carried over at
  full resolution, as the second pass of Remove object does
  (`docs/requirements/inpainting.md`, I-2). Acceptance: the high-frequency
  energy of the edited area is within 25 % of its surroundings, with no seam
  at the selection's edge.
- **RE-4 One step.** The edit is one History step and can be undone; the
  prompt is kept in the step's name.
- **RE-5 Honest failure.** No picture model set, no key, a refused or empty
  answer: the command says what to do (open Pictures) and changes nothing.
- **RE-6 Agents.** The same two tools stay; `generate_place` takes the
  full-resolution path of RE-3 when the selection is larger than the model's
  size.

## Open points for the owner

1. The model: the user's own (Pictures: key, local server) as now, or also an
   on-device model; none ships today that makes new content.
2. Whether RE-3 is part of the first version, or the first version places
   the model's result at the model's resolution and says so.

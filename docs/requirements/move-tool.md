# The Move tool

Status: **specified** (L-60 in layers.md and `spec/Layers.agda`).

- **M-1** The Move tool is the first tool in the tool bar; **V** selects it
  (Photoshop).
- **M-2** Dragging on the picture moves the **active layer** by the drag,
  in whole image pixels: one history step "Move layer" when the drag ends
  (L-60). While dragging, the layer's outline is shown where it will land,
  with an arrow from where the drag began.
- **M-3** The arrow keys move the active layer by 1 pixel, with Shift by 10.
  They act only while the Move tool is chosen and no text field has the
  keyboard (the Operation panel may be open). **(ours, UX-118)** A run
  of presses on the same layer, each within 1.5 seconds of the last, is one
  History step: thirty presses are one "Move layer" and one Undo (Photoshop
  records a state per press; thirty undos for a thirty-pixel move was
  judged a bug). Any other step, another layer or a pause starts a new
  step. The drag (M-2) is always its own step. This is the interface's
  rule for keys only: the command itself (`layer` move, L-60) and the spec
  are unchanged, so an agent's moves stay one step each.
- **M-4** What moves (L-60): a pixel layer's pixels and its mask; a text
  layer's text and its mask (it stays editable; its place in the Text
  dialog follows); an adjustment layer's mask only; an adjustment layer
  without a mask does not move. Pixels moved off the image are gone; what
  is uncovered is transparent.
- **M-5** Agents: `layer` action `move` with `dx`, `dy`.
- **M-6** Out of scope for now: moving several layers, auto-select by click.

## Transform handles

Status: **specified** (owner, 2026-10-23, from the competitive review: every
editor people pick instead of Photoshop lets them grab a corner). Photoshop's
Move tool with "Show Transform Controls" on, and its Free Transform, are the
reference; ours commits by itself instead of waiting for Enter.

- **M-7 The frame.** With the Move tool chosen, the active layer's content
  is shown inside a frame with eight handles (four corners, four sides):
  around the opaque pixels of a pixel layer (where its coverage is above
  0), around a text layer's text, around what an adjustment layer's mask
  shows. With a selection on a pixel layer, the frame encloses the
  selection instead (M-11). No frame for a group, for an adjustment layer
  without a mask, or for a layer with nothing in it; the status line says
  why.
- **M-8 Handles.** Dragging a corner scales from the opposite corner,
  keeping the proportions; with Shift, freely. Dragging a side scales that
  axis only. Dragging just outside a corner (the cursor shows a turn)
  rotates about the frame's center; with Shift, in steps of 15°. Dragging
  inside the frame moves (M-2). On a small frame the inside wins: inside
  it a handle reaches only a quarter of the frame's shorter side on screen
  (at most 7 points), so a press on a short line of text moves it; from
  just outside the handles reach as usual. The frame is drawn 2 points
  outside the content so its line does not hide the content's edge. The arrow keys nudge as before (M-3). The
  frame, its handles and the result are drawn live while dragging.
  Handles and the turn zone work where they fall off the picture too (a
  layer as big as the picture, or one scaled past its edge): the area
  around the picture takes the Move tool's drags, as it does the crop
  frame's.
- **M-9 One resampling.** The first handle drag opens a transform: from
  then on the layer shows the result, resampled (bilinear) from the content
  as it was when the transform opened, however many drags, scalings and
  turns follow, so quality is lost once, not per drag. On a big picture
  (2 megapixels or more) seen at half size or less, a drag is shown on a
  copy reduced to about the size it is seen, and the picture is resampled
  at full size once, when the drag ends (a 4000 × 3000 layer took 0.4 s
  per pointer move). The transform
  closes as **one** History step, "Transform layer" (or "Move layer" when
  it only moved, L-60), when Enter is pressed, another tool is chosen,
  another layer becomes active, another image is shown, an operation's
  panel or a dialog opens, or any other command runs, an operation applied
  from its panel included (it closes first, as its own step, then the
  command runs). Escape, or Undo
  while a transform is open, cancels it: the content is as it was, and no
  step is recorded. A drag that changes nothing opens nothing.
- **M-10 Text stays text when it can.** Moving and proportional scaling
  keep a text layer editable (its place and size change). Rotation or
  free scaling makes it a pixel layer (L-52); the status line says so
  while such a drag is made.
- **M-11 With a selection** on a pixel layer the selected pixels are
  transformed: they are lifted out (what they leave is transparent, or
  white on the bottom layer, as Clear, L-72), placed transformed, and the
  selection afterwards covers where they landed. Soft edges carry as
  coverage. On text and adjustment layers the selection is ignored and
  the whole layer is transformed.
- **M-12 Masks and the edge.** A layer mask transforms with the layer
  (L-60). Pixels transformed off the image are gone and what is uncovered
  is transparent (M-4); on an adjustment layer, where only the mask moves,
  what it uncovers is hidden, so only what the mask showed moves. The
  image itself does not change size.
- **M-13 Locks (L-18).** The position lock refuses moving and
  transforming; the image-pixels lock refuses scaling and turning but
  allows moving; both are said in the status line, until another layer
  command or transform goes through.
- **M-14 Agents:** `layer` action `transform` with `scale` (or `scale_x`
  and `scale_y`), `degrees`, `dx` and `dy`, about the content's center; one
  History step with the same rules (M-9 to M-13).


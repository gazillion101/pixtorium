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
- **M-6** Out of scope for now: moving several layers, auto-select by click,
  moving the selection's content (Image › Move does that).

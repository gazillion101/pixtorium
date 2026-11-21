# Layer styles

Status: **specified** in `spec/Layers.agda` (how many styles a layer has and
the commands that change them) and `spec/Oracle.agda` (the wire); the look
of each style is outside the formal spec, as pixel values are, and is
unit-tested. Issue #584; competitor-gaps.md (Photoshop's Layer Styles, which
designers expect). Readings marked **(ours)** were chosen on 2026-11-05 as
consistent with the rest of the layer rules, Photoshop deciding only names
and the tiebreak (CLAUDE.md); the product owner may overrule them.

## The model

A **layer style** is an effect drawn from a layer's shape, kept on the layer
and editable: it follows the layer when it moves, is hidden with it, and is
undone like any change. A layer has up to nine styles, **at most one of each
kind**:

| Kind | What it draws |
|---|---|
| Drop shadow | a soft shadow of the shape behind it, offset by an angle and a distance |
| Inner shadow | a shadow cast inside the shape's edges |
| Outer glow | a soft light around the shape's edge, outside |
| Satin | soft, wavy shading inside the shape, from two shifted and blurred copies of it, as satin cloth folds (angle, distance, size, inverted or not) |
| Inner glow | a soft light along the shape's edge, inside |
| Bevel & emboss | highlights and shadows that raise or sink the shape's edge (inner bevel, outer bevel, emboss, pillow emboss) |
| Stroke | a line along the shape's edge, outside, inside or centered |
| Color overlay | the shape filled with a color |
| Gradient overlay | the shape filled with a gradient |

Each has its own settings (color, blend mode, opacity, size, angle, ...);
those are not in the formal spec. The spec knows only **how many** styles a
layer has (0 to 8): the layer attribute `styles`.

The shape a style is drawn from is the layer's pixels where they are
opaque, as the layer mask leaves them visible (the layer's own opacity and
blend then apply to the layer and its styles together). Styles are drawn in
a fixed order, from the back: drop shadow, outer glow, an outside stroke,
the layer itself with color and gradient overlay on it, inner shadow, inner
glow, bevel, an inside or centered stroke. An outside stroke covers every
pixel the layer covers at all (any alpha), grown by its size, except the
layer's opaque pixels, and lies under the layer, as Photoshop draws it
(#593): a layer fading to transparency is ringed past its faintest pixels and
its see-through pixels show the stroke, while an opaque shape with a low fill
opacity does not.

## Commands

"Changes" decides whether the command is a history step (L-3); a layer with
**Lock all** (L-18) refuses every one of them.

- **L-130 Which layers have styles**: pixel, text and group layers. An
  adjustment layer has none, and the commands below do nothing on it (L-3:
  no step, and the app says why).
- **L-131 Add a style**: on a layer that can have styles and has fewer than
  nine, it has one more, a step. At nine (one of each kind) nothing
  happens. The Layer menu offers the kinds the layer does not have yet.
- **L-132 Change a style**: changes iff its settings differ afterwards. Needs
  a style on the layer.
- **L-133 Remove a style**: one fewer, a step. Needs a style on the layer.
- **L-134 Clear styles**: none left, a step iff it had any.
- **L-135 Paste styles**: the layer's styles become the copied layer's
  (*n* of them): a step iff the number or the settings differ.
  Copying is not a step.
- **L-136 What the other commands do to styles** **(ours)**:
  - **Duplicate** copies the styles with the layer (L-11).
  - **Merge down** and **Flatten** draw the styles into the pixels (their
    result is a plain pixel layer, L-14, L-15: no styles). **Merge group**
    does the same.
  - **Ungroup** drops the group's own styles; its layers keep theirs.
  - **Rasterize** (L-53, text to pixels) keeps the styles.
  - Moving, transforming, hiding, opacity and blend do not change them.
  - A new layer, a look's adjustment layers and a generated layer start with
    none.

## Drawing

- **L-140** Each style is computed from the layer's visible alpha at the
  size of the picture (the layer's offset included), in 8, 16 and 32 bits
  alike (16 and 32-bit layers are drawn in float). The styles below the layer
  are drawn onto what is below it, then the layer in its blend mode, then the
  styles above it, each style in its own blend mode at its opacity times the
  layer's (as Photoshop draws them, and as separate layers would): a glow in
  Screen lightens the picture under it. A clipped layer clips its styles too:
  they change the color only where its base shows. A base's **interior
  effects** (color and gradient overlays, satin, inner glow) are drawn above
  the layers clipped to it, over the group's color only, so the styled
  shape's overlay tints what is painted inside it (the owner, 2026-11-20; as
  Photoshop does by default). The base's shadow and outer glow go under the
  group, and the clipped layers show only on the base's own pixels, not on
  them. A PSD whose base has Blend Interior Effects as
  Group on and Blend Clipped Layers as Group off opens with them under the
  clipped layers, as Photoshop draws that file.
- **L-141** Sizes (blur, distance, stroke width) are in pixels of the
  picture; a preview on a smaller copy scales them (UX-56). A shadow's or
  glow's blur of size S reaches S pixels past the shape and no further (two
  box blurs of radius S/2), as Photoshop's does: fitted on its shadows,
  glows and inner shadows, within one level on average (#594). A glow is
  drawn with Photoshop's default Range of 50 %: its blurred coverage
  doubled, at most full. A shadow's or glow's Spread makes solid what
  the shape covers more than (1 − spread)^20 before it grows: half and more
  with a small spread, nearly all of a soft shape's fringe with a quarter,
  so a soft shape's shadow spreads as far as its fringe reaches (fitted on
  Photoshop's shadows of hard and soft shapes, psd-tools'
  drop-shadow-spread file: 0.9% of pixels off instead of 12%).
- **L-142** A style can be switched off without losing its settings (an eye
  in the Layer style panel); a switched-off style still counts in L-131.
- **L-143** The Layers panel marks a layer that has styles (**fx**), and
  clicking the mark opens its styles.
- **L-144** The file formats that hold layers keep styles: OpenRaster in the
  stack's own data (the session too); formats that cannot (PNG, JPEG, ...)
  draw them into the pixels on export, as flattening does (L-15).

## Tests

- Spec (`spec/Layers.agda`, checked by `make spec-check`): every command on
  every kind of layer: add up to nine and no more, none on an adjustment
  layer, none under Lock all, change/remove/clear/paste as above, duplicate
  keeps, merge and flatten clear, ungroup drops the group's, and each is a
  step exactly when it changes something.
- Unit tests: each style's drawing (a drop shadow lies behind and offset, an
  outer glow outside only, an inner glow inside only, a stroke's three
  positions, overlays cover exactly the shape, a bevel lights one side and
  shades the other, sizes scale, 16 and 32 bits), the order, and settings
  that round-trip through the file data.
- End to end: add a style from the Layer menu, see the fx mark and the
  effect, change it, undo and redo, remove, clear, copy and paste.

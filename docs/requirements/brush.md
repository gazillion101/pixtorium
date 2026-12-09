# The brush's effect selector

Status: **done** (agreed, product owner, 2026-10-09: "yep, do it"). Outside the
formal spec (no layer rules change); e2e tests.

The brush paints with an effect: plain color, or any image operation
applied where the brush passes (Pixtorium's distinctive idea). Until now the effect was chosen by invoking a menu
command while the Brush tool was active, which nothing on screen
explained, and the options bar showed the effect's name next to a "Color"
button that reset it.

- **B-1** The Brush tool's options bar shows **Paints with** and a
  selector naming the current effect. Its list: **Color**, **Clone**,
  **Push** (B-9),
  **Blur**, **Sharpen**, **Lighten (dodge)**, **Darken (burn)**, **Reduce
  noise**; then, if any, the operations recently used as the brush's
  effect (up to five, newest first); then **Any operation…**.
- **B-2** The common effects are presets of existing operations:

| Entry | Paints with |
|---|---|
| Color | the current color (Fill › Color) |
| Clone | the picture offset from a source point (Shift-click sets it, as now) |
| Blur | Blur, gaussian, radius 3 |
| Sharpen | Unsharp mask, amount 150, radius 0.8 |
| Lighten (dodge) | Light, exposure +0.5 stop |
| Darken (burn) | Light, exposure −0.5 stop |
| Reduce noise | Reduce noise, median, size 3 |

- **B-3** **Any operation…** opens the command search listing only what can
  paint (pixel operations that need no other image and no model). Choosing
  one with settings opens it in the Operation panel, whose button reads
  "Use for brush" (as now); one without settings becomes the effect at
  once.
- **B-4** The color swatch shows only while the effect is Color; the
  separate "Color" button is gone (choosing Color does that).
- **B-5** A **Settings…** button next to the selector, for an effect that
  has settings, opens it in the Operation panel with its current values;
  "Use for brush" applies the change.
- **B-6** A paintable menu command chosen while the Brush tool is active
  is for the picture; its panel's "Use for brush" button makes it the
  effect, and the selector shows it (UX-422; before 2026-12-09 it set the
  effect at once).
- **B-7** The hint line says: "Paint with the effect · right-drag restores
  the original · choose Clone in Effect to copy one spot onto another".
  With the Clone effect (UX-86) it says what cloning is and how to
  start: "Clone copies one spot of the picture onto another: Shift-click
  the spot to copy from, then paint where it should go · right-drag
  restores the original".
- **B-8** Acceptance (e2e): choosing Darken (burn) from the selector and
  painting darkens only the stroke; Color shows the swatch, the others don't;
  Any operation… lists only paintable operations; Settings… opens the
  effect's settings.
- **B-9 Push.** The effect **Push** drags the pixels under the brush
  along the stroke, as a smudge or push tool does: the picture is moved
  with the brush, the brush's size sets how much is dragged and its edge
  (Softness) how softly it blends back in. A stroke is one History step
  ("Brush stroke"), right-drag restores the original, painting stays inside
  the selection. The hint line says: "Push drags the pixels under the brush
  along the stroke: size sets how much, a soft edge blends it back in ·
  right-drag restores the original". Acceptance (e2e): with Push chosen,
  a stroke moves the picture's content along (the test picture's red, which
  grows to the right, becomes lower under a rightward stroke) and changes no
  color. Not done: a strength setting.

- **B-10 A Sharp round brush has a soft rim (UX-120).** The default
  Sharp edge no longer leaves stair-steps on a diagonal stroke: a round dab
  larger than 3 pixels paints its one-pixel rim at 40/64 opacity (the inside
  is still full strength). **(ours; Photoshop's 100% hardness is
  anti-aliased; the pixel-hard dab, `pen_weight`, is
  unchanged for the smooth edges and the square dab, which keeps its hard
  edge.)**

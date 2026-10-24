# The Shape tool

Status: **specified** (owner, 2026-10-23, from the competitive review: marking
up a screenshot with a box or an arrow is the most common thing a casual
user does, and six of eight editors on the list have shapes). Outside the
formal spec: a shape is a pixel edit (L-70); e2e tests.

- **S-1 The tool.** **Shape**, key **U**, in the toolbox after Gradient.
  Its options bar: **Kind** (Rectangle, Rounded rectangle, Ellipse, Line,
  Arrow), **Width** of the stroke in pixels (1 to 100, default 4, 0 for
  no stroke on the closed kinds), the stroke's **color** (the current
  color), **Fill** on or off with its own color swatch (closed kinds
  only; a light tint of the starting stroke color to begin with, so a
  fill shows on a new white picture), **Corners** radius in pixels for the rounded rectangle (default
  12), and for the arrow a head at the end of the drag whose size follows
  the width (about four widths long, at least 12 pixels). The options are
  kept in the settings like the other tools' options.
- **S-2 Drawing.** Drag from one corner to the opposite one (a line or an
  arrow from its start to its end). The outline is shown while dragging.
  Shift keeps a rectangle square, an ellipse round, and a line or arrow at
  a multiple of 45°. Letting go draws the shape, antialiased, on the
  active layer as **one** History step named after the kind ("Rectangle",
  "Arrow"…). A drag shorter than 2 pixels draws nothing. Width 0 with
  Fill off (a closed kind) draws nothing either: no step, and the status
  line says to set a width or turn Fill on (L-3). A drag may start
  on the area around the picture (a shape that runs off the edge).
- **S-3 Where it draws.** A pixel edit (L-70), as the Brush: on a pixel
  layer; a text layer becomes pixels (L-52); on an adjustment layer or a
  group nothing is drawn and the user is told to choose a pixel layer.
  With a selection, only inside it. The transparency lock keeps the
  layer's coverage (L-18).
- **S-4 Agents and search.** A catalog operation `shape` (kind, the two
  points, width, stroke color, fill color or none, corner radius) so
  `apply` draws shapes; it is not listed in the menus, since it needs two
  points, which the tool gives. Ctrl+K finds the tool as "Shape" with the
  synonyms arrow, line, box, rectangle, ellipse, circle, annotate, mark up.
- **S-5 Status line.** As the Gradient tool's: what a drag does, and the
  Shift modifier.

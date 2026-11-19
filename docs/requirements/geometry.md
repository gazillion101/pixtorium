# Resampling: rotating, straightening and resizing

Status: **in progress** (quality review of 2026-10-13).
Unit tests in `src/ops/transform.rs` and `src/ops/develop/geometry.rs`.

- **G-1 Rotate and Straighten are bicubic.** Turning a picture by an
  angle that is not a multiple of 90 degrees samples the source
  bicubically (Catmull-Rom), as Photoshop's default does, so fine detail
  survives: on a detailed photo the turned picture keeps at least 85 % of
  the unturned picture's edge energy (mean absolute Laplacian) where bilinear kept
  about 65 %. Multiples of 90 degrees move pixels exactly, as now.
- **G-2 Shrinking averages.** Making a picture smaller (Resize,
  Image › Size, Export with a longest side, and every internal scale-down
  such as the models' inputs) gives each new pixel the mean of the source
  area it covers, so fine detail (foliage, fabric, text) becomes its average
  color instead of speckle and moiré: a one-pixel black-and-white
  checkerboard shrunk to half is an even gray (128), and to a third stays
  between 113 and 142 (blocks of four or five white pixels out of nine),
  where sampling gave black and white. Enlarging is unchanged.
- **G-3 Straighten finds the tilt from long straight lines (#673, owner
  2026-11-18: "do work on them to completion").** With `auto`, Straighten
  (and the assistant's "level the horizon") turns the picture by the angle
  its long straight lines lean: a horizon, a shoreline, a building's walls.
  For every angle within 15 degrees of level, in tenths, the edge pixels
  running at about that angle (or at right angles to it) are counted across
  their lines; a long line piles up in one narrow band, clutter spreads
  thin, and the angle with the most concentrated bands wins, refined
  between tenths. With no line covering a fifth of the picture's side, or
  no angle clearly above the rest, it says there is nothing to go by
  rather than guess. Before, every edge pixel voted for its own angle and
  the winner had to hold 8 % of the vote: on real photos it held 1.5 to 7 %
  and none of 22 tilted copies was found. Measured after: the tilt of 24 of
  30 tilted copies of fifteen photos was found within a degree of the
  photo's own reading (the misses: a lake, a campfire under trees, river
  rocks, with no long line). Tested: `the_tilt_of_a_picture_is_found`
  (drawn scene, level, noise), `the_tilt_of_a_real_photo_is_found` (the
  house, the cathedral and the skyline samples, turned and cropped).
  A hazy horizon is not a sharp line: over a far valley the sky fades into
  the land, and the leaves, a person or a post in front give stronger
  edges. When the edge count finds nothing, the sky's lower edge is tried:
  the open sky of Select sky (UX-135) is found, and a straight line is fitted
  to where it ends in each column, leaving out the columns that disagree (a
  person's head, a tree against the sky). The line counts when at least half
  the columns lie on it, spread over at least three fifths of the width, and
  it leans less than 15 degrees; the edges' answer, when there is one, is
  always taken first (owner, 2026-11-19, a hazy valley behind a person:
  "there is a clear horizon there"; the edge count read it within a degree but
  its longest line covered 16 % of the width; the sky's edge gave the same
  angle with 65 % of the columns on one line).
  When there is nothing to go by, the panel says so at once, in words for
  people and in the interface's language, with the way out: "Straighten
  found no horizon or long straight edges to level by: turn off Auto and
  set the angle by hand." (owner, 2026-11-19: the panel said "The preview
  could not be made; Apply may say why", because the reason was written as
  a tool's message, "straighten: no horizon …", which UX-190 does not show;
  "this error is lousy UX").

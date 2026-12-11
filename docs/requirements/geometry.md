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

- **G-4 Straighten can fill the corners in (owner, 2026-11-19: "this tool
  can be combined with a generative fill", "instead of cutting the
  picture").** A third way with the corners a turn leaves empty, beside
  cutting them away (Crop) and painting them a color: "Fill in" (Corners, G-7). With it, nothing is cut away: the
  canvas grows to hold the whole turned picture, as without Crop, every
  layer, its transparency and its mask turned on it, and the empty corners
  of the picture (the opaque bottom layer) are painted in from what is
  around them by the fill Remove object
  uses, a model on this computer (LaMa, or MI-GAN when only that is here),
  each empty triangle on its own and whole (cut in two at the middle, the
  halves of a side's triangle were filled apart and showed a seam). Crop is not used
  while it is on. The corners of upper layers stay transparent and masks
  are turned only. As Remove object, it needs that model: without it the
  window offers the download (UX-259); in the web editor it says it needs
  the desktop app. One History step, named as Straighten's.
  **With a picture model set up** (Pictures in the Assistant panel, AS-31),
  the corners are filled by it instead, as Generative fill does (owner,
  2026-11-19: "i want generative fill, it is supposed to work"; the
  on-device fill left the edge beside a palm trunk a pale blur, a fill at
  the picture's edge having context on one side only): Apply turns the
  picture on the grown canvas (an Auto angle found then), selects the empty
  corners ("Select the empty corners", part of Straighten's step), and runs
  Generative fill on them with no words ("fill in naturally"), in its
  window with "Generating with <model>…" and Cancel; Cancel or a failure of
  the model takes back Straighten too. The result is Generative fill's
  layer and step (AS-89). The preview shows the corners empty, since the
  model is too slow (and may cost) to run on every change. Under the
  setting the panel says which it will be: "The corners are filled by the
  picture model when you Apply." or "The corners are filled on this
  computer, which is slow. For generative fill, set up a picture model under
  Pictures in the Assistant panel." (owner, the same day: with a picture
  model chosen but no key, the slow fill on this computer ran without a
  word). The web editor has no fill of its own: there, without a picture
  model, it says "In the web editor the corners are filled by a picture
  model: set one up under Pictures in the Assistant panel, or use the
  desktop app." (A first
  version kept the picture's size and turned it within its own frame; the
  owner, the same day: "it still cut off some part of the image": the
  picture's own corners turned out of the frame.)

- **G-6 Apply of a shape change takes its preview on a one-layer picture
  (owner, 2026-11-19: "Apply forces recalculation").** A change of the
  picture's shape (Straighten, Rotate, …) previews the flattened picture
  and, on Apply, runs again on every layer and mask. On a picture of one
  plain layer (no mask, no transparency, 8 bits) the preview is what Apply
  would make, so Apply of Straighten takes it, as the effects already do:
  one History step, at once (the other shape changes, Canvas size, Frames,
  Frequency separation, Content-aware scale, make layers, masks or
  transparent areas a flattened preview does not hold, and still run); Straighten's corners filled on this computer are not
  filled a second time. Found on the way: the effects' own Apply from their
  preview had stopped working when the preview's key gained the part of the
  picture a model effect previews (OM-15), since Apply compared a key
  without it; every effect has run again on Apply since. Both now build the
  key in one place. The preview is 8 bits, so a layer of 16 bits (L-111) or
  holding light (L-122) still runs again on Apply, as does Merge to HDR,
  which makes the layer 32-bit. So does a model effect that previews only a square of a
  large picture (OM-15, Denoise and JPEG cleanup): taken as it was, only the
  square was cleaned (found in regression testing the same day; tested by
  `denoise_applies_to_the_whole_picture_not_the_previewed_square`). And only
  up to 12.5 megapixels (a phone photo of 12 is under it): taking a preview
  happens on the page's own thread, and on a 24-megapixel picture it paused
  the page for a third of a second (the web smoke test's W-24 check, 333 ms
  against 167 before); a larger picture runs in the background as before. Tested: `an_effect_applies_its_preview_at_once`,
  `straighten_applies_its_preview_and_says_where_corners_are_filled`.

- **G-7 Straighten's settings depend on each other (owner, 2026-11-19: "the
  ux sucks. Too many checkboxes and they should be dependant").** Crop,
  Fill corners and Background were three settings for one question, what
  happens to the corners a turn leaves empty, and Angle stayed with Auto on
  although it is not used then. Now: **Corners** is one choice, Crop (to
  start), Fill in, Color; **Background** is shown only for Color; **Angle**
  is hidden while Auto is on. A macro or an agent with the old switches runs
  as before: `crop: true` is Crop, `crop: false` is Color, `fill_corners:
  true` is Fill in (the new name wins when both are given). With Fill in
  the preview shows the corners empty; they are filled once, on Apply (on
  this computer that is about half a minute for a phone photo; the texture
  step searches only the area the model saw, not the whole picture each
  time, which halved it), and the note under the setting says so. Apply runs
  in the background worker, which kept its own copy of the shape change: it
  filled the picture's transparency as well, so a corner came out partly
  see-through and the fill took twice as long (owner, 2026-11-19, a
  checkerboard in the top-left corner); it now uses the layers' own (Frames,
  Frequency separation and Auto included), and Apply with Fill in never
  takes the preview, whose corners are empty. On the card, cuDNN chooses its
  convolution method by heuristic (its default first tried every method:
  26 s for the first fill, 12 s with it).

- **G-8 Straighten fills its corners in larger pieces (2026-12-10).** The
  fill sees a long corner 512 pixels at a time, not 384: a photo of 3000 ×
  2000 turned 4 degrees takes about 30% less time (231 s of processor time
  against 324 s, measured on a loaded machine). Compared side by side, the
  filled corners are as sharp, because the texture step lays the
  picture's own detail back over each piece. Batching pieces from the four
  corners into one run of the model was measured too and was slower, so
  the pieces still run one after another. Tested in
  `a_photos_corners_are_filled_in_fewer_pieces`.

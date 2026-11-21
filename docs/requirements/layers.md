# Layers

Status: **specified** in `spec/Layers.agda`, which covers every event below
on every kind of layer. The readings marked **(ours)** were confirmed by the
product owner on 2026-10-09. Pixel values, mask values, text content and fonts
are outside the formal spec; they are unit-tested.

## The model

An image has a **stack** of layers, bottom to top, never empty, and one
**active** layer. Every layer has:

| Attribute | Values |
|---|---|
| identity | a number, never reused within the image |
| visible | shown or hidden |
| kind | **pixels**, **text** (pixels rendered from editable text) or **adjustment** (an operation applied to everything below) |
| mask | present or not (its values are outside the spec) |
| opacity | 0..100 % |
| blend | one of 18 modes: Normal, Darken, Multiply, Color burn, Lighten, Screen, Color dodge, Add, Overlay, Soft light, Hard light, Difference, Exclusion, Subtract, Hue, Saturation, Color, Luminosity |
| locks | any of four: transparent pixels, image pixels, position, all (L-18) |
| clipped | clipped to the layer below or not (L-19) |
| depth | how many groups it is inside (L-100) |
| styles | how many layer styles it has, 0 to 8 (L-130; [layer-styles.md](layer-styles.md)) |

- **L-1** A new image has one layer: pixels, visible, no mask, 100 %, Normal
  (Photoshop's Background).
- **L-2** A layer created by a command is placed directly above the active
  layer and becomes active, unless its requirement says otherwise.
- **L-3** A command that changes nothing is not a history step (as
  `History.agda`'s failed command). A command that cannot apply (wrong kind
  of layer, missing mask, position out of range) changes nothing and tells
  the user why. What a layer holds counts at its own depth: a turn of a
  16 or 32-bit picture whose 8-bit view stays the same (a picture that
  clamps to black) still changes the samples, and is a step.
- **L-4** Selecting a layer and showing/hiding one are never history steps
  (Photoshop's default); every other command that changes the stack is
  exactly one step.

## Commands

"Changes" below decides whether the command is a history step (L-3).

### Structure

- **L-10 New layer**: an empty pixel layer (L-2), visible, no mask, 100 %,
  Normal, new identity. **Paste** (as Photoshop's) makes a new layer the
  same way, holding the pasted picture where it was placed, transparent
  around it; one "Paste" step (the same stack change as New layer in
  spec/Layers.agda).
- **L-11 Duplicate**: a copy of the active layer with every attribute
  (kind, mask, opacity, blend, visibility; text stays editable text) and a
  new identity (L-2).
- **L-12 Delete**: removes the active layer; never the only one (nothing
  happens). The layer below becomes active; deleting the bottom layer makes
  the new bottom layer active.
- **L-13 Move up / move down**: swaps the active layer with its neighbor;
  it stays active. Nothing happens at the top / bottom. **Drag** (as in
  Photoshop's Layers panel): dragging a layer's row moves that layer
  to the place it is dropped (counted from the bottom; past the top is the
  top) in one "Layer order" step; the dragged layer becomes active (as the
  click that starts the drag selects it). Dropped where it was, nothing
  changes and no step is taken.
- **L-14 Merge down**: the active layer is composited into the one below,
  which keeps its identity and place and becomes active; the result is a
  **pixel** layer, visible, without mask, 100 %, Normal (whatever the two
  kinds were: merging an adjustment layer applies it). Nothing happens on
  the bottom layer. **(ours)** the merged layer is visible even if the
  lower one was hidden.
- **L-15 Flatten**: the stack becomes one pixel layer with a new identity,
  visible, without mask, 100 %, Normal, showing the visible result.
  Nothing happens when the stack is already a single such layer
  (Photoshop: unavailable); a single layer that is text, adjustment,
  masked, hidden, not 100 % or not Normal is flattened.
- **L-16 Select *k***: layer *k* becomes active; nothing happens when there
  is no layer *k*. Not a history step (L-4).
- **L-17 Show/hide *k***: toggles layer *k*'s visibility; nothing happens
  when there is no layer *k*. Not a history step (L-4).
- **L-18 Lock** (Photoshop's four locks; the Layers panel's Lock
  buttons, any together): **transparent pixels** keeps edits to the opaque
  pixels: coverage does not change (a fill or brush on an empty spot adds
  none; Clear whitens, as Photoshop fills with the background color);
  **image pixels** refuses every edit of the pixels (painting, filters,
  fills, Clear, Match colors); the layer still moves (the owner,
  2026-10-19); **position** refuses moving the layer; **all** refuses every
  change but the name, the visibility and the place in the stack (pixels,
  position, opacity, blend, mask, text, adjustment parameters).
  Transparent pixels and image pixels are offered on pixel layers only
  (Photoshop offers only position and all on type and adjustment layers).
  Nothing is merged into a layer with any lock (the owner, 2026-10-19).
  A lock protects the layer, and Lock all all of it (the owner,
  2026-10-24: consistency over likeness to other products): under Lock all
  (its own, or its group's, L-100) a command aimed at the layer that would
  change or remove it is refused, so it is also not deleted and not merged
  down. Changes to the stack, not the layer, stay allowed under any lock:
  renaming, showing or hiding, reordering, grouping and clipping (clipping
  changes how it shows, as hiding does). Commands on the whole image
  (size, rotation, crop, flatten) apply to every layer, locked or not. The
  other locks protect only what they name: a layer with them can be
  deleted and merged down. A locked layer can be duplicated (the copy keeps the locks),
  reordered, renamed, hidden and flattened, and changes to the whole image
  (size, rotation, crop) apply to it. The mask stays editable except under
  Lock all (the owner, 2026-10-19). A refused command changes nothing and
  says which lock (L-3). **(ours)** turning a lock on or off is not a
  history step: Undo never unlocks a layer. A locked layer's row shows a
  lock. Locks are kept in the session and in .ora files; agents:
  `layer {action: lock | unlock, lock: alpha | pixels | position | all}`,
  and the layers list names each layer's locks; `unlock` with `all` (or no
  `lock`) turns off every lock that is on, as unlocking a layer in the
  panel does (it said "Lock all was already off" and left the position
  lock on).
- **L-100 Groups** (Photoshop's; Layer › Group layer, Ctrl+G; a
  button in Layers): a **group** is a layer kind that holds the layers
  directly below it that are deeper than it (any depth of nesting, as
  Photoshop). Group puts the active layer (or group, with its contents) in a
  new open group, **Pass Through** (the owner, 2026-10-19: Photoshop's
  default), which takes its place and is active. A group has its own
  visibility, opacity, blend mode, mask and locks; Pass Through (offered for
  groups only) lets its contents blend with what is below it, then fades
  the result back by its opacity and mask; any other mode draws the group
  on its own first (a Normal group keeps an adjustment inside it to the
  group). A layer made while an open group is active goes into it, on top
  of its contents. Moving a layer (or group) up or down: at its group's
  edge it leaves the group; next to an open group it enters it, next to a
  closed one it jumps over it (the owner, 2026-10-19: as Photoshop);
  dragging drops it on the level of the layer above the drop (inside an
  open group, below a closed one). Duplicate copies a group with its
  contents; Merge group (Ctrl+E on a group) makes it one pixel layer that
  looks the same; Flatten as ever. A group's locks hold for everything in
  it (L-18); clipping is between siblings only (L-19): a group's bottom
  layer cannot be clipped out of it, and a group can be a base. Pixel
  edits are refused on a group ("select a layer in it"); Move moves it with
  its contents. Groups are kept in the session, in .ora files and from
  Photoshop files (F-10).
- **L-101 Ungroup, delete a group** (Shift+Ctrl+G): ungrouping removes the
  group and raises its layers a level in its place, the top one active.
  Delete with a group active asks, as Photoshop does (the owner,
  2026-10-19): **Group and contents**, **Group only** (= Ungroup, named
  "Delete group only"), or Cancel; agents say which with `contents`.
  The question is modal (keys such as Ctrl+Z wait for it) and is about
  that group: if another layer or picture becomes active while it is open,
  it closes without deleting anything.
- **L-102 Open and close** a group in Layers (the triangle on its row):
  a closed group's layers are not listed; not a history step.
- **L-19 Clipping mask** (Photoshop's; Layer › Create / Release
  clipping mask, Ctrl+Alt+G): a clipped layer shows only where its
  **base** does, the nearest unclipped layer below; the base and the layers
  clipped to it are a **clipping group**, which goes onto what is below in
  the base's opacity and blend mode (the base's interior effects drawn
  over the clipped layers, L-140), while each clipped layer blends onto
  the group in its own (a clipped adjustment layer changes only the
  group). Create / Release turns the active layer's flag over and is a
  history step; nothing happens on the bottom layer, which is never
  clipped (moving or deleting a layer to the bottom releases it). A layer
  made inside a group (the active layer, or the one above it, is
  clipped) joins it (the owner, 2026-10-19); deleting a base releases the
  layers clipped to it (the owner, 2026-10-19); Merge down keeps the lower
  layer's place in its group, and the merged pixels are the two as they
  looked; duplicating keeps the flag; Flatten leaves one unclipped layer.
  A clipped row is indented under its base with a bent arrow. Kept in the
  session and in .ora files (PSD clipping still opens folded into masks);
  agents: `layer {action: clip | release_clip}`, and the layers list says
  `clipped`.

### Attributes of the active layer (any kind)

- **L-20 Rename**: changes iff the new name differs.
- **L-21 Opacity**: values above 100 are 100; changes iff it differs.
- **L-22 Blend mode**: changes iff it differs. (Linear light, Photoshop's, is one of them; the spec numbers it 19.) Photoshop's other modes are there too, in its order (#596): Linear burn, Darker color, Lighter color, Vivid light, Pin light, Hard mix and Divide (the spec numbers them 20 to 26), with Photoshop's formulas: Linear burn the two added less white; Darker and Lighter color the whole color, the layer's or the backdrop's, of lower or higher luminosity; Vivid light color burn by twice the layer below middle gray and color dodge above, a black or white layer giving black or white; Pin light the darker of the backdrop and twice the layer below middle gray, the lighter above; Hard mix each channel white or black, by Vivid light of the two the other way round (white from half up); Divide the backdrop over the layer. They come from Photoshop files (layers and layer styles) and are kept in OpenRaster files (`pixtorium:linear-burn` ...; other programs show Normal). Dissolve (a random dither) is not there; a Photoshop layer in it is shown as Normal, and the import note says so.

### Adjustment layers

- **L-30 New adjustment layer**: an adjustment layer (L-2), visible, 100 %,
  Normal. With a selection, its mask is the selection (Photoshop);
  without, it has no mask. Operations that change the image's size cannot
  be adjustment layers, nor those that use another open image (Calculate,
  Stitch; as Photoshop's Apply Image and Calculations, the other image is
  used once, not kept in a layer): they are refused saying so, and invalid
  parameters are refused (nothing happens).
- **L-31 Change adjustment**: on an adjustment layer, changes iff the
  parameters differ; on any other kind nothing happens.
- **L-32 Add a look of your own**: *n* ≥ 1 adjustment layers, one per
  adjustment of the look, stacked above the active layer in order, the
  last one active; each masked by the selection if there is one. One
  history step. A look with no adjustments does nothing.

### Masks

- **L-40 Add mask**: the active layer (any kind) gets a mask: the
  selection, or showing everything without one. Nothing happens when it
  already has a mask (Photoshop: the command is unavailable).
- **L-41 Delete mask**: removes the mask; nothing happens without one.
- **L-42 Invert mask**: changes iff there is a mask (the mask stays).
- **L-43 Refine mask edge**: needs a mask (else nothing happens); changes
  iff the refined mask differs.

### Text layers

- **L-43a Paint a mask** (usability pass, UX-37): painting on a layer's mask with the Brush (black hides, white shows) is one content step, "Paint mask", a change of the mask's content like L-43; nothing happens on a layer without a mask. Which of the picture or the mask painting changes is chosen by clicking their thumbnails; it is not part of the layer model.
- **L-50 New text**: a text layer (L-2), visible, no mask, 100 %, Normal.
  Empty text is refused.
- **L-51 Edit text**: on a text layer, changes iff the text, font, size,
  color, place or alignment differ (it stays a text layer); on any other
  kind nothing happens. Empty text is refused.
- **L-52 Rasterizing**: a text layer whose pixels are changed by anything
  other than L-51 or L-60 (painting, fills, filters, adjustments applied to
  it, Match colors, merging, geometry) becomes a **pixel** layer, as
  Photoshop rasterizes type. Nothing else turns a text layer into pixels.
  A text layer is created only by L-50 or by duplicating (L-11) a text
  layer.

### Moving (see move-tool.md)

- **L-60 Move by (dx, dy)**: (0, 0) does nothing. Otherwise a pixel layer's
  pixels and a text layer's text move (text stays editable), the mask
  moving with the layer; on an adjustment layer only its mask moves, and
  without a mask nothing happens. The kind never changes.

- **L-61 Transform** (scale, turn and move together, M-7 to M-14): the
  identity does nothing. Otherwise a pixel layer's pixels and mask change;
  a text layer stays text under a move and a proportional scale (its place
  and size change) and becomes a pixel layer (L-52) under a turn or a
  free scale; on an adjustment layer only its mask changes, and without a
  mask nothing happens. Refused under the position lock; the image-pixels
  lock allows only a move. A group transforms with its contents (as L-100
  for moves).

### Pixel edits

- **L-70 Edit pixels** (brush, eraser, fills, every filter, adjustment or
  effect applied directly, healing, Remove object, pasting, Match colors):
  on a pixel layer, changes iff the pixels differ; on a text layer that
  changes them, it becomes a pixel layer (L-52); on an adjustment layer
  nothing happens and the user is told to select a pixel layer **(ours;
  Photoshop would paint the adjustment's mask)**.
- **L-72 Clear and Cut (UX-122)**: Edit › Clear (Delete or Backspace)
  makes the selected area of the active layer transparent, as much as the
  selection covers it (soft edges soft); on the bottom layer it makes it
  white (Photoshop fills Background with the background color; we have only
  white **(ours)**). It is a pixel edit (L-70): on a text layer that changes,
  it becomes pixels (L-52), on an adjustment layer nothing happens and the
  user is told to select a pixel layer, and it changes iff the pixels differ.
  With no selection it does nothing and says "select an area first". Edit ›
  Cut (Ctrl+X) is Copy and then Clear, as one step. Not while a text field or
  a panel has the keyboard.
- **L-71 Match colors to the layers below**: a pixel edit (L-70) that
  needs a layer below; on the bottom layer nothing happens.

### Geometry

- **L-80 Resize, rotate, flip, crop, straighten, perspective, enlarge, add
  border, canvas size**:
  apply to every layer and mask together; every text layer becomes a pixel
  layer (L-52) **(ours: Photoshop keeps type editable through these; ours
  is simpler and is revisited if users ask)**; changes iff anything
  differs. Nothing else in the stack changes.

### Bits per channel

- **L-114 Image › Mode: 8 or 16 bits per channel** (Photoshop's names:
  "8 Bits/Channel", "16 Bits/Channel"): 16 makes every pixel layer 16-bit,
  its samples exactly what they were; 8 makes every pixel layer 8-bit (the
  samples rounded to levels). A text, adjustment or group layer has no depth
  of its own. It is a history step iff some layer changes depth (L-3), and
  Undo gives the fractions back. A new image, a pasted picture and a new
  layer are 8-bit; opening a 16-bit PNG or TIFF gives a 16-bit layer
  (formats.md F-7). The tick in the menu is on the depth that every pixel
  layer has; with a mix, neither is ticked. The spec has the depth of a
  layer and this event (`set-depth`), and how merging, duplicating and
  flattening carry it (L-113); the values are outside it.

- **L-120 A pixel layer may hold floating-point light** (HDR, #520; owner,
  2026-10-30: "go with half-float", against a 16-bit layer with a headroom
  encoding: operations need to know about light above white either way, and
  floats have no ceiling and are what gain maps and EXR hold). Its samples
  are half-precision floats (16 bits each: about three significant digits
  over a range far beyond white), in linear light (1.0 is the white of an
  ordinary picture; an HDR highlight is 2, 4, 8 or more), in the picture's
  own primaries (formats.md F-4). Coverage and masks stay 8-bit. As with 16
  bits (L-110), the layer's 8-bit picture, what the screen, the 8-bit
  operations and the tests see, is its light encoded with the sRGB curve and
  cut at white; the light rides with it. Light above white is shown at white
  until HDR screens are used (#522). A float layer is 6 bytes a pixel for
  the light besides the 3 of its picture (24 megapixels: 216 MB), and Undo
  counts it.
- **L-121 Image › Mode › 32 Bits/Channel** (Photoshop's name; the tooltip
  says the samples are floating-point light, for HDR) makes every pixel
  layer a float layer, its light exactly what its 8- or 16-bit samples
  were; 8 or 16 Bits from a float layer cut light above white to white. As
  for L-114: a history step iff some layer changes depth (16 to 32 is one),
  Undo gives the light back, the tick is on the depth every pixel layer has.
  The spec's depth of a layer is one of 8, 16 and 32 bits (`Bits`), set by
  `set-bits`, and merging and flattening carry the most of the layers they
  combine; the values are outside it. The assistant's `set_depth` takes 32.
- **L-122 Operations on light above white.** The operations that work in
  linear light run on the light itself, without a ceiling: Light (Exposure,
  Contrast, Highlights, Shadows, Whites, Blacks: nothing is squeezed under
  white as it is on an 8-bit picture), White balance, Vibrance / saturation,
  Clarity and Dehaze, through a selection too (with the Blend at Normal 100 %).
  Any other operation works on the 8-bit picture, as for 16 bits: the pixels
  it leaves alone keep their light, the ones it changes take the new color
  at most white; so do painting and fills. Moving by whole pixels, cropping,
  flipping and quarter turns move the light with the pixels; resampling
  (resize, other turns, transforms) gives the new levels, at most white. The
  live preview and adjustment layers over a float layer show the picture as
  it is shown, up to white (for now).
- **L-123 Compositing and saving.** A stack with a float layer composites
  in floating point (each layer's light encoded with the sRGB curve carried
  on above white, so Normal and opacity keep highlights), and Merge down,
  Merge group and Flatten give a float layer when any layer they combine is
  one. OpenRaster keeps a float layer's light (half floats beside its PNG,
  which other readers show cut at white), so an unsaved session keeps it
  too. Other formats get the picture cut at white (16-bit PNG and TIFF
  write 16 bits); HDR files (OpenEXR, gain-map JPEG and AVIF) are #521.

## Outside the formal spec (unit-tested)

Pixel and mask values, compositing (blend formulas, opacity, masks), text
rendering, names given to new layers ("Layer *n*", "… copy", a text
layer's first line), files (OpenRaster keeps every kind; Photoshop files
open per psd-adjustments.md and the PSD reader's tests).

- **L-81 Filters do not mix in the color under transparent pixels.** When
  a filter (blur, sharpen, glow, noise reduction…) works on a layer that has
  transparency, each fully transparent pixel counts, for the filter, as the
  nearest pixel that shows; the colors under transparent pixels are kept as
  they were afterwards, so an identity filter still changes nothing (L-3);
  on a layer with nothing showing every color is kept, so a filter there
  is no step (it recorded "Vignette" and the rest though nothing showed).
  Before, a white disc cut out on black blurred with a gray rim just inside
  its edge (131 where white was meant), and a dark brush stroke on a new
  layer blurred with a light one. Fills are not filters: they put color where
  there was none. (Transparency itself is not blurred: its edge stays as
  cut.)

- **L-110 A pixel layer may hold 16 bits per color channel.** Its samples
  are kept to 1 part in 65,535 (a 16-bit sample read in and written out is
  within 1 of itself, and an 8-bit picture made 16-bit is exact). Coverage
  and masks stay 8-bit. The 8-bit picture (what the screen and the filters
  see) is each sample cut down to its level, and a byte of fraction per
  sample rides with it; the other formats get the result rounded to levels.
  Mixed stacks composite in floating point, each layer at its own depth.
- **L-111 Operations keep the bits.** Every pixel operation, from the
  panels, the prompt bar, the agent tools or an adjustment layer, run on a
  16-bit layer gives a 16-bit layer, and Undo restores it. The operation
  runs on the picture and on the picture one level up, and the two results
  are taken together, each sample as far between them as its fraction:
  tone operations (levels, curves, brightness, gamma) come out exact to the
  last bit (a strong stretch of a smooth gradient has no bands), the rest
  keep what they leave alone, and an operation that sets itself by the
  picture's own histogram (auto levels, equalize) gives its 8-bit result. Painting, fills and healing lay 8-bit colors, exact
  levels, where they paint and keep the fractions elsewhere. An adjustment
  layer over a 16-bit layer computes at 16 bits.
- **L-112 Geometry.** A move by whole pixels, a crop, a flip and a turn by
  a quarter carry every bit. Anything that resamples (resize, turning by
  another angle, a transform, perspective, enlarge) works at 8-bit
  precision: the layer stays 16-bit, its samples the new levels. Border,
  canvas size and the frame do the same.
- **L-113 Compositing and saving.** Merge down, Merge group and Flatten give
  a 16-bit layer when any layer they combine is 16-bit. Export to PNG and
  TIFF writes 16 bits per channel when any visible layer is 16-bit, with
  coverage when the picture has any (not when the export is scaled,
  sharpened or watermarked: those are 8-bit); every other format writes 8
  bits, as before. OpenRaster keeps each layer as a PNG at its own depth. Photoshop
  files are written at 8 bits. Opening a PNG or TIFF with a profile
  converts it to sRGB at 16 bits (formats.md F-4). A 16-bit stack in
  memory is 6 bytes a pixel for the color against 3 (24 megapixels: 144
  MB), and Undo counts it.

- **L-140 Layers are shared until changed.** A layer's data (its pixels,
  mask, styles) is held behind a shared pointer and copied only when one
  holder changes it. A copy of the stack (the undo step of a layer command,
  the stack an agent reads, a preview) shares every layer's pixels, so it
  costs the list, not the pictures. Not a rule of the spec (nothing a
  person sees changes), a rule of the cost. Finding (stress test, #608):
  with a 100-megapixel picture, every layer command copied every layer for
  its undo step; the 15th Duplicate took 20 s and 1.2 GB more than the 14th,
  now 7.5 s and 0.4 GB (the duplicate's own pixels). Tests:
  `a_copy_of_a_stack_shares_its_layers_until_one_changes` and the whole
  layer suite, which none of it may change.

- **L-141 A resize keeps the light (#652).** A picture that holds light above
  white (an HDR photo, L-120) keeps it through the geometry that does not just
  move whole pixels: a resize, a canvas change, a turn by an angle. The light
  is resampled as a gain over the new 8-bit picture (the ratio of the light to
  the picture's own linear level, per channel, with the Ultra HDR offset of
  1/64, coded a sixteenth of a stop to the byte and carried through the same
  geometry as the picture), and put back over it; uncovered areas have no
  gain. Before, these operations kept the picture and replaced its light by
  the picture's own levels, so a resized HDR photo saved as an ordinary JPEG
  with no gain map. A crop and a turn by a quarter still move the light with
  the pixels (L-122). Test: `geometry_keeps_the_light_of_an_hdr_photo`.

- **L-142 Refine and harden a mask's edge inside the selection (#633).**
  *Layer › Layer mask › Refine edge* (the mask's edge follows the picture,
  for hair and fur) and the new *Harden edge* (a soft edge made steeper,
  for glass, jewelry and the hard edges of packaging: a quarter of the way
  to hidden or shown each side of the middle) work only inside the
  selection when there is one, as every operation does, and in proportion to
  a soft selection; with none, on the whole mask. So the edge to work on is
  chosen with any selection tool, softer where a hair meets the background,
  harder where glass meets it. Both are one history step each, refused by
  the locks like every mask change, say "no mask" when the layer has none,
  and are the tools `layer` actions `refine_mask` and `harden_mask`. The
  spec's event is the same as Refine edge's (the mask's content differs).
  A shadow kept or dropped on its own layer is not part of this. Tests:
  `harden_edge_works_inside_the_selection`,
  `refine_edge_works_inside_the_selection`.

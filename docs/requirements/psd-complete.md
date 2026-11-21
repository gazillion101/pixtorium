# Photoshop files: fills, layer styles, the remaining adjustments

Status: **done** (agreed: "let's finish the list", product owner,
2026-10-09). Measured on the psd-tools files (mean difference from
Photoshop's merged image, levels): layer_effects 108 → 5.7,
fill_adjustments 68 → 28, gradient-fill 12 → 2.7, vector-mask2 71 → 5.0,
effect-stroke-gradient 25 → 11, layer_params 14 → 9.5, layer_comps
15 → 11; 90 of 115 files within 1.5 levels. Not met: X-1's 3-level bound
for files mixing several effects (bevel, satin and glows are
approximations); noise gradients stand in as their mean color.
Builds on [psd-adjustments.md](psd-adjustments.md). No layer rule changes:
everything here creates layers of the kinds `spec/Layers.agda` already
covers, so the formal spec is unchanged; the rules below are numeric and
are checked by unit tests and against Photoshop's merged images.

## Fill layers

- **F-1 Gradient fill** layers (and shapes filled with a gradient) are
  drawn: linear, radial, angle, reflected and diamond gradients; color
  stops with their midpoints; opacity stops; angle, scale, reverse, offset,
  "align with layer" (the gradient spans the layer's bounds: its shape's,
  else its pixels', else, for a fill layer that keeps neither, where its
  layer mask shows it, as Photoshop draws it (#592); else the image). They become a pixel layer (ours: Pixtorium has no live fill
  layers; the gradient tool redraws one), shown through the layer's masks.
- **F-2 Pattern fill** layers (and shapes filled with a pattern) are drawn
  with the pattern stored in the file, tiled from the image's corner, at
  the stored scale; a pixel layer as in F-1. A pattern missing from the
  file is named in the note.

- **F-3 Artboards** keep their background: an artboard (a group with an
  artboard block) whose background is white, black or a color of its own
  gets a layer of that color filling its rectangle, at the bottom of the
  group, named "Artboard background" (Photoshop draws it behind the
  artboard's contents); a transparent background adds none. psd-tools'
  artboard-bgcolor.psd then matches Photoshop's picture.

## Layer styles

- **S-1** Each enabled effect of a layer's style becomes its own pixel
  layer next to the layer, named "‹layer› · ‹effect›", with the effect's
  blend mode and opacity (ours: Photoshop keeps styles live; here they are
  pixels, each editable and removable). Effects below the layer: drop
  shadow, outer glow. Effects above it, shown only where the layer is
  (its coverage folded into theirs): inner shadow, inner glow, satin,
  color overlay, gradient overlay, pattern overlay, bevel and emboss
  highlight and shadow. Stroke: outside (below the layer, around all it
  covers: layer-styles.md), inside or centered (above) on the layer's
  edge. The effects' scale (`Scl `) and the image's global light
  angle apply.
- **S-2** Each effect follows Photoshop's parameters: color, opacity,
  blend mode, angle and distance (shadows), size (blur), spread or choke,
  stroke size and position, gradient or pattern for overlays and strokes.
  A glow's Range (`Inpr`) scales its blurred coverage (L-141; a glow
  whose Range is not 50 % stays drawn as layers under S-5). Contours,
  noise, jitter, the bevel's gloss contour and texture are not
  reproduced (the bevel is approximated from the layer's shape lit from
  the light angle).
- **S-3** A style switched off as a whole (`masterFXSwitch` false) or an
  effect not enabled adds nothing. Several effects of one kind (Photoshop's
  "multi" effects) each become a layer.
- **S-4** The note names the effects that were approximated (bevel and
  emboss, satin) instead of saying styles are not shown.
- **S-5** A layer whose style is made only of effects Pixtorium has as
  layer styles (docs/requirements/layer-styles.md: drop and inner shadow,
  outer and inner glow, color overlay, satin, bevel and emboss with its
  highlight in Screen and its shadow in Multiply, a stroke of a color; at
  most one of each kind shown, in a blend mode the styles have) and no fill
  opacity of its own keeps it as its own editable styles instead of S-1's
  layers, with the effects' settings and the file's global light as their
  angle; an effect switched off is left out (files keep every kind with
  default settings). It looks as S-1's layers do: checked pixel for pixel on
  Photoshop files of psd-tools' test set (50 styled layers, no difference). A
  style with a gradient or pattern overlay, a gradient or pattern stroke, a
  glow of a gradient, two shadows, a blend mode the styles lack (Vivid light,
  Pin light...), or a layer with a fill opacity, is drawn as S-1 says. Blend
  modes are read by either name a file uses ("Scrn" or "screen").
- **S-6** A clipping base's interior effects (overlays, satin, inner glow)
  are drawn over the layers clipped to it (L-140). Clipping opens folded
  into masks (L-19), so they open as layers named after the base and the
  effect ("Shape · Color overlay") just above the last layer clipped to it,
  and leave the base's editable styles. A base with Blend Interior Effects
  as Group on and Blend Clipped Layers as Group off keeps them, under its
  clipped layers, as Photoshop draws that file. Checked on psd-tools'
  clipping-order files against Photoshop's pictures.

## Adjustments

Six new Pixtorium operations, each usable everywhere (menus, adjustment
and filter layers, agents, the brush):

- **A-1 Color balance** (`color_balance`, Adjust): cyan–red, magenta–green
  and yellow–blue (−100..100) for shadows, midtones and highlights;
  preserve luminosity. Photoshop's Color Balance converts to it.
- **A-2 Channel mixer** (`channel_mixer`, Adjust): each output channel as
  percentages (−200..200) of red, green and blue plus a constant
  (−200..200); monochrome. Photoshop's Channel Mixer converts exactly.
- **A-3 Selective color** (`selective_color`, Adjust): cyan, magenta,
  yellow and black (−100..100) for reds, yellows, greens, cyans, blues,
  magentas, whites, neutrals and blacks; relative or absolute. Photoshop's
  Selective Color converts to it (close).
- **A-4 Gradient map** (`gradient_map`, Adjust): maps each pixel's
  lightness to a gradient of color stops (position 0..100, color);
  reverse. Photoshop's Gradient Map converts (stops, reverse; its
  smoothness and dither are not kept).
- **A-5 Threshold** (`threshold`, Adjust): lightness at or above the level
  (1..255) becomes white, else black. Photoshop's Threshold converts
  exactly.
- **A-6 Color lookup** (`color_lookup`, Adjust): applies a 3D lookup
  table (trilinear): `size` N and `table`, N³ colors in `.cube` order (red
  fastest), as read from a `.cube` file. Photoshop's
  Color Lookup converts when the file carries the table as cube data;
  other forms (ICC device links, `.3dl`) are named in the note.

## What is not read

The limits of the import, in one place (owner, 2026-11-06: "document what is
not supported in Photoshop files"). The note shown when a file opens names
what applies to that file (P-2, S-4); the site's Photoshop page lists the
same for users. Each item says what happens instead.

- **N-1 Blend If and knockout.** The blending ranges of a layer ("Blend If"
  in the layer style) and knockout (shallow or deep) are not read: the
  layer blends as if it had neither. Knockout needs an engine feature
  (10 of the psd-tools files differ by it). Blend interior effects as a
  group is read.
- **N-2 Text, smart objects and vector shapes come in as pixels.** A text
  layer is the pixels Photoshop rendered (not editable text; L-50 text is
  Pixtorium's own), a smart object its rendered pixels (not re-linkable or
  re-editable), a shape layer its fill and stroke drawn (F-1, F-2; not a
  vector), and a vector mask is rasterized into the mask.
- **N-3 Approximated, and named in the note.** Layer styles: bevel and
  emboss, satin, and an inner or outer glow whose range is not 50 % (S-2,
  S-4); a pattern overlay may be placed a little off (#598); a noise
  gradient is its mean color. Adjustments: modern Brightness/Contrast,
  Hue/Saturation edits of single color ranges (the master values are
  taken), and every adjustment in a CMYK file (converted in RGB, Photoshop
  adjusts the inks). A layer clipped to a group with a hidden member
  shows differently (#597).
- **N-4 Color modes and depth.** Lab and multichannel files are refused
  ("PSD in Lab color" / "in multichannel"). Bitmap, grayscale, indexed,
  duotone and CMYK files open converted to RGB (CMYK by the plain
  formula, no profile). 16- and 32-bit channels open as 8 bits (32-bit
  linear values tone-mapped); unlike PNG and TIFF (F-7) the depth is not
  kept.
- **N-5 Left out without a note.** Paths, alpha and spot channels, layer
  comps, guides, grids, slices, annotations, the embedded ICC profile
  (F-4 does not apply) and EXIF/XMP metadata (F-13: none is carried in).
  The Dissolve blend mode shows as Normal and is named in the note.
- **N-6 No PSD is written.** Layers are saved as OpenRaster (.ora, F-10)
  and Save never flattens without asking (UX-372); a PSD opened and saved
  back is an .ora or a flat picture, never a PSD.

- **N-7 A shape's fill rule.** A shape whose path crosses itself is filled
  by the rule the file names in its path record (the field after the
  operation: 1 is even-odd, 2 non-zero): a star drawn in one stroke is
  hollow in the middle with the first and solid with the second. Measured
  on ag-psd's `winding-even-odd` and `winding-non-zero` files (9.7% of
  pixels off with one rule for both, 0 now) and on every shape of both
  test sets, none of which gets worse
  (`a_path_that_crosses_itself_is_filled_by_the_rule_the_file_names`).

- **N-8 A scaled pattern is sampled from the pixel's center.** A pattern
  fill or overlay at a scale other than 100% reads its tile at
  `(x + 0.5 - phase) / scale`, from the canvas origin, not from the pixel's
  corner: from the corner the pattern slipped half a source pixel and
  streaked. Measured on ag-psd's `pattern.psd` (Tie Dye at 81%): 4.2% of
  pixels off, 2.2% now, and no file of the other 393 changes
  (`a_scaled_pattern_is_sampled_from_the_pixel_centers`). What is left is
  Photoshop's own resampling of the tile (bilinear fits slightly better).

- **N-9 A group's own styles.** A group's layer style (a drop shadow or
  stroke of the group as a whole) is read, from the newer `lfxs` block as
  from `lfx2` and `lmfx`, and kept as the group's editable styles (S-5)
  when every effect is one of Pixtorium's and the group has no fill opacity
  of its own; before, a group had none. Measured: ag-psd's
  `group-drop-shadows` 13.2% of pixels off, now under 1%, and psd-tools'
  `group-stroke-off-canvas` 15.3%, now 1.7%; no file of the 394 gets worse
  (`a_group_keeps_its_own_drop_shadow`).

## Acceptance

- **X-1** On the psd-tools test files, every file that differed from
  Photoshop's merged image only because of fills, styles or these
  adjustments differs less than before; files with only gradient or
  pattern fills, drop shadows, strokes or color overlays are within 3
  levels on average.
- **X-2** Unit tests: the descriptor reader on built descriptors; each new
  operation against its formula; each conversion on a built block.

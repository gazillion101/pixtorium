# Commands and operations: keep, merge or retire

Status: **decided** (product owner, 2026-10-09: "agreed"); **done**. Every menu command
and every catalog operation (as listed by the MCP tool `list_operations`)
appears once. A command is obsolete when a newer one in Pixtorium does the
same job better, or when its job no longer exists. Retiring removes it from
menus, the command palette, the Gallery and `list_operations`; images and
looks that name a retired operation open with a note, the operation
replaced by its successor where one is stated.

**Keep**: still the best tool for its job. **Merge**: becomes an option or
preset of the named operation. **Retire**: removed, with its successor.

## Retire

| Command / operation | Why | Successor |
|---|---|---|
| Fill › Patch (Full, Horizontal, Vertical) | **decided** (product owner, 2026-10-09), **done**: just interpolation across the area | Remove object; Heal spots |
| Shadows up (`shadows_up`) | Light's shadows slider does it with the guided filter, no halos | Light (shadows) |
| Local contrast (`local_contrast`) | Clarity does it without halos | Clarity (+) |
| Local decontrast (`local_decontrast`) | as above | Clarity (−) |
| De-interlace (`deinterlace`) | interlaced video captures are gone | — |
| Combine › Layer (`layer`) | real layers do it, editable | paste or open as a layer |
| Linear gray/color map (`RgbLinear`) | the same mapping as Levels' input/output range | Levels |
| Gamma (`gamma`) | Levels' midtone slider | Levels |

## Merge

| Command / operation | Into |
|---|---|
| Sharpening (`sharpen`), Heavy sharpening (`heavy_sharpen`) | Unsharp mask, as its "mild" and "strong" presets |
| Spot removing (`despeckle`), True despeckle (`true_despeckle`), Harmonic smoothing (`harmonic_smooth`), Sigma filter (`sigma_filter`), Sharpsmooth (`sharpsmooth`) | one **Reduce noise** with a method: median, outliers, harmonic, edge-preserving, edge-preserving + contrast |
| Expand (`auto_levels`) | Levels' **Auto** button (and stays one click in the palette as "Auto levels") |
| Smoothing (`smooth`), Focus (`focus`) | one **Blur** (box, gaussian) whose negative amounts sharpen as Focus does |

## Keep

| Group | Commands / operations |
|---|---|
| Edit | Undo, Redo, Cut, Copy, Clear (UX-122), Paste, Paste from, Revert area |
| Select | All, None, Invert, Magic wand options, Refine edge, Subject, Object |
| Image | Size (`resize`), Crop to selection (`crop`), Rotate (`rotate`), Flip (`flip`), Move (Image › Move: the selection's content), Deformations (`deform`), Rubber (`rubber`), Warp (`warp`), Custom / Random / Pure deformation, Distort, Rotate area, Straighten, Perspective (keystone and corners), Enlarge (AI), Add border (`border`, UX-109) |
| Adjust | Brightness / contrast (`brightness_contrast`; Photoshop keeps one), Equalize, Curves, Levels, Light, Clarity, White balance, Vibrance / saturation, Hue / saturation, Monochrome (`colorize`), Black & white, Invert, Posterize, Match colors, Color grading, Vignette, Look, Auto enhance |
| Enhance | Unsharp mask, Smartsharp, Custom filter, Demoire (scans), Heal spots, Remove object, Red eye removal, Lens blur |
| Filters | Minimum, Maximum, Contour outlining (`outline`), Emboss, Cleaning background (`clean_background`, for scanned pages: rename "Clean up scan") |
| Fill | Color, Fluctuated color, Textured color, Gradient (all three), Rainbow, Pattern (tiled, scaled, fitted), Stroke selection (`stroke`, UX-123) |
| Effects and artistic | Hand drawing, Mosaic, 3D mosaic, Faceted glass, Scatter, Soft focus, Wind out, Strokes, Engrave, Note paper, Posterize, Water paint (gravity, wind, wash out), Pixel storm, Patches, Oil paint, Automatic brush, Graphic pen, Relief, Color relief, Page curl, Texture |
| Accidents | Burst, Blot, Earthquake, Quicksands, Splash, Black hole |
| Combine | Image calculator, Stitch, Split / combine channels |

The creative effects are Pixtorium's distinctive part and none is
obsolete: a newer tool does not do their job.

## How (decided with the audit, 2026-10-09)

- **C-1 Reduce noise** (`reduce_noise`, Filters): `method` median, specks,
  harmonic, edge_preserving, edge_preserving_contrast (default median);
  `size` window 2..63 (median at most 15; the others odd, even values
  round up; default 3); `gap` 0..255 levels (specks, edge-preserving
  methods; default 32); `degree` 0..100 % (specks; default 35); `contrast`
  0..100 % (edge-preserving + contrast; default 20). Each method gives
  exactly the result of the operation it replaces with the same values.
- **C-2 Unsharp mask** (moves to Filters) gains `preset`: custom (default: `amount`, `radius`,
  `threshold`, UX-312), mild (exactly the old Sharpening), strong (exactly the old
  Heavy sharpening); with mild or strong, the other settings are not used.
- **C-3 Blur** (`blur`, Filters): `method` box (exactly the old Smoothing,
  `size` 2..15), gaussian (`radius` 0.5..100 pixels, standard deviation),
  focus (the old Focus's blur, `focus` 0..255, default 64; see UX-314). Default gaussian, radius 2.
- **C-4 Auto levels**: Adjust › Expand is called "Auto levels" (the
  operation stays, one click); the Levels panel gets an **Auto** button
  that sets the input black and white points to the darkest and brightest
  values of the picture (what Auto levels does), leaving the rest. Both
  leave out 0.1 % of the pixels at each end first (#674, 2026-11-18): real
  scans and photos almost always have a few pixels at pure black and
  white (fourteen old prints and film scans: darkest 0 to 4, brightest 227
  to 255), so the extremes alone stretched nothing. The operation's `clip`
  (0 to 5 %, default 0.1) sets the share; 0 is the stretch from the
  extremes. Tested: `auto_levels_leaves_out_a_few_extreme_pixels`,
  `auto_levels_points_are_the_extremes`.
- **C-5 Menus**: Filters › Smoothing, Sharpening, Heavy sharpening and Spot
  removing become Blur…, Unsharp mask… and Reduce noise…; Adjust › Linear
  gray/color map and Gamma are removed. The command palette, the Gallery,
  `list_operations` and the assistant know only the new names.
- **C-6 Brush**: any pixel operation can be the brush's effect (its panel
  says "Use for brush" when the Brush tool is chosen), so blur, sharpen and
  noise brushes stay after their old commands go. The effect is computed
  for the whole picture once per brush stroke session, as for every
  brush effect.
- **C-7 Old names** in files and looks of your own (adjustment layers,
  looks.json) and from agents: each retired or merged name runs its
  successor, and opening a file says which were replaced:

| Old name | Becomes |
|---|---|
| `despeckle {size}` | `reduce_noise {method: median, size}` |
| `true_despeckle {degree, gap, size}` | `reduce_noise {method: specks, …}` |
| `harmonic_smooth {size}` | `reduce_noise {method: harmonic, size}` |
| `sigma_filter {gap, size}` | `reduce_noise {method: edge-preserving, …}` |
| `sharpsmooth {contrast, gap, size}` | `reduce_noise {method: edge-preserving + contrast, …}` |
| `sharpen` / `heavy_sharpen` | `unsharp_mask {preset: mild / strong}` |
| `smooth {size}` | `blur {method: box, size}` |
| `focus {focus}` | `blur {method: focus, focus}` |
| `gamma {gamma, red, green, blue}` | `levels {gamma}` when all three channels, else `levels {channel, gamma}` for the one channel; two channels: dropped, named |
| `shadows_up {percent}` | `light {shadows: percent}` |
| `local_contrast {contrast}` | `clarity {amount: contrast × 3}` |
| `local_decontrast {degree}` | `clarity {amount: −degree / 2}` |
| `deinterlace`, `layer` | dropped, named |

- **C-8 Acceptance**: each merged method is pixel-identical to its old
  operation on test images (unit tests); every old name in C-7 is accepted
  by `apply` and in an OpenRaster adjustment layer; the retired names are
  absent from menus, palette, Gallery and `list_operations`.

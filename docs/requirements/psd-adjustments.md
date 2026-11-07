# Photoshop adjustment layers on import

Status: **done**: agreed by the product owner (2026-10-09); refined while
building (exact vs approximated named per row; P-5 added).

- **P-1** Each Photoshop adjustment layer below becomes a Pixtorium
  adjustment layer (L-30) with the same name, visibility, opacity, blend
  mode and mask, and parameters converted as stated; it can be changed
  afterwards like any adjustment layer.

| Photoshop | Becomes | Conversion | Exact? |
|---|---|---|---|
| Levels | Levels | each color channel whose record is not the identity becomes a Levels layer on that channel (R, G, B, applied first, as in Photoshop), then the composite record | exact |

The channels of an adjustment's per-channel settings are the file's (#590), for Levels and Curves alike: in RGB red, green, blue; in a grayscale (or duotone, bitmap) file the one gray channel, which is the whole picture (all three of Pixtorium's, exact); in CMYK cyan, magenta and yellow are red, green and blue (Photoshop adjusts the channels as stored, 255 being no ink, so this is exact where there is no black ink), and black's setting and the composite apply to all three (approximated, and noted: Pixtorium works in RGB). A Curves layer with no curves stays, changing nothing.
| Curves | Curves | channel curves as Curves layers on their channels (applied first), then the composite curve; the file's points, the ends held level as Photoshop holds them, and where Photoshop's spline (a natural cubic one) swings past steep points, which Curves never does, points of it added until no input is more than a level off (at most 32) | exact within a level (psd-tools' curves_rgb.psd: 0.0 mean error with Photoshop's spline) |
| Brightness/Contrast, legacy | Levels | v' = (v + brightness − mean)·k + mean with k = 1/(1 − contrast/100) (1 + contrast/100 below zero): a straight line, which Levels' input/output range expresses exactly; the brightness goes in before the contrast scales it (measured on Photoshop's picture, brightness 20 and contrast 57: 0.09 levels of error, 13.5 with the brightness added after; `legacy_brightness_with_contrast_matches_photoshops_picture`) | exact |
| Brightness/Contrast | Curves | brightness moves the midtone, contrast steepens around the stored mean | approximated |
| Hue/Saturation | Hue / saturation, Levels | master hue as the hue shift and master saturation (-100..100, as -255..255) as saturation, in one Hue / saturation layer (its saturation keeps lightness as Photoshop's does, UX-147); lightness as Levels' output range (Photoshop blends toward white or black, which is that range); colorize mode is Photoshop's (fitted on its pictures within a level: each pixel's HSL lightness, moved toward white or black by the lightness, given the hue and saturation), as Hue / saturation taking the color out (gray at the same lightness), Levels for the lightness, and straight Curves on each channel through black, mid gray and white | hue, lightness, taking color out and colorize exact; a saturation boost close |
| Vibrance | Vibrance / saturation | both values | close |
| Black & White | Black & white | the six color sliders as *custom*, tint if on (full strength) | exact for the sliders |
| Exposure | Light, or Curves | exposure alone in stops (linear light, as Photoshop); with an offset or gamma, Photoshop's own curve as Curves (fitted on its pictures within a level: on a 2.2 gamma, the linear value times 2^exposure, plus the offset, to the power 1/gamma), up to 32 points | exact (within a level) |
| Posterize | Curves, or Posterize | up to 16 levels, Photoshop's steps exactly (floor(floor(v·n/256)·255/(n−1)), fitted on its pictures) as a staircase of straight-segment Curves, two points a step; more levels as Pixtorium's Posterize, whose steps differ slightly | exact up to 16 levels; close above |
| Invert | Invert | — | exact |
| Photo Filter | a color fill adjustment layer, Multiply, opacity = density | Photoshop's filter is that blend; "preserve luminosity" is not kept | approximated |

Several Pixtorium layers made from one Photoshop layer are stacked in the
order given, each with the Photoshop layer's name (numbered), visibility,
opacity, blend mode, mask and clipping.

- **P-2** The note shown when the file opens names the adjustments that
  were approximated. Color Balance, Channel Mixer, Selective Color, Gradient
  Map, Color Lookup and Threshold convert too (psd-complete.md, A-1 to A-6);
  an adjustment whose block cannot be read is left out and named in that
  note. What the import leaves out as a whole: psd-complete.md, N-1 to N-6.
- **P-3** Acceptance: each conversion has a unit test on its stored block
  checking the parameters; the exact ones are checked on pixels against
  Photoshop's documented formula (Levels, legacy Brightness/Contrast,
  Hue/Saturation lightness, Exposure); on the real test file with a single
  adjustment outside a pass-through group (Hue/Saturation), the result
  differs from Photoshop's merged image by at most 3 levels on average.
- **P-5** Adjustment layers inside groups stay inside them (L-100): in a
  Pass Through group they change everything below, in a Normal one only the
  group. A group is Pass Through when its divider block (`lsct`) says so,
  whatever its record says (#595: Photoshop writes "norm" there). A group's
  fill opacity fades it as its opacity does (#591), and a Pass Through
  group with a fill opacity is drawn on its own first, as Normal, as
  Photoshop does. A Pass Through group a layer is clipped to shows only
  where its own layers have pixels (Photoshop's picture): one holding only
  adjustments changes nothing, and is read as Normal. A group can be
  clipped (the clipping flag on its folder record): it then shows only
  where the layer below it in its own group does; and a group can be a
  base, its coverage being what its visible pixel layers cover, through its
  mask. Out of scope: knockout.
- **P-4** Clipped adjustment layers (applying to one layer only) keep
  their clipping by masking (as clipped pixel layers do now); the note
  names any that cannot be represented.

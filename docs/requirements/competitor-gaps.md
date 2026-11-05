# Effects and tools competitors have that Pixtorium does not

Research of 2026-11-04 (owner's question: "are we missing any effects that
competitors have, or something prominent in Photoshop plugins?"). It compares
Pixtorium's operation catalog with Photoshop (filters, Blur Gallery, Camera
Raw, Neural Filters, Layer Styles), Lightroom, Affinity, GIMP and the plugin
families people buy: the Nik Collection, Topaz (Sharpen, DeNoise, Gigapixel),
Luminar, Portraiture and retouching panels, glitch and film-look packs.

It is from the author's knowledge of those products and from the catalog,
not from a survey of sales figures; refresh the ranking with real popularity
data (store rankings, forum threads) before committing to a large item.

## What Pixtorium has (the catalog, 152 operations)

Checked from `catalog::all()`, every option and description, not from titles
alone:

- **Adjust (31):** brightness/contrast, auto levels, equalization, curves,
  hue/saturation, smart tune, monochrome, levels, light, clarity, dehaze,
  white balance, vibrance, color mixer, black & white, invert, match colors,
  color grading, dodge and burn, vignette, film grain, glow, halation, look,
  color balance, channel mixer, selective color, gradient map, threshold,
  color lookup (12 built-in tables, .cube files), auto enhance.
- **Artistic (23):** posterize, 3D mosaic, watercolor, pastel, crayons,
  running paint (drips, wind, wash out), pixel storm, patches, flat color,
  painting, oil paint, **stroke painting**, gouache, graphic pen, hand
  drawing, vitrage, relief, color relief, hot wax, page curl, line drawing (AI).
- **Distort (14):** reflections, warp, liquify, rubber, pond ripples, frosted
  window, rippled glass, rain, glass, random/pure/custom deformation, distort,
  rotate area.
- **Effects (13), Texture (3), Accidents (6), Fill (15), Combine (3).**
- **Enhance (15) and Filters (16):** dust and scratches, smartsharp, demoire,
  skin makeup, whiten teeth, brighten eyes, heal spots, remove object (AI),
  remove text (AI), red eye, lens blur, blur, motion blur, unsharp mask,
  noise reduction, denoise (AI), JPEG artifacts (AI), colorize (AI), beauty,
  reshape face, minimum, maximum, contour outlining.
- **Image (13):** resize, enlarge (AI), crop, straighten, perspective
  (keystone and corners), lens distortion, canvas size, frames, scan document.
- **Besides operations:** layers with masks and adjustment and filter layers,
  Looks (gallery of one-click styles, now with a Painted group), the effect
  brush (any effect painted where wanted), selections (subject, sky, object,
  person parts, words, text, color range), HDR (Ultra HDR, gain-map AVIF,
  HDR AVIF, EXR), on-device models, an assistant, MCP agents.

## What is missing

Absent from the catalog (searched by name and by option; "Reflections" and
"Distort" are not kaleidoscope, solarize or spherize).

### Common, cheap, widely wanted (the first batch)

| Gap | Seen in | Issue |
|---|---|---|
| Tilt-shift, radial, zoom, spin and path blur | Photoshop Blur Gallery, Lightroom, Affinity, Luminar | #577 |
| Deblur / shake reduction (deconvolution) | Photoshop, Topaz Sharpen AI | #578 |
| High pass, frequency separation | Photoshop (Other), retouching panels | #578 |
| Lens flare, sun rays, light leaks | Photoshop Render, Luminar Sunrays, Analog Efex | #579 |
| Atmosphere: add fog, mist | Luminar Atmosphere AI | #580 |
| Chromatic aberration removal, defringe, lens profiles | Camera Raw, Lightroom | #581 |
| Solarize | Photoshop | #582 |

### Prominent plugin and Photoshop features

| Gap | Seen in | Issue |
|---|---|---|
| HDR merge, tone mapping, exposure fusion; real panorama blending; focus stacking | Photoshop Merge to HDR, Photomerge; Aurora HDR; Nik HDR Efex | #583 (exposure fusion and focus stack: UX-359; Merge to HDR and Tone map: UX-365; panorama: UX-366) |
| Layer styles: drop shadow, glows, bevel and emboss, stroke, overlays | Photoshop (designers expect them) | #584 |
| Sky replacement, relight | Photoshop, Luminar Sky AI and Relight AI | #585 (replace sky: UX-360; relight open) |
| Portrait bokeh, depth blur from a depth model | Luminar, Photoshop Neural Filters, phone portrait modes | #586 (depth blur from models and maps: UX-361; a depth network open) |
| Content-aware scale (seam carving) | Photoshop | #587 (UX-362) |
| Local control points | Nik Viveza | #588 (UX-363) |
| Graduated filters (ND, color) | Camera Raw, Lightroom, Nik | #589 (UX-364) |

### Fun and shareable (cheap, lower priority)

Halftone and comic dots, glitch and RGB split, pixel sort, dither and ASCII,
VHS and scanlines, kaleidoscope, one-click double exposure: #582. Cartoon
portraits are #555.

### Already planned (on-device models milestone)

Styles (#559), haze removal by model (#548), restyle and edit by instruction
(#553), reflection and moire removal (#551); face restoration, age and
expression filters are not planned (see the model-license and training-data
rules before any).

## What Pixtorium has that they do not

The effect brush for every effect (paint a blur, an oil paint or a swirl
where wanted), agents through MCP, an on-device assistant, painted looks
with randomized strokes, pay once with no subscription.

## Order

1. Blur gallery, deblur and high pass, flares and atmosphere (the batch
   under way): cheap, widely wanted, built on machinery we have.
2. HDR merge and tone mapping (fits the HDR direction, milestone *HDR
   photography*) and layer styles (the biggest hole for designers).
3. Sky replacement, depth blur and relight (need models: licenses first),
   chromatic aberration and lens profiles, graduated filters, local control
   points, content-aware scale.
4. The shareable effects, in any spare week.

Each item is built as Stroke painting was: requirement, tests, the effect in
the catalog and menus, translation in all eight languages, a gate.

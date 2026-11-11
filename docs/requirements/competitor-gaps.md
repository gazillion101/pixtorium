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
| Sky replacement, relight | Photoshop, Luminar Sky AI and Relight AI | #585 (replace sky: UX-360; relight: UX-367) |
| Portrait bokeh, depth blur from a depth model | Luminar, Photoshop Neural Filters, phone portrait modes | #586 (depth blur from the depth model and maps: UX-361) |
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

## Second pass: what people say they need (survey of 2026-11-10)

The first pass above came from the catalog and from knowledge of the
products. This one asks what people write: four searches by audience
(complaints about price, speed and learning curve; AI wishes and
disappointments; photographers; sellers and creators), over Adobe, Affinity,
GIMP, Darktable and Topaz forums, review sites (G2, Trustpilot, Capterra),
Product Hunt and vendor and review blogs. **Limits:** Reddit is blocked to
the search tool; Hacker News and photography forums surfaced little; many
hits are vendor blogs; frequencies are judgments from recurring themes, not
counts; several sources are older than 2024. Treat it as a direction, and
check a large item against a second source before building it.

### What is said most (many sources, every audience)

1. **Pay once, no subscription; no credit meters on AI; no paywalled
   essentials, watermarks or low-resolution free exports.** The loudest
   theme by far: Adobe's generative credits ("not enough credits" mid-job),
   Photoroom and remove.bg credits and free-tier caps, Luminar going
   subscription-only, fear that Affinity will follow after Canva bought it.
   Wasted credits on failed or blank results and cancellation friction are
   named separately. *Fit: the business model is the answer. Cost: none to
   build; a public pledge and honest pages (no ads, no upsells, no remote
   feature gating, credits that never expire, nothing charged on failure).*
2. **Speed and stability on big files** (Lightroom "too slow", merges that
   take hours, crashes after updates, GIMP slow on large canvases). *Fit:
   native Rust and the optimization work; publish measured numbers on
   45 to 100 MP files.*
3. **Easy to learn** (GIMP "dated and confusing"; text on a photo "really
   hard"; Paint.NET easy but Windows only; Photopea ad-supported). *Fit:
   the positioning. Keep measuring it with first-run tests.*
4. **Cutout and background removal that works** on hair, glass and jewelry,
   with a natural shadow, and in batch for catalogs. *Fit: Fine edges,
   Product shadow, Batch exist; hard materials (glass, jewelry) are the open
   part.*
5. **Passport and visa photos that the portal accepts**, including the file
   size limit. *Fit: Passport photo and `max_kb` landed in 0.7.5; more
   countries and a printed 4 x 6 sheet are the gap (below).*
6. **Marketplace-ready product images in one step** (pure white background,
   at least 1000 px, product filling about 85 percent) and the same canvas,
   margins and shadow across a whole catalog. *Fit: Export for platforms,
   Batch with keep-whole margins and Look like exist; marketplace presets
   with a fill check are the gap.*
7. **Object removal without side effects** (the object turned into
   something else, grain not matched, block lines with denoise, a 2048 px
   cap on the patch). *Fit: remove object (AI) exists; check grain
   matching and full-resolution patches.*
8. **Merge and stacking built in, fast and memory-bounded** (HDR,
   panorama; focus stacking is missing in Lightroom and Capture One).
   *Fit: Merge to HDR, Panorama and fusion exist; focus stacking is in
   `ops/fusion.rs` for exposure only; check memory on 45 to 100 MP.*
9. **Gain-map (Ultra HDR) and HDR export that looks right** in Apple
   Photos, Google Photos and Chrome (exports come out dim or without a gain
   map elsewhere). *Fit: done; verify against those three viewers and say
   so.*
10. **PSD in and layered out, no lock-in.** *Fit: PSD import (fidelity
    corpus); layered export is `.ora`; PSD export is not planned.*

### Said by some (a specific audience)

- **Local, offline, private AI; no cloud content filter** that refuses
  harmless photos ("community guidelines" on Lightroom's generative remove).
  A selling point, not a build item.
- **Redaction that destroys the pixels, stripped metadata and GPS**, and
  **metadata that survives** editing and HEIC to JPEG (GPS lost in
  Photoshop). Redact exists; add a "strip location" toggle if Export has
  only all-or-nothing, and test that EXIF, GPS and IPTC survive every path.
- **Screenshot annotation**: arrows, numbered steps, blur and pixelate, and
  finding emails and faces to cover. Shapes and Redact exist; numbered
  callouts do not.
- **Thumbnail and social templates**, one design for every platform size.
  Layouts, Resize design and Export for platforms cover it.
- **Alt text for web images**, suggested on export by the on-device vision
  model. Nobody offers it; cheap with the model the assistant already uses.
- **Restoration of old photos** (scratches, creases, colorize, face
  restoration without plastic skin). Colorize and dust and scratches exist;
  scratch and crease detection is #531; a strength slider and before and
  after belong on any face restoration.
- **Soft proofing and printing** (load a lab's printer profile, rendering
  intent, paper simulation). We have none; cheap to medium.
- **Lens correction** without a profile (a barrel and pincushion slider,
  chromatic aberration, vignette); camera color profiles (DCP import);
  focus-point overlay from the maker note; named snapshots; tethering
  (expensive and fragile; skip).
- **ProRAW and phone files** (Apple ProRAW, Pixel DNG): not tested here.

### What this changes in the order above

1. **Say what we are** (cheap, highest reach): a "pay once, nothing
   metered, nothing watermarked, no ads, offline" page and message set, on
   the landing page and in the store listings, with the measured speed
   numbers. This answers the top three themes without code.
2. **Close the seller and ID-photo loop** (builds on 0.7.5): marketplace
   presets (white background, minimum size, fill percentage, with a check
   that says what is not met), more passport countries and a printable
   sheet of copies, hard-material cutouts with a refine brush.
3. **Photographers' basics we lack**: soft proofing with printer profiles,
   a manual lens correction slider and chromatic aberration (#581), DCP
   import, metadata and location handling on export, snapshots.
4. **Merge on big files**: memory and speed on 45 to 100 MP, focus
   stacking, and a published check of the gain-map export in the three
   viewers.
5. **Alt text and numbered annotations**: small, distinctive, local.

Not found, so not ranked: GIF and video needs, scans and receipts, fonts,
wide-gamut P3 display on the web and Linux, student-specific demand, and
anything from Reddit. A third pass with seller forums (Etsy, Shopify,
Amazon), Hacker News and photography forums would fill these.

## Third pass (2026-11-10): sellers, animation, scans, text, pro forums

Same method and limits as the second pass, aimed at what it did not reach.
The evidence is thinner: Reddit is blocked, seller forums did not open in
search, and much of the seller material is how-to and vendor content, so
frequency means how often a topic recurs in advice, not how many people
complain. What it added:

- **Sellers:** the exact-white background rule (RGB 255, about 18 guides,
  tolerances quoted differ) and a pass-or-fail "will this be suppressed"
  check; square listing images for Etsy and bulk padding to square; mockups
  (frame and scene) as a big template market; garment photos for resale;
  recompression of shadows by the platform.
- **Animation:** GIF "too large" for Slack, Discord and email is the
  recurring complaint, with a known recipe; platform limits are quoted
  inconsistently, so presets need a *last verified* date.
- **Scans:** deskew, whiten, shadow removal and multi-page PDF; receipts with
  local OCR is a stretch.
- **Text:** Arabic and right-to-left shaping fails in image editors; colour
  emoji get flattened; text on a path is wanted by designers (weak evidence).
- **Professional forums:** smart objects (the best-evidenced pro gap), AI
  masks and fill without a subscription (we have them), honest wide-gamut
  display on Wayland and the web, screen-reader and keyboard access to the
  editor (solid evidence, nobody has fixed it), RAW quality (highlights,
  denoise, local masks), vector import, puppet warp, JPEG XL (we read and
  write it: table stakes).

Not found: eBay and variant and color-swap complaints, student-specific
demand, animated WebP demand, anything useful on CLI and plugin wishes
(MCP and macros are our answer), Windows HDR display complaints.

## Work plan

Issues are filed; the numbers are in the table. **Rules:** each item is
requirement, then the Agda spec where the rule is one the spec covers, then
code, tests and translation in eight languages, then a gate; nothing is
released or deployed without the owner.

| Step | What | Issues | Size | Needs the owner |
|---|---|---|---|---|
| 1 | The pledge and the speed numbers: pay once, nothing metered, no watermark, offline | #630 | small | wording; naming competitors (suggest not) |
| 2 | Seller loop: marketplace presets and the suppression check, pad to square, refine brush for cutout edges | #631, #642, #633 | medium | none |
| 3 | ID photo loop: sheets of copies, more countries | #632 | small | none |
| 4 | Export honesty: location apart from camera and copyright, IPTC, round trips through every format | #636 | small | none |
| 5 | Check HDR export in Apple Photos, Google Photos, Chrome; publish what displays where | #639 | small | a Mac, an iPhone or a Pixel |
| 6 | Photographer basics: soft proofing, camera profiles, snapshots, monitor profile | #634, #635, #637, #648 | medium | none |
| 7 | Big-file merge: measure, bound memory, focus stacking; RAW quality benchmark | #638, #650 | medium | none |
| 8 | Text correctness: Arabic and right-to-left corpus, colour emoji | #645 | small | none |
| 9 | Output for places: GIF fit to a size, scans to PDF | #643, #644 | medium | none |
| 10 | Small and distinctive: alt text, numbered callouts | #640, #641 | small | none |
| 11 | Accessibility audit of the editor | #649 | medium | none |
| 12 | Big bets: smart objects, mockups | #647, #646 | large | scope and an Agda note first |
| ? | Vector import, puppet warp | #651 | unknown | in or out of scope |

Order is by reach and cost: 1 to 5 are small and answer the loudest themes
(price, sellers, passports, trust); 6 to 8 serve photographers and Arabic
users; 9 to 11 are medium; 12 waits for a decision. Steps 1 and 5 are not
code. Steps 2, 3 and 4 can run in parallel in separate worktrees (they
touch Export, Batch and the passport dialog, so land them in turn).

### Status of the work plan (2026-11-10, end of the first five-hour run)

Landed on main, not released (0.7.5 is not cut): step 1 the pledge (#630,
W-46); step 2 the store check with a fixed copy and the `marketplace_check`
tool (#631, #642: padding to square is Batch with a square target, Keep whole
and White background); step 3 the passport sheet and the named countries
(#632); step 4 the location choice in Export and Batch (#636, without IPTC
editing); step 6 snapshots (#637); step 7 the measurement of fusion on 45 MP
(#638: about 27 s and 4 GB for three shots); step 8 Arabic in text layers
(#645, without Persian and Hebrew corpora and colour emoji); step 9 the PDF of
the open pictures (#644, without whitening the page) and the GIF size fit
(#643, which the existing Fit to size already did: now tested); step 10 alt
text (#640).

Not done, and why: the refine brush for cutout edges (#633), numbered
callouts (#641: the Shape tool draws into pixels, so a callout needs a
counter and text in that path), soft proofing (#634: the color code reads
matrix profiles only; a printer profile is a lookup-table one, so this needs
an ICC engine first), DCP profiles (#635), the monitor profile (#648: the
display path converts from the picture's profile only), the RAW quality
benchmark (#650), the HDR check in the three viewers (#639: needs a Mac and
a phone), most of the accessibility audit (#649: a first step landed, a test
that every control has a name, UX-406; focus order, keyboard paths and a
screen-reader trial remain), smart objects and mockups (#647,
#646: scope first) and the vector question (#651: the owner's).

### Update of 2026-11-11 (0.7.5 released; a QA run after it)

**Released in 0.7.5:** steps 1 to 4, 6 to 10 of the work plan above, the
questions page (`/faq/`) and SVG and PDF import (#651).

**Found and fixed on main after the release (not yet released):** Canon CR3
and Fujifilm RAF were missing from the Open dialog, the browser picker and
Batch's folder scan (F-32); an SVG could pull a file of the computer into the
picture (F-33, with a guard against a panic in the drawing libraries); a
resize, canvas change or turn by an angle dropped an HDR photo's light (L-141,
#652); a brand's transparent logo got a black box (UX-407); a PDF of several
pages opened only its first page (every page now, #653); the answers of
`save_image`, `save_pdf`, `open_image` and Batch say what was done (UX-408,
#654); snapshots are bounded in memory (UX-409); the passport photo of a big
picture is quick (UX-410) and its window survives the model offers (UX-412);
the store fix draws the product until it fills the share (UX-411); the new
copy-making tools ask for memory (UX-413); the pledge list overlapped the
text in Arabic (W-47); the questions page named the wrong menu for Remove
background.

**Still open from this work:** #639 (Apple's Photos: with the ISO 21496-1
segments it shows the picture flooded, without them as an ordinary picture;
they are off until a reference file from an iPhone or a Pixel 9 is compared
with `scripts/gainmap_dump.py`), #633, #634, #635, #641, #646, #647, #648,
#649 (first step done), #650, #636 (IPTC), #640 (writing the alt text into
the file), #644 (whitening the page), #645 (Persian and Hebrew corpora, colour
emoji), #638 (panorama, tiled merge).

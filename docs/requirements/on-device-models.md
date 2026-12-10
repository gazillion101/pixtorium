# On-device models

Status: **approved** (owner, 2026-10-31: "all of it also makes sense to
integrate", "scratch the non-commercial stuff"; milestone "On-device
models", #526 to #551). Every model here allows commercial use of its code
and weights; its row is in `model-licenses.md` and its entry in
`assets/licenses/models.json`. Each runs on the computer with ONNX Runtime,
is downloaded once on first use (UX-73, UX-259) and is pinned by commit and
checksum. The web editor does not offer them unless a requirement says so.

## Selecting objects

- **OM-1 SAM 2.1 selects objects** (#526). Object selection, the
  assistant's `select {shape: object}` (AS-11) and agents' selections use
  SAM 2.1 tiny (Meta, Apache-2.0; the ONNX export of onnx-community, about
  155 MB) instead of MobileSAM, which it replaces: on the sample portrait a
  click on the hair with one on the face excluded selects the hair to its
  strands, where MobileSAM took in the headband and rounded the strands
  off, and a click on the face selects the skin, not the whole person. The
  picture is read once (about a second) and kept while its pixels stay the
  same (the last four pictures are kept), so the next click or box answers
  in a tenth of a second. Of the
  model's three masks the one it rates best is taken; its low-resolution
  mask is enlarged smoothly before it is cut, so its edge is soft over about
  a pixel and has no speckles. A model folder may hold files in a folder of
  their own (SAM 2.1's weights sit beside its graph under their own names).

## Selecting by words

- **OM-2 Select › By words…** (#527). A box takes a few words ("the sky",
  "earring", "the person on the left", "all the windows") and selects what
  they name, found by Florence-2 base-ft (Microsoft, MIT; onnx-community's
  ONNX export: the picture reader and the decoder at full precision, the
  two parts between them at 8 bits, about 840 MB, since at 8 bits the
  picture reader found the wrong window and the decoder's captions lost
  detail) and outlined by SAM 2.1 (OM-1) from each box Florence-2 draws.
  Words that name a place among several things (left, right, top, bottom,
  middle, largest, smallest, nearest) are resolved by the editor from the
  boxes, not trusted to the model: "the person on the left" takes the
  leftmost of the people found. Without a word of place ("window", "all
  the windows") every box found is taken.
  When nothing is found the selection stays as it was and the message says
  so: "Nothing found for “…”." The selection is one History step, as
  Select subject is, and combines with the selection as the menu's Shift
  and Alt do (add, subtract). The picture is read once and kept while its
  pixels stay the same; on a laptop the first answer takes a few seconds,
  the next about one. Agents and the assistant: `select {shape: words,
  words: "…"}`; `find {words}` answers with the boxes (labels and
  [x, y, width, height]) without selecting, and `describe {detail:
  brief|detailed|paragraph}` with a caption, so a model on this computer
  can see the picture (#539).

## Person parts

- **OM-3 Select › Person ›** (#540): **Person**, **Hair**, **Skin**, **Face
  skin**, **Body skin**, **Clothes** and **Accessories** (hats, glasses,
  jewelry), each in one click, from MediaPipe's Selfie Multiclass model
  (Google, Apache-2.0, trained on Google's own consented pictures; an ONNX
  conversion pinned by checksum, which on the sample photos gives Google's
  own file's answers within 0.0001; 16 MB). The model sees the picture at
  256 × 256; its answer is enlarged smoothly and its edges follow the
  picture (as Refine edge does, over a radius set by the picture's size),
  so hair keeps its outline. Every person in the picture counts (a group
  photo selects every person's hair); a part that is not there selects
  nothing and says so ("No hair found."). One History step; Shift and Alt
  add and subtract as for the other Select commands. Agents: `select
  {shape: person_part, part: person|hair|skin|face_skin|body_skin|clothes|
  accessories}`. The web editor does not offer it.

## Restoring photos

- **OM-4 Filters › Restore › Colorize (AI)** (#528, `colorize_ai`): puts
  natural color into a black-and-white photo with DDColor tiny (Alibaba
  DAMO, Apache-2.0, trained on ImageNet; Qualcomm AI Hub's ONNX export,
  pinned by version and checksum, 228 MB). The model sees the photo's
  lightness at 256 × 256 and answers with the two color channels of CIELAB;
  they are enlarged to the photo's size, their edges made to follow the
  photo's own (a guided filter with the lightness as the guide, over about
  one model pixel), and put on the photo's own lightness, so its detail and
  tones stay its own (the lightness moves by less than 2.5 of 100). On a
  gray copy of the sample portrait the face comes back warm and the top
  red; on the mountain lake the sky comes back blue. **Strength** (0 to
  100, default 100) is how far the colors go from the photo's own to the
  model's (0 leaves the photo alone without running the model; less keeps
  more of a color photo's colors); **Vividness** (0 to 200, default 100)
  scales the model's colors. A selection is colored alone, the model seeing
  the whole photo. No live preview (it runs on Apply, as Denoise does);
  about a second on a laptop. One History step. The web editor does not
  offer it. Found by search with "colorize", "black and white", "old
  photo".

## Text in photos

- **OM-5 Select › All text, Retouch › Remove text, and `read_text`**
  (#529). PP-OCRv4 (Baidu PaddlePaddle, Apache-2.0; the ONNX files of
  RapidOCR's model repository, pinned by commit and checksum, 16 MB): a
  detector finds each line of text as a slanted rectangle (a probability
  map, its pieces turned into the smallest rectangles around them and grown
  by DB's unclip ratio 1.6; lines under a score of 0.5 are left out) and a
  recognizer reads each line from its straightened crop (CTC, with the
  character list the model carries: Chinese, English and symbols). Upright
  text is laid down; text turned upside down is not told from right side up.
  The recognizer seldom says a space, so one is put between two letters
  that are a word's distance apart (at least 6 recognizer steps and 1.5
  times the line's median distance; lines of under four letters are left as
  read): "Fresh coffee and bread" and not "Freshcoffeeandbread". The picture
  is looked at up to 1920 pixels on its long side. A picture
  takes about half a second; the lines are kept for the last four pictures.
  - **Select › All text** selects every line's rectangle; Shift and Alt add
    and subtract as for the other Select commands; a picture with no text
    says "No text found." and keeps its selection. One History step.
  - **Filters › Retouch › Remove text** (`remove_text`): finds the text and
    fills it in as Remove object does (LaMa or MI-GAN, **Expand** 0 to 50,
    4 to start, **Model** best or fast), so a caption, a date stamp or a
    watermark goes with what was behind it. With a selection only the text
    inside it goes ("No text found in the selection." if none); its panel
    shows the removal as a live preview, as Remove object's does (seen in
    the real window: the picture is clean before Apply); the text model is offered first and the filling model after,
    each at its first use (UX-259). On the test photo the three lines go,
    even where a branch crosses them, and the pixels away from them stay
    exactly as they were.
  - Agents: `select {shape: text}`; `read_text` answers with each line and
    its box [x, y, width, height] in reading order (handwriting and
    decorative lettering are often missed: the house sample's Fraktur sign
    is found but read badly); the assistant's prompt names `remove_text`
    for text, a caption or a watermark, and, once the text model is
    downloaded, `read_text` for reading a sign or a label (AS-99). The text
    model is one of the finding models (AS-100). A removal by `remove_text`
    is a content edit (AS-20): it is checked, and once redone at most
    (AS-21).
  - The web editor does not offer any of it.

## Documents

- **OM-6 Image › Scan document** (#546, `scan_document`): flattens a
  photographed page with UVDoc (Tanguy Magne and Pau Ghaffari, MIT, trained
  on its own synthetic and Doc3D pages, both MIT; PaddlePaddle's ONNX file
  of it, Apache-2.0, pinned by commit and checksum, 32 MB): the curves and
  folds of the paper straightened and its perspective undone, the page
  filling the result, as a scanner would give it. The model works at any
  size, so the picture goes in at the size asked and the page comes out at
  it: **Longest side** (256 to 4096, 2048 to start) is the longest side of
  the result, never more than the photo's. A curved page's lines become
  rows again: on the test page the rows' darkness profile is twice as
  sharp (0.22 to 0.47), in 0.2 seconds. The layers are merged into the
  page (a geometry operation that gives the picture back made anew), one
  History step that undo reverses with the layers. The model is offered at
  its first use (UX-259); a picture with a side under 64 pixels is not a
  page and says so ("The picture is too small to be a page: it needs at
  least 64 pixels on both sides.") instead of being enlarged to the
  model's minimum; the web editor does not offer it. Deshadowing
  and cleaning (DocRes) are not part of it.


## Enlarging

- **OM-7 Enlarge (AI) at 2 times is made by Real-ESRGAN x2plus** (#535,
  `upscale`, factor 2): the model draws the detail at twice the size
  directly, where 2 times from the compact 4 times model drew it at four
  times and shrank it. Real-ESRGAN x2plus (the Real-ESRGAN authors,
  BSD-3-Clause; a third party's ONNX conversion pinned by commit and
  checksum, 67 MB) is offered at the first 2 times enlargement (UX-259),
  separately from the compact model, which keeps 3 and 4 times; the
  assistant's and agents' `apply upscale {factor: 2}` need it too. The
  result has no halos or over-dark strokes beyond a plain enlargement
  (UX-105), tiles overlap by 16 pixels (192-pixel tiles for 2 times, 128 for
  the compact model) and show no seam, and a
  picture whose result would pass 200 megapixels is refused as the 4 times
  is, saying "2 times". The web editor does not offer it. Measured on the
  development computer's CPU (24 threads) in the library, for a 1.7
  megapixel portrait: 2 times by x2plus takes 47 seconds, where the compact
  model takes 18 seconds for 4 times (and took 18 for 2 times before), so the
  better 2 times costs about 2.6 times the time; Line drawing (OM-13) takes 2
  seconds on the same picture. (A window drawn by software, as a test
  machine without a graphics card does, takes the cores the model wants and
  doubles these times.)

## Classic and AI side by side

Status: **proposed** (owner, 2026-10-31: "figure out how we reconcile in
UI the classic algos with the neural nets doing the same"; the owner
decides before OM-8 to OM-12 are built). Several jobs now have a classic
algorithm and a neural model: noise (Reduce noise, Reduce color noise and
Denoise (AI)), enlarging (Size and Enlarge (AI)), blocks of a JPEG (Remove
JPEG artifacts, and FBCNN, #545), sharpening (Unsharp mask, and the AI
deblurs, #532 and #547), removing things (Heal and Remove object), color
(Colorize tints, Colorize (AI) paints), haze (#548), selecting (Magic wand
and Select subject). Both are in the product for good reasons: the classic
one is instant, previews live, runs in the web editor, needs no download
and does exactly what its sliders say; the model repairs what no formula
can (real blur, old film, heavy noise) at the price of a download, waiting,
and detail that is invented. The person should not have to know which is
which before choosing.

- **OM-8 One job, one neighborhood.** The AI command sits beside its
  classic in the same menu group, named like the job with "(AI)" after it
  ("Denoise (AI)", "Enlarge (AI)"), never a model's or a brand's name.
  Command search finds both from the job's plain words ("denoise",
  "sharpen", "enlarge", "blocks"); the classic comes first, and the AI one
  is the first for words that ask for it ("AI", "neural", "restore",
  "old"). The web editor lists only the classic one and, in command search
  for a word that has an AI command, one line: "Better with AI in the
  desktop app."
- **OM-9 A Method switch in the panel.** The panel of either command of a
  pair opens with **Method: Classic | AI**. Choosing the other swaps the
  panel for the other command's, in place, keeping what the two share (the
  selection, Strength or Amount as a blend, the preview toggle) and
  dropping the rest. The AI side says what it costs before it is chosen:
  "Uses a 67 MB model (not downloaded yet) · applies in about 20 s · no live
  preview"; choosing it is the offer to download (UX-259), so the model is
  not asked for after Apply. On the web, AI is dimmed with "Desktop app
  only". The classic panel keeps its live preview; the AI one previews on
  a small crop (when the operation allows one) or on Apply (AE-8).
- **OM-10 The default is the one that is ready.** A panel opens on the
  method last used for that job, and on Classic the first time or when the
  model is missing; Pixtorium never downloads or runs a model without being
  asked, and never picks AI because it is "better".
- **OM-11 The assistant and agents keep two commands.** `apply` names the
  command that runs (`reduce_noise`, `denoise`), so an agent says exactly
  what happens, and each description ends with its sibling ("For real
  blur or film grain, `denoise` (AI) does more"). The assistant's prompt
  says: classic for a small touch and for "quick", "slight", "a bit";
  AI for "restore", "fix the blur", "old photo", "make it look like new",
  or after a classic was applied and the person said it was not enough; the
  AI one only where its model is on this computer, else the classic one,
  with a line offering the download (AS-100).
- **OM-8a The parity rule** (owner, 2026-11-01: "if the neural operation
  works not slower than the classic one, there is no point in presenting
  the classic one"). A classic command stays in the menus while its AI twin
  is slower, needs a download, has no live preview or can't paint. When an
  AI command is as fast and as good (measured on the same pictures, see the
  table below) the classic one leaves the menus and search for a **Legacy**
  submenu of its menu, still reachable, still the name `apply` and macros
  use. Measured 2026-11-01 on a 1.7 megapixel portrait: Reduce noise 0.21
  s, Reduce color noise 0.24 s, Unsharp mask 0.17 s, against Denoise (AI)
  17.5 s (80 times slower), Enlarge 2 times 47 s against a plain resize
  that is instant, so no pair is near parity yet; a model that did the
  job in a fraction of a second on the CPU, or a GPU provider (#305), is
  what would move one.
- **OM-12 History and Undo are the same.** Each is one step with its own
  name ("Reduce noise", "Denoise (AI)"); trying the other method after
  Apply is Undo then the other, and the panel's Before/After works for
  both. Nothing runs both at once, and nothing falls back from one to the
  other silently.

## Drawings

- **OM-13 Effects › Paper art › Line drawing (AI)** (#549, `line_drawing`):
  draws the picture as a pen drawing, with Informative Drawings (Caroline
  Chan et al., MIT) in two styles: **Fine** (thin, many lines; the model
  reads any size) and **Bold** (few, heavy contours; the model reads 512
  by 512 pixels, so the picture is squeezed to a square for it and the
  drawing stretched back, its edges steepened so the heavy contours stay crisp). **Ink** and **Paper** are colors (black and
  white to start) the drawing is made in, and **Strength** mixes it with
  the picture (100 % is the drawing alone). The picture goes in at most
  1024 pixels on its longest side, so a large photo's lines are enlarged
  with the drawing. The selection is drawn alone. Both models are one
  download of 34 MB (UX-259), conversions to ONNX of the authors'
  weights by third parties pinned by commit and checksum (MIT stated by one
  of them), and the operation is a step like the other model operations:
  no live preview, not an adjustment layer. The web editor does not offer
  it. The authors do not publish their training data's terms; the
  pictures are photographs and the drawings an artist's (ML-5).

- **OM-23 Effects › Paint & ink › Styles (AI)** (#559, `styles_ai`): paints
  the picture in the look of one public-domain painting. Parameters
  **Style** (nine: Van Gogh, Munch, Kandinsky, Gauguin, Cezanne, Turner,
  Lautrec, Hokusai, Ink landscape; the default is Van Gogh) and **Strength**,
  0 to 100, default 100 (100 is the painting alone, 0 returns the picture
  without running the network). Each style is its own network of about 7 MB
  (a fast style transfer network after Johnson et al.), trained by us on
  public-domain photographs to paint like one painting that its museum
  flags as public domain; what was used, why each is free, how each was
  trained and which styles were tried and dropped is in
  `styles-provenance.md` (ML-7, ML-9). The files are our own, served from
  `https://pixtorium.com/downloads/models/style-<name>.onnx` and pinned by
  checksum (`deploy/README.md` says how to upload them); each is downloaded
  the first time its style is used (UX-259), so choosing another style asks
  for that one.
  - **One scale.** A style is a look at one scale: the picture is read at
    768 pixels at most on its longest side and the painting enlarged to the
    picture's size (a larger picture is not painted in finer strokes, which
    is also why the time does not grow with it: 1 to 2 seconds on the
    processor for any picture, 1.1 s for 6 megapixels). A picture is not
    cut into tiles: the network normalizes each picture as a whole, so
    tiles would be painted in different tones.
  - **Like Colorize, not like Denoise.** It reads the whole picture, so it
    is a global effect: it previews on the reduced copy of a large picture
    (OM-15, UX-56), the brush paints with it from one painting made for the
    picture in the background (OM-14), a selection is painted alone but
    from the whole picture, and it is a step, never an adjustment layer
    (AE-11). Agents and macros call it as any operation (`apply`
    `styles_ai`). The web editor lists it as a desktop effect (UX-188).
  - **Honest quality** (the sample photographs, `styles-provenance.md`):
    very good: Kandinsky, Hokusai, Ink landscape; good: Van Gogh, Munch,
    Gauguin; fair: Cezanne, Turner, Lautrec (subtle, or dark). Seurat,
    Rembrandt and Monet were trained and dropped because they did not look
    like their painting. "Styles from any picture" is a later follow-up.

## Painting with the effects

- **OM-14 The brush paints with the model effects too** (owner,
  2026-11-01: orthogonality, any effect under the brush; "computing only a
  small area on each application does speed up the operation").
  **Denoise (AI)**, **Colorize (AI)** and **Line drawing (AI)** leave the
  list of operations the brush cannot paint with; Remove object, Remove
  text, Lens blur and Heal stay out (they work on a selected spot or a
  clicked point, not on a stroke). Choosing one as the brush's effect asks
  for its model first (UX-259). The effect is made the way the brush
  already makes any effect, once per picture version and per effect, and
  the dabs reveal it, with two differences:
  - **Local effects are made where the brush goes.** Denoise and the fine
    Line drawing work on a small neighborhood, so the picture is cut into
    256-pixel squares and a square is made the first time a dab touches it
    (with the 32 pixels of context around it the operation uses on a
    selection), then kept for the session, so painting over it again is
    instant. A square takes one to two seconds to make for Denoise (the
    first one also loads the model) and a seventh of a second for the fine
    drawing. A stroke over new ground waits for the squares under it (the
    window stops drawing while one is made), so while the brush paints a
    worker makes the squares around the ones it touches, nearest first,
    keeping only the newest wish; the status bar says "Preparing Denoise
    (AI) around the brush…" while it works, and a square the brush reaches
    first is made at once, as before.
  - **Global effects are made once for the whole picture** as before
    (Colorize reads the whole picture at 256 by 256, the bold drawing at
    512 by 512), in the background, and the dabs wait for it.
  The result is what the operation gives at 100 %, blended onto the picture
  by the brush's mode (UX-176) as every effect. Through a selection
  or the brush alike, the local effects compute only the area asked for
  (and its context): Denoise did for a selection already, and the fine Line
  drawing now does too, at the scale the whole picture would have been
  drawn at, so its lines are the same weight whatever the selection.

- **OM-15 A model effect behaves like every other effect** (owner,
  2026-11-01, after choosing Line drawing and seeing nothing happen: "Apply
  for preview is unacceptable. The operation should behave the same. Split
  optional, etc."). Its panel has Preview, Hold to compare and Split, the
  picture shows the effect as soon as the panel is open and again as the
  settings change, and the status line's spinner shows while it is made. The
  model's own result is kept for the pixels it ran on (the last two), so
  moving a slider that only mixes it in (Strength, ink, paper, vividness)
  does not run the model again, and the Apply after a preview of the same
  pixels is instant. How the preview is made: Colorize and Line drawing read
  the picture at a small fixed size, so they preview on the reduced copy of
  a large picture like any scale-free effect (UX-56); Denoise works on small
  neighborhoods at full size, so on a picture of more than about a megapixel
  and a half it previews on a square of 768 pixels around the middle of the
  view (moved when the view moves by more than a quarter of a square), and
  the panel says so. Enlarge and Scan document change the picture's size or
  shape with a model, so they have no live preview; their panel says so and
  that Apply makes it, with the spinner in the status line.
- **OM-16 The brush waits with a spinner, not a frozen window** (owner,
  2026-11-01: "there is no visual feedback, no spinner as in other
  operations"). A stroke over squares that are not made yet (OM-14) waits
  for them without stopping the window: the status line shows the spinner
  and "Preparing Line drawing (AI)…", the dabs held back are painted in
  order as their squares arrive, and the squares around the stroke are made
  ahead.
- **OM-17 Filters › Noise & artifacts › Remove JPEG artifacts (AI)** (#545,
  `jpeg_ai`): removes the blocks, mosquito ringing and banding of a
  compressed JPEG with FBCNN (Jiang et al., Apache-2.0), beside the classic
  Remove JPEG artifacts (OM-8). Parameter **Strength**, 0 to 100, default
  100: the result is blended with the picture by it; 0 returns the picture
  unchanged without running the model. How damaged the picture is comes
  from the model itself: its estimate of the picture's JPEG quality is read
  from the middle of the picture and fed back (measured on a photograph
  compressed at qualities 10, 20 and 40, it read 0.90, 0.80 and 0.60, the
  damage 1 minus the quality, and the error to the original fell by about
  2 dB at each), so the person sets nothing but the strength. The model
  reads tiles of 512 by 512 pixels that overlap by 32 and start on the 8-pixel
  block grid, so a picture of any size is cleaned with no seam; the file is
  140 MB (a mixed-precision conversion by a third party, pinned by commit
  and checksum, ML-4). It works on small neighborhoods, so it previews
  (OM-15), paints (OM-14) and honors a selection like Denoise (AE-8). It is
  not offered as an adjustment layer (AE-11), and the web editor does not
  list it (UX-188). Its picture can be a JPEG or anything that was one: on
  a picture that was never compressed it smooths a little.
- **OM-18 Low light and haze (#533, #548): not built, and why** (2026-11-01).
  The one commercially clean low-light model with a ready ONNX file, IAT
  (Apache-2.0, trained on the LOL sets), gave a washed-out, greenish picture
  on a photograph darkened to 12 % (12.4 dB against 16.5 dB for a plain
  gamma curve); its sibling that works (IAT's exposure model) is trained on
  data made from MIT-Adobe FiveK, a research-only set (ML-5). DehazeFormer
  has no ONNX file anywhere; its weights are on a file-sharing drive, so it
  needs our own export and a copy on our server (the owner's call). Both
  stay open as issues with this evidence.

- **OM-19 The on-device models can run on the graphics card** (#305,
  2026-11-02). Every model (`src/ai/`) is loaded through one place, which
  runs it on the processor unless the person has asked for the graphics card
  and this build contains a way to use one: CoreML (macOS), DirectML
  (Windows) or CUDA (Linux and Windows), each behind a build feature
  (`gpu-coreml`, `gpu-directml`, `gpu-cuda`) and off in the default build,
  so nothing changes for anybody until a release is built with one.
  - **The choice.** The Assistant panel, in a build that has a provider,
    shows "Use the graphics card for the on-device models" (until 2026-12-10 with "(experimental)", dropped by the owner),
    off by default and kept in the settings (`MODE` › `AIGPU`), and under it
    where the models run: "Models run on the graphics card ({device}).",
    "Models run on the processor.", or "Models run on the processor (no graphics card could be
    used)." Changing it makes each model load again on the new device the
    next time it is used. `PIXTORIUM_AI_DEVICE=cpu` or `gpu` decides over the
    setting.
  - **A card that cannot be used is not an error.** A provider that is not
    installed, an old driver or a card without room leaves the model on the
    processor; the reason is kept for the log and the tests, and the person
    is told only the last line above.
  - **Not claimed until measured.** The default stays off until each provider
    has run every model on its platform with the same answers as the
    processor (`tests/ai_device.rs`, which also prints the times; with
    `PIXTORIUM_REQUIRE_GPU=1` a card that cannot be used fails it). Checked
    on Linux: the choice, the settings, the panel and the fall back to the
    processor (the prebuilt CUDA provider needs the CUDA 13 runtime, so a
    driver older than 580 cannot use it). Not yet checked on a card: CUDA,
    DirectML, CoreML. The graphics memory a model takes beside the
    assistant's is not measured either (docs/design/assistant-small-model.md,
    5.7).

- **OM-32 CUDA 12 and the graphics card pack (Linux; owner, 2026-11-19:
  "then we need to switch to 12, if this takes care of compatibility").**
  The prebuilt ONNX Runtime of OM-19 wants CUDA 13, which needs an NVIDIA
  driver of 580 or later (August 2025); a driver of 525 or later runs CUDA
  12, which is most cards in use. ONNX Runtime 1.26 is the last release
  Microsoft builds for CUDA 12, so the CUDA build (`gpu-cuda`) uses it:
  - **The runtime.** A `gpu-cuda` build loads ONNX Runtime at start
    instead of linking it (`ort`'s load-dynamic): Microsoft's 1.26 Linux
    build with CUDA (`Microsoft.ML.OnnxRuntime.Gpu.Linux` 1.26.0, NuGet),
    `libonnxruntime.so` and `libonnxruntime_providers_shared.so` shipped
    next to the program (26 MB). That alone runs every model on the
    processor. Every build asks for ONNX Runtime's API 26 (it asked for 27
    without needing it), so the default builds are unchanged.
  - **The graphics card pack.** What the card needs and almost nobody has
    installed, in one folder beside the models (`gpu-cuda12/`): that
    release's CUDA module (`libonnxruntime_providers_cuda.so`, with its own
    copies of the two files above, so all three sit together as ONNX
    Runtime requires) and NVIDIA's CUDA 12 libraries, `libcudart.so.12`,
    `libcublas.so.12`, `libcublasLt.so.12`, `libnvrtc.so.12`,
    `libcurand.so.10`, `libcufft.so.11` and cuDNN 9, as NVIDIA publishes
    them for redistribution (the `nvidia-*-cu12` packages); about 3 GB.
    Each file is checked against a recorded SHA-256. When the pack is
    there, ONNX Runtime is loaded from it (for the processor too), so
    turning the card on or off needs no restart; a pack downloaded while
    the program runs is used from the next start, and the panel says so.
  - **Before the card is tried,** the driver's CUDA version is read (from
    the driver itself, `libcuda.so.1`): below 12.0 the models stay on the
    processor and the panel says "The NVIDIA driver is too old for the
    graphics card (CUDA {found}; 12 or later is needed). Update the driver
    to use it."; without the pack it says "The graphics card needs the
    graphics card pack (about 3 GB)." and offers it. Then the pack's
    NVIDIA libraries are loaded first, so the CUDA module finds them.
  - **Offered in the panel** as the models are (UX-259); until the
    download is built, the pack is assembled by `scripts/gpu_pack.sh`
    (from the same official packages, with the same checks) for the tests
    and for trying it.
  - **Measured on 2026-11-19** (driver 570, CUDA 12.8, a 24 GB card): the
    1.26 CUDA build runs; Lens blur on the card matched the processor
    within 0.2 levels; Remove object's model took 39 ms on the card
    against 2 s on the processor. OM-19's per-model check
    (`tests/ai_device.rs` with `PIXTORIUM_REQUIRE_GPU=1`) runs with the pack
    before the card is claimed in a release.
  - **Not covered:** Windows (DirectML is its card path, OM-19) and macOS
    (CoreML).

- **OM-21 Effects › Paper art › Outline (AI)** (#549, `outline_ai`): draws
  the edges of the picture as ink lines on paper, found by TEED (Soria et
  al., "Tiny and Efficient Edge Detector", MIT; 58 thousand weights, trained
  on BIPED), beside Line drawing (AI). Where Line drawing draws the picture
  as a pen would, this finds the borders of things and nothing else: clean
  continuous lines, none on flat or finely textured areas. Parameters:
  **Detail**, 0 to 100, default 40: how faint an edge is still drawn (more
  draws more, less keeps only the sure ones); **Thickness**, 0 to 100,
  default 0: how much the lines are thickened (up to three pixels of the
  model's reading; 0 is as the model draws them); **Ink** and **Paper**:
  the colors (black and white to start); **Strength**, 0 to 100, default
  100: how much of the drawing replaces the picture; 0 returns the picture
  without running the model. The model reads the picture at 1024 pixels on
  its longest side at most (a larger photo's lines are enlarged with the
  drawing) and a small one enlarged to 512, with the picture's edges
  reflected so that its borders are not drawn as lines. The selection is
  drawn alone. It is a step like the other model operations (OM-13), previews
  live on the reduced copy of a large picture (OM-15), can be the brush's
  effect (OM-14: it reads a square with 32 pixels of context) and is an
  agent operation and a macro step. The model is one file of 0.25 MB,
  exported from the authors' weights by Pixtorium (`deploy/README.md`) and
  pinned by checksum; the web editor does not offer it, though it would be
  small enough to run there. Measured on this machine's processor: 0.4
  seconds per megapixel of what the model reads, so about 0.4 seconds for
  any photo of 1024 pixels or more on the long side.

- **OM-20 A model gives back the memory a run used.** (A test run of all
  the model tests together reached 20 GB; the cause was the runtime's
  memory arena on the processor, which only grows: a model that ran once
  on a large picture kept its largest buffers for as long as it stayed
  loaded.) A model loaded on the processor runs without that arena, so the
  buffers a run needs go back when it ends. The answers are the same as
  before. Measured on the model tests (`tests/ai_models.rs`, 25 tests run
  together): the peak fell from 20 GB to 11 GB in the same time (150 s).

- **OM-22 Effects › Paper art › Cartoon portrait (AI)** (#555,
  `cartoon_portrait`): draws the picture as a cartoon with DCT-Net (Alibaba
  DAMO; code and weights Apache-2.0, ML-9). **Style**: Anime, 3D,
  Hand-drawn or Sketch, each its own model, downloaded the first time it is
  chosen (6 MB, 3 MB for 3D, and the face finder's 5 MB); **Strength** mixes
  the drawing with the picture (100 % is the drawing alone). The selection
  is drawn alone. Not offered: the Art style set of the same authors, whose
  drawing on the sample portraits is a posterized photograph, not a cartoon
  (2026-11-09); the two Stable Diffusion styles are not published as plain
  networks.
  - **How it is drawn.** Each style's file holds two networks of the authors:
    the *background* network, which reads the whole picture (any size, padded
    with white to a multiple of 16) and draws all of it, people too, and the
    *head* network, which reads a 288 by 288 crop of one face and draws it
    with more care. The picture is read at 720 pixels on its shorter side at
    most (a larger picture is reduced, and the drawing enlarged back, so its
    lines do not depend on the picture's size). Faces come from the face
    finder (BE-1), not a detector of the authors': the eyes' irises, the nose
    tip and the mouth corners place the crop (a similarity transform onto
    the authors' reference positions, the face taking three quarters of the
    crop), the head network draws the crop, and its drawing is put back over
    the background's through a soft mask. Up to ten faces, the largest
    first. A face narrower than 40 pixels (BE-1) is left to the background
    network.
  - **A picture with no face** is drawn whole by the background network, so
    Anime and Sketch turn a landscape or a group into a soft cartoon or a
    pencil sketch, and 3D and Hand-drawn change it little. The panel says
    that the effect suits portraits.
  - **Measured** (2026-11-09, this computer's CPU, 24 cores): 1.4 to 1.8 s
    for a 1048 by 1600 portrait with one face (3 s with the first load of
    Anime), 1.1 to 1.3 s without a face. The result of the last two pictures
    is kept (OM-15), so Strength does not run the networks again.
  - **Like the other model effects:** a step, not an adjustment layer; scale
    free for its preview (OM-15); the web editor lists it as a desktop
    effect (UX-188); the assistant and macros use `cartoon_portrait` with
    `style` and `strength`. The models are our own conversions (the
    authors' TensorFlow graphs through tf2onnx, weights stored at half
    precision; the largest difference from the originals' answers is one
    level of 255) served from `downloads/models/` (deploy/README.md).

- **OM-24 Fine edges (hair) for cutouts** (#530, `select {shape: subject,
  fine_edges: true}`). Select has a *Fine edges (hair)* choice (kept in the
  settings): Select subject and Remove background then use BiRefNet-matting
  instead of the lite model, which gives soft alpha around hair and fur
  (the lite one a crisp outline) and finds every person of a group (it
  finds those in front). The model is one file of 972 MB from the authors'
  release (`birefnet-matting.onnx`, pinned by checksum, offered for download
  the first time); it takes about 13 s a picture on 8 CPU cores against 8 s
  for the lite one, at 1024 pixels. Macros record the choice
  (`fine_edges: true` in their select step), so a batch cuts out with the
  same model; Passport photo uses it for its white background when it is
  downloaded. Measured 2026-11-09 on the sample portraits and the campfire
  group: the soft strands and all the people appear in the matting mask
  (`tests/ai_models.rs`).


- **OM-25 The program knows what this computer can run (phase A of
  `docs/design/on-device-resources.md`, #657).** `hardware::detect` reads the
  computers' compute devices (kind CUDA, Vulkan or Metal; name; memory total
  and free in MiB) from the model server's own `--list-devices` listing, which
  ships with the app and sees all three back ends, and the system's memory
  and processor cores; it never fails (no server, no device: no devices) and
  asks once. The tier follows the device with the most memory: A at 12 GB and
  more, B from 6 GB (an 8 GB gaming card, an Apple chip with 16 GB), C from
  3 GB (an 8 GB Apple chip, which reports about 5.4 GB to use), D below that
  or with none. `PIXTORIUM_HARDWARE` (`ram=16384/12000;cores=8;cuda:Name:8192:7000`)
  makes any machine any tier, for tests; a broken value is ignored. The
  measured footprints (assistant 5.8 GB, picture generator 3.3 GB at 512
  pixels and 4.0 GB at 1024) say whether the two can stay loaded together
  (12 GB and more). Tests: `the_device_listing_is_read`,
  `the_tier_follows_the_biggest_device`, `the_override_makes_any_computer`,
  `two_models_at_once_need_a_big_card`, `detecting_gives_a_profile`.

- **OM-26 The welcome sets up this computer (phase B of
  `docs/design/on-device-resources.md`, #658).** The assistant step of the
  welcome begins with *Your computer*: the card (name, graphics memory) or
  "no graphics card", the memory in all, and one sentence of what the tier
  (OM-25) means in plain words: both models ready at once; the assistant
  pauses while pictures are made; limited, slower; or, with no card, slow
  (a minute or more) and where to turn instead. Under it the parts, each a
  tick box with its size and what it is for and what is lost without it:
  the built-in assistant (about 3 GB) and the finding models (what is left
  of about 1 GB); a part already here says so, one being downloaded says
  where its progress is. The assistant is ticked unless the tier is D (no
  card); the finding models always. Under the parts, the free disk space of
  the folder the models go in, and what the ticked parts need (a tenth to
  spare); too little is said in words and the button is off. One button,
  *Download selected (about N GB)*, starts both downloads; nothing downloads
  without that click. A line says where the models are kept and that
  everything works offline afterwards. The AS-81 warning in the Assistant
  tab (12 GB of system memory) is shown only for tiers C and D, so an 8 GB
  gaming card is not told it will be slow. The browser has none of this (no
  local models). Not yet: a picture model part (phase C3), and Settings
  › Models on this computer. Tests: `the_setup_step_describes_this_computer_and_offers_what_fits`,
  `the_offer_and_the_disk`, `a_folders_free_space_is_read`.

- **OM-27 One owner of the card's memory (phase C1 of
  `docs/design/on-device-resources.md`, #659).** `resources::Manager` decides
  for each model that wants the card (the assistant's server, the picture
  generator, later the on-device models) from the card's total memory, the
  margin kept for the canvas (1.5 GB) and the free memory the card reports
  now: *grant* (it fits), *make room* (unload the least recently used idle
  components, only as many as needed), *squeeze* (load with less, slower: the
  assistant down to 2.8 GB, the generator to 1.5 GB), or *processor*, with
  why (no card, the card too small, or other programs using it). A busy
  component (answering, generating) is never unloaded; a component that asks
  again counts its own memory as free. Pure numbers in, decision out: tested
  for a 24 GB card (both stay), an 8 GB card (they take turns), a 4 GB card
  (the generator squeezed) and a card full of other programs' memory.
  Tests: `a_big_card_holds_both`, `an_8gb_card_takes_turns`,
  `a_4gb_card_squeezes_the_generator`, `the_processor_is_said_and_why`,
  `the_least_recently_used_goes_first`, `a_loaded_component_may_ask_again`.
  Not yet: the assistant's server, the generator and the on-device models
  asking it (C2 to C4).

- **OM-28 The generator's models are licensed to ship (owner decision 6 of
  the plan, checked 2026-11-11).** FLUX.2 klein 4B (the picture model:
  `flux-2-klein-4b-Q4_0.gguf` from leejet's repository, the same bytes as its
  published sha256), its decoder (`flux2-vae.safetensors`, byte for byte the
  `vae` of Black Forest Labs' own klein 4B repository) and the text encoder
  (Qwen3 4B Q4_K_M, Unsloth's GGUF of Alibaba's model) are all Apache-2.0.
  FLUX.2 [dev] and its `ae.safetensors` (a different, larger decoder) are
  *not* used: they carry the non-commercial licence. Listed in
  `assets/licenses/models.json`, and in the NOTICE with the `sd-server` that
  ships beside the program (stable-diffusion.cpp and ggml, MIT; their license
  texts are in the package's `sd` folder).

- **OM-29 Pictures on this computer (phase C3 of
  `docs/design/on-device-resources.md`, #660).** The desktop app carries
  stable-diffusion.cpp's `sd-server` (in `sd/` beside the program; the
  Windows package takes the project's own Vulkan release, pinned by digest;
  Linux and macOS are built from the same tag by `scripts/build_sd.sh`: Vulkan
  in a container for Linux, Metal for macOS 13 and later) and downloads
  FLUX.2 klein 4B (picture model, decoder, text encoder: about 5 GB, the three
  files pinned to a revision and checked by SHA-256, licensed in OM-28) on
  request: from the welcome (ticked on tiers A and B, offered on C and D) or
  from the Assistant tab when the picture model is *Built in (FLUX.2
  klein)*. That choice works when the three files are here. Asking for a
  picture starts the server (the manager, OM-27, gives its budget:
  `--max-vram`, or `--backend cpu` with no card or no room, a note saying
  why), listens on a free local port only, and makes the picture through the
  same editing protocol as "a server on this computer" (AS-36); the server
  stops after a quiet minute, or when the assistant needs the card and the
  generator is idle. A build with no server for the platform offers no
  download and says picture making is not available there. The web build has
  none of this. Measured on the development machine: a 512-pixel picture 4.7 s
  from a cold start on a 4090 within a 3.2 GB budget. Tests: the arguments
  follow the budget, the three files are pinned, the missing-models message,
  `examples/try_generate.rs` end to end by hand.

- **OM-27 (addendum, C2 and C5).** The assistant's server asks the manager
  too: when the picture model holds the card it is stopped for the assistant
  (and the assistant for the picture model, if idle), a squeezed assistant
  leaves more of the card free (`--fit-target` grows by what was taken
  away), and each of these leaves a note in words ("Making room: the
  assistant was unloaded while the picture is made", "the card is nearly
  full, so … runs more slowly", "other programs are using the graphics memory,
  so … runs on the processor") that the Assistant tab shows under the picture
  model.

- **OM-30 Models on this computer, and what the card holds (phases B4, C4,
  C6 of `docs/design/on-device-resources.md`, #658, #659).** The model
  settings of the Assistant tab end with *Models on this computer*: the
  graphics memory in use (of the best device: "{name}: 2.1 of 8 GB of
  graphics memory in use"), what Pixtorium holds in it now (the assistant,
  the picture model, with their sizes) or that nothing is loaded, and a row
  for each part (built-in assistant, finding models, and the picture model
  where the build carries its server): "On this computer (about N GB)" with
  *Remove*, which asks "Remove …?" first and then says how much disk space it
  freed, or "Not downloaded (about N GB)" with *Download*, or *Downloading…*.
  Removing a model deletes its files only (the server is stopped first for
  the assistant and the picture model). An on-device model (matting, depth,
  finding) that the person lets use the card goes on it only when the card
  has room for it beside the margin (1.2 GB and 1.5 GB), else on the
  processor, as OM-19 allows. Tests: `the_settings_list_the_models_on_this_computer`,
  `removing_a_models_files_frees_their_bytes`,
  `a_model_goes_on_the_card_only_with_room`.

- **OM-29 (addendum): a picture server this system cannot run.** Before it
  starts or is offered, the server is asked for its help once; a system
  library older than the one it was built for (glibc 2.39 on Linux), or a
  missing library, is said in words ("Picture making on this computer is not
  available here: this system's libraries are older than the picture server
  needs. An online picture model works anywhere."), the welcome does not offer
  the picture model's download, and Settings does not list it. Test:
  `a_server_this_system_cannot_run_is_said_in_words`.

- **OM-31 Review fixes (2026-11-12).** (a) A picture asked of a picture
  server that is already up marks it busy, so making room for the assistant
  never stops it mid-picture. (b) A squeezed assistant holds back nothing
  beyond llama.cpp's own margin (the shortfall was subtracted twice, which
  left it 2 x free - 8.8 GB of the card, none at 4.3 GB free). (c) Both
  servers, the model server and the picture server, are ended by a signal to
  Pixtorium, and a server that ended is forgotten (one place held one process
  id). (d) The graphics memory read for the Settings panel is at most three
  seconds old (it started the device listing every frame).

- **OM-35 CoreML is given the models it runs whole (macOS; owner,
  2026-12-09: "convert to the coreml format", "turn both on Apple silicon
  macs").** Every Apple-silicon Mac build contains CoreML (as a `gpu-coreml`
  build does elsewhere), and there the graphics card is asked for from the
  start; the choice of OM-19 turns it off. That Mac keeps the choice under
  a key of its own (`MODE` › `AICOREML`): the `AIGPU=0` in its settings was
  written when no Mac build offered the choice, so it is nobody's choice.
  With the card asked for, CoreML is given a model in CoreML's own format
  (ML Program), made from the model file the first time it is loaded and
  kept beside the models (`coreml/`), so no second set of files is
  downloaded. CoreML takes a whole model only when every size in it is
  known, so the sizes a model leaves open are set to those of the tiles it
  is always fed (Denoise 256 pixels, the 2 times enlargement 192). Only the
  models measured faster there go to CoreML: Denoise, JPEG repair and both
  enlargements; every other model stays on the processor, where a model
  CoreML takes in parts was slower (Denoise 114 s against 23 s on 6
  megapixels). Measured on an Apple M5 with a 1.5-megapixel picture, model
  loaded: the 2 times enlargement 50 s on the processor and 10 s on CoreML,
  the 4 times 14 s and 4 s, JPEG repair 29 s and 3.4 s, Denoise 7 s and
  2.5 s; the results within one level of the processor's
  (`tests/ai_device.rs`, `coreml_takes_only_the_models_it_runs_whole`,
  `an_apple_silicon_mac_starts_on_coreml`,
  `the_graphics_card_choice_is_kept`). In the window on 6 megapixels, the
  machine busy: Denoise 11 s (19 to 23 s before), JPEG repair 12 s (57 to
  70 s), the 2 times enlargement 79 s (361 s).
- **OM-33 The two servers never wait on each other (#670).** Starting the
  assistant's server takes its own lock, then the manager's (to make room);
  starting the picture server took the manager's, then, to stop an idle
  assistant for room, the assistant's: a picture asked while the assistant
  started could wait for ever. The picture's plan is made under the
  manager's lock alone; the assistant's server is stopped after it is let
  go. A picture server that fails to start (it stopped, or did not listen
  within five minutes) is taken off the manager's list, so the next request
  is not told the card is fuller than it is. The quiet
  minute's stop looks and stops in one step under both locks: a picture
  asked between the look and the stop got a server that was being ended,
  and its new entry with the manager could be taken off for the old one.
  On Windows both servers, and the picture server's check that it can run
  (`--help`), start without a console window of their own. That check runs
  once on a thread of its own: the Assistant panel and the welcome, drawn
  every frame, waited for it on their first frame; until it answers, a
  picture server that is there counts as able to run.
  The picture server is started by one request at a time: two pictures asked
  together both found no server and started one each; the second now waits
  for the first start and uses that server.
  The assistant's server taken down (on exit, to make room, its files
  removed) or found to have ended (it crashed) is taken off the manager's
  list too, so a picture asked next is not told the card is fuller than it
  is.

- **OM-34 The picture server stays inside its grant (#669, 2026-11-20).** The
  grant the manager gives the built-in picture server is what it may take
  on the card in all; the server's own budget (`--max-vram`) is the grant
  less what it takes beyond its budget, 192 MiB (measured on the 24 GB
  card: 143 MiB over a 1,495 MiB budget, 174 over 3,072, 146 over 3,297,
  pictures of 512 and 1024 px). Without it the server took about 150 MiB of
  the margin kept for the editor's own drawing, which on a card left with
  about 5 GB by another program ran out ("Out of GPU memory") and restarted
  in software drawing. What another program takes after the grant is not
  in the manager's hands; the restart in software drawing, with the
  session kept, stays the fallback.

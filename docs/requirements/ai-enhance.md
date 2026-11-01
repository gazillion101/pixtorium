# AI photo enhancement: denoise, sharpen, upscale

Status: **denoise approved** (issue #513; asked on GitHub and Reddit as a
desktop alternative to Topaz, 2026-10-28). The owner decided on 2026-10-28
to go ahead with the NAFNet denoise model despite its unanswered weights
license (`model-licenses.md`): "just do it". The scope is cut by the
prototype (below): **Denoise (AI)** is built; AI deblur is not (it helps
only the blur it was trained on); a 2x model is not needed, since Enlarge
(AI) already offers 2, 3 and 4 times.

## What exists

- AI: Enlarge (AI), 4x, with Real-ESRGAN general x4v3.
- Classical: Reduce noise, Reduce color noise, Smartsharp, Unsharp mask,
  Demoire, Remove JPEG artifacts, export sharpening.
- No AI denoise, no AI deblur or sharpen.

## Requirements

- **AE-1 Operations.** Filters › **Denoise (AI)** and **Sharpen (AI)**
  (deblur), and Enlarge (AI) gains 2x beside 4x. Each is an operation like
  the others: it works on the selection, can be an adjustment layer, appears
  in the command search, History and MCP (`apply`), and has a **Strength**
  slider that blends the result with the original.
- **AE-2 On the device.** The models run on the computer, download once like
  the other models (with the same consent and progress), and need no
  account. The web editor does not offer them until its WebGPU path exists
  (#307).
- **AE-3 Large photos.** A 24 MP photo is processed in tiles with overlap and
  blending, so memory stays within the undo budget and no tile seam shows;
  the operation reports progress and can be cancelled.
- **AE-4 Honest.** The panel says in one sentence that AI enhancement can
  invent detail, shows the original beside the result (the existing
  before/after), and the default strength is moderate (60 %).
- **AE-5 Acceptance (measured).** On a test set: (a) noise standard
  deviation in flat areas drops by at least 50 % at full strength while edge
  sharpness (10-90 % rise distance on a slanted edge) is not worse than 10 %;
  (b) deblur improves the slanted-edge rise distance on a Gaussian-blurred
  test by at least 30 % without ringing above 5 % overshoot; (c) strength 0
  returns the original exactly.
- **AE-6 Licenses.** A model is used only if its license allows shipping or
  downloading it in a commercial product; it is listed on the model licence
  page (#514).
- **AE-7 Speed.** Stated per photo size and shown in the panel before
  running; at most 5 minutes for 24 MP on a recent laptop CPU, less with the
  GPU execution providers (#305).

## Open points for the owner

1. Which models (candidates must pass AE-6 first).
2. Whether the first version is CPU only, or waits for #305.
3. The size of the extra download.

## Prototype findings (2026-10-28)

NAFNet (width 32) in onnxruntime on 8 CPU threads, tiled with overlap and a
feathered blend; its licenses are in `model-licenses.md`.

- **Denoise (SIDD-trained, 117 MB as fp32).** On a clean photo with
  signal-dependent noise added (21.7 dB), it reaches 27.2 dB; the existing
  Reduce noise (edge preserving, size 9) reaches 26.5 dB, the median 24.0 dB.
  So it is about 0.7 dB better than what the app has, not a step change. On
  the real night sample the noise estimate drops from 6.6 to 1.8 levels, with
  visible softening of fine texture (foliage). Blending 75 % keeps the gain.
  Speed: about 6 s per megapixel, so 24 MP takes about 2.5 minutes, within
  AE-7. Tile size matters: the exported graph runs at 256 and 384 pixels, and
  the deblur model only at 384.
- **Deblur (GoPro-trained, 70 MB).** On a synthetic slanted edge blurred with
  sigma 2 the 10-90 % rise distance goes from 4.85 to 2.91 pixels (40 %
  better) with 1 % overshoot, which meets AE-5(b). On real photos blurred
  with a Gaussian it makes the result worse (27.4 to 20.9 dB at sigma 1; 23.2
  to 22.5 dB at sigma 2), because it was trained on motion blur. The GoPro
  dataset's terms are unknown.
- **Deblur re-measured on camera shake (2026-10-31, #532).** NAFNet
  GoPro width32 (ailia's ONNX, 70 MB) on six sample photos (512-pixel
  crops), each blurred by four random camera-shake paths of 11 to 35 pixels
  (kernels centered, 8-bit): the mean change is +0.06 dB, 10 of 24 pictures
  improve and the worst loses 2.1 dB, while edge strength rises 4 to 56 %
  (it draws crisper edges, not the picture that was shaken). It needs tiles
  of at least 384 pixels. OpenCV's NAFNet deblurring file is the same kind
  of result with ghosting on text. The issue's bar (ship only if it passes
  on shaken photos) is not met, so **Deblur (AI) is not built**; the
  verdict below stands.
- **Verdict.** Denoise (AI) is viable as an optional download and worth
  offering with a strength slider, but the gain over Reduce noise is modest.
  Deblur is not recommended: it only helps the kind of blur it was trained
  on, and its data license is unknown.
  Real-ESRGAN's 2x is the cheap, safe addition.

## Built: Denoise (AI)

- **AE-8** Filters › **Denoise (AI)** (`denoise`): removes noise with the
  NAFNet model, run on the computer. Parameter **Strength**, 0 to 100,
  default 75: the result is blended with the original by it; 0 returns the
  original unchanged without running the model. It honors the selection
  (only the selection and 32 pixels of context around it are processed) and
  keeps the picture's size. It previews live like every other operation
  (OM-15): on a picture of more than about a megapixel and a half, on a
  square of 768 pixels around the middle of the view at full size (a
  preview on a reduced copy would show different noise), and the model's
  result for those pixels is kept, so Strength and the blend move it at
  once; Apply does the whole picture, and Undo takes it back. The brush
  paints with it (OM-14).
- **AE-9** The model (117 MB) is offered for download the first time, as the
  other models are (checksum, progress, consent). The web editor does not
  list the operation (it needs the desktop app).
- **AE-10** Processed in 256-pixel tiles with a feathered overlap, so memory
  stays small for any picture size and no seam shows: a test with a stand-in
  model that returns its input proves tiles reassemble the picture exactly,
  for sizes smaller than, equal to and not a multiple of the tile.
- **AE-11** It is not offered as an adjustment layer or inside a look
  (too slow to redo on each change); it applies as a step.
- **AE-12** With the model present, a test shows noise falls and the picture
  stays close to the original (checked on a noisy synthetic photo).

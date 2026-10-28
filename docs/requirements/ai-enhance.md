# AI photo enhancement: denoise, sharpen, upscale

Status: **proposed** (issue #513; asked on GitHub and Reddit as a desktop
alternative to Topaz, 2026-10-28). Needs the owner's decision on models and
licenses (issue #514) before code.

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

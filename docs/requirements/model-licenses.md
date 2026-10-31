# Model licenses: audit

Status: **audit done 2026-10-28** (issue #514). Read from the upstream
repositories and the model cards of the exact files the app downloads
(`src/ai/mod.rs`, `src/assistant/local.rs`), not from memory, except where
marked. Owner's decisions (2026-10-28): the NAFNet weights' unstated license
and Gemma's terms page are not open concerns; NAFNet is served from the
site, not from a third party's bucket. The licenses page (ML-3) is built: `/licenses/`.

## Requirements

- **ML-1** Every model the app downloads is listed here with its source, the
  license of its code and of its weights, and the license of its training
  data, each read from upstream.
- **ML-2** A model whose weights are not clearly free for commercial use and
  redistribution is not offered in a paid release; it is replaced, or the
  author's written permission is kept.
- **ML-3** The site has a page, `/licenses/`, built from
  `assets/licenses/models.json` by `scripts/licenses_page.py`, with each
  model's name, use, license, maker and link, beside NOTICE and the license
  texts of the fonts and icons; About links to it. A test fails when a model
  the app downloads has no entry or a different name.

## What the app downloads today

| Model | File's source | Code | Weights | Training data | Note |
|---|---|---|---|---|---|
| BiRefNet (lite) | onnx-community/BiRefNet_lite-ONNX | MIT | card: MIT; upstream states none | not stated (DIS5K and similar, academic sets) | A different model built on BiRefNet, RMBG-2.0, is non-commercial; this is not that. |
| SAM 2.1 tiny (replaced MobileSAM, OM-1) | onnx-community/sam2.1-hiera-tiny-ONNX | Apache-2.0 (facebookresearch/sam2) | Apache-2.0 (the checkpoints, per the upstream repository) | SA-1B, whose own licence is for research (as for MobileSAM before it), and SA-V (CC-BY-4.0); both from memory, not re-read | An ONNX export by onnx-community, format only. |
| Florence-2 base-ft (OM-2) | onnx-community/Florence-2-base-ft | MIT | MIT (Microsoft's card) | FLD-5B (Microsoft's own, built from public sets; the card does not name their terms) | An ONNX export by onnx-community, format only. |
| MediaPipe Selfie Multiclass 256 (OM-3) | senty-au/selfie_multiclass_256x256-ONNX | Apache-2.0 (Google) | Apache-2.0 (Google's model card) | Google's own consented captures (card) | A conversion by a third party (tf2onnx); on three sample photos its output matches Google's TFLite file within 5e-5 (checked 2026-10-31). |
| MI-GAN | andraniksargsyan/migan | MIT (Picsart) | MIT, in `LICENSE-WEIGHTS` upstream | Places2 and FFHQ, terms not stated upstream | The file is a re-upload by a private account with an empty card. Verify it against Picsart's own release or take theirs. FFHQ is non-commercial; whether that reaches weights is untested. |
| LaMa (big-lama) | Carve/LaMa-ONNX | Apache-2.0 | Apache-2.0 | Places; terms not stated | A conversion by a third party of the original weights. |
| Depth Anything V2 (small) | onnx-community/depth-anything-v2-small | Apache-2.0 | Apache-2.0 (the small model's own card says so) | not stated | Only the small model is Apache-2.0; the larger sizes are non-commercial (from memory, not read). Never swap the size. |
| Real-ESRGAN general x4v3 | Qualcomm AI Hub export | BSD-3-Clause | card: BSD-3-Clause; upstream states none separately | synthetic data, per upstream | Low risk. |
| YuNet (2023mar), face finder | opencv/face_detection_yunet (OpenCV's own) | MIT | MIT (OpenCV Zoo: every file in the model's folder) | WIDER Face; terms not stated | 233 KB. |
| MediaPipe face landmarks (Face Landmarker v1, float16), face finder | naklitechie/face-landmarks-onnx | Apache-2.0 | Apache-2.0 (Google's model card; the conversion keeps it) | not stated (Google's own) | An ONNX conversion by a third party, format only. Checked 2026-10-31: the bundle it names is Google's (same SHA-256), and on the two sample portraits its 478 points match Google's TFLite file within 0.0003 pixels. |
| Qwen3-VL 4B Instruct (assistant, AS-103) and its image projector | Qwen/Qwen3-VL-4B-Instruct-GGUF (Qwen's own conversion) | Apache-2.0 (Alibaba Qwen) | Apache-2.0 on the repository's card | not stated (Qwen's own); unverified | 3 GB (Q4_K_M and the projector at Q8_0). |
| Gemma 4 E4B (the earlier built-in model, still run where downloaded, AS-103) and its image projector | ggml-org/gemma-4-E4B-it-GGUF | Apache-2.0 | Apache-2.0 on the Google and the ggml-org cards | n/a | Accepted by the owner. |

## Findings for the owner

1. **No model is clearly blocked.** Every weights file carries MIT, Apache-2.0
   or BSD-3 on its card. The open question is the same for all: weights
   trained on research datasets (Places, FFHQ, DIS5K, SA-1B) whose own terms
   are non-commercial or unstated. That is common to nearly every released
   model, and no license text we read forbids what we do; a lawyer's view is
   the only way to close it.
2. **MI-GAN's file should come from its author**, or be checked against the
   author's published checksum, since the license is in the author's
   repository, not on the re-upload.
3. **Keep one habit:** every model is pinned by commit and checksum already;
   add the license and its source to the same table, and have the test of ML-3
   read it.

## Candidates for AI enhancement (issue #513)

| Model | Code | Weights | Note |
|---|---|---|---|
| NAFNet, SIDD and GoPro | MIT (and Apache-2.0 for BasicSR parts) | **not stated**; an open question from another user (issue #194, 2026-10-22) has no answer | SIDD, the denoise set, is MIT per its authors' page; GoPro's terms were not found. The ONNX file is served from pixtorium.com (`downloads/models/`), pinned by SHA-256; the weights' license is accepted by the owner. |
| Real-ESRGAN x2plus | BSD-3-Clause | as above | The 2x variant for Enlarge. |
| Restormer, CodeFormer, SUPIR | | non-commercial or custom | Not candidates. |

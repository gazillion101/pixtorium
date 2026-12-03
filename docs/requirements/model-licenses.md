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
| Whisper small and large-v3 turbo, speech to words (AS-112, PROPOSED) | ggerganov/whisper.cpp on Hugging Face (`ggml-small-q5_1.bin`, `ggml-large-v3-turbo-q5_0.bin`) | MIT (whisper.cpp; openai/whisper) | MIT (OpenAI's release of the weights) | 680,000 hours of audio with transcripts collected from the web by OpenAI; terms not published, no non-commercial set named | Not downloaded by the app yet; measured only (2026-11-18). |
| BiRefNet (lite) | onnx-community/BiRefNet_lite-ONNX | MIT | card: MIT; upstream states none | not stated (DIS5K and similar, academic sets) | A different model built on BiRefNet, RMBG-2.0, is non-commercial; this is not that. |
| BiRefNet (matting) (#530) | the authors' release asset `BiRefNet-matting-epoch_100.onnx` (ZhengPeng7/BiRefNet, v1) | MIT | none stated separately (the repository is MIT) | P3M-10k, AM-2k, BG-20k (MIT per their agreements), PPM-100 annotations (CC BY-NC-SA), others unread; no clause on trained models | 972 MB, optional (Fine edges); see ML-10. |
| SAM 2.1 tiny (replaced MobileSAM, OM-1) | onnx-community/sam2.1-hiera-tiny-ONNX | Apache-2.0 (facebookresearch/sam2) | Apache-2.0 (the checkpoints, per the upstream repository) | SA-1B, whose own licence is for research (as for MobileSAM before it), and SA-V (CC-BY-4.0); both from memory, not re-read | An ONNX export by onnx-community, format only. |
| Florence-2 base-ft (OM-2) | onnx-community/Florence-2-base-ft | MIT | MIT (Microsoft's card) | FLD-5B (Microsoft's own, built from public sets; the card does not name their terms) | An ONNX export by onnx-community, format only. |
| MediaPipe Selfie Multiclass 256 (OM-3) | senty-au/selfie_multiclass_256x256-ONNX | Apache-2.0 (Google) | Apache-2.0 (Google's model card) | Google's own consented captures (card) | A conversion by a third party (tf2onnx); on three sample photos its output matches Google's TFLite file within 5e-5 (checked 2026-10-31). |
| MI-GAN | andraniksargsyan/migan | MIT (Picsart) | MIT, in `LICENSE-WEIGHTS` upstream | Places2 and FFHQ, terms not stated upstream | The file is a re-upload by a private account with an empty card. Verify it against Picsart's own release or take theirs. FFHQ is non-commercial; whether that reaches weights is untested. |
| LaMa (big-lama) | Carve/LaMa-ONNX | Apache-2.0 | Apache-2.0 | Places; terms not stated | A conversion by a third party of the original weights. |
| Depth Anything V2 (small) | onnx-community/depth-anything-v2-small | Apache-2.0 | Apache-2.0 (the small model's own card says so) | not stated | Only the small model is Apache-2.0; the larger sizes are non-commercial (from memory, not read). Never swap the size. |
| Real-ESRGAN general x4v3 | Qualcomm AI Hub export | BSD-3-Clause | card: BSD-3-Clause; upstream states none separately | synthetic data, per upstream | Low risk. |
| MediaPipe BlazeFace short-range, face finder | fernandotonon/QtMeshEditor-blazeface-onnx | Apache-2.0 (Google) | Apache-2.0 (Google's model card; the conversion keeps it) | Google's own | An ONNX conversion of the detector in Google's Face Landmarker bundle; checked 2026-10-31: on the sample portraits and the campfire its answers match Google's TFLite file within 0.0003. Replaced YuNet (WIDER FACE, CC BY-NC-ND; ML-5). |
| MediaPipe face landmarks (Face Landmarker v1, float16), face finder | naklitechie/face-landmarks-onnx | Apache-2.0 | Apache-2.0 (Google's model card; the conversion keeps it) | not stated (Google's own) | An ONNX conversion by a third party, format only. Checked 2026-10-31: the bundle it names is Google's (same SHA-256), and on the two sample portraits its 478 points match Google's TFLite file within 0.0003 pixels. |
| Real-ESRGAN x2plus (OM-7) | JoPmt/Real_Esrgan_x2_Onnx_Tflite_Tfjs | BSD-3-Clause (xinntao/Real-ESRGAN) | BSD-3-Clause upstream; the repository's card states none | DF2K and OST (DIV2K in the minority, see below) | An ONNX conversion by a private account with an empty card: 67 MB, input `input`, output `output`, any size; checked 2026-10-31 to enlarge 2 times with more detail than a bicubic one. Replace with our own export when one is hosted. |
| Informative Drawings, fine and bold line styles (OM-13) | rocca/informative-drawings-line-art-onnx (fine) and x-Liola-x/informative-drawings-onnx (contour 512) | MIT (carolineec/informative-drawings) | MIT stated by x-Liola-x's card; none on rocca's (a conversion of the same weights) | photographs, depth maps from a research model, an unpaired set of line drawings; terms not stated | Third-party ONNX conversions, 17 MB each. The training data is not documented: accepted under ML-5. |
| TEED, edge outlines (OM-21) | our own export (`https://pixtorium.com/downloads/models/teed.onnx`) of xavysp/TEED's `checkpoints/BIPED/7/7_model.pth` | MIT (xavysp/TEED, `LICENSE`) | the weights sit in the MIT repository; no separate terms | BIPED (250 photographs); no restriction stated (ML-9) | Cleared by ML-7 and ML-9. 0.25 MB, one file with no external data, input 1 × 3 × H × W (blue, green, red less the BIPED mean, 0 to 255), output the fused edge map as a sigmoid, any size; the PyTorch model and the file agree within 6e-6 on the six sample photographs. |
| FBCNN color, JPEG artifacts (OM-17) | artiva-ai/modelos (`fbcnn_color_512_mixto.onnx`, commit 2f5528556abb9a543bc2af8f7405b0466bdca82b) | Apache-2.0 (jiaxi-jiang/FBCNN) | Apache-2.0 upstream, the release ships `fbcnn_color.pth` under the repository's license; the conversion's repository declares "other" with a per-file license that names FBCNN as Apache-2.0 | DIV2K, Flickr2K, BSD500 and WED, the double-JPEG degradation (the authors' training options); the same family as Real-ESRGAN's, see below | A conversion by a third party of the authors' weights, mixed precision, a fixed 512 by 512 tile, 140 MB; the model's own quality estimate is a second output. Checked 2026-11-01: on a photograph compressed at qualities 10, 20 and 40 it estimates 0.90, 0.80 and 0.60 and the error to the original falls by about 2 dB. |
| DCT-Net, cartoon portraits: anime, 3D, hand-drawn, sketch (OM-22) | our conversion (`scripts/export_cartoon_models.py`) of ModelScope `iic/cv_unet_person-image-cartoon{,-3d,-handdrawn,-sketch}_compound-models`, served from pixtorium.com/downloads/models/ | Apache-2.0 (menyifang/DCT-Net) | Apache-2.0 (the ModelScope cards' license field) | FFHQ and cartoon exemplars the authors cannot release "due to copyright issues" (ML-9: allowed by ML-7; the owner knows the styles imitate scraped cartoon art and chose to proceed, 2026-11-09) | 3 to 6 MB each, half-precision weights; the face crop's soft mask is the authors' `alpha.jpg` (Apache-2.0) reduced to 64 by 64 (`assets/cartoon_face_mask.bin`). Checked against the TensorFlow graphs on the sample portraits: at most one level of 255. The Art style set is not shipped (quality). |
| Painting styles (OM-23), one network each: Van Gogh, Munch, Kandinsky, Gauguin, Cezanne, Turner, Toulouse-Lautrec, Hokusai, Ink landscape | trained by us, served from pixtorium.com (`downloads/models/style-<name>.onnx`) | the recipe is BSD-3-Clause (Johnson et al.'s fast style network, the pytorch/examples script); the networks are our own work | ours: Pixtorium's own weights, no third party's license applies | content photographs: 4,478 images of PD12M (CDLA-Permissive-2.0; every image CC0 or marked public domain); style paintings: public-domain works flagged so by the Art Institute of Chicago and the Metropolitan Museum of Art (docs/requirements/styles-provenance.md); VGG16 ImageNet weights (torchvision, BSD-3-Clause) only inside the training loss, not in the file | 6.8 MB each; cleared under ML-7 and ML-9. |
| Pixtorium Assistant 4B (the built-in assistant, AS-135) and its image projector | pixtorium/pixtorium-assistant-4b (our own: Qwen/Qwen3.5-4B tuned with LoRA, merged, Q4_K_M; the projector is the base model's, unchanged) | Apache-2.0 (Alibaba Qwen) | ours, published under Apache-2.0 as the base model | Pixtorium's own editing dialogs: requests written for the purpose, their replies and the editor's own notes; training photos from Wikimedia Commons under free licenses, their authors listed with the training recipe | 3 GB. Cleared under ML-7. |
| Pixtorium Assistant 2B (the smaller built-in assistant, AS-138) and its image projector | pixtorium/pixtorium-assistant-2b (our own: Qwen/Qwen3.5-2B tuned with LoRA, merged, Q4_K_M; the projector is the base model's, unchanged) | Apache-2.0 (Alibaba Qwen) | ours, published under Apache-2.0 as the base model | the same as the 4B's | 1.6 GB. Cleared under ML-7. |
| Qwen3-VL 4B Instruct (the earlier built-in model, still run where downloaded, AS-103) and its image projector | Qwen/Qwen3-VL-4B-Instruct-GGUF (Qwen's own conversion) | Apache-2.0 (Alibaba Qwen) | Apache-2.0 on the repository's card | not stated (Qwen's own); unverified | 3 GB (Q4_K_M and the projector at Q8_0). |
| DDColor tiny (OM-4) | Qualcomm AI Hub export (qai-hub-models v0.65.0), of piddnad/ddcolor_paper_tiny | Apache-2.0 | Apache-2.0 (the authors' and Qualcomm's cards) | ImageNet (tolerated, see the training-data rule below) | 228 MB; input 256 × 256. |
| PP-OCRv4 detector and recognizer (OM-5) | SWHL/RapidOCR (the RapidOCR project's ONNX files of PaddleOCR's models) | Apache-2.0 | Apache-2.0 (the repository card; PaddleOCR's own license) | LSVT, RCTW-17, MTWI, ICDAR sets, synthetic text (the PP-OCR papers; v4's list is not published); several have no license stated | Accepted under ML-5 (no license stated is not a block). 16 MB; the recognizer carries its character list. |
| UVDoc (OM-6) | PaddlePaddle/UVDoc_onnx (PaddleOCR's ONNX export of Magne and Ghaffari's UVDoc) | MIT (UVDoc), Apache-2.0 (PaddleOCR) | Apache-2.0 (the repository card) | the UVDoc dataset (synthetic, MIT) and Doc3D (MIT) | 32 MB; checked 2026-10-31 on a curved test page. |
| Gemma 4 E4B (the earlier built-in model, still run where downloaded, AS-103) and its image projector | ggml-org/gemma-4-E4B-it-GGUF | Apache-2.0 | Apache-2.0 on the Google and the ggml-org cards | n/a | Accepted by the owner. |

## The training-data rule (owner, 2026-10-31)

- **ML-4** A model trained mainly on datasets whose terms say
  non-commercial or research-only (P3M-10k, AM-2k, Distinctions-646,
  BG-20k, FFHQ, AVA, CelebAMask-HQ, ADE20K, WikiArt and the like) is not
  offered, whatever its weights' license. Ubiquitous backbone-style
  research sets (ImageNet, Places) are tolerated. A model held back only by
  its training data may be retrained by us on commercially clean data
  (owner: "we can train those models ourselves"); `training-data.md` lists
  the corpora that allow it. Held back so far: BiRefNet-matting (#530).
- **ML-5 The owner's rulings on the audit of 2026-10-31** (every model the
  app downloads or may, checked against ML-4):
  - SA-1B (SAM 2.1, and Depth Anything V2's pseudo-labels) is tolerated
    like ImageNet: Meta releases SAM's weights for commercial use and every
    SAM is trained on it.
  - BiRefNet lite (Remove background, Select subject; trained on DIS5K and
    P3M-10k, both non-commercial) stays as a known exception until our own
    matting model (#530) replaces it.
  - A main training set with no license stated (PP-OCR's, LOL, ExpandNet's,
    Restormer's, RESIDE, UHDM, DocRes's) does not block a model.
  - DIV2K (academic only) as a minority of the data (Real-ESRGAN x4v3 and
    x2plus, FBCNN) does not block; those are retrained on CC0 photos early.
  - Blocked: YuNet (WIDER FACE is CC BY-NC-ND; replaced by MediaPipe's
    BlazeFace, #556), TEED (BIPED), DCT-Net (FFHQ), the AdaIN and
    EFDM style sets (WikiArt), Depth Anything 3 (CO3D, Map-free): those
    tasks are trained by us or done otherwise.

- **ML-6 Checked on 2026-11-05 for the planned model items** (from the
  models' pages and papers, not yet by reading each dataset's terms):
  - **MoGe-2** (#544, depth with normals and field of view): tagged MIT, code
    MIT, DINOv2 backbone. Its paper says that all 24 training datasets are
    "publicly available for academic use"; they include Hypersim, ARKitScenes,
    Waymo, Argoverse 2, ScanNet++, Taskonomy and MegaDepth, several of which
    carry explicit non-commercial terms. By ML-4 it is **out** unless the owner
    makes an exception, as for Depth Anything 3; Depth Anything V2 small stays.
  - **SigLIP 2** (#542): Apache-2.0, pre-trained on WebLI (Google's own web
    data); no non-commercial term on the card. Clean by ML-4. DINOv2: Apache-2.0
    weights, LVD-142M curated from web images (to be confirmed from its card
    when it is integrated). No ONNX export was found on the card; one would be
    made by us or taken from onnx-community and verified.
  - **MediaPipe Pose Landmarker** (#543): Google's, a BlazePose GHUM model in
    three sizes (lite, full, heavy); the page states no license, and the model
    card PDF (training data) is to be read before integrating. MediaPipe's other
    models here are Apache-2.0 on Google's own captures.

- **ML-7 The training-data rule is narrowed (owner, 2026-11-09).** Asked why
  a model with Apache weights should be refused for what it was trained on,
  the owner chose to judge a model by **its weights' own license**: if that
  allows commercial use and redistribution, the model may ship, whatever the
  terms of the datasets it learned from. ML-4's exclusion becomes a short
  **deny-list of datasets whose terms explicitly reach the models trained on
  them**: the Waymo Open Dataset ("You must not use or deploy the Dataset, any
  models trained on or refined using the Dataset ... in any Production
  Systems"). A model trained on a deny-listed dataset stays out; add a dataset
  to the list when its own terms say so, with the line quoted. Known
  exceptions (BiRefNet lite, SA-1B, ImageNet) stay as recorded. What this
  changes for the open items, to be decided one by one: BiRefNet-matting
  (#530, MIT weights; its training sets' own terms to be read for a clause
  like Waymo's), the Depth Anything 3 Apache checkpoints (#544, below), and the
  items ML-5 blocked by data alone (Depth Anything 3, TEED, DCT-Net, the
  style sets) are open again if their weights allow commercial use.
  **MoGe-2** (#544) stays out: it is trained on the Waymo Open Dataset.
- **ML-8 Depth Anything 3 measured (2026-11-09, #544).** Read from the
  sources: the code is Apache-2.0; the weights of DA3-SMALL, DA3-BASE,
  DA3MONO-LARGE and DA3METRIC-LARGE are Apache-2.0 (their cards), those of
  LARGE, GIANT and the nested model CC BY-NC 4.0 (never those); the training
  data is "public academic datasets only" and includes Co3Dv2 (CC BY-NC 4.0),
  ARKitScenes (Apple's terms, non-commercial), Map-free (Niantic's agreement,
  non-commercial) and others not read (ScanNet++, DL3DV, WildRGBD, MegaDepth);
  none of those terms reach trained models as Waymo's do. MoGe-2 (MIT weights)
  is trained on Waymo (the clause above), Argoverse 2 (CC BY-NC-SA 4.0) and
  ARKitScenes. **Measured against Depth Anything V2 small, which ships:** on
  the sample photos DA3-SMALL (105 MB, 0.25 s a picture on this computer's CPU,
  the same as V2 small) draws the sky as a noisy gray where V2 gives a clean
  far plane, and its edges are no sharper; DA3-BASE (412 MB, 0.6 s) is a
  little crisper on people but has the same sky; neither is a gain for Lens
  blur, so neither is integrated and V2 small stays.

- **ML-9 TEED, DCT-Net and the painterly styles read (2026-11-09; #549, #555,
  #559), and cleared under ML-7.** From the sources:
  - **TEED** (edge outlines): code MIT (`LICENSE`), and its pretrained
    checkpoints sit in that MIT repository. Trained on BIPED (250 photos): the
    TEED and DexiNed READMEs state no license or restriction for it, a
    catalog lists it as "Other", and the Kaggle page's license field could
    not be read; ML-5's note that it is non-commercial found no source. No
    clause reaches trained models. **Allowed.** To confirm in a browser: the
    license field of kaggle.com/datasets/xavysp/biped.
  - **DCT-Net** (cartoon portraits): code Apache-2.0 (`LICENSE`), the
    ModelScope weights' license field "Apache License 2.0". Trained on FFHQ
    and on cartoon exemplars that the authors say they cannot release "due to
    copyright issues" (scraped studio art). No clause reaches trained models,
    so **allowed by ML-7**; the open point is not a license but that its styles
    imitate copyrighted cartoon work (the owner's call, 2026-11-09: proceed).
  - **Painterly styles** (#559): the fast style network's training script is
    BSD-3-Clause (pytorch/examples `LICENSE`); we train our own styles from
    public-domain paintings we choose and content photos from PD12M
    (CDLA-Permissive-2.0; its images public domain or CC0) and ImageNet-class
    sets. **Clean.** Styles from any picture (AdaIN, EFDM): the released
    decoder was trained on WikiArt and its README states no license for the
    weights, which fails ML-2, so the decoder is retrained by us on CC0
    paintings and permissive photos. The museums' terms,
    read on 2026-11-09 from their own interfaces: the Art Institute of
    Chicago's API says all its data except descriptions is "licensed under a
    Creative Commons Zero (CC0) 1.0 designation" and flags public-domain
    works (`is_public_domain`); the Met's open-access repository says its
    datasets are for "unrestricted commercial and noncommercial use" under
    CC0, and its open-access images carry the CC0 mark on the collection
    pages. Take only works that are flagged public domain or CC0.

- **ML-10 BiRefNet-matting read (2026-11-09, #530), cleared under ML-7.** The
  code is MIT; the weights are the authors' release asset
  `BiRefNet-matting-epoch_100.onnx` (972 MB, pinned by checksum), with no
  separate license stated, in a repository labeled MIT. Its matting training
  sets: P3M-10k, AM-2k and BG-20k carry release agreements that each say
  "The Dataset is under MIT license" (read from their PDFs; this corrects
  ML-4's list, which called them non-commercial); PPM-100's annotations are
  CC BY-NC-SA 4.0 and its photos Flickr CC; Distinctions-646, AIM-500, TR-humans,
  Human-2K and HIM2K were not read. None of the terms read reaches trained
  models as the Waymo clause does. **Allowed.**

- **ML-11 Old-photo scratch detector read (2026-11-29, #531, OP-9),
  allowed under ML-7; one line for the owner.** Microsoft's Bringing Old
  Photos Back to Life: "The codes and the pretrained model in this
  repository are under the MIT license as specified by the LICENSE file"
  (the repository's README). Its scratch detector was pretrained on
  synthetic damage, "62 scratch texture images and 55 paper texture
  images" blended "over the natural images from the Pascal VOC dataset",
  then fine-tuned on "783 real old photos" whose defects the authors
  annotated by hand, 400 of them for training (the paper,
  arXiv 2009.07047); where those photos came from is not stated, and the
  labeled set is not released. No term read reaches trained models as the
  Waymo clause does. **Allowed.** The one line against it: the same README
  says the project "is for academic research use only" and "mainly for
  research purpose", beside the MIT grant for the code and the model; the
  LICENSE file is MIT. Shipping it rests on the LICENSE file, as with the
  other MIT weights; the owner decides (OP-9: train our own detector
  instead if not).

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
| IAT (low light) | Apache-2.0 | none stated; the checkpoints are the repository's | Tried 2026-11-01 (Pezhgorski/IAT-ONNX): the LOL variant is clean (LOL sets) but washed out and greenish on a darkened photograph; the exposure variant works but is trained on data made from MIT-Adobe FiveK (research-only): not built (OM-18). |
| DehazeFormer | MIT | not stated separately | No ONNX file exists; the weights are on a file-sharing drive: needs our own export (OM-18). |
| Restormer, CodeFormer, SUPIR | | non-commercial or custom | Not candidates. |

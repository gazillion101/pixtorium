# Training data we may use

Status: **research, 2026-10-31** (owner: "we can train those models
ourselves", "research appropriate free data corpora"). The rule is ML-4 in
`model-licenses.md`: a model trained mainly on data whose terms say
non-commercial is not shipped. This page lists free corpora whose terms
allow training a model that ships in a paid product, and how each task
would be trained. Terms were read on the pages named; "unverified" marks
those read only through search results. No dataset was downloaded.

## What we found

Nearly every well-known paired or benchmark set for restoration, low light,
matting, aesthetics and text is research-only or carries no license. The
clean route is the same for almost every task: public-domain and CC0 photo
pools for the targets, and the training pairs made synthetically.

## Clean pools

| Corpus | Terms | Size | Note |
|---|---|---|---|
| PD12M (Spawning) | CDLA-Permissive-2.0; images public domain and CC0 | 12.4M | The cleanest large pool; leans to museum and nature pictures. |
| Megalith-10m | Flickr links limited to CC0, the Public Domain Mark and "no known copyright restrictions" | 9.6M | Modern everyday photos; links only, each to be checked. |
| CommonCatalog CC-BY | CC BY 2.0 per image (from YFCC) | 14.6M | Needs an attribution list. |
| Open Images V7 | images CC BY 2.0, annotations CC BY 4.0 | 9M, 2.7M masks | Google makes no promise about each image's license. |
| Wikimedia Commons | commercial use must be allowed (per file CC0, BY or BY-SA) | 100M+ | Filter by file license; personality rights. |
| Poly Haven, AmbientCG | CC0 | thousands | HDRIs, textures, models; Poly Haven asks for its API, not scraping. |
| Objaverse 1.0 | ODC-By; objects mostly CC BY 4.0 | 800K | Leave out its 77K non-commercial objects. |
| Museum open access (Met, NGA, Smithsonian, Art Institute of Chicago, Rijksmuseum) | CC0 for public-domain works | 50K to 2.8M each | Only items whose rights field says CC0 (Smithsonian, AIC, Rijksmuseum unverified). |
| TextOCR | CC BY 4.0 (on its Hugging Face card) | 28K images, 903K words | Text on Open Images. |
| HierText | CC BY-SA 4.0 | 11.6K images, 1.2M words | Share-alike: evaluation only, to be safe. |

Not usable: DIV2K and LSDIR, MIT-Adobe FiveK, KonIQ-10k, SA-1B
(unverified), SynthText and MJSynth data (unverified), SFHQ, Generated
Photos (its terms forbid machine learning), Sony FHIBE (not for training),
the Unsplash Full set; LOL, LSRW and SICE have no license found. Unclear:
COCO and MegaDepth images (mixed Flickr licenses), FairFace (CC BY 4.0, but
faces taken without consent), DIS5K (commercial users sign separate terms;
ask the authors), schirrmacher/humans (Apache-2.0, but made with Stable
Diffusion).

## Other sets checked

| Set | Terms (as read) | For us |
|---|---|---|
| Unsplash Lite (25K) | for "internal business purposes"; no redistribution | Probably usable for weights; small. The Full set is non-commercial: no. |
| Pexels | silent on machine learning; bulk redistribution forbidden | Unclear; no bulk route. |
| Openverse | an index; its terms forbid scraping | Not a source: go to the original hosts. |
| YFCC100M | Yahoo Webscope agreement; each item's own CC license | Only through CommonCatalog's CC-BY part. |
| DataComp | web-crawled; no terms on its page | No. |
| Hypersim | CC BY-SA 3.0; its meshes are bought assets | Share-alike: depth and haze evaluation only. |
| MegaDepth | depth CC BY 4.0; photos keep their Flickr licenses | Unclear. |
| DIS5K V1.0 | commercial users sign separate terms (unverified PDF) | Ask the authors if matting needs it. |
| schirrmacher/humans | Apache-2.0 card; pictures made with Stable Diffusion | Provenance unclear: not now. |
| FairFace | CC BY 4.0; scraped faces, no consent | Risky (GDPR). |
| Generated Photos | API terms forbid machine learning; datasets for internal use | Only by a paid agreement. |

## How each task would be trained

1. **Matting, hair included** (#530): no permissive real set exists.
   Synthetic: rendered people and hair (exact alpha) and Objaverse and Poly
   Haven objects over Poly Haven HDRIs and PD12M or Megalith photos; Open
   Images masks for the coarse stage.
2. **Colorization**: PD12M, Megalith, CommonCatalog and Open Images photos
   made gray, leaving out the already monochrome ones. No pairs needed.
3. **Low light and exposure** (#533): clean photos darkened synthetically
   (an inverted tone curve, lower exposure, sensor noise, a color cast);
   better, bracketed pairs we shoot ourselves.
4. **Text** (#529): our own renderer (OFL fonts on clean photos) gives
   boxes and text-free pairs; fine-tune on TextOCR.
5. **Face restoration**: faces cropped from the clean pools by our face
   finder, degraded synthetically. A CC0 license is not the sitter's
   consent: prefer historical portraits, or commission a consented shoot.
6. **Aesthetics and best of a burst** (#542): our own preference labels
   (a model as judge, or a small labeling pass); bursts simulated with blur,
   shake and closed eyes.
7. **Scratches, deblur, dehaze, JPEG artifacts** (#531, #532, #545, #548):
   large clean photos with procedural scratches, dust and folds (AmbientCG
   textures), blur kernels, haze from depth, and real JPEG encoding.
8. **Styles** (#537, #554): museum CC0 collections, through PD12M or each
   museum's own API.

## Habits

- Keep a manifest of every training image (source, license, author), so
  CC-BY can be credited on the licenses page and a takedown can be honored
  by retraining.
- Keep share-alike sources out of training; use them to evaluate.
- People: filter or get consent; a copyright license does not cover a
  person's likeness.

## Time on our own GPU (estimate, 2026-10-31)

On the RTX 4090 with 20 GB of its memory free, in bf16 mixed precision,
assuming about 40 to 50 TFLOPS sustained (roughly a third of the card's
peak; convolutional and windowed-attention nets rarely do better). "A run"
is one training to the end; a usable model usually takes 3 to 5 runs while
the data and losses are tuned. Data preparation (downloads, rendering,
synthetic pairs) is counted separately because it runs on the processor
and the disk, and can overlap the training.

| Task | Network (commercial license) | Data | Preparation | One run | Notes on 20 GB |
|---|---|---|---|---|---|
| Matting, hair (#530) | BiRefNet lite (Swin-T, MIT code; backbone from ImageNet) at 1024 px | about 50K synthetic composites | 2 to 6 days rendering hair and people in Blender on the same GPU (2 to 10 s each), or a few hours compositing only CC0 objects | 4 to 6 days (100 epochs at about 10 to 15 pictures a second) | batch 2 to 4 with gradient checkpointing; the HR model (2048 px) would not fit |
| Low light (#533) | HVI-CIDNet or IAT (1.9M and 0.1M parameters, MIT/Apache) | 50K to 200K synthetic pairs from clean photos | hours | 4 to 12 hours | batch 16+ at 256 to 384 px |
| Text detection and recognition (#529) | PP-OCR det (DBNet, MobileNetV3) and rec (SVTR), Apache-2.0 | 1M to 5M rendered text crops plus TextOCR | a day of rendering on the processor | det 6 to 12 hours, rec 1 to 2 days | small models, large batches; removal itself needs no training (LaMa fills the found text) |
| Scratches and damage (#531) | a U-Net segmenter | 100K clean photos with procedural damage | hours | under a day | |
| Deblur, dehaze, JPEG artifacts (#532, #548, #545) | NAFNet width 32, DehazeFormer-S, FBCNN (MIT/Apache) | 20K to 50K large clean photos, degraded on the fly | hours (download) | 1 to 2 days each (about 400K steps of 256 px crops) | batch 16 to 32 |
| Aesthetics, best of a burst (#542) | a small head on a frozen SigLIP 2 or DINOv2 (Apache) | 50K to 100K labeled pairs | 10 to 20 hours of labeling by Qwen3-VL on the same GPU (2 to 4 pairs a second), plus a small human check | under an hour | the backbone frozen; features computed once |
| Face restoration | CodeFormer-style (codebook, then transformer), our own code or an Apache reimplementation | 70K to 100K face crops from clean pools, degraded | a day to crop and filter, plus the consent question | 1 to 3 weeks (two stages) | batch 4 to 8 at 512 px; the longest and riskiest |
| Style transfer, one style (#537) | Johnson's fast style network | 80K clean photos and one CC0 painting | hours | 1 to 2 hours a style | |
| Any style (#554) | AdaIN or EFDM decoder (VGG encoder from ImageNet) | the same photos and 80K CC0 artworks | a day of downloads | about a day | |

Colorization is not on the list: DDColor's ImageNet training is within the
rule, so OM-4 ships it as it is. Retraining it on our own photos would take
about 1 to 2 days a run at 256 px (DDColor tiny, about 6M pictures seen).

In total: the quick wins (low light, scratches, JPEG, dehaze, deblur,
styles, aesthetics) are about two to three weeks of GPU time including
tuning runs; matting about two to three weeks with its rendering; face
restoration a month or more. Disk: a few hundred gigabytes for photo
subsets (a few hundred thousand large pictures), not the whole pools.

## Pages read

github.com/unsplash/datasets (TERMS.md); storage.googleapis.com/openimages
(V7 facts and figures); pexels.com/license; huggingface.co datasets
Spawning/PD12M, madebyollin/megalith-10m, common-canvas/commoncatalog-cc-by,
schirrmacher/humans, allenai/objaverse; data.vision.ee.ethz.ch/cvl/DIV2K;
ofsoundof.github.io/lsdir-data; polyhaven.com/license;
docs.ambientcg.com/license; github.com/metmuseum/openaccess;
github.com/NationalGalleryOfArt/opendata; the MIT-Adobe FiveK license;
commons.wikimedia.org/wiki/Commons:Licensing;
github.com/google-research-datasets/hiertext; github.com/joojs/fairface;
the KonIQ-10k database page; github.com/xuebinqin/DIS;
github.com/apple/ml-hypersim; cs.cornell.edu/projects/megadepth;
docs.openverse.org (terms of service); the Generated Photos terms;
fairnessbenchmark.ai.sony. Read only through search results (unverified):
SA-1B, Smithsonian, Art Institute of Chicago, Rijksmuseum, SynthText and
MJSynth, SFHQ, COCO, YFCC, DataComp.

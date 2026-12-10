//! On-device vision models, run with ONNX Runtime: subject selection
//! (BiRefNet, MIT), click-to-select objects (SAM 2.1 tiny, Apache-2.0) and
//! object removal (MI-GAN, MIT). Each is downloaded once, on first use.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use ort::session::Session;
use ort::value::Tensor;

use crate::assistant::local::ModelFile;
use crate::core::{Image, Mask};

/// A model and the files it needs.
#[derive(Debug)]
pub struct ModelSpec {
    pub id: &'static str,
    pub title: &'static str,
    /// What it is for, for the download prompt.
    pub purpose: &'static str,
    pub files: &'static [ModelFile],
    pub megabytes: u32,
}

pub const SUBJECT: ModelSpec = ModelSpec {
    id: "birefnet",
    title: "BiRefNet (lite)",
    purpose: crate::i18n::n_("Selects the subject of a photo and removes backgrounds."),
    files: &[ModelFile {
        name: "birefnet-lite.onnx",
        url: "https://huggingface.co/onnx-community/BiRefNet_lite-ONNX/resolve/de15b22ba131738a16dff04aab8bdf8dc32e3ac1/onnx/model.onnx",
        sha256: "5600024376f572a557870a5eb0afb1e5961636bef4e1e22132025467d0f03333",
    }],
    megabytes: 224,
};

/// #530: BiRefNet-matting (the authors' general matting weights, MIT code):
/// the same network at full size, trained for soft alpha, so hair and fur
/// keep their strands. One file of 972 MB, from the authors' release, used
/// when the person chooses Fine edges.
pub const MATTING: ModelSpec = ModelSpec {
    id: "birefnet-matting",
    title: "BiRefNet (matting)",
    purpose: crate::i18n::n_("Cuts out a subject with soft, fine edges around hair and fur."),
    files: &[ModelFile {
        name: "birefnet-matting.onnx",
        url: "https://github.com/ZhengPeng7/BiRefNet/releases/download/v1/BiRefNet-matting-epoch_100.onnx",
        sha256: "6065d27c615ea27308f5b88598dd8db116eb07436c7a323ca40d13b2866c309e",
    }],
    megabytes: 973,
};

/// OM-1: SAM 2.1 tiny (Meta, Apache-2.0): its graph and, beside it under
/// the name the graph gives, its weights.
pub const OBJECTS: ModelSpec = ModelSpec {
    id: "sam2",
    title: "SAM 2.1 (tiny)",
    purpose: crate::i18n::n_("Selects the object you click."),
    files: &[
        ModelFile {
            name: "sam2.1-tiny/vision_encoder.onnx",
            url: "https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/814a066640debee5a91e70aa401fb8e17e030503/onnx/vision_encoder.onnx",
            sha256: "4f30aacd3aaefbca81a0b7fe4c1fc96345570ea0a6f80ced599493d1b3be2e8c",
        },
        ModelFile {
            name: "sam2.1-tiny/vision_encoder.onnx_data",
            url: "https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/814a066640debee5a91e70aa401fb8e17e030503/onnx/vision_encoder.onnx_data",
            sha256: "e83df9866a5afe68ea7f0f721f18f65137fc3acbf0da1c74e946d363e09c69cc",
        },
        ModelFile {
            name: "sam2.1-tiny/prompt_encoder_mask_decoder.onnx",
            url: "https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/814a066640debee5a91e70aa401fb8e17e030503/onnx/prompt_encoder_mask_decoder.onnx",
            sha256: "874414704c5d686db7d206a35f6e15d26563d50c8c4468fccc6739bd7e491dcf",
        },
        ModelFile {
            name: "sam2.1-tiny/prompt_encoder_mask_decoder.onnx_data",
            url: "https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/814a066640debee5a91e70aa401fb8e17e030503/onnx/prompt_encoder_mask_decoder.onnx_data",
            sha256: "e9874d900dd4134ed60eab1e97910327c2419e0b2954485d8fd6e7f1a1470f47",
        },
    ],
    megabytes: 155,
};

pub const INPAINT: ModelSpec = ModelSpec {
    id: "migan",
    title: "MI-GAN",
    purpose: crate::i18n::n_("Removes objects and fills in what was behind them."),
    files: &[ModelFile {
        name: "migan.onnx",
        url: "https://huggingface.co/andraniksargsyan/migan/resolve/406830d0fa60666da0071c342ad2fbc8f30c5c64/migan_pipeline_v2.onnx",
        sha256: "6f1f3530a1a2324b19752018ce756088b07973cda8d7d890034ace5c8a48c40b",
    }],
    megabytes: 28,
};

/// LaMa (big-lama, Apache-2.0): better than MI-GAN at large holes and
/// repeating texture, at 512 x 512.
pub const LAMA: ModelSpec = ModelSpec {
    id: "lama",
    title: "LaMa",
    purpose: crate::i18n::n_(
        "Removes objects, even large ones, and fills in what was behind them with natural texture.",
    ),
    files: &[ModelFile {
        name: "lama.onnx",
        url: "https://huggingface.co/Carve/LaMa-ONNX/resolve/c3c0c9e468934d62e79c329e35d82dd09ff8c444/lama_fp32.onnx",
        sha256: "1faef5301d78db7dda502fe59966957ec4b79dd64e16f03ed96913c7a4eb68d6",
    }],
    megabytes: 208,
};

/// Depth Anything V2 small (Apache-2.0), 8-bit: how near each part of
/// the scene is.
pub const DEPTH: ModelSpec = ModelSpec {
    id: "depth",
    title: "Depth Anything V2 (small)",
    purpose: crate::i18n::n_("Sees how near or far each part of a photo is, for lens blur."),
    files: &[ModelFile {
        name: "depth-anything-v2-small.onnx",
        url: "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/4472b7362082ad9968fee890ca0f1e5aca36b93d/onnx/model_quantized.onnx",
        sha256: "fcf51f1b230362b28690bb9d1809bf0431f29cad20534e3f589bd7285547f20d",
    }],
    megabytes: 27,
};

const ESRGAN_ZIP: &str = "https://qaihub-public-assets.s3.us-west-2.amazonaws.com/qai-hub-models/models/real_esrgan_general_x4v3/releases/v0.64.0/real_esrgan_general_x4v3-onnx-float.zip";

pub const UPSCALE: ModelSpec = ModelSpec {
    id: "realesrgan",
    title: "Real-ESRGAN (compact)",
    purpose: crate::i18n::n_("Enlarges pictures with sharp, natural detail."),
    files: &[
        ModelFile {
            name: "real_esrgan_general_x4v3.onnx",
            url: ESRGAN_ZIP,
            sha256: "09e6b675a0a18a97e1057c8dd7e984ef878a0a02ce104430da525b6241c858e7",
        },
        ModelFile {
            name: "real_esrgan_general_x4v3.data",
            url: ESRGAN_ZIP,
            sha256: "512d0ec9940c2e9d85d27f2952f12a0b77b7841dc22df4ce9f3ea458bc98f37f",
        },
    ],
    megabytes: 5,
};

/// Real-ESRGAN x2plus: enlarges 2 times directly (OM-7). A third party's
/// ONNX conversion of the authors' weights.
pub const UPSCALE_2X: ModelSpec = ModelSpec {
    id: "realesrgan-x2",
    title: "Real-ESRGAN (2 times)",
    purpose: crate::i18n::n_("Enlarges pictures 2 times with sharp, natural detail."),
    files: &[ModelFile {
        name: "real_esrgan_x2plus.onnx",
        url: "https://huggingface.co/JoPmt/Real_Esrgan_x2_Onnx_Tflite_Tfjs/resolve/6f8b8b64f28bb8a75bb6637e209584a3d39b8a6a/model.onnx",
        sha256: "4b650e0f8cc10057635e24ac411902a54307401fb6c9f265bf6e1eaf9ae7c949",
    }],
    megabytes: 67,
};

/// NAFNet (SIDD, width 32): removes the noise of high-ISO and night photos.
pub const DENOISE: ModelSpec = ModelSpec {
    id: "nafnet",
    title: "NAFNet (denoise)",
    purpose: crate::i18n::n_("Removes the noise of high-ISO and night photos."),
    files: &[ModelFile {
        name: "nafnet-sidd-width32.onnx",
        url: "https://pixtorium.com/downloads/models/nafnet-sidd-width32.onnx",
        sha256: "c3af481193f1031704684df176c0099655c0cecf30dd8bd7f5aa64cadbd4ead4",
    }],
    megabytes: 117,
};

/// BE-1: MediaPipe's BlazeFace short-range detector finds faces and its
/// face landmark model places their points (Google, Apache-2.0; ONNX
/// conversions of the float16 Face Landmarker's two parts, checked against
/// Google's own files). YuNet was dropped: its training set, WIDER FACE,
/// is non-commercial (ML-5).
pub const FACES: ModelSpec = ModelSpec {
    id: "faces",
    title: "Face finder",
    purpose: crate::i18n::n_("Finds faces and their features, for Beauty and Reshape face."),
    files: &[FACE_DETECTOR, FACE_LANDMARKS],
    megabytes: 5,
};
const FACE_DETECTOR: ModelFile = ModelFile {
    name: "face-detector-short.onnx",
    url: "https://huggingface.co/fernandotonon/QtMeshEditor-blazeface-onnx/resolve/50f2c66ffbdf84beae8c267df2b49e5c5a5162e9/face_detector.onnx",
    sha256: "02a04d5d37c3558dc4d5274f7f8f0f0f01ac94e46c5ffb2cee82395d47e23181",
};
const FACE_LANDMARKS: ModelFile = ModelFile {
    name: "face-landmarks.onnx",
    url: "https://huggingface.co/naklitechie/face-landmarks-onnx/resolve/575c33816c840c5b156398adb485e4f8d138adc2/face_landmarks.onnx",
    sha256: "f38c3321ceffbc9e95103480ad38cc3f52e7e1bde2bcee7cd9355d0b9138ac0c",
};

pub mod bpe;
pub mod faces;
pub mod florence;

/// OM-2: Florence-2 base-ft (Microsoft, MIT): the picture reader and the
/// decoder at full precision, the parts between at 8 bits.
pub const VISION: ModelSpec = ModelSpec {
    id: "florence2",
    title: "Florence-2 (base-ft)",
    purpose: crate::i18n::n_("Finds what your words name in a picture and describes the picture."),
    files: &[
        ModelFile {
            name: "florence-2-base-ft/vision_encoder.onnx",
            url: "https://huggingface.co/onnx-community/Florence-2-base-ft/resolve/e88a44eaf3791a35eae0c5a47b3dbcd36e67eb6f/onnx/vision_encoder.onnx",
            sha256: "d67258cdfdebfa21285dad9e7bd4bd99725236d0aaef9e474a1b24a6ec471351",
        },
        ModelFile {
            name: "florence-2-base-ft/embed_tokens_quantized.onnx",
            url: "https://huggingface.co/onnx-community/Florence-2-base-ft/resolve/e88a44eaf3791a35eae0c5a47b3dbcd36e67eb6f/onnx/embed_tokens_quantized.onnx",
            sha256: "6b2258db1c8ee9b160576ccde3cd3814d83a2edaed0dd1c6ca9ff3c38fa62214",
        },
        ModelFile {
            name: "florence-2-base-ft/encoder_model_quantized.onnx",
            url: "https://huggingface.co/onnx-community/Florence-2-base-ft/resolve/e88a44eaf3791a35eae0c5a47b3dbcd36e67eb6f/onnx/encoder_model_quantized.onnx",
            sha256: "f4ad7a68f1fb875d3bcf735ea14a7021b7ba7e83baf7cf10289881b4ed6d9b85",
        },
        ModelFile {
            name: "florence-2-base-ft/decoder_model_merged.onnx",
            url: "https://huggingface.co/onnx-community/Florence-2-base-ft/resolve/e88a44eaf3791a35eae0c5a47b3dbcd36e67eb6f/onnx/decoder_model_merged.onnx",
            sha256: "5207affad8815294233b8679ee9ecb614906f819a1890d95a01b9ca68c392a79",
        },
        ModelFile {
            name: "florence-2-base-ft/tokenizer.json",
            url: "https://huggingface.co/onnx-community/Florence-2-base-ft/resolve/e88a44eaf3791a35eae0c5a47b3dbcd36e67eb6f/tokenizer.json",
            sha256: "d69dcdb2323e124ac4f800cb9863ddccea0d7bb11e16125e8df3bd60f2f8aeac",
        },
    ],
    megabytes: 840,
};

/// OM-3: MediaPipe's Selfie Multiclass (Google, Apache-2.0).
pub const PARTS: ModelSpec = ModelSpec {
    id: "person_parts",
    title: "Person parts (MediaPipe)",
    purpose: crate::i18n::n_("Selects hair, skin, clothes and accessories."),
    files: &[ModelFile {
        name: "selfie-multiclass-256.onnx",
        url: "https://huggingface.co/senty-au/selfie_multiclass_256x256-ONNX/resolve/6db8421a7150ac20558f2c24675078eb3a1a04d0/onnx/model.onnx",
        sha256: "35ec1ecd9ee7f85073c99c00020b7f6751b69506eeacf683bc8665f6117f85b0",
    }],
    megabytes: 17,
};

pub mod parts;

/// OM-4: DDColor tiny (Alibaba DAMO, Apache-2.0, trained on ImageNet),
/// Qualcomm AI Hub's ONNX export at 256 x 256.
pub const COLORIZE: ModelSpec = ModelSpec {
    id: "ddcolor",
    title: "DDColor (tiny)",
    purpose: crate::i18n::n_("Puts natural color into black-and-white photos."),
    files: &[
        ModelFile {
            name: "ddcolor.onnx",
            url: DDCOLOR_ZIP,
            sha256: "310d0c66a38cd8cfd7d9d93fdb5500fef79d584fe59e25a417aea5915a6b3733",
        },
        ModelFile {
            name: "ddcolor.data",
            url: DDCOLOR_ZIP,
            sha256: "5b65cb3eab9fa4ae9ecacd539b148fa51157655732022913b1cf47346f93940c",
        },
    ],
    megabytes: 228,
};
const DDCOLOR_ZIP: &str = "https://qaihub-public-assets.s3.us-west-2.amazonaws.com/qai-hub-models/models/ddcolor/releases/v0.65.0/ddcolor-onnx-float.zip";

pub mod colorize;

/// OM-13: Informative Drawings, two styles of pen drawing (third parties'
/// ONNX conversions of the authors' weights).
pub const LINEART: ModelSpec = ModelSpec {
    id: "lineart",
    title: "Informative Drawings",
    purpose: crate::i18n::n_("Draws a picture as a pen drawing, in a fine or a bold style."),
    files: &[
        ModelFile {
            name: "informative-drawings-fine.onnx",
            url: "https://huggingface.co/rocca/informative-drawings-line-art-onnx/resolve/d38eccbd448cdcd228fb81d708506e5e60b41ccb/model.onnx",
            sha256: "1fef40b8f7126d827e30fbebccf95ae9b0b391795df926bf9366a821bad4f498",
        },
        ModelFile {
            name: "informative-drawings-contour-512.onnx",
            url: "https://huggingface.co/x-Liola-x/informative-drawings-onnx/resolve/f6030b3ad1e84c5ebcf1e508a67b8d4ae697ccda/informative-drawings_contour_512x512.onnx",
            sha256: "be530d9363da7082879a536189e72d79524ec35ba4478640d832fc26daf733c4",
        },
    ],
    megabytes: 34,
};
pub mod lineart;

/// OM-21: TEED, a tiny edge detector (Soria et al., MIT; trained on BIPED),
/// exported to ONNX from the authors' published weights by Pixtorium (one
/// file, any size, 0.25 MB).
pub const OUTLINE: ModelSpec = ModelSpec {
    id: "outline",
    title: "TEED (outlines)",
    purpose: crate::i18n::n_("Finds the edges of a picture, to draw it as an outline."),
    files: &[ModelFile {
        name: "teed.onnx",
        url: "https://pixtorium.com/downloads/models/teed.onnx",
        sha256: "0680d0f778148f89fb91a103c106f2a6e2be7ab8110f5e2ab587e88b907a53dd",
    }],
    megabytes: 1,
};
pub mod outline;
#[cfg(not(target_arch = "wasm32"))]
pub mod passport;
/// OM-22: DCT-Net (Alibaba DAMO, Apache-2.0), one model per cartoon style:
/// our conversion of the authors' TensorFlow graphs (the head network and
/// the background network in one ONNX file, weights stored at half
/// precision), served from the site. Each also needs the face finder.
pub const CARTOON_ANIME: ModelSpec = ModelSpec {
    id: "cartoon-anime",
    title: "DCT-Net (anime)",
    purpose: CARTOON_PURPOSE,
    files: &[
        ModelFile {
            name: "cartoon-anime.onnx",
            url: "https://pixtorium.com/downloads/models/cartoon-anime.onnx",
            sha256: "fa359a93f54430d6197d53d37d456d2976741ec4e3fe1d6e26bfd851a957becb",
        },
        FACE_DETECTOR,
        FACE_LANDMARKS,
    ],
    megabytes: 11,
};
pub const CARTOON_3D: ModelSpec = ModelSpec {
    id: "cartoon-3d",
    title: "DCT-Net (3D)",
    purpose: CARTOON_PURPOSE,
    files: &[
        ModelFile {
            name: "cartoon-3d.onnx",
            url: "https://pixtorium.com/downloads/models/cartoon-3d.onnx",
            sha256: "a6c3e21a4c691e95fb5963d5efa57a98f0d28a26838cad463b3c9a861a466cfb",
        },
        FACE_DETECTOR,
        FACE_LANDMARKS,
    ],
    megabytes: 8,
};
pub const CARTOON_HANDDRAWN: ModelSpec = ModelSpec {
    id: "cartoon-handdrawn",
    title: "DCT-Net (hand-drawn)",
    purpose: CARTOON_PURPOSE,
    files: &[
        ModelFile {
            name: "cartoon-handdrawn.onnx",
            url: "https://pixtorium.com/downloads/models/cartoon-handdrawn.onnx",
            sha256: "9f001b7f0285a005412426b069ef845ae3e938d1c32d46cac6e26199248da0c3",
        },
        FACE_DETECTOR,
        FACE_LANDMARKS,
    ],
    megabytes: 11,
};
pub const CARTOON_SKETCH: ModelSpec = ModelSpec {
    id: "cartoon-sketch",
    title: "DCT-Net (sketch)",
    purpose: CARTOON_PURPOSE,
    files: &[
        ModelFile {
            name: "cartoon-sketch.onnx",
            url: "https://pixtorium.com/downloads/models/cartoon-sketch.onnx",
            sha256: "cdb6d5fc08cb378992ac65fc58091ef11d9ec2f4821e74d5120c8a87456e37aa",
        },
        FACE_DETECTOR,
        FACE_LANDMARKS,
    ],
    megabytes: 11,
};
const CARTOON_PURPOSE: &str =
    crate::i18n::n_("Draws a picture, and the faces in it, as a cartoon portrait.");
pub mod cartoon;
// BEGIN styles (the styles' networks, docs/requirements/styles-provenance.md)
const STYLE_VAN_GOGH: ModelSpec = ModelSpec {
    id: "style-van_gogh",
    title: "Van Gogh style",
    purpose: crate::i18n::n_("Paints a picture in the style of one public-domain painting."),
    files: &[ModelFile {
        name: "style-van_gogh.onnx",
        url: "https://pixtorium.com/downloads/models/style-van_gogh.onnx",
        sha256: "8ce7c591a2023d326676a0fc3cfc1b61d0704877aa50d2eedcb5318d96747b9a",
    }],
    megabytes: 7,
};
const STYLE_MUNCH: ModelSpec = ModelSpec {
    id: "style-munch",
    title: "Munch style",
    purpose: crate::i18n::n_("Paints a picture in the style of one public-domain painting."),
    files: &[ModelFile {
        name: "style-munch.onnx",
        url: "https://pixtorium.com/downloads/models/style-munch.onnx",
        sha256: "5679e67973dd3c6568843affcc6238a35998e9f0f99fd8059630b05a4a3dcd82",
    }],
    megabytes: 7,
};
const STYLE_KANDINSKY: ModelSpec = ModelSpec {
    id: "style-kandinsky",
    title: "Kandinsky style",
    purpose: crate::i18n::n_("Paints a picture in the style of one public-domain painting."),
    files: &[ModelFile {
        name: "style-kandinsky.onnx",
        url: "https://pixtorium.com/downloads/models/style-kandinsky.onnx",
        sha256: "fc007c41f38d82cbaf765a5a648d0b6d4e17281a42ab9d69fdc967a01f9fce45",
    }],
    megabytes: 7,
};
const STYLE_GAUGUIN: ModelSpec = ModelSpec {
    id: "style-gauguin",
    title: "Gauguin style",
    purpose: crate::i18n::n_("Paints a picture in the style of one public-domain painting."),
    files: &[ModelFile {
        name: "style-gauguin.onnx",
        url: "https://pixtorium.com/downloads/models/style-gauguin.onnx",
        sha256: "ffea8108f02e4b3e483ae21683203399ae8e4008a3666b8f55c729f4ae2db5bc",
    }],
    megabytes: 7,
};
const STYLE_CEZANNE: ModelSpec = ModelSpec {
    id: "style-cezanne",
    title: "Cezanne style",
    purpose: crate::i18n::n_("Paints a picture in the style of one public-domain painting."),
    files: &[ModelFile {
        name: "style-cezanne.onnx",
        url: "https://pixtorium.com/downloads/models/style-cezanne.onnx",
        sha256: "ab8b7d1ba44a1ad3ac26f15be2ede7c4f42cfd8364cd9e43507cdea966ae951c",
    }],
    megabytes: 7,
};
const STYLE_TURNER: ModelSpec = ModelSpec {
    id: "style-turner",
    title: "Turner style",
    purpose: crate::i18n::n_("Paints a picture in the style of one public-domain painting."),
    files: &[ModelFile {
        name: "style-turner.onnx",
        url: "https://pixtorium.com/downloads/models/style-turner.onnx",
        sha256: "432623398529959623f0820f03663dcbe368bf4076d7821734cb770f80c11aec",
    }],
    megabytes: 7,
};
const STYLE_LAUTREC: ModelSpec = ModelSpec {
    id: "style-lautrec",
    title: "Toulouse-Lautrec style",
    purpose: crate::i18n::n_("Paints a picture in the style of one public-domain painting."),
    files: &[ModelFile {
        name: "style-lautrec.onnx",
        url: "https://pixtorium.com/downloads/models/style-lautrec.onnx",
        sha256: "2f101bee201b381f6dd65831b3e6af6dd0f8821a81a3253724868a8c437ace73",
    }],
    megabytes: 7,
};
const STYLE_HOKUSAI: ModelSpec = ModelSpec {
    id: "style-hokusai",
    title: "Hokusai style",
    purpose: crate::i18n::n_("Paints a picture in the style of one public-domain painting."),
    files: &[ModelFile {
        name: "style-hokusai.onnx",
        url: "https://pixtorium.com/downloads/models/style-hokusai.onnx",
        sha256: "169d848d3038f82b2d8d4a138a57607a9d4c8bbf9fb50100e97e3a4a3fc0aded",
    }],
    megabytes: 7,
};
const STYLE_INK_LANDSCAPE: ModelSpec = ModelSpec {
    id: "style-ink_landscape",
    title: "Ink landscape style",
    purpose: crate::i18n::n_("Paints a picture in the style of one public-domain painting."),
    files: &[ModelFile {
        name: "style-ink_landscape.onnx",
        url: "https://pixtorium.com/downloads/models/style-ink_landscape.onnx",
        sha256: "fe73fe3baadce7fd7255cb7d30678c2d2eb5092f8bb8eae19a695bf2fa0ec77e",
    }],
    megabytes: 7,
};
pub const STYLE_LIST: [styles::Style; 9] = [
    styles::Style {
        id: "van_gogh",
        spec: &STYLE_VAN_GOGH,
    },
    styles::Style {
        id: "munch",
        spec: &STYLE_MUNCH,
    },
    styles::Style {
        id: "kandinsky",
        spec: &STYLE_KANDINSKY,
    },
    styles::Style {
        id: "gauguin",
        spec: &STYLE_GAUGUIN,
    },
    styles::Style {
        id: "cezanne",
        spec: &STYLE_CEZANNE,
    },
    styles::Style {
        id: "turner",
        spec: &STYLE_TURNER,
    },
    styles::Style {
        id: "lautrec",
        spec: &STYLE_LAUTREC,
    },
    styles::Style {
        id: "hokusai",
        spec: &STYLE_HOKUSAI,
    },
    styles::Style {
        id: "ink_landscape",
        spec: &STYLE_INK_LANDSCAPE,
    },
];
// END styles
pub mod styles;

/// OM-17: FBCNN (Jiang et al., Apache-2.0; trained on DIV2K, Flickr2K and
/// other public photo sets): removes the blocks and ringing of a
/// compressed JPEG. A third party's ONNX conversion (mixed precision, one
/// fixed 512 by 512 tile), pinned by commit and checksum.
pub const JPEG: ModelSpec = ModelSpec {
    id: "jpeg",
    title: "FBCNN (JPEG artifacts)",
    purpose: crate::i18n::n_("Removes the blocks and ringing of a compressed JPEG."),
    files: &[ModelFile {
        name: "fbcnn-color-512.onnx",
        url: "https://huggingface.co/artiva-ai/modelos/resolve/2f5528556abb9a543bc2af8f7405b0466bdca82b/fbcnn_color_512_mixto.onnx",
        sha256: "0b96fa980bae7f0fd0d017521113b4a414d327fb39a52d27d3fdfd4a5d0f84da",
    }],
    megabytes: 140,
};
pub mod jpeg;

/// OM-5: PP-OCRv4 text detector and recognizer (Baidu PaddlePaddle,
/// Apache-2.0), the ONNX files of RapidOCR's model repository.
pub const TEXT: ModelSpec = ModelSpec {
    id: "ppocr",
    title: "PP-OCRv4 (text)",
    purpose: crate::i18n::n_("Finds and reads the text in a picture."),
    files: &[
        ModelFile {
            name: "ppocr-v4-det.onnx",
            url: "https://huggingface.co/SWHL/RapidOCR/resolve/1cfba2e90fc938db55889873735088de210cc173/PP-OCRv4/ch_PP-OCRv4_det_infer.onnx",
            sha256: "d2a7720d45a54257208b1e13e36a8479894cb74155a5efe29462512d42f49da9",
        },
        ModelFile {
            name: "ppocr-v4-rec.onnx",
            url: "https://huggingface.co/SWHL/RapidOCR/resolve/1cfba2e90fc938db55889873735088de210cc173/PP-OCRv4/ch_PP-OCRv4_rec_infer.onnx",
            sha256: "48fc40f24f6d2a207a2b1091d3437eb3cc3eb6b676dc3ef9c37384005483683b",
        },
    ],
    megabytes: 16,
};

pub mod ocr;

/// OM-6: UVDoc (MIT), flattens a photographed page; the ONNX file of
/// PaddlePaddle's PaddleOCR (Apache-2.0).
pub const UVDOC: ModelSpec = ModelSpec {
    id: "uvdoc",
    title: "UVDoc (documents)",
    purpose: crate::i18n::n_("Flattens a photographed page: its curves and perspective undone."),
    files: &[ModelFile {
        name: "uvdoc.onnx",
        url: "https://huggingface.co/PaddlePaddle/UVDoc_onnx/resolve/3bcf535371727d11e783101f79a504c68848aae3/inference.onnx",
        sha256: "54cab30dc2cf347b4f3d6971c833b1c3d84f5ef17280f1f6d15796bff20e63d6",
    }],
    megabytes: 32,
};

pub mod document;

pub const ALL: [&ModelSpec; 31] = [
    &SUBJECT,
    &MATTING,
    &OBJECTS,
    &INPAINT,
    &LAMA,
    &UPSCALE,
    &UPSCALE_2X,
    &DEPTH,
    &DENOISE,
    &FACES,
    &VISION,
    &PARTS,
    &COLORIZE,
    &TEXT,
    &UVDOC,
    &LINEART,
    &OUTLINE,
    &JPEG,
    &CARTOON_ANIME,
    &CARTOON_3D,
    &CARTOON_HANDDRAWN,
    &CARTOON_SKETCH,
    &STYLE_VAN_GOGH,
    &STYLE_MUNCH,
    &STYLE_KANDINSKY,
    &STYLE_GAUGUIN,
    &STYLE_CEZANNE,
    &STYLE_TURNER,
    &STYLE_LAUTREC,
    &STYLE_HOKUSAI,
    &STYLE_INK_LANDSCAPE,
];

pub fn path(file: &str) -> Option<PathBuf> {
    crate::assistant::local::models_dir().map(|d| d.join(file))
}

pub fn ready(spec: &ModelSpec) -> bool {
    spec.files
        .iter()
        .all(|f| path(f.name).is_some_and(|p| p.is_file()))
}

/// Downloads what is missing of `spec`.
pub fn download(
    spec: &ModelSpec,
    progress: &crate::assistant::local::Progress,
) -> Result<(), String> {
    crate::assistant::local::download_files(spec.files, progress)
}

/// How a missing model is got, said after what is missing (UX-259).
pub const DOWNLOAD_HOW: &str = crate::i18n::n_(
    "Pixtorium's window offers the download the first time a command needs it; once it is downloaded, ask again.",
);

/// What a call that needs `spec` says when it is not downloaded.
pub fn missing(spec: &ModelSpec) -> String {
    crate::i18n::en_args(
        "{title} is not downloaded yet ({mb} MB). {purpose_en} Pixtorium's window offers the download the first time a command needs it; once it is downloaded, ask again.",
        &[
            ("title", &spec.title),
            ("mb", &spec.megabytes),
            ("purpose_en", &spec.purpose),
        ],
    )
}

/// The model a failure says is missing, if it says so.
pub fn missing_in(text: &str) -> Option<&'static ModelSpec> {
    ALL.into_iter()
        .find(|s| text.contains(&format!("{} is not downloaded yet", s.title)))
}

pub mod device;

/// Forgets the loaded models, so each loads again (on the device now chosen).
fn forget_sessions() {
    if let Ok(mut all) = sessions().lock() {
        all.clear();
    }
}

/// Loaded sessions, by file.
fn sessions() -> &'static Mutex<HashMap<&'static str, Session>> {
    static S: OnceLock<Mutex<HashMap<&'static str, Session>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Runs `f` with the session for `file` of `spec` (loaded once).
fn with_session<T>(
    spec: &ModelSpec,
    file: &'static str,
    f: impl FnOnce(&mut Session) -> Result<T, String>,
) -> Result<T, String> {
    if !ready(spec) {
        return Err(missing(spec));
    }
    let mut all = sessions().lock().map_err(|_| "model lock")?;
    if !all.contains_key(file) {
        let p = path(file).ok_or("no models folder")?;
        all.insert(file, device::load(&p)?);
    }
    f(all.get_mut(file).unwrap())
}

/// Runs `f` with the sessions for two files of `spec` at once (a model in
/// parts that take turns, as Florence-2's decoder and its embeddings do).
fn with_sessions<T>(
    spec: &ModelSpec,
    files: [&'static str; 2],
    f: impl FnOnce(&mut Session, &mut Session) -> Result<T, String>,
) -> Result<T, String> {
    if !ready(spec) {
        return Err(missing(spec));
    }
    let mut all = sessions().lock().map_err(|_| "model lock")?;
    for file in files {
        if !all.contains_key(file) {
            let p = path(file).ok_or("no models folder")?;
            all.insert(file, device::load(&p)?);
        }
    }
    match all.get_disjoint_mut(files.each_ref()) {
        [Some(a), Some(b)] => f(a, b),
        _ => Err("model sessions".into()),
    }
}

fn err(e: impl std::fmt::Display) -> String {
    model_error(&e.to_string())
}

/// AS-98: what to say when a model fails: in plain words when the
/// computer ran out of memory for it, not the runtime's own text.
pub fn model_error(e: &str) -> String {
    let low = e.to_ascii_lowercase();
    if low.contains("failed to allocate")
        || low.contains("out of memory")
        || low.contains("bad_alloc")
        || low.contains("bfc_arena")
    {
        "the computer ran out of memory for the model; close other programs or try a smaller picture or area".into()
    } else {
        format!("model: {e}")
    }
}

/// Bilinear resize of a float plane.
fn resize_plane(src: &[f32], w: usize, h: usize, nw: usize, nh: usize) -> Vec<f32> {
    let mut out = vec![0f32; nw * nh];
    for y in 0..nh {
        let fy = ((y as f32 + 0.5) * h as f32 / nh as f32 - 0.5).clamp(0.0, (h - 1) as f32);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(h - 1);
        for x in 0..nw {
            let fx = ((x as f32 + 0.5) * w as f32 / nw as f32 - 0.5).clamp(0.0, (w - 1) as f32);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(w - 1);
            let a = src[y0 * w + x0] * (1.0 - tx) + src[y0 * w + x1] * tx;
            let b = src[y1 * w + x0] * (1.0 - tx) + src[y1 * w + x1] * tx;
            out[y * nw + x] = a * (1.0 - ty) + b * ty;
        }
    }
    out
}

/// The subject of the photo, as a soft mask (255 = subject).
pub fn subject_mask(img: &Image) -> Result<Mask, String> {
    subject_mask_by(img, &SUBJECT, "birefnet-lite.onnx")
}

/// #530: the subject with fine edges (hair, fur) from the matting model.
pub fn subject_mask_fine(img: &Image) -> Result<Mask, String> {
    subject_mask_by(img, &MATTING, "birefnet-matting.onnx")
}

/// The subject with fine edges when `fine`, else the usual.
pub fn subject_mask_choice(img: &Image, fine: bool) -> Result<Mask, String> {
    if fine {
        subject_mask_fine(img)
    } else {
        subject_mask(img)
    }
}

fn subject_mask_by(img: &Image, spec: &ModelSpec, file: &'static str) -> Result<Mask, String> {
    const S: usize = 1024;
    let small = crate::ops::transform::resize(img, S, S);
    let (mean, std) = ([0.485f32, 0.456, 0.406], [0.229f32, 0.224, 0.225]);
    let mut input = vec![0f32; 3 * S * S];
    for (i, p) in small.px.iter().enumerate() {
        for c in 0..3 {
            input[c * S * S + i] = (p[c] as f32 / 255.0 - mean[c]) / std[c];
        }
    }
    let logits = with_session(spec, file, |s| {
        let t = Tensor::from_array(([1usize, 3, S, S], input)).map_err(err)?;
        let out = s.run(ort::inputs!["input_image" => t]).map_err(err)?;
        let (_, data) = out["output_image"]
            .try_extract_tensor::<f32>()
            .map_err(err)?;
        Ok(data.to_vec())
    })?;
    let prob: Vec<f32> = logits.iter().map(|v| 1.0 / (1.0 + (-v).exp())).collect();
    let full = resize_plane(&prob, S, S, img.w, img.h);
    Ok(Mask {
        w: img.w,
        h: img.h,
        data: full
            .iter()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect(),
    })
}

/// The object at the given points (x, y, and whether the point is on the
/// object (true) or on background (false)), and/or inside `boxed` (a
/// rectangle around it; SAM's strongest prompt), as a mask.
pub fn object_mask(
    img: &Image,
    points: &[(f32, f32, bool)],
    boxed: Option<crate::core::Rect>,
) -> Result<Mask, String> {
    if points.is_empty() && boxed.is_none() {
        return Err(crate::i18n::en_args("click on the object", &[]));
    }
    let emb = sam_embeddings(img)?;
    // Points and the box in the model's 1024-square frame, the picture
    // stretched to it.
    let (kx, ky) = (SAM / img.w as f32, SAM / img.h as f32);
    let coords: Vec<f32> = points
        .iter()
        .flat_map(|&(x, y, _)| [x * kx, y * ky])
        .collect();
    let labels: Vec<i64> = points.iter().map(|&(_, _, on)| on as i64).collect();
    let boxes: Vec<f32> = boxed
        .map(|b| {
            vec![
                b.x as f32 * kx,
                b.y as f32 * ky,
                (b.x + b.w) as f32 * kx,
                (b.y + b.h) as f32 * ky,
            ]
        })
        .unwrap_or_default();
    let (n, nb) = (labels.len(), boxes.len() / 4);
    let (scores, masks, side) = with_session(&OBJECTS, SAM_DECODER, |s| {
        let [e0, e1, e2] = &*emb;
        let out = s
            .run(ort::inputs![
                "input_points" => Tensor::from_array(([1usize, 1, n, 2], coords)).map_err(err)?,
                "input_labels" => Tensor::from_array(([1usize, 1, n], labels)).map_err(err)?,
                "input_boxes" => Tensor::from_array(([1usize, nb, 4], boxes)).map_err(err)?,
                "image_embeddings.0" => Tensor::from_array(([1usize, 32, 256, 256], e0.clone())).map_err(err)?,
                "image_embeddings.1" => Tensor::from_array(([1usize, 64, 128, 128], e1.clone())).map_err(err)?,
                "image_embeddings.2" => Tensor::from_array(([1usize, 256, 64, 64], e2.clone())).map_err(err)?,
            ])
            .map_err(err)?;
        let (_, iou) = out["iou_scores"].try_extract_tensor::<f32>().map_err(err)?;
        let (shape, m) = out["pred_masks"].try_extract_tensor::<f32>().map_err(err)?;
        let side = shape[shape.len() - 1] as usize;
        Ok((iou.to_vec(), m.to_vec(), side))
    })?;
    // The mask the model rates best (of the first prompt's three).
    let k = (0..3.min(scores.len()))
        .max_by(|&a, &b| scores[a].total_cmp(&scores[b]))
        .unwrap_or(0);
    let low = &masks[k * side * side..(k + 1) * side * side];
    // Enlarged smoothly before it is cut, so the edge has no speckles.
    let logits = resize_plane(low, side, side, img.w, img.h);
    Ok(Mask {
        w: img.w,
        h: img.h,
        // Logits: a soft edge over about a unit either side of 0.
        data: logits
            .iter()
            .map(|v| ((v + 1.0) / 2.0).clamp(0.0, 1.0))
            .map(|v| (v * 255.0 + 0.5) as u8)
            .collect(),
    })
}

const SAM: f32 = 1024.0;
const SAM_ENCODER: &str = "sam2.1-tiny/vision_encoder.onnx";
const SAM_DECODER: &str = "sam2.1-tiny/prompt_encoder_mask_decoder.onnx";

pub type SamEmbeddings = std::sync::Arc<[Vec<f32>; 3]>;

/// OM-1: SAM 2.1's reading of `img`, kept for the last few pictures (by
/// their pixels), so the next click on one answers at once.
pub fn sam_embeddings(img: &Image) -> Result<SamEmbeddings, String> {
    use std::hash::Hasher;
    type Kept = Mutex<Vec<(u64, SamEmbeddings)>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_usize(img.w);
    h.write_usize(img.h);
    h.write(img.px.as_flattened());
    let key = h.finish();
    let kept = KEPT.get_or_init(|| Mutex::new(Vec::new()));
    if let Some((_, e)) = kept
        .lock()
        .map_err(|_| "model lock")?
        .iter()
        .find(|(k, _)| *k == key)
    {
        return Ok(e.clone());
    }
    const S: usize = 1024;
    let small = crate::ops::transform::resize(img, S, S);
    let (mean, std) = ([0.485f32, 0.456, 0.406], [0.229f32, 0.224, 0.225]);
    let mut input = vec![0f32; 3 * S * S];
    for (i, p) in small.px.iter().enumerate() {
        for c in 0..3 {
            input[c * S * S + i] = (p[c] as f32 / 255.0 - mean[c]) / std[c];
        }
    }
    let e = with_session(&OBJECTS, SAM_ENCODER, |s| {
        let t = Tensor::from_array(([1usize, 3, S, S], input)).map_err(err)?;
        let out = s.run(ort::inputs!["pixel_values" => t]).map_err(err)?;
        let get = |name: &str| -> Result<Vec<f32>, String> {
            let (_, d) = out[name].try_extract_tensor::<f32>().map_err(err)?;
            Ok(d.to_vec())
        };
        Ok([
            get("image_embeddings.0")?,
            get("image_embeddings.1")?,
            get("image_embeddings.2")?,
        ])
    })?;
    let e: SamEmbeddings = std::sync::Arc::new(e);
    let mut all = kept.lock().map_err(|_| "model lock")?;
    all.push((key, e.clone()));
    if all.len() > 4 {
        all.remove(0);
    }
    Ok(e)
}

/// Enlarges `img` 2, 3 or 4 times with Real-ESRGAN: 2 times by x2plus, the
/// others by the compact 4 times model, in 128-pixel tiles overlapping by
/// 16 pixels, each contributing only its center.
pub fn upscale(img: &Image, factor: usize) -> Result<Image, String> {
    const M: usize = 16; // margin kept from each tile's edges
    let factor = factor.clamp(2, 4);
    // The model's own scale, its graph and its tensor names.
    let (native, spec, file, input_name, output_name) = if factor == 2 {
        (2, &UPSCALE_2X, "real_esrgan_x2plus.onnx", "input", "output")
    } else {
        (
            4,
            &UPSCALE,
            "real_esrgan_general_x4v3.onnx",
            "image",
            "upscaled_image",
        )
    };
    // The 2 times model costs about a fifth less per picture pixel in
    // 192-pixel tiles (less of each tile is margin) than in 128-pixel ones.
    let t_side: usize = if native == 2 { UPSCALE_2X_TILE } else { 128 };
    let step = t_side - 2 * M;
    let (w, h) = (img.w, img.h);
    let (bw, bh) = (w * native, h * native);
    if crate::core::checked_area(bw, bh).is_none() || bw * bh > 200_000_000 {
        return Err(crate::i18n::en_args(
            "{w} x {h} is too large to enlarge {n} times; crop or make it smaller first",
            &[("w", &w), ("h", &h), ("n", &native)],
        ));
    }
    let px = |x: i64, y: i64| -> [u8; 3] {
        // Mirror at the edges.
        let fx = |v: i64, n: usize| -> usize {
            let n = n as i64;
            let mut v = v;
            if v < 0 {
                v = -v - 1;
            }
            if v >= n {
                v = 2 * n - v - 1;
            }
            v.clamp(0, n - 1) as usize
        };
        img.get(fx(x, w), fx(y, h))
    };
    let mut big = Image::new(bw, bh, [0, 0, 0]);
    with_session(spec, file, |s| {
        for ty in (0..h).step_by(step) {
            for tx in (0..w).step_by(step) {
                let (x0, y0) = (tx as i64 - M as i64, ty as i64 - M as i64);
                let mut input = vec![0f32; 3 * t_side * t_side];
                for y in 0..t_side {
                    for x in 0..t_side {
                        let p = px(x0 + x as i64, y0 + y as i64);
                        for c in 0..3 {
                            input[c * t_side * t_side + y * t_side + x] = p[c] as f32 / 255.0;
                        }
                    }
                }
                let t = Tensor::from_array(([1usize, 3, t_side, t_side], input)).map_err(err)?;
                let out = s.run(ort::inputs![input_name => t]).map_err(err)?;
                let (_, data) = out[output_name].try_extract_tensor::<f32>().map_err(err)?;
                let o = native * t_side;
                // The tile's center (step × step source pixels) goes in.
                for y in 0..native * step.min(h - ty) {
                    for x in 0..native * step.min(w - tx) {
                        let (sx, sy) = (native * M + x, native * M + y);
                        let v: [u8; 3] = std::array::from_fn(|c| {
                            (data[c * o * o + sy * o + sx].clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                        });
                        big.set(native * tx + x, native * ty + y, v);
                    }
                }
            }
        }
        Ok(())
    })?;
    // UX-105: no halos or over-dark strokes beyond a plain
    // enlargement's range (skipped for very large results: memory).
    if bw * bh <= 40_000_000 {
        let plain = crate::ops::transform::resize(img, bw, bh);
        big = limit_to_reference(&big, &plain, native, 0.2);
    }
    Ok(if factor == native {
        big
    } else {
        crate::ops::transform::resize(&big, w * factor, h * factor)
    })
}

/// AE-10: runs `run` over `img` in `tile`-pixel squares that overlap, and
/// blends the overlaps with a ramp, so a picture of any size is processed
/// in a small, fixed amount of memory with no seam. `run` takes and gives
/// one tile as planar floats (3 × tile × tile, 0 to 1).
pub fn tiled(
    img: &Image,
    tile: usize,
    overlap: usize,
    mut run: impl FnMut(&[f32]) -> Result<Vec<f32>, String>,
) -> Result<Image, String> {
    let (w, h) = (img.w, img.h);
    let step = tile - 2 * overlap;
    // Mirror at the edges, as often as it takes for a small picture.
    let fold = |v: i64, n: usize| -> usize {
        let n = n as i64;
        let m = v.rem_euclid(2 * n);
        (if m >= n { 2 * n - 1 - m } else { m }) as usize
    };
    let ramp: Vec<f32> = (0..tile)
        .map(|i| ((i + 1).min(tile - i) as f32 / overlap as f32).min(1.0))
        .collect();
    let mut sum = vec![0f32; 3 * w * h];
    let mut weight = vec![0f32; w * h];
    for ty in (0..h).step_by(step) {
        for tx in (0..w).step_by(step) {
            let (x0, y0) = (tx as i64 - overlap as i64, ty as i64 - overlap as i64);
            let mut input = vec![0f32; 3 * tile * tile];
            for y in 0..tile {
                let sy = fold(y0 + y as i64, h);
                for x in 0..tile {
                    let p = img.get(fold(x0 + x as i64, w), sy);
                    for c in 0..3 {
                        input[c * tile * tile + y * tile + x] = p[c] as f32 / 255.0;
                    }
                }
            }
            let out = run(&input)?;
            if out.len() != input.len() {
                return Err("model: the tile came back at another size".into());
            }
            for y in 0..tile {
                let iy = y0 + y as i64;
                if iy < 0 || iy >= h as i64 {
                    continue;
                }
                for x in 0..tile {
                    let ix = x0 + x as i64;
                    if ix < 0 || ix >= w as i64 {
                        continue;
                    }
                    let k = ramp[x] * ramp[y];
                    let i = iy as usize * w + ix as usize;
                    weight[i] += k;
                    for c in 0..3 {
                        sum[c * w * h + i] += out[c * tile * tile + y * tile + x] * k;
                    }
                }
            }
        }
    }
    let mut result = Image::new(w, h, [0, 0, 0]);
    for i in 0..w * h {
        for c in 0..3 {
            result.px[i][c] = (sum[c * w * h + i] / weight[i])
                .clamp(0.0, 1.0)
                .mul_add(255.0, 0.5) as u8;
        }
    }
    Ok(result)
}

/// The results of the last few model runs, by what they were run on: a
/// slider's preview and the Apply after it do not run a model again for
/// the same pixels (OM-15).
pub fn kept<T: Clone + Send + 'static>(
    slot: &'static str,
    key: u64,
    make: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    type Slots = Mutex<HashMap<&'static str, Vec<(u64, Box<dyn std::any::Any + Send>)>>>;
    static KEPT: OnceLock<Slots> = OnceLock::new();
    let kept = KEPT.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(k) = kept.lock()
        && let Some(v) = k
            .get(slot)
            .and_then(|v| v.iter().find(|(x, _)| *x == key))
            .and_then(|(_, b)| b.downcast_ref::<T>())
    {
        return Ok(v.clone());
    }
    let made = make()?;
    if let Ok(mut k) = kept.lock() {
        let v = k.entry(slot).or_default();
        v.push((key, Box::new(made.clone())));
        // A result can be tens of megabytes: two are kept.
        if v.len() > 2 {
            v.remove(0);
        }
    }
    Ok(made)
}

/// A key for [`kept`]: the picture's size and pixels, and `extra`.
pub fn pixels_key(img: &Image, extra: &[u64]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_usize(img.w);
    h.write_usize(img.h);
    h.write(img.px.as_flattened());
    for e in extra {
        h.write_u64(*e);
    }
    h.finish()
}

/// AE-8: `img` with its noise removed by NAFNet, at full strength.
pub fn denoise(img: &Image) -> Result<Image, String> {
    kept("denoise", pixels_key(img, &[]), || denoise_run(img))
}

/// The side of the tiles Denoise feeds its model.
pub const DENOISE_TILE: usize = 256;
/// The side of the tiles the 2 times enlargement feeds its model.
pub const UPSCALE_2X_TILE: usize = 192;

fn denoise_run(img: &Image) -> Result<Image, String> {
    const T: usize = DENOISE_TILE;
    with_session(&DENOISE, "nafnet-sidd-width32.onnx", |s| {
        tiled(img, T, 32, |input| {
            let t = Tensor::from_array(([1usize, 3, T, T], input.to_vec())).map_err(err)?;
            let out = s.run(ort::inputs!["inp" => t]).map_err(err)?;
            let (_, data) = out[0].try_extract_tensor::<f32>().map_err(err)?;
            Ok(data.to_vec())
        })
    })
}

/// UX-105: keeps each pixel of the AI enlargement within the range
/// of a plain enlargement of the same picture around it (`radius` pixels,
/// plus `slack` of that range): the model's bright halos along dark edges
/// and its over-dark strokes go, its sharpness within the range stays.
pub fn limit_to_reference(ai: &Image, reference: &Image, radius: usize, slack: f32) -> Image {
    let (w, h) = (ai.w, ai.h);
    let mut lo = reference.clone();
    let mut hi = reference.clone();
    // Separable min/max filters.
    let pass = |src: &Image, lo_pass: bool, horizontal: bool| -> Image {
        let mut out = src.clone();
        for y in 0..h {
            for x in 0..w {
                let (a, b) = if horizontal {
                    (x.saturating_sub(radius), (x + radius).min(w - 1))
                } else {
                    (y.saturating_sub(radius), (y + radius).min(h - 1))
                };
                let mut v = src.get(x, y);
                for k in a..=b {
                    let q = if horizontal {
                        src.get(k, y)
                    } else {
                        src.get(x, k)
                    };
                    for c in 0..3 {
                        v[c] = if lo_pass {
                            v[c].min(q[c])
                        } else {
                            v[c].max(q[c])
                        };
                    }
                }
                out.set(x, y, v);
            }
        }
        out
    };
    lo = pass(&pass(&lo, true, true), true, false);
    hi = pass(&pass(&hi, false, true), false, false);
    let mut out = ai.clone();
    for i in 0..w * h {
        for c in 0..3 {
            let (l, u) = (lo.px[i][c] as f32, hi.px[i][c] as f32);
            // A little room in flat areas, so fine texture is not flattened.
            let m = (u - l) * slack + 6.0;
            out.px[i][c] = (ai.px[i][c] as f32).clamp(l - m, u + m).round() as u8;
        }
    }
    out
}

/// Fills `hole` (255 = remove) with what plausibly was behind it.
/// How near each pixel is, 0 (farthest) ..1 (nearest), at the picture's
/// size. The model sees it with the longer side at 518 pixels.
pub fn depth(img: &Image) -> Result<Vec<f32>, String> {
    // The last picture's depth, kept: Lens blur's preview asks for it again
    // at every change of a slider or of the focus, on the same picture.
    static LAST: Mutex<Option<(u64, Vec<f32>)>> = Mutex::new(None);
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (img.w, img.h).hash(&mut h);
        img.px.hash(&mut h);
        h.finish()
    };
    if let Some((k, d)) = LAST.lock().ok().as_deref().and_then(Option::as_ref)
        && *k == key
    {
        return Ok(d.clone());
    }
    let d = depth_now(img)?;
    if let Ok(mut last) = LAST.lock() {
        *last = Some((key, d.clone()));
    }
    Ok(d)
}

fn depth_now(img: &Image) -> Result<Vec<f32>, String> {
    const LONG: f32 = 518.0;
    let (w, h) = (img.w, img.h);
    let k = LONG / w.max(h) as f32;
    let snap = |v: usize| (((v as f32 * k) / 14.0).round() as usize).max(1) * 14;
    let (mw, mh) = (snap(w), snap(h));
    let small = crate::ops::transform::resize(img, mw, mh);
    let (mean, std) = ([0.485f32, 0.456, 0.406], [0.229f32, 0.224, 0.225]);
    let mut input = vec![0f32; 3 * mw * mh];
    for (i, p) in small.px.iter().enumerate() {
        for c in 0..3 {
            input[c * mw * mh + i] = (p[c] as f32 / 255.0 - mean[c]) / std[c];
        }
    }
    let raw = with_session(&DEPTH, "depth-anything-v2-small.onnx", |s| {
        let out = s
            .run(ort::inputs![
                "pixel_values" => Tensor::from_array(([1usize, 3, mh, mw], input)).map_err(err)?,
            ])
            .map_err(err)?;
        let (_, data) = out["predicted_depth"]
            .try_extract_tensor::<f32>()
            .map_err(err)?;
        Ok(data.to_vec())
    })?;
    if raw.len() != mw * mh {
        return Err("model: unexpected result size".into());
    }
    let (lo, hi) = raw
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    let span = (hi - lo).max(1e-6);
    let norm: Vec<f32> = raw.iter().map(|v| (v - lo) / span).collect();
    Ok(resize_plane(&norm, mw, mh, w, h))
}

/// Fills `hole` with LaMa when it is here, else MI-GAN.
pub fn inpaint_best(img: &Image, hole: &Mask) -> Result<Image, String> {
    if ready(&LAMA) || !ready(&INPAINT) {
        inpaint_lama(img, hole)
    } else {
        inpaint(img, hole)
    }
}

/// Fills `hole` (255 = fill) with LaMa. It sees a square around the hole
/// with as much context again, at 512 x 512; when that square had to be
/// scaled down, the fill gets the texture of the picture around it at full
/// resolution (docs/requirements/inpainting.md). Only the hole changes.
pub fn inpaint_lama(img: &Image, hole: &Mask) -> Result<Image, String> {
    inpaint_lama_around(img, hole, None)
}

/// `inpaint_lama` with the area the model sees placed around `focus`
/// (x0, y0, x1, y1) instead of around the whole hole: a long hole is filled
/// a piece at a time, each seen up close, the rest of the hole still marked
/// as hole so nothing unfilled passes for picture (G-4). Every hole pixel
/// in that area is filled; the caller keeps what it needs.
pub fn inpaint_lama_around(
    img: &Image,
    hole: &Mask,
    focus: Option<(usize, usize, usize, usize)>,
) -> Result<Image, String> {
    const S: usize = 512;
    let (w, h) = (img.w, img.h);
    // Where to look: the focus given, else around the whole hole.
    let (x0, y0, x1, y1) = match focus {
        Some(f) => f,
        None => {
            let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
            for y in 0..h {
                for x in 0..w {
                    if hole.data[y * w + x] > 0 {
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                    }
                }
            }
            (x0, y0, x1, y1)
        }
    };
    if x1 <= x0 {
        return Ok(img.clone());
    }
    // The crop: the hole and context around it, square where it fits.
    let big = (x1 - x0).max(y1 - y0);
    let side = (big * 2).max(big + 64).max(S);
    let (cw, ch) = (side.min(w), side.min(h));
    let fit = |c: usize, len: usize, full: usize| c.saturating_sub(len / 2).min(full - len);
    let (cx, cy) = (fit((x0 + x1) / 2, cw, w), fit((y0 + y1) / 2, ch, h));
    // Scaled to fit 512 x 512, padded by repeating the edges.
    let k = S as f32 / cw.max(ch) as f32;
    let (sw, sh) = (
        ((cw as f32 * k).round() as usize).clamp(1, S),
        ((ch as f32 * k).round() as usize).clamp(1, S),
    );
    let crop = |f: &dyn Fn(usize) -> f32| -> Vec<f32> {
        let mut v = Vec::with_capacity(cw * ch);
        for y in cy..cy + ch {
            for x in cx..cx + cw {
                v.push(f(y * w + x));
            }
        }
        resize_plane(&v, cw, ch, sw, sh)
    };
    let pad = |p: &[f32]| -> Vec<f32> {
        let mut out = vec![0f32; S * S];
        for y in 0..S {
            for x in 0..S {
                out[y * S + x] = p[y.min(sh - 1) * sw + x.min(sw - 1)];
            }
        }
        out
    };
    let mut input = Vec::with_capacity(3 * S * S);
    for c in 0..3 {
        input.extend(pad(&crop(&|i| img.px[i][c] as f32 / 255.0)));
    }
    // The mask is padded as the picture is: padding that repeats a hole
    // at the crop's edge is hole too, not known picture.
    let m = pad(&crop(&|i| hole.data[i] as f32 / 255.0));
    let mask: Vec<f32> = m
        .iter()
        .map(|&v| if v > 0.02 { 1.0 } else { 0.0 })
        .collect();
    let out = with_session(&LAMA, "lama.onnx", |s| {
        let out = s
            .run(ort::inputs![
                "image" => Tensor::from_array(([1usize, 3, S, S], input)).map_err(err)?,
                "mask" => Tensor::from_array(([1usize, 1, S, S], mask)).map_err(err)?,
            ])
            .map_err(err)?;
        let (_, data) = out["output"].try_extract_tensor::<f32>().map_err(err)?;
        Ok(data.to_vec())
    })?;
    if out.len() != 3 * S * S {
        return Err("model: unexpected result size".into());
    }
    // Back to the crop's size, and into the hole.
    let mut res = img.clone();
    let planes: Vec<Vec<f32>> = (0..3)
        .map(|c| {
            let mut p = Vec::with_capacity(sw * sh);
            for y in 0..sh {
                p.extend_from_slice(&out[c * S * S + y * S..c * S * S + y * S + sw]);
            }
            resize_plane(&p, sw, sh, cw, ch)
        })
        .collect();
    for y in 0..ch {
        for x in 0..cw {
            let i = (cy + y) * w + cx + x;
            let a = hole.data[i] as f32 / 255.0;
            if a <= 0.0 {
                continue;
            }
            let p = &mut res.px[i];
            for c in 0..3 {
                let f = planes[c][y * cw + x].clamp(0.0, 255.0);
                p[c] = (f * a + p[c] as f32 * (1.0 - a)).round() as u8;
            }
        }
    }
    // I-2: a fill made at lower resolution gets the texture around it,
    // found in the area the model saw (the rest of the picture is not
    // searched: a long hole filled a piece at a time searched it all each
    // time, G-7).
    if k < 0.75 {
        let sub = |m: &Image| {
            let mut o = Image::new(cw, ch, [0; 3]);
            for y in 0..ch {
                let from = (cy + y) * w + cx;
                o.px[y * cw..(y + 1) * cw].copy_from_slice(&m.px[from..from + cw]);
            }
            o
        };
        let mut sub_hole = Mask {
            w: cw,
            h: ch,
            data: vec![0; cw * ch],
        };
        for y in 0..ch {
            let from = (cy + y) * w + cx;
            sub_hole.data[y * cw..(y + 1) * cw].copy_from_slice(&hole.data[from..from + cw]);
        }
        let done =
            crate::ops::develop::detail::add_detail(&sub(img), &sub(&res), &sub_hole, 0.5 / k, 1);
        for y in 0..ch {
            let to = (cy + y) * w + cx;
            res.px[to..to + cw].copy_from_slice(&done.px[y * cw..(y + 1) * cw]);
        }
    }
    Ok(res)
}

/// Fills `hole` with MI-GAN (fast, small).
pub fn inpaint(img: &Image, hole: &Mask) -> Result<Image, String> {
    let (w, h) = (img.w, img.h);
    let mut chw = vec![0u8; 3 * w * h];
    for (i, p) in img.px.iter().enumerate() {
        for c in 0..3 {
            chw[c * w * h + i] = p[c];
        }
    }
    // MI-GAN's mask: 255 where the picture is kept, 0 where it is filled.
    let keep: Vec<u8> = hole
        .data
        .iter()
        .map(|&v| if v >= 128 { 0 } else { 255 })
        .collect();
    let out = with_session(&INPAINT, "migan.onnx", |s| {
        let out = s
            .run(ort::inputs![
                "image" => Tensor::from_array(([1usize, 3, h, w], chw)).map_err(err)?,
                "mask" => Tensor::from_array(([1usize, 1, h, w], keep)).map_err(err)?,
            ])
            .map_err(err)?;
        let (_, data) = out["result"].try_extract_tensor::<u8>().map_err(err)?;
        Ok(data.to_vec())
    })?;
    if out.len() != 3 * w * h {
        return Err("model: unexpected result size".into());
    }
    let mut res = img.clone();
    for (i, p) in res.px.iter_mut().enumerate() {
        // Soft edges of the hole blend the fill with the picture.
        let a = hole.data[i] as u32;
        if a == 0 {
            continue;
        }
        for c in 0..3 {
            let f = out[c * w * h + i] as u32;
            p[c] = ((f * a + p[c] as u32 * (255 - a) + 127) / 255) as u8;
        }
    }
    Ok(res)
}

#[cfg(test)]
mod limit_tests {
    use super::*;

    /// UX-105: a bright halo and an over-dark stroke in the model's
    /// result are brought back to the plain enlargement's range; a value
    /// inside it is left alone.
    #[test]
    fn halos_and_over_dark_strokes_are_limited() {
        // Reference: a soft dark line (value 90) on sky (200), 4 px wide.
        let mut reference = Image::new(40, 12, [200, 200, 200]);
        for y in 0..12 {
            for x in 18..22 {
                reference.set(x, y, [90, 90, 90]);
            }
        }
        let mut ai = reference.clone();
        for y in 0..12 {
            ai.set(14, y, [250, 250, 250]); // a halo, brighter than the sky
            ai.set(20, y, [0, 0, 0]); // darker than the line
            ai.set(5, y, [195, 195, 195]); // inside the range already
        }
        let out = limit_to_reference(&ai, &reference, 4, 0.2);
        assert!(
            out.get(14, 6)[0] <= 200 + 22 + 6,
            "halo: {:?}",
            out.get(14, 6)
        );
        assert!(
            out.get(20, 6)[0] >= 90 - 22 - 6,
            "stroke: {:?}",
            out.get(20, 6)
        );
        assert_eq!(out.get(5, 6), [195, 195, 195]);
    }
}

#[cfg(test)]
mod tiled_tests {
    use super::*;

    fn noise(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        let mut s = 12345u32;
        for p in img.px.iter_mut() {
            for c in p.iter_mut() {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                *c = (s >> 24) as u8;
            }
        }
        img
    }

    /// AE-10: tiles given back as they came reassemble the picture exactly,
    /// smaller than a tile, a tile, and not a multiple of the step.
    #[test]
    fn tiles_reassemble_the_picture() {
        for (w, h) in [(1, 1), (7, 5), (64, 64), (256, 256), (300, 200), (500, 70)] {
            let img = noise(w, h);
            let mut calls = 0;
            let out = tiled(&img, 64, 8, |t| {
                calls += 1;
                Ok(t.to_vec())
            })
            .unwrap();
            assert_eq!((out.w, out.h), (w, h));
            assert_eq!(out.px, img.px, "{w}x{h}");
            let step = 64 - 16;
            assert_eq!(calls, w.div_ceil(step) * h.div_ceil(step), "{w}x{h}");
        }
    }

    /// AE-10: a tile's change is blended across the overlap, with no jump
    /// at the seam: a model that adds 0.2 to every tile is a flat +0.2 in
    /// the result, wherever the tiles meet.
    #[test]
    fn overlaps_are_blended_without_a_seam() {
        let img = Image::new(200, 90, [100, 100, 100]);
        let out = tiled(&img, 64, 8, |t| Ok(t.iter().map(|v| v + 0.2).collect())).unwrap();
        let want = (100.0f32 / 255.0 + 0.2) * 255.0 + 0.5;
        for p in &out.px {
            assert!((p[0] as f32 - want).abs() <= 1.0, "{p:?} vs {want}");
        }
    }

    /// A tile that comes back at another size, or fails, is an error, not
    /// a garbled picture.
    #[test]
    fn a_bad_tile_is_an_error() {
        let img = noise(20, 20);
        assert!(tiled(&img, 64, 8, |t| Ok(t[1..].to_vec())).is_err());
        assert_eq!(
            tiled(&img, 64, 8, |_| Err("boom".into())).unwrap_err(),
            "boom"
        );
    }
}

#[cfg(test)]
mod model_error_tests {
    /// AS-98: running out of memory is said plainly.
    #[test]
    fn running_out_of_memory_is_said_plainly() {
        let leak = "Non-zero status code returned while running Add node. Name:'/x/Add' Status Message: bfc_arena.cc:359 AllocateRawInternal Failed to allocate memory for requested buffer of size 1073741824";
        let said = super::model_error(leak);
        assert!(said.starts_with("the computer ran out of memory"), "{said}");
        assert!(!said.contains("bfc_arena"));
        assert_eq!(super::model_error("bad input"), "model: bad input");
    }
}

/// ML-3: every model the app downloads is on the licenses page.
#[cfg(test)]
mod license_page_tests {
    #[test]
    fn every_downloaded_model_has_an_entry_on_the_licenses_page() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../assets/licenses/models.json")).unwrap();
        let rows = table.as_array().unwrap();
        let has = |id: &str| rows.iter().any(|r| r["id"] == id);
        for m in super::ALL {
            assert!(has(m.id), "{} is not in assets/licenses/models.json", m.id);
            let row = rows.iter().find(|r| r["id"] == m.id).unwrap();
            assert_eq!(row["name"], m.title, "{}", m.id);
        }
        // The assistant's language models are downloaded too (AS-103,
        // AS-135).
        assert!(
            has("pixtorium-assistant") && has("qwen3vl") && has("gemma"),
            "the assistant's models"
        );
        let local = &crate::assistant::local::EARLIER;
        let builtin = crate::assistant::local::BUILTIN.iter().map(|b| b.name);
        for name in builtin.chain(local.iter().map(|e| e.name)) {
            assert!(
                rows.iter().any(|r| r["name"].as_str() == Some(name)),
                "{name}"
            );
        }
    }
}

#[cfg(test)]
mod kept_tests {
    use super::*;

    /// OM-15: the same pixels do not run a model twice; other pixels do.
    #[test]
    fn a_model_is_not_run_twice_for_the_same_pixels() {
        let mut a = Image::new(8, 8, [10, 20, 30]);
        let runs = std::cell::Cell::new(0);
        let go = |img: &Image| {
            kept("test-slot", pixels_key(img, &[]), || {
                runs.set(runs.get() + 1);
                Ok(img.px[0][0] as u32 * 2)
            })
        };
        assert_eq!(go(&a), Ok(20));
        assert_eq!(go(&a), Ok(20));
        assert_eq!(runs.get(), 1, "the second time it was kept");
        a.set(3, 3, [200, 0, 0]);
        assert_eq!(go(&a), Ok(20));
        assert_eq!(runs.get(), 2, "other pixels ran it again");
        // A failure is not kept.
        let bad: Result<u32, String> = kept("test-slot", 1, || Err("no".into()));
        assert!(bad.is_err());
        assert_eq!(kept("test-slot", 1, || Ok(5u32)), Ok(5));
    }
}

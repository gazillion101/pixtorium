//! Catalog entries for the modern photo adjustments (`ops::develop`).

use super::catalog::{Args, Kind, Operation, Param, Reach};
use crate::core::{Image, Rect};
use crate::ops::develop::{auto, channels, chroma, face, film, grade, luts, retouch, tone};

const fn op(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    params: &'static [Param],
) -> Operation {
    Operation {
        name,
        title,
        group: "adjust",
        description,
        reach: Reach::Pixels,
        params,
    }
}

const fn int(name: &'static str, min: i64, max: i64, default: i64, help: &'static str) -> Param {
    Param {
        name,
        kind: Kind::Int { min, max, default },
        help,
    }
}

const fn float(name: &'static str, min: f64, max: f64, default: f64, help: &'static str) -> Param {
    Param {
        name,
        kind: Kind::Float { min, max, default },
        help,
    }
}

const fn choice(
    name: &'static str,
    options: &'static [&'static str],
    default: &'static str,
    help: &'static str,
) -> Param {
    Param {
        name,
        kind: Kind::Choice { options, default },
        help,
    }
}

/// The tables Color lookup comes with (UX-331), and "none".
const LOOKUP_PRESETS: &[&str] = &[
    "none",
    "teal_and_orange",
    "warm_film",
    "cool_film",
    "faded",
    "bleach_bypass",
    "cross_process",
    "moody_blue",
    "golden_hour",
    "black_and_white",
    "high_contrast_black_and_white",
    "sepia",
    "vivid",
];

fn luts_by_name(name: &str) -> Option<Vec<[f32; 3]>> {
    crate::ops::develop::luts::table(name)
}

const fn color(name: &'static str, default: [u8; 3], help: &'static str) -> Param {
    Param {
        name,
        kind: Kind::Color { default },
        help,
    }
}

const fn boolean(name: &'static str, default: bool, help: &'static str) -> Param {
    Param {
        name,
        kind: Kind::Bool { default },
        help,
    }
}

const CHANNELS: &[&str] = &["rgb", "red", "green", "blue", "luminosity"];
const BW_PRESETS: &[&str] = &[
    "default",
    "red filter",
    "yellow filter",
    "green filter",
    "blue filter",
    "high contrast",
    "infrared",
    "custom",
];

pub const OPERATIONS: &[Operation] = &[
    op(
        "levels",
        "Levels",
        "Sets the black point, white point and midtone brightness (gamma), then the output range: values at or below in_black become out_black, at or above in_white become out_white. luminosity changes lightness only.",
        &[
            choice("channel", CHANNELS, "rgb", "Which channel"),
            int("in_black", 0, 253, 0, "Input black point, 0..255"),
            int("in_white", 2, 255, 255, "Input white point, 0..255"),
            float(
                "gamma",
                0.1,
                9.99,
                1.0,
                "Midtones: above 1 brightens, below darkens",
            ),
            int("out_black", 0, 255, 0, "Output black, 0..255"),
            int("out_white", 0, 255, 255, "Output white, 0..255"),
        ],
    ),
    op(
        "light",
        "Light",
        "Exposure, contrast and tone, as in a photo editor's Basic panel: exposure in stops (linear light); highlights and shadows recover or lift bright and dark areas locally without halos; whites and blacks move the end points. All 0 changes nothing.",
        &[
            float("exposure", -4.0, 4.0, 0.0, "Stops: +1 doubles the light"),
            int("contrast", -100, 100, 0, "Contrast"),
            int(
                "highlights",
                -100,
                100,
                0,
                "Bright areas: − recovers detail, + brightens",
            ),
            int("shadows", -100, 100, 0, "Dark areas: + lifts, − deepens"),
            int("whites", -100, 100, 0, "White point: + brighter whites"),
            int("blacks", -100, 100, 0, "Black point: − deeper blacks"),
        ],
    ),
    op(
        "clarity",
        "Clarity",
        "Adds (or with negative values softens) mid-scale contrast, which brings out texture and structure without halos.",
        &[int("amount", -100, 100, 30, "Clarity")],
    ),
    op(
        "dehaze",
        "Dehaze",
        "Takes haze, fog and mist out of the picture: far-away areas get their contrast and color back. Skies and white objects are only mildly changed, and edges get no halos. 0 changes nothing.",
        &[int(
            "amount",
            0,
            100,
            40,
            "How much of the haze is taken away, in percent",
        )],
    ),
    op(
        "tone_map",
        "Tone map",
        "Brings light beyond white (a 32-bit picture, or a merge of exposures) into the range a screen shows: the large-scale differences of brightness are squeezed and the fine detail kept, so shadows and highlights both show. The brightest parts end just under white. Also a gentle local tone compression on an ordinary picture.",
        &[
            int(
                "compress",
                0,
                100,
                70,
                "How much the large differences of brightness are squeezed, %",
            ),
            int(
                "detail",
                0,
                200,
                110,
                "How much of the fine detail is kept, %",
            ),
            int(
                "saturation",
                0,
                200,
                100,
                "How much of the color is kept, %",
            ),
            int(
                "exposure",
                -300,
                300,
                0,
                "Exposure after mapping, hundredths of a stop",
            ),
        ],
    ),
    Operation {
        name: "merge_to_hdr",
        title: "Merge to HDR",
        group: "combine",
        description: "Merges a bracket of shots of one scene (this one and one or two others of the same size) into one picture that holds the scene's light, brighter than white where the scene is: the layer becomes 32-bit (Image › Mode). Shadows come from the brighter shots and highlights from the darker. The stops between the shots are found from the pictures unless given. Tone map brings the result back into range.",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "second",
                kind: Kind::Image,
                help: "Another exposure of the scene",
            },
            Param {
                name: "third",
                kind: Kind::Image,
                help: "Optional: a third exposure",
            },
            Param {
                name: "stops_second",
                kind: Kind::Int {
                    min: -2400,
                    max: 2400,
                    default: 0,
                },
                help: "How much brighter the second shot is than this one, hundredths of a stop (0: find it from the pictures)",
            },
            Param {
                name: "stops_third",
                kind: Kind::Int {
                    min: -2400,
                    max: 2400,
                    default: 0,
                },
                help: "The same for the third shot (0: find it from the pictures)",
            },
        ],
    },
    op(
        "white_balance",
        "White balance",
        "Removes a color cast. auto estimates the light from the picture; neutral makes the given color (pick a gray in the picture) neutral; manual sets temperature (+ warmer, − cooler) and tint (+ magenta, − green).",
        &[
            choice(
                "method",
                &["auto", "neutral", "manual"],
                "auto",
                "How the white is found",
            ),
            color(
                "neutral",
                [128, 128, 128],
                "neutral: a color that should be gray",
            ),
            int(
                "temperature",
                -100,
                100,
                0,
                "manual: warmer (+) or cooler (−)",
            ),
            int("tint", -100, 100, 0, "manual: magenta (+) or green (−)"),
            int(
                "strength",
                0,
                100,
                100,
                "How much of the correction to apply, %",
            ),
        ],
    ),
    op(
        "vibrance",
        "Vibrance / saturation",
        "Vibrance saturates dull colors most and spares skin tones; saturation changes all colors alike (−100 is black and white). Works on perceptual chroma, so hues and lightness stay.",
        &[
            int("vibrance", -100, 100, 25, "Vibrance"),
            int("saturation", -100, 100, 0, "Saturation"),
        ],
    ),
    Operation {
        name: "reduce_color_noise",
        title: "Reduce color noise",
        group: "filters",
        description: "Smooths the colored blotches of a high-ISO photo and leaves its lightness, and so its detail, alone. Amount: how much of the smoothed color replaces the original; Radius: how far the color is averaged, in pixels; Edge protection: how strictly only neighbors of a similar lightness and color count, so edges keep their color.",
        reach: Reach::Pixels,
        params: &[
            int("amount", 0, 100, 70, "Amount, %"),
            int("radius", 1, 30, 8, "Radius, pixels"),
            int("protect", 0, 100, 50, "Edge protection, %"),
        ],
    },
    Operation {
        name: "denoise",
        title: "Denoise (AI)",
        group: "filters",
        description: "Removes the noise of a high-ISO or night photo with an on-device model, keeping edges. Strength: how much of the cleaned picture replaces the original; 0 leaves it alone. Slow on a large picture (a few seconds per megapixel); a selection is processed alone. It can invent detail, so look at the result at full size.",
        reach: Reach::Pixels,
        params: &[int("strength", 0, 100, 75, "Strength, %")],
    },
    // OM-17: the blocks and ringing of a compressed JPEG (on-device-models.md).
    Operation {
        name: "jpeg_ai",
        title: "Remove JPEG artifacts (AI)",
        group: "filters",
        description: "Removes the blocks, mosquito ringing and banding of a compressed JPEG with an on-device model that reads how damaged the picture is from its pixels. Strength: how much of the cleaned picture replaces the original; 0 leaves it alone. Slow on a large picture (several seconds per megapixel); a selection is processed alone. It can smooth fine texture, so look at the result at full size.",
        reach: Reach::Pixels,
        params: &[int("strength", 0, 100, 100, "Strength, %")],
    },
    // OM-4: color for a black-and-white photo (on-device-models.md).
    Operation {
        name: "colorize_ai",
        title: "Colorize (AI)",
        group: "filters",
        description: "Puts natural color into a black-and-white photo with an on-device model that knows what skin, sky, grass and the like look like; the photo's lightness, and so its detail, stays its own. Strength: how much of the model's color replaces the photo's own (on a color photo, less keeps more of its colors); Vividness: how saturated the model's colors are. A selection is colored alone.",
        reach: Reach::Pixels,
        params: &[
            int("strength", 0, 100, 100, "Strength, %"),
            int("vividness", 0, 200, 100, "Vividness, %"),
        ],
    },
    // OM-13: a pen drawing of the picture (on-device-models.md).
    Operation {
        name: "line_drawing",
        title: "Line drawing (AI)",
        group: "artistic",
        description: "Draws the picture as a pen drawing with an on-device model. style: fine (thin, many lines) or bold (few, heavy contours); ink and paper: the colors of the lines and of the paper; strength: how much of the drawing replaces the picture (100 is the drawing alone). A selection is drawn alone.",
        reach: Reach::Pixels,
        params: &[
            choice("style", &["fine", "bold"], "fine", "The kind of lines"),
            color("ink", [0, 0, 0], "The color of the lines"),
            color("paper", [255, 255, 255], "The color of the paper"),
            int("strength", 0, 100, 100, "Strength, %"),
        ],
    },
    // OM-21: an outline of the picture's edges (on-device-models.md).
    Operation {
        name: "outline_ai",
        title: "Outline (AI)",
        group: "artistic",
        description: "Draws the outlines of the picture's edges, found by an on-device edge detector: the borders of things rather than every change of texture. detail: how faint an edge is still drawn (more draws more, less keeps only the sure ones); thickness: how thick the lines are (0 is as the model draws them); ink and paper: the colors of the lines and of the paper; strength: how much of the drawing replaces the picture (100 is the drawing alone). A selection is drawn alone.",
        reach: Reach::Pixels,
        params: &[
            int("detail", 0, 100, 40, "Detail, %"),
            int("thickness", 0, 100, 0, "Line thickness, %"),
            color("ink", [0, 0, 0], "The color of the lines"),
            color("paper", [255, 255, 255], "The color of the paper"),
            int("strength", 0, 100, 100, "Strength, %"),
        ],
    },
    // OM-22: a cartoon portrait of the picture (on-device-models.md).
    Operation {
        name: "cartoon_portrait",
        title: "Cartoon portrait (AI)",
        group: "artistic",
        description: "Draws the picture as a cartoon with an on-device model: each face it finds is drawn with care and the rest of the picture in the same style. style: anime, 3d, hand drawn or sketch; strength: how much of the drawing replaces the picture (100 is the drawing alone). A picture with no face is drawn as a whole, which suits people and portraits best. The picture is read at 720 pixels on its shorter side, so a large one is drawn at that size and enlarged. A selection is drawn alone.",
        reach: Reach::Pixels,
        params: &[
            choice(
                "style",
                &["anime", "3d", "hand_drawn", "sketch"],
                "anime",
                "The kind of cartoon",
            ),
            int("strength", 0, 100, 100, "Strength, %"),
        ],
    },
    // OM-23: a painting's style from a small network of our own
    // (on-device-models.md).
    Operation {
        name: "styles_ai",
        title: "Styles (AI)",
        group: "artistic",
        description: "Paints the picture in the style of a public-domain painting with an on-device network of our own, one per style. style: whose look to paint in; strength: how much of the painting replaces the picture (100 is the painting alone). The picture is painted at up to 768 pixels on its longest side and the painting enlarged. A selection is painted alone.",
        reach: Reach::Pixels,
        params: &[
            choice(
                "style",
                &[
                    "van_gogh",
                    "munch",
                    "kandinsky",
                    "gauguin",
                    "cezanne",
                    "turner",
                    "lautrec",
                    "hokusai",
                    "ink_landscape",
                ],
                "van_gogh",
                "Whose painting to paint in",
            ),
            int("strength", 0, 100, 100, "Strength, %"),
        ],
    },
    // BE-4, BE-6: portrait retouches that find the face (beauty.md).
    Operation {
        name: "beauty",
        title: "Beauty",
        group: "filters",
        description: "Retouches each face in a portrait, found by an on-device model: smooths the skin (blemishes out, its texture kept), evens its tone, brightens the eyes and whitens the teeth, each only in its part of the face. Strength scales all four; 0 changes nothing. Faces narrower than 40 pixels are left alone.",
        reach: Reach::Pixels,
        params: &[
            int("strength", 0, 100, 70, "Strength, %"),
            int(
                "smooth_skin",
                0,
                100,
                50,
                "How much the skin is smoothed and its blemishes taken out, %",
            ),
            int(
                "even_tone",
                0,
                100,
                30,
                "How much blotches of redness and shadow are evened out, %",
            ),
            int(
                "brighten_eyes",
                0,
                100,
                30,
                "How much the whites of the eyes are brightened, %",
            ),
            int(
                "whiten_teeth",
                0,
                100,
                30,
                "How much the teeth are whitened, %",
            ),
        ],
    },
    Operation {
        name: "reshape_face",
        title: "Reshape face",
        group: "filters",
        description: "Moves each face's features a little, found by an on-device model: a narrower or wider face, a longer or shorter chin, larger or smaller eyes, a narrower or wider nose and mouth. The picture is warped smoothly around each feature; the background stays. All at 0 changes nothing.",
        reach: Reach::Pixels,
        params: &[
            int(
                "face_width",
                -50,
                50,
                0,
                "Narrower (less than 0) or wider face",
            ),
            int("chin", -50, 50, 0, "Shorter (less than 0) or longer chin"),
            int(
                "eye_size",
                -50,
                50,
                0,
                "Smaller (less than 0) or larger eyes",
            ),
            int(
                "nose_width",
                -50,
                50,
                0,
                "Narrower (less than 0) or wider nose",
            ),
            int(
                "mouth_width",
                -50,
                50,
                0,
                "Narrower (less than 0) or wider mouth",
            ),
        ],
    },
    op(
        "color_mixer",
        "Color mixer",
        "Hue, saturation and luminance for one color range at a time (reds, oranges, yellows, greens, aquas, blues, purples, magentas), as in a photo editor's HSL panel: deepen a blue sky without touching the greens, turn foliage toward yellow, calm a red jacket. Each slider goes from −100 to 100; hue turns the range up to 30° either way. Grays stay as they are.",
        &[
            int("reds_hue", -100, 100, 0, "Reds: hue"),
            int("reds_saturation", -100, 100, 0, "Reds: saturation"),
            int("reds_luminance", -100, 100, 0, "Reds: luminance"),
            int("oranges_hue", -100, 100, 0, "Oranges: hue"),
            int("oranges_saturation", -100, 100, 0, "Oranges: saturation"),
            int("oranges_luminance", -100, 100, 0, "Oranges: luminance"),
            int("yellows_hue", -100, 100, 0, "Yellows: hue"),
            int("yellows_saturation", -100, 100, 0, "Yellows: saturation"),
            int("yellows_luminance", -100, 100, 0, "Yellows: luminance"),
            int("greens_hue", -100, 100, 0, "Greens: hue"),
            int("greens_saturation", -100, 100, 0, "Greens: saturation"),
            int("greens_luminance", -100, 100, 0, "Greens: luminance"),
            int("aquas_hue", -100, 100, 0, "Aquas: hue"),
            int("aquas_saturation", -100, 100, 0, "Aquas: saturation"),
            int("aquas_luminance", -100, 100, 0, "Aquas: luminance"),
            int("blues_hue", -100, 100, 0, "Blues: hue"),
            int("blues_saturation", -100, 100, 0, "Blues: saturation"),
            int("blues_luminance", -100, 100, 0, "Blues: luminance"),
            int("purples_hue", -100, 100, 0, "Purples: hue"),
            int("purples_saturation", -100, 100, 0, "Purples: saturation"),
            int("purples_luminance", -100, 100, 0, "Purples: luminance"),
            int("magentas_hue", -100, 100, 0, "Magentas: hue"),
            int("magentas_saturation", -100, 100, 0, "Magentas: saturation"),
            int("magentas_luminance", -100, 100, 0, "Magentas: luminance"),
        ],
    ),
    op(
        "black_and_white",
        "Black & white",
        "Converts to black and white with a filter per color, as in Photoshop: each slider sets how bright that color turns out (%). Presets imitate colored lens filters; choose custom to use the sliders. Optional toning tints the midtones.",
        &[
            choice(
                "preset",
                BW_PRESETS,
                "default",
                "Filter preset (custom: the sliders)",
            ),
            int("reds", -200, 300, 40, "custom: reds, %"),
            int("yellows", -200, 300, 60, "custom: yellows, %"),
            int("greens", -200, 300, 40, "custom: greens, %"),
            int("cyans", -200, 300, 60, "custom: cyans, %"),
            int("blues", -200, 300, 20, "custom: blues, %"),
            int("magentas", -200, 300, 80, "custom: magentas, %"),
            boolean("tint", false, "Tone the result"),
            color("tint_color", [226, 190, 140], "Toning color"),
            int("tint_amount", 0, 100, 50, "Toning strength, %"),
        ],
    ),
    op(
        "invert",
        "Invert",
        "Turns the picture into its negative: each color becomes its opposite (black ↔ white).",
        &[],
    ),
    Operation {
        name: "heal",
        title: "Heal spots",
        group: "enhance",
        description: "Removes blemishes, dust and small distractions: each spot [x, y, radius] is filled from the best-matching texture nearby, blended seamlessly into its surroundings.",
        reach: Reach::Pixels,
        params: &[Param {
            name: "spots",
            kind: Kind::Points {
                arity: 3,
                min: 1,
                max: 200,
            },
            help: "Spots to heal: [[x, y, radius], …] in pixels",
        }],
    },
    Operation {
        name: "match_colors",
        title: "Match colors",
        group: "adjust",
        description: "Gives the picture (or the selection) the color and brightness of another open image: its average and spread of lightness and color (in OKLab). For a pasted element in a layered picture, use layer match_below instead.",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "reference",
                kind: Kind::Image,
                help: "The image whose colors to take",
            },
            int("strength", 0, 100, 80, "How far to go, %"),
            boolean(
                "brightness",
                true,
                "Match brightness and contrast too (else color only)",
            ),
        ],
    },
    Operation {
        name: "remove_object",
        title: "Remove object",
        group: "enhance",
        description: "Removes what is selected (a person, a sign, a wire) and fills in what plausibly was behind it, with an on-device model. Select the object first (select shape object or subject works well); expand grows the selection to catch edges and shadows.",
        reach: Reach::Pixels,
        params: &[
            // UX-91: thin branches have soft edges a selection
            // misses; 6 left ghost twigs, 18 clears them.
            int(
                "expand",
                0,
                50,
                18,
                "Grow the selection by this many pixels",
            ),
            choice(
                "model",
                &["best", "fast"],
                "best",
                "best: LaMa, for large objects and texture; fast: MI-GAN, a smaller download",
            ),
        ],
    },
    // OM-5.
    Operation {
        name: "remove_text",
        title: "Remove text",
        group: "enhance",
        description: "Finds the text in the picture (captions, dates, watermarks, signs) with an on-device model and fills it in with what plausibly was behind it. With a selection, only the text inside it goes; expand grows each line to catch the letters' edges.",
        reach: Reach::Pixels,
        params: &[
            int(
                "expand",
                0,
                50,
                4,
                "Grow the text's area by this many pixels",
            ),
            choice(
                "model",
                &["best", "fast"],
                "best",
                "best: LaMa, for large areas and texture; fast: MI-GAN, a smaller download",
            ),
        ],
    },
    Operation {
        name: "red_eye",
        // UX-237.
        title: "Red eye removal",
        group: "enhance",
        description: "Removes red eye from flash photos: the red of a pupil is replaced by a dark neutral, the catchlight stays. Give spots [x, y, radius] (a click on each red pupil, the radius how far to look for it) or, with none, it looks for round red pupils in the selection (select around the eyes) or, carefully, the whole picture.",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "spots",
                kind: Kind::Points {
                    arity: 3,
                    min: 0,
                    max: 200,
                },
                help: "Red pupils: [[x, y, radius], …] in pixels, a click on each; none: look for them",
            },
            int("darkness", 0, 100, 60, "Pupil darkness"),
        ],
    },
    Operation {
        name: "keystone",
        title: "Perspective (keystone)",
        group: "image",
        description: "Corrects converging lines: vertical > 0 makes lines that lean together toward the top (a building shot from below) parallel, < 0 toward the bottom; horizontal does the same left/right. The frame keeps its size; uncovered edges get the background.",
        reach: Reach::Pixels,
        params: &[
            int("vertical", -100, 100, 0, "Vertical correction"),
            int("horizontal", -100, 100, 0, "Horizontal correction"),
            color("background", [255, 255, 255], "Color of uncovered edges"),
        ],
    },
    Operation {
        name: "lens_distortion",
        title: "Lens distortion",
        group: "image",
        description: "Straightens lines a lens bent: amount > 0 removes barrel distortion (lines bulging outward, from a wide-angle or phone lens), < 0 removes pincushion (lines pinched inward). The middle stays; the change grows toward the edges. scale enlarges (fills the frame) or shrinks (keeps all of the picture); uncovered edges get the background.",
        reach: Reach::Pixels,
        params: &[
            int(
                "amount",
                -100,
                100,
                0,
                "+ removes barrel, − removes pincushion",
            ),
            int("scale", 50, 150, 100, "Size of the result, %"),
            color("background", [255, 255, 255], "Color of uncovered edges"),
        ],
    },
    op(
        "color_grade",
        "Color grading",
        "Split toning, as in a photo editor's Color Grading: tints the shadows with one color and the highlights with another (lightness stays); balance moves the split toward the shadows (−) or highlights (+); fade lifts the blacks for a matte, filmic print.",
        &[
            color("shadows", [31, 122, 128], "Shadows color"),
            int("shadows_amount", 0, 100, 0, "Shadows tint, %"),
            color("highlights", [255, 154, 77], "Highlights color"),
            int("highlights_amount", 0, 100, 0, "Highlights tint, %"),
            int(
                "balance",
                -100,
                100,
                0,
                "Split: − more shadows, + more highlights",
            ),
            int("fade", 0, 100, 0, "Lift the blacks (matte), %"),
        ],
    ),
    op(
        "dodge_burn",
        "Dodge and burn",
        "Lightens (dodge, amount > 0) or darkens (burn, amount < 0) the tones of one range, like Photoshop's Dodge and Burn: pick the brush and this effect to paint it on. Shadows, midtones or highlights are changed most where they are lightest or darkest for that range, and the rest is left alone.",
        &[
            int(
                "amount",
                -100,
                100,
                30,
                "+ dodge (lighter), − burn (darker), %",
            ),
            choice(
                "range",
                &["midtones", "shadows", "highlights"],
                "midtones",
                "Which tones it changes most",
            ),
        ],
    ),
    op(
        "vignette",
        "Vignette",
        "Darkens (amount < 0) or lightens (> 0) the picture toward its corners, drawing the eye to the middle; size sets how much of the middle stays untouched.",
        &[
            int(
                "amount",
                -100,
                100,
                -30,
                "Negative darkens the corners (a usual vignette is -30); positive lightens them",
            ),
            int("size", 0, 100, 50, "Untouched middle, %"),
        ],
    ),
    op(
        "grain",
        "Film grain",
        "Adds film grain: strongest in the midtones, gentle in deep shadows and highlights, with a size that follows the picture. roughness runs from soft clumps to fine speckle; color from monochrome to independent color grain. The same picture, settings and seed always give the same grain.",
        &[
            int("amount", 0, 100, 30, "How strong, %"),
            int("size", 1, 10, 3, "Grain size (relative to the picture)"),
            int("roughness", 0, 100, 50, "Soft clumps … fine speckle, %"),
            int("color", 0, 100, 0, "Monochrome … color grain, %"),
            int("seed", 0, 999, 1, "Which grain"),
        ],
    ),
    op(
        "glow",
        "Glow",
        "The bright parts bleed soft light into their surroundings, like a diffusion filter or a bloom. spread is relative to the picture; threshold sets how bright counts as bright.",
        &[
            int("amount", 0, 100, 40, "How strong, %"),
            int("spread", 1, 100, 25, "How far the light spreads, %"),
            int("threshold", 0, 100, 60, "How bright counts as bright, %"),
        ],
    ),
    op(
        "halation",
        "Halation",
        "Light scattering back through film: the bright parts bleed a tinted halo (red-orange by default), wider than a glow.",
        &[
            int("amount", 0, 100, 40, "How strong, %"),
            int("spread", 1, 100, 40, "How far the halo spreads, %"),
            int("threshold", 0, 100, 70, "How bright counts as bright, %"),
            color("tint", [255, 74, 28], "Halo color"),
        ],
    ),
    op(
        "look",
        "Look",
        "A one-click style made of several adjustments (light, color, grading, black and white), at the given strength: vivid, golden_hour, cool_morning, cinematic (teal and orange), faded_film, matte, punchy, dreamy, autumn, noir, silver (soft black and white), sepia; modern styles: portra, airy, moody, pastel, neon, bleach_bypass, polaroid, summer, fresh, rose_gold, dramatic, dramatic_cool, mono, chrome, blue_hour, sunset; film looks: cinestill, disposable, y2k_flash, dream_glow.",
        &[
            choice("look", super::looks::NAMES, "vivid", "Which look"),
            int("strength", 0, 100, 100, "How strongly, %"),
        ],
    ),
    Operation {
        name: "lens_blur",
        title: "Lens blur",
        group: "enhance",
        description: "Blurs the background (or foreground) by how far it is from the focus, like a wide-aperture lens, using the depth of the scene seen by an on-device model. focus: [[x, y]] in pixels, the point to keep sharp (click on the picture); none focuses on the middle. range: how much depth around the focus stays sharp. bokeh: bright points become bright discs.",
        reach: Reach::Pixels,
        params: &[
            int(
                "amount",
                1,
                80,
                20,
                "Blur of what is farthest from the focus, pixels",
            ),
            Param {
                name: "focus",
                kind: Kind::Points {
                    arity: 2,
                    min: 0,
                    max: 1,
                },
                help: "The point in focus, [[x, y]]; none: the middle",
            },
            int("range", 0, 100, 10, "Depth kept sharp around the focus, %"),
            int("bokeh", 0, 100, 30, "Bright points as bright discs, %"),
        ],
    },
    op(
        "color_balance",
        "Color balance",
        "Shifts the colors of the shadows, midtones and highlights separately, as in Photoshop: each between cyan and red, magenta and green, yellow and blue (−100..100). preserve_luminosity keeps each pixel's lightness.",
        &[
            int(
                "shadows_cyan_red",
                -100,
                100,
                0,
                "Shadows: cyan (−) to red (+)",
            ),
            int(
                "shadows_magenta_green",
                -100,
                100,
                0,
                "Shadows: magenta (−) to green (+)",
            ),
            int(
                "shadows_yellow_blue",
                -100,
                100,
                0,
                "Shadows: yellow (−) to blue (+)",
            ),
            int(
                "midtones_cyan_red",
                -100,
                100,
                0,
                "Midtones: cyan (−) to red (+)",
            ),
            int(
                "midtones_magenta_green",
                -100,
                100,
                0,
                "Midtones: magenta (−) to green (+)",
            ),
            int(
                "midtones_yellow_blue",
                -100,
                100,
                0,
                "Midtones: yellow (−) to blue (+)",
            ),
            int(
                "highlights_cyan_red",
                -100,
                100,
                0,
                "Highlights: cyan (−) to red (+)",
            ),
            int(
                "highlights_magenta_green",
                -100,
                100,
                0,
                "Highlights: magenta (−) to green (+)",
            ),
            int(
                "highlights_yellow_blue",
                -100,
                100,
                0,
                "Highlights: yellow (−) to blue (+)",
            ),
            boolean("preserve_luminosity", true, "Keep each pixel's lightness"),
        ],
    ),
    op(
        "channel_mixer",
        "Channel mixer",
        "Makes each output channel from percentages of the red, green and blue channels plus a constant, as in Photoshop; monochrome makes a gray picture from the red row.",
        &[
            int("red_red", -200, 200, 100, "Red output: % of red"),
            int("red_green", -200, 200, 0, "Red output: % of green"),
            int("red_blue", -200, 200, 0, "Red output: % of blue"),
            int("red_constant", -200, 200, 0, "Red output: constant, %"),
            int("green_red", -200, 200, 0, "Green output: % of red"),
            int("green_green", -200, 200, 100, "Green output: % of green"),
            int("green_blue", -200, 200, 0, "Green output: % of blue"),
            int("green_constant", -200, 200, 0, "Green output: constant, %"),
            int("blue_red", -200, 200, 0, "Blue output: % of red"),
            int("blue_green", -200, 200, 0, "Blue output: % of green"),
            int("blue_blue", -200, 200, 100, "Blue output: % of blue"),
            int("blue_constant", -200, 200, 0, "Blue output: constant, %"),
            boolean("monochrome", false, "Gray, from the red row"),
        ],
    ),
    Operation {
        name: "selective_color",
        title: "Selective color",
        group: "adjust",
        description: "Changes the cyan, magenta, yellow and black in one color range at a time, as in Photoshop: ranges [[range, cyan, magenta, yellow, black], …] with range 0 reds, 1 yellows, 2 greens, 3 cyans, 4 blues, 5 magentas, 6 whites, 7 neutrals, 8 blacks and amounts −100..100. relative scales by the ink already there; absolute adds.",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "ranges",
                kind: Kind::Points {
                    arity: 5,
                    min: 0,
                    max: 9,
                },
                help: "[[range 0..8, cyan, magenta, yellow, black], …]",
            },
            choice(
                "method",
                &["relative", "absolute"],
                "relative",
                "How amounts apply",
            ),
        ],
    },
    Operation {
        name: "gradient_map",
        title: "Gradient map",
        group: "adjust",
        description: "Replaces each pixel's lightness by a color from a gradient, darkest to lightest: stops [[position 0..100, red, green, blue], …]; reverse runs it backwards. No stops: black to white.",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "stops",
                kind: Kind::Points {
                    arity: 4,
                    min: 0,
                    max: 64,
                },
                help: "[[position 0..100, red, green, blue], …]",
            },
            boolean("reverse", false, "Lightest first"),
        ],
    },
    op(
        "threshold",
        "Threshold",
        "Makes the picture black and white: pixels at least as light as level become white, the others black.",
        &[int("level", 1, 255, 128, "Lightness that becomes white")],
    ),
    Operation {
        name: "color_lookup",
        title: "Color lookup",
        group: "adjust",
        description: "Applies a 3D color lookup table: one that comes with Pixtorium (preset: teal_and_orange, warm_film, cool_film, faded, bleach_bypass, cross_process, moody_blue, golden_hour, black_and_white, high_contrast_black_and_white, sepia, vivid), or a film emulation or grade from a .cube file: size N and table, N³ colors [[red, green, blue], …] 0..1 with red changing fastest. A preset other than none wins over the table. No preset and no table: unchanged.",
        reach: Reach::Pixels,
        params: &[
            choice(
                "preset",
                LOOKUP_PRESETS,
                "none",
                "A table that comes with Pixtorium; none uses the loaded .cube table",
            ),
            int("size", 2, 64, 2, "Table size N"),
            Param {
                name: "table",
                kind: Kind::Points {
                    arity: 3,
                    min: 0,
                    max: 262_144,
                },
                help: "N³ colors [[red, green, blue], …], 0..1",
            },
        ],
    },
    op(
        "auto_enhance",
        "Auto enhance",
        "One-step improvement: removes a color cast, stretches the tonal range, sets exposure, adds a little clarity and vibrance. strength scales it all.",
        &[int("strength", 0, 100, 70, "Strength, %")],
    ),
];

/// Geometry: straightening.
pub const GEOMETRY: &[Operation] = &[
    Operation {
        name: "upscale",
        title: "Enlarge (AI)",
        group: "image",
        description: "Enlarges the picture 2, 3 or 4 times with an on-device model that draws sharp, natural detail instead of blur.",
        reach: Reach::Geometry,
        params: &[int("factor", 2, 4, 2, "How many times larger")],
    },
    Operation {
        name: "perspective",
        title: "Perspective (corners)",
        group: "image",
        description: "Straightens a quadrilateral into a rectangle, e.g. a document, painting or screen photographed at an angle: give its four corners [[x, y], …] in the order top-left, top-right, bottom-right, bottom-left; the result is that region, flat, at its average size.",
        reach: Reach::Geometry,
        params: &[Param {
            name: "corners",
            kind: Kind::Points {
                arity: 2,
                min: 4,
                max: 4,
            },
            help: "Top-left, top-right, bottom-right, bottom-left",
        }],
    },
    Operation {
        name: "straighten",
        title: "Straighten",
        group: "image",
        description: "Levels a tilted picture: turns it by angle (counter-clockwise, degrees). With auto, the tilt is found from the picture's long straight edges (a horizon, a building's sides) and angle is not used; it says so if there are none to go by. The corners a turn leaves empty are cut away to the largest rectangle of the same proportions, painted in from the picture around them by a model on this computer, or painted the background color; the last two cut nothing away",
        reach: Reach::Geometry,
        params: &[
            float("angle", -45.0, 45.0, 0.0, "Turn, degrees counter-clockwise"),
            boolean(
                "auto",
                false,
                "Find the tilt from the horizon and straight edges",
            ),
            choice(
                "corners",
                &["crop", "fill_in", "color"],
                "crop",
                "What happens to the corners a turn leaves empty: cut away, painted in from the picture around them, or a color",
            ),
            color("background", [255, 255, 255], "color: Color of the corners"),
        ],
    },
];

/// Runs a develop geometry operation; `None` if `op` isn't one.
#[cfg(not(target_arch = "wasm32"))]
fn upscale(p: &Args, src: &Image) -> Result<Image, String> {
    crate::ai::upscale(src, p.int("factor")? as usize)
}

#[cfg(target_arch = "wasm32")]
fn upscale(_: &Args, _: &Image) -> Result<Image, String> {
    Err(crate::i18n::en_args(
        "Enlarging with AI needs the desktop app (it runs a model on this computer).",
        &[],
    ))
}

pub fn run_geometry(op: &Operation, p: &Args, src: &Image) -> Option<Result<Image, String>> {
    match op.name {
        "perspective" => Some((|| {
            let c = p.points("corners")?;
            if c.len() != 4 {
                return Err("perspective: give exactly four corners".into());
            }
            let q: [[f64; 2]; 4] = std::array::from_fn(|k| [c[k][0], c[k][1]]);
            if !crate::ops::develop::geometry::is_convex(q) {
                return Err("perspective: the corners must go round a four-sided shape whose sides don't cross, in order top-left, top-right, bottom-right, bottom-left".into());
            }
            let (w, h) = crate::ops::develop::geometry::quad_size(q);
            if crate::core::checked_area(w, h).is_none() {
                return Err("perspective: the result would be too large".into());
            }
            crate::ops::develop::geometry::warp_quad(src, q, w, h, [255, 255, 255])
                .ok_or_else(|| "perspective: the corners must form a quadrilateral".to_string())
        })()),
        "upscale" => Some(upscale(p, src)),
        "straighten" => Some((|| {
            // `auto` was resolved to an angle before (catalog::resolve_auto);
            // run directly on one picture, it is found here.
            let angle = if p.boolean("auto")? {
                crate::ops::develop::geometry::detect_tilt(src).ok_or(
                    crate::i18n::n_(
                    "Straighten found no horizon or long straight edges to level by: turn off Auto and set the angle by hand.",
                ),
                )?
            } else {
                p.float("angle")? as f32
            };
            let corners = p.choice("corners")?;
            if corners == "fill_in" {
                return filled_corners(src, angle, p.color("background")?);
            }
            Ok(crate::ops::develop::geometry::straighten(
                src,
                angle,
                corners == "crop",
                p.color("background")?,
            ))
        })()),
        _ => None,
    }
}

/// G-4: the whole picture turned on its grown canvas (nothing cut away),
/// each corner left empty painted in by the fill Remove object uses.
fn filled_corners(src: &Image, angle: f32, bg: [u8; 3]) -> Result<Image, String> {
    let mut out = crate::ops::develop::geometry::straighten(src, angle, false, bg);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let holes = crate::ops::develop::geometry::empty_corners(src.w, src.h, angle);
        if !crate::ai::ready(&crate::ai::LAMA) && crate::ai::ready(&crate::ai::INPAINT) {
            // The small model alone: each corner whole.
            for hole in &holes {
                out = crate::ai::inpaint(&out, hole)?;
            }
            return Ok(out);
        }
        // Everything not filled yet, in every corner: the model is always
        // told it is hole, so no placeholder color passes for picture.
        let mut left = crate::core::Mask {
            w: out.w,
            h: out.h,
            data: vec![0; out.px.len()],
        };
        for m in &holes {
            for (l, &v) in left.data.iter_mut().zip(&m.data) {
                *l = (*l).max(v);
            }
        }
        // A long thin triangle a piece at a time, each seen up close (the
        // model sees a square around what it fills, as much again around it:
        // a whole side at once would be shrunk to a third and come out soft).
        for hole in &holes {
            for (a, b) in spans(hole, PIECE) {
                let next = crate::ai::inpaint_lama_around(&out, &left, Some(a))?;
                for i in b {
                    out.px[i] = next.px[i];
                    left.data[i] = 0;
                }
            }
        }
        Ok(out)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = &mut out;
        Err(crate::i18n::en_args(
            "Filling the corners needs the desktop app (it runs a model on this computer).",
            &[],
        ))
    }
}

/// G-4: how long a piece of a corner the fill sees at a time, pixels. G-8:
/// 512, not 384: a quarter fewer pieces, and the texture laid back over
/// each fill keeps the larger ones as sharp.
#[cfg(not(target_arch = "wasm32"))]
const PIECE: usize = 512;

/// A piece of a hole: its bounds (x0, y0, x1, y1) and its pixels.
#[cfg(not(target_arch = "wasm32"))]
type Span = ((usize, usize, usize, usize), Vec<usize>);

/// G-4: `m` cut into pieces at most `len` long along its longer side.
#[cfg(not(target_arch = "wasm32"))]
fn spans(m: &crate::core::Mask, len: usize) -> Vec<Span> {
    let Some(b) = crate::engine::catalog::mask_bounds(m) else {
        return Vec::new();
    };
    let tall = b.h >= b.w;
    let (start, extent) = if tall { (b.y, b.h) } else { (b.x, b.w) };
    let n = extent.div_ceil(len.max(1)).max(1);
    // One pass over the hole's bounds, each pixel into its piece.
    let mut pieces: Vec<Span> = vec![((m.w, m.h, 0, 0), Vec::new()); n];
    for y in b.y..b.y + b.h {
        for x in b.x..b.x + b.w {
            let i = y * m.w + x;
            if m.data[i] == 0 {
                continue;
            }
            let at = if tall { y } else { x } - start;
            // The piece k with start + extent·k/n ≤ at < start + extent·(k+1)/n.
            let mut k = (at * n / extent).min(n - 1);
            while k > 0 && at < extent * k / n {
                k -= 1;
            }
            while k + 1 < n && at >= extent * (k + 1) / n {
                k += 1;
            }
            let ((x0, y0, x1, y1), px) = &mut pieces[k];
            px.push(i);
            (*x0, *y0, *x1, *y1) = (
                (*x0).min(x),
                (*y0).min(y),
                (*x1).max(x + 1),
                (*y1).max(y + 1),
            );
        }
    }
    pieces
        .into_iter()
        .filter(|(_, px)| !px.is_empty())
        .collect()
}

/// AE-8: the selection's area (and 32 pixels around it, for context)
/// cleaned by the model and mixed into `src` by `strength`.
#[cfg(not(target_arch = "wasm32"))]
fn denoise_of(src: &Image, roi: Rect, strength: f32) -> Result<Image, String> {
    if strength <= 0.0 || roi.w == 0 || roi.h == 0 {
        return Ok(src.clone());
    }
    let part = denoise_region(src, roi, strength)?;
    let mut out = src.clone();
    for y in 0..roi.h {
        out.row_mut(roi.y + y)[roi.x..roi.x + roi.w].copy_from_slice(part.row(y));
    }
    Ok(out)
}

/// OM-14: only `roi`'s pixels, cleaned by the model (with 32 pixels of
/// context around it) and mixed into `src`'s by `strength`.
#[cfg(not(target_arch = "wasm32"))]
pub fn denoise_region(src: &Image, roi: Rect, strength: f32) -> Result<Image, String> {
    const CONTEXT: usize = 32;
    let (x0, y0) = (roi.x.saturating_sub(CONTEXT), roi.y.saturating_sub(CONTEXT));
    let around = Rect {
        x: x0,
        y: y0,
        w: (roi.x + roi.w + CONTEXT).min(src.w) - x0,
        h: (roi.y + roi.h + CONTEXT).min(src.h) - y0,
    };
    let clean = crate::ai::denoise(&src.crop(around))?;
    let mut out = Image::new(roi.w, roi.h, [0; 3]);
    for y in 0..roi.h {
        for x in 0..roi.w {
            let (a, b) = (
                src.get(roi.x + x, roi.y + y),
                clean.get(roi.x + x - x0, roi.y + y - y0),
            );
            out.set(
                x,
                y,
                std::array::from_fn(|c| {
                    (a[c] as f32 + (b[c] as f32 - a[c] as f32) * strength).round() as u8
                }),
            );
        }
    }
    Ok(out)
}

/// OM-17: only `roi`'s pixels, cleaned of JPEG artifacts by the model (with
/// 32 pixels of context around it) and mixed into `src`'s by `strength`.
#[cfg(not(target_arch = "wasm32"))]
pub fn jpeg_region(src: &Image, roi: Rect, strength: f32) -> Result<Image, String> {
    const CONTEXT: usize = 32;
    let (x0, y0) = (roi.x.saturating_sub(CONTEXT), roi.y.saturating_sub(CONTEXT));
    // Tiles start on the block grid of the picture: the crop's corner is a
    // multiple of 8 (the context is).
    let (x0, y0) = (x0 / 8 * 8, y0 / 8 * 8);
    let around = Rect {
        x: x0,
        y: y0,
        w: (roi.x + roi.w + CONTEXT).min(src.w) - x0,
        h: (roi.y + roi.h + CONTEXT).min(src.h) - y0,
    };
    let clean = crate::ai::jpeg::clean(&src.crop(around))?;
    let mut out = Image::new(roi.w, roi.h, [0; 3]);
    for y in 0..roi.h {
        for x in 0..roi.w {
            let (a, b) = (
                src.get(roi.x + x, roi.y + y),
                clean.get(roi.x + x - x0, roi.y + y - y0),
            );
            out.set(
                x,
                y,
                std::array::from_fn(|c| {
                    (a[c] as f32 + (b[c] as f32 - a[c] as f32) * strength).round() as u8
                }),
            );
        }
    }
    Ok(out)
}

/// OM-17: the cleaned picture, put on the selection's area.
#[cfg(not(target_arch = "wasm32"))]
fn jpeg_of(src: &Image, roi: Rect, strength: f32) -> Result<Image, String> {
    if strength <= 0.0 || roi.w == 0 || roi.h == 0 {
        return Ok(src.clone());
    }
    let cleaned = jpeg_region(src, roi, strength)?;
    let mut out = src.clone();
    for y in 0..roi.h {
        out.row_mut(roi.y + y)[roi.x..roi.x + roi.w].copy_from_slice(cleaned.row(y));
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
fn jpeg_of(_: &Image, _: Rect, _: f32) -> Result<Image, String> {
    Err(crate::i18n::en_args(
        "Remove JPEG artifacts (AI) needs the desktop app (it runs a model on this computer).",
        &[],
    ))
}

#[cfg(target_arch = "wasm32")]
fn denoise_of(_: &Image, _: Rect, _: f32) -> Result<Image, String> {
    Err(crate::i18n::en_args(
        "Denoise (AI) needs the desktop app (it runs a model on this computer).",
        &[],
    ))
}

/// OM-4: the model's colors for the whole picture (for context), put on
/// the selection's area.
#[cfg(not(target_arch = "wasm32"))]
fn colorize_of(src: &Image, roi: Rect, strength: f32, vividness: f32) -> Result<Image, String> {
    if strength <= 0.0 || roi.w == 0 || roi.h == 0 {
        return Ok(src.clone());
    }
    let colors = crate::ai::colorize::colors(src)?;
    let colored = crate::ai::colorize::apply(src, &colors, strength, vividness);
    let mut out = src.clone();
    for y in roi.y..roi.y + roi.h {
        let row = y * src.w;
        out.px[row + roi.x..row + roi.x + roi.w]
            .copy_from_slice(&colored.px[row + roi.x..row + roi.x + roi.w]);
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
fn colorize_of(_: &Image, _: Rect, _: f32, _: f32) -> Result<Image, String> {
    Err(crate::i18n::en_args(
        "Colorize (AI) needs the desktop app (it runs a model on this computer).",
        &[],
    ))
}

/// OM-13: the drawing of the whole picture, put on the selection's area.
#[cfg(not(target_arch = "wasm32"))]
fn line_drawing_of(
    src: &Image,
    roi: Rect,
    bold: bool,
    ink: [u8; 3],
    paper: [u8; 3],
    strength: f32,
) -> Result<Image, String> {
    if strength <= 0.0 || roi.w == 0 || roi.h == 0 {
        return Ok(src.clone());
    }
    let drawn = line_drawing_region(src, roi, bold, ink, paper, strength)?;
    let mut out = src.clone();
    for y in 0..roi.h {
        out.row_mut(roi.y + y)[roi.x..roi.x + roi.w].copy_from_slice(drawn.row(y));
    }
    Ok(out)
}

/// OM-14: the drawing of `roi` only (`roi.w` by `roi.h`).
#[cfg(not(target_arch = "wasm32"))]
pub fn line_drawing_region(
    src: &Image,
    roi: Rect,
    bold: bool,
    ink: [u8; 3],
    paper: [u8; 3],
    strength: f32,
) -> Result<Image, String> {
    let lines = crate::ai::lineart::paper_region(src, roi, bold)?;
    Ok(crate::ai::lineart::apply(
        &src.crop(roi),
        &lines,
        ink,
        paper,
        strength,
    ))
}

#[cfg(target_arch = "wasm32")]
fn line_drawing_of(
    _: &Image,
    _: Rect,
    _: bool,
    _: [u8; 3],
    _: [u8; 3],
    _: f32,
) -> Result<Image, String> {
    Err(crate::i18n::en_args(
        "Line drawing (AI) needs the desktop app (it runs a model on this computer).",
        &[],
    ))
}

/// OM-21: the outline of the whole picture, put on the selection's area.
#[cfg(not(target_arch = "wasm32"))]
fn outline_of(
    src: &Image,
    roi: Rect,
    detail: f32,
    weight: f32,
    ink: [u8; 3],
    paper: [u8; 3],
    strength: f32,
) -> Result<Image, String> {
    if strength <= 0.0 || roi.w == 0 || roi.h == 0 {
        return Ok(src.clone());
    }
    let drawn = outline_region(src, roi, detail, weight, ink, paper, strength)?;
    let mut out = src.clone();
    for y in 0..roi.h {
        out.row_mut(roi.y + y)[roi.x..roi.x + roi.w].copy_from_slice(drawn.row(y));
    }
    Ok(out)
}

/// OM-14: the outline of `roi` only (`roi.w` by `roi.h`).
#[cfg(not(target_arch = "wasm32"))]
pub fn outline_region(
    src: &Image,
    roi: Rect,
    detail: f32,
    weight: f32,
    ink: [u8; 3],
    paper: [u8; 3],
    strength: f32,
) -> Result<Image, String> {
    let lines = crate::ai::outline::paper_region(src, roi, detail, weight)?;
    Ok(crate::ai::outline::apply(
        &src.crop(roi),
        &lines,
        ink,
        paper,
        strength,
    ))
}

#[cfg(target_arch = "wasm32")]
fn outline_of(
    _: &Image,
    _: Rect,
    _: f32,
    _: f32,
    _: [u8; 3],
    _: [u8; 3],
    _: f32,
) -> Result<Image, String> {
    Err(crate::i18n::en_args(
        "Outline (AI) needs the desktop app (it runs a model on this computer).",
        &[],
    ))
}

/// OM-22: the cartoon of the whole picture, put on the selection's area.
#[cfg(not(target_arch = "wasm32"))]
fn cartoon_of(src: &Image, roi: Rect, style: &str, strength: f32) -> Result<Image, String> {
    if strength <= 0.0 || roi.w == 0 || roi.h == 0 {
        return Ok(src.clone());
    }
    let style = crate::ai::cartoon::style(style).ok_or("no such cartoon style")?;
    let drawn = crate::ai::cartoon::draw(src, style)?;
    let mixed = crate::ai::cartoon::mix(src, &drawn, strength);
    let mut out = src.clone();
    for y in roi.y..roi.y + roi.h {
        out.row_mut(y)[roi.x..roi.x + roi.w].copy_from_slice(&mixed.row(y)[roi.x..roi.x + roi.w]);
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
fn cartoon_of(_: &Image, _: Rect, _: &str, _: f32) -> Result<Image, String> {
    Err(crate::i18n::en_args(
        "Cartoon portrait (AI) needs the desktop app (it runs a model on this computer).",
        &[],
    ))
}

/// OM-23: the whole picture painted in `style`, put on the selection's area.
#[cfg(not(target_arch = "wasm32"))]
fn styles_of(src: &Image, roi: Rect, style: &str, strength: f32) -> Result<Image, String> {
    if strength <= 0.0 || roi.w == 0 || roi.h == 0 {
        return Ok(src.clone());
    }
    let painted = crate::ai::styles::paint(src, style)?;
    let mixed = crate::ai::styles::apply(src, &painted, strength);
    let mut out = src.clone();
    for y in 0..roi.h {
        let row = roi.y + y;
        out.row_mut(row)[roi.x..roi.x + roi.w]
            .copy_from_slice(&mixed.row(row)[roi.x..roi.x + roi.w]);
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
fn styles_of(_: &Image, _: Rect, _: &str, _: f32) -> Result<Image, String> {
    Err(crate::i18n::en_args(
        "Styles (AI) needs the desktop app (it runs a model on this computer).",
        &[],
    ))
}

/// BE-1, BE-3: the faces in `src` (found once per picture).
#[cfg(not(target_arch = "wasm32"))]
fn faces_of(src: &Image) -> Result<Vec<face::Face>, String> {
    crate::ai::faces::cached(src)
}

#[cfg(target_arch = "wasm32")]
fn faces_of(_: &Image) -> Result<Vec<face::Face>, String> {
    Err(crate::i18n::en_args(
        "Beauty and Reshape face need the desktop app (they run a model on this computer).",
        &[],
    ))
}

#[cfg(not(target_arch = "wasm32"))]
fn depth_of(src: &Image) -> Result<Vec<f32>, String> {
    crate::ai::depth(src)
}

#[cfg(target_arch = "wasm32")]
fn depth_of(_: &Image) -> Result<Vec<f32>, String> {
    Err(crate::i18n::en_args(
        "Lens blur needs the desktop app (it runs a model on this computer).",
        &[],
    ))
}

/// Runs a develop operation; `None` if `op` isn't one.
pub fn run(op: &Operation, p: &Args, src: &Image, roi: Rect) -> Option<Result<Image, String>> {
    if !OPERATIONS.iter().any(|o| o.name == op.name) {
        return None;
    }
    Some((|| -> Result<Image, String> {
        let f = |n: &str| -> Result<f32, String> { Ok(p.int(n)? as f32) };
        Ok(match op.name {
            "levels" => tone::levels(
                src,
                roi,
                tone::Channel::parse(p.choice("channel")?),
                &tone::Levels {
                    in_black: f("in_black")?,
                    in_white: f("in_white")?,
                    gamma: p.float("gamma")? as f32,
                    out_black: f("out_black")?,
                    out_white: f("out_white")?,
                },
            ),
            "light" => tone::light(
                src,
                roi,
                &tone::Light {
                    exposure: p.float("exposure")? as f32,
                    contrast: f("contrast")?,
                    highlights: f("highlights")?,
                    shadows: f("shadows")?,
                    whites: f("whites")?,
                    blacks: f("blacks")?,
                },
            ),
            "clarity" => tone::clarity(src, roi, f("amount")?),
            "dehaze" => crate::ops::develop::dehaze::dehaze(src, roi, f("amount")?),
            "tone_map" => crate::ops::develop::hdr::tone_map(
                src,
                roi,
                &crate::ops::develop::hdr::ToneMap {
                    exposure: p.int("exposure")? as i32,
                    compress: p.int("compress")? as u32,
                    detail: p.int("detail")? as u32,
                    saturation: p.int("saturation")? as u32,
                },
            ),
            "merge_to_hdr" => {
                use crate::ops::develop::hdr::{Shot, merge_to_hdr};
                // 0 stops is "find it".
                let given = |k: &str| -> Result<Option<i32>, String> {
                    Ok(Some(p.int(k)? as i32).filter(|v| *v != 0))
                };
                let second = p.image("second")?;
                let third = p.image_opt("third")?;
                let mut shots = vec![Shot {
                    img: second,
                    stops: given("stops_second")?,
                }];
                if let Some(t) = third {
                    shots.push(Shot {
                        img: t,
                        stops: given("stops_third")?,
                    });
                }
                merge_to_hdr(src, roi, &shots)?
            }
            "white_balance" => {
                let b = match p.choice("method")? {
                    "neutral" => chroma::Balance::Neutral(p.color("neutral")?),
                    "manual" => chroma::Balance::Manual {
                        temperature: f("temperature")?,
                        tint: f("tint")?,
                    },
                    _ => chroma::Balance::Auto,
                };
                chroma::white_balance(src, roi, b, f("strength")? / 100.0)
            }
            "vibrance" => chroma::vibrance(src, roi, f("vibrance")?, f("saturation")?),
            "reduce_color_noise" => chroma::reduce_color_noise(
                src,
                roi,
                f("amount")? / 100.0,
                p.int("radius")?.max(1) as usize,
                f("protect")? / 100.0,
            ),
            "denoise" => denoise_of(src, roi, f("strength")? / 100.0)?,
            "jpeg_ai" => jpeg_of(src, roi, f("strength")? / 100.0)?,
            "line_drawing" => line_drawing_of(
                src,
                roi,
                p.choice("style")? == "bold",
                p.color("ink")?,
                p.color("paper")?,
                f("strength")? / 100.0,
            )?,
            "outline_ai" => outline_of(
                src,
                roi,
                f("detail")? / 100.0,
                f("thickness")? / 100.0,
                p.color("ink")?,
                p.color("paper")?,
                f("strength")? / 100.0,
            )?,
            "cartoon_portrait" => cartoon_of(src, roi, p.choice("style")?, f("strength")? / 100.0)?,
            "styles_ai" => styles_of(src, roi, p.choice("style")?, f("strength")? / 100.0)?,
            "colorize_ai" => {
                colorize_of(src, roi, f("strength")? / 100.0, f("vividness")? / 100.0)?
            }
            "beauty" => {
                let k = f("strength")? / 100.0;
                let b = face::Beauty {
                    skin: k * f("smooth_skin")? / 100.0,
                    tone: k * f("even_tone")? / 100.0,
                    eyes: k * f("brighten_eyes")? / 100.0,
                    teeth: k * f("whiten_teeth")? / 100.0,
                };
                if b == face::Beauty::default() {
                    src.clone()
                } else {
                    face::beauty(src, roi, &faces_of(src)?, &b)?
                }
            }
            "reshape_face" => {
                let r = face::Reshape {
                    width: f("face_width")? / 50.0,
                    chin: f("chin")? / 50.0,
                    eyes: f("eye_size")? / 50.0,
                    nose: f("nose_width")? / 50.0,
                    mouth: f("mouth_width")? / 50.0,
                };
                if r == face::Reshape::default() {
                    src.clone()
                } else {
                    face::reshape(src, roi, &faces_of(src)?, &r)?
                }
            }
            "color_mixer" => {
                let mut adj = [[0f32; 3]; 8];
                for (i, r) in [
                    "reds", "oranges", "yellows", "greens", "aquas", "blues", "purples", "magentas",
                ]
                .iter()
                .enumerate()
                {
                    adj[i] = [
                        f(&format!("{r}_hue"))?,
                        f(&format!("{r}_saturation"))?,
                        f(&format!("{r}_luminance"))?,
                    ];
                }
                chroma::color_mixer(src, roi, &adj)
            }
            "black_and_white" => {
                let mixer = match chroma::Mixer::preset(p.choice("preset")?) {
                    Some(m) => m,
                    None => chroma::Mixer {
                        reds: f("reds")?,
                        yellows: f("yellows")?,
                        greens: f("greens")?,
                        cyans: f("cyans")?,
                        blues: f("blues")?,
                        magentas: f("magentas")?,
                    },
                };
                let tint = if p.boolean("tint")? {
                    Some((p.color("tint_color")?, f("tint_amount")? / 100.0))
                } else {
                    None
                };
                chroma::black_and_white(src, roi, &mixer, tint)
            }
            "color_grade" => grade::color_grade(
                src,
                roi,
                &grade::Grade {
                    shadows: p.color("shadows")?,
                    shadows_amount: f("shadows_amount")? / 100.0,
                    highlights: p.color("highlights")?,
                    highlights_amount: f("highlights_amount")? / 100.0,
                    balance: f("balance")? / 100.0,
                    fade: f("fade")? / 100.0,
                },
            ),
            "dodge_burn" => grade::dodge_burn(
                src,
                roi,
                f("amount")? / 100.0,
                match p.choice("range")? {
                    "shadows" => 0,
                    "highlights" => 2,
                    _ => 1,
                },
            ),
            "vignette" => grade::vignette(src, roi, f("amount")? / 100.0, f("size")? / 100.0),
            "grain" => film::grain(
                src,
                roi,
                &film::Grain {
                    amount: f("amount")?,
                    size: f("size")?,
                    roughness: f("roughness")?,
                    color: f("color")?,
                    seed: p.int("seed")? as u32,
                },
            ),
            "glow" => film::bloom(
                src,
                roi,
                &film::Bloom {
                    amount: f("amount")?,
                    spread: f("spread")?,
                    threshold: f("threshold")?,
                    tint: None,
                },
            ),
            "halation" => film::bloom(
                src,
                roi,
                &film::Bloom {
                    amount: f("amount")?,
                    spread: f("spread")?,
                    threshold: f("threshold")?,
                    tint: Some(p.color("tint")?),
                },
            ),
            "look" => {
                let look = super::looks::find(p.choice("look")?).ok_or("unknown look")?;
                let images = super::catalog::Images::new();
                let mut out = src.clone();
                let factor = src.w.max(src.h) as f32 / super::looks::REFERENCE_SIDE as f32;
                for s in look.steps() {
                    let params = if super::catalog::pixel_sized(s.op) {
                        super::catalog::scaled_params(s.op, &s.params, factor)
                    } else {
                        s.params.clone()
                    };
                    let a = Args::new(s.op, &params, &images)?;
                    // A develop operation, or an effect (the painted looks).
                    out = run(s.op, &a, &out, roi)
                        .or_else(|| super::fx::run(s.op, &a, &out, roi))
                        .expect("a look step is a pixel operation")?;
                }
                mix(src, out, roi, f("strength")? / 100.0)
            }
            "auto_enhance" => auto::auto_enhance(src, roi, f("strength")? / 100.0),
            "color_balance" => {
                let g = |r: &str| -> Result<[f32; 3], String> {
                    Ok([
                        f(&format!("{r}_cyan_red"))?,
                        f(&format!("{r}_magenta_green"))?,
                        f(&format!("{r}_yellow_blue"))?,
                    ])
                };
                channels::color_balance(
                    src,
                    roi,
                    [g("shadows")?, g("midtones")?, g("highlights")?],
                    p.boolean("preserve_luminosity")?,
                )
            }
            "channel_mixer" => {
                let row = |o: &str| -> Result<[f32; 4], String> {
                    Ok([
                        f(&format!("{o}_red"))?,
                        f(&format!("{o}_green"))?,
                        f(&format!("{o}_blue"))?,
                        f(&format!("{o}_constant"))?,
                    ])
                };
                channels::channel_mixer(
                    src,
                    roi,
                    [row("red")?, row("green")?, row("blue")?],
                    p.boolean("monochrome")?,
                )
            }
            "selective_color" => {
                let mut adj = [[0f32; 4]; 9];
                for r in p.points("ranges")? {
                    let k = (r[0].round() as usize).min(8);
                    adj[k] = std::array::from_fn(|i| (r[i + 1] as f32).clamp(-100.0, 100.0));
                }
                channels::selective_color(src, roi, &adj, p.choice("method")? == "relative")
            }
            "gradient_map" => {
                let stops: Vec<(f32, crate::core::Rgb)> = p
                    .points("stops")?
                    .iter()
                    .map(|s| {
                        (
                            s[0] as f32 / 100.0,
                            [1, 2, 3].map(|i| s[i].round().clamp(0.0, 255.0) as u8),
                        )
                    })
                    .collect();
                channels::gradient_map(src, roi, &stops, p.boolean("reverse")?)
            }
            "threshold" => channels::threshold(src, roi, p.int("level")?.clamp(1, 255) as u8),
            "color_lookup" => {
                // UX-331: a table that comes with Pixtorium, if one is chosen.
                if let Some(t) = luts_by_name(p.choice("preset")?) {
                    return Ok(channels::color_lookup(src, roi, luts::SIZE, &t));
                }
                let table: Vec<[f32; 3]> = p
                    .points("table")?
                    .iter()
                    .map(|v| [v[0] as f32, v[1] as f32, v[2] as f32])
                    .collect();
                channels::color_lookup(src, roi, p.int("size")? as usize, &table)
            }
            "lens_blur" => {
                use crate::ops::develop::lens;
                let depth = depth_of(src)?;
                let at = p
                    .points("focus")?
                    .first()
                    .map(|v| (v[0] as f32, v[1] as f32));
                let l = lens::Lens {
                    amount: f("amount")?,
                    focus: lens::focus_depth(&depth, src.w, src.h, at),
                    range: f("range")? / 100.0 * 0.5,
                    bokeh: f("bokeh")? / 100.0,
                };
                lens::lens_blur(src, roi, &depth, &l)
            }
            "heal" => {
                let spots: Vec<retouch::Spot> = p
                    .points("spots")?
                    .iter()
                    .map(|v| retouch::Spot {
                        x: v[0] as f32,
                        y: v[1] as f32,
                        r: (v[2] as f32).clamp(1.0, 500.0),
                    })
                    .collect();
                retouch::heal(src, &spots).0
            }
            "red_eye" => {
                let spots: Vec<retouch::Spot> = p
                    .points("spots")?
                    .iter()
                    .map(|v| retouch::Spot {
                        x: v[0] as f32,
                        y: v[1] as f32,
                        r: (v[2] as f32).clamp(2.0, 500.0),
                    })
                    .collect();
                retouch::red_eye(src, roi, &spots, p.int("darkness")? as f32 / 100.0)
            }
            "match_colors" => {
                use crate::ops::develop::matching;
                let reference = p.image("reference")?;
                let to = matching::stats(reference, None).ok_or("the reference image is empty")?;
                let from = matching::stats(src, None).ok_or("the image is empty")?;
                matching::transfer(
                    src,
                    &from,
                    &to,
                    f("strength")? / 100.0,
                    p.boolean("brightness")?,
                )
            }
            "invert" => {
                let mut out = src.clone();
                for y in roi.y..roi.y + roi.h {
                    for p in &mut out.row_mut(y)[roi.x..roi.x + roi.w] {
                        *p = p.map(|v| 255 - v);
                    }
                }
                out
            }
            "keystone" => {
                let k = crate::ops::develop::geometry::keystone(
                    src,
                    f("vertical")?,
                    f("horizontal")?,
                    p.color("background")?,
                );
                // Only inside the region worked on.
                let mut out = src.clone();
                for y in roi.y..roi.y + roi.h {
                    out.row_mut(y)[roi.x..roi.x + roi.w]
                        .copy_from_slice(&k.row(y)[roi.x..roi.x + roi.w]);
                }
                out
            }
            "lens_distortion" => {
                let k = crate::ops::develop::geometry::lens_distortion(
                    src,
                    f("amount")?,
                    f("scale")? / 100.0,
                    p.color("background")?,
                );
                let mut out = src.clone();
                for y in roi.y..roi.y + roi.h {
                    out.row_mut(y)[roi.x..roi.x + roi.w]
                        .copy_from_slice(&k.row(y)[roi.x..roi.x + roi.w]);
                }
                out
            }
            _ => unreachable!(),
        })
    })())
}

/// `src` blended toward `out` by `k` (0..1) inside `roi`.
fn mix(src: &Image, mut out: Image, roi: Rect, k: f32) -> Image {
    if k >= 1.0 {
        return out;
    }
    for y in roi.y..roi.y + roi.h {
        let (a, b) = (src.row(y), out.row_mut(y));
        for x in roi.x..roi.x + roi.w {
            b[x] = std::array::from_fn(|c| {
                (a[x][c] as f32 + (b[x][c] as f32 - a[x][c] as f32) * k).round() as u8
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G-4: a corner is cut into pieces no longer than asked, along its
    /// longer side, each of its pixels in exactly one piece, in the order
    /// they lie, each piece's box around its own pixels.
    #[test]
    fn a_corner_is_cut_into_pieces_along_its_length() {
        let (w, h) = (700, 300);
        let holes = crate::ops::develop::geometry::empty_corners(w - 60, h - 30, 4.0);
        let m = &holes[0];
        let pieces = spans(m, 100);
        assert!(pieces.len() > 1);
        let mut all: Vec<usize> = Vec::new();
        for ((x0, y0, x1, y1), px) in &pieces {
            assert!(x1 - x0 <= 101 || y1 - y0 <= 101, "{x0} {y0} {x1} {y1}");
            assert!(px.windows(2).all(|p| p[0] < p[1]));
            for &i in px {
                let (x, y) = (i % m.w, i / m.w);
                assert!(x >= *x0 && x < *x1 && y >= *y0 && y < *y1);
            }
            assert!(px.iter().any(|&i| i % m.w == *x0));
            assert!(px.iter().any(|&i| i / m.w == *y1 - 1));
            all.extend(px);
        }
        all.sort_unstable();
        let want: Vec<usize> = (0..m.data.len()).filter(|&i| m.data[i] > 0).collect();
        assert_eq!(all, want);
    }

    /// G-8: the long corners of a photo of 3000 × 2000 turned 4 degrees are
    /// filled in 512-pixel pieces: a quarter fewer than in 384-pixel ones.
    #[test]
    fn a_photos_corners_are_filled_in_fewer_pieces() {
        let holes = crate::ops::develop::geometry::empty_corners(3000, 2000, 4.0);
        let count = |len| holes.iter().map(|m| spans(m, len).len()).sum::<usize>();
        let (now, before) = (count(PIECE), count(384));
        assert_eq!(PIECE, 512);
        assert!(now * 4 <= before * 3 + 1, "{now} pieces against {before}");
    }
}

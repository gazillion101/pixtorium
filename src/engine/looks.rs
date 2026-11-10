//! Looks: one-click styles made of the develop adjustments (light, color
//! grading, black and white …), applied together with one strength. The
//! built-in ones are the `look` operation; your own are saved from the
//! adjustment layers of a picture and come back as those layers.

use serde_json::{Map, Value, json};

use super::catalog::{self, Operation};

pub struct Look {
    pub name: &'static str,
    /// Which part of the gallery it is shown in: one of [`GROUPS`].
    pub group: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Operation and its parameters (JSON), applied in order.
    pub steps: &'static [(&'static str, &'static str)],
}

/// The gallery's groups: key and title. A look is in one; they follow each
/// other in this order.
pub const GROUPS: &[(&str, &str)] = &[
    ("color", crate::i18n::nc_("look group", "Color")),
    ("warm", crate::i18n::nc_("look group", "Warm & cool")),
    ("film", crate::i18n::nc_("look group", "Film")),
    ("mood", crate::i18n::nc_("look group", "Mood")),
    ("mono", crate::i18n::nc_("look group", "Mono")),
    ("painted", crate::i18n::nc_("look group", "Painted")),
];

/// The picture size, longest side in pixels, a look's pixel sizes (brush
/// radii) are made for: on another size they scale with the picture, so a
/// look is the same look on a thumbnail and on a photo.
pub const REFERENCE_SIDE: usize = 1600;

pub const LOOKS: &[Look] = &[
    Look {
        name: "vivid",
        group: "color",
        title: crate::i18n::nc_("look", "Vivid"),
        description: crate::i18n::n_("Richer, brighter color; contrast stays natural."),
        steps: &[
            ("light", r#"{"contrast": 8, "shadows": 10}"#),
            ("clarity", r#"{"amount": 10}"#),
            ("vibrance", r#"{"vibrance": 65, "saturation": 18}"#),
        ],
    },
    Look {
        name: "punchy",
        group: "color",
        title: crate::i18n::nc_("look", "Punchy"),
        description: crate::i18n::n_(
            "Strong contrast and texture, color left as it is; for landscapes and city scenes.",
        ),
        steps: &[
            ("light", r#"{"contrast": 42, "whites": 12, "blacks": -20}"#),
            ("clarity", r#"{"amount": 55}"#),
            ("vibrance", r#"{"vibrance": 8}"#),
        ],
    },
    Look {
        name: "pastel",
        group: "color",
        title: crate::i18n::nc_("look", "Pastel"),
        description: crate::i18n::n_(
            "Soft candy colors: pink highlights, powder-blue shadows, a milky lift.",
        ),
        steps: &[
            (
                "light",
                r##"{"exposure": 0.25, "contrast": -18, "shadows": 15}"##,
            ),
            (
                "color_grade",
                r##"{"highlights": "#ffd1e8", "highlights_amount": 28, "shadows": "#a8c8ff", "shadows_amount": 28, "fade": 30}"##,
            ),
            ("vibrance", r##"{"vibrance": -5, "saturation": -8}"##),
        ],
    },
    Look {
        name: "neon",
        group: "color",
        title: crate::i18n::nc_("look", "Neon night"),
        description: crate::i18n::n_(
            "Cyberpunk: violet shadows, hot-pink highlights, glowing color.",
        ),
        steps: &[
            ("light", r##"{"contrast": 20, "blacks": -10}"##),
            (
                "color_grade",
                r##"{"shadows": "#5b2bd6", "shadows_amount": 70, "highlights": "#ff2d95", "highlights_amount": 55}"##,
            ),
            ("vibrance", r##"{"vibrance": 30}"##),
            ("vignette", r##"{"amount": -20}"##),
            ("glow", r##"{"amount": 40, "spread": 25, "threshold": 55}"##),
        ],
    },
    Look {
        name: "summer",
        group: "color",
        title: crate::i18n::nc_("look", "Summer"),
        description: crate::i18n::n_(
            "Bright, clean and saturated: blue skies, fresh green, light warmth.",
        ),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 4}"##,
            ),
            (
                "light",
                r##"{"exposure": 0.25, "contrast": 8, "highlights": -10}"##,
            ),
            (
                "color_grade",
                r##"{"highlights": "#ffe6a0", "highlights_amount": 18}"##,
            ),
            ("vibrance", r##"{"vibrance": 45, "saturation": 10}"##),
        ],
    },
    Look {
        name: "fresh",
        group: "color",
        title: crate::i18n::nc_("look", "Fresh"),
        description: crate::i18n::n_(
            "Cool greens and clean whites; good for plants, food and interiors.",
        ),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": -18, "tint": -16}"##,
            ),
            (
                "light",
                r##"{"exposure": 0.2, "shadows": 18, "whites": 12}"##,
            ),
            ("vibrance", r##"{"vibrance": 30}"##),
        ],
    },
    Look {
        name: "chrome",
        group: "color",
        title: crate::i18n::nc_("look", "Chrome"),
        description: crate::i18n::n_(
            "Crisp slide-film color: firm contrast, cool shadows, clean highlights.",
        ),
        steps: &[
            ("light", r##"{"contrast": 20}"##),
            (
                "color_grade",
                r##"{"shadows": "#1f4f80", "shadows_amount": 45, "highlights": "#f5e2b0", "highlights_amount": 38}"##,
            ),
            ("clarity", r##"{"amount": 15}"##),
            ("vibrance", r##"{"saturation": -8}"##),
        ],
    },
    Look {
        name: "bright_pop",
        group: "color",
        title: crate::i18n::nc_("look", "Bright pop"),
        description: crate::i18n::n_(
            "Clean contrast with cool shadows and lively color; skies and water stand out.",
        ),
        steps: &[
            (
                "light",
                r##"{"contrast": 22, "highlights": -8, "shadows": 8}"##,
            ),
            (
                "color_grade",
                r##"{"shadows": "#2b6a9a", "shadows_amount": 22}"##,
            ),
            ("vibrance", r##"{"vibrance": 35, "saturation": 12}"##),
            ("clarity", r##"{"amount": 12}"##),
        ],
    },
    Look {
        name: "lo_fi",
        group: "color",
        title: crate::i18n::nc_("look", "Lo-fi"),
        description: crate::i18n::n_(
            "Saturated and contrasty with a warm cast and darker corners, like a quick phone shot with a filter.",
        ),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 8}"##,
            ),
            ("light", r##"{"contrast": 30, "blacks": -10}"##),
            ("vibrance", r##"{"vibrance": 30, "saturation": 25}"##),
            ("vignette", r##"{"amount": -35, "size": 40}"##),
        ],
    },
    Look {
        name: "pink_dusk",
        group: "color",
        title: crate::i18n::nc_("look", "Pink dusk"),
        description: crate::i18n::n_(
            "Warm rose highlights over soft, cool shadows; gentle and a little romantic.",
        ),
        steps: &[
            ("light", r##"{"contrast": -8, "shadows": 12}"##),
            (
                "color_grade",
                r##"{"highlights": "#ff9db8", "highlights_amount": 42, "shadows": "#5a6fa0", "shadows_amount": 20, "fade": 12}"##,
            ),
            ("vibrance", r##"{"vibrance": 12}"##),
        ],
    },
    Look {
        name: "golden_hour",
        group: "warm",
        title: crate::i18n::nc_("look", "Golden hour"),
        description: crate::i18n::n_("Warm, low evening light: golden highlights, soft shadows."),
        steps: &[
            (
                "white_balance",
                r#"{"method": "manual", "temperature": 28, "tint": 6}"#,
            ),
            ("light", r#"{"highlights": -15, "shadows": 15}"#),
            (
                "color_grade",
                r##"{"highlights": "#ffb347", "highlights_amount": 45, "shadows": "#7a4a8c", "shadows_amount": 15}"##,
            ),
            ("vibrance", r#"{"vibrance": 15}"#),
        ],
    },
    Look {
        name: "cool_morning",
        group: "warm",
        title: crate::i18n::nc_("look", "Cool morning"),
        description: crate::i18n::n_("Crisp, cool and airy, like early light on a clear day."),
        steps: &[
            (
                "white_balance",
                r#"{"method": "manual", "temperature": -25}"#,
            ),
            (
                "light",
                r#"{"exposure": 0.15, "highlights": -20, "shadows": 15}"#,
            ),
            (
                "color_grade",
                r##"{"shadows": "#3a6ea5", "shadows_amount": 25}"##,
            ),
        ],
    },
    Look {
        name: "autumn",
        group: "warm",
        title: crate::i18n::nc_("look", "Autumn"),
        description: crate::i18n::n_(
            "Deep amber and orange: golden leaves, a warm cast over everything.",
        ),
        steps: &[
            (
                "white_balance",
                r#"{"method": "manual", "temperature": 24}"#,
            ),
            (
                "color_balance",
                r##"{"midtones_cyan_red": 14, "midtones_yellow_blue": -18, "shadows_cyan_red": 8, "shadows_yellow_blue": -8}"##,
            ),
            (
                "color_grade",
                r##"{"highlights": "#e8a33d", "highlights_amount": 34, "shadows": "#5a3a1a", "shadows_amount": 22}"##,
            ),
            ("vibrance", r#"{"vibrance": 22}"#),
        ],
    },
    Look {
        name: "rose_gold",
        group: "warm",
        title: crate::i18n::nc_("look", "Rose gold"),
        description: crate::i18n::n_("Blush skin tones and a peachy glow."),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 12, "tint": 14}"##,
            ),
            ("light", r##"{"contrast": -8, "shadows": 10}"##),
            (
                "color_grade",
                r##"{"highlights": "#ffb6a0", "highlights_amount": 40, "fade": 15}"##,
            ),
        ],
    },
    Look {
        name: "blue_hour",
        group: "warm",
        title: crate::i18n::nc_("look", "Blue hour"),
        description: crate::i18n::n_("Deep twilight blues with a cool glow in the highlights."),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": -35}"##,
            ),
            ("light", r##"{"exposure": -0.15}"##),
            (
                "color_grade",
                r##"{"shadows": "#1a3a8c", "shadows_amount": 40, "highlights": "#9cc3ff", "highlights_amount": 20}"##,
            ),
            ("vibrance", r##"{"vibrance": 10}"##),
        ],
    },
    Look {
        name: "sunset",
        group: "warm",
        title: crate::i18n::nc_("look", "Sunset glow"),
        description: crate::i18n::n_("Hot orange and magenta light with plum shadows."),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 35, "tint": 12}"##,
            ),
            ("light", r##"{"contrast": 12}"##),
            (
                "color_grade",
                r##"{"highlights": "#ff7a59", "highlights_amount": 50, "shadows": "#5a2a6a", "shadows_amount": 30}"##,
            ),
            ("vibrance", r##"{"vibrance": 15}"##),
        ],
    },
    Look {
        name: "warm_glow",
        group: "warm",
        title: crate::i18n::nc_("look", "Warm glow"),
        description: crate::i18n::n_(
            "Warm, soft and slightly faded, with a golden lift in the highlights.",
        ),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 18, "tint": 4}"##,
            ),
            (
                "light",
                r##"{"exposure": 0.15, "contrast": -8, "highlights": -10, "shadows": 14}"##,
            ),
            (
                "color_grade",
                r##"{"highlights": "#ffcf80", "highlights_amount": 36, "fade": 10}"##,
            ),
        ],
    },
    Look {
        name: "forest",
        group: "warm",
        title: crate::i18n::nc_("look", "Forest"),
        description: crate::i18n::n_("Deep greens and cool shadows, a quiet woodland feel."),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": -8, "tint": -10}"##,
            ),
            ("light", r##"{"contrast": 10, "shadows": 10}"##),
            (
                "color_grade",
                r##"{"shadows": "#1f5a4a", "shadows_amount": 35, "highlights": "#d8e8b0", "highlights_amount": 25}"##,
            ),
            ("vibrance", r##"{"vibrance": 10}"##),
        ],
    },
    Look {
        name: "faded_film",
        group: "film",
        title: crate::i18n::nc_("look", "Faded film"),
        description: crate::i18n::n_("An old print: matte blacks, muted color, a cream cast."),
        steps: &[
            ("light", r#"{"contrast": -10}"#),
            (
                "color_grade",
                r##"{"shadows": "#2f5f6a", "shadows_amount": 25, "highlights": "#f2d9a6", "highlights_amount": 30, "fade": 35}"##,
            ),
            ("vibrance", r#"{"vibrance": -10, "saturation": -15}"#),
        ],
    },
    Look {
        name: "portra",
        group: "film",
        title: crate::i18n::nc_("look", "Portra"),
        description: crate::i18n::n_(
            "Warm, forgiving film: creamy skin, soft highlights, gentle teal in the shadows.",
        ),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 10}"##,
            ),
            (
                "light",
                r##"{"contrast": -5, "highlights": -12, "shadows": 12}"##,
            ),
            (
                "color_grade",
                r##"{"shadows": "#5f7f86", "shadows_amount": 18, "highlights": "#f5d3a8", "highlights_amount": 32, "fade": 12}"##,
            ),
            ("vibrance", r##"{"vibrance": 8, "saturation": -4}"##),
            ("grain", r##"{"amount": 18, "size": 3, "roughness": 55}"##),
        ],
    },
    Look {
        name: "bleach_bypass",
        group: "film",
        title: crate::i18n::nc_("look", "Bleach bypass"),
        description: crate::i18n::n_(
            "Gritty and drained: strong contrast, silvery color, hard texture.",
        ),
        steps: &[
            ("vibrance", r##"{"saturation": -40}"##),
            ("light", r##"{"contrast": 35, "blacks": -10}"##),
            ("clarity", r##"{"amount": 25}"##),
        ],
    },
    Look {
        name: "polaroid",
        group: "film",
        title: crate::i18n::nc_("look", "Polaroid"),
        description: crate::i18n::n_(
            "An instant print: warm cast, green-teal blacks, soft contrast, gentle vignette.",
        ),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 8, "tint": 6}"##,
            ),
            ("light", r##"{"contrast": -12}"##),
            (
                "color_grade",
                r##"{"shadows": "#3e6d6a", "shadows_amount": 30, "highlights": "#ffe3b0", "highlights_amount": 35, "fade": 30}"##,
            ),
            ("vibrance", r##"{"saturation": -10}"##),
            ("vignette", r##"{"amount": -15}"##),
            (
                "grain",
                r##"{"amount": 25, "size": 4, "roughness": 40, "color": 20}"##,
            ),
        ],
    },
    Look {
        name: "cinestill",
        group: "film",
        title: crate::i18n::nc_("look", "Cinestill"),
        description: crate::i18n::n_(
            "Tungsten film at night: teal shadows, a red halation halo around bright lights, grain.",
        ),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": -12}"##,
            ),
            ("light", r##"{"contrast": 10, "blacks": -5}"##),
            (
                "color_grade",
                r##"{"shadows": "#1f5f73", "shadows_amount": 40, "highlights": "#ffb08a", "highlights_amount": 20}"##,
            ),
            (
                "halation",
                r##"{"amount": 70, "spread": 45, "threshold": 62}"##,
            ),
            ("grain", r##"{"amount": 28, "size": 3, "roughness": 55}"##),
            ("vignette", r##"{"amount": -10}"##),
        ],
    },
    Look {
        name: "disposable",
        group: "film",
        title: crate::i18n::nc_("look", "Disposable"),
        description: crate::i18n::n_(
            "A cheap flash camera: harsh light, warm cast, dark corners, coarse grain.",
        ),
        steps: &[
            (
                "light",
                r##"{"exposure": 0.2, "contrast": 22, "highlights": -5, "shadows": -10}"##,
            ),
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 12, "tint": 4}"##,
            ),
            (
                "color_grade",
                r##"{"shadows": "#14402e", "shadows_amount": 25, "highlights": "#ffd9a0", "highlights_amount": 35, "fade": 12}"##,
            ),
            ("vibrance", r##"{"vibrance": 12, "saturation": 8}"##),
            ("vignette", r##"{"amount": -35, "size": 40}"##),
            (
                "grain",
                r##"{"amount": 40, "size": 4, "roughness": 60, "color": 30}"##,
            ),
        ],
    },
    Look {
        name: "y2k_flash",
        group: "film",
        title: crate::i18n::nc_("look", "Y2K flash"),
        description: crate::i18n::n_(
            "Early-digital party photo: bright flash, cool highlights, violet shadows, a little bloom.",
        ),
        steps: &[
            (
                "light",
                r##"{"exposure": 0.3, "contrast": 30, "blacks": -8}"##,
            ),
            ("vibrance", r##"{"vibrance": 20, "saturation": 10}"##),
            (
                "color_grade",
                r##"{"highlights": "#cfe3ff", "highlights_amount": 35, "shadows": "#3b2a7a", "shadows_amount": 30}"##,
            ),
            ("glow", r##"{"amount": 35, "spread": 20, "threshold": 70}"##),
            ("grain", r##"{"amount": 20, "size": 2, "color": 20}"##),
        ],
    },
    Look {
        name: "seventies",
        group: "film",
        title: crate::i18n::nc_("look", "Seventies"),
        description: crate::i18n::n_(
            "A warm, faded drugstore print with a reddish cast and soft contrast.",
        ),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 18, "tint": 10}"##,
            ),
            ("light", r##"{"contrast": -12, "highlights": -10}"##),
            (
                "color_grade",
                r##"{"shadows": "#6b3a2e", "shadows_amount": 30, "highlights": "#f4c98a", "highlights_amount": 35, "fade": 28}"##,
            ),
            ("vibrance", r##"{"saturation": -12}"##),
            ("grain", r##"{"amount": 20, "size": 3, "roughness": 60}"##),
        ],
    },
    Look {
        name: "cross_process",
        group: "film",
        title: crate::i18n::nc_("look", "Cross process"),
        description: crate::i18n::n_(
            "Slide film in the wrong chemistry: green shadows, magenta highlights, hard contrast.",
        ),
        steps: &[
            ("light", r##"{"contrast": 28, "blacks": -10}"##),
            (
                "color_grade",
                r##"{"shadows": "#2f9a6a", "shadows_amount": 55, "highlights": "#ff7ab8", "highlights_amount": 40, "balance": -10}"##,
            ),
            ("vibrance", r##"{"vibrance": 20, "saturation": 8}"##),
        ],
    },
    Look {
        name: "soft_vintage",
        group: "film",
        title: crate::i18n::nc_("look", "Soft vintage"),
        description: crate::i18n::n_(
            "Washed out and gentle: lifted blacks, a faint warm cast, muted color.",
        ),
        steps: &[
            ("light", r##"{"exposure": 0.1, "contrast": -18}"##),
            (
                "color_grade",
                r##"{"highlights": "#f3e3c3", "highlights_amount": 25, "shadows": "#8a8fb0", "shadows_amount": 15, "fade": 30}"##,
            ),
            ("vibrance", r##"{"saturation": -18}"##),
        ],
    },
    Look {
        name: "hard_film",
        group: "film",
        title: crate::i18n::nc_("look", "Hard film"),
        description: crate::i18n::n_(
            "Heavy contrast, yellow-green midtones and dark corners, like pushed slide film.",
        ),
        steps: &[
            ("light", r##"{"contrast": 35, "blacks": -15}"##),
            (
                "color_grade",
                r##"{"shadows": "#4a7a5a", "shadows_amount": 30, "highlights": "#ffd25a", "highlights_amount": 40}"##,
            ),
            ("vibrance", r##"{"vibrance": 25}"##),
            ("vignette", r##"{"amount": -45, "size": 35}"##),
        ],
    },
    Look {
        name: "cinematic",
        group: "mood",
        title: crate::i18n::nc_("look", "Cinematic"),
        description: crate::i18n::n_(
            "The film-poster teal and orange: cool shadows, warm skin and highlights, a dark frame.",
        ),
        steps: &[
            ("light", r#"{"contrast": 15, "blacks": -10}"#),
            (
                "color_grade",
                r##"{"shadows": "#1f7a80", "shadows_amount": 85, "highlights": "#ff9a4d", "highlights_amount": 50}"##,
            ),
            ("vibrance", r#"{"vibrance": 10, "saturation": -5}"#),
            ("vignette", r#"{"amount": -25}"#),
        ],
    },
    Look {
        name: "matte",
        group: "mood",
        title: crate::i18n::nc_("look", "Matte"),
        description: crate::i18n::n_("Soft, flat contrast with lifted blacks; calm and modern."),
        steps: &[
            ("light", r#"{"contrast": -15, "highlights": -10}"#),
            ("color_grade", r#"{"fade": 40}"#),
            ("vibrance", r#"{"saturation": -10}"#),
        ],
    },
    Look {
        name: "dreamy",
        group: "mood",
        title: crate::i18n::nc_("look", "Dreamy"),
        description: crate::i18n::n_("Soft and bright, with gentle glow and pastel color."),
        steps: &[
            (
                "light",
                r#"{"exposure": 0.25, "contrast": -15, "shadows": 20}"#,
            ),
            ("clarity", r#"{"amount": -45}"#),
            (
                "color_grade",
                r##"{"highlights": "#ffd6e0", "highlights_amount": 25, "fade": 15}"##,
            ),
            ("glow", r##"{"amount": 45, "spread": 35, "threshold": 55}"##),
        ],
    },
    Look {
        name: "airy",
        group: "mood",
        title: crate::i18n::nc_("look", "Bright & airy"),
        description: crate::i18n::n_(
            "Light, clean and fresh: lifted shadows, soft contrast, a hint of warmth.",
        ),
        steps: &[
            (
                "light",
                r##"{"exposure": 0.35, "contrast": -8, "shadows": 25, "highlights": -10}"##,
            ),
            (
                "white_balance",
                r##"{"method": "manual", "temperature": 6}"##,
            ),
            ("color_grade", r##"{"fade": 10}"##),
            ("vibrance", r##"{"vibrance": 10}"##),
        ],
    },
    Look {
        name: "moody",
        group: "mood",
        title: crate::i18n::nc_("look", "Moody"),
        description: crate::i18n::n_(
            "Dark, desaturated and cool, with deep teal shadows and a heavy frame.",
        ),
        steps: &[
            (
                "light",
                r##"{"exposure": -0.3, "contrast": 20, "blacks": -15}"##,
            ),
            ("vibrance", r##"{"saturation": -18}"##),
            (
                "color_grade",
                r##"{"shadows": "#1d3a4a", "shadows_amount": 45, "highlights": "#c9b79c", "highlights_amount": 15}"##,
            ),
            ("vignette", r##"{"amount": -30}"##),
        ],
    },
    Look {
        name: "dramatic",
        group: "mood",
        title: crate::i18n::nc_("look", "Dramatic"),
        description: crate::i18n::n_(
            "Deep, detailed and punchy; tames bright skies and opens the shadows.",
        ),
        steps: &[
            (
                "light",
                r##"{"contrast": 25, "highlights": -30, "shadows": 25}"##,
            ),
            ("clarity", r##"{"amount": 35}"##),
            ("vibrance", r##"{"vibrance": 15}"##),
        ],
    },
    Look {
        name: "dramatic_cool",
        group: "mood",
        title: crate::i18n::nc_("look", "Dramatic cool"),
        description: crate::i18n::n_("Dramatic, with a steel-blue cast."),
        steps: &[
            (
                "white_balance",
                r##"{"method": "manual", "temperature": -20}"##,
            ),
            (
                "light",
                r##"{"contrast": 25, "highlights": -30, "shadows": 25}"##,
            ),
            ("clarity", r##"{"amount": 35}"##),
            ("vibrance", r##"{"vibrance": 10}"##),
        ],
    },
    Look {
        name: "dream_glow",
        group: "mood",
        title: crate::i18n::nc_("look", "Dream glow"),
        description: crate::i18n::n_(
            "A strong bloom over pink light and violet shadows, like a fairy-tale film.",
        ),
        steps: &[
            (
                "light",
                r##"{"exposure": 0.2, "contrast": -10, "shadows": 12}"##,
            ),
            (
                "glow",
                r##"{"amount": 100, "spread": 70, "threshold": 35}"##,
            ),
            (
                "color_grade",
                r##"{"highlights": "#ffc2e0", "highlights_amount": 45, "shadows": "#6a5a9a", "shadows_amount": 18, "fade": 16}"##,
            ),
            ("vibrance", r##"{"vibrance": 5}"##),
        ],
    },
    Look {
        name: "noir",
        group: "mono",
        title: crate::i18n::nc_("look", "Noir"),
        description: crate::i18n::n_("Hard black and white with deep shadows and a dark frame."),
        steps: &[
            ("black_and_white", r#"{"preset": "high contrast"}"#),
            ("light", r#"{"contrast": 30, "blacks": -20}"#),
            ("vignette", r#"{"amount": -35}"#),
        ],
    },
    Look {
        name: "silver",
        group: "mono",
        title: crate::i18n::nc_("look", "Silver"),
        description: crate::i18n::n_("A soft, classic black and white with open shadows."),
        steps: &[
            ("black_and_white", r#"{"preset": "yellow filter"}"#),
            ("light", r#"{"contrast": 10, "shadows": 15}"#),
            ("clarity", r#"{"amount": 15}"#),
        ],
    },
    Look {
        name: "sepia",
        group: "mono",
        title: crate::i18n::nc_("look", "Sepia"),
        description: crate::i18n::n_("A toned old photograph: warm brown, faded, darker corners."),
        steps: &[
            ("black_and_white", r#"{"tint": true, "tint_amount": 70}"#),
            ("color_grade", r#"{"fade": 20}"#),
            ("vignette", r#"{"amount": -20}"#),
        ],
    },
    Look {
        name: "mono",
        group: "mono",
        title: crate::i18n::nc_("look", "Mono"),
        description: crate::i18n::n_("Clean, neutral black and white with gentle contrast."),
        steps: &[
            ("black_and_white", r##"{"preset": "default"}"##),
            ("light", r##"{"contrast": 8}"##),
        ],
    },
    Look {
        name: "ink",
        group: "mono",
        title: crate::i18n::nc_("look", "Ink"),
        description: crate::i18n::n_("Rich black and white with crisp detail and strong blacks."),
        steps: &[
            ("black_and_white", r##"{"preset": "default"}"##),
            ("light", r##"{"contrast": 50, "blacks": -25}"##),
            ("clarity", r##"{"amount": 35}"##),
        ],
    },
    Look {
        name: "lunar",
        group: "mono",
        title: crate::i18n::nc_("look", "Lunar"),
        description: crate::i18n::n_("Cool, soft black and white with a blue-gray tone."),
        steps: &[
            (
                "black_and_white",
                r##"{"tint": true, "tint_color": "#7f9fb5", "tint_amount": 45}"##,
            ),
            ("light", r##"{"contrast": -8, "shadows": 12}"##),
            ("color_grade", r##"{"fade": 12}"##),
        ],
    },
    Look {
        name: "grit",
        group: "mono",
        title: crate::i18n::nc_("look", "Grit"),
        description: crate::i18n::n_("Gritty black and white: heavy grain and deep blacks."),
        steps: &[
            ("black_and_white", r##"{"preset": "default"}"##),
            ("light", r##"{"contrast": 18, "blacks": -12}"##),
            ("grain", r##"{"amount": 55, "size": 4, "roughness": 70}"##),
        ],
    },
    Look {
        name: "cyanotype",
        group: "mono",
        title: crate::i18n::nc_("look", "Cyanotype"),
        description: crate::i18n::n_("A blue print: deep blue shadows and pale highlights."),
        steps: &[
            (
                "black_and_white",
                r##"{"tint": true, "tint_color": "#1c4f8c", "tint_amount": 100}"##,
            ),
            ("light", r##"{"contrast": 22, "blacks": -18}"##),
            ("color_grade", r##"{"fade": 6}"##),
        ],
    },
    // UX-350: painted looks, made of Stroke painting.
    Look {
        name: "van_gogh",
        group: "painted",
        title: crate::i18n::nc_("look", "Van Gogh"),
        description: crate::i18n::n_(
            "Long, curving strokes that swirl along the shapes, thick paint, vivid color.",
        ),
        steps: &[
            (
                "stroke_paint",
                r#"{"smallest": 3, "detail": 40, "length": 24, "curvature": 90, "jitter": 35, "variation": 70, "relief": 80}"#,
            ),
            ("vibrance", r#"{"vibrance": 30, "saturation": 10}"#),
        ],
    },
    Look {
        name: "impressionist",
        group: "painted",
        title: crate::i18n::nc_("look", "Impressionist"),
        description: crate::i18n::n_("Short dabs of varied color, soft edges, light and airy."),
        steps: &[(
            "stroke_paint",
            r#"{"smallest": 3, "detail": 25, "length": 6, "curvature": 30, "jitter": 70, "variation": 90, "relief": 45}"#,
        )],
    },
    Look {
        name: "palette_knife",
        group: "painted",
        title: crate::i18n::nc_("look", "Palette knife"),
        description: crate::i18n::n_("Flat, straight smears of thick paint with sharp ridges."),
        steps: &[(
            "stroke_paint",
            r#"{"smallest": 4, "detail": 30, "length": 8, "curvature": 10, "jitter": 10, "variation": 30, "relief": 90}"#,
        )],
    },
    Look {
        name: "fine_brush",
        group: "painted",
        title: crate::i18n::nc_("look", "Fine brush"),
        description: crate::i18n::n_(
            "Small, careful strokes that keep the details, with gentle relief.",
        ),
        steps: &[(
            "stroke_paint",
            r#"{"smallest": 1, "detail": 85, "length": 12, "curvature": 60, "jitter": 10, "variation": 40, "relief": 35}"#,
        )],
    },
    Look {
        name: "broad_brush",
        group: "painted",
        title: crate::i18n::nc_("look", "Broad brush"),
        description: crate::i18n::n_(
            "A few big, bold strokes and little detail, like a quick sketch in oil.",
        ),
        steps: &[(
            "stroke_paint",
            r#"{"largest": 28, "smallest": 8, "detail": 12, "length": 14, "curvature": 70, "jitter": 25, "variation": 80, "relief": 80}"#,
        )],
    },
];

pub const NAMES: &[&str] = &[
    "vivid",
    "punchy",
    "pastel",
    "neon",
    "summer",
    "fresh",
    "chrome",
    "bright_pop",
    "lo_fi",
    "pink_dusk",
    "golden_hour",
    "cool_morning",
    "autumn",
    "rose_gold",
    "blue_hour",
    "sunset",
    "warm_glow",
    "forest",
    "faded_film",
    "portra",
    "bleach_bypass",
    "polaroid",
    "cinestill",
    "disposable",
    "y2k_flash",
    "seventies",
    "cross_process",
    "soft_vintage",
    "hard_film",
    "cinematic",
    "matte",
    "dreamy",
    "airy",
    "moody",
    "dramatic",
    "dramatic_cool",
    "dream_glow",
    "noir",
    "silver",
    "sepia",
    "mono",
    "ink",
    "lunar",
    "grit",
    "cyanotype",
    "van_gogh",
    "impressionist",
    "palette_knife",
    "fine_brush",
    "broad_brush",
];

/// What History says for applying a built-in look: "Look: Matte".
pub fn history_label(name: &str) -> Option<&'static str> {
    static LABELS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let labels =
        LABELS.get_or_init(|| LOOKS.iter().map(|l| format!("Look: {}", l.title)).collect());
    LOOKS
        .iter()
        .position(|l| l.name == name)
        .map(|i| labels[i].as_str())
}

pub fn find(name: &str) -> Option<&'static Look> {
    LOOKS.iter().find(|l| l.name == name)
}

/// One adjustment of a look.
#[derive(Clone, Debug)]
pub struct Step {
    pub op: &'static Operation,
    pub params: Map<String, Value>,
}

impl PartialEq for Step {
    fn eq(&self, o: &Step) -> bool {
        self.op.name == o.op.name && self.params == o.params
    }
}

impl Look {
    pub fn steps(&self) -> Vec<Step> {
        self.steps
            .iter()
            .map(|(op, params)| Step {
                op: catalog::find(op).expect("a look uses a known operation"),
                params: serde_json::from_str(params).expect("a look's parameters are JSON"),
            })
            .collect()
    }
}

/// A look of your own: adjustments saved from a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct UserLook {
    pub name: String,
    pub steps: Vec<Step>,
}

/// Operations a look can be made of: those that change color and tone
/// everywhere alike, so they suit any picture.
pub fn suits_a_look(op: &Operation) -> bool {
    op.reach == catalog::Reach::Pixels
        && !op
            .params
            .iter()
            .any(|p| matches!(p.kind, catalog::Kind::Points { .. } | catalog::Kind::Image))
        && !matches!(
            op.name,
            "remove_object"
                | "remove_text"
                | "red_eye"
                | "control_points"
                | "heal"
                | "keystone"
                | "lens_distortion"
                | "lens_blur"
                | "denoise"
                | "jpeg_ai"
                | "colorize_ai"
                | "line_drawing"
                | "outline_ai"
                | "cartoon_portrait"
                | "styles_ai"
        )
}

impl UserLook {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "steps": self.steps.iter().map(|s| json!({"op": s.op.name, "params": s.params})).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &Value) -> Result<UserLook, String> {
        let name = v["name"].as_str().ok_or("a look needs a name")?.to_string();
        let mut steps = Vec::new();
        for s in v["steps"].as_array().ok_or("a look needs steps")? {
            let op = s["op"].as_str().unwrap_or_default();
            // Old names run their successors (commands-audit.md, C-7).
            let (op, params, _) =
                catalog::resolve(op, &s["params"].as_object().cloned().unwrap_or_default())?;
            if !suits_a_look(op) {
                return Err(crate::i18n::en_args(
                    "{title} can't be part of a look",
                    &[("title", &op.title)],
                ));
            }
            catalog::check(op, &params)?;
            steps.push(Step { op, params });
        }
        if steps.is_empty() {
            return Err(crate::i18n::en_args(
                "a look needs at least one adjustment",
                &[],
            ));
        }
        Ok(UserLook { name, steps })
    }
}

/// The adjustment layers of a picture that can make a look, bottom up.
pub fn look_steps(stack: &super::layers::Stack) -> Vec<Step> {
    stack
        .layers
        .iter()
        .filter(|l| l.visible)
        .filter_map(|l| match &l.content {
            super::layers::Content::Adjustment { op, params } => catalog::find(op)
                .filter(|o| suits_a_look(o))
                .map(|op| Step {
                    op,
                    params: params.clone(),
                }),
            _ => None,
        })
        .collect()
}

/// Your looks, kept with the settings (docs/requirements/storage.md).
pub fn load_user() -> Vec<UserLook> {
    let Some(text) = crate::storage::read(crate::storage::Item::Looks) else {
        return Vec::new();
    };
    let v: Value = serde_json::from_str(&text).unwrap_or_default();
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|l| UserLook::from_json(l).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn look_key(name: &str) -> String {
    name.trim().to_lowercase().replace([' ', '-'], "_")
}

/// Is `name` a built-in look (by name or title)? Yours cannot share it: the
/// built-in is found first, so yours could never be applied.
pub fn is_builtin_name(name: &str) -> bool {
    let k = look_key(name);
    LOOKS.iter().any(|l| l.name == k || look_key(l.title) == k)
}

/// Is there a look of yours called `name` (case aside)?
pub fn has_user(name: &str) -> bool {
    load_user()
        .iter()
        .any(|l| l.name.eq_ignore_ascii_case(name.trim()))
}

/// Saves (or replaces, by name) one of your looks.
pub fn save_user(look: UserLook) -> Result<(), String> {
    if is_builtin_name(&look.name) {
        return Err(crate::i18n::en_args(
            "`{name}` is one of the built-in looks, and the built-in is the one found by that name; give yours another name",
            &[("name", &look.name.trim())],
        ));
    }
    let mut all = load_user();
    all.retain(|l| !l.name.eq_ignore_ascii_case(&look.name));
    all.push(look);
    write_user(&all)
}

pub fn delete_user(name: &str) -> Result<bool, String> {
    let mut all = load_user();
    let n = all.len();
    all.retain(|l| !l.name.eq_ignore_ascii_case(name));
    write_user(&all)?;
    Ok(all.len() != n)
}

fn write_user(all: &[UserLook]) -> Result<(), String> {
    let v = Value::Array(all.iter().map(UserLook::to_json).collect());
    crate::storage::write(
        crate::storage::Item::Looks,
        &serde_json::to_string_pretty(&v).unwrap(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A look of yours cannot take a built-in's name (it could never be
    /// applied); saving under an existing name of yours replaces it.
    #[test]
    fn your_look_cannot_hide_behind_a_built_in_name() {
        for n in [
            "vivid",
            "Vivid",
            " Golden hour ",
            "golden-hour",
            "COOL_MORNING",
        ] {
            assert!(is_builtin_name(n), "{n}");
        }
        assert!(!is_builtin_name("my vivid"));
        assert!(!is_builtin_name(""));
    }

    /// Every look applies by name through the `look` operation, the way the
    /// Gallery and the tools apply it (a look made of an effect, such as the
    /// painted ones, included).
    #[test]
    fn every_look_applies_by_name() {
        let chart = color_chart();
        let look = catalog::find("look").unwrap();
        let images = catalog::Images::new();
        for l in LOOKS {
            let mut params = serde_json::Map::new();
            params.insert("look".into(), serde_json::json!(l.name));
            let out = catalog::run(look, &params, &chart, None, &images)
                .unwrap_or_else(|e| panic!("{}: {e}", l.name));
            assert_ne!(out, chart, "{} changes the picture", l.name);
        }
    }

    #[test]
    fn every_look_is_valid_and_listed() {
        assert_eq!(LOOKS.len(), NAMES.len());
        for (l, n) in LOOKS.iter().zip(NAMES) {
            assert_eq!(l.name, *n);
            for s in l.steps() {
                assert!(suits_a_look(s.op), "{}: {}", l.name, s.op.name);
                catalog::check(s.op, &s.params).unwrap_or_else(|e| panic!("{}: {e}", l.name));
            }
        }
    }

    /// A test picture with many colors: a hue sweep across, light to dark down.
    fn color_chart() -> crate::core::Image {
        let (w, h) = (96usize, 64usize);
        let mut img = crate::core::Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let hue = x as f32 / w as f32 * 6.0;
                let light = 0.25 + 0.6 * (1.0 - y as f32 / h as f32);
                let sat = 0.55;
                let c = (1.0 - (2.0 * light - 1.0).abs()) * sat;
                let m = light - c / 2.0;
                let xx = c * (1.0 - (hue % 2.0 - 1.0).abs());
                let (r, g, b) = match hue as u32 {
                    0 => (c, xx, 0.0),
                    1 => (xx, c, 0.0),
                    2 => (0.0, c, xx),
                    3 => (0.0, xx, c),
                    4 => (xx, 0.0, c),
                    _ => (c, 0.0, xx),
                };
                img.px[y * w + x] = [
                    ((r + m) * 255.0) as u8,
                    ((g + m) * 255.0) as u8,
                    ((b + m) * 255.0) as u8,
                ];
            }
        }
        img
    }

    fn applied(look: &Look, img: &crate::core::Image) -> crate::core::Image {
        let mut out = img.clone();
        for s in look.steps() {
            out = catalog::run(s.op, &s.params, &out, None, &catalog::Images::new()).unwrap();
        }
        out
    }

    fn mean_diff(a: &crate::core::Image, b: &crate::core::Image) -> f64 {
        let sum: u64 =
            a.px.iter()
                .zip(&b.px)
                .map(|(p, q)| (0..3).map(|c| p[c].abs_diff(q[c]) as u64).sum::<u64>())
                .sum();
        sum as f64 / (a.px.len() * 3) as f64
    }

    /// UX-121: the four "color boost" looks differ from each other and
    /// from the unedited picture by a visible amount (mean difference per channel,
    /// 0-255), so a thumbnail tells them apart.
    #[test]
    fn vivid_punchy_chrome_and_fresh_are_distinct() {
        let chart = color_chart();
        let names = ["vivid", "punchy", "chrome", "fresh"];
        let out: Vec<_> = names
            .iter()
            .map(|n| applied(find(n).unwrap(), &chart))
            .collect();
        for (i, a) in out.iter().enumerate() {
            assert!(
                mean_diff(a, &chart) >= 6.0,
                "{} is close to the original: {}",
                names[i],
                mean_diff(a, &chart)
            );
            for (j, b) in out.iter().enumerate().skip(i + 1) {
                let d = mean_diff(a, b);
                assert!(d >= 6.0, "{} ~ {}: only {d:.1} apart", names[i], names[j]);
            }
        }
    }

    /// UX-121: Autumn (amber cast) and Summer (bright, clean color)
    /// are seen apart.
    #[test]
    fn autumn_and_summer_are_distinct() {
        let chart = color_chart();
        let (a, s) = (
            applied(find("autumn").unwrap(), &chart),
            applied(find("summer").unwrap(), &chart),
        );
        assert!(mean_diff(&a, &s) >= 8.0, "{:.1}", mean_diff(&a, &s));
    }

    /// UX-121: Dreamy (soft, bright, pastel) and Dream glow (a strong
    /// pink bloom with violet shadows) are seen apart.
    #[test]
    fn dreamy_and_dream_glow_are_distinct() {
        let chart = color_chart();
        let (a, b) = (
            applied(find("dreamy").unwrap(), &chart),
            applied(find("dream_glow").unwrap(), &chart),
        );
        assert!(mean_diff(&a, &b) >= 8.0, "{:.1}", mean_diff(&a, &b));
    }

    #[test]
    fn a_user_look_round_trips_and_rejects_nonsense() {
        let look = UserLook {
            name: "Mine".into(),
            steps: find("cinematic").unwrap().steps(),
        };
        assert_eq!(UserLook::from_json(&look.to_json()).unwrap(), look);
        let bad = json!({"name": "x", "steps": [{"op": "heal", "params": {}}]});
        assert!(UserLook::from_json(&bad).is_err());
        let unknown = json!({"name": "x", "steps": [{"op": "light", "params": {"glow": 3}}]});
        assert!(UserLook::from_json(&unknown).is_err());
    }

    /// UX-294: every look is in one of the gallery's groups, and every group
    /// has looks.
    #[test]
    fn every_look_is_in_a_group_and_every_group_has_looks() {
        for l in LOOKS {
            assert!(GROUPS.iter().any(|(k, _)| *k == l.group), "{}", l.name);
        }
        for (k, _) in GROUPS {
            assert!(LOOKS.iter().filter(|l| l.group == *k).count() >= 5, "{k}");
        }
        // They are kept together, in the groups' order.
        let at = |l: &Look| GROUPS.iter().position(|(k, _)| *k == l.group).unwrap();
        assert!(LOOKS.windows(2).all(|w| at(&w[0]) <= at(&w[1])));
    }

    /// UX-294: each look changes a picture visibly, and no two look alike
    /// (so a thumbnail tells them apart).
    #[test]
    fn every_look_is_visible_and_differs_from_the_others() {
        let chart = color_chart();
        let out: Vec<_> = LOOKS.iter().map(|l| applied(l, &chart)).collect();
        for (l, o) in LOOKS.iter().zip(&out) {
            assert!(
                mean_diff(o, &chart) > 3.0,
                "{}: {}",
                l.name,
                mean_diff(o, &chart)
            );
        }
        let mut closest = (f64::MAX, "", "");
        for i in 0..out.len() {
            for j in i + 1..out.len() {
                let d = mean_diff(&out[i], &out[j]);
                if d < closest.0 {
                    closest = (d, LOOKS[i].name, LOOKS[j].name);
                }
            }
        }
        println!("closest {closest:?}");
        assert!(closest.0 > 3.0, "{closest:?}");
    }
}

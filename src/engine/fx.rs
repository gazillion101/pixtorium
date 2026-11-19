//! Catalog entries for the effects operations (`crate::ops::fx`).
//!
//! Defaults: where a dialog would open at a value that changes nothing
//! (Unsharp Mask 0 %, Focus 0, ...), the catalog uses a moderate working
//! value instead, so "apply unsharp mask" does something visible.

use super::catalog::{Args, Operation, Reach};
use super::catalog::{Kind, Param};
use crate::core::Mask;
use crate::core::{Image, Rect};
use crate::ops::fx::{
    accidents as ac, deform as d, enhance_a as a, enhance_b as b, painterly as pt,
    texture_fill as tf, tune as t,
};

const fn int(name: &'static str, min: i64, max: i64, default: i64, help: &'static str) -> Param {
    Param {
        name,
        kind: Kind::Int { min, max, default },
        help,
    }
}

const CELL: Param = int(
    "size",
    3,
    63,
    3,
    "Window size in pixels (odd; even values round up)",
);
const CELL5: Param = int(
    "size",
    3,
    63,
    5,
    "Window size in pixels (odd; even values round up)",
);

const PRESETS: &[&str] = &[
    "no_filter",
    "smooth_1",
    "smooth_2",
    "smooth_3",
    "sharp_1",
    "sharp_2",
    "sharp_3",
    "north",
    "north_east",
    "east",
    "south_east",
    "south",
    "south_west",
    "west",
    "north_west",
    "laplace_1",
    "laplace_2",
    "laplace_3",
];

const fn op(
    name: &'static str,
    title: &'static str,
    group: &'static str,
    description: &'static str,
    params: &'static [Param],
) -> Operation {
    Operation {
        name,
        title,
        group,
        description,
        reach: Reach::Pixels,
        params,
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

const SHIFT: &str =
    "Corner move, per-mille of the area's width (x) or height (y); +x right, +y down";

const CURLS: &[&str] = &[
    "top_left_from_bottom",
    "top_left_from_right",
    "bottom_left_from_right",
    "bottom_left_from_top",
    "top_right_from_bottom",
    "top_right_from_left",
    "bottom_right_from_left",
    "bottom_right_from_top",
];

const SEED: Param = int("seed", 0, 1 << 30, 1, "Random seed");
const PEAKS: &[Param] = &[
    int("maximum", 1, 200, 50, "Largest displacement, pixels"),
    int("dispersion", 1, 100, 50, "Spread of the peaks, %"),
    int("peaks", 4, 1000, 16, "Number of peaks"),
    SEED,
];
const WATER: &[Param] = &[
    int("density", 1, 100, 16, "Number of drips, %"),
    int("density_var", 0, 100, 16, "Variation of density, %"),
    int(
        "strength",
        -100,
        100,
        50,
        "Length of drips, %; negative runs upward (gravity only)",
    ),
    int("strength_var", 0, 100, 50, "Variation of length, %"),
    int("angle", -180, 180, 0, "Direction, degrees (wash out only)"),
    Param {
        name: "toward_left",
        kind: Kind::Bool { default: false },
        help: "Wind: blow toward the left",
    },
    SEED,
];
const GRADIENTS: &[&str] = &[
    "vertical",
    "horizontal",
    "radial",
    "elliptic",
    "angle",
    "fractal",
];
const GRADIENT_KIND: Param = Param {
    name: "direction",
    kind: Kind::Choice {
        options: GRADIENTS,
        default: "vertical",
    },
    help: "vertical goes bottom to top, horizontal left to right, radial/elliptic center outward, angle uses `angle`, fractal is cloudy",
};

const fn image(name: &'static str, help: &'static str) -> Param {
    Param {
        name,
        kind: Kind::Image,
        help,
    }
}

const fn points(name: &'static str, arity: usize, max: usize, help: &'static str) -> Param {
    Param {
        name,
        kind: Kind::Points { arity, min: 0, max },
        help,
    }
}

const LAYER_MODES: &[&str] = &[
    "normal",
    "add",
    "subtract",
    "difference",
    "lighter",
    "darker",
];
const CALC_OPS: &[&str] = &[
    "add",
    "subtract",
    "multiply",
    "difference",
    "lighter",
    "darker",
    "blend",
];

pub const OPERATIONS: &[Operation] = &[
    op(
        "curves",
        "Curves",
        "adjust",
        "Remaps tones through a curve given by points [input, output] (0..255). Endpoints default to [0,0] and [255,255]; e.g. [[64,48],[192,208]] adds contrast. The smooth curve never overshoots its points. Channel luminosity changes lightness only, keeping colors.",
        &[
            points("points", 2, 32, "Curve points [input, output], 0..255"),
            choice(
                "channel",
                &["all", "red", "green", "blue", "luminosity"],
                "all",
                "Which channel the curve applies to",
            ),
            Param {
                name: "smooth",
                kind: Kind::Bool { default: true },
                help: "Smooth curve through the points (else straight segments)",
            },
        ],
    ),
    op(
        "warp",
        "Warp",
        "distort",
        "Bends the selection with a grid: each move [x, y, dx, dy] drags the grid node nearest to (x, y), in image pixels, by (dx, dy).",
        &[
            int("grid_x", 1, 16, 3, "Interior vertical grid lines"),
            int("grid_y", 1, 16, 3, "Interior horizontal grid lines"),
            points("moves", 4, 256, "Node moves [x, y, dx, dy], image pixels"),
        ],
    ),
    op(
        "liquify",
        "Liquify",
        "distort",
        "Reshapes the picture by hand, as Photoshop's Liquify: Forward Warp pushes what is under the brush along a drag; Pucker draws it toward the brush's middle, Bloat away from it; Twirl turns it (clockwise or counterclockwise); Reconstruct brings back the original; Freeze protects an area from every later stroke, Thaw undoes that. Each stroke [tool, x, y, dx, dy] (tool: 0 forward warp, 1 pucker, 2 bloat, 3 twirl clockwise, 4 twirl counterclockwise, 5 reconstruct, 6 freeze, 7 thaw) runs from (x, y) by (dx, dy); all but the warp dab along it (once for a click). Strongest at the brush's middle, fading to nothing at its edge, scaled by pressure.",
        &[
            points(
                "pushes",
                4,
                256,
                "Forward Warp pushes [x, y, dx, dy], image pixels (before the strokes)",
            ),
            points(
                "strokes",
                5,
                512,
                "Strokes [tool, x, y, dx, dy], image pixels, in order",
            ),
            choice(
                "tool",
                &[
                    "push",
                    "pucker",
                    "bloat",
                    "twirl_clockwise",
                    "twirl_counterclockwise",
                    "reconstruct",
                    "freeze",
                    "thaw",
                ],
                "push",
                "The tool the next drags on the picture use",
            ),
            int("size", 5, 500, 100, "Brush size, pixels"),
            int(
                "pressure",
                1,
                100,
                100,
                "How far of each push the picture moves, %",
            ),
        ],
    ),
    op(
        "rubber",
        "Rubber",
        "distort",
        "Grabs the point (from_x, from_y) and stretches the selection like rubber so it lands on (to_x, to_y).",
        &[
            int("from_x", 0, 30000, 0, "Grabbed point, x"),
            int("from_y", 0, 30000, 0, "Grabbed point, y"),
            int("to_x", 0, 30000, 0, "Where it goes, x"),
            int("to_y", 0, 30000, 0, "Where it goes, y"),
            choice(
                "shape",
                &["rectangle", "ellipse"],
                "rectangle",
                "Shape of the stretched area",
            ),
        ],
    ),
    op(
        "custom_deform",
        "Custom deformation",
        "distort",
        "Displaces pixels by a profile you draw: points [position 0..255, displacement -128..127], interpolated in between.",
        &[
            choice(
                "direction",
                &[
                    "radial",
                    "horizontal",
                    "vertical",
                    "left_to_right",
                    "bottom_to_top",
                ],
                "radial",
                "Along which axis the profile runs",
            ),
            int("strength", 10, 256, 64, "Strength"),
            points("profile", 2, 64, "Profile points [position, displacement]"),
        ],
    ),
    op(
        "layer",
        "Layer",
        "combine",
        "Places another open image over this one at (x, y) with a blend mode and opacity; inside the selection only, if there is one.",
        &[
            image("layer", "Image to place on top"),
            choice("mode", LAYER_MODES, "normal", "Blend mode"),
            int(
                "x",
                -30000,
                30000,
                0,
                "Left of the layer in this image, pixels",
            ),
            int("y", -30000, 30000, 0, "Top of the layer, pixels"),
            int("opacity", 0, 100, 100, "Opacity, %"),
            int(
                "key_tolerance",
                -1,
                255,
                -1,
                "Pixels within this distance of key_color are transparent; -1 = none",
            ),
            Param {
                name: "key_color",
                kind: Kind::Color { default: [0, 0, 0] },
                help: "Transparent color of the layer (with key_tolerance)",
            },
        ],
    ),
    op(
        "calculate",
        "Image calculator",
        "combine",
        "Pixel arithmetic with another open image of the same size.",
        &[
            image("other", "Second operand"),
            choice("operation", CALC_OPS, "add", "Operation"),
            int("percent", 0, 100, 50, "Blend: share of this image, %"),
            int("offset", -255, 255, 0, "Added to add/subtract results"),
        ],
    ),
    op(
        "graduated_filter",
        "Graduated filter",
        "adjust",
        "An adjustment that fades across the picture along a line (a darker sky, a warmer foreground) or from a point out (a spotlight, or a vignette when inverted), in one step: exposure, contrast, color richness, warmth and a color tint, strongest at one edge or at the center and fading to nothing.",
        &[
            choice(
                "shape",
                &["linear", "radial"],
                "linear",
                "Along a line, or from a point out",
            ),
            int(
                "angle",
                -180,
                180,
                0,
                "Linear: the direction in which it is strongest, degrees clockwise from up (0: the top)",
            ),
            int(
                "position",
                0,
                100,
                50,
                "Where the fade is half done, % of the way from the strong edge (or of the radius)",
            ),
            int("feather", 0, 100, 40, "How wide the fade is, %"),
            int(
                "center_x",
                0,
                100,
                50,
                "Radial: the center's place across, %",
            ),
            int("center_y", 0, 100, 50, "Radial: the center's place down, %"),
            Param {
                name: "invert",
                kind: Kind::Bool { default: false },
                help: "Radial: the effect outside the circle instead of inside it",
            },
            int(
                "exposure",
                -200,
                200,
                -100,
                "Exposure change in hundredths of a stop",
            ),
            int("contrast", -100, 100, 0, "Contrast change"),
            int("saturation", -100, 100, 0, "Color richness change"),
            int(
                "warmth",
                -100,
                100,
                0,
                "Cooler (negative) to warmer (positive)",
            ),
            Param {
                name: "tint",
                kind: Kind::Color {
                    default: [255, 128, 0],
                },
                help: "The tint's color",
            },
            int("tint_amount", 0, 100, 0, "How much of the tint, %"),
        ],
    ),
    op(
        "control_points",
        "Local control points",
        "adjust",
        "Adjusts brightness, contrast, color richness and structure in the area around points you click on the picture, by distance and by how much a pixel's color is like the color at the point: a point on a face brightens the face and not the wall behind it. Each point has settings of its own (the panel lists them); a point without any takes the step's settings.",
        &[
            Param {
                name: "spots",
                kind: Kind::Points {
                    arity: 3,
                    min: 1,
                    max: 64,
                },
                help: "Points: [x, y, radius] each; the radius is where the effect has faded away, pixels",
            },
            Param {
                name: "adjustments",
                kind: Kind::Points {
                    arity: 4,
                    min: 0,
                    max: 64,
                },
                help: "Each point's own settings, in the order of the points: [brightness, contrast, color richness, structure]; a point without an entry takes the settings below",
            },
            int(
                "brightness",
                -100,
                100,
                0,
                "Brighter (positive) or darker, about one stop at the ends",
            ),
            int(
                "contrast",
                -100,
                100,
                0,
                "More (positive) or less contrast, about the point's own lightness",
            ),
            int("saturation", -100, 100, 0, "More (positive) or less color"),
            int(
                "structure",
                -100,
                100,
                0,
                "Fine detail: sharper (positive) or smoother",
            ),
            int(
                "color_match",
                0,
                100,
                60,
                "How much only colors like the point's are affected, %",
            ),
        ],
    ),
    Operation {
        name: "frequency_separation",
        title: "Frequency separation",
        group: "adjust",
        description: "Splits the layer into its colors and tones (a blur, the low frequency) and its fine detail (a layer above it, in Linear light, the high frequency), which together give the picture as it was: retouch skin or color on the low layer without touching the texture, and texture on the high layer. Radius is how fine the detail is: what is smaller than it goes to the high layer.",
        reach: Reach::Geometry,
        params: &[int(
            "radius",
            1,
            100,
            6,
            "Blur radius in pixels: detail finer than this goes to the high layer",
        )],
    },
    op(
        "path_blur",
        "Path blur",
        "effects",
        "Blurs along paths you draw on the picture, as the streaks of a moving car or a stream of water follow the way it goes: near a path the picture is blurred along its direction, the effect fading with the distance from the path and gone beyond its reach. Each stroke [x, y, stroke number] point lists a path; a drag draws one.",
        &[
            Param {
                name: "strokes",
                kind: Kind::Points {
                    arity: 3,
                    min: 0,
                    max: 8192,
                },
                help: "Points [x, y, stroke] of the paths, image pixels, in order",
            },
            int(
                "length",
                0,
                100,
                40,
                "How long the blur is where it is strongest, %",
            ),
            int("reach", 1, 100, 35, "How far from a path it is felt, %"),
        ],
    ),
    op(
        "relight",
        "Relight",
        "effects",
        "Lights the picture again from another direction: the scene's shape comes from a depth estimate (the on-device model's, or a depth map you give), its slopes decide which surfaces face the light, and those are brightened and the others darkened, in the light's color. A single photo's depth is approximate, so this changes the shading and the light's color; it casts no shadows.",
        &[
            choice(
                "source",
                &["model", "depth_map"],
                "model",
                "Where the shape comes from",
            ),
            image(
                "depth_map",
                "Optional: the depth map (for the depth map source)",
            ),
            choice(
                "white_is",
                &["near", "far"],
                "near",
                "In the depth map, white is",
            ),
            int(
                "angle",
                -180,
                180,
                -60,
                "The direction the light comes from, degrees clockwise from the top (90: from the right)",
            ),
            int(
                "height",
                0,
                90,
                35,
                "How high the light is: grazing (0) to straight on (90)",
            ),
            int(
                "strength",
                0,
                100,
                70,
                "How strongly the new light shows, %",
            ),
            int("relief", 0, 100, 60, "How steep the surfaces are made, %"),
            Param {
                name: "color",
                kind: Kind::Color {
                    default: [255, 244, 224],
                },
                help: "The light's color",
            },
        ],
    ),
    op(
        "depth_blur",
        "Depth blur",
        "effects",
        "A background blur that grows with distance from the plane in focus, with soft bright discs (bokeh), as a phone's portrait mode makes. The depth comes from a simple model of the scene (a ground that recedes up the picture, or a subject in the middle) or from a depth map, a grayscale picture of the same scene.",
        &[
            choice(
                "depth",
                &["ground", "center", "depth_map", "model"],
                "center",
                "Where the depth comes from",
            ),
            image(
                "depth_map",
                "Optional: the depth map (for the depth map source)",
            ),
            choice(
                "white_is",
                &["near", "far"],
                "near",
                "In the depth map, white is",
            ),
            int(
                "focus",
                0,
                100,
                0,
                "The depth in focus: near (0) to far (100)",
            ),
            int(
                "range",
                0,
                100,
                15,
                "How much depth around the focus stays sharp, %",
            ),
            int("amount", 0, 100, 60, "The biggest blur, %"),
            int(
                "bokeh",
                0,
                100,
                40,
                "How much bright points bloom into discs, %",
            ),
        ],
    ),
    op(
        "replace_sky",
        "Replace sky",
        "effects",
        "Replaces the open sky of a photo (found as Select sky finds it) with a drawn sky or another open picture, matching its brightness to the old sky's, tinting the scene a little by it, and softening the horizon. A picture with no open sky is refused.",
        &[
            choice(
                "style",
                &["clear", "sunset", "dusk", "overcast", "dramatic"],
                "clear",
                "The drawn sky",
            ),
            image(
                "picture",
                "Optional: another open picture to use as the sky instead",
            ),
            int("clouds", 0, 100, 45, "Clouds in a drawn sky, %"),
            int("seed", 0, 9999, 1, "Draws the clouds"),
            int(
                "brightness",
                0,
                100,
                60,
                "Match the new sky's brightness to the old one's, %",
            ),
            int(
                "tint",
                0,
                100,
                25,
                "Tint the scene by the new sky's color, %",
            ),
            int("softness", 0, 100, 30, "Softness of the horizon, %"),
        ],
    ),
    op(
        "exposure_fusion",
        "Merge exposures",
        "combine",
        "Merges a bracket of shots of one scene (this one and one or two others of the same size) into one picture with the well-exposed parts of each, with no HDR file: shadows open up and highlights hold. The shots can be in any order.",
        &[
            image(
                "second",
                "Another exposure of the scene (a darker or brighter shot)",
            ),
            image("third", "Optional: a third exposure"),
            int(
                "contrast",
                0,
                100,
                100,
                "Weight of contrast (edges and texture), %",
            ),
            int("saturation", 0, 100, 100, "Weight of color richness, %"),
            int(
                "exposure",
                0,
                100,
                100,
                "Weight of good exposure (away from black and white), %",
            ),
        ],
    ),
    op(
        "focus_stack",
        "Focus stack",
        "combine",
        "Merges shots of one scene focused at different distances (this one and one or two others of the same size, from a tripod or aligned) into one picture that is sharp everywhere.",
        &[
            image("second", "Another shot focused elsewhere"),
            image("third", "Optional: a third shot"),
            int("sharpness", 1, 8, 3, "How strongly the sharpest shot wins"),
        ],
    ),
    Operation {
        name: "content_aware_scale",
        title: "Content-aware scale",
        group: "image",
        description: "Makes the picture narrower, wider, shorter or taller by taking out or adding the seams that carry the least detail, so people and objects keep their size while plain background gives or grows. A selection protects what must not change. Every layer gets the same seams.",
        reach: Reach::Geometry,
        params: &[
            int("width", 20, 200, 100, "New width, % of the present"),
            int("height", 20, 200, 100, "New height, % of the present"),
            int(
                "amount",
                0,
                100,
                100,
                "How much of the change is by seams, the rest by plain scaling, %",
            ),
            Param {
                name: "protect",
                kind: Kind::Bool { default: true },
                help: "Keep the selection unchanged",
            },
        ],
    },
    Operation {
        name: "panorama",
        title: "Panorama",
        group: "combine",
        description: "Joins shots of one scene that overlap by about a third (a panorama turned on a tripod, a scan in pieces) into one picture: each shot is placed where its edges match the picture so far, its exposure is matched in the overlap, and the seams are blended. This picture comes first, then the others in the order given. The layers are merged into one.",
        reach: Reach::Geometry,
        params: &[
            image("second", "The next shot"),
            image("third", "Optional: another shot"),
            image("fourth", "Optional: one more shot"),
            Param {
                name: "match_exposure",
                kind: Kind::Bool { default: true },
                help: "Match the brightness of each shot to the picture in the overlap",
            },
        ],
    },
    Operation {
        name: "stitch",
        title: "Stitch",
        group: "combine",
        description: "Joins another open image to this one (panoramas, side-by-side comparisons). The image grows to fit both.",
        reach: Reach::Geometry,
        params: &[
            image("other", "Image to attach"),
            choice(
                "side",
                &["right", "below", "left", "above"],
                "right",
                "Where the other image goes",
            ),
            int("overlap", 0, 30000, 0, "Overlap, pixels"),
            int(
                "offset",
                -30000,
                30000,
                0,
                "Shift along the joined edge, pixels",
            ),
            int(
                "transparency",
                0,
                100,
                0,
                "Transparency of the attached image where they overlap, %",
            ),
            Param {
                name: "background",
                kind: Kind::Color {
                    default: [255, 255, 255],
                },
                help: "Color of uncovered areas",
            },
        ],
    },
    Operation {
        name: "combine_channels",
        title: "Combine channels",
        group: "combine",
        description: "Builds a color image from three grayscale images used as channels (R,G,B or H,S,V or C,M,Y); replaces this image.",
        reach: Reach::Geometry,
        params: &[
            image("first", "Red / hue / cyan channel"),
            image("second", "Green / saturation / magenta channel"),
            image("third", "Blue / value / yellow channel"),
            choice("model", &["rgb", "hsv", "cmy"], "rgb", "Color model"),
        ],
    },
    op(
        "posterize",
        "Posterize",
        "artistic",
        "Reduces each color channel to a few flat levels, poster-like.",
        &[int("levels", 2, 64, 6, "Levels per channel")],
    ),
    op(
        "mosaic_3d",
        "3D mosaic",
        "artistic",
        "Turns the picture into raised square tiles with beveled edges.",
        &[
            int("tile", 2, 32, 10, "Tile size, pixels"),
            int("border", 0, 16, 3, "Bevel width, pixels"),
            int("relief", 1, 32, 5, "Bevel depth"),
            int("defect", 0, 16, 0, "Irregularity of the edges"),
            SEED,
        ],
    ),
    op(
        "burst",
        "Burst",
        "accidents",
        "Explodes the picture outward from the center in sharp, star-like spikes.",
        PEAKS,
    ),
    op(
        "blot",
        "Blot",
        "accidents",
        "Like burst, but with rounded, petal-like lobes.",
        PEAKS,
    ),
    op(
        "earthquake",
        "Earthquake",
        "accidents",
        "The picture collapses inward toward the center in sharp spikes.",
        PEAKS,
    ),
    op(
        "quicksands",
        "Quicksands",
        "accidents",
        "The picture collapses inward in rounded lobes, as if sinking.",
        PEAKS,
    ),
    op(
        "splash",
        "Splash",
        "accidents",
        "The picture bursts outward from its middle: smeared along uneven rays, blown out toward the edges, with droplets of color flung past the burst.",
        &[
            int(
                "size",
                1,
                200,
                60,
                "How far the burst reaches, % of the area",
            ),
            int("streaks", 0, 100, 60, "How uneven the rays are"),
            int("droplets", 0, 100, 40, "How many droplets are flung out"),
            SEED,
        ],
    ),
    op(
        "black_hole",
        "Black hole",
        "accidents",
        "A black hole in the middle of the picture: the picture bent around it as gravity bends light (turned over in a ring hugging it), swirled around it, with a bright ring of light at its edge.",
        &[
            int(
                "size",
                1,
                100,
                15,
                "Size of the black hole, % of the area's shorter side",
            ),
            int("pull", 0, 100, 60, "How strongly it bends the picture"),
            int(
                "swirl",
                0,
                100,
                50,
                "How much it turns the picture around itself",
            ),
            int(
                "ring",
                0,
                100,
                40,
                "How bright the ring of light around it is",
            ),
        ],
    ),
    // UX-244.
    op(
        "watercolor",
        "Watercolor",
        "artistic",
        "Paints the picture in watercolor, in its own colors: transparent washes over white paper (the lightest areas are the paper), keeping to the picture's edges and bleeding into each other where wet, blooms with ragged dark edges, darker where a wash dried, pigment settling in the paper's grain.",
        &[
            int(
                "size",
                0,
                40,
                0,
                "Size of the washes, pixels (0: from the picture's size)",
            ),
            int(
                "wetness",
                0,
                100,
                50,
                "How wet: bleeding between washes, and blooms",
            ),
            int(
                "edges",
                0,
                100,
                50,
                "How dark the dried edges of the washes are",
            ),
            int(
                "granulation",
                0,
                100,
                50,
                "How much pigment settles into the paper's grain",
            ),
            int("paper", 0, 100, 50, "How much the paper's texture shows"),
            SEED,
        ],
    ),
    // UX-416.
    op(
        "loose_watercolor",
        "Loose watercolor",
        "artistic",
        "Paints the picture as a loose watercolor, washed in quickly with a big brush: the detail dissolved into big shapes, broad straight drags of the brush, the pigment pooled unevenly, and pale, much of the white paper showing.",
        &[
            int(
                "size",
                0,
                40,
                0,
                "Size of the washes, pixels (0: from the picture's size)",
            ),
            int(
                "looseness",
                0,
                100,
                50,
                "How much of the detail dissolves into big shapes",
            ),
            int(
                "strokes",
                0,
                100,
                45,
                "How much the straight drags of the brush smear the washes",
            ),
            int(
                "lightness",
                0,
                100,
                35,
                "How pale: how much of the paper shows",
            ),
            SEED,
        ],
    ),
    // UX-267.
    op(
        "pastel",
        "Pastel",
        "artistic",
        "Draws the picture in soft chalk pastel: blended diagonal strokes that keep the edges, lighter softer color, the paper's grain showing through.",
        &[
            int(
                "size",
                0,
                40,
                0,
                "Width of the strokes, pixels (0: from the picture's size)",
            ),
            int(
                "detail",
                0,
                100,
                50,
                "How much of the picture's detail the chalk keeps",
            ),
            int(
                "paper",
                0,
                100,
                50,
                "How much the paper's tooth shows through the chalk",
            ),
            int(
                "strength",
                0,
                100,
                100,
                "How much of the result replaces the picture",
            ),
            SEED,
        ],
    ),
    // UX-268.
    op(
        "crayons",
        "Crayons",
        "artistic",
        "Draws the picture with wax crayons: strokes in one direction with visible hatching, flat saturated color across each stroke, dark areas gone over again at other angles, the paper showing through.",
        &[
            int(
                "size",
                0,
                40,
                0,
                "Width of the strokes, pixels (0: from the picture's size)",
            ),
            int("length", 1, 100, 40, "How long the strokes are"),
            int(
                "pressure",
                0,
                100,
                60,
                "How hard the crayon is pressed: how much wax",
            ),
            int(
                "paper",
                0,
                100,
                50,
                "How much the paper's tooth breaks up the wax",
            ),
            int("angle", -90, 90, 45, "Direction of the strokes, degrees"),
            int(
                "strength",
                0,
                100,
                100,
                "How much of the result replaces the picture",
            ),
            SEED,
        ],
    ),
    op(
        "gravity",
        "Running paint: drips",
        "artistic",
        "Paint runs downward as if the picture were wet.",
        WATER,
    ),
    op(
        "wind",
        "Running paint: wind",
        "artistic",
        "Wet paint is blown sideways.",
        WATER,
    ),
    op(
        "wash_out",
        "Running paint: wash out",
        "artistic",
        "Paint is washed away in a direction, leaving streaks.",
        WATER,
    ),
    op(
        "pixel_storm",
        "Pixel storm",
        "artistic",
        "Pixels fly off in a direction like a sandstorm.",
        &[
            int("strength", 1, 100, 16, "Distance, pixels"),
            int("variation", 0, 100, 16, "Variation, %"),
            int("involve", 1, 100, 50, "Share of pixels involved, %"),
            int("angle", -180, 180, 0, "Direction, degrees"),
            SEED,
        ],
    ),
    op(
        "patches",
        "Patches",
        "artistic",
        "Rebuilds the picture from embossed patches, like a quilt or collage.",
        &[
            int("size", 1, 128, 20, "Patch size, pixels"),
            int("angle", 0, 180, 0, "Angle, degrees"),
            int("aspect", 5, 100, 100, "Width relative to length, %"),
            int("depth", 2, 10, 3, "Emboss depth"),
            int("step", 1, 128, 10, "Distance between patches, pixels"),
            int("random", 0, 100, 100, "Randomness, %"),
            Param {
                name: "shape",
                kind: Kind::Choice {
                    options: &["elliptic", "double_elliptic", "rectangular"],
                    default: "elliptic",
                },
                help: "Patch shape",
            },
            Param {
                name: "auto_angle",
                kind: Kind::Bool { default: false },
                help: "Follow the picture's edges",
            },
            SEED,
        ],
    ),
    op(
        "texture",
        "Texture",
        "texture",
        "Overlays a surface texture: canvas, cracks, tile mosaic, quilted padding, noise or slate.",
        &[
            Param {
                name: "kind",
                kind: Kind::Choice {
                    options: &["canvas", "cracks", "mosaic", "padding", "noise", "slate"],
                    default: "canvas",
                },
                help: "Texture",
            },
            int(
                "strength",
                0,
                200,
                100,
                "Relief, % of the texture's own; 0 = none",
            ),
            int("scale", 25, 400, 100, "Size, % of the texture's own"),
            SEED,
        ],
    ),
    // UX-240.
    op(
        "pond_ripples",
        "Pond ripples",
        "distort",
        "Rings spreading on still water from the middle of the picture, seen at a slant, the picture seen as its reflection on them: moved along each ring's slope, slopes facing the light lighter, the crests glinting; calm at the very middle, fading outward.",
        &[
            int(
                "rings",
                2,
                60,
                14,
                "How many rings fit from the middle to a corner",
            ),
            int("height", 0, 100, 50, "How high the waves are"),
            int(
                "spread",
                0,
                100,
                60,
                "How far the rings reach before they fade",
            ),
            int("shine", 0, 100, 50, "How much the water catches the light"),
            int(
                "tilt",
                0,
                100,
                55,
                "How flat the water is seen: 0 from above (round rings)",
            ),
        ],
    ),
    // UX-271.
    op(
        "frost",
        "Frosted window",
        "distort",
        "The picture as seen through a window with frost on it: frost grows from the edges and corners and thins toward the middle, blurring and bending the picture and whitening it cold with feathery crystals, while the middle and strokes of a finger stay clear.",
        &[
            int("frost", 0, 100, 64, "How much frost"),
            int(
                "clear",
                0,
                100,
                30,
                "How far the middle is clear of frost (0: frost all over)",
            ),
            int(
                "wipes",
                0,
                100,
                30,
                "How many strokes of a finger have wiped the glass",
            ),
            int(
                "size",
                0,
                80,
                0,
                "Width of the crystals, pixels (0: from the picture's size)",
            ),
            int("chill", 0, 100, 60, "How cold and blue the frost is"),
            SEED,
        ],
    ),
    // UX-273.
    op(
        "rippled_glass",
        "Rippled glass",
        "distort",
        "The picture as seen through hammered, rippled glass: the glass is a field of lenses, so the picture is bent and smeared along the ripples, liquid-looking, while the surface catches the light with glints along the crests; the ripples can be drawn out into long streaks running down the glass.",
        &[
            int(
                "size",
                0,
                200,
                0,
                "Size of the ripples, pixels (0: from the picture's size)",
            ),
            int(
                "strength",
                0,
                100,
                50,
                "How far the glass bends the picture",
            ),
            int(
                "stretch",
                0,
                100,
                30,
                "How much the ripples are drawn out into streaks running down the glass (0: round)",
            ),
            int("shine", 0, 100, 40, "How much the glass catches the light"),
            SEED,
        ],
    ),
    // UX-238.
    op(
        "rain",
        "Rain",
        "distort",
        "The picture as seen through a window with rain on it: drops of many sizes, each a small lens showing the sharp picture behind it turned over, some trickled down leaving wavy trails of clear glass, the rest of the glass misted. Streams make the glass flooded: long rivulets run down it as thin clear lenses, a sheet of water smears the picture downward, and the streams bend the picture's geometry around them.",
        &[
            int("drops", 0, 100, 50, "How many drops"),
            int(
                "size",
                0,
                80,
                0,
                "Size of the large drops, pixels (0: from the picture's size)",
            ),
            int("trickles", 0, 100, 40, "How many drops have run down"),
            int(
                "mist",
                0,
                100,
                50,
                "How misted the glass is between the drops",
            ),
            // UX-270.
            int(
                "streams",
                0,
                100,
                55,
                "How many long rivulets run down the glass",
            ),
            int(
                "flood",
                0,
                100,
                50,
                "How flooded the glass is: a sheet of water that smears the picture downward",
            ),
            int(
                "warp",
                0,
                100,
                50,
                "How much the streams bend the picture's geometry around them",
            ),
            SEED,
        ],
    ),
    // UX-216: Photoshop's Filter › Distort › Glass.
    op(
        "glass",
        "Glass",
        "distort",
        "The picture as seen through textured glass, as Photoshop's Glass: frosted, glass blocks, canvas or tiny lenses, generated (frosted and blocks never repeat), the picture bent along the glass's slope.",
        &[
            int(
                "distortion",
                0,
                20,
                5,
                "How strongly the glass bends the picture",
            ),
            int("smoothness", 1, 15, 3, "How smooth the glass is"),
            choice(
                "surface",
                &["frosted", "blocks", "canvas", "tiny_lens"],
                "frosted",
                "The glass's texture",
            ),
            int("scaling", 50, 200, 100, "Size of the texture, %"),
            Param {
                name: "invert_surface",
                kind: Kind::Bool { default: false },
                help: "Hollows for bumps",
            },
            SEED,
        ],
    ),
    // UX-219: flat color, as Matisse or Tarkay.
    op(
        "flat_color",
        "Flat color",
        "artistic",
        "The picture as areas of flat color: Matisse (as his Fauvist paintings and cut-outs: few areas in bold, nearly pure colors, shadows violet and blue, no outlines), Tarkay (more areas in rich jewel tones, each held by a dark contour) Hokusai (an ukiyo-e woodblock print: muted pigments, thin ink lines, graded skies, paper grain) Lichtenstein (pop art: primaries, Ben-Day dots, thick black outlines) Mondrian (rectangles of white, grey, black and primaries in black bars) or Warhol (a silkscreen: four flat tones in bold colors, black ink off register).",
        &[
            choice(
                "style",
                &[
                    "matisse",
                    "tarkay",
                    "hokusai",
                    "lichtenstein",
                    "mondrian",
                    "warhol",
                ],
                "matisse",
                "In the style of",
            ),
            int("colors", 0, 24, 0, "How many colors (0: the style's own)"),
            int("simplify", 1, 10, 4, "How much the shapes are simplified"),
            int("outline", 0, 10, 3, "Width of the outlines (0: none)"),
            int("vivid", 0, 100, 60, "How vivid the colors are"),
            SEED,
        ],
    ),
    // UX-218: painting in the manner of the Impressionists, Seurat and
    // Van Gogh.
    op(
        "painting",
        "Painting",
        "artistic",
        "Paints the picture with brush strokes: Impressionist (as Monet: short broken dabs of shifting color in layers), Pointillist (as Seurat: dots of pure pigments that the eye mixes) Van Gogh (long swirling strokes in strong color, thick impasto) Cézanne (short parallel strokes in patches, warm lights and cool shadows) Signac (larger oblong dabs of pure pigments, like a mosaic) Munch (long rolling bands of intensified color, dark contours) or Turner (watercolor: soft washes, darker rims, granulation, golden light), the strokes following the picture's shapes, the paint's relief lit from the upper left.",
        &[
            choice(
                "style",
                &[
                    "impressionist",
                    "pointillist",
                    "van_gogh",
                    "cezanne",
                    "signac",
                    "munch",
                    "turner",
                ],
                "impressionist",
                "Painter whose way of painting is followed",
            ),
            int(
                "brush",
                0,
                64,
                0,
                "Brush size, pixels (0: from the picture's size)",
            ),
            int(
                "detail",
                0,
                100,
                50,
                "How closely the finer strokes follow the picture",
            ),
            int("relief", 0, 100, 50, "Thickness of the paint"),
            int("color", 0, 100, 50, "How vivid the paint is"),
            SEED,
        ],
    ),
    // UX-212: Photoshop's Filter › Texture › Mosaic Tiles.
    op(
        "mosaic_tiles",
        "Mosaic tiles",
        "texture",
        "Lays the picture in mosaic tiles, as Photoshop's Mosaic Tiles: squarish tiles in courses that follow the picture's edges, each the color under it, set in grout; none alike, nothing repeating.",
        &[
            int("tile_size", 2, 100, 18, "Size of the tiles, pixels"),
            int(
                "grout_width",
                1,
                15,
                2,
                "Width of the grout between them, pixels",
            ),
            int("lighten_grout", 0, 10, 9, "How light the grout is"),
            SEED,
        ],
    ),
    // UX-210: Photoshop's Filter › Texture › Craquelure.
    op(
        "craquelure",
        "Craquelure",
        "texture",
        "The crack network of old paint over the picture, as Photoshop's Craquelure: irregular cracks that never repeat around slightly raised islands of paint, with a finer network in places.",
        &[
            int(
                "crack_spacing",
                2,
                100,
                15,
                "Size of the islands between cracks, pixels",
            ),
            int("crack_depth", 0, 10, 6, "How deep and wide the cracks are"),
            int("crack_brightness", 0, 10, 9, "How light the cracks are"),
            SEED,
        ],
    ),
    // UX-320.
    op(
        "mountains",
        "Mountains",
        "fill",
        "Fills with mountains seen from above, as a shaded relief map: ranges and valleys lit from the upper left, green valleys, brown slopes, grey rock where steep, snow on the peaks, and water in the lowest ground when Sea is set.",
        &[
            int("size", 1, 100, 40, "How large the ranges are"),
            int("roughness", 0, 100, 50, "How broken the ridges are"),
            int(
                "snow",
                0,
                100,
                25,
                "How much of the land is under snow (0: none)",
            ),
            int("sea", 0, 100, 0, "How much of it is under water (0: none)"),
            int("relief", 0, 100, 50, "How strong the hill shading is"),
            choice(
                "colors",
                &["natural", "desert", "map"],
                "natural",
                "Colors: natural, desert, or the tints of a printed relief map",
            ),
            SEED,
        ],
    ),
    // UX-320.
    op(
        "water",
        "Water",
        "fill",
        "Fills with water seen from above: waves under the wind with glints of the sun, rings spreading from drops on a calm pond, or the floor of a pool under bright wavy lines of sunlight.",
        &[
            choice(
                "look",
                &["waves", "ripples", "pool"],
                "waves",
                "waves: open water; ripples: rings on a calm pond; pool: a pool's floor under the light",
            ),
            int("size", 1, 100, 35, "How large the waves are"),
            int("roughness", 0, 100, 50, "How rough the water is"),
            int(
                "wind",
                -180,
                180,
                30,
                "Where the wind blows from, degrees (waves)",
            ),
            Param {
                name: "color",
                kind: Kind::Color {
                    default: [22, 84, 128],
                },
                help: "The water's color where it is deep",
            },
            int("sky", 0, 100, 50, "How much of the sky it reflects"),
            int("glints", 0, 100, 50, "How much the sun glints on it"),
            SEED,
        ],
    ),
    // UX-320.
    op(
        "grass",
        "Grass",
        "fill",
        "Fills with grass seen from above: thousands of blades laid by the wind, each darker at its base and lighter at its tip, over the shadowed ground between them; fresh green to dry straw, with meadow flowers if asked.",
        &[
            int("length", 1, 100, 30, "How long the blades are"),
            int("density", 0, 100, 60, "How thick the grass is"),
            int(
                "wind",
                -180,
                180,
                -60,
                "Where the wind lays the blades, degrees",
            ),
            int("lean", 0, 100, 40, "How much the blades lean with it"),
            int(
                "dryness",
                0,
                100,
                15,
                "From fresh green (0) to dry straw (100)",
            ),
            int(
                "flowers",
                0,
                100,
                0,
                "How many flowers grow among it (0: a lawn)",
            ),
            SEED,
        ],
    ),
    // UX-320.
    op(
        "forest",
        "Forest",
        "fill",
        "Fills with a forest seen from above: tree crowns of varied size lit from the upper left, broadleaf crowns in leafy clumps and conifers with branches radiating from their tops, taller trees over shorter ones and shading them; in summer, autumn or winter.",
        &[
            int("size", 1, 100, 35, "How large the crowns are"),
            int("density", 0, 100, 70, "How closed the canopy is"),
            int("conifers", 0, 100, 30, "The share of conifers, %"),
            choice(
                "season",
                &["summer", "autumn", "winter"],
                "summer",
                "summer: green; autumn: turning colors; winter: bare trees and snow",
            ),
            SEED,
        ],
    ),
    // UX-320.
    op(
        "landscape",
        "Landscape",
        "fill",
        "Fills with a landscape seen from the side: ridges one behind another, paler the farther they are, mist in the valleys and pines on the near ones, under a sky at day, sunset, dusk or night, with clouds, and at night stars and the Milky Way; a lake below can mirror it all.",
        &[
            choice(
                "time",
                &["day", "sunset", "dusk", "night"],
                "sunset",
                "Time of day",
            ),
            int("ridges", 2, 8, 5, "How many ridges"),
            int("height", 0, 100, 50, "How tall the mountains are"),
            int("ruggedness", 0, 100, 50, "How jagged their ridges are"),
            int(
                "trees",
                0,
                100,
                40,
                "How much pine forest grows on the near ridges",
            ),
            int("mist", 0, 100, 40, "How much mist lies between them"),
            int("clouds", 0, 100, 30, "How much of the sky is clouded"),
            int(
                "stars",
                0,
                100,
                60,
                "How starry the night is, with the Milky Way",
            ),
            int(
                "lake",
                0,
                100,
                0,
                "How much of the bottom is a lake mirroring it (0: none)",
            ),
            SEED,
        ],
    ),
    // UX-320.
    op(
        "dunes",
        "Sand dunes",
        "fill",
        "Fills with sand dunes seen from above: long gentle slopes up to sharp crests across the wind, steep shaded faces beyond them, small wind ripples on the slopes, under a low sun; golden, pale or red sand.",
        &[
            int("size", 1, 100, 40, "How far apart the dunes are"),
            int("wind", -180, 180, 20, "Where the wind blows from, degrees"),
            int("wander", 0, 100, 50, "How much the crests bend and break"),
            int(
                "ripples",
                0,
                100,
                50,
                "How strong the small wind ripples are",
            ),
            choice(
                "sand",
                &["golden", "pale", "red"],
                "golden",
                "The sand's color",
            ),
            SEED,
        ],
    ),
    Operation {
        name: "fill_texture",
        title: "Fill with textured color",
        group: "fill",
        description: "Fills with a color modulated by a natural pattern: fluctuated (grain), fractured (random grain cells), eroded, fractal clouds or complex fractal.",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "method",
                kind: Kind::Choice {
                    options: &[
                        "fluctuated",
                        "fractured",
                        "eroded",
                        "fractal",
                        "complex_fractal",
                    ],
                    default: "fractal",
                },
                help: "Pattern",
            },
            Param {
                name: "color",
                kind: Kind::Color {
                    default: [128, 128, 128],
                },
                help: "Color",
            },
            int("depth", 1, 100, 50, "Strength of the pattern, %"),
            SEED,
        ],
    },
    Operation {
        name: "gradient",
        title: "Gradient",
        group: "fill",
        description: "Fills with a smooth transition between two colors.",
        reach: Reach::Pixels,
        params: &[
            GRADIENT_KIND,
            Param {
                name: "from",
                kind: Kind::Color { default: [0, 0, 0] },
                help: "Start color (bottom, left or center)",
            },
            Param {
                name: "to",
                kind: Kind::Color {
                    default: [255, 255, 255],
                },
                help: "End color",
            },
            int(
                "angle",
                0,
                359,
                45,
                "Direction for `angle`, degrees counter-clockwise from the right",
            ),
            SEED,
        ],
    },
    op(
        "rainbow",
        "Rainbow",
        "fill",
        "Fills with the spectrum of colors, in any gradient shape.",
        &[
            GRADIENT_KIND,
            int("paleness", 1, 180, 90, "Higher = paler, pastel colors"),
            int("angle", 0, 359, 45, "Direction for `angle`, degrees"),
            SEED,
        ],
    ),
    op(
        "oil_paint",
        "Oil paint",
        "artistic",
        "Repaints the picture in oil, respecting its edges: paint flattened into patches that stretch along the shapes and never run over an edge, bristle streaks following the shapes, and raised paint lit from the upper left.",
        &[
            int(
                "size",
                0,
                40,
                0,
                "Brush size, pixels (0: from the picture's size)",
            ),
            int(
                "bristles",
                0,
                100,
                50,
                "How strong the bristle streaks are, %",
            ),
            int("relief", 0, 100, 50, "How raised the paint looks, %"),
            SEED,
        ],
    ),
    // UX-349.
    op(
        "stroke_paint",
        "Stroke painting",
        "artistic",
        "Paints the picture with curved brush strokes: first very broad ones, then smaller and smaller ones only where the canvas still differs from the picture. Strokes run along the edges and stop at them, so the details are painted with the small brushes, and the open areas with the broad ones. Every stroke is its own, with its own width, taper, wavering edges and bristles, and the paint has a raised, lit surface.",
        &[
            int(
                "largest",
                0,
                60,
                0,
                "Radius of the broadest brush, pixels (0: from the picture's size)",
            ),
            int("smallest", 1, 12, 2, "Radius of the smallest brush, pixels"),
            int(
                "detail",
                0,
                100,
                50,
                "How closely the paint follows the picture: higher paints more, smaller strokes, %",
            ),
            int("length", 1, 40, 10, "The longest stroke, in brush radii"),
            int(
                "curvature",
                0,
                100,
                50,
                "How much strokes bend to follow the edges, %",
            ),
            int(
                "jitter",
                0,
                100,
                15,
                "How much each stroke's color varies, %",
            ),
            int(
                "variation",
                0,
                100,
                60,
                "How much strokes differ from each other in width, length, bend, taper and bristles, %",
            ),
            int(
                "relief",
                0,
                100,
                60,
                "How raised the paint looks: its bristles and the edges of the strokes, %",
            ),
            SEED,
        ],
    ),
    op(
        "gouache",
        "Gouache",
        "artistic",
        "Repaints the picture in gouache, respecting its edges: opaque, matte paint in flat areas that keep to the picture's edges, a little chalky, strokes showing in the color and a faint paper grain.",
        &[
            int(
                "size",
                0,
                40,
                0,
                "Brush size, pixels (0: from the picture's size)",
            ),
            int("strokes", 0, 100, 50, "How visible the strokes are, %"),
            int(
                "flatness",
                0,
                100,
                50,
                "How far the tones are gathered into flat areas, %",
            ),
            SEED,
        ],
    ),
    // UX-417.
    op(
        "soft_paint",
        "Soft paint",
        "artistic",
        "Repaints the picture as a soft digital painting: larger patches of paint that keep to the picture's edges, blended smoothly inside, faint strokes along the shapes, and a light haze.",
        &[
            int(
                "size",
                0,
                40,
                0,
                "Brush size, pixels (0: from the picture's size)",
            ),
            int(
                "smoothness",
                0,
                100,
                70,
                "How smoothly the paint is blended inside a patch",
            ),
            int("strokes", 0, 100, 35, "How visible the strokes are, %"),
            int(
                "haze",
                0,
                100,
                40,
                "How much haze: lifted darks, quieter colors, glowing lights",
            ),
            SEED,
        ],
    ),
    op(
        "graphic_pen",
        "Graphic pen",
        "artistic",
        "Turns the picture into a pen-hatched engraving, in black and white or in an 8-color look.",
        &[
            Param {
                name: "ink",
                kind: Kind::Choice {
                    options: &["black_and_white", "color"],
                    default: "black_and_white",
                },
                help: "Ink",
            },
            int("angle", 0, 180, 45, "Stroke angle, degrees"),
            int("stroke_length", 1, 64, 16, "Stroke length, pixels"),
            int(
                "threshold",
                0,
                255,
                128,
                "Darkness above which strokes are drawn",
            ),
            int("seed", 0, 1 << 30, 1234, "Random seed"),
        ],
    ),
    op(
        "hand_drawing",
        "Hand drawing",
        "artistic",
        "Draws the picture by hand in colored pencil: its edges as wavering lines in the colors of what they bound, light hatching in the dark parts, on a paper tinted with the picture's colors.",
        &[
            int(
                "size",
                2,
                15,
                3,
                "How coarse the drawing is: line width and detail",
            ),
            int(
                "lines",
                0,
                100,
                55,
                "How many lines: more takes in fainter edges",
            ),
            int(
                "color",
                0,
                100,
                70,
                "Pencil color: 0 graphite gray, 100 the picture's own colors",
            ),
            int(
                "wash",
                0,
                100,
                40,
                "How much of the picture's colors tint the paper",
            ),
            int("shading", 0, 100, 25, "Pencil hatching in the dark parts"),
            int("wobble", 0, 100, 40, "How much the hand wavers"),
            SEED,
        ],
    ),
    op(
        "vitrage",
        "Vitrage",
        "artistic",
        "The picture as a stained-glass window: pieces of glass in the picture's colors, made bolder, lit from behind and streaked, held by dark lead lines.",
        &[
            int("size", 4, 150, 32, "The pieces' size, pixels"),
            int(
                "detail",
                0,
                100,
                50,
                "Finer pieces and thinner lead where the picture has small details",
            ),
            int("lead", 0, 100, 35, "How thick the lead lines are (0: none)"),
            int("color", 0, 100, 60, "How bold the colors are"),
            int(
                "light",
                0,
                100,
                50,
                "Light shining through the middle of each piece",
            ),
            int("texture", 0, 100, 40, "How streaked the glass is"),
            SEED,
        ],
    ),
    op(
        "relief",
        "Relief",
        "artistic",
        "Gray relief, as if the picture were pressed into clay.",
        &[int("contrast", 0, 32, 16, "Depth"), CELL],
    ),
    op(
        "color_relief",
        "Color relief",
        "artistic",
        "Relief that keeps the picture's colors.",
        &[int("contrast", 0, 32, 16, "Depth"), CELL],
    ),
    Operation {
        name: "hot_wax",
        title: "Hot wax",
        group: "artistic",
        description: "Coats the picture in wax of a color: each pixel is mixed with the color by coating percent, then darkened along the picture's edges, where the wax gathers.",
        reach: Reach::Pixels,
        params: &[
            int("coating", 0, 100, 50, "How much of the wax color, %"),
            Param {
                name: "color",
                kind: Kind::Color { default: [0, 0, 0] },
                help: "Wax color",
            },
        ],
    },
    Operation {
        name: "page_curl",
        title: "Page curl",
        group: "artistic",
        description: "Curls a corner of the picture (or selection) like a page being turned.",
        reach: Reach::Pixels,
        params: &[
            int("amount", 1, 99, 25, "How far the page is curled, %"),
            Param {
                name: "corner",
                kind: Kind::Choice {
                    options: CURLS,
                    default: "bottom_right_from_top",
                },
                help: "Which corner curls, and from which side",
            },
            Param {
                name: "background",
                kind: Kind::Color {
                    default: [255, 255, 255],
                },
                help: "Color revealed under the curl",
            },
        ],
    },
    op(
        "random_deform",
        "Random deformation",
        "distort",
        "Organic random distortion: excitation (jelly-like wobble), erosion (ragged, eaten edges) or ripples (water surface).",
        &[
            choice(
                "kind",
                &["excitation", "erosion", "ripples"],
                "excitation",
                "Kind",
            ),
            int(
                "grain",
                0,
                64,
                0,
                "Grain size, pixels; 0 = the kind's default (8, 7 or 32)",
            ),
            int("depth", 1, 100, 50, "Strength, %"),
            int("seed", 0, 1 << 30, 12456, "Random seed"),
        ],
    ),
    op(
        "pure_deform",
        "Pure deformation",
        "distort",
        "Geometric distortion of the selection: whirl, wave, concave or convex lens.",
        &[
            choice(
                "style",
                &["whirl", "wave", "concave", "convex"],
                "whirl",
                "Style",
            ),
            choice(
                "direction",
                &[
                    "auto",
                    "clockwise",
                    "counterclockwise",
                    "horizontal",
                    "vertical",
                    "radial",
                ],
                "auto",
                "Whirl: clockwise/counterclockwise; others: horizontal/vertical/radial; auto picks clockwise or radial",
            ),
            int("distortion", 1, 50, 10, "Strength"),
            int("size", 1, 50, 10, "Size of waves or of the whirl"),
        ],
    ),
    op(
        "distort",
        "Distort",
        "distort",
        "Moves the corners of the selection: skew (sideways), perspective (narrow one side) or free.",
        &[
            choice("style", &["free", "skew", "perspective"], "free", "Style"),
            int("top_left_x", -1000, 1000, 0, SHIFT),
            int("top_left_y", -1000, 1000, 0, SHIFT),
            int("top_right_x", -1000, 1000, 0, SHIFT),
            int("top_right_y", -1000, 1000, 0, SHIFT),
            int("bottom_right_x", -1000, 1000, 0, SHIFT),
            int("bottom_right_y", -1000, 1000, 0, SHIFT),
            int("bottom_left_x", -1000, 1000, 0, SHIFT),
            int("bottom_left_y", -1000, 1000, 0, SHIFT),
        ],
    ),
    Operation {
        name: "rotate_selection",
        title: "Rotate area",
        group: "distort",
        description: "Rotates the selected area in place around its center (the image keeps its size).",
        reach: Reach::Pixels,
        params: &[Param {
            name: "degrees",
            kind: Kind::Float {
                min: -360.0,
                max: 360.0,
                default: 15.0,
            },
            help: "Angle, counter-clockwise",
        }],
    },
    op(
        "hue_saturation",
        "Hue / saturation",
        "adjust",
        "Shifts hues around the color wheel and changes saturation, contrast and brightness. Defaults change nothing. Contrast spreads tones away from mid-gray above 50 and pulls them toward it below 50 (0 is flat gray).",
        &[
            int("hue_shift", 0, 359, 0, "Hue rotation, degrees"),
            int(
                "saturation",
                -255,
                255,
                0,
                "Saturation at the same lightness; -255 = gray, 255 = fully saturated, about ±60 is a moderate change",
            ),
            int("contrast", 0, 100, 50, "Contrast; 50 = unchanged"),
            int("brightness", -255, 255, 0, "Brightness"),
        ],
    ),
    op(
        "smart_tune",
        "Smart tune",
        "adjust",
        "Corrects the picture in one step, by its kind: Auto levels, colors or contrast from the picture's own tones, or a scene (light or heavy shadow, inside with flash or in a room, daylight bright or cloudy, faded) with a tone curve made for it.",
        &[choice(
            "type",
            &[
                "auto_levels",
                "auto_colors",
                "auto_contrast",
                "light_shadow",
                "inside_flash",
                "inside_room",
                "heavy_shadow",
                "daylight_bright",
                "faded",
                "daylight_cloudy",
            ],
            "auto_levels",
            "What kind of picture, or which automatic correction",
        )],
    ),
    Operation {
        name: "colorize",
        title: "Monochrome",
        group: "adjust",
        description: "Tints the picture with one color, like a duotone or sepia print (try #704214 for sepia).",
        reach: Reach::Pixels,
        params: &[Param {
            name: "color",
            kind: Kind::Color {
                default: [112, 66, 20],
            },
            help: "Tint color",
        }],
    },
    Operation {
        name: "emboss",
        title: "Emboss",
        group: "filters",
        description: "Relief look lit from a direction, on a flat color.",
        reach: Reach::Pixels,
        params: &[
            int(
                "angle",
                0,
                359,
                135,
                "Light direction, degrees counter-clockwise from the right",
            ),
            Param {
                name: "color",
                kind: Kind::Color {
                    default: [128, 128, 128],
                },
                help: "Background color",
            },
        ],
    },
    op(
        "harmonic_smooth",
        "Harmonic smoothing",
        "enhance",
        "Smooths with a harmonic mean: removes bright specks and noise while keeping dark detail.",
        &[CELL],
    ),
    op(
        "true_despeckle",
        "True despeckle",
        "enhance",
        "Replaces isolated outlier pixels (dust, noise, speckles) by their neighbors' average; leaves edges alone.",
        &[
            int(
                "gap",
                0,
                100,
                30,
                "How far (levels) a pixel must differ from its neighbors to count as a speck",
            ),
            int(
                "degree",
                0,
                100,
                35,
                "Max % of the window allowed on the same side; higher = more aggressive",
            ),
            CELL,
        ],
    ),
    op(
        "unsharp_mask",
        "Unsharp mask",
        "filters",
        "Classic sharpening: adds back the difference between each pixel and a blurred copy, so edges get crisper. Amount is how much is added (100 doubles the edge contrast), Radius how wide the blur is (about 1 pixel for a photo), Threshold leaves flat areas, and the noise in them, alone. preset mild or strong: a fixed gentle or strong sharpening (the other settings are not used).",
        &[
            Param {
                name: "preset",
                kind: Kind::Choice {
                    options: &["custom", "mild", "strong"],
                    default: "custom",
                },
                help: "custom: amount, radius and threshold; mild or strong: fixed sharpening",
            },
            int("amount", 0, 300, 80, "Amount, %"),
            Param {
                name: "radius",
                kind: Kind::Float {
                    min: 0.3,
                    max: 10.0,
                    default: 1.0,
                },
                help: "Radius of the blur, pixels",
            },
            int(
                "threshold",
                0,
                255,
                0,
                "Levels of lightness an edge must differ by to be sharpened; 0 sharpens everything",
            ),
        ],
    ),
    op(
        "local_contrast",
        "Local contrast",
        "enhance",
        "Stretches the brightness range within each window: brings out texture and detail in flat, hazy images.",
        &[
            int(
                "contrast",
                0,
                32,
                4,
                "Strength; above 8 colors start to shift",
            ),
            int(
                "size",
                3,
                63,
                31,
                "Window size in pixels; small windows exaggerate texture",
            ),
        ],
    ),
    op(
        "local_decontrast",
        "Local decontrast",
        "enhance",
        "Pulls local extremes toward the local mean: softens harsh local contrast, wrinkles and grain.",
        &[
            int(
                "gap",
                0,
                100,
                10,
                "Band around the local mean left untouched, levels",
            ),
            int("degree", 0, 100, 50, "How much of the excess is removed, %"),
            CELL5,
        ],
    ),
    Operation {
        name: "custom_filter",
        title: "Custom filter",
        group: "enhance",
        description: "A predefined 5x5 convolution: smoothing, sharpening, directional emboss (compass directions) or Laplace edge detection.",
        reach: Reach::Pixels,
        params: &[Param {
            name: "preset",
            kind: Kind::Choice {
                options: PRESETS,
                default: "sharp_1",
            },
            help: "Filter",
        }],
    },
    op(
        "sharpsmooth",
        "Sharpsmooth",
        "enhance",
        "Edge-preserving smoothing (sigma filter) plus a contrast boost: cleans noise, keeps outlines crisp.",
        &[
            int(
                "gap",
                0,
                255,
                70,
                "Neighbors within this many levels are averaged",
            ),
            int("contrast", 0, 100, 20, "Contrast boost, %"),
            CELL5,
        ],
    ),
    op(
        "sigma_filter",
        "Sigma filter",
        "enhance",
        "Edge-preserving smoothing: averages only neighbors of similar brightness.",
        &[
            int(
                "gap",
                0,
                255,
                32,
                "Neighbors within this many levels are averaged",
            ),
            CELL,
        ],
    ),
    op(
        "smartsharp",
        "Smartsharp",
        "enhance",
        "Adaptive sharpening that leaves flat areas (skin, sky) alone and sharpens edges.",
        &[
            // UX-89: defaults that visibly sharpen a soft photo
            // (40 and 8 changed nothing) and still leave
            // flat, lightly noisy areas alone.
            int("contrast", 0, 100, 70, "Sharpening strength"),
            int("degree", 0, 100, 50, "Adaptivity, %"),
            int("gap", 0, 100, 2, "Noise threshold, levels"),
            CELL,
        ],
    ),
    op(
        "demoire",
        "Demoire",
        "enhance",
        "Removes moire and halftone dots from scanned printed pictures.",
        &[int("percent", 0, 100, 50, "Strength, %"), CELL5],
    ),
    op(
        "shadows_up",
        "Shadows up",
        "enhance",
        "Brightens and sharpens dark areas without touching highlights.",
        &[
            int("percent", 0, 99, 50, "Strength, %"),
            int(
                "shadow",
                0,
                255,
                96,
                "Brightness below which pixels count as shadow",
            ),
            CELL5,
        ],
    ),
    Operation {
        name: "deinterlace",
        title: "De-interlace",
        group: "enhance",
        description: "Fixes video frame captures whose even and odd lines are shifted against each other.",
        reach: Reach::Pixels,
        params: &[
            int("size", 1, 64, 8, "Search window, pixels"),
            int("shift", 0, 64, 4, "Largest shift to look for, pixels"),
            Param {
                name: "rows",
                kind: Kind::Choice {
                    options: &["even", "odd", "both"],
                    default: "even",
                },
                help: "Which lines to correct",
            },
        ],
    },
    Operation {
        name: "skin_makeup",
        title: "Skin makeup",
        group: "enhance",
        description: "Smooths and tones skin in portraits, leaving everything not colored like the picked skin color alone.",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "skin",
                kind: Kind::Color {
                    default: [192, 128, 128],
                },
                help: "Skin color to work on",
            },
            int("smoothing", 1, 10, 8, "Smoothing strength"),
            int("luminance", -50, 50, 0, "Brighter or darker skin"),
            int("saturation", -50, 50, 0, "More or less colorful skin, %"),
            int("redness", -50, 50, 0, "Redder or less red skin"),
        ],
    },
    // UX-301: small portrait retouches, on the selection.
    op(
        "whiten_teeth",
        "Whiten teeth",
        "enhance",
        "Whitens teeth: pulls the yellow out and lifts the lightness, sparing red lips and gums and the dark between teeth. Select the teeth first (an operation works on the selection).",
        &[
            int("whiten", 0, 100, 60, "How much yellow to take out, %"),
            int("brighten", 0, 100, 30, "How much lighter, %"),
        ],
    ),
    op(
        "brighten_eyes",
        "Brighten eyes",
        "enhance",
        "Brightens the whites of the eyes, taking a little color out of them, and adds local contrast to the iris and lashes, leaving the dark pupil alone. Select the eyes first (an operation works on the selection).",
        &[
            int("brighten", 0, 100, 50, "How much lighter the whites, %"),
            int(
                "detail",
                0,
                100,
                30,
                "Local contrast of the iris and lashes, %",
            ),
        ],
    ),
    // UX-206: Dust cleaner.
    op(
        "dust_cleaner",
        "Dust cleaner",
        "enhance",
        "Removes dust from a scan: specks darker (or lighter) than what is around them by more than Gap are replaced by the median of their neighborhood; a large dark or light area is left alone. Needs an area at least 30 pixels each way.",
        &[
            choice(
                "dust",
                &["dark", "light"],
                "light",
                "Dark specks (dust on a print or slide) or light ones (dust on a negative)",
            ),
            int(
                "gap",
                1,
                50,
                17,
                "How much darker or lighter than around it a speck must be",
            ),
            int(
                "strength",
                1,
                10,
                4,
                "How far around a speck the repair looks",
            ),
        ],
    ),
    // UX-207: Scratch removal.
    op(
        "scratch_removal",
        "Scratch removal",
        "enhance",
        "Removes scratches from a scanned print, slide or negative: thin lines in any direction, lighter or darker than the picture (brightness scratches) or bluish or yellowish (color scratches), filled in from the clean pixels beside them. Needs an area at least 30 pixels each way.",
        &[
            choice(
                "scanned_from",
                &["negative", "positive"],
                "negative",
                "A negative (its scratches are light) or a print or slide (dark)",
            ),
            choice(
                "scratches",
                &["brightness", "color", "both"],
                "brightness",
                "Which scratches to remove",
            ),
        ],
    ),
    op(
        "reel_scratches",
        "Remove reel scratches",
        "enhance",
        "Removes long thin scratches that run across a scanned film frame, horizontally or vertically, by filling them in from the rows beside them. Needs an area at least 64 pixels each way.",
        &[
            Param {
                name: "negative",
                kind: Kind::Bool { default: true },
                help: "Scanned from a negative (light scratches); off for a print or positive (dark scratches)",
            },
            choice(
                "direction",
                &["horizontal", "vertical"],
                "horizontal",
                "Which way the scratches run",
            ),
        ],
    ),
    op(
        "focus",
        "Focus",
        "effects",
        "Sharpens (negative) or blurs (positive) the whole area evenly.",
        &[int(
            "focus",
            -255,
            255,
            -64,
            "Negative sharpens, positive blurs",
        )],
    ),
    // UX-358.
    op(
        "halftone",
        "Halftone",
        "effects",
        "Turns the picture into the dots (or lines) of a printing screen: the darker a spot, the bigger the dot. Mono is one black screen; CMYK prints cyan, magenta, yellow and black, each on its own angle, as in print, the look of a comic or a newspaper.",
        &[
            choice(
                "mode",
                &["cmyk", "mono"],
                "cmyk",
                "Four inks, or one black screen",
            ),
            choice(
                "shape",
                &["round", "line"],
                "round",
                "Dots, or lines that thicken",
            ),
            int("size", 2, 120, 10, "The distance between dots, pixels"),
            int("angle", 0, 90, 15, "The screen's angle, degrees"),
        ],
    ),
    op(
        "dither",
        "Dither",
        "effects",
        "Reduces the picture to a few colors and makes the missing tones by patterns of the colors that are left, as on old computers and games. Floyd-Steinberg and Atkinson spread the error to neighbors (Atkinson is lighter and harder, as on early Macs); ordered uses a fixed pattern. Pixel makes the dither's pixels big.",
        &[
            choice(
                "palette",
                &[
                    "black_and_white",
                    "four_grays",
                    "sixteen_grays",
                    "rgb_8",
                    "game_boy",
                    "cga",
                ],
                "black_and_white",
                "The colors to use",
            ),
            choice(
                "method",
                &["floyd_steinberg", "atkinson", "ordered"],
                "floyd_steinberg",
                "How the missing tones are made",
            ),
            int(
                "pixel",
                1,
                32,
                2,
                "The size of a dither pixel, pixels (1: the picture's own)",
            ),
        ],
    ),
    op(
        "vhs",
        "VHS",
        "effects",
        "The look of a worn videotape: colors that smear sideways, scanlines, noise, lines that waver, and torn tracking bands. The seed draws the wavering and the bands.",
        &[
            int("scanlines", 0, 100, 55, "How dark the scanlines are, %"),
            int("bleed", 0, 100, 45, "How far the colors smear sideways, %"),
            int("noise", 0, 100, 30, "How much noise, %"),
            int(
                "wobble",
                0,
                100,
                40,
                "How much each line wavers sideways, %",
            ),
            int(
                "tracking",
                0,
                100,
                25,
                "How much of the picture is torn by tracking bands, %",
            ),
            SEED,
        ],
    ),
    // UX-356.
    op(
        "solarize",
        "Solarize",
        "effects",
        "Folds the tones above a threshold back down, as when a print is exposed to light during development: light areas turn dark and the picture takes on a metallic, surreal look.",
        &[
            int("threshold", 1, 99, 50, "Tones above this fold back, %"),
            int("strength", 0, 100, 100, "How much of the effect, %"),
        ],
    ),
    op(
        "kaleidoscope",
        "Kaleidoscope",
        "effects",
        "Cuts the picture into wedges round a center and mirrors one of them all the way round, as in a kaleidoscope.",
        &[
            int("segments", 2, 48, 6, "How many wedges"),
            int("angle", -180, 180, 0, "The turn of the pattern, degrees"),
            int(
                "center_x",
                0,
                100,
                50,
                "The center: from the left, % of the width",
            ),
            int(
                "center_y",
                0,
                100,
                50,
                "The center: from the top, % of the height",
            ),
            int(
                "zoom",
                10,
                800,
                100,
                "How much of the picture the wedge shows: more shows less of it, larger, %",
            ),
        ],
    ),
    op(
        "glitch",
        "Glitch",
        "effects",
        "The look of a broken signal: the red and blue channels pulled apart (RGB split) and, in glitch mode, bands of the picture shoved sideways. The seed draws the bands.",
        &[
            choice(
                "mode",
                &["glitch", "split"],
                "glitch",
                "Glitch (channels pulled apart and bands shoved) or Split (RGB split: channels only)",
            ),
            int(
                "shift",
                0,
                100,
                8,
                "How far the red and blue channels are pulled apart, pixels",
            ),
            int(
                "angle",
                -90,
                90,
                0,
                "The direction they are pulled in, degrees (0: sideways)",
            ),
            int("bands", 0, 60, 14, "How many bands are shoved (glitch)"),
            int(
                "amount",
                0,
                100,
                40,
                "How far the bands go, % of the width (glitch)",
            ),
            SEED,
        ],
    ),
    op(
        "pixel_sort",
        "Pixel sort",
        "effects",
        "Sorts runs of pixels by brightness along rows or columns, so the picture streams: only pixels with a brightness between Low and High are sorted, each run on its own.",
        &[
            choice(
                "direction",
                &["horizontal", "vertical"],
                "horizontal",
                "Sort along rows or down columns",
            ),
            int(
                "low",
                0,
                100,
                20,
                "Only pixels brighter than this are sorted, %",
            ),
            int(
                "high",
                0,
                100,
                92,
                "Only pixels darker than this are sorted, %",
            ),
            Param {
                name: "light_first",
                kind: Kind::Bool { default: false },
                help: "Light pixels first (dark first by default)",
            },
        ],
    ),
    // UX-357.
    op(
        "chromatic_aberration",
        "Remove chromatic aberration",
        "filters",
        "Takes out the colored fringes a lens leaves along edges: the red and blue channels are rescaled to line up with the green (found by itself, or set by hand), and the purple and green fringes that remain at strong edges are pulled toward gray.",
        &[
            Param {
                name: "auto",
                kind: Kind::Bool { default: true },
                help: "Find the size error of the red and the blue by itself",
            },
            int(
                "red",
                -100,
                100,
                0,
                "Rescaling added to the red, hundredths of a percent",
            ),
            int(
                "blue",
                -100,
                100,
                0,
                "Rescaling added to the blue, hundredths of a percent",
            ),
            int(
                "defringe",
                0,
                100,
                40,
                "How much of the purple and green fringes is taken out, %",
            ),
        ],
    ),
    // UX-355.
    op(
        "lens_flare",
        "Lens flare",
        "effects",
        "Lays the glare of a bright light into the lens over the picture: a hot glow at a point, rays, and ghosts of the light along the line through the middle of the picture. Round, hexagon (the aperture's blades) or anamorphic (a long horizontal streak). It only adds light.",
        &[
            choice(
                "kind",
                &["round", "hexagon", "anamorphic"],
                "hexagon",
                "The look of the flare",
            ),
            int(
                "x",
                0,
                100,
                72,
                "The light's place: from the left, % of the width",
            ),
            int(
                "y",
                0,
                100,
                22,
                "The light's place: from the top, % of the height",
            ),
            int("brightness", 1, 300, 100, "How bright, %"),
            int("size", 1, 100, 30, "How big, % of the shorter side"),
        ],
    ),
    op(
        "sun_rays",
        "Sun rays",
        "effects",
        "Streams the picture's bright areas away from a point, as light does through a gap in clouds or leaves: shafts of light that reach into the picture, warm or cool.",
        &[
            int(
                "x",
                0,
                100,
                70,
                "The light's place: from the left, % of the width",
            ),
            int(
                "y",
                0,
                100,
                15,
                "The light's place: from the top, % of the height",
            ),
            int(
                "length",
                1,
                100,
                75,
                "How far the rays reach toward the point, % of the way",
            ),
            int("strength", 1, 300, 110, "How strong, %"),
            int(
                "threshold",
                0,
                99,
                45,
                "Only what is brighter than this makes rays, %",
            ),
            int(
                "warmth",
                -100,
                100,
                35,
                "The rays' color: cool (negative) to warm (positive)",
            ),
        ],
    ),
    op(
        "light_leaks",
        "Light leaks",
        "effects",
        "Warm or colored light that has got into the film, in blotches along a side or all around, as on old film photos. It only adds light. The seed draws the blotches.",
        &[
            choice(
                "style",
                &["warm", "sunset", "cool", "rainbow"],
                "warm",
                "The colors of the light",
            ),
            choice(
                "side",
                &["left", "right", "top", "bottom", "around"],
                "left",
                "Where the light gets in",
            ),
            int("strength", 1, 200, 110, "How strong, %"),
            int(
                "size",
                1,
                100,
                55,
                "How far into the picture, % of the shorter side",
            ),
            SEED,
        ],
    ),
    op(
        "fog",
        "Fog",
        "effects",
        "Lays a haze over the picture, thickest at the bottom, the middle, the top or all over, in banks that the seed draws: mist over a field, fog in the valley, a hazy day.",
        &[
            choice(
                "place",
                &["bottom", "middle", "top", "everywhere"],
                "bottom",
                "Where the fog is thickest",
            ),
            choice(
                "color",
                &["white", "cool", "warm", "gray"],
                "white",
                "The fog's color",
            ),
            int("density", 1, 100, 75, "How thick, %"),
            int(
                "reach",
                1,
                100,
                60,
                "How far from its place it reaches, % of the height",
            ),
            int("banks", 0, 100, 55, "How much it lies in banks, %"),
            SEED,
        ],
    ),
    // UX-354.
    op(
        "deblur",
        "Deblur",
        "filters",
        "Undoes a blur of a known kind: the streak of a camera that moved (its length and direction) or a soft blur (its size), by deconvolution of the lightness; the colors follow. Strength sets how hard it works, and Noise how much it holds back so noise and rings do not grow.",
        &[
            choice(
                "kind",
                &["motion", "gaussian"],
                "motion",
                "A streak (the camera moved) or a soft blur",
            ),
            int(
                "size",
                1,
                60,
                8,
                "The streak's length, or the soft blur's size, pixels",
            ),
            int(
                "angle",
                -90,
                90,
                0,
                "The streak's direction, degrees (0: horizontal)",
            ),
            int(
                "strength",
                1,
                100,
                40,
                "How hard it works: more brings back more detail, and more noise, %",
            ),
            int(
                "noise",
                0,
                100,
                30,
                "How much it holds back for noise and rings, %",
            ),
        ],
    ),
    op(
        "high_pass",
        "High pass",
        "filters",
        "Keeps what changes quickly: the picture minus its blur. Sharpen lays it over the picture as an overlay blend, which strengthens edges without clipping shadows and highlights; Detail gives it alone around mid-gray, to use as a layer; Low gives the blur itself, the other half of a frequency separation.",
        &[
            int(
                "radius",
                1,
                100,
                8,
                "The blur's radius, pixels: detail finer than this is kept",
            ),
            int("amount", 1, 300, 100, "How strong the detail is, %"),
            choice(
                "mode",
                &["sharpen", "detail", "low"],
                "sharpen",
                "Sharpen the picture, the detail alone, or the blur alone",
            ),
            Param {
                name: "lightness_only",
                kind: Kind::Bool { default: true },
                help: "Sharpen the lightness only, so colors do not shift",
            },
        ],
    ),
    // UX-353.
    op(
        "tilt_shift",
        "Tilt-shift",
        "filters",
        "Keeps a band across the picture sharp and blurs it more and more away from the band, so a landscape looks like a miniature; adds a little saturation and contrast for the look. The band has an angle, a place, a width, and a transition.",
        &[
            int(
                "angle",
                -90,
                90,
                0,
                "The sharp band's angle, degrees (0: horizontal)",
            ),
            int(
                "center_x",
                0,
                100,
                50,
                "A point on the band: from the left, % of the width",
            ),
            int(
                "center_y",
                0,
                100,
                50,
                "A point on the band: from the top, % of the height",
            ),
            int(
                "focus",
                0,
                100,
                25,
                "The sharp band's width, % of the shorter side",
            ),
            int(
                "transition",
                1,
                100,
                40,
                "How gradually the blur grows away from the band, % of the shorter side",
            ),
            int("amount", 1, 100, 24, "The strongest blur, pixels"),
            int("pop", 0, 100, 25, "Saturation and contrast added, %"),
        ],
    ),
    op(
        "radial_blur",
        "Radial blur",
        "filters",
        "Blurs around a center: spin turns the picture around it, zoom streaks it along the lines to it, as with a zoom during the exposure. A circle around the center stays sharp.",
        &[
            choice(
                "method",
                &["spin", "zoom"],
                "spin",
                "Spin (around the center) or zoom (along the lines to it)",
            ),
            int("amount", 1, 100, 30, "How strong, %"),
            int(
                "center_x",
                0,
                100,
                50,
                "The center: from the left, % of the width",
            ),
            int(
                "center_y",
                0,
                100,
                50,
                "The center: from the top, % of the height",
            ),
            int(
                "clear",
                0,
                100,
                10,
                "The sharp circle around the center, % of the shorter side",
            ),
        ],
    ),
    op(
        "soft_focus",
        "Soft focus",
        "effects",
        "Focus that changes from the center of the selection to its edges: e.g. sharp face, dreamy blurred surroundings.",
        &[
            int(
                "inner",
                -255,
                255,
                0,
                "At the center: negative sharpens, positive blurs",
            ),
            int(
                "outer",
                -255,
                255,
                128,
                "At the edges: negative sharpens, positive blurs",
            ),
        ],
    ),
    Operation {
        name: "wind_out",
        title: "Wind out",
        group: "effects",
        description: "Smears the picture sideways as if blown away by wind, fading into a color.",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "fade",
                kind: Kind::Choice {
                    options: &["picture", "color"],
                    default: "picture",
                },
                help: "What it fades into: the picture's own average color, or a color you choose",
            },
            Param {
                name: "color",
                kind: Kind::Color { default: [0, 0, 0] },
                help: "color: Color it fades into",
            },
            int("phase", 0, 100, 50, "How far it is blown, %"),
        ],
    },
    op(
        "strokes",
        "Strokes",
        "effects",
        "Re-draws the picture with short brush strokes along similar colors.",
        &[int(
            "tolerance",
            0,
            255,
            32,
            "Color tolerance of a stroke, levels",
        )],
    ),
    op(
        "engrave",
        "Engrave",
        "effects",
        "The picture as a line engraving, as on a banknote or an old book plate: parallel lines that bend with its forms, swelling in the darks and thinning to nothing in the lights, crossed by a second set in the deepest shadows, printed in an ink on paper.",
        &[
            int("spacing", 1, 100, 25, "How far apart the lines are"),
            int("angle", -90, 90, 30, "The lines' direction, degrees"),
            int(
                "bend",
                0,
                100,
                50,
                "How much the lines bend with the picture's forms",
            ),
            int("hatching", 0, 100, 50, "Cross-hatching in the darks"),
            int(
                "lightness",
                0,
                255,
                10,
                "Lightens the picture before it is engraved",
            ),
            choice(
                "ink",
                &["black", "sepia", "green", "blue"],
                "black",
                "black, sepia, banknote green or security blue",
            ),
        ],
    ),
    op(
        "note_paper",
        "Note paper",
        "effects",
        "Posterized drawing on grainy, embossed paper.",
        &[
            int("levels", 2, 32, 2, "Number of tones"),
            int("relief", 0, 16, 4, "Paper relief"),
            int("grain", 0, 32, 8, "Paper grain"),
            int("seed", 0, 1 << 30, 1, "Random seed"),
        ],
    ),
];

/// Runs an effects operation; `None` if `op` isn't one.
pub fn run(op: &Operation, p: &Args, src: &Image, roi: Rect) -> Option<Result<Image, String>> {
    Some((|| -> Result<Image, String> {
        let cell = |name: &str| -> Result<usize, String> { Ok(p.int(name)? as usize) };
        Ok(match op.name {
            "harmonic_smooth" => {
                let s = cell("size")?;
                a::harmonic_smoothing(
                    src,
                    roi,
                    &a::HarmonicSmoothingParams {
                        cell_x: s,
                        cell_y: s,
                        legacy_precision: false,
                    },
                )
            }
            "true_despeckle" => {
                let s = cell("size")?;
                let q = a::TrueDespeckleParams {
                    gap: p.int("gap")? as u32,
                    degree: p.int("degree")? as u32,
                    cell_x: s,
                    cell_y: s,
                };
                a::true_despeckle(src, roi, &q)
            }
            "unsharp_mask" => a::unsharp_gaussian(
                src,
                roi,
                p.int("amount")? as f32 / 100.0,
                p.float("radius")? as f32,
                p.int("threshold")? as u8,
            ),
            "local_contrast" => {
                let s = cell("size")?;
                a::local_contrast(
                    src,
                    roi,
                    &a::LocalContrastParams {
                        contrast: p.int("contrast")? as u32,
                        cell_x: s,
                        cell_y: s,
                    },
                )
            }
            "local_decontrast" => {
                let s = cell("size")?;
                let q = a::LocalDecontrastParams {
                    gap: p.int("gap")? as u32,
                    degree: p.int("degree")? as u32,
                    cell_x: s,
                    cell_y: s,
                };
                a::local_decontrast(src, roi, &q)
            }
            "custom_filter" => {
                let name = p.choice("preset")?;
                let i = PRESETS.iter().position(|x| *x == name).unwrap_or(0);
                a::custom_filter(src, roi, &a::CustomFilterPreset::ALL[i].params())
            }
            "sharpsmooth" => {
                let s = cell("size")?;
                let q = b::sharpsmooth::SharpsmoothParams {
                    gap: p.int("gap")? as i32,
                    contrast: p.int("contrast")? as i32,
                    cell_x: s,
                    cell_y: s,
                };
                b::sharpsmooth::sharpsmooth(src, roi, &q)
            }
            "sigma_filter" => {
                let s = cell("size")?;
                b::sigma_filter::sigma_filter(
                    src,
                    roi,
                    &b::sigma_filter::SigmaFilterParams {
                        gap: p.int("gap")? as i32,
                        cell_x: s,
                        cell_y: s,
                    },
                )
            }
            "smartsharp" => {
                let s = cell("size")?;
                let q = b::smartsharp::SmartsharpParams {
                    contrast: p.int("contrast")? as i32,
                    degree: p.int("degree")? as i32,
                    gap: p.int("gap")? as i32,
                    cell_x: s,
                    cell_y: s,
                };
                b::smartsharp::smartsharp(src, roi, &q)
            }
            "demoire" => {
                let s = cell("size")?;
                b::demoire::demoire(
                    src,
                    roi,
                    &b::demoire::DemoireParams {
                        percent: p.int("percent")? as u32,
                        cell_x: s,
                        cell_y: s,
                    },
                )
            }
            "shadows_up" => {
                let s = cell("size")?;
                let q = b::shadows_up::ShadowsUpParams {
                    percent: p.int("percent")? as u32,
                    shadow: p.int("shadow")? as u32,
                    cell_x: s,
                    cell_y: s,
                };
                b::shadows_up::shadows_up(src, roi, &q)
            }
            "deinterlace" => {
                use b::deinterlace::{DeinterlaceParams, DeinterlaceRows};
                let rows = match p.choice("rows")? {
                    "odd" => DeinterlaceRows::Odd,
                    "both" => DeinterlaceRows::Both,
                    _ => DeinterlaceRows::Even,
                };
                let q = DeinterlaceParams {
                    size: p.int("size")? as usize,
                    shift: p.int("shift")? as usize,
                    rows,
                };
                b::deinterlace::deinterlace(src, roi, &q)
            }
            "dust_cleaner" => {
                return b::dust::dust_cleaner(
                    src,
                    roi,
                    p.choice("dust")? == "dark",
                    p.int("gap")? as i32,
                    p.int("strength")? as i32,
                );
            }
            "scratch_removal" => {
                use b::scratches::Kind;
                let kind = match p.choice("scratches")? {
                    "color" => Kind::Color,
                    "both" => Kind::Both,
                    _ => Kind::Brightness,
                };
                return b::scratches::remove_scratches(src, roi, p.choice("scanned_from")? == "positive", kind);
            }
            "reel_scratches" => {
                let vertical = p.choice("direction")? == "vertical";
                return b::reel_scratches::reel_scratches(
                    src,
                    roi,
                    p.boolean("negative")?,
                    vertical,
                );
            }
            "whiten_teeth" => b::teeth_eyes::whiten_teeth(
                src,
                roi,
                p.int("whiten")? as i32,
                p.int("brighten")? as i32,
            ),
            "brighten_eyes" => b::teeth_eyes::brighten_eyes(
                src,
                roi,
                p.int("brighten")? as i32,
                p.int("detail")? as i32,
            ),
            "skin_makeup" => {
                let q = b::skin_makeup::SkinParams {
                    skin: p.color("skin")?,
                    smoothing: p.int("smoothing")? as i32,
                    luminance: p.int("luminance")? as i32,
                    saturation: p.int("saturation")? as i32,
                    redness: p.int("redness")? as i32,
                };
                b::skin_makeup::skin_makeup(src, roi, &q)
            }
            "hue_saturation" => {
                // UX-147: the hue shift, contrast and brightness are
                // the TV tune's; saturation keeps lightness, as Photoshop's
                // does (an HSV saturation would turn red white).
                let q = t::sttune::TvParams {
                    hue_shift: p.int("hue_shift")? as i32,
                    saturation: 0,
                    contrast: p.int("contrast")? as i32,
                    brightness: p.int("brightness")? as i32,
                };
                let out = t::sttune::tv_control(src, roi, &q);
                let sat = p.int("saturation")? as f32 / 255.0;
                crate::ops::develop::chroma::hsl_saturation(&out, roi, sat)
            }
            "smart_tune" => {
                use t::smart_tune::Kind;
                let kind = match p.choice("type")? {
                    "auto_colors" => Kind::AutoColors,
                    "auto_contrast" => Kind::AutoContrast,
                    "light_shadow" => Kind::LightShadow,
                    "inside_flash" => Kind::InsideFlash,
                    "inside_room" => Kind::InsideRoom,
                    "heavy_shadow" => Kind::HeavyShadow,
                    "daylight_bright" => Kind::DaylightBright,
                    "faded" => Kind::Faded,
                    "daylight_cloudy" => Kind::DaylightCloudy,
                    _ => Kind::AutoLevels,
                };
                t::smart_tune::smart_tune(src, roi, kind)
            }
            "colorize" => t::colorize::colorize(
                src,
                roi,
                &t::colorize::ColorizeParams {
                    color: p.color("color")?,
                },
            ),
            "emboss" => {
                let q = t::linear::EmbossParams {
                    angle: p.int("angle")? as i32,
                    color: p.color("color")?,
                    ..Default::default()
                };
                t::linear::emboss(src, roi, &q)
            }
            "random_deform" => {
                let kind = match p.choice("kind")? {
                    "erosion" => d::random::RandomType::Erosion,
                    "ripples" => d::random::RandomType::Ripples,
                    _ => d::random::RandomType::Excitation,
                };
                let mut q = d::random::RandomParams::defaults_for(kind);
                let g = p.int("grain")? as i32;
                if g > 0 {
                    let g = g.min(kind.max_grain());
                    (q.grain_x, q.grain_y) = (g, g);
                }
                q.depth = p.int("depth")? as i32;
                q.seed = p.int("seed")? as u32;
                d::random::random_deform(src, roi, &q)
            }
            "pure_deform" => {
                use d::pure::{PureDirection as D, PureStyle as S};
                let style = match p.choice("style")? {
                    "wave" => S::Wave,
                    "concave" => S::Concave,
                    "convex" => S::Convex,
                    _ => S::Whirl,
                };
                let direction = match (p.choice("direction")?, style) {
                    ("clockwise", _) => D::Clockwise,
                    ("counterclockwise", _) => D::CounterClockwise,
                    ("horizontal", _) => D::Horizontal,
                    ("vertical", _) => D::Vertical,
                    ("radial", _) => D::Radial,
                    (_, S::Whirl) => D::Clockwise,
                    _ => D::Radial,
                };
                let q = d::pure::PureParams {
                    style,
                    direction,
                    distortion: p.int("distortion")? as u32,
                    size: p.int("size")? as u32,
                    interpolate: true,
                };
                d::pure::pure_deform(src, roi, &q)
            }
            "distort" => {
                use d::distort::DistortStyle as S;
                let style = match p.choice("style")? {
                    "skew" => S::Skew,
                    "perspective" => S::Perspective,
                    _ => S::Free,
                };
                let c = |k: &str| -> Result<(i32, i32), String> {
                    Ok((
                        p.int(&format!("{k}_x"))? as i32,
                        p.int(&format!("{k}_y"))? as i32,
                    ))
                };
                let q = d::distort::DistortParams {
                    style,
                    shifts: [
                        c("top_left")?,
                        c("top_right")?,
                        c("bottom_right")?,
                        c("bottom_left")?,
                    ],
                    ..Default::default()
                };
                d::distort::distort(src, roi, &q)
            }
            "rotate_selection" => {
                // The area rotation turns clockwise for positive angles.
                let deg = (-p.float("degrees")?).rem_euclid(360.0);
                d::rotate::rotate_area(
                    src,
                    roi,
                    &d::rotate::RotateAreaParams {
                        angle: deg,
                        interpolate: true,
                    },
                )
            }
            // UX-232.
            "oil_paint" => crate::ops::oil_paint::oil_paint(
                src,
                roi,
                &crate::ops::oil_paint::Params {
                    size: p.int("size")? as u32,
                    bristles: p.int("bristles")? as u32,
                    relief: p.int("relief")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-349.
            "stroke_paint" => crate::ops::stroke_paint::stroke_paint(
                src,
                roi,
                &crate::ops::stroke_paint::Params {
                    largest: p.int("largest")? as u32,
                    smallest: p.int("smallest")? as u32,
                    detail: p.int("detail")? as u32,
                    length: p.int("length")? as u32,
                    curvature: p.int("curvature")? as u32,
                    jitter: p.int("jitter")? as u32,
                    variation: p.int("variation")? as u32,
                    relief: p.int("relief")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-233.
            // UX-417.
            "soft_paint" => crate::ops::oil_paint::soft_paint(
                src,
                roi,
                &crate::ops::oil_paint::SoftParams {
                    size: p.int("size")? as u32,
                    smoothness: p.int("smoothness")? as u32,
                    strokes: p.int("strokes")? as u32,
                    haze: p.int("haze")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "gouache" => crate::ops::oil_paint::gouache(
                src,
                roi,
                &crate::ops::oil_paint::GouacheParams {
                    size: p.int("size")? as u32,
                    strokes: p.int("strokes")? as u32,
                    flatness: p.int("flatness")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "vitrage" => crate::ops::vitrage::vitrage(
                src,
                roi,
                &crate::ops::vitrage::Params {
                    size: p.int("size")? as u32,
                    detail: p.int("detail")? as u32,
                    lead: p.int("lead")? as u32,
                    color: p.int("color")? as u32,
                    light: p.int("light")? as u32,
                    texture: p.int("texture")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "hand_drawing" => crate::ops::pencil::hand_drawing(
                src,
                roi,
                &crate::ops::pencil::Params {
                    size: p.int("size")? as u32,
                    lines: p.int("lines")? as u32,
                    color: p.int("color")? as u32,
                    wash: p.int("wash")? as u32,
                    shading: p.int("shading")? as u32,
                    wobble: p.int("wobble")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "graphic_pen" => {
                let bw = p.choice("ink")? == "black_and_white";
                let q = pt::graphic_pen::GraphicPenParams {
                    channel: if bw {
                        pt::graphic_pen::PenChannel::Value
                    } else {
                        pt::graphic_pen::PenChannel::Rgb
                    },
                    angle: p.int("angle")? as i32,
                    stroke_length: p.int("stroke_length")? as i32,
                    threshold: p.int("threshold")? as i32,
                    seed: p.int("seed")? as u32,
                    ..Default::default()
                };
                if bw {
                    // On a gray picture the Value channel gives pure black and white.
                    let mut gray = src.clone();
                    for px in &mut gray.px {
                        let l = ((px[0] as u32 * 299 + px[1] as u32 * 587 + px[2] as u32 * 114)
                            / 1000) as u8;
                        *px = [l; 3];
                    }
                    let mut out = pt::graphic_pen::graphic_pen(&gray, roi, &q);
                    // Outside the area keeps the original colors.
                    for y in 0..src.h {
                        for x in 0..src.w {
                            if !roi.contains(x, y) {
                                out.set(x, y, src.get(x, y));
                            }
                        }
                    }
                    out
                } else {
                    pt::graphic_pen::graphic_pen(src, roi, &q)
                }
            }
            "relief" | "color_relief" => {
                let s = cell("size")?;
                let c = p.int("contrast")? as i32;
                if op.name == "relief" {
                    pt::relief::relief(
                        src,
                        roi,
                        &pt::relief::ReliefParams {
                            contrast: c,
                            cell_x: s,
                            cell_y: s,
                        },
                    )
                } else {
                    pt::relief::color_relief(
                        src,
                        roi,
                        &pt::relief::ColorReliefParams {
                            contrast: c,
                            cell_x: s,
                            cell_y: s,
                        },
                    )
                }
            }
            "hot_wax" => pt::hot_wax::hot_wax(src, roi, p.int("coating")? as u32, p.color("color")?),
            "page_curl" => {
                let corner = p.choice("corner")?;
                let i = CURLS.iter().position(|c| *c == corner).unwrap_or(7);
                let q = pt::page_curl::PageCurlParams {
                    phase: p.int("amount")? as u32,
                    direction: pt::page_curl::CurlDirection::ALL[i],
                    background: p.color("background")?,
                };
                pt::page_curl::page_curl(src, roi, &q)
            }
            "posterize" => {
                let l = p.int("levels")? as u32;
                ac::posterize::posterize(
                    src,
                    roi,
                    &ac::posterize::PosterizeParams { levels: [l; 3] },
                )
            }
            "mosaic_3d" => {
                let t = p.int("tile")? as u32;
                let border = (p.int("border")? as u32).min(t / 2);
                let q = ac::mosaic3d::Mosaic3dParams {
                    cell_x: t,
                    cell_y: t,
                    border,
                    defect: (p.int("defect")? as u32).min(border),
                    relief: p.int("relief")? as u32,
                    seed: p.int("seed")? as u32,
                };
                ac::mosaic3d::mosaic3d(src, roi, &q)
            }
            "burst" | "blot" | "earthquake" | "quicksands" => {
                let max = if matches!(op.name, "earthquake" | "quicksands") {
                    100
                } else {
                    200
                };
                let q = ac::accid::PeaksParams {
                    maximum: (p.int("maximum")? as u32).min(max),
                    dispersion: p.int("dispersion")? as u32,
                    peaks: p.int("peaks")? as u32,
                    interpolate: true,
                    seed: p.int("seed")? as u32,
                };
                match op.name {
                    "burst" => ac::accid::burst(src, roi, &q),
                    "blot" => ac::accid::blot(src, roi, &q),
                    "earthquake" => ac::accid::earthquake(src, roi, &q),
                    _ => ac::accid::quicksands(src, roi, &q),
                }
            }
            // UX-239.
            "splash" => ac::splash::splash(
                src,
                roi,
                &ac::splash::Params {
                    size: p.int("size")? as u32,
                    streaks: p.int("streaks")? as u32,
                    droplets: p.int("droplets")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "black_hole" => ac::black_hole::black_hole(
                src,
                roi,
                &ac::black_hole::Params {
                    size: p.int("size")? as u32,
                    pull: p.int("pull")? as u32,
                    swirl: p.int("swirl")? as u32,
                    glow: p.int("ring")? as u32,
                },
            ),
            "gravity" | "wind" | "wash_out" => {
                let strength = p.int("strength")? as i32;
                let q = ac::wash::WaterPaintParams {
                    density: p.int("density")? as i32,
                    density_var: p.int("density_var")? as i32,
                    strength: if op.name == "gravity" {
                        strength
                    } else {
                        strength.max(1)
                    },
                    strength_var: p.int("strength_var")? as i32,
                    angle: p.int("angle")? as i32,
                    interpolate: true,
                    seed: p.int("seed")? as u32,
                };
                match op.name {
                    "gravity" => ac::wash::gravity(src, roi, &q),
                    "wind" => ac::wash::wind(
                        src,
                        roi,
                        &ac::wash::WindParams {
                            base: q,
                            toward_left: p.boolean("toward_left")?,
                        },
                    ),
                    _ => ac::wash::wash_out(src, roi, &q),
                }
            }
            "pixel_storm" => {
                let q = ac::wash::PixelStormParams {
                    strength: p.int("strength")? as i32,
                    var: p.int("variation")? as i32,
                    involve: p.int("involve")? as i32,
                    angle: p.int("angle")? as i32,
                    interpolate: true,
                    seed: p.int("seed")? as u32,
                };
                ac::wash::pixel_storm(src, roi, &q)
            }
            "patches" => {
                use ac::patches::PatchShape as S;
                let step = p.int("step")? as u32;
                let q = ac::patches::PatchesParams {
                    size: p.int("size")? as u32,
                    angle: p.int("angle")? as u32,
                    aspect: p.int("aspect")? as u32,
                    depth: p.int("depth")? as u32,
                    step_x: step,
                    step_y: step,
                    random: p.int("random")? as u32,
                    shape: match p.choice("shape")? {
                        "double_elliptic" => S::DoubleElliptic,
                        "rectangular" => S::Rectangular,
                        _ => S::Elliptic,
                    },
                    auto_angle: p.boolean("auto_angle")?,
                    seed: p.int("seed")? as u32,
                };
                ac::patches::patches(src, roi, &q)
            }
            // UX-240.
            "pond_ripples" => crate::ops::ripples::ripples(
                src,
                roi,
                &crate::ops::ripples::Params {
                    rings: p.int("rings")? as u32,
                    height: p.int("height")? as u32,
                    spread: p.int("spread")? as u32,
                    shine: p.int("shine")? as u32,
                    tilt: p.int("tilt")? as u32,
                },
            ),
            // UX-244.
            "watercolor" => crate::ops::watercolor::watercolor(
                src,
                roi,
                &crate::ops::watercolor::Params {
                    size: p.int("size")? as u32,
                    wetness: p.int("wetness")? as u32,
                    edges: p.int("edges")? as u32,
                    granulation: p.int("granulation")? as u32,
                    paper: p.int("paper")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-416.
            "loose_watercolor" => crate::ops::watercolor::loose_watercolor(
                src,
                roi,
                &crate::ops::watercolor::LooseParams {
                    size: p.int("size")? as u32,
                    looseness: p.int("looseness")? as u32,
                    strokes: p.int("strokes")? as u32,
                    lightness: p.int("lightness")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-267.
            "pastel" => crate::ops::chalk::pastel(
                src,
                roi,
                &crate::ops::chalk::PastelParams {
                    size: p.int("size")? as u32,
                    detail: p.int("detail")? as u32,
                    paper: p.int("paper")? as u32,
                    strength: p.int("strength")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-268.
            "crayons" => crate::ops::chalk::crayons(
                src,
                roi,
                &crate::ops::chalk::CrayonParams {
                    size: p.int("size")? as u32,
                    length: p.int("length")? as u32,
                    pressure: p.int("pressure")? as u32,
                    paper: p.int("paper")? as u32,
                    angle: p.int("angle")? as i32,
                    strength: p.int("strength")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-271.
            "frost" => crate::ops::frost::frost(
                src,
                roi,
                &crate::ops::frost::Params {
                    frost: p.int("frost")? as u32,
                    clear: p.int("clear")? as u32,
                    wipes: p.int("wipes")? as u32,
                    size: p.int("size")? as u32,
                    chill: p.int("chill")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-273.
            "rippled_glass" => crate::ops::rippled_glass::rippled_glass(
                src,
                roi,
                &crate::ops::rippled_glass::Params {
                    size: p.int("size")? as u32,
                    strength: p.int("strength")? as u32,
                    stretch: p.int("stretch")? as u32,
                    shine: p.int("shine")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-238.
            "rain" => crate::ops::rain::rain(
                src,
                roi,
                &crate::ops::rain::Params {
                    drops: p.int("drops")? as u32,
                    size: p.int("size")? as u32,
                    trickles: p.int("trickles")? as u32,
                    mist: p.int("mist")? as u32,
                    streams: p.int("streams")? as u32,
                    flood: p.int("flood")? as u32,
                    warp: p.int("warp")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "glass" => {
                use tf::glass::{Params, Texture};
                tf::glass::glass(
                    src,
                    roi,
                    &Params {
                        distortion: p.int("distortion")? as u32,
                        smoothness: p.int("smoothness")? as u32,
                        texture: match p.choice("surface")? {
                            "blocks" => Texture::Blocks,
                            "canvas" => Texture::Canvas,
                            "tiny_lens" => Texture::TinyLens,
                            _ => Texture::Frosted,
                        },
                        scaling: p.int("scaling")? as u32,
                        invert: p.boolean("invert_surface")?,
                        seed: p.int("seed")? as u32,
                    },
                )
            }
            "flat_color" => {
                use crate::ops::flat_color::{Params, Style};
                crate::ops::flat_color::flat_color(
                    src,
                    roi,
                    &Params {
                        style: match p.choice("style")? {
                            "tarkay" => Style::Tarkay,
                            "hokusai" => Style::Hokusai,
                            "lichtenstein" => Style::Lichtenstein,
                            "mondrian" => Style::Mondrian,
                            "warhol" => Style::Warhol,
                            _ => Style::Matisse,
                        },
                        colors: p.int("colors")? as u32,
                        simplify: p.int("simplify")? as u32,
                        outline: p.int("outline")? as u32,
                        vivid: p.int("vivid")? as u32,
                        seed: p.int("seed")? as u32,
                    },
                )
            }
            "painting" => {
                use crate::ops::painting::{Params, Style};
                crate::ops::painting::paint(
                    src,
                    roi,
                    &Params {
                        style: match p.choice("style")? {
                            "pointillist" => Style::Pointillist,
                            "van_gogh" => Style::VanGogh,
                            "cezanne" => Style::Cezanne,
                            "signac" => Style::Signac,
                            "munch" => Style::Munch,
                            "turner" => Style::Turner,
                            _ => Style::Impressionist,
                        },
                        brush: p.int("brush")? as u32,
                        detail: p.int("detail")? as u32,
                        relief: p.int("relief")? as u32,
                        color: p.int("color")? as u32,
                        seed: p.int("seed")? as u32,
                    },
                )
            }
            "mosaic_tiles" => tf::mosaic_tiles::mosaic_tiles(
                src,
                roi,
                &tf::mosaic_tiles::Params {
                    tile: p.int("tile_size")? as u32,
                    grout: p.int("grout_width")? as u32,
                    lighten: p.int("lighten_grout")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "craquelure" => tf::craquelure::craquelure(
                src,
                roi,
                &tf::craquelure::Params {
                    spacing: p.int("crack_spacing")? as u32,
                    depth: p.int("crack_depth")? as u32,
                    brightness: p.int("crack_brightness")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "texture" => {
                use tf::bmp::{BuiltinTexture as B, builtin};
                use tf::texture as tx;
                // Strength scales the relief the texture adds; scale its
                // size; both in percent of the kind's own (UX-52).
                let (strength, scale, seed) = (
                    p.int("strength")?,
                    p.int("scale")? as i32,
                    p.int("seed")? as u32,
                );
                if strength == 0 {
                    return Ok(src.clone());
                }
                let of = |own: i32| ((own * scale + 50) / 100).max(1);
                let textured = match p.choice("kind")? {
                    // UX-212: generated mosaic, not a repeated tile.
                    "mosaic" => tf::mosaic_tiles::mosaic_tiles(
                        src,
                        roi,
                        &tf::mosaic_tiles::Params {
                            tile: of(12).clamp(2, 100) as u32,
                            seed,
                            ..Default::default()
                        },
                    ),
                    // UX-210: generated craquelure, not a repeated tile.
                    "cracks" => tf::craquelure::craquelure(
                        src,
                        roi,
                        &tf::craquelure::Params {
                            spacing: of(15).clamp(2, 100) as u32,
                            seed,
                            ..Default::default()
                        },
                    ),
                    "noise" => {
                        let own = tx::NoiseTextureParams::default();
                        let grain = of(own.grain_x).min(16);
                        tx::noise(
                            src,
                            roi,
                            &tx::NoiseTextureParams {
                                seed,
                                grain_x: grain,
                                grain_y: grain,
                                ..own
                            },
                        )
                    }
                    // UX-234: "eroded" is the old name.
                    "slate" | "eroded" => {
                        // The size sets the grain directly (the degrees of
                        // the erosion table are not ordered by size).
                        let own = tx::ErodedTextureParams::default();
                        let (gx, gy) = crate::ops::fx::texture_fill::strand::erosion_grains(own.scale);
                        tx::eroded(
                            src,
                            roi,
                            &tx::ErodedTextureParams {
                                seed,
                                // Finer than its own: grains of the field;
                                // larger: the field enlarged.
                                grains: (scale < 100).then(|| (of(gx), of(gy))),
                                zoom: (scale as f32 / 100.0).max(1.0),
                                ..own
                            },
                        )
                    }
                    kind => {
                        let (tile, own) = match kind {
                            "cracks" => (B::Cracks, tx::BitmapTextureParams::cracks_default()),
                            "mosaic" => (B::Mosaic, tx::BitmapTextureParams::mosaic_default()),
                            "padding" => (B::Padding, tx::BitmapTextureParams::padding_default()),
                            _ => (B::Canvas, tx::BitmapTextureParams::canvas_default()),
                        };
                        let tile = builtin(tile);
                        let tile = crate::ops::transform::resize(
                            &tile,
                            of(tile.w as i32) as usize,
                            of(tile.h as i32) as usize,
                        );
                        let q = tx::BitmapTextureParams {
                            grain_x: of(own.grain_x),
                            grain_y: of(own.grain_y),
                            seed,
                            ..own
                        };
                        tx::bitmap_texture(src, roi, &tile, &q)
                    }
                };
                if strength == 100 {
                    return Ok(textured);
                }
                let mut out = textured;
                for (o, s) in out.px.iter_mut().zip(&src.px) {
                    for c in 0..3 {
                        let d = (o[c] as i64 - s[c] as i64) * strength / 100;
                        o[c] = (s[c] as i64 + d).clamp(0, 255) as u8;
                    }
                }
                out
            }
            "mountains" => crate::ops::nature::mountains(
                src,
                roi,
                &crate::ops::nature::Mountains {
                    size: p.int("size")? as u32,
                    roughness: p.int("roughness")? as u32,
                    snow: p.int("snow")? as u32,
                    sea: p.int("sea")? as u32,
                    relief: p.int("relief")? as u32,
                    palette: match p.choice("colors")? {
                        "desert" => crate::ops::nature::Palette::Desert,
                        "map" => crate::ops::nature::Palette::Map,
                        _ => crate::ops::nature::Palette::Natural,
                    },
                    seed: p.int("seed")? as u32,
                },
            ),
            "water" => crate::ops::nature::water(
                src,
                roi,
                &crate::ops::nature::Water {
                    look: match p.choice("look")? {
                        "ripples" => crate::ops::nature::WaterLook::Ripples,
                        "pool" => crate::ops::nature::WaterLook::Pool,
                        _ => crate::ops::nature::WaterLook::Waves,
                    },
                    size: p.int("size")? as u32,
                    roughness: p.int("roughness")? as u32,
                    wind: p.int("wind")? as i32,
                    color: p.color("color")?,
                    sky: p.int("sky")? as u32,
                    glints: p.int("glints")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "grass" => crate::ops::nature::grass(
                src,
                roi,
                &crate::ops::nature::Grass {
                    length: p.int("length")? as u32,
                    density: p.int("density")? as u32,
                    wind: p.int("wind")? as i32,
                    lean: p.int("lean")? as u32,
                    dryness: p.int("dryness")? as u32,
                    flowers: p.int("flowers")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "forest" => crate::ops::nature::forest(
                src,
                roi,
                &crate::ops::nature::Forest {
                    size: p.int("size")? as u32,
                    density: p.int("density")? as u32,
                    conifers: p.int("conifers")? as u32,
                    season: match p.choice("season")? {
                        "autumn" => crate::ops::nature::Season::Autumn,
                        "winter" => crate::ops::nature::Season::Winter,
                        _ => crate::ops::nature::Season::Summer,
                    },
                    seed: p.int("seed")? as u32,
                },
            ),
            "landscape" => crate::ops::nature::landscape(
                src,
                roi,
                &crate::ops::nature::Landscape {
                    ridges: p.int("ridges")? as u32,
                    height: p.int("height")? as u32,
                    ruggedness: p.int("ruggedness")? as u32,
                    trees: p.int("trees")? as u32,
                    mist: p.int("mist")? as u32,
                    lake: p.int("lake")? as u32,
                    clouds: p.int("clouds")? as u32,
                    stars: p.int("stars")? as u32,
                    time: match p.choice("time")? {
                        "day" => crate::ops::nature::TimeOfDay::Day,
                        "dusk" => crate::ops::nature::TimeOfDay::Dusk,
                        "night" => crate::ops::nature::TimeOfDay::Night,
                        _ => crate::ops::nature::TimeOfDay::Sunset,
                    },
                    seed: p.int("seed")? as u32,
                },
            ),
            "dunes" => crate::ops::nature::dunes(
                src,
                roi,
                &crate::ops::nature::Dunes {
                    size: p.int("size")? as u32,
                    wind: p.int("wind")? as i32,
                    wander: p.int("wander")? as u32,
                    ripples: p.int("ripples")? as u32,
                    sand: match p.choice("sand")? {
                        "pale" => crate::ops::nature::Sand::Pale,
                        "red" => crate::ops::nature::Sand::Red,
                        _ => crate::ops::nature::Sand::Golden,
                    },
                    seed: p.int("seed")? as u32,
                },
            ),
            "fill_texture" => {
                use tf::fill::ColorMethod as M;
                let depth = p.int("depth")? as i32;
                let q = tf::fill::ColorFillParams {
                    method: match p.choice("method")? {
                        "fluctuated" => M::Fluctuated,
                        // UX-231: "factured" is accepted as a misspelling.
                        "fractured" | "factured" => M::Fractured,
                        "eroded" => M::Eroded,
                        "complex_fractal" => M::ComplexFractal,
                        _ => M::Fractal,
                    },
                    color: p.color("color")?,
                    fluctuated_depth: depth,
                    fractured_depth: depth,
                    eroded_depth: depth,
                    fractal_depth: depth,
                    seed: p.int("seed")? as u32,
                    ..Default::default()
                };
                tf::fill::color_fill(src, roi, &q)
            }
            "gradient" | "rainbow" => {
                use tf::fill::GradientKind as G;
                let dir = p.choice("direction")?;
                let kind = match dir {
                    "horizontal" => G::Horizontal,
                    "radial" | "elliptic" => G::Radial,
                    "angle" => G::Free,
                    "fractal" => G::Fractal,
                    _ => G::Vertical,
                };
                let (angle, elliptic, seed) = (
                    p.int("angle")? as i32 * 100,
                    dir == "elliptic",
                    p.int("seed")? as u32,
                );
                // UX-96: the straight and radial gradients are dithered,
                // so a gentle ramp does not band; the angled and fractal
                // ones are drawn undithered.
                if op.name == "gradient" && matches!(dir, "vertical" | "horizontal" | "radial" | "elliptic") {
                    use crate::ops::fill::{GradientKind as K, RadialShape};
                    let k = match dir {
                        "horizontal" => K::Horizontal,
                        "radial" => K::Radial(RadialShape::Diagonal),
                        "elliptic" => K::Radial(RadialShape::Ellipse),
                        _ => K::Vertical,
                    };
                    return Ok(crate::ops::fill::gradient_dithered(
                        src,
                        roi,
                        k,
                        p.color("from")?,
                        p.color("to")?,
                    ));
                }
                if op.name == "gradient" {
                    let q = tf::fill::GradientParams {
                        kind,
                        first: p.color("from")?,
                        second: p.color("to")?,
                        angle,
                        elliptic,
                        seed,
                    };
                    tf::fill::gradient_fill(src, roi, &q)
                } else {
                    let q = tf::fill::RainbowParams {
                        kind,
                        pureness: p.int("paleness")? as i32,
                        angle,
                        elliptic,
                        seed,
                    };
                    tf::fill::rainbow_fill(src, roi, &q)
                }
            }
            "curves" => {
                // Pixtorium's curves: monotone cubic (no overshoot), and a
                // luminosity channel; the older spline stays in t::sttune.
                let pts: Vec<(f32, f32)> = p.points("points")?.iter().map(|v| (v[0] as f32, v[1] as f32)).collect();
                let ch = match p.choice("channel")? {
                    "all" => crate::ops::develop::tone::Channel::Rgb,
                    c => crate::ops::develop::tone::Channel::parse(c),
                };
                crate::ops::develop::tone::curves(src, roi, ch, &pts, p.boolean("smooth")?)
            }
            "warp" => {
                let (gx, gy) = (p.int("grid_x")? as u32, p.int("grid_y")? as u32);
                let mut nodes = d::warp::default_nodes(gx, gy, roi.w, roi.h);
                for m in p.points("moves")? {
                    let (x, y) = (m[0] - roi.x as f64, m[1] - roi.y as f64);
                    let nearest = nodes
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| {
                            let da = (a.0 - x).powi(2) + (a.1 - y).powi(2);
                            let db = (b.0 - x).powi(2) + (b.1 - y).powi(2);
                            da.total_cmp(&db)
                        })
                        .map(|(i, _)| i);
                    if let Some(i) = nearest {
                        nodes[i].0 += m[2];
                        nodes[i].1 += m[3];
                    }
                }
                let q = d::warp::WarpParams { grid_x: gx, grid_y: gy, nodes, ..Default::default() };
                d::warp::warp(src, roi, &q)
            }
            "liquify" => {
                let pushes: Vec<[f64; 4]> = p.points("pushes")?.iter().map(|v| [v[0], v[1], v[2], v[3]]).collect();
                let strokes: Vec<[f64; 5]> = p.points("strokes")?.iter().map(|v| [v[0], v[1], v[2], v[3], v[4]]).collect();
                crate::ops::develop::geometry::liquify_strokes(src, roi, &pushes, &strokes, p.int("size")? as f32, p.int("pressure")? as f32 / 100.0)
            }
            "rubber" => {
                let q = d::rubber::RubberParams {
                    from: (p.int("from_x")? as f64, p.int("from_y")? as f64),
                    to: (p.int("to_x")? as f64, p.int("to_y")? as f64),
                    shape: if p.choice("shape")? == "ellipse" { d::rubber::RubberShape::Ellipse } else { d::rubber::RubberShape::Rectangle },
                    interpolate: true,
                };
                d::rubber::rubber(src, roi, &q)
            }
            "custom_deform" => {
                use d::custom::CustomDirection as C;
                let mut pts: Vec<(f64, f64)> = p.points("profile")?.iter().map(|v| (v[0].clamp(0.0, 255.0), v[1].clamp(-128.0, 127.0))).collect();
                pts.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut curve = [0i8; d::custom::CURVE_LEN];
                if !pts.is_empty() {
                    for (i, c) in curve.iter_mut().enumerate() {
                        let x = i as f64;
                        let v = match pts.iter().position(|q| q.0 >= x) {
                            None => pts[pts.len() - 1].1,
                            Some(0) => pts[0].1,
                            Some(k) => {
                                let (a, b) = (pts[k - 1], pts[k]);
                                if b.0 > a.0 { a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0) } else { b.1 }
                            }
                        };
                        *c = v.round() as i8;
                    }
                }
                let q = d::custom::CustomParams {
                    direction: match p.choice("direction")? {
                        "horizontal" => C::Horizontal,
                        "vertical" => C::Vertical,
                        "left_to_right" => C::LeftToRight,
                        "bottom_to_top" => C::BottomToTop,
                        _ => C::Radial,
                    },
                    strength: p.int("strength")? as u32,
                    interpolate: true,
                    curve,
                };
                d::custom::custom_deform(src, roi, &q)
            }
            "layer" => {
                use tf::layer::LayerOp as L;
                let q = tf::layer::LayerParams {
                    op: match p.choice("mode")? {
                        "add" => L::Add,
                        "subtract" => L::Subtract,
                        "difference" => L::Difference,
                        "lighter" => L::Lighter,
                        "darker" => L::Darker,
                        _ => L::Blend,
                    },
                    offset_x: p.int("x")?,
                    offset_y: p.int("y")?,
                    key_color: p.color("key_color")?,
                    tolerance: p.int("key_tolerance")? as i32,
                    ..Default::default()
                };
                let out = tf::layer::composite_layer(src, roi, p.image("layer")?, None, &q);
                mix(src, out, p.int("opacity")? as u32)
            }
            "graduated_filter" => {
                use crate::ops::graduated::{Params, Shape, graduated};
                graduated(
                    src,
                    roi,
                    &Params {
                        shape: if p.choice("shape")? == "radial" {
                            Shape::Radial
                        } else {
                            Shape::Linear
                        },
                        angle: p.int("angle")? as i32,
                        position: p.int("position")? as u32,
                        feather: p.int("feather")? as u32,
                        center: (p.int("center_x")? as u32, p.int("center_y")? as u32),
                        invert: p.boolean("invert")?,
                        exposure: p.int("exposure")? as i32,
                        contrast: p.int("contrast")? as i32,
                        saturation: p.int("saturation")? as i32,
                        warmth: p.int("warmth")? as i32,
                        tint: p.color("tint")?,
                        tint_amount: p.int("tint_amount")? as u32,
                    },
                )
            }
            "control_points" => {
                use crate::ops::control_points::{Params, Point, control_points};
                use crate::ops::control_points::Adjust;
                // The step's own settings serve a point with none of its own.
                let shared = Adjust {
                    brightness: p.int("brightness")? as i32,
                    contrast: p.int("contrast")? as i32,
                    saturation: p.int("saturation")? as i32,
                    structure: p.int("structure")? as i32,
                };
                let own = p.points("adjustments")?;
                let points: Vec<Point> = p
                    .points("spots")?
                    .iter()
                    .enumerate()
                    .map(|(i, v)| Point {
                        x: v[0] as f32,
                        y: v[1] as f32,
                        r: (v[2] as f32).clamp(2.0, 3000.0),
                        adjust: own.get(i).map_or(shared, |a| Adjust {
                            brightness: a[0].round().clamp(-100.0, 100.0) as i32,
                            contrast: a[1].round().clamp(-100.0, 100.0) as i32,
                            saturation: a[2].round().clamp(-100.0, 100.0) as i32,
                            structure: a[3].round().clamp(-100.0, 100.0) as i32,
                        }),
                    })
                    .collect();
                if points.is_empty() {
                    return Err("control_points: click on the picture to place at least one point".into());
                }
                control_points(
                    src,
                    roi,
                    &points,
                    &Params {
                        color_match: p.int("color_match")? as u32,
                    },
                )
            }
            "path_blur" => {
                use crate::ops::path_blur::{Params, path_blur};
                let strokes = p
                    .points("strokes")?
                    .iter()
                    .map(|v| (v[0] as f32, v[1] as f32, v[2].max(0.0) as u32))
                    .collect();
                path_blur(
                    src,
                    roi,
                    &Params {
                        strokes,
                        length: p.int("length")? as u32,
                        reach: p.int("reach")? as u32,
                    },
                )
            }
            "relight" => {
                use crate::ops::relight::{Params, relight};
                let near: Vec<f32> = if p.choice("source")? == "depth_map" {
                    let map = p.image_opt("depth_map")?.ok_or(
                        "relight: the depth map source needs an open image as `depth_map`",
                    )?;
                    let map = if (map.w, map.h) == (src.w, src.h) {
                        map.clone()
                    } else {
                        crate::ops::transform::resize(map, src.w, src.h)
                    };
                    let white_is_near = p.choice("white_is")? == "near";
                    map.px
                        .iter()
                        .map(|g| {
                            let v = (0.299 * g[0] as f32 + 0.587 * g[1] as f32 + 0.114 * g[2] as f32) / 255.0;
                            if white_is_near { v } else { 1.0 - v }
                        })
                        .collect()
                } else {
                    model_depth(src)?
                };
                relight(
                    src,
                    roi,
                    &near,
                    &Params {
                        angle: p.int("angle")? as i32,
                        height: p.int("height")? as i32,
                        strength: p.int("strength")? as u32,
                        relief: p.int("relief")? as u32,
                        color: p.color("color")?,
                    },
                )
            }
            "depth_blur" => {
                use crate::ops::depth_blur::{Depth, Params, depth_blur};
                let map = p.image_opt("depth_map")?.cloned();
                let depth = match p.choice("depth")? {
                    "ground" => Depth::Ground,
                    "model" => Depth::Model,
                    "depth_map" => {
                        if map.is_none() {
                            return Err("depth_blur: the depth map source needs an open image as `depth_map`".into());
                        }
                        Depth::Map {
                            white_is_near: p.choice("white_is")? == "near",
                        }
                    }
                    _ => Depth::Center,
                };
                // The model's estimate says how near, 1 nearest; the blur wants
                // how far.
                let plane = if depth == Depth::Model {
                    Some(model_depth(src)?.into_iter().map(|v| 1.0 - v).collect())
                } else {
                    None
                };
                depth_blur(
                    src,
                    roi,
                    &Params {
                        depth,
                        map,
                        plane,
                        focus: p.int("focus")? as u32,
                        range: p.int("range")? as u32,
                        amount: p.int("amount")? as u32,
                        bokeh: p.int("bokeh")? as u32,
                    },
                )
            }
            "replace_sky" => {
                use crate::ops::sky_replace::{Params, Sky, replace_sky};
                let picture = p.image_opt("picture")?.cloned();
                return replace_sky(
                    src,
                    roi,
                    &Params {
                        style: match p.choice("style")? {
                            "sunset" => Sky::Sunset,
                            "dusk" => Sky::Dusk,
                            "overcast" => Sky::Overcast,
                            "dramatic" => Sky::Dramatic,
                            _ => Sky::Clear,
                        },
                        picture,
                        clouds: p.int("clouds")? as u32,
                        seed: p.int("seed")? as u32,
                        brightness_match: p.int("brightness")? as u32,
                        tint: p.int("tint")? as u32,
                        softness: p.int("softness")? as u32,
                    },
                );
            }
            "exposure_fusion" | "focus_stack" => {
                let mut shots = vec![src];
                shots.push(p.image("second")?);
                if let Some(third) = p.image_opt("third")? {
                    shots.push(third);
                }
                if shots.iter().any(|s| (s.w, s.h) != (src.w, src.h)) {
                    return Err(format!(
                        "{}: the shots must have the same size ({}x{}); resize one first",
                        op.name, src.w, src.h
                    ));
                }
                let how = if op.name == "focus_stack" {
                    crate::ops::fusion::Weights::Sharpness {
                        sharpness: p.int("sharpness")? as f32,
                    }
                } else {
                    crate::ops::fusion::Weights::Exposure {
                        contrast: p.int("contrast")? as f32 / 100.0,
                        saturation: p.int("saturation")? as f32 / 100.0,
                        exposure: p.int("exposure")? as f32 / 100.0,
                    }
                };
                crate::ops::fusion::fuse(&shots, roi, how).unwrap_or_else(|| src.clone())
            }
            "calculate" => {
                use t::calc::CalcOp as O;
                let other = p.image("other")?;
                if (other.w, other.h) != (src.w, src.h) {
                    return Err(format!("calculate: the images must have the same size ({}x{} vs {}x{}); resize one first", src.w, src.h, other.w, other.h));
                }
                let q = t::calc::CalcParams {
                    op: match p.choice("operation")? {
                        "subtract" => O::Subtract,
                        "multiply" => O::Multiply,
                        "difference" => O::Difference,
                        "lighter" => O::Lighter,
                        "darker" => O::Darker,
                        "blend" => O::Blend,
                        _ => O::Add,
                    },
                    percent: (p.int("percent")? as i32 * 10).clamp(1, 999),
                    offset: p.int("offset")? as i32,
                    ..Default::default()
                };
                t::calc::calculate(src, Some(other), None, roi, &q)
            }
            "focus" => b::focus::focus(
                src,
                roi,
                &b::focus::FocusParams {
                    focus: p.int("focus")? as i32,
                },
            ),
            // UX-358.
            "halftone" => crate::ops::print_effects::halftone(
                src,
                roi,
                &crate::ops::print_effects::HalftoneParams {
                    mode: if p.choice("mode")? == "mono" {
                        crate::ops::print_effects::HalftoneMode::Mono
                    } else {
                        crate::ops::print_effects::HalftoneMode::Cmyk
                    },
                    shape: if p.choice("shape")? == "line" {
                        crate::ops::print_effects::HalftoneShape::Line
                    } else {
                        crate::ops::print_effects::HalftoneShape::Round
                    },
                    size: p.int("size")? as u32,
                    angle: p.int("angle")? as i32,
                },
            ),
            "dither" => crate::ops::print_effects::dither(
                src,
                roi,
                &crate::ops::print_effects::DitherParams {
                    palette: match p.choice("palette")? {
                        "four_grays" => crate::ops::print_effects::Palette::Gray4,
                        "sixteen_grays" => crate::ops::print_effects::Palette::Gray16,
                        "rgb_8" => crate::ops::print_effects::Palette::Rgb8,
                        "game_boy" => crate::ops::print_effects::Palette::GameBoy,
                        "cga" => crate::ops::print_effects::Palette::Cga,
                        _ => crate::ops::print_effects::Palette::BlackWhite,
                    },
                    method: match p.choice("method")? {
                        "atkinson" => crate::ops::print_effects::DitherMethod::Atkinson,
                        "ordered" => crate::ops::print_effects::DitherMethod::Ordered,
                        _ => crate::ops::print_effects::DitherMethod::Floyd,
                    },
                    pixel: p.int("pixel")? as u32,
                },
            ),
            "vhs" => crate::ops::retro_effects::vhs(
                src,
                roi,
                &crate::ops::retro_effects::VhsParams {
                    scanlines: p.int("scanlines")? as u32,
                    bleed: p.int("bleed")? as u32,
                    noise: p.int("noise")? as u32,
                    wobble: p.int("wobble")? as u32,
                    tracking: p.int("tracking")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-356.
            "solarize" => crate::ops::retro_effects::solarize(
                src,
                roi,
                &crate::ops::retro_effects::SolarizeParams {
                    threshold: p.int("threshold")? as u32,
                    strength: p.int("strength")? as u32,
                },
            ),
            "kaleidoscope" => crate::ops::retro_effects::kaleidoscope(
                src,
                roi,
                &crate::ops::retro_effects::KaleidoParams {
                    segments: p.int("segments")? as u32,
                    angle: p.int("angle")? as i32,
                    center_x: p.int("center_x")? as u32,
                    center_y: p.int("center_y")? as u32,
                    zoom: p.int("zoom")? as u32,
                },
            ),
            "glitch" => crate::ops::retro_effects::glitch(
                src,
                roi,
                &crate::ops::retro_effects::GlitchParams {
                    mode: if p.choice("mode")? == "split" {
                        crate::ops::retro_effects::GlitchMode::RgbSplit
                    } else {
                        crate::ops::retro_effects::GlitchMode::Glitch
                    },
                    shift: p.int("shift")? as u32,
                    angle: p.int("angle")? as i32,
                    bands: p.int("bands")? as u32,
                    amount: p.int("amount")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "pixel_sort" => crate::ops::retro_effects::pixel_sort(
                src,
                roi,
                &crate::ops::retro_effects::SortParams {
                    direction: if p.choice("direction")? == "vertical" {
                        crate::ops::retro_effects::SortDirection::Vertical
                    } else {
                        crate::ops::retro_effects::SortDirection::Horizontal
                    },
                    low: p.int("low")? as u32,
                    high: p.int("high")? as u32,
                    light_first: p.boolean("light_first")?,
                },
            ),
            // UX-357.
            "chromatic_aberration" => crate::ops::chromatic::remove_chromatic_aberration(
                src,
                roi,
                &crate::ops::chromatic::ChromaticParams {
                    auto: p.boolean("auto")?,
                    red: p.int("red")? as i32,
                    blue: p.int("blue")? as i32,
                    defringe: p.int("defringe")? as u32,
                },
            ),
            // UX-355.
            "lens_flare" => crate::ops::light_effects::lens_flare(
                src,
                roi,
                &crate::ops::light_effects::FlareParams {
                    kind: match p.choice("kind")? {
                        "round" => crate::ops::light_effects::FlareKind::Round,
                        "anamorphic" => crate::ops::light_effects::FlareKind::Anamorphic,
                        _ => crate::ops::light_effects::FlareKind::Hexagon,
                    },
                    x: p.int("x")? as u32,
                    y: p.int("y")? as u32,
                    brightness: p.int("brightness")? as u32,
                    size: p.int("size")? as u32,
                },
            ),
            "sun_rays" => crate::ops::light_effects::sun_rays(
                src,
                roi,
                &crate::ops::light_effects::RayParams {
                    x: p.int("x")? as u32,
                    y: p.int("y")? as u32,
                    length: p.int("length")? as u32,
                    strength: p.int("strength")? as u32,
                    threshold: p.int("threshold")? as u32,
                    warmth: p.int("warmth")? as i32,
                },
            ),
            "light_leaks" => crate::ops::light_effects::light_leaks(
                src,
                roi,
                &crate::ops::light_effects::LeakParams {
                    style: match p.choice("style")? {
                        "sunset" => crate::ops::light_effects::LeakStyle::Sunset,
                        "cool" => crate::ops::light_effects::LeakStyle::Cool,
                        "rainbow" => crate::ops::light_effects::LeakStyle::Rainbow,
                        _ => crate::ops::light_effects::LeakStyle::Warm,
                    },
                    side: match p.choice("side")? {
                        "right" => crate::ops::light_effects::LeakSide::Right,
                        "top" => crate::ops::light_effects::LeakSide::Top,
                        "bottom" => crate::ops::light_effects::LeakSide::Bottom,
                        "around" => crate::ops::light_effects::LeakSide::Around,
                        _ => crate::ops::light_effects::LeakSide::Left,
                    },
                    strength: p.int("strength")? as u32,
                    size: p.int("size")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            "fog" => crate::ops::light_effects::fog(
                src,
                roi,
                &crate::ops::light_effects::FogParams {
                    place: match p.choice("place")? {
                        "middle" => crate::ops::light_effects::FogPlace::Middle,
                        "top" => crate::ops::light_effects::FogPlace::Top,
                        "everywhere" => crate::ops::light_effects::FogPlace::Everywhere,
                        _ => crate::ops::light_effects::FogPlace::Bottom,
                    },
                    color: match p.choice("color")? {
                        "cool" => crate::ops::light_effects::FogColor::Cool,
                        "warm" => crate::ops::light_effects::FogColor::Warm,
                        "gray" => crate::ops::light_effects::FogColor::Gray,
                        _ => crate::ops::light_effects::FogColor::White,
                    },
                    density: p.int("density")? as u32,
                    reach: p.int("reach")? as u32,
                    banks: p.int("banks")? as u32,
                    seed: p.int("seed")? as u32,
                },
            ),
            // UX-354.
            "deblur" => crate::ops::sharpen_tools::deblur(
                src,
                roi,
                &crate::ops::sharpen_tools::DeblurParams {
                    kind: if p.choice("kind")? == "gaussian" {
                        crate::ops::sharpen_tools::Blur::Gaussian
                    } else {
                        crate::ops::sharpen_tools::Blur::Motion
                    },
                    size: p.int("size")? as u32,
                    angle: p.int("angle")? as i32,
                    strength: p.int("strength")? as u32,
                    noise: p.int("noise")? as u32,
                },
            ),
            "high_pass" => crate::ops::sharpen_tools::high_pass(
                src,
                roi,
                &crate::ops::sharpen_tools::HighPassParams {
                    radius: p.int("radius")? as u32,
                    amount: p.int("amount")? as u32,
                    mode: match p.choice("mode")? {
                        "detail" => crate::ops::sharpen_tools::HighMode::Detail,
                        "low" => crate::ops::sharpen_tools::HighMode::Low,
                        _ => crate::ops::sharpen_tools::HighMode::Sharpen,
                    },
                    lightness_only: p.boolean("lightness_only")?,
                },
            ),
            // UX-353.
            "tilt_shift" => crate::ops::blur_gallery::tilt_shift(
                src,
                roi,
                &crate::ops::blur_gallery::TiltParams {
                    angle: p.int("angle")? as i32,
                    center_x: p.int("center_x")? as u32,
                    center_y: p.int("center_y")? as u32,
                    focus: p.int("focus")? as u32,
                    transition: p.int("transition")? as u32,
                    amount: p.int("amount")? as u32,
                    pop: p.int("pop")? as u32,
                },
            ),
            "radial_blur" => crate::ops::blur_gallery::radial_blur(
                src,
                roi,
                &crate::ops::blur_gallery::RadialParams {
                    method: if p.choice("method")? == "zoom" {
                        crate::ops::blur_gallery::Radial::Zoom
                    } else {
                        crate::ops::blur_gallery::Radial::Spin
                    },
                    amount: p.int("amount")? as u32,
                    center_x: p.int("center_x")? as u32,
                    center_y: p.int("center_y")? as u32,
                    clear: p.int("clear")? as u32,
                },
            ),
            "soft_focus" => {
                let q = b::soft_focus::SoftFocusParams {
                    inner: p.int("inner")? as i32,
                    outer: p.int("outer")? as i32,
                };
                b::soft_focus::soft_focus(src, roi, &q)
            }
            "wind_out" => {
                // UX-119: fades into the picture's own average color
                // (black made a black wedge on any photo). A saved call that
                // names a color and no `fade` keeps its color.
                let fade = if p.has("fade") || !p.has("color") {
                    p.choice("fade")?
                } else {
                    "color"
                };
                let q = b::wind_out::WindOutParams {
                    color: if fade == "color" {
                        p.color("color")?
                    } else {
                        mean_color(src, roi)
                    },
                    phase: p.int("phase")? as i32,
                };
                b::wind_out::wind_out(src, roi, &q)
            }
            "strokes" => b::strokes::strokes(
                src,
                roi,
                &b::strokes::StrokesParams {
                    tolerance: p.int("tolerance")? as i32,
                },
            ),
            "engrave" => crate::ops::engraving::engrave(
                src,
                roi,
                &crate::ops::engraving::Engraving {
                    spacing: p.int("spacing")? as u32,
                    angle: p.int("angle")? as i32,
                    bend: p.int("bend")? as u32,
                    hatching: p.int("hatching")? as u32,
                    lightness: p.int("lightness")? as u32,
                    ink: match p.choice("ink")? {
                        "sepia" => crate::ops::engraving::Ink::Sepia,
                        "green" => crate::ops::engraving::Ink::Green,
                        "blue" => crate::ops::engraving::Ink::Blue,
                        _ => crate::ops::engraving::Ink::Black,
                    },
                },
            ),
            "note_paper" => {
                let q = b::note_paper::NotePaperParams {
                    levels: p.int("levels")? as u32,
                    relief: p.int("relief")? as u32,
                    grain: p.int("grain")? as u32,
                    seed: p.int("seed")? as u32,
                };
                b::note_paper::note_paper(src, roi, &q)
            }
            _ => return Err(String::new()),
        })
    })())
    .filter(|r| !matches!(r, Err(e) if e.is_empty()))
}

/// `base` blended toward `top` by `opacity` percent.
fn mix(base: &Image, mut top: Image, opacity: u32) -> Image {
    if opacity < 100 {
        for (t, b) in top.px.iter_mut().zip(&base.px) {
            for c in 0..3 {
                t[c] = ((b[c] as u32 * (100 - opacity) + t[c] as u32 * opacity + 50) / 100) as u8;
            }
        }
    }
    top
}

/// Runs an effects operation that changes the image's size; `None` if `op`
/// isn't one.
/// How near each pixel is, 0..1, by the on-device depth model.
#[cfg(not(target_arch = "wasm32"))]
fn model_depth(src: &Image) -> Result<Vec<f32>, String> {
    crate::ai::depth(src)
}

#[cfg(target_arch = "wasm32")]
fn model_depth(_: &Image) -> Result<Vec<f32>, String> {
    Err(crate::i18n::en_args(
        "Depth blur from the model needs the desktop app (it runs a model on this computer); use another depth source.",
        &[],
    ))
}

/// The seams for Content-aware scale on `img`: the same plan applies to every
/// layer of a stack.
pub fn seam_plan(
    p: &Args,
    img: &Image,
    selection: Option<&Mask>,
) -> Result<crate::ops::seam_carving::Plan, String> {
    let pct = |k: &str, now: usize| -> Result<usize, String> {
        Ok(((now as i64 * p.int(k)?) as f64 / 100.0).round().max(1.0) as usize)
    };
    let (w, h) = (pct("width", img.w)?, pct("height", img.h)?);
    if crate::core::checked_area(w, h).is_none() {
        return Err(format!("content_aware_scale: {w}x{h} is too large"));
    }
    let protect = selection.filter(|_| p.boolean("protect").unwrap_or(true));
    Ok(crate::ops::seam_carving::plan(
        img,
        protect,
        w,
        h,
        p.int("amount")? as u32,
    ))
}

pub fn run_geometry(
    op: &Operation,
    p: &Args,
    img: &Image,
    selection: Option<&Mask>,
) -> Option<Result<Image, String>> {
    Some((|| -> Result<Image, String> {
        match op.name {
            "panorama" => {
                let mut shots: Vec<&Image> = vec![img, p.image("second")?];
                for k in ["third", "fourth"] {
                    if let Some(s) = p.image_opt(k)? {
                        shots.push(s);
                    }
                }
                let joined = crate::ops::panorama::join(&shots, p.boolean("match_exposure")?)?;
                Ok(joined.image)
            }
            // UX-369: on a single picture (a preview) it is the picture; the
            // layers are made on the document.
            "frequency_separation" => Ok(img.clone()),
            "content_aware_scale" => {
                let plan = seam_plan(p, img, selection)?;
                Ok(plan.apply(img))
            }
            "stitch" => {
                use tf::stitch::{StitchEdges, StitchParams};
                let other = p.image("other")?;
                let (ov, off) = (p.int("overlap")?, p.int("offset")?);
                let (w1, h1, w2, h2) = (img.w as i64, img.h as i64, other.w as i64, other.h as i64);
                let (sx, sy) = match p.choice("side")? {
                    "below" => (off, h1 - ov),
                    "left" => (-(w2 - ov), off),
                    "above" => (off, -(h2 - ov)),
                    _ => (w1 - ov, off),
                };
                let q = StitchParams {
                    edges: StitchEdges::UsingShifts,
                    shift_x: sx,
                    shift_y: sy,
                    transparency: p.int("transparency")? as i32,
                    background: p.color("background")?,
                };
                tf::stitch::stitch(img, other, &q)
                    .ok_or_else(|| "stitch: the result would be too large".into())
            }
            "combine_channels" => {
                use tf::channels::ChannelModel as M;
                let model = match p.choice("model")? {
                    "hsv" => M::Hsv,
                    "cmy" => M::Cmy,
                    _ => M::Rgb,
                };
                let ch = [p.image("first")?, p.image("second")?, p.image("third")?];
                tf::channels::combine(&ch, model).ok_or_else(|| {
                    "combine_channels: the three images must have the same size".into()
                })
            }
            _ => Err(String::new()),
        }
    })())
    .filter(|r| !matches!(r, Err(e) if e.is_empty()))
}

/// The average color of the picture in `roi` (Wind out's default fade).
fn mean_color(src: &Image, roi: Rect) -> crate::core::Rgb {
    let (mut sum, mut n) = ([0u64; 3], 0u64);
    let (x1, y1) = ((roi.x + roi.w).min(src.w), (roi.y + roi.h).min(src.h));
    for y in roi.y.min(src.h)..y1 {
        for x in roi.x.min(src.w)..x1 {
            let p = src.px[y * src.w + x];
            for c in 0..3 {
                sum[c] += p[c] as u64;
            }
            n += 1;
        }
    }
    if n == 0 {
        return [0, 0, 0];
    }
    [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]
}

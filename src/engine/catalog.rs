//! The catalog of image operations: one entry per operation, with a
//! description and typed parameters. Menus, the prompt bar and the MCP
//! server all run operations through here, so a feature added once is
//! available everywhere.

use std::collections::BTreeMap;

use super::blend::Mix;

use serde_json::{Map, Value, json};

use crate::core::{Image, LcgRand, Mask, Rect, Rgb};
use crate::ops::filters::FilterSize;
use crate::ops::transform::{self, DEFORM_PARAM_MAX, MirrorKind};
use crate::ui::apply::{self, Ctx, OpParams, Scope};
use crate::ui::commands::Cmd;

/// A parameter's type, range and default.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// The id of another open image (required, no default).
    Image,
    /// A list of points, each `arity` numbers (e.g. `[x, y]`), `min..=max`
    /// of them; an empty list is the default.
    Points {
        arity: usize,
        min: usize,
        max: usize,
    },
    Int {
        min: i64,
        max: i64,
        default: i64,
    },
    Float {
        min: f64,
        max: f64,
        default: f64,
    },
    /// `#rrggbb`.
    Color {
        default: Rgb,
    },
    Choice {
        options: &'static [&'static str],
        default: &'static str,
    },
    Bool {
        default: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub kind: Kind,
    pub help: &'static str,
}

/// UX-77: whether `par` matters with the parameters `p`. A
/// parameter whose help starts with values of one of the operation's
/// choices ("box: window, pixels", "gaussian, box: …") is used only while
/// that choice has one of them; any other parameter always is.
pub fn used(op: &Operation, p: &Map<String, Value>, par: &Param) -> bool {
    // G-7: Straighten's angle is found, not used, with Auto on.
    if op.name == "straighten" && par.name == "angle" {
        return p.get("auto").and_then(Value::as_bool) != Some(true);
    }
    let Some((head, _)) = par.help.split_once(": ") else {
        return true;
    };
    let named: Vec<&str> = head.split([',', '/']).map(str::trim).collect();
    for c in op.params {
        if let Kind::Choice { options, default } = c.kind
            && named.iter().all(|n| options.contains(n))
        {
            let now = p.get(c.name).and_then(Value::as_str).unwrap_or(default);
            return named.contains(&now);
        }
    }
    true
}

/// How an operation affects the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Processes pixels; honors the selection (soft edges included).
    Pixels,
    /// Changes the image's size or geometry; ignores the selection.
    Geometry,
}

#[derive(Clone, Copy, Debug)]
pub struct Operation {
    pub name: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub description: &'static str,
    pub reach: Reach,
    pub params: &'static [Param],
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

const fn color(name: &'static str, default: Rgb, help: &'static str) -> Param {
    Param {
        name,
        kind: Kind::Color { default },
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

const fn boolean(name: &'static str, default: bool, help: &'static str) -> Param {
    Param {
        name,
        kind: Kind::Bool { default },
        help,
    }
}

const WINDOW: Param = int("size", 2, 15, 3, "Filter window, pixels (square)");
const TILE: Param = int("tile", 2, 64, 8, "Tile size, pixels");

const REDACT_STYLES: &[&str] = &["block", "tiles"];

const DEFORM_KINDS: &[&str] = &[
    "elliptic_convex_mirror",
    "elliptic_concave_mirror",
    "cylindric_concave_vertical",
    "cylindric_convex_vertical",
    "cylindric_concave_horizontal",
    "cylindric_convex_horizontal",
    "horizontal_wave",
    "vertical_wave",
    "circular_wave",
    "whirlpool_clockwise",
    "whirlpool_counterclockwise",
];

pub const OPERATIONS: &[Operation] = &[
    // Adjust
    Operation {
        name: "brightness_contrast",
        title: "Brightness / contrast",
        group: "adjust",
        description: "Simple brightness, contrast and saturation, the same over the whole picture; 0 leaves each unchanged. Contrast spreads tones away from mid-gray (positive) or pulls them toward it (negative; -50 is flat gray). For photos prefer light, which also recovers highlights and shadows.",
        reach: Reach::Pixels,
        params: &[
            int("contrast", -50, 50, 0, "Contrast"),
            int("brightness", -255, 255, 0, "Brightness"),
            int("saturation", -255, 255, 0, "Color saturation"),
        ],
    },
    Operation {
        name: "gamma",
        title: "Gamma",
        group: "adjust",
        description: "Lightens (gamma > 1) or darkens (gamma < 1) the midtones, keeping black and white.",
        reach: Reach::Pixels,
        params: &[
            float("gamma", 0.25, 4.0, 1.0, "Gamma"),
            boolean("red", true, "Apply to red"),
            boolean("green", true, "Apply to green"),
            boolean("blue", true, "Apply to blue"),
        ],
    },
    Operation {
        name: "auto_levels",
        title: "Auto levels",
        group: "adjust",
        description: "Stretches the tonal range so the darkest tones become black and the brightest white, leaving out a few extreme pixels (clip).",
        reach: Reach::Pixels,
        params: &[float(
            "clip",
            0.0,
            5.0,
            0.1,
            "Share of the darkest and of the brightest pixels left out, %",
        )],
    },
    Operation {
        name: "equalize",
        title: "Equalization",
        group: "adjust",
        description: "Histogram equalization: spreads tones evenly; strong, often harsh.",
        reach: Reach::Pixels,
        params: &[],
    },
    // Filters
    Operation {
        name: "smooth",
        title: "Smoothing",
        group: "filters",
        description: "Blurs by averaging each pixel with its neighbors.",
        reach: Reach::Pixels,
        params: &[WINDOW],
    },
    Operation {
        name: "sharpen",
        title: "Sharpening",
        group: "filters",
        description: "Mild sharpening.",
        reach: Reach::Pixels,
        params: &[],
    },
    Operation {
        name: "heavy_sharpen",
        title: "Heavy sharpening",
        group: "filters",
        description: "Strong sharpening.",
        reach: Reach::Pixels,
        params: &[],
    },
    Operation {
        name: "despeckle",
        title: "Spot removing (median)",
        group: "filters",
        description: "Median filter: removes specks, dust and scratches while keeping edges.",
        reach: Reach::Pixels,
        params: &[WINDOW],
    },
    Operation {
        name: "jpeg_artifacts",
        title: "Remove JPEG artifacts",
        group: "filters",
        description: "Smooths away the square blocks a heavily compressed JPEG shows in skies and skin. The block grid is found from the picture, so a cropped JPEG works too; steps across block edges smaller than strength allows are spread out, larger ones are real edges and stay.",
        reach: Reach::Pixels,
        params: &[int(
            "strength",
            0,
            100,
            50,
            "How strong a step across a block edge may be smoothed",
        )],
    },
    Operation {
        name: "minimum",
        title: "Minimum",
        group: "filters",
        description: "Spreads dark areas (erodes highlights).",
        reach: Reach::Pixels,
        params: &[WINDOW],
    },
    Operation {
        name: "maximum",
        title: "Maximum",
        group: "filters",
        description: "Spreads bright areas (erodes shadows).",
        reach: Reach::Pixels,
        params: &[WINDOW],
    },
    Operation {
        name: "outline",
        title: "Contour outlining",
        group: "filters",
        description: "Keeps only edges, as dark lines on white.",
        reach: Reach::Pixels,
        params: &[],
    },
    // Effects
    Operation {
        name: "clean_background",
        title: "Cleaning background",
        group: "filters",
        description: "Smooths flat areas while keeping contrasty details.",
        reach: Reach::Pixels,
        params: &[WINDOW],
    },
    Operation {
        name: "mosaic",
        title: "Pixelate",
        group: "effects",
        description: "Pixelates into flat square tiles.",
        reach: Reach::Pixels,
        params: &[TILE],
    },
    Operation {
        name: "faceted_glass",
        title: "Faceted glass",
        group: "effects",
        description: "Looks as if seen through faceted glass.",
        reach: Reach::Pixels,
        params: &[TILE],
    },
    // UX-325.
    Operation {
        name: "vectorize",
        title: "Vectorize",
        group: "effects",
        description: "Traces the picture into shapes of flat color with smooth outlines, as a vector drawing is made, and shows them: fewer and larger with less detail. File › Export as \"SVG, as traced shapes\" keeps them as vectors.",
        reach: Reach::Pixels,
        params: &[
            int(
                "detail",
                1,
                100,
                60,
                "How small a shape and how small a step of color is kept",
            ),
            int(
                "smoothness",
                0,
                100,
                70,
                "How round the outlines are (0 keeps every corner)",
            ),
        ],
    },
    Operation {
        name: "crystallize",
        title: "Crystallize",
        group: "effects",
        description: "Turns the picture into irregular flat-colored cells about cell pixels across, each the average color of its pixels (like stained glass; Mosaic makes squares).",
        reach: Reach::Pixels,
        params: &[int("cell", 3, 300, 10, "Cell size, pixels")],
    },
    // UX-236.
    Operation {
        name: "triangulate",
        title: "Triangulate",
        group: "effects",
        description: "Turns the picture into triangles whose sides follow its edges, each the average color under it (or smoothly shaded between its corners): small and many where there is detail, large where it is plain. File › Export as SVG keeps them as vectors.",
        reach: Reach::Pixels,
        params: &[
            int("detail", 1, 100, 50, "How fine the triangles are"),
            int(
                "edges",
                0,
                100,
                50,
                "How many of the picture's edges the triangles follow",
            ),
            Param {
                name: "shading",
                kind: Kind::Choice {
                    options: &["flat", "smooth"],
                    default: "flat",
                },
                help: "Each triangle one color, or blended between its corners",
            },
            int("seed", 0, 1 << 30, 42, "Random seed"),
        ],
    },
    Operation {
        name: "buttonize",
        title: "Buttonize",
        group: "effects",
        description: "Raises the selection like a button: a soft bevel along its edge, lighter on the side facing the light and darker opposite. With nothing selected the whole picture becomes the button.",
        reach: Reach::Pixels,
        params: &[
            int(
                "angle",
                0,
                360,
                45,
                "Light from, degrees counter-clockwise from the right",
            ),
            int("border", 1, 50, 10, "Width of the beveled edge, pixels"),
            int(
                "contrast",
                0,
                100,
                50,
                "How strong the light and shade are, %",
            ),
        ],
    },
    // UX-205: Cutout.
    Operation {
        name: "cutout",
        title: "Cutout",
        group: "effects",
        description: "Cuts the selection out like a hole: the picture's edge casts a shadow into it, from the light's side. The inside is kept, filled with a color, or made transparent (only the shadow stays). With nothing selected it makes a 3D frame: a rim around the picture, the picture showing through the cut-out with the rim's shadow on it.",
        reach: Reach::Pixels,
        params: &[
            int(
                "angle",
                0,
                360,
                45,
                "Light from, degrees: 0 the top, 90 the left, 45 the upper left",
            ),
            int("shift", 0, 100, 10, "How far the shadow falls, pixels"),
            int("blur", 1, 50, 3, "How soft its edge is, pixels"),
            int("opacity", 0, 100, 50, "How dark the shadow is, %"),
            choice(
                "interior",
                &["keep", "fill", "transparent"],
                "keep",
                "Inside the hole: the picture as it is, a color, or transparent",
            ),
            color("fill_color", [255, 255, 255], "Color inside the hole"),
            color("shadow_color", [0, 0, 0], "Shadow color"),
            // UX-235.
            int(
                "frame",
                1,
                30,
                7,
                "With nothing selected: the frame's width, % of the picture's short side",
            ),
            color(
                "frame_color",
                [246, 243, 236],
                "With nothing selected: the frame's color",
            ),
        ],
    },
    Operation {
        name: "scatter",
        title: "Scatter",
        group: "effects",
        description: "Scatters pixels randomly within a window (frosted glass).",
        reach: Reach::Pixels,
        params: &[TILE, int("seed", 0, 1 << 30, 1, "Random seed")],
    },
    Operation {
        name: "deform",
        title: "Reflections",
        group: "distort",
        description: "Reflections in curved mirrors, waves and whirlpools. Best applied to a selection.",
        reach: Reach::Pixels,
        params: &[
            choice(
                "kind",
                DEFORM_KINDS,
                "elliptic_convex_mirror",
                "Deformation",
            ),
            int("distortion", 0, DEFORM_PARAM_MAX as i64, 25, "Strength"),
            int(
                "waves",
                0,
                DEFORM_PARAM_MAX as i64,
                10,
                "Number of waves (waves only)",
            ),
        ],
    },
    // Fill
    Operation {
        name: "fill",
        title: "Fill with color",
        group: "fill",
        description: "Fills the selection (or image) with a flat color.",
        reach: Reach::Pixels,
        params: &[color("color", [255, 255, 255], "Color")],
    },
    // #617: an irreversible cover.
    Operation {
        name: "redact",
        title: "Redact",
        group: "fill",
        description: "Covers the selection (or image) so what was there cannot be brought back: a solid block, or coarse tiles that keep only one color each (not a blur, which software can sometimes undo). Use it for faces, plates and text.",
        reach: Reach::Pixels,
        params: &[
            choice("style", REDACT_STYLES, "block", "Cover"),
            color("color", [0, 0, 0], "Block color"),
            int("tile", 8, 64, 16, "Tile size, pixels (tiles only)"),
        ],
    },
    // UX-209: the stamp brush.
    Operation {
        name: "picture_hose",
        title: "Picture hose",
        group: "fill",
        description: "Lays small pictures along strokes drawn on the picture, like a stamp brush: a set (flowers, leaves, grass, trees, fruit, vegetables, coffee, cookies, sport, chairs and sofas), each stamp over what is there by its own transparency. Each stroke [x, y, stroke number] point lists the path the pointer traced; a stamp lands where the stroke starts and then every Spacing pixels (straight distance from the last one). Style: constant (the chosen stamp), incremental (the chosen one, then the next), random, angular (by the stroke's direction).",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "strokes",
                kind: Kind::Points {
                    arity: 3,
                    min: 0,
                    max: 8192,
                },
                help: "Points [x, y, stroke] of the strokes, image pixels, in order",
            },
            choice(
                "set",
                &[
                    "flowers",
                    "leaves1",
                    "leaves3",
                    "grass",
                    "trees1",
                    "trees3",
                    "fruits",
                    "vegetables",
                    "coffee",
                    "cookies",
                    "sport",
                    "chairs_and_sofas",
                ],
                "flowers",
                "The stamps",
            ),
            int(
                "stamp",
                1,
                12,
                1,
                "The stamp to start from (Constant and Incremental)",
            ),
            choice(
                "style",
                &["incremental", "constant", "random", "angular"],
                "incremental",
                "How each stamp is chosen",
            ),
            int("spacing", 1, 250, 100, "Distance between stamps, pixels"),
            int("size", 5, 300, 100, "Size of the stamps, %"),
            int(
                "size_jitter",
                0,
                100,
                0,
                "Each stamp up to this much smaller, at random, %",
            ),
            int(
                "angle_jitter",
                0,
                100,
                0,
                "Each stamp turned at random, up to this share of a half turn, %",
            ),
            int("opacity", 1, 100, 100, "Opacity of the strokes, %"),
        ],
    },
    Operation {
        name: "stroke",
        title: "Stroke selection",
        group: "fill",
        description: "Draws a line along the edge of the selection: its width in pixels, its color, and whether it sits on the edge, inside it or outside it. Needs a selection (a circle or rectangle around something, an underline).",
        reach: Reach::Pixels,
        params: &[
            int("width", 1, 200, 4, "Line width, pixels"),
            color("color", [255, 0, 0], "Color"),
            choice(
                "position",
                &["center", "inside", "outside"],
                "center",
                "center = on the edge, inside, outside",
            ),
        ],
    },
    Operation {
        name: "fill_fluctuated",
        title: "Fluctuated color",
        group: "fill",
        description: "Fills with a natural, grainy variation of a color.",
        reach: Reach::Pixels,
        params: &[
            color("color", [0, 166, 166], "Color"),
            int("grain", 1, 16, 3, "Grain size, pixels"),
            int("depth", 1, 100, 50, "Variation, percent"),
            int("seed", 0, 1 << 30, 1, "Random seed"),
        ],
    },
    Operation {
        name: "gradient_line",
        title: "Gradient between points",
        group: "fill",
        description: "Fills with a gradient from one point to another, as the Gradient tool draws it: from the from color at the first point to the to color at the second; linear along the line, radial outward from the first point, reflected both ways from it.",
        reach: Reach::Pixels,
        params: &[
            Param {
                name: "points",
                kind: Kind::Points {
                    arity: 2,
                    min: 2,
                    max: 2,
                },
                help: "Start and end, pixels",
            },
            choice(
                "shape",
                &["linear", "radial", "reflected"],
                "linear",
                "Gradient shape",
            ),
            color("from", [0, 166, 166], "Start color"),
            color("to", [255, 255, 255], "End color"),
        ],
    },
    // S-4: the Shape tool's operation (not in the menus: it needs two
    // points, which the tool gives).
    Operation {
        name: "shape",
        title: "Shape",
        group: "fill",
        description: "Draws a shape between two points, as the Shape tool does: a rectangle, a rounded rectangle or an ellipse in the box the points span, or a line or an arrow (its head at the second point) from the first point to the second. Antialiased, with a stroke of the given width and color (a width of 0 draws no stroke on the closed shapes) and, with fill on, the inside in the fill color. For marking up a screenshot: a box around something, an arrow pointing at it.",
        reach: Reach::Pixels,
        params: &[
            choice(
                "kind",
                &["rectangle", "rounded", "ellipse", "line", "arrow"],
                "rectangle",
                "The shape",
            ),
            Param {
                name: "points",
                kind: Kind::Points {
                    arity: 2,
                    min: 2,
                    max: 2,
                },
                help: "Opposite corners of the box, or a line's start and end, pixels",
            },
            int("width", 0, 100, 4, "Stroke width, pixels (0 = no stroke)"),
            color("color", [255, 0, 0], "Stroke color"),
            boolean(
                "fill",
                false,
                "Fill the inside (rectangle, rounded, ellipse)",
            ),
            color("fill_color", [255, 255, 255], "Fill color"),
            int("radius", 0, 500, 12, "rounded: corner radius, pixels"),
        ],
    },
    // Geometry
    Operation {
        name: "flip",
        title: "Flip",
        group: "image",
        description: "Mirrors the selection or image.",
        reach: Reach::Pixels,
        params: &[choice(
            "axis",
            &["horizontal", "vertical"],
            "horizontal",
            "horizontal = left-right",
        )],
    },
    Operation {
        name: "resize",
        title: "Resize image",
        group: "image",
        description: "Changes the image size. Give width and/or height; a missing one keeps the proportions.",
        reach: Reach::Geometry,
        params: &[
            int("width", 0, 30000, 0, "New width (0 = from height)"),
            int("height", 0, 30000, 0, "New height (0 = from width)"),
        ],
    },
    // OM-6.
    Operation {
        name: "scan_document",
        title: "Scan document",
        group: "image",
        description: "Flattens a photographed page with an on-device model: the curves and folds of the paper straightened and its perspective undone, as a scanner would give it. The layers are merged into the result, which has the page's proportions; give the longest side of the result (a larger photo is reduced to it).",
        reach: Reach::Geometry,
        params: &[int(
            "long_side",
            256,
            4096,
            2048,
            "Longest side of the result, pixels",
        )],
    },
    Operation {
        name: "border",
        title: "Add border",
        group: "image",
        description: "Adds a frame around the picture, the same width on every side, in the background color. On layers above the bottom one the frame is transparent.",
        reach: Reach::Geometry,
        params: &[
            int("size", 1, 5000, 20, "Border width on each side, pixels"),
            color("background", [255, 255, 255], "Color of the border"),
        ],
    },
    // UX-208: frames and mats.
    Operation {
        name: "frame",
        title: "Frames",
        group: "image",
        description: "Puts a textured frame and a mat around the picture, growing the canvas for them, on a new layer \"Frame\" with a hole over the picture: oak, walnut, cherry, maple, mahogany, ebony and driftwood, bark, frost, paper, agate, malachite, marble, granite and other materials, drawn for the frame's size in each texture's colors, each side its own piece meeting the next at a mitered corner, shaded so they look lit from the light's side; a mat in a color, with a beveled cut edge. Sizes are relative to the picture's long side (Small 1/32, Medium 1/16, Large 1/8).",
        reach: Reach::Geometry,
        params: &[
            choice(
                "frame",
                &[
                    "none",
                    "oak",
                    "walnut",
                    "cherry",
                    "maple",
                    "mahogany",
                    "ebony",
                    "driftwood",
                    "bark_1",
                    "bark_2",
                    "frost",
                    "grains",
                    "grass",
                    "ice",
                    "pine",
                    "winter",
                    "bonedry",
                    "crinkle",
                    "crumple",
                    "green",
                    "mirage",
                    "mohave",
                    "rainform",
                    "agate",
                    "amethyst",
                    "anthracite",
                    "clay",
                    "granite",
                    "malachite",
                    "marble",
                    "stone",
                ],
                "oak",
                "Frame texture: wood and nature (bark_1 … winter), paper (bonedry … rainform), stone (agate … stone), or none",
            ),
            choice(
                "shape",
                &["flat", "notched", "round"],
                "flat",
                "The frame's profile",
            ),
            choice(
                "frame_size",
                &["small", "medium", "large"],
                "small",
                "Frame width: 1/32, 1/16 or 1/8 of the long side",
            ),
            choice(
                "mat_size",
                &["none", "small", "medium", "large"],
                "none",
                "Mat width: none, 1/32, 1/16 or 1/8 of the long side",
            ),
            choice(
                "mat",
                &[
                    "bondery",
                    "bubbles",
                    "canvas",
                    "ceramc",
                    "clash",
                    "crumple",
                    "goldleaf",
                    "heatmap",
                    "leather",
                    "linen",
                    "mesh",
                    "oil",
                    "painting_1",
                    "painting_2",
                    "painting_3",
                    "plain",
                    "rainform",
                    "saw",
                    "scotch",
                    "shagreen",
                    "textile",
                ],
                "plain",
                "Mat texture",
            ),
            color("mat_color", [255, 255, 255], "Mat color"),
            choice(
                "light_from",
                &[
                    "top_left",
                    "top_right",
                    "bottom_right",
                    "bottom_left",
                    "center",
                ],
                "top_left",
                "Light from",
            ),
        ],
    },
    Operation {
        name: "canvas_size",
        title: "Canvas size",
        group: "image",
        description: "Changes the canvas without resampling the picture: a new width and height (0 keeps one), with the picture kept at the anchor, so the canvas grows or is trimmed on the other sides. relative: width and height are pixels added (negative trims). New area is the background color on the bottom layer and transparent above.",
        reach: Reach::Geometry,
        params: &[
            int(
                "width",
                -30000,
                30000,
                0,
                "New width, pixels (0 keeps it); with relative, pixels added",
            ),
            int(
                "height",
                -30000,
                30000,
                0,
                "New height, pixels (0 keeps it); with relative, pixels added",
            ),
            choice(
                "anchor",
                &[
                    "top_left",
                    "top",
                    "top_right",
                    "left",
                    "center",
                    "right",
                    "bottom_left",
                    "bottom",
                    "bottom_right",
                ],
                "center",
                "Where the picture stays",
            ),
            boolean(
                "relative",
                false,
                "Width and height are added to the current size",
            ),
            color("background", [255, 255, 255], "Color of new area"),
        ],
    },
    Operation {
        name: "rotate",
        title: "Rotate image",
        group: "image",
        description: "Rotates the whole image counter-clockwise; the canvas grows to fit.",
        reach: Reach::Geometry,
        params: &[
            float("degrees", -360.0, 360.0, 90.0, "Angle, counter-clockwise"),
            color(
                "background",
                [255, 255, 255],
                "Color of the uncovered corners",
            ),
        ],
    },
    Operation {
        name: "crop",
        title: "Crop",
        group: "image",
        description: "Crops to a rectangle (or, with no rectangle, to the selection's bounds). angle turns the picture inside the crop (counter-clockwise, about the crop's center), to straighten while cropping.",
        reach: Reach::Geometry,
        params: &[
            int("x", -30000, 30000, 0, "Left"),
            int("y", -30000, 30000, 0, "Top"),
            int("width", 0, 30000, 0, "Width (0 = selection bounds)"),
            int("height", 0, 30000, 0, "Height (0 = selection bounds)"),
            float(
                "angle",
                -45.0,
                45.0,
                0.0,
                "Turn inside the crop, degrees counter-clockwise",
            ),
            color(
                "background",
                [255, 255, 255],
                "Where the turned picture leaves gaps",
            ),
            int(
                "out_width",
                0,
                30000,
                0,
                "Then resize to this width (0 = as cropped)",
            ),
            int(
                "out_height",
                0,
                30000,
                0,
                "Then resize to this height (0 = as cropped)",
            ),
        ],
    },
    Operation {
        name: "blur",
        title: "Blur",
        group: "filters",
        description: "Softens the picture. gaussian: a smooth blur of `radius` pixels; box: averages each `size` x `size` window; focus: a soft, even blur of `focus` strength.",
        reach: Reach::Pixels,
        params: &[
            choice(
                "method",
                &["gaussian", "box", "focus"],
                "gaussian",
                "How to blur",
            ),
            float(
                "radius",
                0.5,
                100.0,
                2.0,
                "gaussian: radius (standard deviation), pixels",
            ),
            int("size", 2, 15, 3, "box: window, pixels"),
            int("focus", 0, 255, 64, "focus: how strongly it blurs"),
        ],
    },
    Operation {
        name: "motion_blur",
        title: "Motion blur",
        group: "filters",
        description: "Blurs along a straight line, as if the camera or the subject moved: each pixel becomes the average along distance pixels at angle degrees (counter-clockwise from horizontal).",
        reach: Reach::Pixels,
        params: &[
            int(
                "angle",
                -90,
                90,
                0,
                "Direction, degrees counter-clockwise from horizontal",
            ),
            int("distance", 1, 999, 10, "Length of the movement, pixels"),
        ],
    },
    Operation {
        name: "reduce_noise",
        title: "Reduce noise",
        group: "filters",
        description: "Removes noise, specks and grain. edge_preserving (default): averages only similar neighbors, for the grain of a dark or high-ISO photo; edge_preserving_contrast: the same plus a contrast boost; median: removes specks, dust and scratches, keeping edges; specks: replaces only isolated outlier pixels; harmonic: removes bright specks, keeping dark detail.",
        reach: Reach::Pixels,
        params: &[
            choice(
                "method",
                &[
                    "median",
                    "specks",
                    "harmonic",
                    "edge_preserving",
                    "edge_preserving_contrast",
                ],
                // UX-102: on a noisy photo it gains 3.4 dB, the median 0.5.
                "edge_preserving",
                "How to find and remove noise",
            ),
            int("size", 2, 63, 3, "Window, pixels (median: at most 15)"),
            int(
                "gap",
                0,
                255,
                48,
                "specks, edge preserving: how many levels count as similar",
            ),
            int("degree", 0, 100, 35, "specks: how aggressive, %"),
            int(
                "contrast",
                0,
                100,
                20,
                "edge_preserving_contrast: contrast boost, %",
            ),
        ],
    },
    Operation {
        name: "dust_and_scratches",
        title: "Dust & scratches",
        group: "enhance",
        description: "Removes dust, specks and thin scratches, as on a scan: a pixel is replaced by the median of the square radius pixels around it, but only where it differs from that median by more than threshold. Raise radius until the dust goes, then threshold until the texture comes back.",
        reach: Reach::Pixels,
        params: &[
            int("radius", 1, 100, 1, "Size of the specks to remove, pixels"),
            int(
                "threshold",
                0,
                255,
                0,
                "How different a pixel must be to count as dust",
            ),
        ],
    },
];

/// Operations kept only behind their successors
/// (docs/requirements/commands-audit.md, C-7): not listed, not offered.
const RETIRED: &[&str] = &[
    "despeckle",
    "true_despeckle",
    "harmonic_smooth",
    "sigma_filter",
    "sharpsmooth",
    "sharpen",
    "heavy_sharpen",
    "smooth",
    "focus",
    "gamma",
    "shadows_up",
    "local_contrast",
    "local_decontrast",
    "deinterlace",
    "layer",
];

/// Every operation, retired ones included.
fn every() -> impl Iterator<Item = &'static Operation> {
    OPERATIONS
        .iter()
        .chain(super::fx::OPERATIONS)
        .chain(super::develop::OPERATIONS)
        .chain(super::develop::GEOMETRY)
}

/// Every operation: the classic ones, then the effects (`fx`), then the
/// develop ones; retired operations are left out.
pub fn all() -> impl Iterator<Item = &'static Operation> {
    every().filter(|o| !RETIRED.contains(&o.name))
}

/// UX-188: operations that run a model on this computer, so only the
/// desktop app has them.
pub const NEEDS_DESKTOP: &[&str] = &[
    "upscale",
    "lens_blur",
    "remove_object",
    "remove_text",
    "scan_document",
    "denoise",
    "jpeg_ai",
    "colorize_ai",
    "line_drawing",
    "outline_ai",
    "cartoon_portrait",
    "styles_ai",
    "beauty",
    "reshape_face",
];

thread_local! {
    /// Tests: this thread's app shows what the browser shows.
    static WEB_VIEW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Does this build show what the browser shows (no model commands)? The
/// web build does; a test can ask the same of the desktop one.
pub fn web_view() -> bool {
    // PIXTORIUM_WEB_VIEW=1 shows the desktop app as the browser shows it,
    // for looking at the browser's menus without a browser.
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(target_arch = "wasm32")
        || WEB_VIEW.with(std::cell::Cell::get)
        || *ENV.get_or_init(|| std::env::var_os("PIXTORIUM_WEB_VIEW").is_some())
}

#[doc(hidden)]
pub fn set_web_view_for_test(on: bool) {
    WEB_VIEW.with(|w| w.set(on));
}

/// UX-188: is `op` offered in this build's menus and search?
pub fn here(op: &Operation) -> bool {
    here_on(op, web_view())
}

/// UX-327: is `op` one the browser only teases: listed in the menus and the
/// search, marked "Desktop", and choosing it says what the desktop app does?
pub fn teaser(op: &Operation) -> bool {
    web_view() && NEEDS_DESKTOP.contains(&op.name)
}

pub fn here_on(op: &Operation, web: bool) -> bool {
    !(web && NEEDS_DESKTOP.contains(&op.name))
}

/// AE-11: operations that are slow or work on the picture itself (a model,
/// a click on a spot), so they are made as a step and never as an
/// adjustment layer, which would run them again at every change below it.
pub const NOT_ADJUSTMENTS: &[&str] = &[
    "remove_object",
    "remove_text",
    "heal",
    "red_eye",
    "lens_blur",
    "denoise",
    "jpeg_ai",
    "colorize_ai",
    "line_drawing",
    "outline_ai",
    "cartoon_portrait",
    "styles_ai",
    "beauty",
    "reshape_face",
];

/// OM-14: is the effect of `op` (with `params`) made from a small
/// neighborhood, so that the brush can make it where it paints (Denoise and
/// the fine Line drawing) instead of for the whole picture?
pub fn is_local(op: &Operation, params: &Map<String, Value>) -> bool {
    match op.name {
        "denoise" | "jpeg_ai" | "outline_ai" => true,
        "line_drawing" => params.get("style").and_then(Value::as_str) != Some("bold"),
        _ => false,
    }
}

/// OM-14: the effect of a local operation (see [`is_local`]) on `rect` of
/// `src` only, at full strength of its settings: `rect.w` by `rect.h`.
#[cfg(not(target_arch = "wasm32"))]
pub fn local_region(
    op: &Operation,
    params: &Map<String, Value>,
    src: &Image,
    rect: Rect,
) -> Result<Image, String> {
    let images = Images::new();
    let a = Args::new(op, params, &images)?;
    match op.name {
        "denoise" => super::develop::denoise_region(src, rect, a.int("strength")? as f32 / 100.0),
        "jpeg_ai" => super::develop::jpeg_region(src, rect, a.int("strength")? as f32 / 100.0),
        "line_drawing" => super::develop::line_drawing_region(
            src,
            rect,
            a.choice("style")? == "bold",
            a.color("ink")?,
            a.color("paper")?,
            a.int("strength")? as f32 / 100.0,
        ),
        "outline_ai" => super::develop::outline_region(
            src,
            rect,
            a.int("detail")? as f32 / 100.0,
            a.int("thickness")? as f32 / 100.0,
            a.color("ink")?,
            a.color("paper")?,
            a.int("strength")? as f32 / 100.0,
        ),
        other => Err(format!("{other} is not made a region at a time")),
    }
}

pub fn find(name: &str) -> Option<&'static Operation> {
    all().find(|o| o.name == name)
}

/// UX-103: what History says for an operation: its title, and up to
/// two settings that differ from the default, "Light (exposure 0.5)", so
/// thirty steps of the same operation can be told apart. Colors, point
/// lists, images and long words are left out.
pub fn history_text(op: &Operation, params: &Map<String, Value>) -> String {
    // S-2: a shape's step is named after its kind ("Rectangle", "Arrow").
    if op.name == "shape" {
        let kind = params.get("kind").and_then(Value::as_str).unwrap_or("");
        return crate::ops::shapes::Kind::from_name(kind)
            .unwrap_or_default()
            .title()
            .to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    for par in op.params {
        let Some(v) = params.get(par.name) else {
            continue;
        };
        let shown = match (&par.kind, v) {
            (Kind::Int { default, .. }, Value::Number(n)) if n.as_i64() != Some(*default) => {
                n.to_string()
            }
            (Kind::Float { default, .. }, Value::Number(n))
                if n.as_f64().is_some_and(|x| (x - default).abs() > 1e-9) =>
            {
                let x = n.as_f64().unwrap_or(0.0);
                format!("{}", (x * 100.0).round() / 100.0)
            }
            (Kind::Choice { default, .. }, Value::String(s))
                if s != default && s.chars().count() <= 18 =>
            {
                s.replace('_', " ")
            }
            (Kind::Bool { default }, Value::Bool(b)) if b != default => {
                (if *b { "on" } else { "off" }).to_string()
            }
            _ => continue,
        };
        parts.push(format!("{} {shown}", par.name.replace('_', " ")));
        if parts.len() == 2 {
            break;
        }
    }
    if parts.is_empty() {
        op.title.to_string()
    } else {
        format!("{} ({})", op.title, parts.join(", "))
    }
}

/// A retired operation, run behind its successor.
fn retired(name: &str) -> &'static Operation {
    every()
        .find(|o| o.name == name)
        .expect("a retired operation")
}

/// An operation, its parameters, and a note when an old name was replaced.
pub type Resolved = (&'static Operation, Map<String, Value>, Option<String>);

/// The operation to run instead, and its parameters.
type Delegated = (&'static Operation, Map<String, Value>);

/// AS-75: when none of the parameters given belong to `op` and exactly one
/// other operation has all of them, that operation was meant
/// (`color_balance {method: manual, temperature: -30}` is `white_balance`:
/// the default model asked for "cooler" that way two tries in three).
fn owner_of_all(op: &Operation, params: &Map<String, Value>) -> Option<&'static Operation> {
    if params.is_empty() || params.keys().any(|k| op.params.iter().any(|p| p.name == k)) {
        return None;
    }
    let mut owners = all().filter(|o| {
        o.name != op.name && params.keys().all(|k| o.params.iter().any(|p| p.name == k))
    });
    let one = owners.next()?;
    owners.next().is_none().then_some(one)
}

/// AS-73: parameters nested under the operation's own name (`light
/// {light: {exposure: -0.3}}`, which the default model wrote for "make it
/// darker" half the time) are the parameters, one level up.
fn unnested(op: &Operation, params: &Map<String, Value>) -> Option<Map<String, Value>> {
    if params.len() != 1 || op.params.iter().any(|p| p.name == op.name) {
        return None;
    }
    params.get(op.name)?.as_object().cloned()
}

/// UX-232: parameters an operation no longer has, dropped with a note
/// (Oil paint's brush settings).
const RETIRED_PARAMS: &[(&str, &[&str])] = &[
    ("oil_paint", DABS),
    // UX-233.
    ("gouache", DABS),
    // UX-349: Bristles went into Relief.
    ("stroke_paint", &["bristles"]),
    // UX-239: the scattered-pixel versions' settings.
    ("splash", &["involve"]),
    ("black_hole", &["involve", "seed"]),
];

/// The brush dab settings.
const DABS: &[&str] = &[
    "step",
    "random",
    "angle",
    "aspect",
    "edge",
    "brush",
    "auto_angle",
];

/// UX-231: options renamed: (operation, parameter, old, new).
const OLD_OPTIONS: &[(&str, &str, &str, &str)] = &[
    ("fill_texture", "method", "factured", "fractured"),
    // UX-234.
    ("texture", "kind", "eroded", "slate"),
];

/// An operation by name, old names included (C-7): the operation, its
/// parameters, and a note when an old name was replaced.
pub fn resolve(name: &str, params: &Map<String, Value>) -> Result<Resolved, String> {
    if let Some(op) = find(name) {
        // UX-232: settings the operation no longer has.
        let mut kept = params.clone();
        let mut dropped = Vec::new();
        for (o, names) in RETIRED_PARAMS {
            if op.name == *o {
                for n in *names {
                    if kept.remove(*n).is_some() {
                        dropped.push(*n);
                    }
                }
            }
        }
        let retired = (!dropped.is_empty())
            .then(|| format!("{name} no longer has {}: left out", dropped.join(", ")));
        let params = &kept;
        // AS-73 first: `{name: {…}}` is this operation's own parameters,
        // even when another operation has a parameter called `name`
        // (Cutout's blur took `{"blur": {…}}` from Blur).
        if let Some(inner) = unnested(op, params) {
            return Ok((
                op,
                inner,
                Some(format!(
                    "the parameters of {name} go directly in `parameters`, not under `{name}`: I used them"
                )),
            ));
        }
        if let Some(owner) = owner_of_all(op, params) {
            return Ok((
                owner,
                params.clone(),
                Some(format!(
                    "{name} has none of those parameters; they are {}'s, so I ran {}",
                    owner.name, owner.name
                )),
            ));
        }
        // UX-231: an option's old name.
        let mut params = params.clone();
        // G-7: Straighten's corners were two switches, `crop` and
        // `fill_corners`; a macro or an agent with them runs as it did.
        if op.name == "straighten" && !params.contains_key("corners") {
            let fill = params.remove("fill_corners").and_then(|v| v.as_bool()) == Some(true);
            let crop = params.remove("crop").map(|v| v.as_bool() != Some(false));
            let corners = match (fill, crop) {
                (true, _) => Some("fill_in"),
                (false, Some(true)) => Some("crop"),
                (false, Some(false)) => Some("color"),
                (false, None) => None,
            };
            if let Some(c) = corners {
                params.insert("corners".into(), json!(c));
            }
        }
        for (o, k, was, now) in OLD_OPTIONS {
            if op.name == *o && params.get(*k).and_then(Value::as_str) == Some(*was) {
                params.insert(k.to_string(), json!(now));
            }
        }
        return Ok((op, params, retired));
    }
    let get = |k: &str| params.get(k).cloned();
    let mut p = Map::new();
    let mut put = |k: &str, v: Option<Value>| {
        if let Some(v) = v {
            p.insert(k.into(), v);
        }
    };
    // UX-314: Blur only blurs. The old Focus with a negative value sharpened;
    // a macro that has one still runs exactly as it did.
    if name == "focus"
        && params
            .get("focus")
            .and_then(Value::as_i64)
            .is_some_and(|f| f < 0)
    {
        return Ok((
            retired("focus"),
            params.clone(),
            Some("a negative focus sharpens, which Blur no longer does; ran it as before (Unsharp mask sharpens with more control)".to_string()),
        ));
    }
    let new = match name {
        "despeckle" | "true_despeckle" | "harmonic_smooth" | "sigma_filter" | "sharpsmooth" => {
            let method = match name {
                "despeckle" => "median",
                "true_despeckle" => "specks",
                "harmonic_smooth" => "harmonic",
                "sigma_filter" => "edge_preserving",
                _ => "edge_preserving_contrast",
            };
            put("method", Some(json!(method)));
            for k in ["size", "gap", "degree", "contrast"] {
                put(k, get(k));
            }
            "reduce_noise"
        }
        "sharpen" | "heavy_sharpen" => {
            put(
                "preset",
                Some(json!(if name == "sharpen" { "mild" } else { "strong" })),
            );
            "unsharp_mask"
        }
        "smooth" => {
            put("method", Some(json!("box")));
            put("size", get("size"));
            "blur"
        }
        "focus" => {
            put("method", Some(json!("focus")));
            put("focus", get("focus"));
            "blur"
        }
        "gamma" => {
            let on = |k: &str| params.get(k).and_then(Value::as_bool).unwrap_or(true);
            let chans: Vec<&str> = ["red", "green", "blue"]
                .into_iter()
                .filter(|c| on(c))
                .collect();
            let channel = match chans.len() {
                3 => "rgb",
                1 => chans[0],
                _ => {
                    return Err(crate::i18n::en_args(
                        "gamma on two channels was retired; use Levels or Curves",
                        &[],
                    ));
                }
            };
            let g = params.get("gamma").and_then(Value::as_f64).unwrap_or(1.0);
            put("channel", Some(json!(channel)));
            put("gamma", Some(json!(g.clamp(0.1, 9.99))));
            "levels"
        }
        "shadows_up" => {
            put("shadows", get("percent").or(Some(json!(50))));
            "light"
        }
        "local_contrast" => {
            let c = params.get("contrast").and_then(Value::as_i64).unwrap_or(4);
            put("amount", Some(json!((c * 3).min(100))));
            "clarity"
        }
        // UX-233: the Automatic brush is Gouache; its dab
        // settings are left out.
        "automatic_brush" => {
            for k in ["size", "strokes", "flatness", "seed"] {
                put(k, get(k));
            }
            "gouache"
        }
        "local_decontrast" => {
            let d = params.get("degree").and_then(Value::as_i64).unwrap_or(50);
            put("amount", Some(json!(-(d / 2))));
            "clarity"
        }
        "deinterlace" | "layer" => {
            return Err(format!("`{name}` was retired and has no successor"));
        }
        other => return Err(format!("unknown operation `{other}`; see list_operations")),
    };
    let op = find(new).expect("a successor");
    let note = format!("`{name}` is now {}", op.title);
    Ok((op, p, Some(note)))
}

/// The merged operations run the retired ones they replace, exactly (C-1 ..
/// C-3): the operation to run instead and its parameters.
fn delegate(op: &Operation, a: &Args) -> Result<Option<Delegated>, String> {
    let mut p = Map::new();
    let inner = match op.name {
        "reduce_noise" => {
            let (name, keys): (&str, &[&str]) = match a.choice("method")? {
                "median" => ("despeckle", &["size"]),
                "specks" => ("true_despeckle", &["degree", "gap", "size"]),
                "harmonic" => ("harmonic_smooth", &["size"]),
                "edge_preserving" => ("sigma_filter", &["gap", "size"]),
                _ => ("sharpsmooth", &["contrast", "gap", "size"]),
            };
            let inner = retired(name);
            for k in keys {
                let v = a.int(k)?;
                // Within the old operation's own range.
                let (lo, hi) = inner
                    .params
                    .iter()
                    .find_map(|q| match (q.name == *k, q.kind) {
                        (true, Kind::Int { min, max, .. }) => Some((min, max)),
                        _ => None,
                    })
                    .unwrap_or((v, v));
                p.insert((*k).into(), json!(v.clamp(lo, hi)));
            }
            inner
        }
        "blur" => match a.choice("method")? {
            "box" => {
                p.insert("size".into(), json!(a.int("size")?));
                retired("smooth")
            }
            "focus" => {
                p.insert("focus".into(), json!(a.int("focus")?));
                retired("focus")
            }
            _ => return Ok(None),
        },
        "unsharp_mask" => match a.choice("preset")? {
            "mild" => retired("sharpen"),
            "strong" => retired("heavy_sharpen"),
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    Ok(Some((inner, p)))
}

/// JSON Schema of an operation's parameters.
pub fn schema(op: &Operation) -> Value {
    let mut props = Map::new();
    for p in op.params {
        let v = match p.kind {
            Kind::Int { min, max, default } => {
                json!({"type": "integer", "minimum": min, "maximum": max, "default": default, "description": p.help})
            }
            Kind::Float { min, max, default } => {
                json!({"type": "number", "minimum": min, "maximum": max, "default": default, "description": p.help})
            }
            Kind::Color { default } => json!({
                "type": "string", "pattern": "^#[0-9a-fA-F]{6}$",
                "default": to_hex(default), "description": p.help
            }),
            Kind::Choice { options, default } => {
                json!({"type": "string", "enum": options, "default": default, "description": p.help})
            }
            Kind::Bool { default } => {
                json!({"type": "boolean", "default": default, "description": p.help})
            }
            Kind::Image => {
                json!({"type": "string", "description": format!("{} (id of an open image)", p.help)})
            }
            Kind::Points { arity, min, max } => json!({
                "type": "array", "minItems": min, "maxItems": max, "description": p.help,
                "items": {"type": "array", "items": {"type": "number"}, "minItems": arity, "maxItems": arity}
            }),
        };
        props.insert(p.name.into(), v);
    }
    let required: Vec<&str> = op
        .params
        .iter()
        .filter(|p| matches!(p.kind, Kind::Image) && !optional_image(p))
        .map(|p| p.name)
        .collect();
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

pub fn to_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

pub fn parse_color(s: &str) -> Option<Rgb> {
    let h = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

/// Parameters read and validated against an operation's declaration.
/// Other open images an operation may refer to, by id.
pub type Images = BTreeMap<String, Image>;

/// The ids of other images `params` refers to (for the caller to supply).
/// Does `op` work with other open images (Calculate, Stitch, ...)?
/// An image parameter that may be left out (its help says "Optional").
pub fn optional_image(p: &Param) -> bool {
    matches!(p.kind, Kind::Image) && p.help.starts_with("Optional")
}

pub fn uses_other_images(op: &Operation) -> bool {
    op.params.iter().any(|p| matches!(p.kind, Kind::Image))
}

pub fn image_refs(op: &Operation, params: &Map<String, Value>) -> Vec<String> {
    op.params
        .iter()
        .filter(|p| matches!(p.kind, Kind::Image))
        .filter_map(|p| params.get(p.name).and_then(Value::as_str).map(String::from))
        .collect()
}

pub struct Args<'a> {
    op: &'a Operation,
    v: &'a Map<String, Value>,
    images: &'a Images,
}

/// AS-44: the error for a parameter an operation does not have: what it
/// does have, each with its range and default, and the near matches first
/// (a model asked color_balance for `blue_level`; the `…_yellow_blue` ones
/// are what it meant).
fn unknown_parameter(op: &Operation, bad: &str) -> String {
    let words: Vec<&str> = bad.split('_').filter(|w| w.len() > 2).collect();
    // A generic word (`name`, `style`, `type`…) for the one thing to choose
    // means the operation's choice parameter (look {name: "sunset"}).
    let generic = [
        "name", "type", "style", "kind", "preset", "option", "value", "mode",
    ];
    let near: Vec<&str> = op
        .params
        .iter()
        .filter(|p| {
            words.iter().any(|w| p.name.contains(w))
                || (generic.contains(&bad) && matches!(p.kind, Kind::Choice { .. }))
        })
        .map(|p| p.name)
        .collect();
    let has: Vec<String> = op
        .params
        .iter()
        .map(|p| match p.kind {
            Kind::Int { min, max, default } => {
                format!("{} ({min}..{max}, default {default})", p.name)
            }
            Kind::Float { min, max, default } => {
                format!("{} ({min}..{max}, default {default})", p.name)
            }
            Kind::Choice { options, default } => {
                format!(
                    "{} (one of {}, default {default})",
                    p.name,
                    options.join("|")
                )
            }
            Kind::Bool { default } => format!("{} (true or false, default {default})", p.name),
            Kind::Color { default: [r, g, b] } => {
                format!(
                    "{} (a color as #rrggbb, default #{r:02x}{g:02x}{b:02x})",
                    p.name
                )
            }
            _ => p.name.to_string(),
        })
        .collect();
    let mean = if near.is_empty() {
        String::new()
    } else {
        format!(" Did you mean {}?", near.join(" or "))
    };
    // AS-72: a name that is another operation (parameters nested under the
    // operation's own name: color_balance {white_balance: {...}}), or a
    // parameter another operation has (temperature belongs to white_balance).
    let elsewhere = if find(bad).is_some() {
        format!(
            " `{bad}` is an operation of its own: use it as the operation, and give parameters directly, not nested."
        )
    } else {
        let owners: Vec<&str> = all()
            .filter(|o| o.name != op.name && o.params.iter().any(|p| p.name == bad))
            .map(|o| o.name)
            .take(3)
            .collect();
        if owners.is_empty() {
            String::new()
        } else {
            format!(" `{bad}` belongs to {}.", owners.join(" or "))
        }
    };
    format!(
        "{}: unknown parameter `{bad}`.{elsewhere}{mean} It has: {}",
        op.name,
        has.join("; ")
    )
}

/// Checks parameters without running: names known, values of the right
/// kind and range (image references are not resolved).
pub fn check(op: &Operation, params: &Map<String, Value>) -> Result<(), String> {
    let images = Images::new();
    let a = Args::new(op, params, &images)?;
    for p in op.params {
        match p.kind {
            Kind::Int { .. } => drop(a.int(p.name)?),
            Kind::Float { .. } => drop(a.float(p.name)?),
            Kind::Color { .. } => drop(a.color(p.name)?),
            Kind::Choice { .. } => drop(a.choice(p.name)?),
            Kind::Bool { .. } => drop(a.boolean(p.name)?),
            Kind::Points { .. } => drop(a.points(p.name)?),
            Kind::Image => {}
        }
    }
    Ok(())
}

impl<'a> Args<'a> {
    pub fn new(
        op: &'a Operation,
        v: &'a Map<String, Value>,
        images: &'a Images,
    ) -> Result<Self, String> {
        for k in v.keys() {
            if !op.params.iter().any(|p| p.name == k) {
                return Err(unknown_parameter(op, k));
            }
        }
        Ok(Args { op, v, images })
    }

    /// Whether the call names `name` itself (not left to its default).
    pub fn has(&self, name: &str) -> bool {
        self.v.get(name).is_some_and(|v| !v.is_null())
    }

    fn decl(&self, name: &str) -> Param {
        match self.op.params.iter().find(|p| p.name == name) {
            Some(p) => *p,
            // A catalog bug, caught by `every_operation_runs_with_defaults`.
            None => panic!(
                "{}: parameter `{name}` is read but not declared",
                self.op.name
            ),
        }
    }

    pub fn int(&self, name: &str) -> Result<i64, String> {
        let Kind::Int { min, max, default } = self.decl(name).kind else {
            unreachable!()
        };
        match self.v.get(name) {
            None | Some(Value::Null) => Ok(default),
            Some(x) => {
                // A whole number, also written as 4.0; not 4.5 (AS-98).
                let n = x
                    .as_i64()
                    .or_else(|| {
                        x.as_f64()
                            .filter(|f| f.is_finite() && f.fract() == 0.0)
                            .map(|f| f as i64)
                    })
                    .ok_or(format!("{name}: expected a whole number, not {x}"))?;
                if n < min || n > max {
                    return Err(format!("{name}: {n} is outside {min}..={max}"));
                }
                Ok(n)
            }
        }
    }

    pub fn float(&self, name: &str) -> Result<f64, String> {
        let Kind::Float { min, max, default } = self.decl(name).kind else {
            unreachable!()
        };
        match self.v.get(name) {
            None | Some(Value::Null) => Ok(default),
            Some(x) => {
                let f = x
                    .as_f64()
                    .filter(|f| f.is_finite())
                    .ok_or(format!("{name}: expected a number"))?;
                if f < min || f > max {
                    return Err(format!("{name}: {f} is outside {min}..={max}"));
                }
                Ok(f)
            }
        }
    }

    pub fn color(&self, name: &str) -> Result<Rgb, String> {
        let Kind::Color { default } = self.decl(name).kind else {
            unreachable!()
        };
        match self.v.get(name) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::String(s)) => {
                parse_color(s).ok_or(format!("{name}: expected #rrggbb, got {s:?}"))
            }
            Some(_) => Err(format!("{name}: expected a #rrggbb string")),
        }
    }

    pub fn choice(&self, name: &str) -> Result<&'static str, String> {
        let Kind::Choice { options, default } = self.decl(name).kind else {
            unreachable!()
        };
        match self.v.get(name) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::String(s)) => {
                options
                    .iter()
                    .find(|o| **o == s.as_str())
                    .copied()
                    .ok_or(format!(
                        "{name}: {s:?} is not one of {}",
                        options.join(", ")
                    ))
            }
            Some(_) => Err(format!("{name}: expected a string")),
        }
    }

    /// Another open image, by the id given for `name`.
    pub fn image(&self, name: &str) -> Result<&'a Image, String> {
        let Kind::Image = self.decl(name).kind else {
            unreachable!()
        };
        let id = self
            .v
            .get(name)
            .and_then(Value::as_str)
            .ok_or(format!("{name}: give the id of an open image"))?;
        self.images
            .get(id)
            .ok_or(format!("{name}: no open image `{id}`"))
    }

    /// An optional other image: `None` when none is given.
    pub fn image_opt(&self, name: &str) -> Result<Option<&'a Image>, String> {
        match self.v.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(_) => self.image(name).map(Some),
        }
    }

    /// A list of points, each `arity` finite numbers.
    pub fn points(&self, name: &str) -> Result<Vec<Vec<f64>>, String> {
        let Kind::Points { arity, min, max } = self.decl(name).kind else {
            unreachable!()
        };
        let list = match self.v.get(name) {
            None | Some(Value::Null) => Vec::new(),
            // One point written without the list around it: `[340, 620]`
            // for `[[340, 620]]` (AS-77).
            Some(Value::Array(a)) if a.len() == arity && a.iter().all(Value::is_number) => {
                vec![Value::Array(a.clone())]
            }
            Some(Value::Array(a)) => a.clone(),
            Some(_) => {
                return Err(format!(
                    "{name}: expected a list of [{}] arrays",
                    ["x", "y", "dx", "dy"][..arity.min(4)].join(", ")
                ));
            }
        };
        if list.len() < min || list.len() > max {
            let how_many = if min == max {
                format!("{min}")
            } else {
                format!("{min} to {max}")
            };
            let point = ["x", "y", "dx", "dy"][..arity.min(4)].join(", ");
            return Err(match list.len() {
                0 => format!("{name}: give {how_many} points, each [{point}]"),
                n => format!("{name}: give {how_many} points, each [{point}]; {n} were given"),
            });
        }
        list.iter()
            .map(|pt| {
                let v: Option<Vec<f64>> = pt.as_array().map(|a| {
                    a.iter()
                        .filter_map(Value::as_f64)
                        .filter(|f| f.is_finite())
                        .collect()
                });
                v.filter(|v| v.len() == arity)
                    .ok_or(format!("{name}: each point must be {arity} numbers"))
            })
            .collect()
    }

    pub fn boolean(&self, name: &str) -> Result<bool, String> {
        let Kind::Bool { default } = self.decl(name).kind else {
            unreachable!()
        };
        match self.v.get(name) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(format!("{name}: expected true or false")),
        }
    }
}

/// A setting that is found from the picture itself (`straighten` with
/// `auto`) is found once, from the whole visible picture, and written into
/// the parameters; a geometry operation runs on every layer and mask
/// separately, and each must turn by the same angle.
pub fn resolve_auto(
    op: &Operation,
    params: &Map<String, Value>,
    flat: &Image,
) -> Result<Map<String, Value>, String> {
    let mut p = params.clone();
    if op.name == "straighten" && p.get("auto").and_then(Value::as_bool) == Some(true) {
        let angle = crate::ops::develop::geometry::detect_tilt(flat).ok_or(
            crate::i18n::n_(
                    "Straighten found no horizon or long straight edges to level by: turn off Auto and set the angle by hand.",
                ),
        )?;
        p.insert("angle".into(), json!(angle));
        p.insert("auto".into(), json!(false));
    }
    Ok(p)
}

/// The selection's bounding box, or `None` when nothing is selected.
pub fn mask_bounds(m: &Mask) -> Option<Rect> {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..m.h {
        let row = &m.data[y * m.w..(y + 1) * m.w];
        if let Some(a) = row.iter().position(|&v| v != 0) {
            let b = row.iter().rposition(|&v| v != 0).unwrap_or(a);
            x0 = x0.min(a);
            x1 = x1.max(b);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
    }
    (x0 != usize::MAX).then(|| Rect {
        x: x0,
        y: y0,
        w: x1 - x0 + 1,
        h: y1 - y0 + 1,
    })
}

/// Runs a pixel operation over `roi`, returning a full-size processed image
/// (the caller blends it through the selection).
fn run_pixels(
    op: &Operation,
    a: &Args,
    src: &Image,
    roi: Rect,
    mask: &Mask,
    selected: bool,
) -> Result<Image, String> {
    if op.name == "triangulate" {
        return Ok(crate::ops::triangulate::triangulate(
            src,
            roi,
            &crate::ops::triangulate::Params {
                detail: a.int("detail")? as u32,
                edges: a.int("edges")? as u32,
                smooth: a.choice("shading")? == "smooth",
                seed: a.int("seed")? as u32,
            },
        ));
    }
    if op.name == "vectorize" {
        return Ok(crate::ops::vectorize::vectorize(
            src,
            roi,
            &crate::ops::vectorize::Params {
                detail: a.int("detail")? as u8,
                smoothness: a.int("smoothness")? as u8,
            },
        ));
    }
    if op.name == "crystallize" {
        return Ok(crate::ops::effects::crystallize(
            src,
            roi,
            a.int("cell")? as usize,
        ));
    }
    if op.name == "picture_hose" {
        let (placed, stamps, opacity) = hose_parts(a)?;
        return Ok(crate::ops::hose::render(src, &placed, &stamps, opacity).0);
    }
    if op.name == "cutout" {
        use crate::ops::fx::painterly::cutout as cu;
        let p = cutout_params(a)?;
        // UX-235: with nothing selected, a frame.
        if !selected {
            return Ok(cu::framed(
                src,
                &p,
                a.int("frame")? as i32,
                a.color("frame_color")?,
            ));
        }
        return Ok(cu::cutout(src, roi, mask, &p));
    }
    if op.name == "buttonize" {
        // The bevel follows the selection's shape (a full mask when
        // nothing is selected bevels the picture's border).
        return Ok(crate::ops::fx::painterly::buttonize::buttonize(
            src,
            roi,
            mask,
            a.int("angle")? as f32,
            a.int("border")? as u32,
            a.int("contrast")? as u32,
        ));
    }
    if op.name == "blur" {
        // Gaussian (the other methods run the retired operations).
        return Ok(crate::ops::filters::gaussian_blur(
            src,
            roi,
            a.float("radius")? as f32,
        ));
    }
    if op.name == "motion_blur" {
        return Ok(crate::ops::filters::motion_blur(
            src,
            roi,
            a.int("angle")? as f32,
            a.int("distance")? as u32,
        ));
    }
    if let Some(r) = super::develop::run(op, a, src, roi) {
        return r;
    }
    if op.name == "jpeg_artifacts" {
        let grid = crate::ops::filters::jpeg_grid(src).ok_or_else(|| {
            crate::i18n::en_args(
                "This picture shows no JPEG block grid, so there are no blocks to remove.",
                &[],
            )
        })?;
        return Ok(crate::ops::filters::jpeg_deblock(
            src,
            roi,
            grid,
            a.int("strength")? as u32,
        ));
    }
    if let Some(r) = super::fx::run(op, a, src, roi) {
        return r;
    }
    if op.name == "gradient_line" {
        let p = a.points("points")?;
        let shape = match a.choice("shape")? {
            "radial" => crate::ops::fill::Shape::Radial,
            "reflected" => crate::ops::fill::Shape::Reflected,
            _ => crate::ops::fill::Shape::Linear,
        };
        return Ok(crate::ops::fill::gradient_between(
            src,
            roi,
            (p[0][0], p[0][1]),
            (p[1][0], p[1][1]),
            shape,
            a.color("from")?,
            a.color("to")?,
        ));
    }
    if op.name == "shape" {
        return Ok(shape_of(a)?.draw(src, roi));
    }
    if op.name == "dust_and_scratches" {
        return Ok(crate::ops::filters::dust_and_scratches(
            src,
            roi,
            a.int("radius")? as usize,
            a.int("threshold")? as u8,
        ));
    }
    let mut p = OpParams::default();
    let mut seed = 1u32;
    let cmd = match op.name {
        "brightness_contrast" => {
            p.tv = (
                a.int("contrast")? as i32,
                a.int("brightness")? as i32,
                a.int("saturation")? as i32,
            );
            Cmd::RgbTv
        }
        "gamma" => {
            p.gamma = a.float("gamma")?;
            p.gamma_rgb = [a.boolean("red")?, a.boolean("green")?, a.boolean("blue")?];
            Cmd::Gamma
        }
        "auto_levels" => {
            p.clip = a.float("clip")? as f32;
            Cmd::Expand
        }
        "equalize" => Cmd::Equalization,
        "smooth" | "despeckle" | "minimum" | "maximum" | "clean_background" => {
            let s = a.int("size")? as usize;
            p.filter = FilterSize::new(s, s);
            match op.name {
                "smooth" => Cmd::Smoothing,
                "despeckle" => Cmd::SpotRemoving,
                "minimum" => Cmd::Minimum,
                "maximum" => Cmd::Maximum,
                _ => Cmd::CleaningBackground,
            }
        }
        "sharpen" => Cmd::Sharpening,
        "heavy_sharpen" => Cmd::HeavySharpening,
        "outline" => Cmd::ContourOutlining,
        "mosaic" | "faceted_glass" | "scatter" => {
            let t = (a.int("tile")? as usize)
                .min(roi.w.max(2))
                .min(roi.h.max(2))
                .max(2);
            p.filter = FilterSize::new(t, t);
            if op.name == "scatter" {
                seed = a.int("seed")? as u32;
            }
            match op.name {
                "mosaic" => Cmd::Mosaic,
                "faceted_glass" => Cmd::FacetedGlass,
                _ => Cmd::Scatter,
            }
        }
        "deform" => {
            let k = a.choice("kind")?;
            let i = DEFORM_KINDS.iter().position(|x| *x == k).unwrap_or(0);
            p.mirror = MirrorKind::ALL[i];
            p.distortion = a.int("distortion")? as u32;
            p.dsize = a.int("waves")? as u32;
            Cmd::Deformations
        }
        "fill" => {
            p.color = a.color("color")?;
            Cmd::FillPlain
        }
        "redact" => match a.choice("style")? {
            "tiles" => {
                let t = (a.int("tile")? as usize)
                    .min(roi.w.max(2))
                    .min(roi.h.max(2))
                    .max(2);
                p.filter = FilterSize::new(t, t);
                Cmd::Mosaic
            }
            _ => {
                p.color = a.color("color")?;
                Cmd::FillPlain
            }
        },
        "fill_fluctuated" => {
            p.color = a.color("color")?;
            p.fluct.grain = a.int("grain")? as i32;
            p.fluct.depth = a.int("depth")? as i32;
            seed = a.int("seed")? as u32;
            Cmd::FillFluctuated
        }
        "flip" => match a.choice("axis")? {
            "vertical" => Cmd::FlipV,
            _ => Cmd::FlipH,
        },
        other => return Err(format!("{other}: not a pixel operation")),
    };
    let mut rng = LcgRand::new(seed);
    let scope = if selected {
        Scope::Selection { elliptic: false }
    } else {
        Scope::Whole
    };
    let mut ctx = Ctx {
        scope,
        mask,
        rng: &mut rng,
        backup: None,
    };
    Ok(apply::apply(cmd, &p, src, roi, &mut ctx))
}

/// Operations that look the same on a smaller copy of the picture: per
/// pixel, or with sizes relative to the picture (UX-56).
pub fn scale_free(op: &Operation) -> bool {
    matches!(
        op.name,
        // The model effects that read the picture at a fixed small size
        // (OM-15).
        "colorize_ai"
            | "line_drawing"
            | "outline_ai"
            | "cartoon_portrait"
            | "styles_ai"
            | "brightness_contrast"
            | "auto_levels"
            | "equalize"
            | "curves"
            | "hue_saturation"
            | "colorize"
            | "posterize"
            | "levels"
            | "light"
            | "clarity"
            | "dehaze"
            | "tone_map"
            | "white_balance"
            | "vibrance"
            | "color_mixer"
            | "reduce_color_noise"
            | "black_and_white"
            | "invert"
            | "color_grade"
            | "vignette"
            | "dodge_burn"
            | "glow"
            | "look"
            | "color_balance"
            | "channel_mixer"
            | "selective_color"
            | "gradient_map"
            | "threshold"
            | "color_lookup"
            | "auto_enhance"
    )
}

/// UX-429: the parameter holding the marks an operation is done at on the
/// picture, placed by the person in its panel: Perspective's corners, the
/// spots of Heal spots and Local control points.
pub fn marks_param(op: &str) -> Option<&'static str> {
    match op {
        "perspective" => Some("corners"),
        "heal" | "control_points" => Some("spots"),
        _ => None,
    }
}

/// UX-429: are `op`'s marks (if it has any) missing from `params`?
pub fn marks_missing(op: &str, params: &Map<String, Value>) -> bool {
    marks_param(op).is_some_and(|m| {
        params
            .get(m)
            .and_then(Value::as_array)
            .is_none_or(|a| a.is_empty())
    })
}

/// UX-430: operations whose preview of a photo takes seconds at full size
/// (a model's, or brush strokes painted one by one): a picture seen at
/// full size previews them first on a copy half its size.
pub fn slow_to_preview(op: &Operation) -> bool {
    matches!(
        op.name,
        "colorize_ai"
            | "line_drawing"
            | "outline_ai"
            | "cartoon_portrait"
            | "styles_ai"
            | "lens_blur"
            | "oil_paint"
            | "watercolor"
            | "loose_watercolor"
            | "pastel"
            | "crayons"
            | "gouache"
            | "soft_paint"
            | "stroke_paint"
            | "deblur"
    ) && (scale_free(op) || pixel_sized(op))
}

/// UX-56: operations whose pixel sizes can be scaled down with the
/// picture, so a quick preview on a smaller copy looks like the full one:
/// the operation and the parameters in pixels.
const PIXEL_SIZED: &[(&str, &[&str])] = &[
    ("blur", &["radius", "size"]),
    ("lens_blur", &["amount"]),
    ("oil_paint", &["size"]),
    ("rain", &["size"]),
    ("frost", &["size"]),
    ("rippled_glass", &["size"]),
    ("watercolor", &["size"]),
    ("loose_watercolor", &["size"]),
    ("pastel", &["size"]),
    ("crayons", &["size"]),
    ("patches", &["size", "step"]),
    ("gouache", &["size"]),
    ("soft_paint", &["size"]),
    ("stroke_paint", &["largest", "smallest"]),
    ("tilt_shift", &["amount"]),
    ("deblur", &["size"]),
    ("glitch", &["shift"]),
    ("halftone", &["size"]),
    ("dither", &["pixel"]),
    ("high_pass", &["radius"]),
    ("mosaic", &["tile"]),
    ("faceted_glass", &["tile"]),
    ("scatter", &["tile"]),
];

/// Can a quick preview of `op` run on a smaller copy with its pixel sizes
/// scaled ([`proxy_params`])?
pub fn pixel_sized(op: &Operation) -> bool {
    PIXEL_SIZED.iter().any(|(n, _)| *n == op.name)
}

/// A selection for a copy of the picture at another size (a quick preview
/// runs on a smaller one): the mask sampled at the copy's pixels.
pub fn mask_for_copy(mask: &Mask, w: usize, h: usize) -> Mask {
    if (mask.w, mask.h) == (w, h) || mask.w == 0 || mask.h == 0 {
        return mask.clone();
    }
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        let sy = ((y * 2 + 1) * mask.h / (h * 2)).min(mask.h - 1);
        for x in 0..w {
            let sx = ((x * 2 + 1) * mask.w / (w * 2)).min(mask.w - 1);
            data.push(mask.data[sy * mask.w + sx]);
        }
    }
    Mask { w, h, data }
}

/// The parameters for a preview on a copy `factor` times the picture's
/// size (0..1): the sizes in pixels scaled, not below their minimum.
pub fn proxy_params(
    op: &Operation,
    params: &Map<String, Value>,
    factor: f32,
) -> Map<String, Value> {
    let mut out = params.clone();
    let Some((_, names)) = PIXEL_SIZED.iter().find(|(n, _)| *n == op.name) else {
        return out;
    };
    for name in *names {
        let (Some(v), Some(par)) = (
            params.get(*name).and_then(Value::as_f64),
            op.params.iter().find(|p| p.name == *name),
        ) else {
            continue;
        };
        let scaled = v * factor as f64;
        match par.kind {
            Kind::Int { min, .. } => {
                out.insert((*name).into(), json!((scaled.round() as i64).max(min)));
            }
            Kind::Float { min, .. } => {
                out.insert((*name).into(), json!(scaled.max(min)));
            }
            _ => {}
        }
    }
    out
}

/// [`proxy_params`] for any `factor` (a bigger picture too): the sizes
/// scaled, kept inside each setting's own range.
pub fn scaled_params(
    op: &Operation,
    params: &Map<String, Value>,
    factor: f32,
) -> Map<String, Value> {
    let mut out = proxy_params(op, params, factor);
    for par in op.params {
        if let (Kind::Int { max, .. }, Some(v)) =
            (par.kind, out.get(par.name).and_then(Value::as_i64))
            && v > max
            && pixel_sized(op)
        {
            out.insert(par.name.into(), json!(max));
        }
    }
    out
}

/// L-112: does this geometry operation only move samples (a crop, a turn
/// by a quarter), so a 16-bit layer's fractions can move with them?
pub fn keeps_samples(op: &Operation, params: &Map<String, Value>) -> bool {
    let num = |k: &str| params.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    match op.name {
        "crop" => num("angle") == 0.0,
        "rotate" => params
            .get("degrees")
            .is_none_or(|_| num("degrees") % 90.0 == 0.0),
        _ => false,
    }
}

/// Applies `op` to `img` (through `selection`, when there is one) and
/// returns the new image.
pub fn run(
    op: &Operation,
    params: &Map<String, Value>,
    img: &Image,
    selection: Option<&Mask>,
    images: &Images,
) -> Result<Image, String> {
    run_mixed(op, params, img, selection, images, Mix::default())
}

/// [`run`], with the result blended over the original by `mix` before it
/// goes through the selection (pixel operations only).
pub fn run_mixed(
    op: &Operation,
    params: &Map<String, Value>,
    img: &Image,
    selection: Option<&Mask>,
    images: &Images,
    mix: Mix,
) -> Result<Image, String> {
    // A model fills the selection; the live preview comes this way too.
    if op.name == "remove_object" {
        return Ok(mix.apply(img, remove_object(params, img, selection, images, op)?));
    }
    // OM-5: the text, inside the selection if there is one.
    if op.name == "remove_text" {
        return Ok(mix.apply(img, remove_text(params, img, selection, images, op)?));
    }
    if op.name == "stroke" {
        // The line may lie outside the selection, so the selection does not
        // mask it (UX-123).
        let a = Args::new(op, params, images)?;
        let m = selection
            .filter(|m| mask_bounds(m).is_some())
            .ok_or("stroke: make a selection first (its edge is what is drawn)")?;
        let band = stroke_band(m, a.int("width")? as f32, a.choice("position")?);
        let color = a.color("color")?;
        let mut out = img.clone();
        for (i, px) in out.px.iter_mut().enumerate() {
            let c = band[i] as u32;
            if c > 0 {
                for k in 0..3 {
                    px[k] = ((px[k] as u32 * (255 - c) + color[k] as u32 * c) / 255) as u8;
                }
            }
        }
        return Ok(mix.apply(img, out));
    }
    let a = Args::new(op, params, images)?;
    if let Some((inner, p)) = delegate(op, &a)? {
        return run_mixed(inner, &p, img, selection, images, mix);
    }
    match op.reach {
        Reach::Pixels => {
            let full;
            let (mask, roi, selected) = match selection.and_then(|m| mask_bounds(m).map(|r| (m, r)))
            {
                Some((m, r)) => (m, r, true),
                None => {
                    full = Mask {
                        w: img.w,
                        h: img.h,
                        data: vec![255; img.w * img.h],
                    };
                    (&full, img.rect(), false)
                }
            };
            let processed = mix.apply(img, run_pixels(op, &a, img, roi, mask, selected)?);
            let mut out = img.clone();
            crate::core::blend_through_mask(&mut out, &processed, mask);
            Ok(out)
        }
        Reach::Geometry => match op.name {
            "resize" => {
                let (w, h) = (a.int("width")? as usize, a.int("height")? as usize);
                let (w, h) = match (w, h) {
                    (0, 0) => {
                        return Err(crate::i18n::en_args(
                            "resize: give width, height or both",
                            &[],
                        ));
                    }
                    (0, h) => (
                        ((img.w * h) as f64 / img.h as f64).round().max(1.0) as usize,
                        h,
                    ),
                    (w, 0) => (
                        w,
                        ((img.h * w) as f64 / img.w as f64).round().max(1.0) as usize,
                    ),
                    wh => wh,
                };
                if crate::core::checked_area(w, h).is_none() {
                    return Err(crate::i18n::en_args(
                        "resize: {w}x{h} is too large",
                        &[("w", &w), ("h", &h)],
                    ));
                }
                Ok(transform::resize(img, w, h))
            }
            "canvas_size" => {
                let relative = a.boolean("relative")?;
                let side = |given: i64, now: usize| {
                    if relative {
                        now as i64 + given
                    } else if given > 0 {
                        given
                    } else {
                        now as i64
                    }
                };
                let (w, h) = (side(a.int("width")?, img.w), side(a.int("height")?, img.h));
                if w < 1 || h < 1 {
                    return Err(crate::i18n::en_args(
                        "canvas_size: {w}x{h} leaves no canvas",
                        &[("w", &w), ("h", &h)],
                    ));
                }
                let (w, h) = (w as usize, h as usize);
                if crate::core::checked_area(w, h).is_none() || w > 30000 || h > 30000 {
                    return Err(crate::i18n::en_args(
                        "canvas_size: {w}x{h} is too large",
                        &[("w", &w), ("h", &h)],
                    ));
                }
                // Where the old picture's corner lands: 0, half or all of
                // the change, by the anchor's column and row.
                let (col, row) = match a.choice("anchor")? {
                    "top_left" => (0, 0),
                    "top" => (1, 0),
                    "top_right" => (2, 0),
                    "left" => (0, 1),
                    "right" => (2, 1),
                    "bottom_left" => (0, 2),
                    "bottom" => (1, 2),
                    "bottom_right" => (2, 2),
                    _ => (1, 1),
                };
                let ox = ((w as i64 - img.w as i64) * col).div_euclid(2);
                let oy = ((h as i64 - img.h as i64) * row).div_euclid(2);
                let mut out = Image::new(w, h, a.color("background")?);
                // Whole rows of the overlap, copied (no resampling).
                let x0 = ox.max(0) as usize;
                let x1 = (ox + img.w as i64).min(w as i64);
                for y in 0..h {
                    let sy = y as i64 - oy;
                    if sy < 0 || sy >= img.h as i64 || x1 <= x0 as i64 {
                        continue;
                    }
                    let sx = (x0 as i64 - ox) as usize;
                    let n = x1 as usize - x0;
                    let src = sy as usize * img.w + sx;
                    out.px[y * w + x0..y * w + x0 + n].copy_from_slice(&img.px[src..src + n]);
                }
                Ok(out)
            }
            // UX-208: on a single picture (a preview), the frame over it.
            "frame" => {
                let (im, layer, alpha) = frame_layer(&a, img.w, img.h)?;
                let mut out = grown(img, im, [255, 255, 255]);
                for (i, p) in out.px.iter_mut().enumerate() {
                    if alpha.data[i] != 0 {
                        *p = layer.px[i];
                    }
                }
                Ok(out)
            }
            "border" => {
                let n = a.int("size")? as usize;
                let (w, h) = (img.w + 2 * n, img.h + 2 * n);
                if crate::core::checked_area(w, h).is_none() || w > 30000 || h > 30000 {
                    return Err(crate::i18n::en_args(
                        "border: {w}x{h} is too large",
                        &[("w", &w), ("h", &h)],
                    ));
                }
                // The picture's rows are copied whole into a field of the
                // color (resampling every pixel took 4 s on 24 MP).
                let mut out = Image::new(w, h, a.color("background")?);
                for y in 0..img.h {
                    let at = (y + n) * w + n;
                    out.px[at..at + img.w].copy_from_slice(&img.px[y * img.w..(y + 1) * img.w]);
                }
                Ok(out)
            }
            // OM-6: the flattened page replaces the picture.
            "scan_document" => scan_document(img, a.int("long_side")? as usize),
            "rotate" => transform::rotate(img, a.float("degrees")?, a.color("background")?)
                .ok_or_else(|| crate::i18n::en_args("rotate: the result would be too large", &[])),
            "crop" => {
                let cropped: Result<Image, String> = (|| {
                    let (x, y, w, h) =
                        (a.int("x")?, a.int("y")?, a.int("width")?, a.int("height")?);
                    let (x, y, w, h) = if w > 0 && h > 0 {
                        // UX-114: a size with no position is cut from the middle
                        // ("crop to a square" took the left part).
                        let placed = a.v.contains_key("x") || a.v.contains_key("y");
                        let (x, y) = if placed {
                            (x, y)
                        } else {
                            ((img.w as i64 - w) / 2, (img.h as i64 - h) / 2)
                        };
                        (x, y, w as usize, h as usize)
                    } else {
                        let r = selection
                            .and_then(mask_bounds)
                            .ok_or("crop: give a rectangle or make a selection first")?;
                        (r.x as i64, r.y as i64, r.w, r.h)
                    };
                    let angle = a.float("angle")? as f32;
                    let inside =
                        x >= 0 && y >= 0 && x as usize + w <= img.w && y as usize + h <= img.h;
                    if angle == 0.0 && inside {
                        let r = Rect {
                            x: x as usize,
                            y: y as usize,
                            w,
                            h,
                        };
                        return transform::clip(img, r).ok_or_else(|| {
                            crate::i18n::en_args(
                                "crop: {rect} is outside the {w}x{h} image",
                                &[("rect", &format!("{r:?}")), ("w", &img.w), ("h", &img.h)],
                            )
                        });
                    }
                    if crate::core::checked_area(w, h).is_none() {
                        return Err(crate::i18n::en_args("crop: too large", &[]));
                    }
                    // Turned, or reaching past the picture (gaps get the
                    // background).
                    Ok(crate::ops::develop::geometry::rotated_crop(
                        img,
                        x as f32 + w as f32 / 2.0,
                        y as f32 + h as f32 / 2.0,
                        w,
                        h,
                        angle,
                        a.color("background")?,
                    ))
                })();
                let out = cropped?;
                // UX-295: a size to end at (a post's, a thumbnail's).
                let (ow, oh) = (a.int("out_width")? as usize, a.int("out_height")? as usize);
                match (ow, oh) {
                    (0, 0) => Ok(out),
                    (ow, oh) => {
                        let (ow, oh) = match (ow, oh) {
                            (0, h) => (
                                ((out.w * h) as f64 / out.h as f64).round().max(1.0) as usize,
                                h,
                            ),
                            (w, 0) => (
                                w,
                                ((out.h * w) as f64 / out.w as f64).round().max(1.0) as usize,
                            ),
                            wh => wh,
                        };
                        if crate::core::checked_area(ow, oh).is_none() {
                            return Err(crate::i18n::en_args("crop: too large", &[]));
                        }
                        Ok(if (ow, oh) == (out.w, out.h) {
                            out
                        } else {
                            transform::resize(&out, ow, oh)
                        })
                    }
                }
            }
            _ => super::develop::run_geometry(op, &a, img)
                .or_else(|| super::fx::run_geometry(op, &a, img, selection))
                .unwrap_or_else(|| Err(format!("{}: unknown geometry operation", op.name))),
        },
    }
}

fn cutout_params(a: &Args) -> Result<crate::ops::fx::painterly::cutout::Params, String> {
    use crate::ops::fx::painterly::cutout::{Interior, Params};
    Ok(Params {
        angle: a.int("angle")? as i32,
        shift: a.int("shift")? as i32,
        blur: a.int("blur")? as i32,
        opacity: a.int("opacity")? as i32,
        interior: match a.choice("interior")? {
            "keep" => Interior::Keep,
            "transparent" => Interior::Transparent,
            _ => Interior::Fill,
        },
        fill: a.color("fill_color")?,
        shadow: a.color("shadow_color")?,
    })
}

/// UX-211: the operations whose choice is the effect itself (Photoshop's
/// Filter › Blur › Gaussian Blur, Box Blur …): the choice and its effects.
/// The menus list each effect, and the panel has no drop-down for it.
/// UX-211: whether the effect `option` of `op` is listed in the menus and
/// the search: not when it has an operation of its own (Texture's cracks
/// and mosaic are Craquelure and Mosaic tiles, UX-210, UX-212; asked for
/// by name, they still run).
pub fn listed(op: &Operation, option: &str) -> bool {
    // UX-230: one menu entry per name. Fill › Fluctuated color is the
    // textured fill's Fluctuated (the same classic fill); Adjust › Tone has
    // the one-click Auto levels, so Smart tune's (a per-channel stretch)
    // stays in its own dialog.
    !(op.name == "texture" && matches!(option, "cracks" | "mosaic")
        || op.name == "fill_texture" && option == "fluctuated"
        || op.name == "smart_tune" && option == "auto_levels")
}

pub fn variants(op: &Operation) -> Option<(&'static str, &'static [&'static str])> {
    let name = match op.name {
        "texture" | "deform" | "random_deform" => "kind",
        "blur" | "reduce_noise" | "fill_texture" => "method",
        "pure_deform" | "distort" | "painting" | "flat_color" => "style",
        "smart_tune" => "type",
        _ => return None,
    };
    op.params
        .iter()
        .find(|p| p.name == name)
        .and_then(|p| match p.kind {
            Kind::Choice { options, .. } => Some((name, options)),
            _ => None,
        })
}

/// S-4: the shape an operation call asks for.
fn shape_of(a: &Args) -> Result<crate::ops::shapes::Shape, String> {
    use crate::ops::shapes::{Kind, Shape};
    let p = a.points("points")?;
    let kind = Kind::from_name(a.choice("kind")?).unwrap_or_default();
    let fill = if a.boolean("fill")? && kind.closed() {
        Some(a.color("fill_color")?)
    } else {
        None
    };
    let width = a.int("width")? as f64;
    // L-3, S-1: no stroke and no fill draws nothing; say so instead of
    // recording a step that changes nothing.
    if width <= 0.0 && fill.is_none() && kind.closed() {
        return Err(crate::i18n::en_args(
            "nothing to draw: the width is 0 and there is no fill",
            &[],
        ));
    }
    Ok(Shape {
        kind,
        a: (p[0][0], p[0][1]),
        b: (p[1][0], p[1][1]),
        width,
        color: a.color("color")?,
        fill,
        radius: a.int("radius")? as f64,
    })
}

/// UX-209: the Picture hose's stamps, where they land, and the opacity.
fn hose_parts(
    a: &Args,
) -> Result<
    (
        Vec<crate::ops::hose::Placed>,
        Vec<crate::ops::hose::Stamp>,
        u32,
    ),
    String,
> {
    use crate::ops::hose::{self, Placing, Style};
    let stamps = hose::stamps(a.choice("set")?).ok_or("picture_hose: the set did not load")?;
    let sizes: Vec<(usize, usize)> = stamps.iter().map(|s| (s.img.w, s.img.h)).collect();
    let mut strokes: Vec<Vec<(i64, i64)>> = Vec::new();
    let mut last = None;
    for p in a.points("strokes")? {
        if last != Some(p[2] as i64) {
            strokes.push(Vec::new());
            last = Some(p[2] as i64);
        }
        if let Some(s) = strokes.last_mut() {
            s.push((p[0].round() as i64, p[1].round() as i64));
        }
    }
    let placing = Placing {
        style: match a.choice("style")? {
            "constant" => Style::Constant,
            "random" => Style::Random,
            "angular" => Style::Angular,
            _ => Style::Incremental,
        },
        first: (a.int("stamp")? as usize)
            .saturating_sub(1)
            .min(sizes.len().saturating_sub(1)),
        spacing: a.int("spacing")?,
        scale: a.int("size")? as u32,
        size_jitter: a.int("size_jitter")? as u32,
        angle_jitter: a.int("angle_jitter")? as u32,
    };
    Ok((
        hose::place(&strokes, &sizes, &placing),
        stamps,
        a.int("opacity")? as u32,
    ))
}

/// UX-205: the message when the layer cannot hold transparency.
pub const NO_TRANSPARENT_INTERIOR: &str = crate::i18n::n_(
    "Can't make the interior transparent on the bottom layer: choose Fill or Keep for Interior, or work on a layer above it.",
);

/// UX-205: how much of the active layer an operation makes transparent
/// (image-sized), for Cutout's transparent interior; None for the rest.
pub fn clearing(
    op: &Operation,
    params: &Map<String, Value>,
    selection: Option<&Mask>,
    w: usize,
    h: usize,
) -> Result<Option<Mask>, String> {
    if op.name != "cutout" {
        return Ok(None);
    }
    let images = Images::new();
    let a = Args::new(op, params, &images)?;
    let p = cutout_params(&a)?;
    let (mask, roi) = match selection.filter(|m| mask_bounds(m).is_some()) {
        Some(m) => (m.clone(), Rect { x: 0, y: 0, w, h }),
        // UX-235: the frame's hole.
        None => crate::ops::fx::painterly::cutout::frame_hole(w, h, a.int("frame")? as i32),
    };
    let p = if selection.is_some_and(|m| mask_bounds(m).is_some()) {
        p
    } else {
        crate::ops::fx::painterly::cutout::for_frame(&p, w, h)
    };
    Ok(crate::ops::fx::painterly::cutout::clearing(&mask, roi, &p))
}

/// `img` on a canvas `n` pixels larger on every side, of `color`.
pub fn grown(img: &Image, n: usize, color: Rgb) -> Image {
    let w = img.w + 2 * n;
    let mut out = Image::new(w, img.h + 2 * n, color);
    for y in 0..img.h {
        let at = (y + n) * w + n;
        out.px[at..at + img.w].copy_from_slice(&img.px[y * img.w..(y + 1) * img.w]);
    }
    out
}

/// UX-208: Frames' layer for a w x h picture: how far the canvas grows on
/// each side, and the frame and mat with the picture's hole.
pub fn frame_layer(a: &Args, w: usize, h: usize) -> Result<(usize, Image, Mask), String> {
    use crate::ops::frames;
    let frame = a.choice("frame")?;
    let pick = |name: &str, list: &[&str]| list.iter().position(|x| *x == name).unwrap_or(0) as u8;
    let frame_size = (frame != "none").then(|| {
        pick(
            a.choice("frame_size").unwrap_or("small"),
            &["small", "medium", "large"],
        )
    });
    let mat_size = pick(a.choice("mat_size")?, &["none", "small", "medium", "large"]);
    let (f, m) = frames::widths(w, h, frame_size, mat_size);
    if f + m == 0 {
        return Err(crate::i18n::en_args(
            "frame: choose a frame or a mat (with nothing, or a picture under 32 pixels, there is nothing to draw)",
            &[],
        ));
    }
    let (ww, hh) = (w + 2 * (f + m), h + 2 * (f + m));
    if crate::core::checked_area(ww, hh).is_none() || ww > 30000 || hh > 30000 {
        return Err(crate::i18n::en_args(
            "frame: {w}x{h} is too large",
            &[("w", &ww), ("h", &hh)],
        ));
    }
    let look = frames::Look {
        shape: pick(a.choice("shape")?, &["flat", "notched", "round"]),
        light: pick(
            a.choice("light_from")?,
            &[
                "top_left",
                "top_right",
                "bottom_right",
                "bottom_left",
                "center",
            ],
        ),
        mat_color: a.color("mat_color")?,
    };
    let mat = (m > 0)
        .then(|| frames::mat_texture(a.choice("mat").unwrap_or("plain")))
        .flatten();
    // UX-247: the mat as before; the frame drawn in its texture's colors.
    let (mut img, mut alpha) = frames::render(w, h, f, m, None, mat.as_ref(), &look);
    crate::ops::frame_materials::paint(&mut img, &mut alpha, f, frame, &look);
    Ok((f + m, img, alpha))
}

/// Where a fill (a Pixels operation of the fill group) applied, for a layer
/// that gains coverage there (`Stack::paint_alpha`): the selection, or
/// everything; for a stroke the line itself, which also lies outside the
/// selection.
pub fn fill_cover(
    op: &Operation,
    params: &Map<String, Value>,
    selection: Option<&Mask>,
    w: usize,
    h: usize,
) -> Mask {
    if op.name == "stroke"
        && let Some(m) = selection.filter(|m| mask_bounds(m).is_some())
    {
        let width = params.get("width").and_then(Value::as_f64).unwrap_or(4.0) as f32;
        let position = params
            .get("position")
            .and_then(Value::as_str)
            .unwrap_or("center");
        return Mask {
            w: m.w,
            h: m.h,
            data: stroke_band(m, width, position),
        };
    }
    // S-3: a shape covers what it draws (in the selection).
    if op.name == "shape" {
        let images = Images::new();
        if let Ok(shape) = Args::new(op, params, &images).and_then(|a| shape_of(&a)) {
            let mut cover = shape.cover(w, h);
            if let Some(s) = selection {
                for (c, s) in cover.data.iter_mut().zip(&s.data) {
                    *c = (*c as u32 * *s as u32 / 255) as u8;
                }
            }
            return cover;
        }
    }
    // UX-209: the stamps cover by their own transparency (in the selection).
    if op.name == "picture_hose" {
        let images = Images::new();
        if let Ok((placed, stamps, opacity)) =
            Args::new(op, params, &images).and_then(|a| hose_parts(&a))
        {
            let (_, mut cover) =
                crate::ops::hose::render(&Image::new(w, h, [0, 0, 0]), &placed, &stamps, opacity);
            if let Some(s) = selection {
                for (c, s) in cover.data.iter_mut().zip(&s.data) {
                    *c = (*c as u32 * *s as u32 / 255) as u8;
                }
            }
            return cover;
        }
    }
    selection.cloned().unwrap_or_else(|| Mask {
        w,
        h,
        data: vec![255; w * h],
    })
}

/// UX-123: how much of each pixel the stroke covers (0..255): a line of
/// `width` pixels along the edge of `sel` (selected where >= 128), centered
/// on it, inside it or outside it, anti-aliased by the distance to the edge.
pub fn stroke_band(sel: &Mask, width: f32, position: &str) -> Vec<u8> {
    let (w, h) = (sel.w, sel.h);
    let inside = |i: usize| sel.data[i] >= 128;
    // Distance (in pixels, to the nearest pixel of the other kind), by a
    // two-pass chamfer; `from` are the pixels the distance counts from.
    let dist = |from: &dyn Fn(usize) -> bool| -> Vec<f32> {
        const INF: f32 = 1.0e9;
        let mut d: Vec<f32> = (0..w * h)
            .map(|i| if from(i) { 0.0 } else { INF })
            .collect();
        let relax = |d: &mut Vec<f32>, x: usize, y: usize, dx: i64, dy: i64, c: f32| {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                let v = d[ny as usize * w + nx as usize] + c;
                if v < d[y * w + x] {
                    d[y * w + x] = v;
                }
            }
        };
        for y in 0..h {
            for x in 0..w {
                relax(&mut d, x, y, -1, 0, 1.0);
                relax(&mut d, x, y, 0, -1, 1.0);
                relax(&mut d, x, y, -1, -1, 1.414);
                relax(&mut d, x, y, 1, -1, 1.414);
            }
        }
        for y in (0..h).rev() {
            for x in (0..w).rev() {
                relax(&mut d, x, y, 1, 0, 1.0);
                relax(&mut d, x, y, 0, 1, 1.0);
                relax(&mut d, x, y, 1, 1, 1.414);
                relax(&mut d, x, y, -1, 1, 1.414);
            }
        }
        d
    };
    // To the nearest unselected pixel, for the selected ones; to the nearest
    // selected one, for the others.
    let d_in = dist(&|i| !inside(i));
    let d_out = dist(&|i| inside(i));
    // Signed distance of a pixel's center to the edge: > 0 inside.
    let signed = |i: usize| {
        if inside(i) {
            d_in[i] - 0.5
        } else {
            0.5 - d_out[i]
        }
    };
    let center = match position {
        "inside" => width / 2.0,
        "outside" => -width / 2.0,
        _ => 0.0,
    };
    (0..w * h)
        .map(|i| {
            let off = (signed(i) - center).abs();
            ((width / 2.0 - off + 0.5).clamp(0.0, 1.0) * 255.0) as u8
        })
        .collect()
}

/// Scan document: the page in `img` flattened.
fn scan_document(img: &Image, long_side: usize) -> Result<Image, String> {
    #[cfg(not(target_arch = "wasm32"))]
    return crate::ai::document::scan(img, long_side);
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (img, long_side);
        Err(crate::i18n::en_args(
            "Scan document needs the desktop app (it runs a model on this computer).",
            &[],
        ))
    }
}

/// Is `op` one that gives the whole picture back made anew (the layers
/// merged), though it has no other picture as a parameter?
pub fn replaces_picture(op: &Operation) -> bool {
    op.name == "scan_document"
}

/// Remove text: the text the model finds (within the selection, if any) is
/// the selection Remove object fills.
fn remove_text(
    params: &Map<String, Value>,
    img: &Image,
    selection: Option<&Mask>,
    images: &Images,
    op: &Operation,
) -> Result<Image, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut text = crate::ai::ocr::text_mask(img)?;
        if let Some(sel) = selection.filter(|m| mask_bounds(m).is_some()) {
            for (t, s) in text.data.iter_mut().zip(&sel.data) {
                *t = (*t).min(*s);
            }
            if text.data.iter().all(|&v| v < 128) {
                return Err(crate::i18n::en_args("No text found in the selection.", &[]));
            }
        }
        remove_object(params, img, Some(&text), images, op)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (params, img, selection, images, op);
        Err(crate::i18n::en_args(
            "Remove text needs the desktop app (it runs a model on this computer).",
            &[],
        ))
    }
}

/// Remove object: the selection, grown, is the hole a model fills (it
/// blends its own edges, so no blending through the selection after).
fn remove_object(
    params: &Map<String, Value>,
    img: &Image,
    selection: Option<&Mask>,
    images: &Images,
    op: &Operation,
) -> Result<Image, String> {
    let a = Args::new(op, params, images)?;
    let expand = a.int("expand")? as usize;
    let sel = selection.ok_or("remove object: select what to remove first")?;
    if sel.data.iter().all(|&v| v < 128) {
        return Err(crate::i18n::en_args(
            "remove object: the selection is empty",
            &[],
        ));
    }
    // Grow: blur the hard selection and take everything it reaches.
    let hard = Mask {
        w: sel.w,
        h: sel.h,
        data: sel
            .data
            .iter()
            .map(|&v| if v >= 128 { 255 } else { 0 })
            .collect(),
    };
    let hole = if expand > 0 {
        let soft = super::feather_mask(&hard, expand);
        Mask {
            w: soft.w,
            h: soft.h,
            data: soft
                .data
                .iter()
                .map(|&v| if v > 8 { 255 } else { 0 })
                .collect(),
        }
    } else {
        hard
    };
    #[cfg(not(target_arch = "wasm32"))]
    return match a.choice("model")? {
        "fast" => crate::ai::inpaint(img, &hole),
        _ => crate::ai::inpaint_best(img, &hole),
    };
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (img, hole);
        Err(crate::i18n::en_args(
            "Remove object needs the desktop app (it runs a model on this computer).",
            &[],
        ))
    }
}

#[cfg(test)]
mod tests {

    /// G-7: Straighten's two old switches still run as they did.
    #[test]
    fn straightens_old_switches_become_corners() {
        let r = |p: serde_json::Value| {
            let (_, out, _) = resolve("straighten", p.as_object().unwrap()).unwrap();
            out.get("corners")
                .and_then(|v| v.as_str())
                .map(String::from)
        };
        assert_eq!(
            r(json!({"angle": 3.0, "crop": true})).as_deref(),
            Some("crop")
        );
        assert_eq!(
            r(json!({"angle": 3.0, "crop": false})).as_deref(),
            Some("color")
        );
        assert_eq!(
            r(json!({"angle": 3.0, "fill_corners": true})).as_deref(),
            Some("fill_in")
        );
        assert_eq!(r(json!({"angle": 3.0})), None, "the default");
        assert_eq!(
            r(json!({"corners": "fill_in", "crop": true})).as_deref(),
            Some("fill_in"),
            "the new name wins"
        );
    }

    /// UX-187: Buttonize gets the selection's shape: a bevel along a
    /// selected square, nothing outside it; with no selection the
    /// picture's border.
    /// Pixel sizes scale with the picture and stay inside their ranges
    /// (a look's brush radii on a thumbnail and on a large photo).
    #[test]
    fn pixel_sizes_scale_inside_their_range() {
        let op = find("stroke_paint").unwrap();
        let p = json!({"largest": 28, "smallest": 8, "detail": 12});
        let p = p.as_object().unwrap();
        let small = scaled_params(op, p, 0.25);
        assert_eq!(
            (small["largest"].as_i64(), small["smallest"].as_i64()),
            (Some(7), Some(2))
        );
        assert_eq!(small["detail"], 12, "not a size: left alone");
        let big = scaled_params(op, p, 4.0);
        assert_eq!(
            (big["largest"].as_i64(), big["smallest"].as_i64()),
            (Some(60), Some(12))
        );
        let tiny = scaled_params(op, p, 0.01);
        assert_eq!(tiny["smallest"].as_i64(), Some(1), "not below the minimum");
    }

    /// #617: Redact covers the selection for good: a block is one color,
    /// tiles keep one color each, and nothing outside is touched.
    #[test]
    fn redact_leaves_nothing_of_what_it_covers() {
        let mut img = Image::new(64, 64, [0, 0, 0]);
        let mut seed = 7u32;
        for p in img.px.iter_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *p = [(seed >> 8) as u8, (seed >> 16) as u8, (seed >> 24) as u8];
        }
        let mut sel = Mask::empty(64, 64);
        for y in 16..48 {
            for x in 16..48 {
                sel.data[y * 64 + x] = 255;
            }
        }
        let op = find("redact").unwrap();
        let images = Images::new();
        let go = |p: Value| run(op, p.as_object().unwrap(), &img, Some(&sel), &images).unwrap();
        let blocked = go(json!({"style": "block", "color": "#102030", "tile": 16}));
        let tiled = go(json!({"style": "tiles", "tile": 16}));
        let mut colors = std::collections::HashSet::new();
        for y in 0..64 {
            for x in 0..64 {
                let inside = (16..48).contains(&x) && (16..48).contains(&y);
                if inside {
                    assert_eq!(blocked.get(x, y), [16, 32, 48], "one color");
                    colors.insert(tiled.get(x, y));
                } else {
                    assert_eq!(blocked.get(x, y), img.get(x, y), "outside is kept");
                    assert_eq!(tiled.get(x, y), img.get(x, y), "outside is kept");
                }
            }
        }
        // A 32 px square meets at most 3 x 3 tiles of 16 px: nine colors from 1024 pixels.
        assert!(colors.len() <= 9, "a color per tile: {}", colors.len());
    }

    #[test]
    fn oil_paint_leaves_out_its_old_brush_settings() {
        let p = serde_json::json!({"size": 8, "step": 10, "brush": "star"});
        let (op, params, note) = resolve("oil_paint", p.as_object().unwrap()).unwrap();
        assert_eq!(op.name, "oil_paint");
        assert_eq!(params.len(), 1, "{params:?}");
        assert!(note.unwrap().contains("step"));
        // Only old settings: still Oil paint, not Gouache.
        let p = serde_json::json!({"step": 10});
        assert_eq!(
            resolve("oil_paint", p.as_object().unwrap()).unwrap().0.name,
            "oil_paint"
        );
    }

    #[test]
    fn the_old_automatic_brush_is_gouache() {
        let p = serde_json::json!({"size": 8, "step": 10, "brush": "star"});
        let (op, params, note) = resolve("automatic_brush", p.as_object().unwrap()).unwrap();
        assert_eq!(op.name, "gouache");
        assert_eq!(params.len(), 1, "{params:?}");
        assert!(note.unwrap().contains("Gouache"));
    }

    #[test]
    fn the_old_eroded_texture_is_slate() {
        let p = serde_json::json!({"kind": "eroded"});
        let (_, params, _) = resolve("texture", p.as_object().unwrap()).unwrap();
        assert_eq!(params["kind"], "slate");
    }

    #[test]
    fn the_old_factured_is_fractured() {
        let p = serde_json::json!({"method": "factured"});
        let (op, params, _) = resolve("fill_texture", p.as_object().unwrap()).unwrap();
        assert_eq!(op.name, "fill_texture");
        assert_eq!(params["method"], "fractured");
    }

    #[test]
    fn buttonize_follows_the_selection() {
        let op = find("buttonize").unwrap();
        let img = Image::new(80, 80, [128, 128, 128]);
        let mut sel = Mask::empty(80, 80);
        for y in 20..60 {
            for x in 20..60 {
                sel.set(x, y, 255);
            }
        }
        let p = Map::new();
        let out = run(op, &p, &img, Some(&sel), &Images::new()).unwrap();
        assert!(out.get(40, 21)[0] > 128, "lit top edge");
        assert!(out.get(40, 58)[0] < 128, "shaded bottom edge");
        assert_eq!(out.get(40, 40), [128, 128, 128], "the middle");
        assert_eq!(out.get(40, 18), [128, 128, 128], "outside the selection");
        let whole = run(op, &p, &img, None, &Images::new()).unwrap();
        assert!(whole.get(40, 0)[0] > 128, "the picture's top edge");
        assert_eq!(whole.get(40, 21), [128, 128, 128]);
    }

    /// UX-91: Remove object grows the selection enough to take the
    /// soft edges of thin things (measured on a real tree: 6 left ghost
    /// twigs, 18 clears them).
    #[test]
    fn remove_object_grows_the_selection_enough_for_thin_edges() {
        let op = find("remove_object").unwrap();
        match op.params.iter().find(|p| p.name == "expand").unwrap().kind {
            Kind::Int { default, .. } => assert_eq!(default, 18),
            _ => panic!("expand is a whole number"),
        }
    }

    /// UX-89: Smartsharp at its defaults sharpens a soft photo and
    /// leaves flat noise alone.
    #[test]
    fn smartsharp_defaults_sharpen_edges_not_noise() {
        let (w, h) = (240, 180);
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f64, y as f64);
                let v = 128.0
                    + 50.0 * (fx * 0.9).sin() * (fy * 0.7).cos()
                    + 40.0 * ((fx + fy) * 0.45).sin();
                img.set(x, y, [v as u8; 3]);
            }
        }
        let go = |name: &str, p: Value, src: &Image| {
            run(
                find(name).unwrap(),
                p.as_object().unwrap(),
                src,
                None,
                &Images::new(),
            )
            .unwrap()
        };
        let energy = |i: &Image| {
            let mut s = 0f64;
            for y in 2..i.h - 2 {
                for x in 2..i.w - 2 {
                    let g = |x: usize, y: usize| i.get(x, y)[1] as f64;
                    s += (4.0 * g(x, y) - g(x - 1, y) - g(x + 1, y) - g(x, y - 1) - g(x, y + 1))
                        .abs();
                }
            }
            s / ((i.w - 4) * (i.h - 4)) as f64
        };
        let soft = go("blur", json!({"method": "gaussian", "radius": 1.2}), &img);
        let sharp = go("smartsharp", json!({}), &soft);
        let gain = energy(&sharp) / energy(&soft);
        assert!(gain > 1.25, "edge energy only x{gain:.2}");
        // Flat gray with noise of +-3 stays as it was.
        let mut flat = Image::new(w, h, [0, 0, 0]);
        let mut seed = 12345u32;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
                flat.set(x, y, [(125 + (seed >> 16) % 7) as u8; 3]);
            }
        }
        let sd = |i: &Image| {
            let m = i.px.iter().map(|p| p[1] as f64).sum::<f64>() / i.px.len() as f64;
            (i.px.iter().map(|p| (p[1] as f64 - m).powi(2)).sum::<f64>() / i.px.len() as f64).sqrt()
        };
        let noisy = go("smartsharp", json!({}), &flat);
        assert!(
            sd(&noisy) < sd(&flat) * 1.1,
            "noise grew {:.2} -> {:.2}",
            sd(&flat),
            sd(&noisy)
        );
    }

    /// UX-77: a parameter shows only with the method that uses it.
    #[test]
    fn only_the_chosen_methods_settings_are_used() {
        let op = find("blur").unwrap();
        let par = |n: &str| op.params.iter().find(|p| p.name == n).unwrap();
        let with = |m: &str| {
            let mut p = Map::new();
            p.insert("method".into(), json!(m));
            p
        };
        assert!(used(op, &Map::new(), par("radius")), "gaussian by default");
        assert!(!used(op, &Map::new(), par("size")));
        assert!(!used(op, &Map::new(), par("focus")));
        assert!(used(op, &with("box"), par("size")) && !used(op, &with("box"), par("radius")));
        assert!(used(op, &with("focus"), par("focus")));
        assert!(used(op, &Map::new(), par("method")), "the choice itself");
        // Every operation keeps at least one parameter shown, whatever the
        // choices are at their defaults.
        for o in all() {
            if !o.params.is_empty() {
                assert!(
                    o.params.iter().any(|p| used(o, &Map::new(), p)),
                    "{}",
                    o.name
                );
            }
        }
    }

    use super::*;

    /// UX-188: the web build leaves out what needs the desktop app.
    #[test]
    fn the_web_leaves_out_model_operations() {
        for name in NEEDS_DESKTOP {
            let op = find(name).unwrap();
            assert!(!here_on(op, true), "{name} on the web");
            assert!(here_on(op, false), "{name} on the desktop");
        }
        assert!(here_on(find("posterize").unwrap(), true));
    }

    /// UX-56: a quick preview runs on a small copy but is given the
    /// selection of the full-size picture; it must not panic.
    #[test]
    fn a_full_size_selection_on_a_small_copy_does_not_panic() {
        let small = Image::new(100, 80, [90, 90, 90]);
        let (w, h) = (400, 320);
        let mut sel = Mask {
            w,
            h,
            data: vec![0; w * h],
        };
        for y in 100..260 {
            for x in 150..360 {
                sel.data[y * w + x] = 255;
            }
        }
        let none = Images::new();
        for name in ["light", "blur", "oil_paint", "mosaic"] {
            let op = find(name).unwrap();
            let params = proxy_params(op, &catalog_defaults(op), 0.25);
            let sel_small = mask_for_copy(&sel, small.w, small.h);
            let out = run_mixed(op, &params, &small, Some(&sel_small), &none, Mix::default());
            assert!(out.is_ok(), "{name}: {out:?}");
            // The scaled mask covers the same part of the picture.
            let covered = sel_small.data.iter().filter(|&&v| v > 0).count();
            let want = (210 * 160) as f64 / (400.0 * 320.0) * (100.0 * 80.0);
            assert!(
                (covered as f64 - want).abs() < want * 0.15,
                "{covered} vs {want}"
            );
        }
    }

    /// UX-106: every pixel-sized operation runs at tiny scale factors on a
    /// tiny copy, with and without a selection, without failing or panicking.
    /// UX-430: the slow operations are known, and each can preview on a
    /// smaller copy.
    #[test]
    fn slow_previews_are_of_operations_that_can_use_a_copy() {
        let slow: Vec<&str> = all()
            .filter(|op| slow_to_preview(op))
            .map(|op| op.name)
            .collect();
        assert_eq!(slow.len(), 15, "{slow:?}");
        assert!(!slow_to_preview(find("levels").unwrap()));
    }

    #[test]
    fn pixel_sized_operations_survive_small_copies() {
        let none = Images::new();
        for name in [
            "blur",
            "oil_paint",
            "pastel",
            "crayons",
            "patches",
            "gouache",
            "stroke_paint",
            "tilt_shift",
            "deblur",
            "high_pass",
            "glitch",
            "mosaic",
            "faceted_glass",
            "scatter",
        ] {
            let op = find(name).unwrap();
            assert!(pixel_sized(op));
            for (w, h) in [(24, 16), (61, 37)] {
                let img = Image::new(w, h, [120, 80, 40]);
                let mut sel = Mask {
                    w,
                    h,
                    data: vec![0; w * h],
                };
                for y in h / 4..h * 3 / 4 {
                    for x in w / 4..w * 3 / 4 {
                        sel.data[y * w + x] = 255;
                    }
                }
                for f in [0.05f32, 0.3, 1.0] {
                    let params = proxy_params(op, &catalog_defaults(op), f);
                    for s in [None, Some(&sel)] {
                        let out = run_mixed(op, &params, &img, s, &none, Mix::default());
                        assert!(out.is_ok(), "{name} {w}x{h} f={f}: {out:?}");
                    }
                }
            }
        }
    }

    /// UX-267: Pastel's description says what the effect does now (blended
    /// diagonal strokes that keep the edges), not shapes it no longer follows.
    #[test]
    fn pastel_describes_what_it_does() {
        let d = find("pastel").unwrap().description;
        assert!(d.contains("diagonal") && d.contains("edges"), "{d}");
        assert!(!d.contains("follow"), "{d}");
    }

    /// UX-267, UX-268: Pastel and Crayons are artistic effects an agent
    /// sees, with ranges and help on every setting, that keep the picture's
    /// size, honor a selection and (as the brush does) a mask.
    #[test]
    fn pastel_and_crayons_are_artistic_effects() {
        let none = Images::new();
        for (name, params) in [
            (
                "pastel",
                &["size", "detail", "paper", "strength", "seed"][..],
            ),
            (
                "crayons",
                &[
                    "size", "length", "pressure", "paper", "angle", "strength", "seed",
                ][..],
            ),
        ] {
            let op = find(name).unwrap();
            assert_eq!(op.group, "artistic");
            let names: Vec<_> = op.params.iter().map(|p| p.name).collect();
            assert_eq!(names, params, "{name}");
            for p in op.params {
                assert!(!p.help.is_empty(), "{name}.{}", p.name);
            }
            assert!(pixel_sized(op));
            let mut img = Image::new(64, 48, [200, 60, 60]);
            for x in 0..32 {
                for y in 0..48 {
                    img.set(x, y, [40, 90, 200]);
                }
            }
            let mut sel = Mask {
                w: 64,
                h: 48,
                data: vec![0; 64 * 48],
            };
            for y in 0..48 {
                for x in 32..64 {
                    sel.data[y * 64 + x] = 255;
                }
            }
            let out = run(op, &catalog_defaults(op), &img, Some(&sel), &none).unwrap();
            assert_eq!((out.w, out.h), (64, 48));
            for y in 0..48 {
                for x in 0..32 {
                    assert_eq!(out.get(x, y), img.get(x, y), "{name} outside the selection");
                }
            }
            assert!(out != img, "{name} did nothing");
            // Out of range is refused.
            let bad = json!({"strength": 101});
            assert!(run(op, bad.as_object().unwrap(), &img, None, &none).is_err());
        }
    }

    fn catalog_defaults(op: &Operation) -> Map<String, Value> {
        let mut m = Map::new();
        for p in op.params {
            match p.kind {
                Kind::Int { default, .. } => {
                    m.insert(p.name.into(), json!(default));
                }
                Kind::Float { default, .. } => {
                    m.insert(p.name.into(), json!(default));
                }
                Kind::Choice { default, .. } => {
                    m.insert(p.name.into(), json!(default));
                }
                Kind::Bool { default } => {
                    m.insert(p.name.into(), json!(default));
                }
                _ => {}
            }
        }
        m
    }

    /// UX-56: a quick preview on a copy at a quarter of the size, with
    /// its pixel sizes scaled, looks like the full result at that size.
    #[test]
    fn a_scaled_preview_looks_like_the_full_result() {
        const SAMPLE: &[u8] = include_bytes!("../../assets/sample.jpg");
        let img = crate::formats::load_bytes(SAMPLE, Some(crate::formats::Format::Jpeg)).unwrap();
        let none = Images::new();
        let op = find("blur").unwrap();
        let params = json!({"method": "gaussian", "radius": 12.0});
        let full = run(op, params.as_object().unwrap(), &img, None, &none).unwrap();
        let small = crate::engine::thumbnail(&img, img.w / 4);
        let f = small.w as f32 / img.w as f32;
        let scaled = proxy_params(op, params.as_object().unwrap(), f);
        assert!(
            scaled["radius"].as_f64().unwrap() < 4.0,
            "radius scaled: {scaled:?}"
        );
        let quick = run(op, &scaled, &small, None, &none).unwrap();
        let want = crate::engine::thumbnail(&full, small.w);
        let diff: usize = quick
            .px
            .iter()
            .zip(&want.px)
            .map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c]) as usize).sum::<usize>())
            .sum();
        let mean = diff as f64 / (quick.px.len() * 3) as f64;
        assert!(mean < 2.5, "mean difference {mean:.2} levels");
        // Unscaled, the same radius on the small copy is far off.
        let wrong = run(op, params.as_object().unwrap(), &small, None, &none).unwrap();
        let off: usize = wrong
            .px
            .iter()
            .zip(&want.px)
            .map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c]) as usize).sum::<usize>())
            .sum();
        assert!(off > diff, "scaling must help: {off} vs {diff}");
        // Other operations and the minimums are left alone.
        let curves = find("curves").unwrap();
        let p = json!({"channel": "all"});
        assert_eq!(
            &proxy_params(curves, p.as_object().unwrap(), 0.25),
            p.as_object().unwrap()
        );
        let tiny = proxy_params(
            op,
            json!({"method": "box", "size": 5}).as_object().unwrap(),
            0.1,
        );
        assert!(
            tiny["size"].as_i64().unwrap() >= 2,
            "not below the minimum: {tiny:?}"
        );
    }

    /// UX-96: the Gradient operation (the one agents and the Fill
    /// menu's Gradient item use) dithers a gentle ramp too.
    #[test]
    fn the_gradient_operation_does_not_band() {
        let img = Image::new(64, 300, [0, 0, 0]);
        let none = Images::new();
        let out = run(
            find("gradient").unwrap(),
            json!({"direction": "vertical", "from": "#7a9ad0", "to": "#8aa8dc"})
                .as_object()
                .unwrap(),
            &img,
            None,
            &none,
        )
        .unwrap();
        assert_eq!(
            out.get(0, 0),
            [0x7a, 0x9a, 0xd0],
            "starts at color #1 at the top (UX-146)"
        );
        assert_eq!(
            out.get(0, 299),
            [0x8a, 0xa8, 0xdc],
            "ends at color #2 at the bottom"
        );
        // A row in the middle of a band is not flat: two levels alternate.
        let levels: std::collections::BTreeSet<u8> = (0..64).map(|x| out.get(x, 158)[0]).collect();
        assert!(levels.len() >= 2, "banded: {levels:?}");
        // And no pixel strays from the exact ramp by a level.
        for y in (0..300).step_by(7) {
            let exact = 0x7a as f64 + 16.0 * y as f64 / 299.0;
            for x in 0..64 {
                assert!((out.get(x, y)[0] as f64 - exact).abs() < 1.0, "({x}, {y})");
            }
        }
    }

    /// UX-147: Hue / saturation's saturation keeps lightness, and
    /// the slider works all the way; the hue shift is untouched.
    #[test]
    fn hue_saturation_keeps_lightness_and_the_slider_works_all_the_way() {
        let mut img = Image::new(2, 1, [255, 0, 0]);
        img.set(1, 0, [140, 120, 100]);
        let none = Images::new();
        let hs = |params: serde_json::Value| {
            run(
                find("hue_saturation").unwrap(),
                params.as_object().unwrap(),
                &img,
                None,
                &none,
            )
            .unwrap()
        };
        assert_eq!(
            hs(json!({"saturation": -255})).get(0, 0),
            [128, 128, 128],
            "red at -255 is mid gray"
        );
        assert_eq!(hs(json!({"saturation": -128})).get(0, 0), [191, 64, 64]);
        let chroma = |p: Rgb| p.iter().max().unwrap() - p.iter().min().unwrap();
        let (a, b, c) = (
            chroma(hs(json!({"saturation": 64})).get(1, 0)),
            chroma(hs(json!({"saturation": 128})).get(1, 0)),
            chroma(hs(json!({"saturation": 255})).get(1, 0)),
        );
        assert!(40 < a && a < b && b < c && c == 240, "{a} {b} {c}");
        let g = hs(json!({"hue_shift": 120})).get(0, 0);
        assert!(
            g[1] > 200 && g[0] < 40 && g[2] < 40,
            "red turned green: {g:?}"
        );
    }

    /// UX-102: the default Reduce noise clearly cleans grain.
    #[test]
    fn reduce_noise_defaults_clean_grain() {
        const SAMPLE: &[u8] = include_bytes!("../../assets/sample.jpg");
        let clean = crate::formats::load_bytes(SAMPLE, Some(crate::formats::Format::Jpeg)).unwrap();
        let mut noisy = clean.clone();
        let mut r = crate::core::LcgRand::new(7);
        let mut u = || (r.rand() as f64 + 1.0) / 32769.0;
        for p in &mut noisy.px {
            for c in 0..3 {
                let g = (-2.0 * u().ln()).sqrt() * (2.0 * std::f64::consts::PI * u()).cos();
                p[c] = (p[c] as f64 + 18.0 * g).round().clamp(0.0, 255.0) as u8;
            }
        }
        let psnr = |a: &Image| {
            let mut sum = 0.0;
            for (p, q) in clean.px.iter().zip(&a.px) {
                for c in 0..3 {
                    let d = p[c] as f64 - q[c] as f64;
                    sum += d * d;
                }
            }
            10.0 * (255.0f64 * 255.0 / (sum / (clean.px.len() * 3) as f64)).log10()
        };
        let none = Images::new();
        let go = |p: Value| {
            run(
                find("reduce_noise").unwrap(),
                p.as_object().unwrap(),
                &noisy,
                None,
                &none,
            )
            .unwrap()
        };
        let before = psnr(&noisy);
        let default = psnr(&go(json!({})));
        let median = psnr(&go(json!({"method": "median"})));
        assert!(default > before + 3.0, "{before:.1} → {default:.1} dB");
        assert!(
            default > median + 2.0,
            "default {default:.1}, median {median:.1}"
        );
    }

    /// UX-314: Blur's focus only blurs (0 to 255, starting at a blur); an old
    /// macro's negative Focus still runs, as the old Focus, and sharpens.
    #[test]
    fn blur_focus_only_blurs_and_an_old_negative_focus_still_sharpens() {
        let blur = find("blur").unwrap();
        let focus = blur.params.iter().find(|p| p.name == "focus").unwrap();
        assert!(matches!(
            focus.kind,
            Kind::Int {
                min: 0,
                max: 255,
                default: 64
            }
        ));
        let mut img = Image::new(24, 8, [80; 3]);
        for y in 0..8 {
            for x in 12..24 {
                img.set(x, y, [160; 3]);
            }
        }
        let none = Images::new();
        let obj = |v: Value| v.as_object().unwrap().clone();
        // The default blurs: the step's two sides come closer.
        let out = run(blur, &obj(json!({"method": "focus"})), &img, None, &none).unwrap();
        assert!(
            out.get(11, 4)[0] > 80 && out.get(12, 4)[0] < 160,
            "{:?}",
            out.get(11, 4)
        );
        // A negative value is refused in Blur.
        let neg = obj(json!({"method": "focus", "focus": -90}));
        assert!(run(blur, &neg, &img, None, &none).is_err());
        // The old name with a negative value runs the old Focus.
        let (o, p, note) = resolve("focus", &obj(json!({"focus": -90}))).unwrap();
        assert_eq!(o.name, "focus");
        assert!(note.unwrap().contains("sharpens"));
        let sharp = run(o, &p, &img, None, &none).unwrap();
        assert!(
            sharp.get(11, 4)[0] < 80 && sharp.get(12, 4)[0] > 160,
            "overshoot"
        );
    }

    /// C-8: each merged method is pixel-identical to the operation it
    /// replaces.
    #[test]
    fn merged_operations_match_the_ones_they_replace() {
        let mut img = Image::new(40, 30, [0, 0, 0]);
        let mut r = crate::core::LcgRand::new(3);
        for p in img.px.iter_mut() {
            *p = [r.rand() as u8, r.rand() as u8, r.rand() as u8];
        }
        let none = Images::new();
        let run_old = |name: &str, p: Value| {
            run(retired(name), p.as_object().unwrap(), &img, None, &none).unwrap()
        };
        let run_new = |name: &str, p: Value| {
            run(
                find(name).unwrap(),
                p.as_object().unwrap(),
                &img,
                None,
                &none,
            )
            .unwrap()
        };
        let cases = [
            (
                "despeckle",
                json!({"size": 5}),
                "reduce_noise",
                json!({"method": "median", "size": 5}),
            ),
            (
                "true_despeckle",
                json!({"degree": 40, "gap": 20, "size": 5}),
                "reduce_noise",
                json!({"method": "specks", "degree": 40, "gap": 20, "size": 5}),
            ),
            (
                "harmonic_smooth",
                json!({"size": 5}),
                "reduce_noise",
                json!({"method": "harmonic", "size": 5}),
            ),
            (
                "sigma_filter",
                json!({"gap": 40, "size": 5}),
                "reduce_noise",
                json!({"method": "edge_preserving", "gap": 40, "size": 5}),
            ),
            (
                "sharpsmooth",
                json!({"contrast": 30, "gap": 60, "size": 5}),
                "reduce_noise",
                json!({"method": "edge_preserving_contrast", "contrast": 30, "gap": 60, "size": 5}),
            ),
            (
                "sharpen",
                json!({}),
                "unsharp_mask",
                json!({"preset": "mild"}),
            ),
            (
                "heavy_sharpen",
                json!({}),
                "unsharp_mask",
                json!({"preset": "strong"}),
            ),
            (
                "smooth",
                json!({"size": 4}),
                "blur",
                json!({"method": "box", "size": 4}),
            ),
            (
                "focus",
                json!({"focus": 90}),
                "blur",
                json!({"method": "focus", "focus": 90}),
            ),
        ];
        for (old, op, new, np) in cases {
            assert_eq!(run_old(old, op), run_new(new, np), "{old} vs {new}");
        }
        // Old names resolve to the same thing (C-7).
        for (old, op, new, np) in [
            (
                "despeckle",
                json!({"size": 5}),
                "reduce_noise",
                json!({"method": "median", "size": 5}),
            ),
            (
                "focus",
                json!({"focus": 40}),
                "blur",
                json!({"method": "focus", "focus": 40}),
            ),
        ] {
            let (o, p, note) = resolve(old, op.as_object().unwrap()).unwrap();
            assert_eq!((o.name, Value::Object(p)), (new, np));
            assert!(note.unwrap().contains(o.title));
        }
    }

    #[test]
    fn retired_operations_are_hidden_and_resolve_to_successors() {
        for name in RETIRED {
            assert!(find(name).is_none(), "{name} is listed");
        }
        let p = |v: Value| v.as_object().unwrap().clone();
        let (o, q, _) = resolve("gamma", &p(json!({"gamma": 1.5}))).unwrap();
        assert_eq!(
            (o.name, Value::Object(q)),
            ("levels", json!({"channel": "rgb", "gamma": 1.5}))
        );
        let (_, q, _) = resolve(
            "gamma",
            &p(json!({"gamma": 2.0, "red": false, "green": false})),
        )
        .unwrap();
        assert_eq!(q["channel"], "blue");
        assert!(resolve("gamma", &p(json!({"red": false}))).is_err());
        let (o, q, _) = resolve("shadows_up", &p(json!({"percent": 30}))).unwrap();
        assert_eq!((o.name, q["shadows"].clone()), ("light", json!(30)));
        let (o, q, _) = resolve("local_decontrast", &p(json!({"degree": 50}))).unwrap();
        assert_eq!((o.name, q["amount"].clone()), ("clarity", json!(-25)));
        assert!(resolve("deinterlace", &Map::new()).is_err());
        assert!(resolve("layer", &Map::new()).is_err());
        assert!(resolve("no_such_thing", &Map::new()).is_err());
        let (o, _, note) = resolve("levels", &Map::new()).unwrap();
        assert_eq!((o.name, note), ("levels", None));
    }

    #[test]
    fn gaussian_blur_keeps_flat_areas_and_softens_edges() {
        let mut img = Image::new(200, 20, [20, 20, 20]);
        for y in 0..20 {
            for x in 100..200 {
                img.set(x, y, [220, 220, 220]);
            }
        }
        for radius in [1.0, 4.0, 12.0] {
            let p = json!({"method": "gaussian", "radius": radius});
            let out = run(
                find("blur").unwrap(),
                p.as_object().unwrap(),
                &img,
                None,
                &Images::new(),
            )
            .unwrap();
            assert_eq!(
                out.get(2, 10),
                img.get(2, 10),
                "far from the edge, radius {radius}"
            );
            let edge = out.get(100, 10)[0];
            assert!(
                edge > 30 && edge < 210,
                "the edge softens at {radius}: {edge}"
            );
        }
    }

    fn gradient(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                img.set(
                    x,
                    y,
                    [(x * 255 / w.max(1)) as u8, (y * 255 / h.max(1)) as u8, 128],
                );
            }
        }
        img
    }

    /// UX-215: the horizontal wave shifts rows sideways (horizontal
    /// stripes stay, vertical ones turn wavy); the vertical wave the other
    /// way round.
    #[test]
    fn waves_shift_rows_and_columns() {
        let op = find("deform").unwrap();
        let stripes = |vertical: bool| {
            let mut img = Image::new(60, 60, [0, 0, 0]);
            for y in 0..60 {
                for x in 0..60 {
                    let on = if vertical {
                        (x / 6) % 2 == 0
                    } else {
                        (y / 6) % 2 == 0
                    };
                    if on {
                        img.set(x, y, [255, 255, 255]);
                    }
                }
            }
            img
        };
        let run_kind = |k: &str, img: &Image| {
            let p = json!({"kind": k, "distortion": 50});
            run(op, p.as_object().unwrap(), img, None, &Images::new()).unwrap()
        };
        let (h, v) = (stripes(false), stripes(true));
        let changed = |a: &Image, b: &Image| a.px.iter().zip(&b.px).filter(|(p, q)| p != q).count();
        assert!(
            changed(&run_kind("horizontal_wave", &h), &h) < 60,
            "rows only shift sideways"
        );
        assert!(
            changed(&run_kind("horizontal_wave", &v), &v) > 200,
            "columns turn wavy"
        );
        assert!(changed(&run_kind("vertical_wave", &v), &v) < 60);
        assert!(changed(&run_kind("vertical_wave", &h), &h) > 200);
    }

    #[test]
    fn every_operation_runs_with_defaults() {
        let img = gradient(40, 30);
        for op in all() {
            // These run downloaded models (tests/ai_models.rs).
            if matches!(
                op.name,
                "upscale"
                    | "lens_blur"
                    | "relight"
                    | "denoise"
                    | "jpeg_ai"
                    | "colorize_ai"
                    | "line_drawing"
                    | "outline_ai"
                    | "cartoon_portrait"
                    | "styles_ai"
                    | "beauty"
                    | "reshape_face"
                    | "remove_text"
                    | "scan_document"
            ) {
                continue;
            }
            let params = Map::new();
            let r = run(op, &params, &img, None, &Images::new());
            let needs_image = op.params.iter().any(|p| {
                (matches!(p.kind, Kind::Image) && !optional_image(p))
                    || matches!(p.kind, Kind::Points { min: 1.., .. })
            });
            if op.name == "resize"
                || op.name == "crop"
                || op.name == "remove_object"
                || op.name == "stroke"
                // UX-174: a picture with no JPEG block grid is refused.
                || op.name == "jpeg_artifacts"
                // UX-185: an area under 64 pixels each way is refused.
                || op.name == "reel_scratches"
                // UX-360: a picture with no open sky is refused.
                || op.name == "replace_sky"
                || needs_image
            {
                assert!(r.is_err(), "{} should need arguments", op.name);
            } else {
                let out = r.unwrap_or_else(|e| panic!("{}: {e}", op.name));
                assert!(out.w > 0 && out.h > 0, "{}", op.name);
            }
        }
    }

    /// S-4: `shape` draws between its two points through the selection,
    /// covers what it draws, is named in History after its kind, and a
    /// zero-size shape is no history step (L-3).
    #[test]
    fn shape_draws_covers_and_is_named_after_its_kind() {
        let img = gradient(60, 40);
        let op = find("shape").unwrap();
        let p = json!({"kind": "rectangle", "points": [[10, 10], [40, 30]], "color": "#ff0000"});
        let out = run(op, p.as_object().unwrap(), &img, None, &Images::new()).unwrap();
        assert_eq!(out.get(10, 20), [255, 0, 0], "the border");
        assert_eq!(out.get(25, 20), img.get(25, 20), "the inside");
        // Through a selection: the stroke's right side is left out, and the
        // coverage follows.
        let mut m = Mask::empty(60, 40);
        for y in 0..40 {
            for x in 0..30 {
                m.data[y * 60 + x] = 255;
            }
        }
        let out = run(op, p.as_object().unwrap(), &img, Some(&m), &Images::new()).unwrap();
        assert_eq!(out.get(10, 20), [255, 0, 0]);
        assert_eq!(out.get(40, 20), img.get(40, 20), "outside the selection");
        let cover = fill_cover(op, p.as_object().unwrap(), Some(&m), 60, 40);
        assert_eq!(cover.get(10, 20), 255);
        assert_eq!(cover.get(40, 20), 0);
        assert_eq!(cover.get(25, 20), 0, "the inside is not covered");
        // A fill without a stroke covers the inside only.
        let p = json!({"kind": "ellipse", "points": [[10, 10], [50, 30]], "width": 0, "fill": true, "fill_color": "#0000ff"});
        let out = run(op, p.as_object().unwrap(), &img, None, &Images::new()).unwrap();
        assert_eq!(out.get(30, 20), [0, 0, 255]);
        assert_eq!(out.get(10, 10), img.get(10, 10));
        // No stroke and no fill: nothing to draw, said as an error.
        let p = json!({"kind": "rectangle", "points": [[10, 10], [50, 30]], "width": 0});
        let e = run(op, p.as_object().unwrap(), &img, None, &Images::new()).unwrap_err();
        assert!(e.contains("nothing to draw"), "{e}");
        // History names the kind.
        let arrow = json!({"kind": "arrow"});
        assert_eq!(history_text(op, arrow.as_object().unwrap()), "Arrow");
        assert_eq!(history_text(op, &Map::new()), "Rectangle");
        // L-3: a zero-size shape changes nothing and leaves no step.
        let mut d = crate::engine::Document::new(img.clone(), None);
        let p = json!({"kind": "arrow", "points": [[20, 20], [20, 20]], "fill": true});
        d.apply(
            "shape",
            p.as_object().unwrap(),
            &Images::new(),
            Mix::default(),
        )
        .unwrap();
        assert!(d.history.is_empty(), "{:?}", d.history);
        let p = json!({"kind": "arrow", "points": [[5, 20], [55, 20]]});
        d.apply(
            "shape",
            p.as_object().unwrap(),
            &Images::new(),
            Mix::default(),
        )
        .unwrap();
        assert_eq!(d.history.len(), 1);
        assert_eq!(d.stack.flattened().get(30, 20), [255, 0, 0]);
    }

    #[test]
    fn selection_limits_the_change() {
        let img = gradient(20, 20);
        let mut m = Mask::empty(20, 20);
        for y in 5..10 {
            for x in 5..10 {
                m.data[y * 20 + x] = 255;
            }
        }
        let params = json!({"color": "#ff0000"});
        let out = run(
            find("fill").unwrap(),
            params.as_object().unwrap(),
            &img,
            Some(&m),
            &Images::new(),
        )
        .unwrap();
        assert_eq!(out.get(7, 7), [255, 0, 0]);
        assert_eq!(out.get(0, 0), img.get(0, 0));
        assert_eq!(out.get(12, 12), img.get(12, 12));
    }

    #[test]
    fn bad_parameters_are_reported() {
        let img = gradient(8, 8);
        let op = retired("smooth");
        let too_big = json!({"size": 99});
        assert!(
            run(op, too_big.as_object().unwrap(), &img, None, &Images::new())
                .unwrap_err()
                .contains("outside")
        );
        let unknown = json!({"radius": 3});
        assert!(
            run(op, unknown.as_object().unwrap(), &img, None, &Images::new())
                .unwrap_err()
                .contains("unknown parameter")
        );
    }

    /// AS-75: parameters only one other operation has run that operation.
    #[test]
    fn parameters_that_belong_to_one_other_operation_run_it() {
        let p = json!({"method": "manual", "temperature": -30});
        let (op, params, note) = resolve("color_balance", p.as_object().unwrap()).unwrap();
        assert_eq!(op.name, "white_balance");
        assert_eq!(params.len(), 2);
        assert!(note.unwrap().contains("they are white_balance's"));
        // Parameters the named operation has: nothing is redirected.
        let own = json!({"midtones_yellow_blue": -30});
        let (op, _, note) = resolve("color_balance", own.as_object().unwrap()).unwrap();
        assert_eq!(op.name, "color_balance");
        assert!(note.is_none());
        // Names nobody has, or shared by several operations: still an error later.
        let nobody = json!({"zzz": 1});
        assert_eq!(
            resolve("color_balance", nobody.as_object().unwrap())
                .unwrap()
                .0
                .name,
            "color_balance"
        );
        let shared = json!({"method": "gaussian"});
        assert_ne!(
            resolve("light", shared.as_object().unwrap())
                .unwrap()
                .1
                .len(),
            0
        );
    }

    /// AS-73: for every operation, parameters nested under its own name
    /// stay its own, whatever other operation has a parameter of that name.
    #[test]
    fn every_operation_unwraps_its_own_name() {
        for op in all() {
            if op.params.iter().any(|p| p.name == op.name) {
                continue;
            }
            let nested = json!({ op.name: {} });
            let (got, _, _) = resolve(op.name, nested.as_object().unwrap()).unwrap();
            assert_eq!(got.name, op.name);
        }
    }

    /// AS-73: parameters nested under the operation's own name are used as
    /// the parameters, with a note; other nesting is still refused.
    #[test]
    fn parameters_nested_under_the_operations_own_name_are_unwrapped() {
        let nested = json!({"light": {"exposure": -0.3}});
        let (op, params, note) = resolve("light", nested.as_object().unwrap()).unwrap();
        assert_eq!(op.name, "light");
        assert_eq!(params.get("exposure"), Some(&json!(-0.3)));
        assert!(note.unwrap().contains("go directly in `parameters`"));
        // Flat parameters are untouched, with no note.
        let flat = json!({"exposure": 0.5});
        let (_, params, note) = resolve("light", flat.as_object().unwrap()).unwrap();
        assert_eq!(params, *flat.as_object().unwrap());
        assert!(note.is_none());
        // Another operation's name is not this operation's to unwrap.
        let other = json!({"white_balance": {"temperature": -30}});
        let (_, params, note) = resolve("color_balance", other.as_object().unwrap()).unwrap();
        assert!(params.contains_key("white_balance") && note.is_none());
        // And it runs: the nested form applies like the flat one.
        let img = gradient(8, 8);
        let (op, params, _) = resolve("light", nested.as_object().unwrap()).unwrap();
        assert!(run(op, &params, &img, None, &Images::new()).is_ok());
    }

    /// AS-72: the error names the operation a nested or misplaced parameter
    /// belongs to (color_balance asked for `temperature` or nested
    /// `white_balance`: the default model did both for "make it cooler").
    #[test]
    fn an_unknown_parameter_names_its_owner() {
        let img = gradient(8, 8);
        let cb = find("color_balance").unwrap();
        let nested = json!({"white_balance": {"temperature": -30}});
        let e = run(cb, nested.as_object().unwrap(), &img, None, &Images::new()).unwrap_err();
        assert!(
            e.contains("`white_balance` is an operation of its own"),
            "{e}"
        );
        let misplaced = json!({"temperature": -30});
        let e = run(
            cb,
            misplaced.as_object().unwrap(),
            &img,
            None,
            &Images::new(),
        )
        .unwrap_err();
        assert!(e.contains("`temperature` belongs to white_balance"), "{e}");
        let plain = json!({"zzz": 1});
        let e = run(cb, plain.as_object().unwrap(), &img, None, &Images::new()).unwrap_err();
        assert!(
            !e.contains("belongs to") && !e.contains("of its own"),
            "{e}"
        );
    }

    /// AS-44: a generic word for the thing to choose points to the choice.
    /// AS-77: one point may come without the list around it; anything
    /// else that is not a list of points is still refused.
    #[test]
    fn one_point_needs_no_list_around_it() {
        let blur = find("lens_blur").unwrap();
        let ok = |v: Value| {
            let m = json!({"focus": v}).as_object().unwrap().clone();
            check(blur, &m)
        };
        assert!(ok(json!([[340, 620]])).is_ok());
        assert!(ok(json!([340, 620])).is_ok());
        for bad in [json!("subject"), json!(0.35), json!([[1, 2], [3, 4]])] {
            assert!(ok(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_generic_key_points_to_the_choice_parameter() {
        let p = json!({"name": "sunset"});
        let e = run(
            find("look").unwrap(),
            p.as_object().unwrap(),
            &gradient(8, 8),
            None,
            &Images::new(),
        )
        .unwrap_err();
        assert!(e.contains("Did you mean look?"), "{e}");
    }

    /// AS-44: the unknown-parameter error names near matches and ranges.
    #[test]
    fn an_unknown_parameter_suggests_and_shows_ranges() {
        let op = find("color_balance").unwrap();
        let p = json!({"blue_level": 20});
        let e = run(
            op,
            p.as_object().unwrap(),
            &gradient(8, 8),
            None,
            &Images::new(),
        )
        .unwrap_err();
        assert!(e.contains("Did you mean shadows_yellow_blue or midtones_yellow_blue or highlights_yellow_blue?"), "{e}");
        assert!(
            e.contains("midtones_yellow_blue (-100..100, default 0)"),
            "{e}"
        );
    }

    /// UX-123: the stroke is a line along the selection's edge, on it,
    /// inside it or outside it; with no selection it says so.
    #[test]
    fn stroke_draws_along_the_edge_of_the_selection() {
        let img = Image::new(40, 40, [0, 0, 255]);
        let mut sel = Mask::empty(40, 40);
        for y in 10..30 {
            for x in 10..30 {
                sel.data[y * 40 + x] = 255;
            }
        }
        let stroke = |pos: &str| {
            let p = json!({"width": 4, "color": "#ff0000", "position": pos});
            run(
                find("stroke").unwrap(),
                p.as_object().unwrap(),
                &img,
                Some(&sel),
                &Images::new(),
            )
            .unwrap()
        };
        let red = [255, 0, 0];
        let center = stroke("center");
        assert_eq!(center.get(10, 20), red, "just inside the left edge");
        assert_eq!(center.get(9, 20), red, "just outside it");
        assert_eq!(center.get(20, 20), [0, 0, 255], "the middle is untouched");
        assert_eq!(center.get(2, 2), [0, 0, 255], "far away too");
        let inside = stroke("inside");
        assert_eq!(inside.get(11, 20), red);
        assert_eq!(inside.get(9, 20), [0, 0, 255], "nothing outside");
        let outside = stroke("outside");
        assert_eq!(outside.get(8, 20), red);
        assert_eq!(outside.get(11, 20), [0, 0, 255], "nothing inside");
        let p = json!({});
        let err = run(
            find("stroke").unwrap(),
            p.as_object().unwrap(),
            &img,
            None,
            &Images::new(),
        )
        .unwrap_err();
        assert!(err.contains("make a selection first"), "{err}");
    }

    /// UX-123: whatever the selection (empty, full, scattered), image size
    /// (1 pixel wide up) and width, the stroke never panics and returns an
    /// image of the same size, or says it needs a selection.
    #[test]
    fn stroke_survives_odd_selections_and_sizes() {
        let mut r = crate::core::LcgRand::new(5);
        for round in 0..300 {
            let (w, h) = (1 + r.rand() as usize % 40, 1 + r.rand() as usize % 40);
            let mut sel = Mask::empty(w, h);
            for v in sel.data.iter_mut() {
                *v = match round % 4 {
                    0 => 0,
                    1 => 255,
                    2 => (r.rand() % 256) as u8,
                    _ => {
                        if r.rand() % 7 == 0 {
                            255
                        } else {
                            0
                        }
                    }
                };
            }
            let width = 1.0 + (r.rand() % 120) as f32;
            for pos in ["center", "inside", "outside"] {
                let band = stroke_band(&sel, width, pos);
                assert_eq!(band.len(), w * h);
                let img = Image::new(w, h, [9, 9, 9]);
                let p = json!({"width": width as i64, "position": pos});
                let out = run(
                    find("stroke").unwrap(),
                    p.as_object().unwrap(),
                    &img,
                    Some(&sel),
                    &Images::new(),
                );
                // No selected pixel at all: told so; otherwise an image comes back.
                match out {
                    Ok(o) => assert_eq!((o.w, o.h), (w, h)),
                    Err(e) => assert!(e.contains("selection"), "{e}"),
                }
            }
        }
    }

    /// UX-119: Wind out fades into the picture's own average color by
    /// default; a call that names a color and no `fade` keeps its color.
    #[test]
    fn wind_out_fades_into_the_picture_by_default() {
        let mut img = Image::new(60, 40, [200, 180, 150]);
        for x in 0..20 {
            for y in 0..40 {
                img.px[y * 60 + x] = [220, 200, 170];
            }
        }
        let wind = |p: serde_json::Value| {
            run(
                find("wind_out").unwrap(),
                p.as_object().unwrap(),
                &img,
                None,
                &Images::new(),
            )
            .unwrap()
        };
        let default = wind(json!({"phase": 100}));
        assert!(
            default.px.iter().all(|p| p.iter().all(|&c| c > 120)),
            "no black wedge on a light photo"
        );
        let named = wind(json!({"color": "#000000", "phase": 100}));
        assert!(
            named.px.iter().any(|p| p == &[0, 0, 0]),
            "an explicit color is honored"
        );
        let chosen = wind(json!({"fade": "color", "color": "#000000", "phase": 100}));
        assert!(chosen.px.iter().any(|p| p == &[0, 0, 0]));
    }

    /// UX-114: a crop given only a size is cut from the middle; a given
    /// position is kept.
    #[test]
    fn a_crop_with_only_a_size_is_centered() {
        let mut img = Image::new(100, 60, [0, 0, 0]);
        img.px[30 * 100 + 50] = [255, 0, 0];
        let crop = |p: serde_json::Value| {
            run(
                find("crop").unwrap(),
                p.as_object().unwrap(),
                &img,
                None,
                &Images::new(),
            )
            .unwrap()
        };
        let c = crop(json!({"width": 60, "height": 60}));
        assert_eq!((c.w, c.h), (60, 60));
        assert_eq!(c.get(30, 30), [255, 0, 0], "the middle stays the middle");
        let c = crop(json!({"x": 0, "y": 0, "width": 60, "height": 60}));
        assert_eq!(c.get(50, 30), [255, 0, 0], "a given position is kept");
    }

    /// UX-295: a crop can end at a size: both given is exactly that, one is
    /// that side with the proportions kept, and a turned crop too.
    #[test]
    fn a_crop_can_end_at_a_size() {
        let img = Image::new(200, 100, [10, 20, 30]);
        let crop = |p: serde_json::Value| {
            run(
                find("crop").unwrap(),
                p.as_object().unwrap(),
                &img,
                None,
                &Images::new(),
            )
            .unwrap()
        };
        let c = crop(json!({"width": 80, "height": 100, "out_width": 40, "out_height": 50}));
        assert_eq!((c.w, c.h), (40, 50));
        let c = crop(json!({"width": 100, "height": 100, "out_width": 25}));
        assert_eq!((c.w, c.h), (25, 25), "the proportions are kept");
        let c = crop(json!({"width": 100, "height": 50, "angle": 10.0, "out_height": 10}));
        assert_eq!((c.w, c.h), (20, 10));
        let c = crop(json!({"width": 100, "height": 50}));
        assert_eq!((c.w, c.h), (100, 50), "no size asked: as cropped");
    }

    /// UX-109: Add border grows every side by `size` in the color given.
    #[test]
    fn border_adds_a_frame_on_every_side() {
        let img = Image::new(10, 6, [10, 20, 30]);
        let p = json!({"size": 3, "background": "#336699"});
        let out = run(
            find("border").unwrap(),
            p.as_object().unwrap(),
            &img,
            None,
            &Images::new(),
        )
        .unwrap();
        assert_eq!((out.w, out.h), (16, 12));
        assert_eq!(out.get(0, 0), [0x33, 0x66, 0x99]);
        assert_eq!(out.get(15, 11), [0x33, 0x66, 0x99]);
        assert_eq!(out.get(3, 3), [10, 20, 30]);
        assert_eq!(out.get(12, 8), [10, 20, 30]);
        assert_eq!(out.get(2, 5), [0x33, 0x66, 0x99]);
        let huge = json!({"size": 5000});
        assert!(
            run(
                find("border").unwrap(),
                huge.as_object().unwrap(),
                &Image::new(28000, 2, [0; 3]),
                None,
                &Images::new()
            )
            .unwrap_err()
            .contains("too large")
        );
    }

    /// UX-169: Canvas size keeps the picture's pixels at the anchor,
    /// grows or trims the other sides, and new area is the color.
    #[test]
    fn canvas_size_grows_and_trims_from_the_anchor() {
        let img = gradient(10, 6);
        let size = |p: serde_json::Value| {
            run(
                find("canvas_size").unwrap(),
                p.as_object().unwrap(),
                &img,
                None,
                &Images::new(),
            )
        };
        // Wider on the right only: the picture stays at the left.
        let out = size(json!({"width": 16, "anchor": "left", "background": "#ff0000"})).unwrap();
        assert_eq!((out.w, out.h), (16, 6));
        assert_eq!(out.get(0, 0), img.get(0, 0));
        assert_eq!(out.get(9, 5), img.get(9, 5));
        assert_eq!(out.get(10, 3), [255, 0, 0]);
        // Centered and taller by 4: 2 rows above, 2 below.
        let out = size(json!({"height": 4, "relative": true})).unwrap();
        assert_eq!((out.w, out.h), (10, 10));
        assert_eq!(out.get(3, 2), img.get(3, 0));
        assert_eq!(out.get(3, 1), [255, 255, 255]);
        assert_eq!(out.get(3, 8), [255, 255, 255]);
        // Trimmed from the bottom-right anchor: the top-left goes.
        let out = size(json!({"width": 4, "height": 3, "anchor": "bottom_right"})).unwrap();
        assert_eq!((out.w, out.h), (4, 3));
        assert_eq!(out.get(0, 0), img.get(6, 3));
        assert_eq!(out.get(3, 2), img.get(9, 5));
        // 0 keeps a side; nothing left, or too large, is refused.
        let out = size(json!({"width": 0, "height": 0})).unwrap();
        assert_eq!(out, img);
        assert!(
            size(json!({"width": -10, "relative": true}))
                .unwrap_err()
                .contains("no canvas")
        );
        assert!(size(json!({"width": 30000, "height": 30000})).is_err());
    }

    #[test]
    fn resize_keeps_proportions() {
        let img = gradient(40, 20);
        let p = json!({"width": 20});
        let out = run(
            find("resize").unwrap(),
            p.as_object().unwrap(),
            &img,
            None,
            &Images::new(),
        )
        .unwrap();
        assert_eq!((out.w, out.h), (20, 10));
    }

    /// UX-254: contrast pivots on mid-gray in both operations that have it:
    /// less contrast pulls dark and light toward 128 (it used to go black),
    /// more pushes them apart, and mid-gray stays.
    #[test]
    fn contrast_pivots_on_mid_gray() {
        let mut img = Image::new(3, 1, [0, 0, 0]);
        img.px = vec![[40, 40, 40], [128, 128, 128], [220, 220, 220]];
        let go = |op: &str, p: serde_json::Value| {
            run(
                find(op).unwrap(),
                p.as_object().unwrap(),
                &img,
                None,
                &Images::new(),
            )
            .unwrap()
            .px
            .iter()
            .map(|q| q[0])
            .collect::<Vec<_>>()
        };
        assert_eq!(
            go("brightness_contrast", json!({"contrast": -50})),
            [128, 128, 128]
        );
        let v = go("brightness_contrast", json!({"contrast": -25}));
        assert!(v[0] > 40 && v[1] == 128 && v[2] < 220, "{v:?}");
        let v = go("brightness_contrast", json!({"contrast": 25}));
        assert!(v[0] < 40 && v[1] == 128 && v[2] > 220, "{v:?}");
        assert_eq!(
            go("hue_saturation", json!({"contrast": 0})),
            [128, 128, 128]
        );
        let v = go("hue_saturation", json!({"contrast": 75}));
        assert!(v[0] < 40 && v[1] == 128 && v[2] > 220, "{v:?}");
    }

    /// The live preview path (run_mixed) handles every operation: Remove
    /// object used to reach the pixel operations and panic.
    #[test]
    fn every_operation_runs_through_the_preview_path() {
        let img = Image::new(16, 12, [120, 130, 140]);
        let none = Images::new();
        for op in all() {
            let p = Map::new();
            let r =
                std::panic::catch_unwind(|| run_mixed(op, &p, &img, None, &none, Mix::default()));
            assert!(r.is_ok(), "{} panicked", op.name);
        }
    }

    /// UX-52: Texture's sliders mean what they show: 0% strength is no
    /// texture, 100% (the start) a clear one, 50% a weaker one; no
    /// slider in the catalog has a secret "0 = default".
    #[test]
    fn texture_strength_is_honest() {
        let mut img = Image::new(64, 48, [0, 0, 0]);
        for (i, p) in img.px.iter_mut().enumerate() {
            let v = (60 + i % 64 * 2) as u8;
            *p = [v, v, v];
        }
        let none = Images::new();
        let texture = find("texture").unwrap();
        let diff = |kind: &str, strength: i64| {
            let p = json!({"kind": kind, "strength": strength});
            let out = run(texture, p.as_object().unwrap(), &img, None, &none).unwrap();
            out.px
                .iter()
                .zip(&img.px)
                .map(|(a, b)| (a[0] as i64 - b[0] as i64).abs())
                .sum::<i64>()
        };
        for kind in ["canvas", "cracks", "mosaic", "padding", "noise", "slate"] {
            assert_eq!(diff(kind, 0), 0, "{kind}");
            let (less, some) = (diff(kind, 50), diff(kind, 100));
            assert!(less > 0 && some > less, "{kind}: {less} {some}");
        }
        for op in all() {
            for par in op.params {
                assert!(
                    !par.help.contains("= default") && !par.help.contains("own default"),
                    "{}.{}: {}",
                    op.name,
                    par.name,
                    par.help
                );
            }
        }
    }
}

//! The command set and the menus. Discriminants are stable command IDs
//! (the classic commands below 300; 300+ are newer).

use crate::i18n::n_;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum Cmd {
    // File
    New = 120,
    Open = 101,
    Reload = 139,
    Save = 118,
    SaveAs = 114,
    /// A copy for the web, email or print (the Export window).
    Export = 3140,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Exit = 116,
    // Edit
    Undo = 121,
    Redo = 300,
    Erase = 162,
    /// Copy, then Clear (UX-122).
    Cut = 3141,
    /// Makes the selected area transparent, or white on the bottom layer (UX-122).
    Clear = 3142,
    Copy = 106,
    Paste = 119,
    PasteFrom = 117,
    /// Paste with transparency choices (UX-3).
    PasteOptions = 3119,
    // Select
    SelectAll = 301,
    SelectNone = 302,
    InvertSelection = 303,
    MagicWandOptions = 231,
    // Image (Transformation)
    Size = 102,
    Clip = 108,
    Move = 167,
    FlipH = 136,
    FlipV = 140,
    Rubber = 228,
    Deformations = 141,
    Rotate = 137,
    // Adjust (Tune)
    RgbTv = 104,
    RgbLinear = 105,
    Gamma = 143,
    Expand = 154,
    Equalization = 144,
    // Fill area
    FillPlain = 153,
    FillFluctuated = 282,
    GradientV = 221,
    GradientH = 222,
    GradientRadial = 223,
    PatternTiled = 224,
    PatternScaled = 233,
    PatternFitted = 234,
    // Filters (Processing)
    Smoothing = 107,
    Sharpening = 122,
    HeavySharpening = 123,
    SpotRemoving = 124,
    Minimum = 125,
    Maximum = 126,
    CleaningBackground = 129,
    ContourOutlining = 130,
    Emboss = 131,
    Mosaic = 132,
    FacetedGlass = 133,
    Scatter = 134,
    // View
    Zoom(i8) = 200,
    ZoomIn = 304,
    ZoomOut = 305,
    ZoomFit = 306,
    AnimateSelection = 168,
    Toolbox = 219,
    CreateBackup = 138,
    // Help
    About = 113,
    Shortcuts = 3120,
    /// File › Close: the active picture (asks first when it has changes).
    Close = 3121,
    Feedback = 3122,
    /// Help › Welcome and setup: the first-run tour (UX-44).
    Welcome = 3123,
    /// UX-197: File › New from clipboard: the clipboard's picture as a new
    /// image, whatever is open.
    NewFromClipboard = 3143,
    /// D-13: Help › Release notes (CHANGELOG.md, built in).
    ReleaseNotes = 3144,
    /// UX-327: Help › What the desktop app adds (the browser only).
    DesktopApp = 3170,
    /// AS-89: Edit › Generative fill: the picture model in the selection.
    GenerativeFill = 3145,
    /// AS-90: Image › Generative expand: a border the picture model fills.
    GenerativeExpand = 3146,
    /// AS-91: File › New from a description: a picture from words.
    NewFromDescription = 3147,
    /// UX-299: File › New collage: open pictures in a template.
    NewCollage = 3148,
}

impl Cmd {
    /// Needs an open image and a free worker.
    pub fn needs_image(self) -> bool {
        self.is_image_op()
            || matches!(
                self,
                Cmd::Copy
                    | Cmd::Cut
                    | Cmd::Clear
                    | Cmd::Paste
                    | Cmd::PasteOptions
                    | Cmd::PasteFrom
                    | Cmd::Size
                    | Cmd::Close
                    | Cmd::GenerativeFill
                    | Cmd::GenerativeExpand
                    | Cmd::NewCollage
            )
    }

    /// Does this command change the image (in the selection)?
    pub fn is_image_op(self) -> bool {
        use Cmd::*;
        matches!(
            self,
            Clip | Move
                | Size
                | Rubber
                | Deformations
                | Rotate
                | FlipH
                | FlipV
                | RgbTv
                | RgbLinear
                | Gamma
                | Expand
                | Equalization
                | FillPlain
                | FillFluctuated
                | GradientV
                | GradientH
                | GradientRadial
                | PatternTiled
                | PatternScaled
                | PatternFitted
                | Smoothing
                | Sharpening
                | HeavySharpening
                | SpotRemoving
                | Minimum
                | Maximum
                | CleaningBackground
                | ContourOutlining
                | Emboss
                | Mosaic
                | FacetedGlass
                | Scatter
                | Erase
        )
    }

    /// Can the brush paint with it?
    pub fn paintable(self) -> bool {
        self.is_image_op() && !matches!(self, Cmd::Size | Cmd::Clip | Cmd::Rotate)
    }

    /// The title as shown, in the person's language.
    pub fn ui_title(self) -> &'static str {
        crate::i18n::tr(self.title())
    }

    pub fn title(self) -> &'static str {
        use Cmd::*;
        match self {
            Size => n_("Size"),
            Clip => n_("Crop to selection"),
            Move => n_("Duplicate area"),
            FlipH => n_("Flip horizontal"),
            FlipV => n_("Flip vertical"),
            Rubber => n_("Rubber"),
            Deformations => n_("Reflections"),
            Rotate => n_("Rotate"),
            RgbTv => n_("Brightness / contrast (basic)"),
            RgbLinear => n_("Linear gray/color map"),
            Gamma => n_("Gamma correction"),
            Expand => n_("Auto levels"),
            Equalization => n_("Equalization"),
            FillPlain => n_("Color"),
            FillFluctuated => n_("Fluctuated color"),
            GradientV => n_("Vertical gradient"),
            GradientH => n_("Horizontal gradient"),
            GradientRadial => n_("Radial gradient"),
            PatternTiled => n_("Tiled pattern"),
            PatternScaled => n_("Scaled pattern"),
            PatternFitted => n_("Fitted pattern"),
            Smoothing => n_("Smoothing"),
            Sharpening => n_("Sharpening"),
            HeavySharpening => n_("Heavy sharpening"),
            SpotRemoving => n_("Spot removing"),
            Minimum => n_("Minimum"),
            Maximum => n_("Maximum"),
            CleaningBackground => n_("Cleaning background"),
            ContourOutlining => n_("Contour outlining"),
            Emboss => n_("Emboss"),
            // Photoshop's Filter › Pixelate › Mosaic; not Mosaic tiles.
            Mosaic => n_("Pixelate"),
            FacetedGlass => n_("Faceted glass"),
            Scatter => n_("Scatter"),
            Erase => n_("Revert area"),
            Cut => n_("Cut"),
            Clear => n_("Clear"),
            Copy => n_("Copy"),
            Paste => n_("Paste"),
            PasteFrom => n_("Paste from file"),
            PasteOptions => n_("Paste with options"),
            New => n_("New image"),
            NewFromClipboard => n_("New from clipboard"),
            MagicWandOptions => n_("Magic wand options"),
            GenerativeFill => n_("Generative fill"),
            GenerativeExpand => n_("Generative expand"),
            NewFromDescription => n_("New from a description"),
            NewCollage => n_("New collage"),
            _ => "",
        }
    }
}

pub enum MenuItem {
    /// Label, command, keyboard shortcut text.
    Cmd(&'static str, Cmd, Option<&'static str>),
    Sub(&'static str, Vec<MenuItem>),
    /// A catalog operation, by name: drawn as the operation's own entry
    /// (its title, its variants), and found in the command search under the
    /// menu it is in. Operations that follow one another are drawn together,
    /// so ones that share a submenu (Running paint) stay together.
    Op(&'static str),
    Sep,
}

use MenuItem::{Op, Sep, Sub};

fn c(label: &'static str, cmd: Cmd) -> MenuItem {
    MenuItem::Cmd(label, cmd, None)
}

fn k(label: &'static str, cmd: Cmd, key: &'static str) -> MenuItem {
    MenuItem::Cmd(label, cmd, Some(key))
}

/// The image menus, split the usual way, keeping the classic command
/// names.
pub fn image_menus() -> Vec<(&'static str, Vec<MenuItem>)> {
    use Cmd::*;
    vec![
        (
            n_("Edit"),
            vec![
                k(n_("Undo"), Undo, "Ctrl+Z"),
                k(n_("Redo"), Redo, "Ctrl+Y"),
                Sep,
                k(n_("Cut"), Cut, "Ctrl+X"),
                k(n_("Copy"), Copy, "Ctrl+C"),
                k(n_("Paste"), Paste, "Ctrl+V"),
                Sub(
                    n_("Paste special"),
                    vec![
                        c(n_("Paste with options…"), PasteOptions),
                        c(n_("Paste from…"), PasteFrom),
                    ],
                ),
                Sep,
                k(n_("Clear"), Clear, "Delete"),
                c(n_("Revert area"), Erase),
                // UX-315: the fills are in Edit, as Photoshop has them.
                Sep,
                Sub(
                    n_("Fill"),
                    vec![
                        c(n_("Color"), FillPlain),
                        c(n_("Fluctuated color…"), FillFluctuated),
                        Sub(
                            n_("Gradient"),
                            vec![
                                c(n_("Vertical…"), GradientV),
                                c(n_("Horizontal…"), GradientH),
                                c(n_("Radial…"), GradientRadial),
                            ],
                        ),
                        Sub(
                            n_("Pattern"),
                            vec![
                                c(n_("Tiled…"), PatternTiled),
                                c(n_("Scaled…"), PatternScaled),
                                c(n_("Fitted…"), PatternFitted),
                            ],
                        ),
                        Op("fill_texture"),
                        // #617.
                        Op("redact"),
                        // UX-320.
                        Sub(
                            n_("Nature"),
                            vec![
                                Op("mountains"),
                                Op("water"),
                                Op("grass"),
                                Op("forest"),
                                Op("dunes"),
                                Sep,
                                Op("landscape"),
                            ],
                        ),
                        Op("rainbow"),
                        Sep,
                        Op("stroke"),
                        Op("picture_hose"),
                        Sep,
                        // UX-250.
                        c(n_("Generative fill…"), GenerativeFill),
                    ],
                ),
            ],
        ),
        (
            n_("Select"),
            vec![
                k(n_("All"), SelectAll, "Ctrl+A"),
                k(n_("None"), SelectNone, "Ctrl+D"),
                k(n_("Invert"), InvertSelection, "Ctrl+Shift+I"),
            ],
        ),
        (
            n_("Image"),
            vec![
                c(n_("Size…"), Size),
                Op("canvas_size"),
                c(n_("Crop to selection"), Clip),
                Op("scan_document"),
                Sep,
                Sub(
                    n_("Transform"),
                    vec![
                        c(n_("Rotate…"), Rotate),
                        c(n_("Flip horizontal"), FlipH),
                        c(n_("Flip vertical"), FlipV),
                        Op("straighten"),
                        Sep,
                        Op("keystone"),
                        Op("perspective"),
                        Op("lens_distortion"),
                    ],
                ),
                // Content-aware scale, the AI enlarger and Generative expand:
                // the three ways to change a picture's size by what is in it.
                Sub(
                    n_("Smart resize"),
                    vec![
                        Op("content_aware_scale"),
                        Op("upscale"),
                        // UX-250.
                        c(n_("Generative expand…"), GenerativeExpand),
                    ],
                ),
                Sep,
                Op("border"),
                Op("frame"),
                Sep,
                c(n_("Duplicate area"), Move),
            ],
        ),
        (
            n_("Adjust"),
            vec![
                c(n_("Brightness / contrast (basic)…"), RgbTv),
                Sep,
                c(n_("Auto levels"), Expand),
                c(n_("Equalization"), Equalization),
            ],
        ),
        (
            n_("Filters"),
            vec![
                // UX-315: grouped by what they do to the picture.
                Sub(
                    n_("Blur"),
                    vec![
                        Op("blur"),
                        Op("motion_blur"),
                        Op("lens_blur"),
                        Op("tilt_shift"),
                        Op("radial_blur"),
                        Op("depth_blur"),
                        Op("path_blur"),
                        Op("soft_focus"),
                    ],
                ),
                Op("unsharp_mask"),
                Op("deblur"),
                Op("high_pass"),
                Op("chromatic_aberration"),
                Sub(
                    n_("Light & atmosphere"),
                    vec![
                        Op("lens_flare"),
                        Op("sun_rays"),
                        Op("light_leaks"),
                        Op("fog"),
                        Op("replace_sky"),
                        Op("relight"),
                    ],
                ),
                Sub(
                    n_("Noise & artifacts"),
                    vec![
                        Op("reduce_noise"),
                        Op("reduce_color_noise"),
                        Op("denoise"),
                        Op("jpeg_artifacts"),
                        Op("jpeg_ai"),
                    ],
                ),
                Sub(
                    n_("Outlines & edges"),
                    vec![
                        c(n_("Contour outlining"), ContourOutlining),
                        c(n_("Emboss"), Emboss),
                        c(n_("Cleaning background…"), CleaningBackground),
                        Sep,
                        c(n_("Minimum…"), Minimum),
                        c(n_("Maximum…"), Maximum),
                    ],
                ),
                Sep,
                Sub(
                    n_("Retouch"),
                    vec![
                        Op("heal"),
                        Op("remove_object"),
                        Op("remove_text"),
                        Op("red_eye"),
                    ],
                ),
                Sub(
                    n_("Face & skin"),
                    vec![
                        Op("beauty"),
                        Op("reshape_face"),
                        Sep,
                        Op("skin_makeup"),
                        Op("whiten_teeth"),
                        Op("brighten_eyes"),
                    ],
                ),
                Sub(
                    n_("Restore"),
                    vec![
                        Op("colorize_ai"),
                        Sep,
                        Op("dust_and_scratches"),
                        Op("dust_cleaner"),
                        Op("scratch_removal"),
                        Op("reel_scratches"),
                        Op("demoire"),
                    ],
                ),
                Sep,
                Op("custom_filter"),
            ],
        ),
    ]
}

/// The Effects menu's submenus, by what the effect looks like (UX-315).
pub fn effects_menus() -> Vec<(&'static str, Vec<MenuItem>)> {
    use Cmd::*;
    vec![
        (
            n_("Paper art"),
            vec![
                Op("watercolor"),
                Op("loose_watercolor"),
                Op("pastel"),
                Op("crayons"),
                Op("hand_drawing"),
                Op("line_drawing"),
                Op("outline_ai"),
                Op("cartoon_portrait"),
                Op("note_paper"),
                Op("page_curl"),
                Sep,
                Op("gravity"),
                Op("wind"),
                Op("wash_out"),
            ],
        ),
        (
            n_("Paint & ink"),
            vec![
                Op("oil_paint"),
                Op("gouache"),
                Op("soft_paint"),
                Op("stroke_paint"),
                Op("styles_ai"),
                Op("painting"),
                Op("graphic_pen"),
                Op("strokes"),
                Op("engrave"),
                Op("hot_wax"),
            ],
        ),
        (
            n_("Flat & graphic"),
            vec![
                Op("flat_color"),
                Op("patches"),
                Op("pixel_storm"),
                Op("cutout"),
                c(n_("Pixelate…"), Mosaic),
                Sep,
                Op("relief"),
                Op("color_relief"),
            ],
        ),
        (
            n_("Mosaic & tiles"),
            vec![
                Op("mosaic_3d"),
                Op("crystallize"),
                Op("triangulate"),
                Op("vectorize"),
                c(n_("Scatter…"), Scatter),
                Op("buttonize"),
            ],
        ),
        (
            n_("Warp & liquify"),
            vec![
                Op("warp"),
                Op("liquify"),
                c(n_("Rubber"), Rubber),
                Op("distort"),
                Sep,
                Op("custom_deform"),
                Op("random_deform"),
                Op("rotate_selection"),
            ],
        ),
        (
            n_("Water & glass"),
            vec![
                c(n_("Reflections…"), Deformations),
                Op("pond_ripples"),
                c(n_("Faceted glass…"), FacetedGlass),
                Op("vitrage"),
                Op("frost"),
                Op("rippled_glass"),
                Op("rain"),
                Op("glass"),
            ],
        ),
        (
            n_("Texture"),
            vec![Op("texture"), Op("mosaic_tiles"), Op("craquelure")],
        ),
        (
            n_("Retro & glitch"),
            vec![
                Op("glitch"),
                Op("pixel_sort"),
                Op("vhs"),
                Op("dither"),
                Op("halftone"),
                Op("solarize"),
                Op("kaleidoscope"),
            ],
        ),
        (
            n_("Explosions and collapses"),
            vec![
                Op("burst"),
                Op("blot"),
                Op("earthquake"),
                Op("quicksands"),
                Op("splash"),
                Op("black_hole"),
                Op("wind_out"),
            ],
        ),
    ]
}

/// The catalog operation a hand-made command is the same effect as.
pub fn op_of(cmd: Cmd) -> Option<&'static str> {
    use Cmd::*;
    Some(match cmd {
        Mosaic => "mosaic",
        FacetedGlass => "faceted_glass",
        Scatter => "scatter",
        Deformations => "deform",
        Rubber => "rubber",
        Minimum => "minimum",
        Maximum => "maximum",
        ContourOutlining => "outline",
        CleaningBackground => "clean_background",
        Emboss => "emboss",
        _ => return None,
    })
}

/// The catalog operations in menu items, nested ones too, in order.
pub fn ops_in_items(items: &[MenuItem]) -> Vec<&'static str> {
    let mut out = Vec::new();
    for m in items {
        match m {
            MenuItem::Op(n) => out.push(*n),
            MenuItem::Cmd(_, c, _) => out.extend(op_of(*c)),
            MenuItem::Sub(_, inner) => out.extend(ops_in_items(inner)),
            MenuItem::Sep => {}
        }
    }
    out
}

/// UX-315: the English menu path (without the operation's own title) that
/// each catalog operation is placed in, by name: "Effects › Paper art".
pub fn placed_ops() -> &'static std::collections::HashMap<&'static str, String> {
    use std::sync::OnceLock;
    static MAP: OnceLock<std::collections::HashMap<&'static str, String>> = OnceLock::new();
    MAP.get_or_init(|| {
        fn walk(
            prefix: &str,
            items: &[MenuItem],
            out: &mut std::collections::HashMap<&'static str, String>,
        ) {
            for m in items {
                match m {
                    MenuItem::Op(name) => {
                        out.insert(name, prefix.to_string());
                    }
                    MenuItem::Sub(l, sub) => walk(&format!("{prefix} › {l}"), sub, out),
                    MenuItem::Cmd(..) | MenuItem::Sep => {}
                }
            }
        }
        let mut out = Default::default();
        for (title, items) in image_menus() {
            walk(title, &items, &mut out);
        }
        for (title, items) in effects_menus() {
            walk(&format!("Effects › {title}"), &items, &mut out);
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A menu's own items never end with a line: what follows (Select's
    /// Modify, for one) brings its own, and two lines in a row show as a
    /// double rule.
    #[test]
    fn no_menu_ends_with_a_line() {
        for (title, items) in image_menus() {
            assert!(!matches!(items.last(), Some(MenuItem::Sep)), "{title}");
        }
    }

    fn commands_of(items: &[MenuItem], out: &mut Vec<(&'static str, Cmd)>) {
        for i in items {
            match i {
                MenuItem::Cmd(label, cmd, _) => out.push((label, *cmd)),
                MenuItem::Sub(_, inner) => commands_of(inner, out),
                MenuItem::Op(_) | MenuItem::Sep => {}
            }
        }
    }

    /// UX-281: a menu item that opens a panel for settings ends with "…",
    /// and one that acts at once does not.
    #[test]
    fn a_menu_item_ends_with_an_ellipsis_exactly_when_it_asks_for_settings() {
        let mut all = Vec::new();
        for (_, items) in image_menus().iter().chain(effects_menus().iter()) {
            commands_of(items, &mut all);
        }
        assert!(all.len() > 20, "{}", all.len());
        // These open a window of their own, not the settings panel (or, for
        // Paste, use the panel only when a picture is on the clipboard).
        const OWN_WINDOW: [&str; 4] = [
            "Paste",
            "Paste with options…",
            "Generative fill…",
            "Generative expand…",
        ];
        let wrong: Vec<_> = all
            .iter()
            .filter(|(label, cmd)| {
                !OWN_WINDOW.contains(label)
                    && label.ends_with('…') != crate::ui::apply::needs_dialog(*cmd)
            })
            .map(|(label, _)| *label)
            .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Every operation the menus offer.
    fn placed(items: &[MenuItem], out: &mut Vec<&'static str>) {
        for i in items {
            match i {
                MenuItem::Op(n) => out.push(n),
                MenuItem::Sub(_, inner) => placed(inner, out),
                MenuItem::Cmd(..) | MenuItem::Sep => {}
            }
        }
    }

    /// UX-315: every operation people are offered is in a menu: placed
    /// here, a hand-made command, drawn inside another's submenu, or one of
    /// the few found by name only. (A new operation fails here until it has
    /// a place.)
    #[test]
    fn every_offered_operation_is_in_a_menu() {
        use crate::ui::catalog_ui;
        let mut here = Vec::new();
        for (_, items) in image_menus().iter().chain(effects_menus().iter()) {
            placed(items, &mut here);
        }
        // Adjust, Layer's and View's lists are made from the catalog's groups;
        // the others are by hand.
        const BY_GROUP: [&str; 2] = ["adjust", "combine"];
        // Found by name only (UX-31, UX-242), or reached by a tool (UX-180,
        // S-4).
        const BY_NAME: [&str; 2] = ["smartsharp", "pure_deform"];
        let mut missing = Vec::new();
        for op in crate::engine::catalog::all() {
            let name = op.name;
            let in_menu = here.contains(&name)
                || BY_GROUP.contains(&op.group)
                || BY_NAME.contains(&name)
                || !catalog_ui::is_new(op)
                // Rubber has a hand-made command (Warp & liquify).
                || name == "rubber"
                || catalog_ui::parent_of(name).is_some()
                || catalog_ui::SUBMENUS.iter().any(|(_, m)| m.contains(&name));
            if !in_menu && catalog_ui::offered(op) {
                missing.push(name);
            }
        }
        assert!(missing.is_empty(), "not in any menu: {missing:?}");
        // And nowhere twice.
        let mut seen = std::collections::BTreeSet::new();
        for n in &here {
            assert!(seen.insert(*n), "{n} is in two places");
        }
    }

    /// UX-315: a submenu holds at most 12 entries (more is a list to hunt
    /// through), and a top-level menu 14, counted as shown: effects drawn
    /// together in one submenu (UX-243, Running paint) are one entry.
    #[test]
    fn no_menu_is_long() {
        fn count(items: &[MenuItem]) -> usize {
            let grouped = |i: &MenuItem| match i {
                MenuItem::Op(n) => crate::ui::catalog_ui::SUBMENUS
                    .iter()
                    .find(|(_, m)| m.contains(n))
                    .map(|(_, m)| m[0] != *n)
                    .unwrap_or(false),
                _ => false,
            };
            items
                .iter()
                .filter(|i| !matches!(i, MenuItem::Sep) && !grouped(i))
                .count()
        }
        fn check(path: &str, items: &[MenuItem], max: usize) {
            assert!(count(items) <= max, "{path} has {} entries", count(items));
            for i in items {
                if let MenuItem::Sub(l, inner) = i {
                    check(&format!("{path} › {l}"), inner, 12);
                }
            }
        }
        for (title, items) in image_menus() {
            check(title, &items, 14);
        }
        for (title, items) in effects_menus() {
            check(&format!("Effects › {title}"), &items, 12);
        }
        assert!(effects_menus().len() <= 9);
    }
}

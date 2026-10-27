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
    HandDrawing = 128,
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
                | HandDrawing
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
            HandDrawing => n_("Hand drawing"),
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
    Sep,
}

use MenuItem::{Sep, Sub};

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
                c(n_("Paste with options…"), PasteOptions),
                c(n_("Paste from…"), PasteFrom),
                Sep,
                k(n_("Clear"), Clear, "Delete"),
                c(n_("Revert area"), Erase),
                // UX-250.
                Sep,
                c(n_("Generative fill…"), GenerativeFill),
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
                c(n_("Crop to selection"), Clip),
                Sep,
                c(n_("Rotate…"), Rotate),
                c(n_("Flip horizontal"), FlipH),
                c(n_("Flip vertical"), FlipV),
                c(n_("Duplicate area"), Move),
                // UX-250: above Add border and Canvas size.
                Sep,
                c(n_("Generative expand…"), GenerativeExpand),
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
            ],
        ),
        (
            n_("Filters"),
            vec![
                c(n_("Minimum…"), Minimum),
                c(n_("Maximum…"), Maximum),
                Sep,
                c(n_("Cleaning background…"), CleaningBackground),
                c(n_("Contour outlining"), ContourOutlining),
                c(n_("Emboss"), Emboss),
            ],
        ),
    ]
}

/// UX-230: the classic commands in Effects' submenus (above the
/// submenu's other effects). The classic effects (Hand drawing,
/// Mosaic, Faceted glass, Scatter) sit with the other effects, as the
/// audit groups them; Deformations and Rubber are distortions (UX-220).
pub fn effects_menus() -> Vec<(&'static str, Vec<MenuItem>)> {
    use Cmd::*;
    vec![
        (
            n_("Stylize"),
            vec![
                c(n_("Hand drawing…"), HandDrawing),
                c(n_("Pixelate…"), Mosaic),
                c(n_("Faceted glass…"), FacetedGlass),
                c(n_("Scatter…"), Scatter),
            ],
        ),
        (
            n_("Distort"),
            vec![c(n_("Reflections…"), Deformations), c(n_("Rubber"), Rubber)],
        ),
    ]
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
                MenuItem::Sep => {}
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
}

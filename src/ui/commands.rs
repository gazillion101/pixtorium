//! The command set and the menus. Discriminants are stable command IDs
//! (the classic commands below 300; 300+ are newer).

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

    pub fn title(self) -> &'static str {
        use Cmd::*;
        match self {
            Size => "Size",
            Clip => "Crop to selection",
            Move => "Duplicate area",
            FlipH => "Flip horizontal",
            FlipV => "Flip vertical",
            Rubber => "Rubber",
            Deformations => "Reflections",
            Rotate => "Rotate",
            RgbTv => "Brightness / contrast (basic)",
            RgbLinear => "Linear gray/color map",
            Gamma => "Gamma correction",
            Expand => "Auto levels",
            Equalization => "Equalization",
            FillPlain => "Color",
            FillFluctuated => "Fluctuated color",
            GradientV => "Vertical gradient",
            GradientH => "Horizontal gradient",
            GradientRadial => "Radial gradient",
            PatternTiled => "Tiled pattern",
            PatternScaled => "Scaled pattern",
            PatternFitted => "Fitted pattern",
            Smoothing => "Smoothing",
            Sharpening => "Sharpening",
            HeavySharpening => "Heavy sharpening",
            SpotRemoving => "Spot removing",
            Minimum => "Minimum",
            Maximum => "Maximum",
            HandDrawing => "Hand drawing",
            CleaningBackground => "Cleaning background",
            ContourOutlining => "Contour outlining",
            Emboss => "Emboss",
            // Photoshop's Filter › Pixelate › Mosaic; not Mosaic tiles.
            Mosaic => "Pixelate",
            FacetedGlass => "Faceted glass",
            Scatter => "Scatter",
            Erase => "Revert area",
            Cut => "Cut",
            Clear => "Clear",
            Copy => "Copy",
            Paste => "Paste",
            PasteFrom => "Paste from file",
            PasteOptions => "Paste with options",
            New => "New image",
            NewFromClipboard => "New from clipboard",
            MagicWandOptions => "Magic wand options",
            GenerativeFill => "Generative fill",
            GenerativeExpand => "Generative expand",
            NewFromDescription => "New from a description",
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
            "Edit",
            vec![
                k("Undo", Undo, "Ctrl+Z"),
                k("Redo", Redo, "Ctrl+Y"),
                Sep,
                k("Cut", Cut, "Ctrl+X"),
                k("Copy", Copy, "Ctrl+C"),
                k("Paste", Paste, "Ctrl+V"),
                c("Paste with options…", PasteOptions),
                c("Paste from…", PasteFrom),
                Sep,
                k("Clear", Clear, "Delete"),
                c("Revert area", Erase),
                // UX-250.
                Sep,
                c("Generative fill…", GenerativeFill),
            ],
        ),
        (
            "Select",
            vec![
                k("All", SelectAll, "Ctrl+A"),
                k("None", SelectNone, "Ctrl+D"),
                k("Invert", InvertSelection, "Ctrl+Shift+I"),
            ],
        ),
        (
            "Image",
            vec![
                c("Size…", Size),
                c("Crop to selection", Clip),
                Sep,
                c("Rotate…", Rotate),
                c("Flip horizontal", FlipH),
                c("Flip vertical", FlipV),
                c("Duplicate area", Move),
                // UX-250: above Add border and Canvas size.
                Sep,
                c("Generative expand…", GenerativeExpand),
            ],
        ),
        (
            "Adjust",
            vec![
                c("Brightness / contrast (basic)…", RgbTv),
                Sep,
                c("Auto levels", Expand),
                c("Equalization", Equalization),
            ],
        ),
        (
            "Fill",
            vec![
                c("Color", FillPlain),
                c("Fluctuated color…", FillFluctuated),
                Sub(
                    "Gradient",
                    vec![
                        c("Vertical…", GradientV),
                        c("Horizontal…", GradientH),
                        c("Radial…", GradientRadial),
                    ],
                ),
                Sub(
                    "Pattern",
                    vec![
                        c("Tiled…", PatternTiled),
                        c("Scaled…", PatternScaled),
                        c("Fitted…", PatternFitted),
                    ],
                ),
            ],
        ),
        (
            "Filters",
            vec![
                c("Minimum…", Minimum),
                c("Maximum…", Maximum),
                Sep,
                c("Cleaning background…", CleaningBackground),
                c("Contour outlining", ContourOutlining),
                c("Emboss", Emboss),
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
            "Stylize",
            vec![
                c("Hand drawing…", HandDrawing),
                c("Pixelate…", Mosaic),
                c("Faceted glass…", FacetedGlass),
                c("Scatter…", Scatter),
            ],
        ),
        (
            "Distort",
            vec![c("Reflections…", Deformations), c("Rubber", Rubber)],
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
}

//! The window's modern shell: a tool bar on the left, the docked operation
//! panel on the right with Gallery and History tabs, a command palette, and
//! a second view of the image.

use std::sync::mpsc::Receiver;

use eframe::egui::{self, Color32, RichText, TextureHandle, TextureOptions, vec2};
use egui_phosphor::regular as icon;
use serde_json::{Map, Value};

use super::commands::{self, Cmd, MenuItem};
use super::tools::{self, Tool};
use super::{App, Dialog, Preview, apply, catalog_ui, platform, widgets};
use crate::core::Image;
use crate::engine::blend::{BlendMode, Mix};
use crate::engine::catalog::{self, Operation, Reach};
use crate::engine::layers::LayerCmd;
use crate::i18n::{n_, nc_, p_, tr, tr_args};

/// The docked panel's widest width and the room its frame takes at each side.
pub(super) const DOCK_MAX_WIDTH: f32 = 520.0;
const DOCK_MARGIN: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockTab {
    #[default]
    Operation,
    Gallery,
    Layers,
    History,
    /// The prompt bar's transcript (desktop only for now).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Assistant,
}

/// State of the docked panel.
pub struct Panel {
    pub tab: DockTab,
    pub visible: bool,
    /// Keep the operation open after Apply (the pin).
    pub pinned: bool,
    pub mix: Mix,
    /// "Hold to compare" is pressed: show the image without the preview.
    pub comparing: bool,
    /// Before/after split view, and where its divider is (0..1 across the
    /// picture) (UX-61).
    pub split: bool,
    pub split_at: f32,
}

impl Default for Panel {
    fn default() -> Self {
        Panel {
            tab: DockTab::Operation,
            visible: true,
            // Closes after Apply, like most editors; the pin keeps it open
            // (docs/requirements/usability.md, UX-9).
            pinned: false,
            mix: Mix::default(),
            comparing: false,
            split: false,
            split_at: 0.5,
        }
    }
}

/// What happens to the operation panel (spec/Panel.agda). The app asks
/// `panel_step` about Apply and the pin; the other events are the spec's
/// vocabulary, exercised by the conformance tests.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(any(not(test), target_arch = "wasm32"), allow(dead_code))]
pub enum PanelEvent {
    /// An operation was chosen (menu, palette, gallery).
    Open(String),
    /// Apply succeeded.
    Apply,
    /// Apply failed: the operation could not run (UX-175).
    ApplyFailed,
    Cancel,
    Escape,
    /// Another image became the active one.
    SwitchImage,
    TogglePin,
}

#[cfg_attr(any(not(test), target_arch = "wasm32"), allow(dead_code))]
impl PanelEvent {
    /// Wire tags, as in the spec's vocabulary.
    pub const TAGS: [&'static str; 7] = [
        "open:",
        "apply",
        "cancel",
        "escape",
        "switch",
        "pin",
        "apply-failed",
    ];
}

/// The panel's state as the spec sees it: the open operation and the pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelState {
    pub current: Option<String>,
    pub pinned: bool,
}

/// One step of the panel (spec/Panel.agda): a pinned operation stays open
/// after Apply, an unpinned one closes; Cancel and Esc close; switching
/// images keeps the operation open on the new image.
pub fn panel_step(s: PanelState, e: &PanelEvent) -> PanelState {
    match e {
        PanelEvent::Open(op) => PanelState {
            current: Some(op.clone()),
            ..s
        },
        PanelEvent::Apply if s.pinned => s,
        PanelEvent::Apply => PanelState { current: None, ..s },
        // UX-175: a failed Apply closes nothing; the error shows in the panel.
        PanelEvent::ApplyFailed => s,
        PanelEvent::Cancel | PanelEvent::Escape => PanelState { current: None, ..s },
        PanelEvent::SwitchImage => s,
        PanelEvent::TogglePin => PanelState {
            pinned: !s.pinned,
            ..s
        },
    }
}

/// Effects shown in the Gallery, with thumbnails of the current image.
#[derive(Default)]
pub struct Gallery {
    doc: u64,
    version: u64,
    thumbs: Vec<Option<TextureHandle>>,
    rx: Option<Receiver<(usize, Image)>>,
}

impl Gallery {
    /// Thumbnails ready, and how many there are.
    pub fn progress(&self) -> (usize, usize) {
        (
            self.thumbs.iter().filter(|t| t.is_some()).count(),
            self.thumbs.len(),
        )
    }
}

const GALLERY_GROUPS: &[&str] = &["artistic", "effects", "distort", "accidents", "texture"];
const THUMB: usize = 132;

/// The command palette (Ctrl+K).
#[derive(Default)]
pub struct Palette {
    query: String,
    selected: usize,
    /// Frames the search field has asked for the focus.
    focused: u8,
    /// Lists only what the brush can paint with (B-3).
    pub brush: bool,
}

impl Palette {
    /// The search for the brush's effect (B-3).
    pub fn for_brush() -> Palette {
        Palette {
            brush: true,
            ..Palette::default()
        }
    }
}

/// UX-289: what a menu item that is no command does from the search.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    #[cfg(not(target_arch = "wasm32"))]
    Batch,
    /// UX-389: File › New from a layout….
    NewLayout,
    /// UX-391: File › Resize design for….
    Reflow,
    /// UX-392: File › Passport photo….
    #[cfg(not(target_arch = "wasm32"))]
    Passport,
    /// #618: File › Export for platforms….
    #[cfg(not(target_arch = "wasm32"))]
    Platforms,
    /// #631: File › Check for a store….
    Marketplace,
    /// OM-2.
    #[cfg(not(target_arch = "wasm32"))]
    SelectWords,
    /// OM-3: Select › Person › a part.
    #[cfg(not(target_arch = "wasm32"))]
    SelectPart(crate::ai::parts::Part),
    /// OM-5: Select › All text.
    #[cfg(not(target_arch = "wasm32"))]
    SelectText,
    /// #617: Select › All faces.
    #[cfg(not(target_arch = "wasm32"))]
    SelectFaces,
    SaveSelection,
    /// #637: Edit › Take snapshot….
    TakeSnapshot,
    AddGuide,
    ClearGuides,
    Rulers,
    Clipping,
    Snap,
    OperationPanel,
}

#[derive(Clone)]
enum Entry {
    Cmd(String, Cmd, Option<&'static str>),
    Op(&'static Operation),
    /// UX-211: one effect of an operation with several.
    Variant(&'static Operation, &'static str),
    SecondView,
    Gallery,
    History,
    Layers,
    /// UX-289: a menu action that is no command: its menu path (each part
    /// translated, from the menu) and what it does.
    Action(&'static str, Act),
    /// Picks a tool (UX-58).
    Tool(Tool),
    /// A Layer menu command (UX-262): its label, command, key and
    /// people's words for it.
    Layer(&'static str, LayerCmd, Option<&'static str>, &'static str),
    /// UX-164: interface size: larger (1), smaller (-1), normal (0).
    Interface(i8),
    /// Layer › Remove background (an on-device model; desktop).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    RemoveBackground,
}

impl Entry {
    /// The entry's menu path as shown, in the person's language.
    fn label(&self) -> String {
        self.label_in(true)
    }

    /// The path in English or, with `show`, in the current language.
    fn label_in(&self, show: bool) -> String {
        use crate::i18n::{p_, path, tr_args};
        let path = |x: &str| if show { path(x) } else { x.to_string() };
        let title = |o: &Operation| {
            if show {
                catalog_ui::ui_title(o)
            } else {
                o.title.to_string()
            }
        };
        let choice = |v: &str| {
            if show {
                catalog_ui::ui_choice(v)
            } else {
                catalog_ui::label(v)
            }
        };
        // UX-315: the menu the operation is in.
        let group = |o: &Operation| path(&container(o));
        match self {
            Entry::Cmd(l, ..) => path(l),
            // UX-230: inside its parent's submenu.
            Entry::Op(o) => {
                let base = match catalog_ui::parent_of(o.name) {
                    Some(p) => format!("{} › {} › {}", group(p), title(p), title(o)),
                    None => format!("{} › {}", group(o), title(o)),
                };
                // UX-327: found in the browser too, marked.
                if catalog::teaser(o) {
                    format!("{base} {}", tr("(desktop app)"))
                } else {
                    base
                }
            }
            Entry::Variant(o, v) if catalog_ui::inline_variants(o) => {
                format!("{} › {}", group(o), choice(v))
            }
            Entry::Variant(o, v) => format!("{} › {} › {}", group(o), title(o), choice(v)),
            Entry::SecondView => path(p_("View › Panels › Second view")),
            Entry::Action(english, _) => path(english),
            Entry::Gallery => path(p_("Panel › Looks and effects gallery")),
            Entry::History => path(p_("Panel › History")),
            Entry::Layers => path(p_("Panel › Layers")),
            Entry::Tool(t) if show => tr_args("Tools › {tool} tool", &[("tool", &tr(t.name()))]),
            Entry::Tool(t) => format!("Tools › {} tool", t.name()),
            Entry::Layer(l, ..) => path(l),
            Entry::Interface(1) => path(p_("View › Appearance › Larger interface")),
            Entry::Interface(-1) => path(p_("View › Appearance › Smaller interface")),
            Entry::Interface(_) => path(p_("View › Appearance › Normal interface size")),
            // UX-188: found in the browser too, saying it needs the
            // desktop app.
            Entry::RemoveBackground if catalog::web_view() => {
                path(p_("Layer › Remove background (needs the desktop app)"))
            }
            Entry::RemoveBackground => path(p_("Layer › Remove background")),
        }
    }

    /// The label as searched: "&" reads as "and".
    fn title(&self) -> String {
        self.label().to_lowercase().replace('&', "and")
    }

    /// The English label as searched, so that English words find an entry
    /// in any language.
    fn title_en(&self) -> String {
        self.label_in(false).to_lowercase().replace('&', "and")
    }

    /// People's words for it, in the person's language (translators add
    /// their own); the English ones are searched too.
    fn words_shown(&self) -> String {
        crate::i18n::tr_str_ctx("search words", self.words())
    }

    /// People's words for it (UX-58).
    fn words(&self) -> &'static str {
        match self {
            Entry::Cmd(_, Cmd::DesktopApp, _) => nc_(
                "search words",
                "desktop app native download install faster ai models offline",
            ),
            Entry::Cmd(_, Cmd::Size, _) => nc_(
                "search words",
                "resize scale dimensions shrink smaller bigger",
            ),
            Entry::Cmd(_, Cmd::Rotate, _) => nc_(
                "search words",
                "turn 90 180 sideways left right clockwise counterclockwise",
            ),
            Entry::Cmd(_, Cmd::Export, _) => nc_(
                "search words",
                "save jpg jpeg png webp download share email web print",
            ),
            Entry::Cmd(_, Cmd::SaveAs, _) => {
                nc_("search words", "jpg jpeg png webp tiff format copy")
            }
            Entry::Cmd(_, Cmd::FlipH, _) => nc_("search words", "mirror"),
            // UX-251.
            Entry::Cmd(_, Cmd::GenerativeFill, _) => nc_(
                "search words",
                "generative fill with ai replace inpaint generate content",
            ),
            Entry::Cmd(_, Cmd::GenerativeExpand, _) => nc_(
                "search words",
                "generative expand outpaint uncrop generate ai",
            ),
            Entry::Cmd(_, Cmd::NewFromDescription, _) => nc_(
                "search words",
                "text-to-image txt2img describe description imagine generate a picture ai prompt",
            ),
            // UX-299.
            Entry::Cmd(_, Cmd::NewCollage, _) => nc_(
                "search words",
                "collage grid layout photos pictures together combine montage",
            ),
            // UX-241: Reflections was called Deformations.
            Entry::Cmd(_, Cmd::Deformations, _) => nc_(
                "search words",
                "deformations deform curved mirror funhouse wave whirlpool convex concave",
            ),
            Entry::Cmd(_, Cmd::FlipV, _) => nc_("search words", "upside down"),
            // UX-297: the Looks (one-tap styles) live in the Gallery tab.
            Entry::Gallery => nc_(
                "search words",
                "looks filters filter presets styles photo one tap",
            ),
            // UX-291: Select › None is what people call deselecting.
            Entry::Cmd(_, Cmd::SelectNone, _) => nc_(
                "search words",
                "deselect select nothing clear selection remove selection",
            ),
            Entry::Cmd(_, Cmd::Mosaic, _) => nc_(
                "search words",
                "mosaic pixelate pixelated pixels blocks censor redact hide",
            ),
            // UX-219: each by its painter.
            Entry::Variant(o, v) if o.name == "flat_color" => match *v {
                "matisse" => nc_(
                    "search words",
                    "flat color fauvism fauvist fauve matisse cut-outs cutouts bold",
                ),
                "warhol" => nc_(
                    "search words",
                    "flat color warhol pop art silkscreen screen print marilyn",
                ),
                "mondrian" => nc_(
                    "search words",
                    "flat color mondrian de stijl neoplasticism grid rectangles primaries",
                ),
                "lichtenstein" => nc_(
                    "search words",
                    "flat color lichtenstein pop art comic ben-day benday dots halftone",
                ),
                "hokusai" => nc_(
                    "search words",
                    "flat color hokusai hiroshige ukiyo-e ukiyoe japanese woodblock woodcut print wave",
                ),
                _ => nc_(
                    "search words",
                    "flat color tarkay outlines contours decorative jewel",
                ),
            },
            // UX-218: each style by its painter.
            Entry::Variant(o, v) if o.name == "painting" => match *v {
                "impressionist" => nc_(
                    "search words",
                    "painting painter impressionism monet renoir brush strokes",
                ),
                "pointillist" => nc_("search words", "painting painter pointillism seurat dots"),
                "turner" => nc_(
                    "search words",
                    "painting painter turner watercolor watercolour aquarelle wash washes sargent",
                ),
                "munch" => nc_(
                    "search words",
                    "painting painter munch expressionism expressionist scream waves",
                ),
                "signac" => nc_(
                    "search words",
                    "painting painter signac divisionism neo-impressionism mosaic dabs",
                ),
                "cezanne" => nc_(
                    "search words",
                    "painting painter cezanne cézanne post-impressionism constructive strokes still life",
                ),
                _ => nc_(
                    "search words",
                    "painting painter van gogh starry night swirls impasto brush strokes",
                ),
            },
            Entry::Op(o) | Entry::Variant(o, _) => match o.name {
                "reduce_noise" => nc_("search words", "denoise noise grain"),
                "reduce_color_noise" => nc_("search words", "chroma blotches blotchy"),
                "denoise" => nc_("search words", "noisy grain high iso night ai"),
                "jpeg_ai" => nc_(
                    "search words",
                    "jpeg artifacts blocks blocky compression ringing mosquito deblock ai",
                ),
                "line_drawing" => nc_(
                    "search words",
                    "line drawing pen ink sketch outline contour lineart line art ai",
                ),
                "outline_ai" => nc_(
                    "search words",
                    "outline edges edge detection contour line drawing sketch ink ai",
                ),
                "cartoon_portrait" => nc_(
                    "search words",
                    "cartoon portrait anime comic caricature avatar toon face animation 3d sketch ai",
                ),
                "styles_ai" => nc_(
                    "search words",
                    "styles style painting painter art public-domain kandinsky gauguin toulouse lautrec ink landscape chinese neural transfer ai",
                ),
                "colorize_ai" => nc_(
                    "search words",
                    "colorize old colourise colorise restore color ai",
                ),
                "motion_blur" => nc_("search words", "motion movement panning speed moving"),
                "black_and_white" => nc_(
                    "search words",
                    "grayscale greyscale monochrome mono desaturate",
                ),
                "unsharp_mask" | "smartsharp" => {
                    nc_("search words", "sharpen sharpness sharper blurry blur")
                }
                "whiten_teeth" => nc_(
                    "search words",
                    "teeth tooth smile whiter whitening yellow dental retouch portrait",
                ),
                "brighten_eyes" => nc_(
                    "search words",
                    "eyes eye iris whites sparkle portrait retouch",
                ),
                "skin_makeup" => nc_(
                    "search words",
                    "skin portrait face smooth retouch blemish complexion",
                ),
                "beauty" => nc_(
                    "search words",
                    "beauty beautify portrait skin retouch face smooth blemish selfie",
                ),
                "reshape_face" => nc_(
                    "search words",
                    "reshape slim face jaw chin eyes nose mouth liquify thinner",
                ),
                "brightness_contrast" => nc_("search words", "brighter darker brightness"),
                "light" => nc_(
                    "search words",
                    "exposure brighten darken brighter lighter darker dim",
                ),
                "tone_map" => nc_(
                    "search words",
                    "tone map tonemap hdr compress dynamic range highlights shadows local contrast",
                ),
                "merge_to_hdr" => nc_(
                    "search words",
                    "merge hdr bracket exposures radiance 32 bit high dynamic range",
                ),
                "dehaze" => nc_(
                    "search words",
                    "haze fog mist smog dehaze defog clarity contrast atmosphere distance",
                ),
                "look" => nc_("search words", "vintage retro old photo film style"),
                "reel_scratches" => nc_("search words", "scratch scratches film reel lines scan"),
                "dust_cleaner" => nc_(
                    "search words",
                    "dust specks spots clean scan negative slide",
                ),
                "scratch_removal" => nc_(
                    "search words",
                    "scratch scratches scan print slide negative lines restore",
                ),
                "colorize" => nc_(
                    "search words",
                    "old photo vintage sepia tint duotone one color",
                ),
                "white_balance" => nc_("search words", "warm warmer cool cooler temperature"),
                "straighten" => nc_("search words", "level horizon tilt"),
                "lens_distortion" => nc_(
                    "search words",
                    "lens barrel pincushion fisheye distortion wide angle",
                ),
                "upscale" => nc_("search words", "resize upscale enlarge super resolution"),
                "vibrance" => nc_("search words", "saturation colorful"),
                "color_mixer" => nc_("search words", "hsl blues sky greens foliage"),
                "mosaic" => nc_("search words", "pixelate pixelated pixels blocks"),
                "frame" => nc_(
                    "search words",
                    "frame frames mat passe-partout picture frame wood border",
                ),
                "buttonize" => nc_("search words", "button bevel 3d raised emboss edge"),
                "glass" => nc_(
                    "search words",
                    "glass frosted glass blocks lens refraction bathroom window",
                ),
                "pond_ripples" => nc_(
                    "search words",
                    "pond ripples rings circles water reflection stone drop lake wave",
                ),
                "soft_paint" => nc_(
                    "search words",
                    "soft paint digital painting painterly paint brush smooth blended haze artistic",
                ),
                "watercolor" => nc_(
                    "search words",
                    "watercolor watercolour aquarelle wash washes painting paint paper",
                ),
                "loose_watercolor" => nc_(
                    "search words",
                    "loose watercolor watercolour aquarelle wash washes sketch quick brush strokes pale painting paper",
                ),
                "pastel" => nc_(
                    "search words",
                    "pastel chalk chalky soft pastels drawing artist paper grain",
                ),
                "crayons" => nc_(
                    "search words",
                    "crayons crayon pencil hatching hatch children drawing coloring",
                ),
                "gravity" => nc_(
                    "search words",
                    "running paint drips drip water paint wet runs dripping",
                ),
                "wind" => nc_("search words", "running paint wind blown water paint wet"),
                "wash_out" => nc_(
                    "search words",
                    "running paint wash out washed rinse water paint wet",
                ),
                "rain" => nc_(
                    "search words",
                    "rain raindrops drops water wet window glass storm weather drizzle rivulets streams streaks flooded flood downpour running",
                ),
                "frost" => nc_(
                    "search words",
                    "frost frosted frosty ice icy winter cold window glass freezing crystals privacy",
                ),
                "rippled_glass" => nc_(
                    "search words",
                    "rippled ripple glass hammered textured cathedral wavy liquid water refraction distorted shower bathroom reeded streaks",
                ),
                "mosaic_tiles" => nc_(
                    "search words",
                    "mosaic tiles tesserae tile smalti byzantine roman glass",
                ),
                "craquelure" => nc_(
                    "search words",
                    "craquelure cracks crackle cracked old paint painting varnish aged",
                ),
                "path_blur" => nc_(
                    "search words",
                    "path blur motion streak direction follow flow stroke draw",
                ),
                "picture_hose" => nc_(
                    "search words",
                    "picture hose stamp stamps tube nozzle flowers leaves grass trees",
                ),
                "cutout" => nc_("search words", "cutout hole inner shadow sunken recessed"),
                "crystallize" => nc_("search words", "crystal cells polygons pixelate"),
                "dunes" => nc_(
                    "search words",
                    "dunes sand desert sahara dune ripples beach",
                ),
                "landscape" => nc_(
                    "search words",
                    "landscape scenery horizon hills ridges sunset night sky stars milky way clouds lake wallpaper",
                ),
                "forest" => nc_(
                    "search words",
                    "forest trees woods canopy aerial autumn fall winter",
                ),
                "grass" => nc_(
                    "search words",
                    "grass lawn meadow turf field flowers straw hay",
                ),
                "water" => nc_(
                    "search words",
                    "water sea ocean waves ripples pond lake pool caustics swimming",
                ),
                "mountains" => nc_(
                    "search words",
                    "mountains terrain relief map landscape peaks snow islands aerial",
                ),
                "vitrage" => nc_(
                    "search words",
                    "stained glass window church leaded lead mosaic panes",
                ),
                "hand_drawing" | "graphic_pen" => {
                    nc_("search words", "sketch drawing pencil cartoon")
                }
                "posterize" => nc_("search words", "cartoon poster flat"),
                "hot_wax" => nc_("search words", "wax hot wax coat coating crayon"),
                "jpeg_artifacts" => nc_(
                    "search words",
                    "jpeg jpg blocks blocky compression artifacts",
                ),
                "border" => nc_("search words", "frame edge margin passepartout"),
                "canvas_size" => nc_("search words", "canvas extend expand trim widen margin"),
                "content_aware_scale" => nc_(
                    "search words",
                    "content aware scale seam carving retarget resize narrower wider keep people",
                ),
                "liquify" => nc_(
                    "search words",
                    "liquify push warp reshape smudge thinner pucker bloat twirl swirl freeze reconstruct",
                ),
                "stroke" => nc_(
                    "search words",
                    "outline circle ring box underline draw line edge outline",
                ),
                "remove_object" => nc_("search words", "erase delete remove object"),
                "scan_document" => nc_(
                    "search words",
                    "document page paper unwarp dewarp straighten curved photo of a page receipt book",
                ),
                "remove_text" => nc_(
                    "search words",
                    "erase delete caption watermark date stamp subtitle words letters sign ocr",
                ),
                "dust_and_scratches" => {
                    nc_("search words", "dust scratches scratch specks scan film")
                }
                _ => "",
            },
            Entry::Tool(Tool::Crop) => nc_("search words", "crop trim cut"),
            Entry::Layer(.., w) => w,
            // M-8: the Move tool's frame transforms the layer.
            Entry::Tool(Tool::Move) => nc_(
                "search words",
                "move transform free transform rotate layer scale layer resize layer turn handles",
            ),
            Entry::Tool(Tool::Text) => nc_("search words", "text type caption words title"),
            Entry::Tool(Tool::Heal) => nc_("search words", "blemish spot"),
            Entry::Tool(Tool::Wand) => nc_("search words", "select color"),
            Entry::Interface(_) => nc_("search words", "interface size font text scale ui"),
            Entry::Tool(Tool::Gradient) => nc_("search words", "gradient fade ramp blend"),
            Entry::Tool(Tool::Ruler) => nc_("search words", "ruler measure distance angle length"),
            // S-4: the Shape tool by what people draw with it.
            Entry::Tool(Tool::Shape) => nc_(
                "search words",
                "shape arrow line box rectangle ellipse circle annotate mark up markup draw",
            ),
            Entry::RemoveBackground => {
                nc_("search words", "cutout cut out isolate subject transparent")
            }
            _ => "",
        }
    }

    fn haystack(&self) -> String {
        match self {
            Entry::Op(o) => format!(
                "{} {} {} {} {} {} {}",
                self.title(),
                self.title_en(),
                self.words_shown(),
                self.words(),
                o.name,
                o.description,
                catalog_ui::ui_description(o)
            )
            .to_lowercase(),
            Entry::Variant(o, v) => format!(
                "{} {} {} {} {} {} {} {}",
                self.title(),
                self.title_en(),
                self.words_shown(),
                self.words(),
                o.name,
                v.replace('_', " "),
                o.description,
                catalog_ui::ui_description(o)
            )
            .to_lowercase(),
            _ => {
                // UX-293: Image › Size and Rotate are also the operations
                // "resize" and "rotate", which the language names its own way.
                let also = match self {
                    Entry::Cmd(_, Cmd::Size, _) => "resize",
                    Entry::Cmd(_, Cmd::Rotate, _) => "rotate",
                    _ => "",
                };
                let also = catalog::find(also)
                    .map(|o| catalog_ui::ui_title(o).to_lowercase())
                    .unwrap_or_default();
                format!(
                    "{} {} {} {} {}",
                    self.title(),
                    self.title_en(),
                    self.words_shown(),
                    self.words(),
                    also
                )
            }
        }
    }
}

/// UX-99: the scroll offset that puts image point `center`, at zoom
/// `zoom`, in the middle of a pane of size `room` (never before the top-left).
/// UX-107: what to do on the picture for an operation edited there. Lens
/// blur takes a click, not a drag (it said "from a point to where it
/// should go", which is Rubber's).
pub fn drag_hint(op: &str) -> &'static str {
    match op {
        "warp" => n_("Drag on the picture: each drag moves the nearest grid point."),
        "lens_blur" => n_("Click on the picture where it should stay sharp."),
        "heal" => n_("Click each spot, or paint over it: the preview shows it healed."),
        "red_eye" => n_("Click on each red pupil: the preview shows it fixed."),
        "control_points" => {
            n_("Click on the picture where it should be adjusted: the preview shows it.")
        }
        "path_blur" => {
            n_("Drag on the picture along the way things move: the blur follows each path.")
        }
        "perspective" => n_(
            "Drag each corner of the frame onto a corner of what should come out flat: a page, a painting, a screen.",
        ),
        _ => n_("Drag on the picture from a point to where it should go."),
    }
}

/// UX-124: said under Enlarge's factor from 3 times up: the model
/// draws more of the detail itself, and bark and foliage can look painted.
pub fn upscale_note(factor: Option<i64>) -> Option<&'static str> {
    factor
        .filter(|f| *f >= 3)
        .map(|_| n_("From 3 times up the model invents much of the detail, so bark and leaves can look painted and thin branches can get a light edge. 2 times looks most natural; check the preview before applying."))
}

pub fn second_view_offset(center: egui::Pos2, zoom: f32, room: egui::Vec2) -> egui::Vec2 {
    vec2(
        (center.x * zoom - room.x / 2.0).max(0.0),
        (center.y * zoom - room.y / 2.0).max(0.0),
    )
}

/// UX-99: what the second view is for.
pub const SECOND_VIEW_HINT: &str =
    n_("The same picture at its own zoom. Applied edits show in both.");

/// The menu path (English) of the menu an operation is in (UX-315): where
/// the menus put it, else its group's.
fn container(o: &Operation) -> String {
    if let Some(at) = commands::placed_ops().get(o.name) {
        return at.clone();
    }
    match o.group {
        "adjust" => p_("Adjust"),
        // Not in a menu: found by name only (Smartsharp).
        "enhance" | "filters" => p_("Filters"),
        "effects" | "artistic" | "distort" | "accidents" | "texture" => p_("Effects"),
        "fill" => p_("Edit › Fill"),
        "combine" => p_("Image › Combine"),
        "image" => p_("Image"),
        _ => p_("Operations"),
    }
    .to_string()
}

/// AS-124: one thing the help knows about, from the command search: its
/// English menu path (its title last), shortcut, the catalog operation it
/// runs, what it does, and people's words for it (English; translated under
/// "search words").
pub struct HelpItem {
    pub path: String,
    pub shortcut: Option<&'static str>,
    pub operation: Option<&'static str>,
    pub description: &'static str,
    pub words: &'static str,
}

/// AS-124: everything the command search finds, for the help.
pub fn help_items() -> Vec<HelpItem> {
    entries()
        .iter()
        .map(|e| {
            let (shortcut, operation, description) = match e {
                Entry::Cmd(_, cmd, key) => (*key, crate::ui::commands::op_of(*cmd), ""),
                Entry::Op(o) | Entry::Variant(o, _) => (None, Some(o.name), o.description),
                Entry::Layer(_, _, key, _) => (*key, None, ""),
                _ => (None, None, ""),
            };
            HelpItem {
                path: e.label_in(false),
                shortcut,
                operation,
                description,
                words: e.words(),
            }
        })
        .collect()
}

fn entries() -> Vec<Entry> {
    let mut v = vec![
        Entry::Cmd(p_("File › New › New…").into(), Cmd::New, Some("Ctrl+N")),
        Entry::Cmd(
            p_("File › New › New from clipboard").into(),
            Cmd::NewFromClipboard,
            None,
        ),
        Entry::Cmd(
            p_("File › New › New from a description…").into(),
            Cmd::NewFromDescription,
            None,
        ),
        Entry::Cmd(
            p_("File › New › New collage…").into(),
            Cmd::NewCollage,
            None,
        ),
        Entry::Cmd(p_("File › Open…").into(), Cmd::Open, Some("Ctrl+O")),
        Entry::Cmd(p_("File › Save").into(), Cmd::Save, Some("Ctrl+S")),
        Entry::Cmd(
            p_("File › Save As…").into(),
            Cmd::SaveAs,
            Some("Ctrl+Shift+S"),
        ),
        Entry::Cmd(
            p_("File › Export…").into(),
            Cmd::Export,
            Some("Ctrl+Shift+E"),
        ),
        Entry::Cmd(p_("View › Zoom in").into(), Cmd::ZoomIn, Some("Ctrl++")),
        Entry::Cmd(p_("View › Zoom out").into(), Cmd::ZoomOut, Some("Ctrl+-")),
        Entry::Cmd(
            p_("View › Fit in window").into(),
            Cmd::ZoomFit,
            Some("Ctrl+0"),
        ),
        Entry::SecondView,
        Entry::Gallery,
        Entry::History,
        Entry::Layers,
        // UX-289: menu items that are no command (the parts are translated).
        Entry::Cmd("File › Close".into(), Cmd::Close, Some("Ctrl+W")),
        Entry::Cmd("File › Reload".into(), Cmd::Reload, None),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action("File › Batch convert…", Act::Batch),
        Entry::Action("File › New › New from a layout…", Act::NewLayout),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action("File › Prepare for › Export for platforms…", Act::Platforms),
        Entry::Action("File › Prepare for › Check for a store…", Act::Marketplace),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action("Select › Find › By words…", Act::SelectWords),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action(
            "Select › Find › Person › Person",
            Act::SelectPart(crate::ai::parts::Part::Person),
        ),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action(
            "Select › Find › Person › Hair",
            Act::SelectPart(crate::ai::parts::Part::Hair),
        ),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action(
            "Select › Find › Person › Skin",
            Act::SelectPart(crate::ai::parts::Part::Skin),
        ),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action(
            "Select › Find › Person › Face skin",
            Act::SelectPart(crate::ai::parts::Part::FaceSkin),
        ),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action(
            "Select › Find › Person › Body skin",
            Act::SelectPart(crate::ai::parts::Part::BodySkin),
        ),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action(
            "Select › Find › Person › Clothes",
            Act::SelectPart(crate::ai::parts::Part::Clothes),
        ),
        #[cfg(not(target_arch = "wasm32"))]
        Entry::Action(
            "Select › Find › Person › Accessories",
            Act::SelectPart(crate::ai::parts::Part::Accessories),
        ),
        Entry::Action(
            "Select › Saved selections › Save selection…",
            Act::SaveSelection,
        ),
        Entry::Action("Edit › Snapshots › Take snapshot…", Act::TakeSnapshot),
        Entry::Action("View › Add guide…", Act::AddGuide),
        Entry::Action("View › Clear guides", Act::ClearGuides),
        Entry::Action("View › Show rulers", Act::Rulers),
        Entry::Action("View › Show clipping", Act::Clipping),
        Entry::Action("View › Snap to grid and guides", Act::Snap),
        Entry::Action("View › Operation panel", Act::OperationPanel),
        // UX-287: the Help menu's windows (each part of the path is
        // already translated, from the menu).
        Entry::Cmd("Help › Welcome and setup…".into(), Cmd::Welcome, None),
        Entry::Cmd("Help › Send feedback…".into(), Cmd::Feedback, None),
        Entry::Cmd("Help › Keyboard shortcuts…".into(), Cmd::Shortcuts, None),
        Entry::Cmd("Help › Release notes…".into(), Cmd::ReleaseNotes, None),
        Entry::Cmd("Help › About Pixtorium…".into(), Cmd::About, None),
    ];
    fn walk(prefix: &str, items: &[MenuItem], v: &mut Vec<Entry>) {
        for m in items {
            match m {
                MenuItem::Cmd(l, c, k) => v.push(Entry::Cmd(format!("{prefix} › {l}"), *c, *k)),
                MenuItem::Sub(l, sub) => walk(&format!("{prefix} › {l}"), sub, v),
                // The operations come from the catalog, below.
                MenuItem::Op(_) | MenuItem::Sep => {}
            }
        }
    }
    for (title, items) in commands::image_menus() {
        walk(title, &items, &mut v);
    }
    // UX-220, UX-230: the classic commands in Effects' submenus.
    for (title, items) in commands::effects_menus() {
        walk(&format!("Effects › {title}"), &items, &mut v);
    }
    for op in catalog::all() {
        if catalog_ui::is_new(op)
            && (catalog::here(op) || catalog::teaser(op))
            && catalog_ui::offered(op)
            // Rubber's hand-made command (Effects › Warp & liquify) is
            // the one people use; the catalog's is for agents.
            && op.name != "rubber"
        {
            match catalog::variants(op) {
                // The operation's own default first, the one a search for
                // the operation offers.
                Some((name, options)) => {
                    let first = catalog_ui::defaults(op)
                        .get(name)
                        .and_then(serde_json::Value::as_str)
                        .map(String::from);
                    let mut o: Vec<&'static str> = options
                        .iter()
                        .copied()
                        .filter(|o| catalog::listed(op, o))
                        .collect();
                    o.sort_by_key(|x| Some(x.to_string()) != first);
                    v.extend(o.into_iter().map(|x| Entry::Variant(op, x)));
                }
                None => v.push(Entry::Op(op)),
            }
        }
    }
    v.extend(
        layer_commands()
            .into_iter()
            .map(|(l, c, k, w)| Entry::Layer(l, c, k, w)),
    );
    v.extend(Tool::ALL.into_iter().filter(|t| t.here()).map(Entry::Tool));
    // UX-164: last, so a word they share ("smaller") finds the
    // picture's commands first.
    v.extend([
        Entry::Interface(1),
        Entry::Interface(-1),
        Entry::Interface(0),
    ]);
    v.push(Entry::RemoveBackground);
    // UX-327.
    if catalog::web_view() {
        v.push(Entry::Cmd(
            "Help › What the desktop app adds…".into(),
            Cmd::DesktopApp,
            None,
        ));
    }
    // After the rest, so "resize" finds Image › Size first.
    v.push(Entry::Action(
        "File › Prepare for › Resize design for…",
        Act::Reflow,
    ));
    #[cfg(not(target_arch = "wasm32"))]
    v.push(Entry::Action(
        "File › Prepare for › Passport photo…",
        Act::Passport,
    ));
    // After the tools, so "text" finds the Text tool first.
    #[cfg(not(target_arch = "wasm32"))]
    v.push(Entry::Action("Select › Find › All text", Act::SelectText));
    #[cfg(not(target_arch = "wasm32"))]
    v.push(Entry::Action("Select › Find › All faces", Act::SelectFaces));
    v
}

/// UX-262: the Layer menu's commands as the command search finds them:
/// label, command, key, and people's words for each.
#[allow(clippy::type_complexity)]
fn layer_commands() -> Vec<(&'static str, LayerCmd, Option<&'static str>, &'static str)> {
    vec![
        (
            p_("Layer › New layer"),
            LayerCmd::New,
            Some("Ctrl+Shift+N"),
            "add layer blank empty transparent",
        ),
        (
            p_("Layer › Duplicate layer"),
            LayerCmd::Duplicate,
            Some("Ctrl+J"),
            "copy layer",
        ),
        (
            p_("Layer › Delete layer"),
            LayerCmd::Delete,
            None,
            "remove layer",
        ),
        (
            p_("Layer › Layer mask › Add from selection"),
            LayerCmd::MaskFromSelection,
            None,
            "add mask new mask",
        ),
        (
            p_("Layer › Layer mask › Invert"),
            LayerCmd::InvertMask,
            None,
            "invert mask",
        ),
        (
            p_("Layer › Layer mask › Delete"),
            LayerCmd::DeleteMask,
            None,
            "delete mask remove mask",
        ),
        (
            p_("Layer › Layer mask › Refine edge"),
            LayerCmd::RefineMask(8),
            None,
            "refine mask edge hair",
        ),
        (
            p_("Layer › Layer mask › Harden edge"),
            LayerCmd::HardenMask,
            None,
            "harden mask edge sharper glass jewelry",
        ),
        (
            p_("Layer › Arrange › Bring forward"),
            LayerCmd::MoveUp,
            Some("Ctrl+]"),
            "layer up raise order arrange",
        ),
        (
            p_("Layer › Arrange › Send backward"),
            LayerCmd::MoveDown,
            Some("Ctrl+["),
            "layer down lower order arrange",
        ),
        (
            p_("Layer › Group layer"),
            LayerCmd::Group,
            Some("Ctrl+G"),
            "group layers folder",
        ),
        (
            p_("Layer › Ungroup"),
            LayerCmd::Ungroup,
            Some("Ctrl+Shift+G"),
            "ungroup group",
        ),
        (
            p_("Layer › Merge down"),
            LayerCmd::MergeDown,
            Some("Ctrl+E"),
            "merge layers merge group combine",
        ),
        (
            p_("Layer › Flatten image"),
            LayerCmd::Flatten,
            None,
            "flatten merge all layers one layer",
        ),
        (
            p_("Layer › Create or release clipping mask"),
            LayerCmd::Clip,
            Some("Ctrl+Alt+G"),
            "clipping mask clip",
        ),
        (
            p_("Layer › Match colors to layers below"),
            LayerCmd::MatchBelow(80),
            None,
            "match colors harmonize blend in",
        ),
        (
            p_("Image › Mode › 8 Bits/Channel"),
            LayerCmd::SetBits(crate::depth::Bits::B8),
            None,
            "8 bit mode depth bits per channel",
        ),
        (
            p_("Image › Mode › 16 Bits/Channel"),
            LayerCmd::SetBits(crate::depth::Bits::B16),
            None,
            "16 bit mode depth bits per channel high bit deep",
        ),
        (
            p_("Image › Mode › 32 Bits/Channel"),
            LayerCmd::SetBits(crate::depth::Bits::B32),
            None,
            "32 bit mode float floating point hdr high dynamic range light",
        ),
    ]
}

/// The key shown for a command: none, in the browser, for keys it keeps
/// for itself (new window, new private window, close the tab), which the
/// page never receives (UX-29, UX-264).
pub fn key_hint(key: &str) -> Option<&str> {
    key_hint_on(key, cfg!(target_arch = "wasm32"))
}

/// UX-309: the first sentence of a panel's description (up to the first
/// full stop followed by a space), or its first 110 characters when that is
/// shorter than the sentence.
pub fn about_brief(text: &str) -> String {
    let end = text
        .find(". ")
        .map_or(text.len(), |i| i + 1)
        .min(text.char_indices().nth(110).map_or(text.len(), |(i, _)| i));
    let mut brief = text[..end].trim_end().to_string();
    if end < text.len() && !brief.ends_with(['.', '!', '?']) {
        brief.push('…');
    }
    brief
}

pub fn key_hint_on(key: &str, web: bool) -> Option<&str> {
    const BROWSER_KEYS: [&str; 5] = ["Ctrl+N", "Ctrl+Shift+N", "Ctrl+W", "Ctrl+T", "Ctrl+Shift+T"];
    (!(key.is_empty() || web && BROWSER_KEYS.contains(&key))).then_some(key)
}

fn search(all: &[Entry], query: &str) -> Vec<Entry> {
    // UX-290: "black & white" is typed as the menu says it; the entries
    // hold "and" for the ampersand.
    let q = query.trim().to_lowercase().replace('&', "and");
    if q.is_empty() {
        return all.to_vec();
    }
    // UX-88: words that only make a sentence ("make it smaller",
    // "add text") do not have to match.
    const FILLER: [&str; 12] = [
        "make", "add", "a", "an", "the", "it", "to", "my", "please", "this", "picture", "photo",
    ];
    let all_words: Vec<&str> = q.split_whitespace().collect();
    let mut words: Vec<&str> = all_words
        .iter()
        .copied()
        .filter(|w| !FILLER.contains(w))
        .collect();
    if words.is_empty() {
        words = all_words;
    }
    let q = words.join(" ");
    let mut hits: Vec<(u8, Entry)> = all
        .iter()
        .filter_map(|e| {
            let h = e.haystack();
            if !words.iter().all(|w| h.contains(w)) {
                return None;
            }
            let q = q.replace('&', "and");
            // Ranked by its name in the interface's language and by its
            // English name (typed English finds it in any language).
            let rank_by = |label: String, english: bool| -> u8 {
                // UX-211: an effect is named with its operation ("texture
                // canvas"), so a command named exactly so comes first.
                let leaf = match e {
                    Entry::Variant(o, v) if english => {
                        format!("{} {}", o.title, catalog_ui::label(v)).to_lowercase()
                    }
                    Entry::Variant(o, v) => {
                        format!("{} {}", catalog_ui::ui_title(o), catalog_ui::ui_choice(v))
                            .to_lowercase()
                    }
                    // A tool is named by its name alone ("text" opens the
                    // Text tool before an operation with "text" in its title).
                    Entry::Tool(_) if english => label
                        .rsplit(" › ")
                        .next()
                        .unwrap_or(&label)
                        .trim_end_matches(" tool")
                        .to_string(),
                    _ => label.rsplit(" › ").next().unwrap_or(&label).to_string(),
                };
                // Whole words of the title or people's words first, then the
                // start of a title word, then anywhere (UX-58).
                // A title holding every word typed ("black white" for Black &
                // white) counts as a whole-word match too.
                let leaf_words: Vec<&str> = leaf.split_whitespace().collect();
                let all_in_title = words.iter().all(|w| leaf_words.contains(w));
                // the command named exactly what was typed comes first
                // ("levels" opens Levels, not the one-click Auto levels).
                if leaf.trim_end_matches('…') == q {
                    0
                } else if leaf.starts_with(&format!("{q} "))
                    || all_in_title
                    || e.words().split(' ').any(|w| w == q)
                    || e.words_shown().split(' ').any(|w| w == q)
                    // A phrase of people's words ("pop art").
                    || (q.contains(' ') && e.words().contains(q.as_str()))
                    || (q.contains(' ') && e.words_shown().contains(q.as_str()))
                {
                    1
                } else if leaf.starts_with(&q) {
                    2
                } else if label.contains(&q) {
                    3
                } else {
                    4
                }
            };
            let rank = rank_by(e.title(), false).min(rank_by(e.title_en(), true));
            Some((rank, e.clone()))
        })
        .collect();
    hits.sort_by_key(|(r, _)| *r);
    hits.into_iter().map(|(_, e)| e).collect()
}

/// Tool bar buttons, in order: areas, then painting and picking.
const TOOLS: [(Tool, &str); 16] = [
    (Tool::Move, icon::ARROWS_OUT_CARDINAL),
    (Tool::Rect, icon::SELECTION),
    (Tool::Ellipse, icon::CIRCLE_DASHED),
    (Tool::Polygon, icon::POLYGON),
    (Tool::Lasso, icon::LASSO),
    (Tool::Wand, icon::MAGIC_WAND),
    (Tool::Object, icon::CURSOR_CLICK),
    (Tool::Text, icon::TEXT_T),
    (Tool::Brush, icon::PAINT_BRUSH),
    (Tool::Clone, icon::STAMP),
    (Tool::Heal, icon::BANDAIDS),
    (Tool::Eyedropper, icon::EYEDROPPER),
    (Tool::Ruler, icon::RULER),
    (Tool::Gradient, icon::GRADIENT),
    (Tool::Shape, icon::SHAPES),
    (Tool::Crop, icon::CROP),
];

fn tool_glyph(tool: Tool) -> &'static str {
    TOOLS
        .iter()
        .find(|(t, _)| *t == tool)
        .map_or(icon::SELECTION, |(_, g)| g)
}

fn icon_button(ui: &mut egui::Ui, glyph: &str, on: bool, tip: &str) -> egui::Response {
    let text = RichText::new(glyph).size(20.0);
    let b = egui::Button::new(text)
        .min_size(vec2(36.0, 34.0))
        .selected(on)
        .corner_radius(6.0);
    widgets::named(ui.add(b).on_hover_text(tip), tip)
}

impl App {
    /// The panel's next state for `e` (spec/Panel.agda), with `title` open.
    fn panel_after(&self, title: &str, e: &PanelEvent) -> PanelState {
        panel_step(
            PanelState {
                current: Some(title.to_string()),
                pinned: self.panel.pinned,
            },
            e,
        )
    }

    /// "Applied X" in the status bar for a moment, so Apply never seems to
    /// have done nothing (UX-9).
    pub(super) fn notify_applied(&mut self, title: &str) {
        let until = self.egui.input(|i| i.time) + 4.0;
        self.notice = Some((
            crate::i18n::tr_args(
                "Applied {title}",
                &[("title", &catalog_ui::title_shown(title))],
            ),
            until,
        ));
    }

    /// UX-266: the open flyout of toolbox slot `g`, beside the slot.
    fn tool_flyout(
        &mut self,
        ctx: &egui::Context,
        g: usize,
        slot: egui::Rect,
        corner: egui::Rect,
        members: &[Tool],
    ) {
        let mut picked = None;
        let area = egui::Area::new(egui::Id::new(("tool-flyout", g)))
            .order(egui::Order::Foreground)
            .fixed_pos(slot.right_top() + vec2(4.0, 0.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(tr(tools::GROUPS[g].name));
                    for &t in members {
                        let tip = format!("{} ({})", tr(t.name()), t.key().name());
                        let text = format!("{}  {}", tool_glyph(t), tip);
                        let r = ui.selectable_label(self.tools.tool == t, text);
                        if widgets::named(r, &tip).clicked() {
                            picked = Some(t);
                        }
                    }
                });
            });
        if let Some(t) = picked {
            self.tools.tool = t;
            self.slot_tool[g] = t;
            self.flyout = None;
            return;
        }
        let (esc, press) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.pointer
                    .any_pressed()
                    .then(|| i.pointer.interact_pos())
                    .flatten(),
            )
        });
        let outside = press.is_some_and(|p| !area.response.rect.contains(p) && !corner.contains(p));
        if esc || outside {
            self.flyout = None;
        }
    }

    /// The tool bar on the left.
    pub(super) fn left_toolbar(&mut self, ui: &mut egui::Ui) {
        // A short window scrolls the tools instead of cutting them off; the
        // bar shows only then (UX-199).
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 3.0);
                ui.add_space(6.0);
                let web = cfg!(target_arch = "wasm32");
                // UX-266: a slot per group, showing the group's last used
                // tool; the rest are in its flyout.
                for g in 0..tools::GROUPS.len() {
                    if self.tools.tool.group() == g {
                        self.slot_tool[g] = self.tools.tool;
                    }
                    let members = Tool::group_tools(g, web);
                    if members.is_empty() {
                        continue;
                    }
                    let tool = if members.contains(&self.slot_tool[g]) {
                        self.slot_tool[g]
                    } else {
                        members[0]
                    };
                    let tip = format!("{} ({})", tr(tool.name()), tool.key().name());
                    let resp = icon_button(ui, tool_glyph(tool), self.tools.tool == tool, &tip);
                    if resp.clicked() {
                        self.tools.tool = tool;
                    }
                    if members.len() < 2 {
                        continue;
                    }
                    // The corner marker: a click opens the flyout, as do a
                    // right click and a long touch on the button.
                    let corner = egui::Rect::from_min_size(
                        resp.rect.right_bottom() - vec2(12.0, 12.0),
                        vec2(12.0, 12.0),
                    );
                    let name = tr_args(
                        "More tools: {group}",
                        &[("group", &tr(tools::GROUPS[g].name))],
                    );
                    // The tip also says how to walk the group with the key.
                    let tip = format!(
                        "{name}\n{}",
                        tr("Press the key of the tool in use again to try the next tool in its group.")
                    );
                    let marker = widgets::named(
                        ui.interact(corner, resp.id.with("more"), egui::Sense::click())
                            .on_hover_text(&tip),
                        &name,
                    );
                    let tip_color = ui.visuals().widgets.noninteractive.fg_stroke.color;
                    let (c, r) = (resp.rect.right_bottom(), 4.0);
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![
                            c - vec2(r + 2.0, 2.0),
                            c - vec2(2.0, 2.0),
                            c - vec2(2.0, r + 2.0),
                        ],
                        tip_color,
                        egui::Stroke::NONE,
                    ));
                    if marker.clicked() {
                        self.flyout = if self.flyout == Some(g) {
                            None
                        } else {
                            Some(g)
                        };
                    } else if resp.secondary_clicked() {
                        self.flyout = Some(g);
                    }
                    if self.flyout == Some(g) {
                        self.tool_flyout(ui.ctx(), g, resp.rect, corner, &members);
                    }
                }
                ui.add_space(6.0);
                let has_sel = self.selection().is_some();
                if icon_button(
                    ui,
                    icon::SELECTION_SLASH,
                    false,
                    tr("Deselect: work on the whole image (Ctrl+D)"),
                )
                .clicked()
                    && has_sel
                {
                    self.set_selection("Deselect", None);
                }
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    widgets::named(
                        widgets::swatch(ui, &mut self.tools.color, 28.0, false)
                            .on_hover_text(tr("Current color")),
                        tr("Current color"),
                    );
                });
            });
    }

    /// The docked panel: the current operation, the gallery, the history.
    pub(super) fn dock(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        let narrow = ui.ctx().content_rect().width() < 700.0;
        let tabs = [
            (
                DockTab::Operation,
                icon::SLIDERS_HORIZONTAL,
                tr(n_("Operation")),
            ),
            (DockTab::Gallery, icon::SQUARES_FOUR, tr(n_("Gallery"))),
            (DockTab::Layers, icon::STACK, tr(n_("Layers"))),
            (
                DockTab::History,
                icon::CLOCK_COUNTER_CLOCKWISE,
                tr(n_("History")),
            ),
            (DockTab::Assistant, icon::SPARKLE, tr(n_("Assistant"))),
        ];
        // UX-265: the names are shown while they all fit in the widest the
        // panel can be; else only the open tab's (the others as icons, with
        // their names on hover), so a longer language never pushes tabs
        // out of the panel.
        let full_names = !narrow && {
            let pad = ui.spacing().button_padding.x * 2.0 + ui.spacing().item_spacing.x;
            let need: f32 = tabs
                .iter()
                .map(|(_, glyph, name)| widgets::text_width(ui, &format!("{glyph} {name}")) + pad)
                .sum();
            need <= DOCK_MAX_WIDTH - 2.0 * DOCK_MARGIN
        };
        // The panel is as wide as its widest row asks (up to the widest it
        // can be): the names, were they all shown, would ask for that, and
        // the rows below with their longer words need it.
        if !narrow && !full_names {
            ui.set_min_width(DOCK_MAX_WIDTH - 2.0 * DOCK_MARGIN);
        }
        ui.horizontal(|ui| {
            for (tab, glyph, name) in tabs {
                let open = self.panel.tab == tab;
                let resp = if narrow || (!full_names && !open) {
                    let r = ui.selectable_label(open, RichText::new(glyph));
                    widgets::named(r, name).on_hover_text(name)
                } else {
                    let label = RichText::new(format!("{glyph} {name}"));
                    ui.selectable_label(open, label)
                };
                if resp.clicked() {
                    self.panel.tab = tab;
                }
            }
        });
        ui.separator();
        // On a phone the sheet scrolls sideways too, so nothing in it is out
        // of reach (UX-39).
        let phone = ui.ctx().content_rect().width() < 700.0;
        let scroll = if phone {
            egui::ScrollArea::both()
        } else {
            // The bar always takes its room, so the content's width never
            // changes when it appears (it widened the panel).
            egui::ScrollArea::vertical()
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        };
        // Text wraps at the sheet's width even where the sheet scrolls sideways.
        let width = ui.available_width();
        // UX-196: the footer (Preview, Reset, Apply, Cancel) sits in
        // a strip at the bottom, as tall as it was last frame, and only the
        // settings above it scroll, so Apply is never out of sight.
        let footer_id = egui::Id::new("dock-footer-height");
        let footer_h: f32 = ui.data(|d| d.get_temp(footer_id).unwrap_or(0.0));
        let full = ui.available_rect_before_wrap();
        let split_y = (full.max.y - footer_h).max(full.min.y + 60.0);
        let content_rect = egui::Rect::from_min_max(full.min, egui::pos2(full.max.x, split_y));
        let footer_rect = egui::Rect::from_min_max(egui::pos2(full.min.x, split_y), full.max);
        let mut footer_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(footer_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        footer_ui.set_max_width(width.min(footer_rect.width()));
        self.footer_slot = Some(footer_ui);
        self.footer_drawn = false;
        let mut content = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let content = &mut content;
        scroll.auto_shrink(false).show(content, |ui| {
            // Beside a scroll bar, the width left of it: the outer width
            // would overflow by the bar and widen the panel frame by frame.
            ui.set_max_width(if phone { width } else { ui.available_width() });
            match self.panel.tab {
                DockTab::Operation => self.operation_panel(ui),
                DockTab::Gallery => self.gallery_panel(ui),
                DockTab::Layers => self.layers_panel(ui),
                DockTab::History => self.history_panel(ui),
                #[cfg(not(target_arch = "wasm32"))]
                DockTab::Assistant => self.assistant_panel(ui),
                #[cfg(target_arch = "wasm32")]
                DockTab::Assistant => self.web_assistant_panel(ui),
            }
        });
        let used = match self.footer_slot.take() {
            Some(f) if self.footer_drawn => f.min_rect().height() + 4.0,
            _ => 0.0,
        };
        if (used - footer_h).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(footer_id, used));
            ui.ctx().request_repaint();
        }
        ui.allocate_rect(full, egui::Sense::hover());
    }

    pub(super) fn panel_header(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        about: &str,
        uses_selection: bool,
    ) -> bool {
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).heading().strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::named(
                    ui.button(icon::X).on_hover_text(tr("Close (Esc)")),
                    tr("Close panel"),
                )
                .clicked()
                {
                    close = true;
                }
                let pin = if self.panel.pinned {
                    icon::PUSH_PIN
                } else {
                    icon::PUSH_PIN_SIMPLE
                };
                let tip = if self.panel.pinned {
                    tr("Pinned: stays open after Apply")
                } else {
                    tr("Closes after Apply")
                };
                if widgets::named(
                    ui.add(egui::Button::new(pin).selected(self.panel.pinned))
                        .on_hover_text(tip),
                    tip,
                )
                .clicked()
                {
                    self.panel.pinned = self.panel_after(title, &PanelEvent::TogglePin).pinned;
                }
            });
        });
        if !about.is_empty() {
            let text = catalog_ui::plain(about);
            // UX-309: on a narrow window the description is its first
            // sentence, with the rest a tap away, so the controls are in view.
            let narrow = ui.ctx().content_rect().width() < 600.0;
            let brief = narrow
                .then(|| about_brief(&text))
                .filter(|b| b.len() < text.len());
            match brief {
                Some(brief) => {
                    let id = ui.id().with(("about-open", title));
                    let open = ui.data_mut(|d| d.get_temp::<bool>(id)).unwrap_or(false);
                    ui.label(
                        RichText::new(if open { text.as_str() } else { brief.as_str() }).weak(),
                    );
                    if ui
                        .small_button(if open { tr("Less") } else { tr("More") })
                        .clicked()
                    {
                        ui.data_mut(|d| d.insert_temp(id, !open));
                    }
                }
                None => {
                    ui.label(RichText::new(text).weak());
                }
            }
        }
        // Where it applies (the area button); not for a command that
        // makes a new picture and never looks at one (UX-92).
        if uses_selection {
            let area = match self.selection() {
                Some(s) => format!(
                    "{} {}  {} × {}",
                    icon::SELECTION,
                    tr("Selection"),
                    s.bounds.w,
                    s.bounds.h
                ),
                None => format!("{} {}", icon::IMAGES, tr("Whole image")),
            };
            ui.add_space(4.0);
            ui.label(RichText::new(area).color(ui.visuals().hyperlink_color));
        }
        ui.add_space(4.0);
        close
    }

    /// Blend mode and opacity ("Insert result").
    fn mix_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(tr("Blend"));
            let combo = egui::ComboBox::from_id_salt("blend-mode")
                .selected_text(tr(self.panel.mix.mode.name()))
                .width(110.0)
                .show_ui(ui, |ui| {
                    for m in BlendMode::ALL {
                        ui.selectable_value(&mut self.panel.mix.mode, m, tr(m.name()));
                    }
                });
            widgets::named_combo(combo.response, tr("Blend mode"));
            let mut o = self.panel.mix.opacity as u32;
            // UX-309: in a narrow panel the slider takes what is left (the
            // value box needs about 60 points), not more.
            let room = (ui.available_width() - 60.0).max(30.0);
            ui.spacing_mut().slider_width = ui.spacing().slider_width.min(room);
            let r = ui.add(egui::Slider::new(&mut o, 0..=100).suffix("%"));
            if widgets::named_slider(r, tr("Blend amount"), o as f64).changed() {
                self.panel.mix.opacity = o as u8;
            }
        });
    }

    /// Footer: Reset, Preview, compare, Cancel, Apply. Returns
    /// (reset, Some(apply?)).
    pub(super) fn panel_footer(
        &mut self,
        ui: &mut egui::Ui,
        previewing: bool,
        runnable: bool,
        apply_label: &str,
    ) -> (bool, Option<bool>) {
        self.panel_footer_with(ui, previewing, true, runnable, apply_label)
    }

    /// The footer; `split`: the preview can be shown split (UX-61).
    pub(super) fn panel_footer_with(
        &mut self,
        ui: &mut egui::Ui,
        previewing: bool,
        split: bool,
        runnable: bool,
        apply_label: &str,
    ) -> (bool, Option<bool>) {
        // UX-196: drawn in the pinned strip when the dock has one.
        if let Some(mut f) = self.footer_slot.take() {
            let r = self.panel_footer_body(&mut f, previewing, split, runnable, apply_label);
            self.footer_drawn = true;
            self.footer_slot = Some(f);
            return r;
        }
        self.panel_footer_body(ui, previewing, split, runnable, apply_label)
    }

    fn panel_footer_body(
        &mut self,
        ui: &mut egui::Ui,
        previewing: bool,
        split: bool,
        runnable: bool,
        apply_label: &str,
    ) -> (bool, Option<bool>) {
        let mut reset = false;
        let mut result = None;
        ui.add_space(8.0);
        // UX-39: on a phone the rows wrap and Apply stays in view.
        let phone = ui.ctx().content_rect().width() < 700.0;
        if previewing {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.show_preview, tr("Preview"));
                if self.preview.computing.is_some() && self.show_preview {
                    ui.spinner();
                }
                let cmp = ui
                    .add(egui::Button::new(format!(
                        "{} {}",
                        icon::EYE,
                        tr("Hold to compare")
                    )))
                    .on_hover_text(tr("Shows the original while held; or hold the \\ key"));
                let key = !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_down(egui::Key::Backslash) && !i.modifiers.command);
                self.panel.comparing = cmp.is_pointer_button_down_on() || key;
                // A button like its neighbor, lit while on.
                if split
                    && ui
                        .add(
                            egui::Button::new(format!(
                                "{} {}",
                                icon::SQUARE_SPLIT_HORIZONTAL,
                                tr("Split")
                            ))
                            .selected(self.panel.split),
                        )
                        .on_hover_text(tr("Before and after side by side; drag the divider"))
                        .clicked()
                {
                    self.panel.split = !self.panel.split;
                    // UX-335: the divider starts in the middle of what the
                    // view shows, not of the picture (zoomed in, that can
                    // be off screen).
                    if self.panel.split {
                        let at = self
                            .docs
                            .get(self.active)
                            .and_then(|d| d.view_center.map(|c| c.x / d.img.w.max(1) as f32));
                        self.panel.split_at = at.unwrap_or(0.5).clamp(0.02, 0.98);
                    }
                }
            });
        }
        ui.separator();
        let offer_brush = std::mem::take(&mut self.offer_brush);
        let mut brush_pressed = false;
        let mut apply_and_cancel = |ui: &mut egui::Ui| {
            let primary =
                egui::Button::new(RichText::new(apply_label).strong().color(Color32::WHITE))
                    .fill(widgets::ACCENT);
            // UX-68: Enter in a number box commits the number; it
            // applies only when no box was being typed in. A box that
            // takes Enter gives up the focus in the same frame, so the
            // last frame's state says whether one was.
            let typing_now = ui.ctx().egui_wants_keyboard_input();
            let id = egui::Id::new("panel-footer-typing");
            let typed_before = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
            ui.data_mut(|d| d.insert_temp(id, typing_now));
            let keys_free = !typing_now && !typed_before;
            if ui.add_enabled(runnable, primary).clicked()
                || (runnable && keys_free && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                result = Some(true);
            }
            if ui.button(tr("Cancel")).clicked() {
                result = Some(false);
            }
            // UX-422: with a painting tool, the operation can become the
            // brush's effect instead of being applied to the picture.
            if offer_brush
                && ui
                    .button(tr("Use for brush"))
                    .on_hover_text(tr("Sets the brush's effect"))
                    .clicked()
            {
                brush_pressed = true;
            }
        };
        // UX-265: when the three buttons do not fit in one row (a longer
        // language), they wrap, Apply first, so it stays in view.
        let pad = ui.spacing().button_padding.x * 2.0 + ui.spacing().item_spacing.x;
        let need = widgets::text_width(ui, tr("Reset"))
            + widgets::text_width(ui, tr("Cancel"))
            + widgets::text_width(ui, apply_label) * 1.1
            + 3.0 * pad
            + if offer_brush {
                widgets::text_width(ui, tr("Use for brush")) + pad
            } else {
                0.0
            };
        let one_row = need <= ui.available_width();
        if one_row {
            ui.horizontal(|ui| {
                if ui
                    .button(tr("Reset"))
                    .on_hover_text(tr("Back to the defaults"))
                    .clicked()
                {
                    reset = true;
                }
                let layout = if phone {
                    egui::Layout::left_to_right(egui::Align::Center)
                } else {
                    egui::Layout::right_to_left(egui::Align::Center)
                };
                ui.with_layout(layout, |ui| apply_and_cancel(ui));
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                apply_and_cancel(ui);
                if ui
                    .button(tr("Reset"))
                    .on_hover_text(tr("Back to the defaults"))
                    .clicked()
                {
                    reset = true;
                }
            });
        }
        self.brush_pressed = brush_pressed;
        (reset, result)
    }

    /// UX-110: in Guide me, the assistant's last answer, while it is the last
    /// thing in the transcript (a new request or any step replaces it): the
    /// panel is open on the Operation tab, the words are on the Assistant's.
    fn guide_note(&self) -> Option<String> {
        #[cfg(not(target_arch = "wasm32"))]
        let (guided, last) = (self.assist.guided, self.assist.lines.last());
        #[cfg(target_arch = "wasm32")]
        let (guided, last) = (self.web_assist.guided, self.web_assist.lines.last());
        if !guided {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        use super::assistant_ui::Line;
        #[cfg(target_arch = "wasm32")]
        use super::web_assist::Line;
        match last {
            // The record's "Nothing was changed." is true but beside the
            // point in Guide me, where the person makes the change.
            Some(Line::Answer(t)) => {
                let words: Vec<&str> = t
                    .lines()
                    .filter(|l| l.trim() != "Nothing was changed.")
                    .collect();
                let words = words.join("\n").trim().to_string();
                (!words.is_empty()).then_some(words)
            }
            _ => None,
        }
    }

    fn operation_panel(&mut self, ui: &mut egui::Ui) {
        // UX-110: what the assistant said when it opened this (Guide me).
        if let Some(note) = self.guide_note() {
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .corner_radius(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(tr("From the assistant")).small().weak());
                    ui.label(note);
                });
            ui.add_space(6.0);
        }
        if !matches!(
            self.dialog,
            Some(Dialog::Op(..)) | Some(Dialog::Catalog(..)) | Some(Dialog::Adjust { .. })
        ) {
            self.panel.comparing = false;
            // UX-333: while an operation runs, its progress is shown here,
            // where its panel was (the menus are unavailable meanwhile), not
            // only in the status bar.
            if let Some(job) = &self.job {
                let title = catalog_ui::title_shown(job.title);
                let mut stop = false;
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.add(egui::Spinner::new().size(36.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{title}…")).strong());
                    ui.label(
                        RichText::new(tr("The menus are unavailable until it is done.")).weak(),
                    );
                    ui.add_space(6.0);
                    if ui
                        .button(tr("Stop"))
                        .on_hover_text(tr("Cancel this and keep the picture as it was"))
                        .clicked()
                    {
                        stop = true;
                    }
                });
                if stop {
                    self.cancel_job();
                }
                return;
            }
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(icon::SLIDERS_HORIZONTAL).size(36.0).weak());
                ui.label(RichText::new(tr("No operation open")).strong());
                ui.label(
                    RichText::new(tr("Choose one from the menus, the Gallery, or search with Ctrl+K. It opens here with a live preview."))
                        .weak(),
                );
            });
            return;
        }
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape)) && !self.popup_was_open;
        match self.dialog.take() {
            Some(Dialog::Op(cmd, mut params)) => {
                let img_size = self
                    .docs
                    .get(self.active)
                    .map_or((640, 480), |d| (d.img.w, d.img.h));
                let mut env = apply::DialogEnv {
                    img_size,
                    choose_pattern: false,
                    others: self
                        .docs
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != self.active)
                        .map(|(i, d)| (i, d.name.clone()))
                        .collect(),
                    use_open: None,
                };
                let paints = self.tools.tool.paints() && cmd.paintable();
                let mut brush = paints && self.for_brush();
                self.panel_for_brush = brush;
                self.offer_brush = paints && !brush;
                let previewing = (apply::has_preview(cmd)
                    || apply::geometry_preview(cmd, self.selection().is_some()))
                    && !brush;
                let close = self.panel_header(
                    ui,
                    cmd.ui_title(),
                    tr(apply::description(cmd)),
                    cmd.needs_image(),
                );
                // Blending is for pixel results, not a new size (UX-54).
                if previewing && apply::has_preview(cmd) {
                    self.mix_row(ui);
                }
                ui.separator();
                apply::dialog_ui(ui, cmd, &mut params, &mut env);
                if let Some(d) = env.use_open.and_then(|i| self.docs.get(i)) {
                    params.pattern = Some(std::sync::Arc::new(d.img.clone()));
                    params.pattern_name = d.name.clone();
                }
                if brush {
                    ui.label(RichText::new(tr("Sets the brush's effect")).weak());
                }
                let label = if brush {
                    tr("Use for brush")
                } else {
                    tr("Apply")
                };
                let (reset, mut result) = self.panel_footer(ui, previewing, true, label);
                if self.take_brush_pressed() {
                    brush = true;
                    result = Some(true);
                }
                if reset {
                    apply::reset(cmd, &mut params, img_size);
                }
                if close || escape {
                    result = Some(false);
                }
                let pattern_missing = matches!(
                    cmd,
                    Cmd::PatternTiled | Cmd::PatternScaled | Cmd::PatternFitted
                ) && params.pattern.is_none();
                match result {
                    Some(true) if pattern_missing => {
                        self.message = Some(tr("Choose a pattern image first.").into());
                        self.dialog = Some(Dialog::Op(cmd, params));
                    }
                    Some(true) => {
                        // Painting ("Use for brush") always closes; it is
                        // outside spec/Panel.agda.
                        let keep = self
                            .panel_after(cmd.title(), &PanelEvent::Apply)
                            .current
                            .is_some()
                            && !brush;
                        self.next_mix = if previewing && !brush {
                            self.panel.mix
                        } else {
                            Mix::default()
                        };
                        self.notify_applied(cmd.title());
                        self.accept_dialog(cmd, params.clone());
                        if keep {
                            self.dialog = Some(Dialog::Op(cmd, params));
                        }
                    }
                    Some(false) => self.close_preview(),
                    None => self.dialog = Some(Dialog::Op(cmd, params)),
                }
                if env.choose_pattern {
                    self.files
                        .request(platform::Purpose::Pattern, crate::i18n::n_("Pattern"));
                }
            }
            Some(Dialog::Catalog(op, mut params)) => {
                // UX-425: Perspective opens (and starts over) with a frame
                // on the picture to drag onto the corners.
                if op.name == "perspective"
                    && params
                        .get("corners")
                        .and_then(serde_json::Value::as_array)
                        .is_none_or(|c| c.is_empty())
                    && let Some(d) = self.docs.get(self.active)
                {
                    params.insert(
                        "corners".into(),
                        super::drags::starting_corners(d.img.w, d.img.h),
                    );
                }
                let images = self.image_choices();
                let previewing = super::previews(op);
                let about = catalog_ui::ui_description(op);
                let title = catalog_ui::titled(op, &params);
                let close = self.panel_header(ui, &title, &about, true);
                // A Look has its own strength; a second slider would overlap
                // it (UX-33).
                if op.reach == Reach::Pixels && op.name != "look" {
                    self.mix_row(ui);
                }
                ui.separator();
                let hist = self.histogram(None);
                // UX-305: the tone and color panels show how the picture sits.
                if super::tone_ui::HISTOGRAM_PANELS.contains(&op.name) {
                    let live = self.preview_histogram();
                    if let Some(h) = live.as_deref().or(hist.as_deref()) {
                        super::tone_ui::panel_histogram(ui, h);
                    }
                }
                if let Some(d) = self.docs.get(self.active) {
                    catalog_ui::set_image_size(ui, (d.img.w, d.img.h));
                }
                // OM-15: what the preview of a model effect shows, or why it
                // has none and what Apply does.
                if !previewing {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(icon::INFO).weak());
                        ui.label(
                            RichText::new(tr(
                                "No live preview: this changes the picture's size or shape with a model. Press Apply; its progress shows here and in the status bar while it works.",
                            ))
                            .weak(),
                        );
                    });
                } else if matches!(op.name, "denoise" | "jpeg_ai")
                    && self.docs.get(self.active).is_some_and(|d| {
                        super::preview_region(op, (0.0, 0.0), d.img.w, d.img.h).is_some()
                    })
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(icon::INFO).weak());
                        ui.label(
                            RichText::new(tr(
                                "The preview shows a square of the picture around the middle of the view, at full size. Pan to check another place; Apply does the whole picture.",
                            ))
                            .weak(),
                        );
                    });
                }
                let runnable = catalog_ui::dialog_ui(ui, op, &mut params, &images, hist.as_deref());
                // UX-154: a Photoshop curves file fills the curve.
                if op.name == "curves" {
                    ui.horizontal(|ui| {
                        if ui.button(tr("Load .acv…")).clicked() {
                            self.files.request(
                                platform::Purpose::Acv,
                                crate::i18n::n_("Photoshop curves file"),
                            );
                        }
                        ui.label(RichText::new(tr("a curves preset from Photoshop")).weak());
                    });
                }
                // UX-167: a Photoshop gradients file fills the gradient.
                if op.name == "gradient_map" {
                    ui.horizontal(|ui| {
                        if ui.button(tr("Load .grd…")).clicked() {
                            self.files.request(
                                platform::Purpose::Grd,
                                crate::i18n::n_("Photoshop gradients file"),
                            );
                        }
                        ui.label(RichText::new(tr("gradients from Photoshop")).weak());
                    });
                    if let Some((file, list)) = &self.grd
                        && list.len() > 1
                    {
                        let mut pick = None;
                        egui::ComboBox::from_label(tr_args(
                            "Gradients in {file}",
                            &[("file", file)],
                        ))
                        .selected_text(tr("Choose a gradient"))
                        .show_ui(ui, |ui| {
                            for (i, g) in list.iter().enumerate() {
                                if ui.selectable_label(false, &g.name).clicked() {
                                    pick = Some(i);
                                }
                            }
                        });
                        if let Some(i) = pick {
                            super::set_gradient(&mut params, &list[i]);
                        }
                    }
                }
                // UX-156: a Photoshop levels file fills the levels.
                if op.name == "levels" {
                    ui.horizontal(|ui| {
                        if ui.button(tr("Load .alv…")).clicked() {
                            self.files.request(
                                platform::Purpose::Alv,
                                crate::i18n::n_("Photoshop levels file"),
                            );
                        }
                        ui.label(RichText::new(tr("a levels preset from Photoshop")).weak());
                    });
                }
                if op.name == "color_lookup" {
                    let n = params.get("size").and_then(Value::as_u64);
                    let loaded = params
                        .get("table")
                        .and_then(Value::as_array)
                        .is_some_and(|t| !t.is_empty());
                    // UX-331: a table that comes with Pixtorium is chosen.
                    let preset = params
                        .get("preset")
                        .and_then(Value::as_str)
                        .is_some_and(|p| p != "none");
                    ui.horizontal(|ui| {
                        if ui.button(tr("Load .cube…")).clicked() {
                            self.files.request(
                                platform::Purpose::Cube,
                                crate::i18n::n_("Color lookup table"),
                            );
                        }
                        let said = match n {
                            _ if preset => String::new(),
                            Some(n) if loaded => tr_args(
                                "{name} ({n}³ colors)",
                                &[("name", &self.cube_name), ("n", &n)],
                            ),
                            _ => tr("No table loaded: nothing changes").into(),
                        };
                        ui.label(RichText::new(said).weak());
                    });
                }
                // UX-124: what a big enlargement costs.
                if op.name == "upscale"
                    && let Some(note) = upscale_note(params.get("factor").and_then(Value::as_i64))
                {
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr(note)).weak());
                }
                if super::drags::on_canvas(op.name) {
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr(drag_hint(op.name))).weak());
                    // UX-330: the size of what a click or a stroke heals is
                    // the Spot healing tool's.
                    // UX-332: Red eye looks for the pupil within a circle of
                    // its own size around each click.
                    // The local control points have an area of their own size.
                    if matches!(op.name, "red_eye" | "control_points") {
                        ui.horizontal(|ui| {
                            let name = ui.label(tr("Size"));
                            ui.add(
                                egui::Slider::new(&mut self.red_eye_size, 6..=300)
                                    .logarithmic(true)
                                    .suffix(tr(" px")),
                            )
                            .labelled_by(name.id);
                        });
                    }
                    if op.name == "heal" {
                        ui.horizontal(|ui| {
                            let name = ui.label(tr("Size"));
                            let before = self.tools.heal_size;
                            ui.add(
                                egui::Slider::new(&mut self.tools.heal_size, 2..=400)
                                    .logarithmic(true)
                                    .suffix(tr(" px")),
                            )
                            .labelled_by(name.id);
                            self.tools.heal_user |= self.tools.heal_size != before;
                        });
                    }
                    ui.horizontal(|ui| {
                        // UX-425: Perspective's corners start over with Clear.
                        if op.name != "perspective" && ui.button(tr("Undo last")).clicked() {
                            if matches!(op.name, "heal" | "red_eye" | "control_points") {
                                super::drags::undo_heal(&mut params, &mut self.heal_groups);
                            } else {
                                super::drags::undo_drag(op.name, &mut params);
                            }
                        }
                        if ui.button(tr("Clear")).clicked() {
                            params = catalog_ui::defaults(op);
                            self.heal_groups.clear();
                        }
                    });
                }
                // C-6: with the Brush tool, a pixel operation that needs no
                // other image becomes the brush's effect.
                // G-4: where the corners will be filled, and how to get the
                // picture model's fill.
                if op.name == "straighten"
                    && params.get("corners").and_then(|v| v.as_str()) == Some("fill_in")
                {
                    let note = tr(fill_in_note(
                        self.tools.model.can_generate(),
                        cfg!(target_arch = "wasm32"),
                    ));
                    ui.label(RichText::new(note).weak());
                }
                let mut brush = self.brushable(op, &params);
                self.panel_for_brush = brush;
                self.offer_brush = !brush && self.can_paint(op, &params);
                if brush {
                    ui.label(RichText::new(tr("Sets the brush's effect")).weak());
                }
                let label = if brush {
                    tr("Use for brush")
                } else {
                    tr("Apply")
                };
                let (reset, mut result) = self.panel_footer(ui, previewing, runnable, label);
                if self.take_brush_pressed() {
                    brush = true;
                    result = Some(true);
                }
                // UX-259: its model has just been downloaded.
                if std::mem::take(&mut self.apply_now) && runnable && !brush {
                    result = Some(true);
                }
                // UX-175: why the last Apply failed, until the settings
                // change or the panel closes.
                if let Some((name, p, e)) = &self.panel_error
                    && *name == op.name
                    && *p == params
                {
                    let r = ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, e));
                }
                if reset {
                    params = catalog_ui::defaults(op);
                }
                if close || escape {
                    result = Some(false);
                }
                match result {
                    Some(true) if brush => {
                        // Painting ("Use for brush") closes, as for the
                        // classic commands; outside spec/Panel.agda.
                        self.set_brush_op(op, params);
                        self.preview = Preview::default();
                    }
                    Some(true) => {
                        self.next_mix = if previewing {
                            self.panel.mix
                        } else {
                            Mix::default()
                        };
                        // UX-175: a failed Apply keeps the panel open
                        // (spec/Panel.agda, apply-failed) and shows why in
                        // it; "Applied" only when it did not fail.
                        let said = self.message.take();
                        #[cfg(not(target_arch = "wasm32"))]
                        let offered_before = self.model_download.is_some();
                        if self.corners_by_model(op, &params) {
                            self.straighten_for_model(op, params.clone());
                        } else {
                            self.accept_catalog(op, params.clone());
                        }
                        // UX-259: its model is being offered for download:
                        // nothing was applied yet; the panel stays, and
                        // Apply is pressed again once the model is here.
                        #[cfg(not(target_arch = "wasm32"))]
                        if !offered_before && let Some(dl) = &mut self.model_download {
                            dl.then = Some(super::ai_ui::AfterDownload::Panel(op, params.clone()));
                            self.message = said;
                            self.dialog = Some(Dialog::Catalog(op, params));
                            return;
                        }
                        let failed = self.message.take();
                        let event = if failed.is_some() {
                            PanelEvent::ApplyFailed
                        } else {
                            PanelEvent::Apply
                        };
                        let keep = self.panel_after(op.title, &event).current.is_some();
                        // It may still be running: if it fails, the panel
                        // comes back with the reason.
                        if failed.is_none()
                            && !keep
                            && let Some(j) = &mut self.job
                        {
                            j.reopen = Some((op, params.clone()));
                        }
                        match failed {
                            Some(e) => self.panel_error = Some((op.name, params.clone(), e)),
                            None => {
                                self.message = said;
                                self.notify_applied(op.title);
                            }
                        }
                        if keep {
                            self.dialog = Some(Dialog::Catalog(op, params));
                        }
                    }
                    Some(false) => self.close_preview(),
                    None => self.dialog = Some(Dialog::Catalog(op, params)),
                }
            }
            Some(Dialog::Adjust {
                layer,
                op,
                params,
                original,
            }) => self.adjustment_panel(ui, layer, op, params, original, escape),
            other => self.dialog = other,
        }
        if self.dialog.is_none() {
            self.panel.comparing = false;
        }
    }

    fn gallery_panel(&mut self, ui: &mut egui::Ui) {
        let ops = gallery_ops();
        let Some(d) = self.docs.get(self.active) else {
            ui.label(RichText::new(tr("Open an image to see the effects on it.")).weak());
            return;
        };
        if self.gallery.doc != d.id
            || self.gallery.version != d.version
            || self.gallery.thumbs.len() != ops.len()
        {
            self.gallery = Gallery {
                doc: d.id,
                version: d.version,
                thumbs: vec![None; ops.len()],
                rx: Some(start_gallery(
                    crate::engine::thumbnail(&d.img, THUMB),
                    ops.clone(),
                )),
            };
        }
        if let Some(rx) = &self.gallery.rx {
            for (i, img) in rx.try_iter() {
                let raw: Vec<u8> = img.px.iter().flatten().copied().collect();
                let ci = egui::ColorImage::from_rgb([img.w, img.h], &raw);
                self.gallery.thumbs[i] = Some(ui.ctx().load_texture(
                    format!("gallery{i}"),
                    ci,
                    TextureOptions::LINEAR,
                ));
            }
            if self.gallery.thumbs.iter().any(Option::is_none) {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(60));
            }
        }
        self.looks_section(ui);
        ui.label(RichText::new(tr("Effects")).strong());
        ui.label(
            RichText::new(tr(
                "Every effect on your image, with its defaults. Click one to adjust and apply it.",
            ))
            .weak(),
        );
        ui.add_space(6.0);
        let mut chosen = None;
        let w = ((ui.available_width() - 8.0) / 2.0).floor().max(40.0);
        egui::Grid::new("gallery")
            .num_columns(2)
            .spacing([8.0, 8.0])
            .show(ui, |ui| {
                for (i, op) in ops.iter().enumerate() {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        // The tile is exactly its column: a button's padding
                        // would widen the grid past the panel.
                        ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                        let resp = match &self.gallery.thumbs[i] {
                            Some(t) => {
                                let s = t.size_vec2();
                                let size = s * (w / s.x).min(100.0 / s.y);
                                ui.add(
                                    egui::Button::image(
                                        egui::Image::new(t).fit_to_exact_size(size).alt_text(
                                            crate::i18n::tr_args(
                                                "{title} preview",
                                                &[("title", &catalog_ui::ui_title(op))],
                                            ),
                                        ),
                                    )
                                    .frame(false),
                                )
                            }
                            None => {
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(w, 80.0), egui::Sense::click());
                                ui.painter()
                                    .rect_filled(r, 6.0, ui.visuals().faint_bg_color);
                                ui.put(r, egui::Spinner::new());
                                resp
                            }
                        };
                        let resp = resp.on_hover_text(catalog_ui::ui_description(op));
                        // The name is part of the tile: clicking it opens too.
                        let name = ui.add(
                            egui::Label::new(RichText::new(catalog_ui::ui_title(op)).small())
                                .sense(egui::Sense::click()),
                        );
                        if resp.clicked() || name.clicked() {
                            chosen = Some(*op);
                        }
                    });
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        if let Some(op) = chosen {
            self.open_catalog(op);
            self.panel.tab = DockTab::Operation;
        }
    }

    fn history_panel(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.docs.get_mut(self.active) else {
            ui.label(RichText::new(tr("No image open.")).weak());
            return;
        };
        let done = d.history();
        let undone = d.redo_history();
        ui.label(
            RichText::new(tr(
                "Click a step to go back to it; steps after it can be redone.",
            ))
            .weak(),
        );
        ui.add_space(6.0);
        let mut target: Option<isize> = None; // steps to move: negative = undo
        let n = done.len() as isize;
        let row = |ui: &mut egui::Ui, text: &str, current: bool, future: bool| {
            let mut t = RichText::new(text);
            if current {
                t = t.strong().color(ui.visuals().hyperlink_color);
            } else if future {
                t = t.weak();
            }
            ui.selectable_label(current, t).clicked()
        };
        if row(
            ui,
            &format!("{} {}", icon::IMAGES, tr("Original")),
            done.is_empty(),
            false,
        ) {
            target = Some(-n);
        }
        for (i, l) in done.iter().enumerate() {
            if row(
                ui,
                &catalog_ui::history_shown(l),
                i as isize == n - 1,
                false,
            ) {
                target = Some(i as isize + 1 - n);
            }
        }
        for (j, l) in undone.iter().enumerate() {
            if row(ui, &catalog_ui::history_shown(l), false, true) {
                target = Some(j as isize + 1);
            }
        }
        if let Some(t) = target {
            // M-9: a jump in History cancels an open transform, as Undo does.
            self.transform_close(false);
            let Some(d) = self.docs.get_mut(self.active) else {
                return;
            };
            for _ in 0..t.unsigned_abs() {
                if t < 0 {
                    d.undo();
                } else {
                    d.redo();
                }
            }
        }
    }

    /// The second view: the same image, its own zoom (Add View). It
    /// always shows the image as it is, so with a preview open it is the
    /// "before" beside the canvas's "after".
    pub(super) fn second_view(&mut self, ui: &mut egui::Ui) {
        let Some(zoom) = self.split else { return };
        let ctx = ui.ctx().clone();
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let mut z = zoom;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Second view")).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // UX-5: icon-only buttons carry their names.
                if widgets::named(ui.button(icon::X), tr("Close the second view"))
                    .on_hover_text(tr("Close the second view"))
                    .clicked()
                {
                    z = 0.0;
                }
                if widgets::named(
                    ui.button(icon::MAGNIFYING_GLASS_PLUS),
                    tr("Zoom in (second view)"),
                )
                .on_hover_text(tr("Zoom in"))
                .clicked()
                {
                    z = (z * 2.0).min(32.0);
                }
                ui.label(format!("{:.0}%", z * 100.0));
                if widgets::named(
                    ui.button(icon::MAGNIFYING_GLASS_MINUS),
                    tr("Zoom out (second view)"),
                )
                .on_hover_text(tr("Zoom out"))
                .clicked()
                {
                    z = (z / 2.0).max(1.0 / 32.0);
                }
            });
        });
        ui.label(RichText::new(tr(SECOND_VIEW_HINT)).weak().small());
        // Its own reduction for its own zoom, not the main view's.
        let tex = d.second_texture(&ctx, z.max(1.0 / 32.0));
        let size = vec2(d.img.w as f32, d.img.h as f32) * z.max(1.0 / 32.0);
        let mut area = egui::ScrollArea::both()
            .id_salt("second-view")
            .auto_shrink(false);
        if self.second_fresh {
            // UX-99: open where the main view is looking, not at the
            // picture's top-left corner.
            self.second_fresh = false;
            if let Some(c) = d.view_center {
                area = area.scroll_offset(second_view_offset(c, z, ui.available_size()));
            }
        }
        area.show(ui, |ui| {
            ui.add(egui::Image::new((tex, size)));
        });
        self.split = (z > 0.0).then_some(z);
    }

    /// The command palette, over everything.
    pub(super) fn command_palette(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.palette.take() else {
            return;
        };
        let all: Vec<Entry> = if p.brush {
            entries()
                .into_iter()
                .filter(|e| match e {
                    Entry::Cmd(_, c, _) => c.paintable(),
                    Entry::Op(op) => catalog_ui::paints(op),
                    _ => false,
                })
                .collect()
        } else {
            entries()
        };
        let hits = search(&all, &p.query);
        let mut run = None;
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let screen = ctx.content_rect();
        let width = 520.0_f32.min(screen.width() - 32.0).max(120.0);
        egui::Area::new(egui::Id::new("command-palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(
                screen.center().x - width / 2.0,
                screen.top() + 70.0,
            ))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        // Typed before the field has the keyboard (just after
                        // Ctrl+K): kept, not lost or taken as tool keys.
                        let id = ui.make_persistent_id("palette-query");
                        if !ui.memory(|m| m.has_focus(id)) {
                            ui.input(|i| {
                                for e in &i.events {
                                    if let egui::Event::Text(t) = e {
                                        p.query.push_str(t);
                                        p.selected = 0;
                                    }
                                }
                            });
                        }
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut p.query)
                                .id(id)
                                .hint_text(if p.brush {
                                    format!(
                                        "{} What should the brush paint with?",
                                        icon::PAINT_BRUSH
                                    )
                                } else {
                                    format!(
                                        "{} Search operations and commands…",
                                        icon::MAGNIFYING_GLASS_PLUS
                                    )
                                })
                                .desired_width(width),
                        );
                        // Typing goes here; asked for over a few frames, as a
                        // menu or button closing meanwhile can keep the focus.
                        if p.focused < 3 {
                            edit.request_focus();
                            p.focused += 1;
                        }
                        if edit.changed() {
                            p.selected = 0;
                        }
                        let (up, down, enter) = ui.input(|i| {
                            (
                                i.key_pressed(egui::Key::ArrowUp),
                                i.key_pressed(egui::Key::ArrowDown),
                                i.key_pressed(egui::Key::Enter),
                            )
                        });
                        if down && p.selected + 1 < hits.len() {
                            p.selected += 1;
                        }
                        if up {
                            p.selected = p.selected.saturating_sub(1);
                        }
                        if enter && !hits.is_empty() {
                            run = Some(hits[p.selected.min(hits.len() - 1)].clone());
                        }
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .max_height(360.0)
                            .show(ui, |ui| {
                                for (i, e) in hits.iter().enumerate().take(60) {
                                    let sel = i == p.selected;
                                    ui.horizontal(|ui| {
                                        let r = ui.selectable_label(sel, e.label());
                                        if sel {
                                            r.scroll_to_me(None);
                                        }
                                        if r.clicked() {
                                            run = Some(e.clone());
                                        }
                                        if let Entry::Cmd(_, _, Some(k))
                                        | Entry::Layer(_, _, Some(k), _) = e
                                            && let Some(k) = key_hint(k)
                                        {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(RichText::new(k).weak().small());
                                                },
                                            );
                                        }
                                    });
                                }
                                if hits.is_empty() {
                                    ui.label(RichText::new(tr("Nothing matches.")).weak());
                                }
                            });
                    });
            });
        if run.is_some() {
            close = true;
        }
        let p_brush = p.brush;
        if !close {
            self.palette = Some(p);
        }
        // UX-422: what the brush's own search chose is for the brush.
        self.brush_next = p_brush && run.is_some();
        match run {
            Some(Entry::Cmd(_, cmd, _)) => self.invoke(cmd, ctx),
            Some(Entry::Variant(op, v)) => {
                if !self.docs.is_empty() {
                    catalog_ui::pick_variant(ctx, op, v);
                    self.open_catalog(op);
                    self.panel.tab = DockTab::Operation;
                    self.panel.visible = true;
                }
            }
            Some(Entry::Op(op)) => {
                if !self.docs.is_empty() {
                    self.open_catalog(op);
                    self.panel.tab = DockTab::Operation;
                    self.panel.visible = true;
                }
            }
            Some(Entry::SecondView) => {
                self.second_fresh = self.split.is_none();
                self.split = Some(self.split.unwrap_or(0.5));
            }
            Some(Entry::Gallery) => {
                self.panel.tab = DockTab::Gallery;
                self.panel.visible = true;
            }
            Some(Entry::Layers) => {
                self.panel.tab = DockTab::Layers;
                self.panel.visible = true;
            }
            Some(Entry::History) => {
                self.panel.tab = DockTab::History;
                self.panel.visible = true;
            }
            Some(Entry::Action(_, act)) => self.run_action(act),
            Some(Entry::Tool(t)) => self.tools.tool = t,
            Some(Entry::Layer(_, c, ..)) => {
                if !self.docs.is_empty() && self.job.is_none() {
                    self.layer_cmd(c);
                    self.panel.tab = DockTab::Layers;
                    self.panel.visible = true;
                }
            }
            Some(Entry::Interface(step)) => super::change_interface(ctx, step),
            #[cfg(not(target_arch = "wasm32"))]
            Some(Entry::RemoveBackground) => {
                if catalog::web_view() {
                    self.show_desktop_teaser(Some("remove_background"));
                } else if !self.docs.is_empty() {
                    self.remove_background();
                }
            }
            // UX-188, UX-327: said, with what the desktop app does, rather
            // than nothing happening.
            #[cfg(target_arch = "wasm32")]
            Some(Entry::RemoveBackground) => self.show_desktop_teaser(Some("remove_background")),
            None => {}
        }
    }
}

/// A note over the canvas while it shows a preview, so an unapplied
/// effect is never mistaken for the image.
/// UX-127: the preview pill's words; in a picture pane narrower than 520
/// points the instruction is left out, so the pill does not run over the
/// toolbar and the panel beside it.
pub fn banner_text(glyph: &str, title: &str, how: &str, pane_width: f32) -> String {
    use crate::i18n::tr_args;
    if pane_width < 520.0 && how != tr("updating…") {
        tr_args(
            "{glyph} Preview: {title}",
            &[("glyph", &glyph), ("title", &title)],
        )
    } else {
        tr_args(
            "{glyph} Preview: {title} — {how}",
            &[("glyph", &glyph), ("title", &title), ("how", &how)],
        )
    }
}

/// Where the preview banner is painted: over the picture (the panels'
/// Background), under menus and popups (Foreground: on it, the banner
/// covered an open menu).
pub fn banner_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Middle, egui::Id::new("preview-banner"))
}

pub fn preview_banner(ui: &mut egui::Ui, title: &str, how: &str, updating: bool) {
    let r = ui.max_rect();
    let pos = egui::pos2(r.center().x, r.top() + 46.0);
    let glyph = if updating {
        icon::HOURGLASS_MEDIUM
    } else {
        icon::EYE
    };
    let text = banner_text(glyph, title, how, r.width());
    let painter = ui.ctx().layer_painter(banner_layer());
    let galley = painter.layout(
        text,
        egui::FontId::proportional(13.0),
        Color32::WHITE,
        (r.width() - 24.0).max(60.0),
    );
    let bg = egui::Rect::from_center_size(pos, galley.size() + vec2(20.0, 10.0));
    painter.rect_filled(bg, 12.0, widgets::ACCENT.gamma_multiply(0.92));
    painter.galley(bg.min + vec2(10.0, 5.0), galley, Color32::WHITE);
}

/// Effects worth showing in the gallery: their defaults change the image
/// (no point lists or drags needed).
fn gallery_ops() -> Vec<&'static Operation> {
    catalog_ui::ops_in(GALLERY_GROUPS)
        .into_iter()
        .filter(|o| {
            !o.params
                .iter()
                .any(|p| matches!(p.kind, catalog::Kind::Points { .. } | catalog::Kind::Image))
                && !matches!(o.name, "rubber" | "distort")
        })
        .collect()
}

/// Computes the gallery's thumbnails, sending each as it is done.
fn start_gallery(base: Image, ops: Vec<&'static Operation>) -> Receiver<(usize, Image)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let work = move || {
        let params = Map::<String, Value>::new();
        for (i, op) in ops.iter().enumerate() {
            let out = catalog::run(op, &params, &base, None, &catalog::Images::new())
                .unwrap_or_else(|_| base.clone());
            if tx.send((i, out)).is_err() {
                return;
            }
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(work);
    #[cfg(target_arch = "wasm32")]
    work();
    rx
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_panels_brief_is_its_first_sentence() {
        assert_eq!(
            about_brief("Make it lighter. Drag Exposure right to brighten."),
            "Make it lighter."
        );
        // No full stop within reach: cut at 110 characters, marked.
        let long = "word ".repeat(60);
        let b = about_brief(&long);
        assert!(b.chars().count() <= 111 && b.ends_with('…'), "{b}");
        // A short text is its own brief.
        assert_eq!(about_brief("Short."), "Short.");
    }

    use super::*;

    /// The preview banner lies under menus and popups.
    #[test]
    fn the_preview_banner_is_under_menus() {
        assert!(banner_layer().order < egui::Order::Foreground);
        assert!(banner_layer().order > egui::Order::Background);
    }

    /// Rubber is found once, as Effects › Warp & liquify › Rubber.
    #[test]
    fn rubber_is_found_once() {
        let all = entries();
        let rubber: Vec<String> = search(&all, "rubber")
            .iter()
            .map(Entry::label)
            .filter(|l| l.ends_with("› Rubber"))
            .collect();
        assert_eq!(
            rubber,
            vec!["Effects › Warp & liquify › Rubber".to_string()]
        );
    }

    #[test]
    fn palette_finds_by_name_and_description() {
        let all = entries();
        let hits = search(&all, "oil");
        assert!(matches!(hits.first(), Some(Entry::Op(o)) if o.name == "oil_paint"));
        let hits = search(&all, "sepia");
        assert!(
            hits.iter()
                .any(|e| matches!(e, Entry::Op(o) if o.name == "colorize"))
        );
        assert!(!search(&all, "save").is_empty());
    }

    /// "levels" puts the Levels panel first, not the one-click Auto
    /// levels that also has the word (Enter runs the first hit).
    #[test]
    fn an_exact_name_ranks_above_a_one_click_command_with_the_word() {
        let all = entries();
        for (typed, name) in [("levels", "› Levels"), ("Curves", "› Curves")] {
            let first = search(&all, typed).first().map(Entry::label);
            assert!(
                first
                    .as_deref()
                    .is_some_and(|l| l.trim_end_matches('…').ends_with(name)),
                "{typed}: {first:?}"
            );
        }
    }

    /// UX-124: the note comes from 3 times up, not at 2.
    #[test]
    fn a_big_enlargement_says_what_it_costs() {
        assert!(upscale_note(Some(2)).is_none());
        assert!(upscale_note(None).is_none());
        assert!(
            upscale_note(Some(4))
                .unwrap()
                .contains("2 times looks most natural")
        );
        assert!(upscale_note(Some(3)).is_some());
    }

    /// UX-126: the hint never runs under the pixel readout: what the right
    /// side keeps is more than its widest content at any width.
    #[test]
    fn the_status_hint_leaves_room_for_the_readout() {
        assert!(super::super::status_reserved(true) >= 380.0);
        assert!(super::super::status_reserved(false) < super::super::status_reserved(true));
    }

    /// UX-127: a narrow picture pane gets the short pill.
    #[test]
    fn a_narrow_pane_gets_the_short_preview_pill() {
        let long = banner_text(
            "*",
            "Stroke selection",
            "Apply or Cancel in the panel",
            900.0,
        );
        assert!(long.ends_with("Apply or Cancel in the panel"), "{long}");
        let short = banner_text(
            "*",
            "Stroke selection",
            "Apply or Cancel in the panel",
            380.0,
        );
        assert_eq!(short, "* Preview: Stroke selection");
        let busy = banner_text("*", "Blur", "updating…", 380.0);
        assert!(busy.ends_with("updating…"), "{busy}");
    }

    /// UX-133: the agent label asks for frames only while it shows.
    #[test]
    fn the_agent_label_stops_asking_for_frames_once_faded() {
        use super::super::agent_repaint_after;
        let a = ("Opened a.png".to_string(), 100.0);
        assert_eq!(agent_repaint_after(None, 100.0), None);
        assert_eq!(agent_repaint_after(Some(&a), 101.0), Some(0.5));
        let near = agent_repaint_after(Some(&a), 103.8).unwrap();
        assert!(near > 0.0 && near < 0.3, "{near}");
        assert_eq!(agent_repaint_after(Some(&a), 104.5), None, "faded: silence");
    }

    /// UX-130: the title is sent once, and again only when it changes.
    #[test]
    fn the_title_is_sent_only_when_it_changes() {
        use super::super::title_change;
        assert_eq!(title_change(None, "Pixtorium"), Some("Pixtorium".into()));
        assert_eq!(title_change(Some("Pixtorium"), "Pixtorium"), None);
        assert_eq!(
            title_change(Some("Pixtorium"), "Pixtorium — a.png"),
            Some("Pixtorium — a.png".into())
        );
    }

    /// UX-112: a phone's status bar keeps only the zoom.
    #[test]
    fn a_phone_status_bar_is_narrow() {
        assert!(!super::super::status_is_wide(390.0));
        assert!(super::super::status_is_wide(1280.0));
    }

    /// UX-58: people's words find the command, ranked first.
    #[test]
    fn palette_knows_peoples_words() {
        let all = entries();
        let first = |q: &str| search(&all, q).first().map(Entry::label);
        assert!(
            matches!(
                first("brighter").as_deref(),
                Some("Adjust › Light" | "Adjust › Brightness / contrast (basic)…")
            ),
            "{:?}",
            first("brighter")
        );
        assert_eq!(first("darker").as_deref(), Some("Adjust › Light"));
        // UX-88: the second round of words, and filler words.
        let finds = |q: &str, want: &str| {
            let hits: Vec<String> = search(&all, q).iter().take(3).map(Entry::label).collect();
            assert!(
                hits.iter().any(|h| h.contains(want)),
                "{q:?} found {hits:?}"
            );
        };
        finds("mirror", "Flip horizontal");
        finds("rotate 90", "Rotate");
        finds("make smaller", "Size");
        finds("make it smaller", "Size");
        finds("pixelate", "Pixelate");
        finds("sketch", "Hand drawing");
        finds("stained glass", "Vitrage");
        finds("terrain", "Mountains");
        finds("ocean", "Water");
        finds("lawn", "Grass");
        finds("woods", "Forest");
        finds("milky way", "Landscape");
        finds("desert", "Sand dunes");
        finds("cartoon", "Posterize");
        finds("erase", "Remove object");
        finds("add text", "Text");
        finds("export", "Export");
        finds("save as jpg", "Save As");
        finds("save jpg", "Export");
        finds("frame", "Add border");
        finds("outline", "Stroke selection");
        finds("draw a circle", "Stroke selection");
        finds("add a border", "Add border");
        assert_eq!(first("smaller").as_deref(), Some("Image › Size…"));
        assert_eq!(
            first("black white").as_deref(),
            Some("Adjust › Black & white")
        );
        assert!(
            matches!(
                first("vintage").as_deref(),
                Some("Adjust › Look" | "Adjust › Monochrome")
            ),
            "{:?}",
            first("vintage")
        );
        assert!(
            search(&all, "sharper")
                .iter()
                .any(|e| matches!(e, Entry::Op(o) if o.name == "unsharp_mask"))
        );
        assert!(
            search(&all, "old photo")
                .iter()
                .any(|e| matches!(e, Entry::Op(o) if o.name == "colorize"))
        );
        let first = |q: &str| search(&all, q).first().map(Entry::label);
        assert_eq!(first("resize").as_deref(), Some("Image › Size…"));
        assert_eq!(
            first("denoise").as_deref(),
            Some("Filters › Noise & artifacts › Reduce noise › Edge preserving")
        );
        assert_eq!(
            first("black and white").as_deref(),
            Some("Adjust › Black & white")
        );
        assert_eq!(
            first("grayscale").as_deref(),
            Some("Adjust › Black & white")
        );
        assert_eq!(first("text").as_deref(), Some("Tools › Text tool"));
        // UX-251.
        for q in ["generative fill", "fill with AI", "inpaint"] {
            assert_eq!(
                first(q).as_deref(),
                Some("Edit › Fill › Generative fill…"),
                "{q}"
            );
        }
        for q in ["outpaint", "uncrop", "generative expand"] {
            assert_eq!(
                first(q).as_deref(),
                Some("Image › Smart resize › Generative expand…"),
                "{q}"
            );
        }
        for q in ["text to image", "imagine"] {
            assert_eq!(
                first(q).as_deref(),
                Some("File › New › New from a description…"),
                "{q}"
            );
        }
        // the command named exactly so (UX-205); cutting out a
        // subject is Remove background.
        assert_eq!(
            first("cutout").as_deref(),
            Some("Effects › Flat & graphic › Cutout")
        );
        #[cfg(not(target_arch = "wasm32"))]
        assert_eq!(
            first("cut out subject").as_deref(),
            Some("Layer › Remove background")
        );
        let sharpen = search(&all, "sharpen");
        assert!(
            matches!(sharpen.first(), Some(Entry::Op(o)) if o.name == "unsharp_mask" || o.name == "smartsharp"),
            "{:?}",
            sharpen.first().map(Entry::label)
        );
        assert!(
            search(&all, "crop")
                .iter()
                .any(|e| matches!(e, Entry::Tool(Tool::Crop)))
        );
    }
}

#[cfg(test)]
mod second_view_tests {
    use super::*;

    /// UX-99: the second view opens on what the main view shows.
    #[test]
    fn the_second_view_opens_on_the_middle_of_the_main_view() {
        let off = second_view_offset(egui::pos2(1000.0, 600.0), 0.5, vec2(360.0, 400.0));
        assert_eq!((off.x, off.y), (500.0 - 180.0, 300.0 - 200.0));
        let corner = second_view_offset(egui::pos2(10.0, 10.0), 0.5, vec2(360.0, 400.0));
        assert_eq!((corner.x, corner.y), (0.0, 0.0), "never before the corner");
    }
}

impl App {
    /// UX-289: what the command search does for a menu item that is no command.
    fn run_action(&mut self, act: Act) {
        let has_doc = !self.docs.is_empty();
        match act {
            #[cfg(not(target_arch = "wasm32"))]
            Act::Batch => self.batch = Some(super::batch::Dialog::default()),
            Act::NewLayout => self.open_layout(),
            Act::Reflow => self.open_reflow(),
            #[cfg(not(target_arch = "wasm32"))]
            Act::Passport => self.open_passport(),
            Act::Marketplace if has_doc => {
                self.marketplace = Some(super::marketplace_ui::Dialog::default())
            }
            #[cfg(not(target_arch = "wasm32"))]
            Act::Platforms if has_doc => self.platforms = Some(super::platforms::Dialog::default()),
            #[cfg(not(target_arch = "wasm32"))]
            Act::SelectPart(part) if has_doc => {
                self.select_part(part, crate::engine::Combine::Replace)
            }
            #[cfg(not(target_arch = "wasm32"))]
            Act::SelectText if has_doc => self.select_text(crate::engine::Combine::Replace),
            #[cfg(not(target_arch = "wasm32"))]
            Act::SelectFaces if has_doc => self.select_faces(crate::engine::Combine::Replace),
            #[cfg(not(target_arch = "wasm32"))]
            Act::SelectWords if has_doc => {
                self.dialog = Some(super::Dialog::SelectWords(String::new()));
            }
            Act::TakeSnapshot if has_doc => self.snapshot_name = Some("Snapshot".into()),
            Act::SaveSelection => {
                let has_sel = self
                    .docs
                    .get(self.active)
                    .is_some_and(|d| d.selection.is_some());
                if has_sel {
                    let n = self
                        .docs
                        .get(self.active)
                        .map_or(0, |d| d.saved_selections.len())
                        + 1;
                    self.dialog = Some(super::Dialog::SaveSelection(format!("Selection {n}")));
                } else {
                    self.message = Some(tr("Select an area first.").into());
                }
            }
            Act::AddGuide if has_doc => {
                self.dialog = Some(super::Dialog::AddGuide(true, String::new()));
            }
            Act::ClearGuides => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.guides.clear();
                }
            }
            Act::Rulers => self.tools.rulers = !self.tools.rulers,
            Act::Clipping => self.tools.clipping = !self.tools.clipping,
            Act::Snap => self.tools.snap = !self.tools.snap,
            Act::OperationPanel => self.panel.visible = !self.panel.visible,
            Act::AddGuide => {}
            #[cfg(not(target_arch = "wasm32"))]
            Act::SelectWords
            | Act::SelectPart(_)
            | Act::SelectText
            | Act::SelectFaces
            | Act::Platforms => self.message = Some(tr("Open a picture first.").into()),
            Act::Marketplace | Act::TakeSnapshot => {
                self.message = Some(tr("Open a picture first.").into())
            }
        }
    }
}

/// G-7: what the note under Straighten's Fill in says: who fills the
/// corners on Apply; the web editor has no fill of its own.
pub fn fill_in_note(picture_model: bool, web: bool) -> &'static str {
    match (picture_model, web) {
        (true, _) => n_("The corners are filled by the picture model when you Apply."),
        (false, false) => n_(
            "The corners are filled on this computer when you Apply, which can take a minute. For generative fill, set up a picture model under Pictures in the Assistant panel.",
        ),
        (false, true) => n_(
            "In the web editor the corners are filled by a picture model: set one up under Pictures in the Assistant panel, or use the desktop app.",
        ),
    }
}

#[cfg(test)]
mod fill_in_note_tests {
    use super::*;

    /// G-7: the web editor does not promise a fill it cannot make.
    #[test]
    fn the_note_says_who_fills_the_corners() {
        assert!(fill_in_note(true, true).contains("picture model when you Apply"));
        assert!(fill_in_note(false, false).contains("on this computer"));
        let web = fill_in_note(false, true);
        assert!(web.contains("web editor") && !web.contains("on this computer"));
    }
}

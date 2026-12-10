//! Bridge between commands and the classic operations
//! (`crate::ops`): parameters, the parameter dialogs, and execution.

use crate::i18n::{n_, tr, tr_args};
use std::sync::Arc;

use eframe::egui::{self, Color32};

use super::commands::Cmd;
use super::widgets;
use crate::core::{Image, LcgRand, Mask, Rect, Rgb};
use crate::ops::fill::{Fluctuation, GradientKind, RadialShape};
use crate::ops::filters::FilterSize;
use crate::ops::transform::{DEFORM_PARAM_MAX, Fragment, MirrorKind};
use crate::ops::tune::{ColorMap, Linear};
use crate::ops::{effects, fill, filters, transform, tune};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteLogic {
    Replace,
    BlackTransparent,
    WhiteTransparent,
}

/// Parameters of every operation, kept between invocations (some dialogs
/// reset theirs when they open — see `prepare`).
#[derive(Clone)]
pub struct OpParams {
    /// The current ("system") color: plain fill, emboss, background.
    pub color: Rgb,
    pub filter: FilterSize,
    /// Keep the filter window square.
    pub square_filter: bool,
    /// TV dialog in user terms: contrast −50..50, brightness and color −255..255.
    pub tv: (i32, i32, i32),
    pub linear: ColorMap,
    pub gamma: f64,
    pub gamma_rgb: [bool; 3],
    pub fluct: Fluctuation,
    pub grad: (Rgb, Rgb),
    pub pattern: Option<Arc<Image>>,
    pub pattern_name: String,
    pub mirror: MirrorKind,
    pub distortion: u32,
    pub dsize: u32,
    pub angle: f64,
    pub new_size: (usize, usize),
    pub keep_aspect: bool,
    pub paste_logic: PasteLogic,
    pub paste_level: u8,
    pub font: usize,
    pub font_px: f32,
    /// The size was chosen by the user (kept in the settings); until then
    /// new text suits the image (UX-14).
    pub font_user: bool,
    pub text: String,
    /// Rubber deformation: reference point and its new place (image coords).
    pub rubber: ((i64, i64), (i64, i64)),
    /// The brush's Push effect (B-9): drags the pixels along the
    /// stroke (set only on the brush's own effect, with the Clone command).
    pub push: bool,
    /// Auto levels (#674): the share of the darkest and of the brightest
    /// pixels left out when finding the black and white points, %.
    pub clip: f32,
}

impl Default for OpParams {
    fn default() -> Self {
        OpParams {
            color: [0, 166, 166],
            filter: FilterSize::default(),
            square_filter: true,
            tv: (0, 0, 0),
            linear: ColorMap::default(),
            gamma: 1.0,
            gamma_rgb: [true; 3],
            fluct: Fluctuation::default(),
            // Default gradient: green to red.
            grad: ([0, 255, 0], [255, 0, 0]),
            pattern: None,
            pattern_name: String::new(),
            mirror: MirrorKind::EllipticConvex,
            distortion: 0,
            dsize: 0,
            angle: 90.0,
            new_size: (640, 480),
            keep_aspect: true,
            paste_logic: PasteLogic::Replace,
            paste_level: 32,
            font: 0,
            font_px: 48.0,
            font_user: false,
            text: "Pixtorium".into(),
            rubber: ((0, 0), (0, 0)),
            push: false,
            clip: tune::AUTO_LEVELS_CLIP,
        }
    }
}

/// What an operation is applied to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Whole,
    /// A selection; `elliptic` when it was made with the ellipse tool (the
    /// radial gradient and Rubber follow its shape).
    Selection {
        elliptic: bool,
    },
    /// The brush's square, painting.
    Brush {
        circle: bool,
    },
}

/// Context an operation may need besides its parameters.
pub struct Ctx<'a> {
    pub scope: Scope,
    /// Selected pixels (non-zero), full image size.
    pub mask: &'a Mask,
    pub rng: &'a mut LcgRand,
    /// Last backup (for Erase).
    pub backup: Option<&'a Image>,
}

pub fn needs_dialog(cmd: Cmd) -> bool {
    use Cmd::*;
    matches!(
        cmd,
        Smoothing
            | SpotRemoving
            | Minimum
            | Maximum
            | CleaningBackground
            | Mosaic
            | FacetedGlass
            | Scatter
            | RgbTv
            | RgbLinear
            | Gamma
            | FillFluctuated
            | GradientV
            | GradientH
            | GradientRadial
            | PatternTiled
            | PatternScaled
            | PatternFitted
            | Deformations
            | Rotate
            | Size
            | New
            | Paste
            | PasteFrom
            | MagicWandOptions
    )
}

/// Ops whose result is shown live in the dialog.
pub fn has_preview(cmd: Cmd) -> bool {
    use Cmd::*;
    needs_dialog(cmd)
        && !matches!(
            cmd,
            Size | New | Paste | PasteFrom | Rotate | MagicWandOptions
        )
}

/// Identifies the parameters that matter for a preview, so it is only
/// recomputed when something changed.
pub fn preview_key(cmd: Cmd, p: &OpParams) -> String {
    format!(
        "{cmd:?}|{:?}|{:?}|{:?}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{:?}|{}|{:?}",
        p.color,
        p.filter,
        p.tv,
        p.gamma,
        p.gamma_rgb,
        p.fluct,
        p.grad,
        p.linear,
        p.mirror,
        p.distortion,
        p.dsize,
        p.pattern
            .as_ref()
            .map_or(0, |a| std::sync::Arc::as_ptr(a) as usize),
        p.rubber,
        p.angle,
        p.new_size,
    )
}

/// Image › Size… and Image › Rotate… (of the whole picture) change its
/// shape; their preview is the whole picture (UX-54).
pub fn geometry_preview(cmd: Cmd, selected: bool) -> bool {
    cmd == Cmd::Size || (cmd == Cmd::Rotate && !selected)
}

/// The panel has a window or a tile size (one shared setting).
pub fn has_size(cmd: Cmd) -> bool {
    use Cmd::*;
    uses_tile_size(cmd)
        || matches!(
            cmd,
            Smoothing | SpotRemoving | Minimum | Maximum | CleaningBackground
        )
}

fn uses_tile_size(cmd: Cmd) -> bool {
    matches!(cmd, Cmd::Mosaic | Cmd::FacetedGlass | Cmd::Scatter)
}

/// The tile a tile effect opens with: a hundredth of the picture's longer
/// side, so the effect shows on a picture of any size (a tile of 3 pixels
/// cannot be seen on a photograph fitted to the window), within what the
/// sliders allow.
pub fn opening_tile(w: usize, h: usize) -> FilterSize {
    let (mx, my) = effects::filter_size_max_tiles(w, h);
    let most = mx.min(my).max(FilterSize::MIN);
    let n = (w.max(h) / 100).clamp(FilterSize::default().w.min(most), most);
    FilterSize::new(n, n)
}

/// Reset what some dialogs reset every time they open.
pub fn prepare(cmd: Cmd, p: &mut OpParams, img: Option<&Image>) {
    use Cmd::*;
    match cmd {
        Mosaic | FacetedGlass | Scatter => {
            p.filter = img.map_or(FilterSize::default(), |i| opening_tile(i.w, i.h));
        }
        Smoothing | SpotRemoving | Minimum | Maximum | CleaningBackground => {
            p.filter = FilterSize::default()
        }
        // UX-424: the other settings are the ones last applied.
        Size => {
            if let Some(i) = img {
                p.new_size = (i.w, i.h);
            }
        }
        _ => {}
    }
}

/// One line about what the command does.
pub fn description(cmd: Cmd) -> &'static str {
    use Cmd::*;
    match cmd {
        Smoothing => n_("Averages each pixel with its neighbors."),
        SpotRemoving => n_("Median filter: removes specks and scratches, keeps edges."),
        Minimum => n_("Spreads the dark parts of the image."),
        Maximum => n_("Spreads the bright parts of the image."),
        CleaningBackground => n_("Smooths flat areas while keeping contrasty details."),
        Mosaic => n_("Divides the picture into flat tiles."),
        FacetedGlass => n_("Looks at the picture through faceted glass."),
        Scatter => n_("Scatters pixels randomly within the window."),
        RgbTv => n_(
            "Three simple sliders for brightness, contrast and saturation, the same over the whole picture. For photos, Light usually looks better.",
        ),
        RgbLinear => n_("Linear transfer curves for brightness, saturation and each channel."),
        Gamma => n_("Lightens or darkens the midtones."),
        FillFluctuated => n_("Fills with a natural, fluctuating color."),
        GradientV | GradientH | GradientRadial => {
            n_("Fills with a smooth transition between two colors.")
        }
        PatternTiled | PatternScaled | PatternFitted => {
            n_("Fills with a picture used as a pattern.")
        }
        Deformations => n_("Reflections in curved mirrors, waves and whirlpools."),
        Rotate => n_("Rotates the selection or the whole image."),
        Size => n_("Changes the size of the whole image."),
        New => n_("Creates an empty image."),
        Paste | PasteFrom => n_("How the pasted picture is combined with the image."),
        Undo => n_("Takes back the last step."),
        Redo => n_("Does again the step just taken back."),
        Copy => n_("Copies the selection (or the picture) to the clipboard."),
        PasteOptions => n_("Pastes with a choice of which color turns transparent."),
        Cut => n_("Copies the selected area, then clears it."),
        Clear => n_("Makes the selected area transparent (white on the bottom layer)."),
        Erase => n_("Puts the selected area back as it was before the last step."),
        GenerativeFill => n_(
            "Paints the selection with the picture model: what you describe, or what matches the surroundings.",
        ),
        GenerativeExpand => n_(
            "Grows the canvas and lets the picture model continue the picture into the new border.",
        ),
        NewFromDescription => n_("A new image painted by the picture model from your description."),
        NewCollage => n_(
            "A new image with several of the open pictures laid out in a template, each on its own layer.",
        ),
        SelectAll => n_("Selects the whole picture."),
        SelectNone => n_("Drops the selection: commands work on the whole picture."),
        InvertSelection => n_("Selects everything that was not selected."),
        Clip => n_("Crops the picture to the selection's bounds."),
        FlipH => n_("Mirrors the picture (or selection) left to right."),
        FlipV => n_("Mirrors the picture (or selection) top to bottom."),
        Move => n_("Copies the selected area so you can drag the copy elsewhere."),
        Rubber => n_(
            "Drag a point of the selection to where it should go; the area stretches like rubber.",
        ),
        Expand => n_(
            "Stretches the tonal range so the darkest pixel becomes black and the brightest white.",
        ),
        Equalization => n_("Spreads the tones evenly; strong, often harsh."),
        FillPlain => n_("Fills the selection (or the picture) with the current color."),
        ContourOutlining => n_("Keeps only the edges, as dark lines on white."),
        Emboss => n_("A relief look, lit from a direction, on a flat color."),
        _ => "",
    }
}

fn linear_rows(ui: &mut egui::Ui, rows: [(&str, &mut Linear, Color32); 5]) {
    ui.spacing_mut().slider_width = 110.0;
    egui::Grid::new("linear")
        .num_columns(3)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            ui.label("");
            ui.label(egui::RichText::new(tr("Slope")).small().weak());
            ui.label(egui::RichText::new(tr("Offset")).small().weak());
            ui.end_row();
            for (label, l, col) in rows {
                ui.horizontal(|ui| {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, col);
                    ui.label(label);
                });
                let mut pct = l.k * 2;
                ui.add(egui::Slider::new(&mut pct, 0..=400).suffix("%"));
                l.k = pct / 2;
                ui.add(egui::Slider::new(&mut l.offset, -255..=255));
                ui.end_row();
            }
        });
}

/// Things a dialog needs from the app that aren't parameters.
pub struct DialogEnv {
    pub img_size: (usize, usize),
    /// Set by the Pattern dialog's "Choose…" button.
    pub choose_pattern: bool,
    /// The other open pictures, offered as patterns: (tab index, name).
    pub others: Vec<(usize, String)>,
    /// Set when one of `others` is picked as the pattern.
    pub use_open: Option<usize>,
}

/// Restore the parameters `cmd`'s dialog shows to their defaults.
pub fn reset(cmd: Cmd, p: &mut OpParams, img_size: (usize, usize)) {
    use Cmd::*;
    let d = OpParams::default();
    match cmd {
        RgbTv => p.tv = d.tv,
        RgbLinear => p.linear = d.linear,
        Gamma => {
            p.gamma = d.gamma;
            p.gamma_rgb = d.gamma_rgb;
        }
        FillFluctuated => p.fluct = d.fluct,
        GradientV | GradientH | GradientRadial => p.grad = d.grad,
        Deformations => {
            p.mirror = d.mirror;
            p.distortion = d.distortion;
            p.dsize = d.dsize;
        }
        Rotate => p.angle = d.angle,
        Size => p.new_size = img_size,
        New => p.new_size = d.new_size,
        Paste | PasteFrom => {
            p.paste_logic = d.paste_logic;
            p.paste_level = d.paste_level;
        }
        _ if uses_tile_size(cmd) => p.filter = opening_tile(img_size.0, img_size.1),
        _ => p.filter = d.filter,
    }
}

/// The body of `cmd`'s parameter dialog.
pub fn dialog_ui(ui: &mut egui::Ui, cmd: Cmd, p: &mut OpParams, env: &mut DialogEnv) {
    use Cmd::*;
    let grid = |id: &str| egui::Grid::new(id).num_columns(2).spacing([12.0, 8.0]);
    match cmd {
        _ if matches!(
            cmd,
            Smoothing | SpotRemoving | Minimum | Maximum | CleaningBackground
        ) || uses_tile_size(cmd) =>
        {
            let tiles = uses_tile_size(cmd);
            let (mx, my) = if tiles {
                let (a, b) = effects::filter_size_max_tiles(env.img_size.0, env.img_size.1);
                (a.max(FilterSize::MIN), b.max(FilterSize::MIN))
            } else {
                (FilterSize::MAX, FilterSize::MAX)
            };
            widgets::section(ui, if tiles { tr("Tile size") } else { tr("Window") });
            ui.horizontal(|ui| {
                grid("fsize").show(ui, |ui| {
                    ui.label(tr("Width"));
                    let cw = ui
                        .add(egui::Slider::new(&mut p.filter.w, FilterSize::MIN..=mx).suffix(" px"))
                        .changed();
                    ui.end_row();
                    ui.label(tr("Height"));
                    let ch = ui
                        .add(egui::Slider::new(&mut p.filter.h, FilterSize::MIN..=my).suffix(" px"))
                        .changed();
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut p.square_filter, tr("Square"));
                    ui.end_row();
                    if p.square_filter {
                        if cw {
                            p.filter.h = p.filter.w.min(my);
                        } else if ch {
                            p.filter.w = p.filter.h.min(mx);
                        }
                    }
                });
                if !tiles {
                    ui.add_space(8.0);
                    widgets::window_grid(ui, p.filter.w, p.filter.h);
                }
            });
        }
        RgbTv => {
            let (c, b, col) = p.tv;
            let map = ColorMap::from_tv(50 - c, -b, -col);
            ui.horizontal(|ui| {
                widgets::curve_plot(
                    ui,
                    &[(&map.halftone.table(), ui.visuals().text_color())],
                    110.0,
                );
                grid("tv").show(ui, |ui| {
                    let l = ui.label(tr("Contrast"));
                    ui.add(egui::Slider::new(&mut p.tv.0, -50..=50))
                        .labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(tr("Brightness"));
                    ui.add(egui::Slider::new(&mut p.tv.1, -255..=255))
                        .labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(tr("Color"));
                    ui.add(egui::Slider::new(&mut p.tv.2, -255..=255))
                        .labelled_by(l.id);
                    ui.end_row();
                });
            });
        }
        RgbLinear => {
            let m = p.linear;
            let tabs = [
                (m.halftone.table(), ui.visuals().text_color()),
                (m.color.table(), Color32::from_rgb(230, 190, 40)),
                (m.red.table(), Color32::from_rgb(230, 70, 70)),
                (m.green.table(), Color32::from_rgb(70, 200, 90)),
                (m.blue.table(), Color32::from_rgb(80, 130, 240)),
            ];
            let curves: Vec<(&[u8; 256], Color32)> = tabs.iter().map(|(t, c)| (t, *c)).collect();
            ui.horizontal(|ui| {
                widgets::curve_plot(ui, &curves, 150.0);
                ui.vertical(|ui| {
                    let [h, c, r, g, b] = [tabs[0].1, tabs[1].1, tabs[2].1, tabs[3].1, tabs[4].1];
                    let l = &mut p.linear;
                    linear_rows(
                        ui,
                        [
                            (tr("Brightness"), &mut l.halftone, h),
                            (tr("Saturation"), &mut l.color, c),
                            (tr("Red"), &mut l.red, r),
                            (tr("Green"), &mut l.green, g),
                            (tr("Blue"), &mut l.blue, b),
                        ],
                    );
                });
            });
        }
        Gamma => {
            let lut = tune::gamma_lut(p.gamma);
            let col = ui.visuals().text_color();
            ui.horizontal(|ui| {
                widgets::curve_plot(ui, &[(&lut, col)], 110.0);
                ui.vertical(|ui| {
                    widgets::section(ui, tr("Gamma"));
                    ui.add(
                        egui::Slider::new(&mut p.gamma, 0.25..=4.0)
                            .logarithmic(true)
                            .fixed_decimals(2),
                    );
                    ui.horizontal(|ui| {
                        for (i, (l, c)) in [
                            ("R", (230, 70, 70)),
                            ("G", (70, 200, 90)),
                            ("B", (80, 130, 240)),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            // Colored letters on checkboxes: readable on or off.
                            let text = egui::RichText::new(l)
                                .strong()
                                .color(Color32::from_rgb(c.0, c.1, c.2));
                            ui.checkbox(&mut p.gamma_rgb[i], text);
                        }
                        ui.label(egui::RichText::new(tr("channels")).weak());
                    });
                });
            });
        }
        FillFluctuated => {
            grid("fluct").show(ui, |ui| {
                ui.label(tr("Color"));
                widgets::swatch(ui, &mut p.color, 28.0, false);
                ui.end_row();
                let l = ui.label(tr("Grain size"));
                ui.add(egui::Slider::new(&mut p.fluct.grain, 1..=16).suffix(" px"))
                    .labelled_by(l.id);
                ui.end_row();
                let l = ui.label(tr("Depth"));
                ui.add(egui::Slider::new(&mut p.fluct.depth, 1..=100).suffix(" %"))
                    .labelled_by(l.id);
                ui.end_row();
            });
        }
        GradientV | GradientH | GradientRadial => {
            let (a, b) = match cmd {
                GradientV => (tr("Bottom"), tr("Top")),
                GradientH => (tr("Left"), tr("Right")),
                _ => (tr("Center"), tr("Border")),
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(a).weak());
                    widgets::swatch(ui, &mut p.grad.0, 32.0, false);
                });
                ui.vertical(|ui| {
                    ui.label("");
                    widgets::gradient_bar(
                        ui,
                        p.grad.0,
                        p.grad.1,
                        cmd == GradientRadial,
                        egui::vec2(170.0, 32.0),
                    );
                });
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(b).weak());
                    widgets::swatch(ui, &mut p.grad.1, 32.0, false);
                });
            });
            if ui.small_button(tr("⇄ Swap colors")).clicked() {
                p.grad = (p.grad.1, p.grad.0);
            }
        }
        PatternTiled | PatternScaled | PatternFitted => {
            widgets::section(ui, tr("Pattern"));
            ui.horizontal(|ui| {
                match &p.pattern {
                    Some(img) => ui.label(format!("{}  ({} × {})", p.pattern_name, img.w, img.h)),
                    None => ui.label(egui::RichText::new(tr("No pattern chosen")).weak()),
                };
                if ui.button(tr("Choose image…")).clicked() {
                    env.choose_pattern = true;
                }
            });
            // Another open picture is the usual pattern.
            if !env.others.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(tr("Or use an open picture:")).weak());
                    for (i, name) in &env.others {
                        let b = ui.button(name);
                        if widgets::named(
                            b,
                            &tr_args("Use {name} as the pattern", &[("name", name)]),
                        )
                        .clicked()
                        {
                            env.use_open = Some(*i);
                        }
                    }
                });
            }
        }
        Deformations => {
            let kinds = |ui: &mut egui::Ui, p: &mut OpParams| {
                ui.vertical(|ui| {
                    for (title, kinds) in [
                        (tr("Mirrors"), &MirrorKind::ALL[0..6]),
                        (tr("Waves"), &MirrorKind::ALL[6..9]),
                        (tr("Whirlpools"), &MirrorKind::ALL[9..11]),
                    ] {
                        widgets::section(ui, title);
                        for k in kinds {
                            ui.selectable_value(&mut p.mirror, *k, tr(k.name()));
                        }
                    }
                });
            };
            let strength = |ui: &mut egui::Ui, p: &mut OpParams| {
                ui.vertical(|ui| {
                    widgets::section(ui, tr("Strength"));
                    ui.add(
                        egui::Slider::new(&mut p.distortion, 0..=DEFORM_PARAM_MAX)
                            .text(tr("distortion")),
                    );
                    ui.add_enabled(
                        p.mirror.uses_size(),
                        egui::Slider::new(&mut p.dsize, 0..=DEFORM_PARAM_MAX).text(tr("waves")),
                    );
                });
            };
            // UX-189: side by side only where both fit; a panel
            // narrower than that stacks them (they widened it for good).
            if ui.available_width() >= 520.0 {
                ui.horizontal_top(|ui| {
                    kinds(ui, p);
                    ui.add_space(8.0);
                    strength(ui, p);
                });
            } else {
                kinds(ui, p);
                ui.add_space(8.0);
                strength(ui, p);
            }
        }
        Rotate => {
            ui.horizontal(|ui| {
                widgets::angle_dial(ui, p.angle, 64.0);
                ui.vertical(|ui| {
                    ui.add(
                        egui::Slider::new(&mut p.angle, -180.0..=180.0)
                            .suffix("°")
                            .fixed_decimals(1),
                    );
                    ui.horizontal(|ui| {
                        for a in [-90.0, 90.0, 180.0] {
                            if ui.small_button(format!("{a:+}°")).clicked() {
                                p.angle = a;
                            }
                        }
                    });
                    ui.label(
                        egui::RichText::new(tr("Counter-clockwise; negative turns clockwise"))
                            .weak(),
                    );
                });
            });
        }
        Size | New => {
            let (w0, h0) = env.img_size;
            let (mut w, mut h) = p.new_size;
            if cmd == New {
                ui.horizontal_wrapped(|ui| {
                    for (pw, ph, label) in [
                        (640, 480, "640×480"),
                        (1024, 768, "1024×768"),
                        (1920, 1080, "1920×1080"),
                        (1000, 1000, "1000×1000"),
                    ] {
                        if ui.selectable_label((w, h) == (pw, ph), label).clicked() {
                            (w, h) = (pw, ph);
                        }
                    }
                });
            }
            grid("size").show(ui, |ui| {
                ui.label(tr("Width"));
                let cw = ui
                    .add(egui::DragValue::new(&mut w).range(1..=30000).suffix(" px"))
                    .changed();
                ui.end_row();
                ui.label(tr("Height"));
                let ch = ui
                    .add(egui::DragValue::new(&mut h).range(1..=30000).suffix(" px"))
                    .changed();
                ui.end_row();
                if cmd == Size {
                    ui.label("");
                    ui.checkbox(&mut p.keep_aspect, tr("Keep proportions"));
                    ui.end_row();
                    if p.keep_aspect && w0 > 0 && h0 > 0 {
                        if cw {
                            h = ((w as f64 * h0 as f64 / w0 as f64).round() as usize).max(1);
                        } else if ch {
                            w = ((h as f64 * w0 as f64 / h0 as f64).round() as usize).max(1);
                        }
                    }
                }
            });
            if cmd == Size {
                ui.horizontal(|ui| {
                    for pct in [25, 50, 200, 400] {
                        if ui.small_button(format!("{pct}%")).clicked() {
                            w = (w0 * pct / 100).max(1);
                            h = (h0 * pct / 100).max(1);
                        }
                    }
                    ui.label(
                        egui::RichText::new(tr_args("now {w} × {h}", &[("w", &w0), ("h", &h0)]))
                            .weak(),
                    );
                });
            }
            p.new_size = (w, h);
            if w.saturating_mul(h) > crate::core::MAX_PIXELS {
                ui.colored_label(
                    Color32::from_rgb(220, 80, 60),
                    tr("Too large (100 megapixels at most)"),
                );
            }
        }
        Paste | PasteFrom => {
            widgets::section(ui, tr("Transparent"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut p.paste_logic, PasteLogic::Replace, tr("Nothing"));
                ui.selectable_value(
                    &mut p.paste_logic,
                    PasteLogic::BlackTransparent,
                    tr("Black"),
                );
                ui.selectable_value(
                    &mut p.paste_logic,
                    PasteLogic::WhiteTransparent,
                    tr("White"),
                );
            });
            // UX-282: named like every other slider, by a label to its left.
            grid("paste").show(ui, |ui| {
                let l = ui.label(tr("Tolerance"));
                ui.add_enabled(
                    p.paste_logic != PasteLogic::Replace,
                    egui::Slider::new(&mut p.paste_level, 0..=255),
                )
                .labelled_by(l.id);
                ui.end_row();
            });
        }
        _ => {}
    }
}

fn area_kind(scope: Scope, mask: &Mask) -> tune::AreaKind<'_> {
    match scope {
        Scope::Whole => tune::AreaKind::Whole,
        Scope::Brush { .. } => tune::AreaKind::Pen,
        Scope::Selection { .. } => tune::AreaKind::Mask(mask),
    }
}

/// Fill operations run in place when painting (they accumulate), all other
/// operations read the pre-painting backup.
pub fn is_fill(cmd: Cmd) -> bool {
    use Cmd::*;
    matches!(
        cmd,
        FillPlain
            | FillFluctuated
            | GradientV
            | GradientH
            | GradientRadial
            | PatternTiled
            | PatternScaled
            | PatternFitted
    )
}

/// When painting, can the operation be computed once for the whole image
/// at the start of the session? True when its result at a pixel doesn't
/// depend on the brush square: local filters and effects, color tuning and
/// source-independent fills. The others (statistics, gradients, patches and
/// geometry relative to the square) are computed per dab on the square.
pub fn pen_once(cmd: Cmd) -> bool {
    use Cmd::*;
    !matches!(
        cmd,
        Expand
            | Equalization
            | GradientV
            | GradientH
            | GradientRadial
            | Deformations
            | Rubber
            | FlipH
            | FlipV
            | Move
    )
}

/// Commands that produce a movable fragment when used with a selected area.
pub fn is_fragment_op(cmd: Cmd) -> bool {
    matches!(
        cmd,
        Cmd::FlipH | Cmd::FlipV | Cmd::Move | Cmd::Rotate | Cmd::Deformations | Cmd::Rubber
    )
}

/// Run a pixel operation on `src` over `roi`; returns the full processed
/// image (the caller commits it through the selection weights).
pub fn apply(cmd: Cmd, p: &OpParams, src: &Image, roi: Rect, ctx: &mut Ctx) -> Image {
    use Cmd::*;
    let f = p.filter;
    match cmd {
        Smoothing => filters::smoothing(src, roi, f),
        Sharpening => filters::sharpening(src, roi),
        HeavySharpening => filters::heavy_sharpening(src, roi),
        SpotRemoving => filters::spot_removing(src, roi, f),
        Minimum => filters::minimum(src, roi, f),
        Maximum => filters::maximum(src, roi, f),
        ContourOutlining => filters::contour_outlining(src, roi),
        Emboss => filters::emboss(src, roi, p.color),
        CleaningBackground => effects::cleaning_background(src, roi, f.w, f.h),
        Mosaic => effects::mosaic(src, roi, f.w, f.h),
        FacetedGlass => effects::faceted_glass(src, roi, f.w, f.h),
        Scatter => effects::scatter(src, roi, f.w, f.h, ctx.rng),
        RgbTv => {
            let (c, b, col) = p.tv;
            tune::rgb_control(src, roi, &ColorMap::from_tv(50 - c, -b, -col))
        }
        RgbLinear => tune::rgb_control(src, roi, &p.linear),
        Gamma => {
            let [r, g, b] = p.gamma_rgb;
            tune::gamma(src, roi, p.gamma, r, g, b)
        }
        Expand => tune::expand_clipped(src, roi, area_kind(ctx.scope, ctx.mask), p.clip),
        Equalization => tune::equalize(src, roi, area_kind(ctx.scope, ctx.mask)),
        FillPlain => fill::fill_plain(src, roi, p.color),
        FillFluctuated => fill::fill_fluctuated(src, roi, p.color, p.fluct, ctx.rng),
        GradientV => fill::gradient_dithered(src, roi, GradientKind::Vertical, p.grad.0, p.grad.1),
        GradientH => {
            fill::gradient_dithered(src, roi, GradientKind::Horizontal, p.grad.0, p.grad.1)
        }
        GradientRadial => {
            let shape = match ctx.scope {
                Scope::Selection { elliptic: true } => RadialShape::Ellipse,
                Scope::Brush { circle: true } => RadialShape::Circle,
                _ => RadialShape::Diagonal,
            };
            fill::gradient_dithered(src, roi, GradientKind::Radial(shape), p.grad.0, p.grad.1)
        }
        PatternTiled | PatternScaled | PatternFitted => match &p.pattern {
            Some(pat) if pat.w > 0 && pat.h > 0 => match cmd {
                PatternTiled => fill::pattern_tiled(src, roi, pat),
                PatternScaled => fill::pattern_scaled(src, roi, pat),
                _ => fill::pattern_fitted(src, roi, pat),
            },
            _ => src.clone(),
        },
        FlipH => transform::flip_horizontal(src, roi),
        FlipV => transform::flip_vertical(src, roi),
        Deformations => transform::deform(src, roi, p.mirror, p.distortion, p.dsize),
        Rubber => {
            let (a, b) = p.rubber;
            transform::rubber(
                src,
                roi,
                a,
                b,
                ctx.scope == Scope::Selection { elliptic: true },
                p.color,
            )
        }
        Erase => match ctx.backup {
            Some(b) if b.w == src.w && b.h == src.h => b.clone(),
            _ => src.clone(),
        },
        _ => src.clone(),
    }
}

/// Area mode of the geometric commands: cut the transformed fragment.
pub fn make_fragment(
    cmd: Cmd,
    p: &OpParams,
    src: &Image,
    sel: &Mask,
    roi: Rect,
    elliptic: bool,
) -> Option<Fragment> {
    Some(match cmd {
        Cmd::FlipH => transform::flip_fragment(src, sel, roi, false),
        Cmd::FlipV => transform::flip_fragment(src, sel, roi, true),
        Cmd::Move => transform::move_fragment(src, sel, roi),
        Cmd::Rotate => transform::rotate_fragment(src, sel, roi, p.angle),
        Cmd::Deformations => {
            transform::deform_fragment(src, sel, roi, p.mirror, p.distortion, p.dsize)
        }
        Cmd::Rubber => {
            let (a, b) = p.rubber;
            transform::rubber_fragment(src, sel, roi, a, b, elliptic)
        }
        _ => return None,
    })
}

/// Build a pasted fragment with the Paste dialog's transparency logic.
pub fn paste_fragment(img: Image, p: &OpParams) -> Fragment {
    paste_fragment_with(img, None, p)
}

/// UX-75: a pasted picture keeps its own transparency (`alpha`),
/// and the Paste dialog's color logic can make more of it transparent.
pub fn paste_fragment_with(img: Image, alpha: Option<Mask>, p: &OpParams) -> Fragment {
    let mut alpha = alpha
        .filter(|a| (a.w, a.h) == (img.w, img.h))
        .unwrap_or_else(|| Mask::full(img.w, img.h));
    let lvl = p.paste_level as u32;
    for (i, px) in img.px.iter().enumerate() {
        let l = (px[0] as u32 + px[1] as u32 + px[2] as u32) / 3;
        let transparent = match p.paste_logic {
            PasteLogic::Replace => false,
            PasteLogic::BlackTransparent => l <= lvl,
            PasteLogic::WhiteTransparent => l >= 255 - lvl,
        };
        if transparent {
            alpha.data[i] = 0;
        }
    }
    Fragment {
        x: 0,
        y: 0,
        img,
        alpha,
    }
}

#[cfg(test)]
mod tile_tests {
    use super::*;

    /// UX-421: a tile effect opens with a tile that shows on the picture.
    #[test]
    fn a_tile_effect_opens_with_a_tile_for_the_picture() {
        for (w, h, tile) in [(6000, 4000, 60), (1500, 1000, 15), (80, 60, 3), (8, 8, 2)] {
            for cmd in [Cmd::Mosaic, Cmd::FacetedGlass, Cmd::Scatter] {
                let mut p = OpParams::default();
                prepare(cmd, &mut p, Some(&Image::new(w, h, [0, 0, 0])));
                assert_eq!((p.filter.w, p.filter.h), (tile, tile), "{cmd:?} {w}x{h}");
            }
        }
        // A filter's window stays the smallest, whatever the picture.
        let mut p = OpParams {
            filter: FilterSize::new(9, 9),
            ..Default::default()
        };
        prepare(
            Cmd::Smoothing,
            &mut p,
            Some(&Image::new(6000, 4000, [0, 0, 0])),
        );
        assert_eq!((p.filter.w, p.filter.h), (3, 3));
    }
}

#[cfg(test)]
mod paste_tests {
    use super::*;

    /// UX-75: a pasted picture keeps its own transparency, and the
    /// dialog's color logic still adds to it.
    #[test]
    fn a_paste_keeps_its_transparency() {
        let img = Image::new(3, 1, [0, 0, 0]);
        let alpha = Mask {
            w: 3,
            h: 1,
            data: vec![0, 128, 255],
        };
        let f = paste_fragment_with(img.clone(), Some(alpha.clone()), &OpParams::default());
        assert_eq!(f.alpha.data, vec![0, 128, 255]);
        let p = OpParams {
            paste_logic: PasteLogic::BlackTransparent,
            ..OpParams::default()
        };
        assert_eq!(
            paste_fragment_with(img.clone(), Some(alpha), &p).alpha.data,
            vec![0, 0, 0]
        );
        assert_eq!(
            paste_fragment(img, &OpParams::default()).alpha.data,
            vec![255; 3]
        );
    }
}

#[cfg(test)]
mod tooltip_tests {
    use super::super::commands::{self, MenuItem};
    use super::description;

    /// UX-78: the two brightness commands say how they differ.
    #[test]
    fn the_two_brightness_commands_say_how_they_differ() {
        let tv = description(super::super::commands::Cmd::RgbTv);
        assert!(tv.contains("Light") && !tv.contains("TV"), "{tv}");
        let light = super::super::catalog_ui::for_people("light", "");
        assert!(light.contains("Unlike Brightness / contrast"), "{light}");
        let basic = super::super::catalog_ui::for_people("brightness_contrast", "");
        assert!(
            basic.contains("Light usually looks better") && !basic.contains("TV"),
            "{basic}"
        );
    }

    /// Every image menu command says what it does in its tooltip.
    #[test]
    fn every_menu_command_has_a_description() {
        fn walk(items: &[MenuItem], missing: &mut Vec<String>) {
            for m in items {
                match m {
                    MenuItem::Cmd(l, c, _) if description(*c).is_empty() => {
                        missing.push(format!("{l} ({c:?})"))
                    }
                    MenuItem::Sub(_, sub) => walk(sub, missing),
                    _ => {}
                }
            }
        }
        let mut missing = Vec::new();
        for (_, items) in commands::image_menus() {
            walk(&items, &mut missing);
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }
}

// W-24: the classic commands' settings as data, for the Web
// Worker (the pattern travels as a picture of its own).

/// The classic pixel commands a worker runs, by name.
pub const WORKER_CMDS: &[Cmd] = &[
    Cmd::CleaningBackground,
    Cmd::ContourOutlining,
    Cmd::Deformations,
    Cmd::Emboss,
    Cmd::Equalization,
    Cmd::Erase,
    Cmd::Expand,
    Cmd::FacetedGlass,
    Cmd::FillFluctuated,
    Cmd::FillPlain,
    Cmd::FlipH,
    Cmd::FlipV,
    Cmd::Gamma,
    Cmd::GradientH,
    Cmd::GradientRadial,
    Cmd::GradientV,
    Cmd::HeavySharpening,
    Cmd::Maximum,
    Cmd::Minimum,
    Cmd::Mosaic,
    Cmd::PatternScaled,
    Cmd::PatternTiled,
    Cmd::PatternFitted,
    Cmd::RgbLinear,
    Cmd::RgbTv,
    Cmd::Rubber,
    Cmd::Scatter,
    Cmd::Sharpening,
    Cmd::Smoothing,
    Cmd::SpotRemoving,
];

/// A classic command by its name (`{:?}`), if a worker runs it.
pub fn worker_cmd(name: &str) -> Option<Cmd> {
    WORKER_CMDS
        .iter()
        .copied()
        .find(|c| format!("{c:?}") == name)
}

pub fn params_to_json(p: &OpParams) -> serde_json::Value {
    let lin = |l: &Linear| serde_json::json!([l.k, l.offset]);
    serde_json::json!({
        "color": p.color, "filter": [p.filter.w, p.filter.h], "square_filter": p.square_filter,
        "tv": [p.tv.0, p.tv.1, p.tv.2],
        "linear": [lin(&p.linear.halftone), lin(&p.linear.color), lin(&p.linear.red), lin(&p.linear.green), lin(&p.linear.blue)],
        "gamma": p.gamma, "gamma_rgb": p.gamma_rgb, "fluct": [p.fluct.grain, p.fluct.depth],
        "grad": [p.grad.0, p.grad.1], "pattern_name": p.pattern_name,
        "mirror": MirrorKind::ALL.iter().position(|m| *m == p.mirror).unwrap_or(0),
        "distortion": p.distortion, "dsize": p.dsize, "angle": p.angle,
        "new_size": [p.new_size.0, p.new_size.1], "keep_aspect": p.keep_aspect,
        "paste_logic": match p.paste_logic { PasteLogic::Replace => 0, PasteLogic::BlackTransparent => 1, PasteLogic::WhiteTransparent => 2 },
        "paste_level": p.paste_level, "font": p.font, "font_px": p.font_px, "font_user": p.font_user,
        "text": p.text, "rubber": [[p.rubber.0.0, p.rubber.0.1], [p.rubber.1.0, p.rubber.1.1]], "push": p.push,
    })
}

/// [`params_to_json`] back, with its pattern; missing parts are defaults.
pub fn params_from_json(v: &serde_json::Value, pattern: Option<Image>) -> OpParams {
    use serde_json::Value;
    let mut p = OpParams::default();
    let i = |v: &Value| v.as_i64().unwrap_or(0);
    let u = |v: &Value| v.as_u64().unwrap_or(0);
    let rgb = |v: &Value| -> Rgb { [u(&v[0]) as u8, u(&v[1]) as u8, u(&v[2]) as u8] };
    let lin = |v: &Value| Linear {
        k: i(&v[0]) as i32,
        offset: i(&v[1]) as i32,
    };
    if v.get("color").is_some() {
        p.color = rgb(&v["color"]);
    }
    if v.get("filter").is_some() {
        p.filter = FilterSize {
            w: u(&v["filter"][0]) as usize,
            h: u(&v["filter"][1]) as usize,
        };
    }
    p.square_filter = v["square_filter"].as_bool().unwrap_or(p.square_filter);
    if v.get("tv").is_some() {
        p.tv = (
            i(&v["tv"][0]) as i32,
            i(&v["tv"][1]) as i32,
            i(&v["tv"][2]) as i32,
        );
    }
    if let Some(l) = v["linear"].as_array().filter(|l| l.len() == 5) {
        p.linear = ColorMap {
            halftone: lin(&l[0]),
            color: lin(&l[1]),
            red: lin(&l[2]),
            green: lin(&l[3]),
            blue: lin(&l[4]),
        };
    }
    p.gamma = v["gamma"].as_f64().unwrap_or(p.gamma);
    if let Some(g) = v["gamma_rgb"].as_array().filter(|g| g.len() == 3) {
        p.gamma_rgb = [
            g[0].as_bool().unwrap_or(true),
            g[1].as_bool().unwrap_or(true),
            g[2].as_bool().unwrap_or(true),
        ];
    }
    if v.get("fluct").is_some() {
        p.fluct = Fluctuation {
            grain: i(&v["fluct"][0]) as i32,
            depth: i(&v["fluct"][1]) as i32,
        };
    }
    if v.get("grad").is_some() {
        p.grad = (rgb(&v["grad"][0]), rgb(&v["grad"][1]));
    }
    p.pattern = pattern.map(Arc::new);
    p.pattern_name = v["pattern_name"].as_str().unwrap_or_default().to_string();
    if let Some(m) = v["mirror"]
        .as_u64()
        .and_then(|m| MirrorKind::ALL.get(m as usize))
    {
        p.mirror = *m;
    }
    p.distortion = v["distortion"].as_u64().unwrap_or(p.distortion as u64) as u32;
    p.dsize = v["dsize"].as_u64().unwrap_or(p.dsize as u64) as u32;
    p.angle = v["angle"].as_f64().unwrap_or(p.angle);
    if v.get("new_size").is_some() {
        p.new_size = (u(&v["new_size"][0]) as usize, u(&v["new_size"][1]) as usize);
    }
    p.keep_aspect = v["keep_aspect"].as_bool().unwrap_or(p.keep_aspect);
    p.paste_logic = match v["paste_logic"].as_u64() {
        Some(1) => PasteLogic::BlackTransparent,
        Some(2) => PasteLogic::WhiteTransparent,
        _ => PasteLogic::Replace,
    };
    p.paste_level = v["paste_level"].as_u64().unwrap_or(p.paste_level as u64) as u8;
    p.font = v["font"].as_u64().unwrap_or(p.font as u64) as usize;
    p.font_px = v["font_px"].as_f64().unwrap_or(p.font_px as f64) as f32;
    p.font_user = v["font_user"].as_bool().unwrap_or(p.font_user);
    p.text = v["text"].as_str().unwrap_or_default().to_string();
    if v.get("rubber").is_some() {
        p.rubber = (
            (i(&v["rubber"][0][0]), i(&v["rubber"][0][1])),
            (i(&v["rubber"][1][0]), i(&v["rubber"][1][1])),
        );
    }
    p.push = v["push"].as_bool().unwrap_or(p.push);
    p
}

#[cfg(test)]
mod worker_params_tests {
    use super::*;

    /// W-24: every setting of a classic command crosses to the worker.
    #[test]
    fn classic_settings_cross_whole() {
        let mut p = OpParams::default();
        p.color = [1, 2, 3];
        p.filter = FilterSize { w: 5, h: 7 };
        p.square_filter = !p.square_filter;
        p.tv = (1, -2, 3);
        p.linear.red = Linear { k: 70, offset: -9 };
        p.gamma = 1.7;
        p.gamma_rgb = [true, false, true];
        p.fluct = Fluctuation {
            grain: 4,
            depth: 60,
        };
        p.grad = ([9, 8, 7], [6, 5, 4]);
        p.pattern_name = "bricks".into();
        p.mirror = MirrorKind::ALL[3];
        p.distortion = 33;
        p.dsize = 12;
        p.angle = 12.5;
        p.new_size = (300, 200);
        p.keep_aspect = !p.keep_aspect;
        p.paste_logic = PasteLogic::WhiteTransparent;
        p.paste_level = 17;
        p.font = 2;
        p.font_px = 31.0;
        p.font_user = true;
        p.text = "Hi".into();
        p.rubber = ((1, 2), (3, 4));
        p.push = !p.push;
        let pat = Image::new(3, 2, [5, 5, 5]);
        let back = params_from_json(&params_to_json(&p), Some(pat.clone()));
        assert_eq!(params_to_json(&back), params_to_json(&p));
        assert_eq!(back.pattern.as_deref(), Some(&pat));
        for c in WORKER_CMDS {
            assert_eq!(worker_cmd(&format!("{c:?}")), Some(*c));
        }
    }
}

/// W-24: what a classic command applies to, as data.
pub fn scope_to_json(s: Scope) -> serde_json::Value {
    match s {
        Scope::Whole => serde_json::json!("whole"),
        Scope::Selection { elliptic } => serde_json::json!({"selection": elliptic}),
        Scope::Brush { circle } => serde_json::json!({"brush": circle}),
    }
}

pub fn scope_from_json(v: &serde_json::Value) -> Scope {
    if let Some(e) = v["selection"].as_bool() {
        Scope::Selection { elliptic: e }
    } else if let Some(c) = v["brush"].as_bool() {
        Scope::Brush { circle: c }
    } else {
        Scope::Whole
    }
}

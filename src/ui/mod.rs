//! The Pixtorium window: menus, toolbox, tool options, tabs, canvas,
//! dialogs and status bar. With Agents ▸ "Let AI agents edit" on, the app
//! also serves MCP locally, and agents edit the open tabs live.
//!
//! Interaction model: pick a selection tool and draw — the selection stays
//! until cleared (Shift adds, Alt subtracts, drag inside to move); every
//! command applies to the selection, or to the whole image when there is
//! none. The brush paints with an effect: while it is the current tool,
//! choosing an Adjust, Fill or Filter command makes it the brush's effect
//! ("paint with any operation").

mod agent;
#[cfg(not(target_arch = "wasm32"))]
mod ai_ui;
#[cfg(not(target_arch = "wasm32"))]
mod alt_ui;
pub mod apply;
mod assets;
#[cfg(not(target_arch = "wasm32"))]
mod assistant_ui;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod batch;
mod canvas;
mod catalog_ui;
mod layout_ui;
mod marketplace_ui;
#[cfg(not(target_arch = "wasm32"))]
mod passport_ui;
#[cfg(not(target_arch = "wasm32"))]
mod pdf_ui;
#[cfg(not(target_arch = "wasm32"))]
mod platforms;
mod reflow_ui;
mod snapshots_ui;
mod vector_ui;
pub use catalog_ui::history_shown;
mod collage_ui;
pub mod commands;
pub mod crop;
mod doc;
mod drags;
mod driver;
mod export_ui;
mod generative_ui;
mod gpu_preview;
mod hdr_screen;
mod layers_ui;
mod list_ui;
mod looks_ui;
mod macros_ui;
mod marquee;
mod number_names;
mod onboarding;
mod pen_x11;
mod platform;
pub mod pressure;
mod provider_ui;
mod session_ui;
pub(crate) mod settings;
pub mod shell;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod spec_conformance;
mod styles_ui;
mod teaser;
mod text_ui;
mod tone_ui;
mod tools;
mod touch;
mod trackpad;
#[cfg(target_arch = "wasm32")]
mod web_a11y;
#[cfg(target_arch = "wasm32")]
mod web_assist;
#[cfg(target_arch = "wasm32")]
mod web_driver;
mod web_pen;
mod widgets;
#[cfg(target_arch = "wasm32")]
mod worker;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use eframe::egui::{
    self, Color32, ColorImage, RichText, TextureHandle, TextureOptions, pos2, vec2,
};

use self::apply::{Ctx, OpParams, Scope};
pub use self::assets::Assets as AppAssets;
use self::assets::Assets;
use self::canvas::{Event, Interaction, Mode, View};
use self::commands::{Cmd, MenuItem};
use self::doc::Doc;
use self::marquee::{Combine, Selection};
#[cfg(not(target_arch = "wasm32"))]
pub use self::settings::window_state_path;
use self::tools::{Tool, Tools};
use crate::core::{Image, LcgRand, MAX_PIXELS, Mask, Rect};
use crate::engine::blend::Mix;
use crate::engine::catalog::{self, Operation, Reach};
use crate::engine::layers::{LayerCmd, Stack};
use crate::formats::{self, Format};
use crate::i18n::{n_, shown, tr, tr_args, tr_n, tr_str};
use crate::ops::transform::{self, Fragment};
use crate::selection::{self as sel, AreaKind};
use crate::text::FontEntry;

/// The View menu's fixed zoom steps (1:8 … 8:1).
const ZOOMS: [f32; 9] = [0.125, 1.0 / 6.0, 0.25, 0.5, 1.0, 2.0, 4.0, 6.0, 8.0];

/// UX-93: what to tell the person when Remove background kept
/// very little or nearly everything: the model found no single clear
/// subject. None when the result is a plausible subject.
pub fn background_note(mask: &crate::core::Mask) -> Option<String> {
    let kept = mask.data.iter().filter(|&&v| v >= 128).count();
    let share = kept as f64 * 100.0 / mask.data.len().max(1) as f64;
    if share < 10.0 {
        Some(tr_args(
            "Only {share}% of the picture looks like a subject, so most of it is now hidden: this photo may have no single clear subject. Undo (Ctrl+Z) to get it all back, or Invert mask in the Layers tab to keep the rest instead.",
            &[("share", &format!("{share:.0}"))],
        ))
    } else if share > 92.0 {
        Some(tr_args(
            "Nearly all of the picture ({share}%) looks like the subject, so almost nothing was hidden: this photo may have no separate background. Undo (Ctrl+Z) to remove the mask.",
            &[("share", &format!("{share:.0}"))],
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod background_note_tests {
    use super::*;
    use crate::core::Mask;

    /// UX-93: Remove background says when it found no clear subject.
    #[test]
    fn remove_background_says_when_it_found_no_clear_subject() {
        let mask = |kept: usize| Mask {
            w: 100,
            h: 100,
            data: (0..10_000)
                .map(|i| if i < kept { 255 } else { 0 })
                .collect(),
        };
        let few = background_note(&mask(460)).unwrap();
        assert!(
            few.starts_with("Only 5% of the picture looks like a subject"),
            "{few}"
        );
        assert!(
            few.contains("Invert mask") && few.contains("Ctrl+Z"),
            "{few}"
        );
        let all = background_note(&mask(9_700)).unwrap();
        assert!(all.starts_with("Nearly all of the picture (97%)"), "{all}");
        assert!(
            background_note(&mask(3_000)).is_none(),
            "a plausible subject"
        );
        assert!(background_note(&mask(9_000)).is_none());
    }
}

/// The brush's common effects (B-2): label, operation, parameters.
const BRUSH_PRESETS: [(&str, &str, &str); 8] = [
    (n_("Color"), "", ""),
    (n_("Clone"), "", ""),
    (n_("Push"), "", ""),
    (
        n_("Blur"),
        "blur",
        r#"{"method": "gaussian", "radius": 3.0}"#,
    ),
    (
        n_("Sharpen"),
        "unsharp_mask",
        r#"{"amount": 150, "radius": 0.8}"#,
    ),
    (n_("Lighten (dodge)"), "light", r#"{"exposure": 0.5}"#),
    (n_("Darken (burn)"), "light", r#"{"exposure": -0.5}"#),
    (
        n_("Reduce noise"),
        "reduce_noise",
        r#"{"method": "median", "size": 3}"#,
    ),
];

/// UX-98: what the Agents menu is for, and that the Assistant tab
/// does not need it.
pub const AGENTS_BLURB: &str = n_(
    "Connect outside AI tools, such as Claude Code or Codex, so they can edit your pictures here. The Assistant tab works without this.",
);

/// said when Color Range finds nothing close enough.
/// UX-257: a finger on the options bar, from where and with the bar
/// scrolled how far, and what its sliders held when it touched down.
#[derive(Clone, Copy)]
struct BarSwipe {
    origin: egui::Pos2,
    offset: f32,
    values: BarValues,
    swiping: bool,
}

/// The options bar's numbers a swipe starting on a slider would change.
#[derive(Clone, Copy)]
struct BarValues {
    pen_size: u32,
    pen_user: bool,
    heal_size: u32,
    heal_user: bool,
    brush_angle: f32,
    angle_jitter: u8,
    variation: [u8; 3],
    shape_width: u32,
    shape_radius: u32,
    wand_tolerance: u8,
    grid_size: u32,
}

impl BarValues {
    fn of(t: &Tools) -> BarValues {
        BarValues {
            pen_size: t.pen_size,
            pen_user: t.pen_user,
            heal_size: t.heal_size,
            heal_user: t.heal_user,
            brush_angle: t.brush_angle,
            angle_jitter: t.angle_jitter,
            variation: t.variation,
            shape_width: t.shape_width,
            shape_radius: t.shape_radius,
            wand_tolerance: t.wand_tolerance,
            grid_size: t.grid_size,
        }
    }

    fn put(self, t: &mut Tools) {
        t.pen_size = self.pen_size;
        t.pen_user = self.pen_user;
        t.heal_size = self.heal_size;
        t.heal_user = self.heal_user;
        t.brush_angle = self.brush_angle;
        t.angle_jitter = self.angle_jitter;
        t.variation = self.variation;
        t.shape_width = self.shape_width;
        t.shape_radius = self.shape_radius;
        t.wand_tolerance = self.wand_tolerance;
        t.grid_size = self.grid_size;
    }
}

/// UX-257: is a finger that went down at `origin` and is now at `at`
/// swiping the bar (sideways, past a few points), and so where is the bar
/// scrolled to (it was at `offset`)?
fn bar_swipe_offset(origin: egui::Pos2, at: egui::Pos2, offset: f32, swiping: bool) -> Option<f32> {
    let d = at - origin;
    (swiping || (d.x.abs() > 10.0 && d.x.abs() > d.y.abs())).then(|| (offset - d.x).max(0.0))
}

#[cfg(test)]
mod bar_swipe_tests {
    use super::*;

    #[test]
    fn a_sideways_swipe_scrolls_the_bar() {
        let o = egui::pos2(300.0, 40.0);
        assert_eq!(
            bar_swipe_offset(o, egui::pos2(296.0, 41.0), 0.0, false),
            None,
            "a tap"
        );
        assert_eq!(
            bar_swipe_offset(o, egui::pos2(295.0, 70.0), 0.0, false),
            None,
            "downwards"
        );
        assert_eq!(
            bar_swipe_offset(o, egui::pos2(200.0, 44.0), 20.0, false),
            Some(120.0)
        );
        // Once swiping, it follows the finger back.
        assert_eq!(
            bar_swipe_offset(o, egui::pos2(305.0, 44.0), 20.0, true),
            Some(15.0)
        );
        assert_eq!(
            bar_swipe_offset(o, egui::pos2(400.0, 44.0), 20.0, true),
            Some(0.0)
        );
    }
}

/// W-23: is there room to open this picture, judged by `room` (the
/// browser's budget) from its header's size?
fn room_to_open(
    bytes: &[u8],
    hint: Option<Format>,
    room: impl Fn(u64) -> Result<(), String>,
) -> Result<(), String> {
    match formats::dimensions(bytes, hint) {
        Some((w, h)) => room((w as u64 * h as u64).saturating_mul(crate::mem::OPEN_PER_PIXEL)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod room_to_open_tests {
    use super::*;

    /// A picture whose header says it is too large is refused without
    /// being decoded; a small one is let through.
    #[test]
    fn a_huge_picture_is_refused_from_its_header() {
        let budget = |need| crate::mem::check_with(0, need, crate::mem::BUDGET);
        let small = formats::encode(&Image::new(40, 30, [9; 3]), Format::Png).unwrap();
        assert!(room_to_open(&small, None, budget).is_ok());
        // A Photoshop header claiming 10000 x 10000 (no pixel data follows).
        let mut big = b"8BPS\x00\x01\x00\x00\x00\x00\x00\x00\x00\x03".to_vec();
        big.extend(10000u32.to_be_bytes());
        big.extend(10000u32.to_be_bytes());
        big.extend([0u8; 16]);
        let e = room_to_open(&big, None, budget).unwrap_err();
        assert!(e.contains("enough memory"), "{e}");
    }
}

/// UX-376: why a new picture or a new size of `w` x `h` is refused, with
/// the limit; None when it fits. ("Incorrect parameters." said nothing of
/// what was wrong with 20000 x 20000.)
fn size_refusal(w: usize, h: usize) -> Option<String> {
    if w == 0 || h == 0 {
        return Some(tr("Width and height must be at least 1 pixel.").to_string());
    }
    let pixels = w.saturating_mul(h);
    (pixels > MAX_PIXELS).then(|| {
        tr_args(
            "A picture can have at most {max} megapixels; {w} × {h} would be {mp}.",
            &[
                ("max", &(MAX_PIXELS / 1_000_000)),
                ("w", &w),
                ("h", &h),
                ("mp", &pixels.div_ceil(1_000_000)),
            ],
        )
    })
}

#[cfg(test)]
mod size_refusal_tests {
    use super::*;

    /// UX-376: a size past the limit is refused with the limit and the
    /// size's own megapixels; a zero side with the least allowed; a size
    /// that fits, not at all.
    #[test]
    fn a_size_past_the_limit_is_refused_with_the_limit() {
        assert_eq!(size_refusal(6000, 4000), None);
        assert_eq!(size_refusal(10000, 10000), None, "the limit itself fits");
        let e = size_refusal(20000, 20000).unwrap();
        assert!(e.contains("at most 100 megapixels"), "{e}");
        assert!(e.contains("20000 × 20000 would be 400"), "{e}");
        // Just over: said as 101, never as the 100 that is allowed.
        assert!(size_refusal(10001, 10000).unwrap().contains("would be 101"));
        assert!(size_refusal(0, 500).unwrap().contains("at least 1 pixel"));
    }
}

/// The Eyedropper on a fully transparent spot (it keeps the color).
const TRANSPARENT_PICK: &str = n_("That spot is transparent: it has no color to pick.");

/// The status bar's pixel readout: where, and its color, or that it is
/// transparent (its color channels mean nothing there).
fn pixel_readout(x: usize, y: usize, [r, g, b]: crate::core::Rgb, alpha: u8) -> String {
    match alpha {
        0 => format!("{x}, {y}   {}", tr("transparent")),
        255 => format!("{x}, {y}   R{r} G{g} B{b}"),
        a => format!(
            "{x}, {y}   R{r} G{g} B{b} A{}%",
            (a as u32 * 100 + 127) / 255
        ),
    }
}

#[cfg(test)]
mod readout_tests {
    #[test]
    fn transparent_pixels_say_so() {
        assert_eq!(
            super::pixel_readout(3, 4, [255; 3], 0),
            "3, 4   transparent"
        );
        assert_eq!(
            super::pixel_readout(3, 4, [1, 2, 3], 255),
            "3, 4   R1 G2 B3"
        );
        assert_eq!(
            super::pixel_readout(3, 4, [1, 2, 3], 128),
            "3, 4   R1 G2 B3 A50%"
        );
    }
}

const COLOR_RANGE_EMPTY: &str = n_(
    "No pixels are close to that color. Pick a color from the picture with the Eyedropper, or raise Fuzziness.",
);

/// UX-86, B-9: the brush's status line, for the effect it paints
/// with: Clone and Push say what they do and how to start.
fn brush_hint(effect: &str) -> &'static str {
    if effect == "Push" {
        tr(
            "Push drags the pixels under the brush along the stroke: size sets how much, a soft edge blends it back in · right-drag restores the original",
        )
    } else if effect == "Clone" {
        tr(
            "Clone copies one spot of the picture onto another: Shift-click the spot to copy from, then paint where it should go · right-drag restores the original",
        )
    } else {
        tr(
            "Paint with the effect · right-drag restores the original · choose Clone in Effect to copy one spot onto another",
        )
    }
}

#[cfg(test)]
mod brush_hint_tests {
    /// UX-86: Clone is explained where it is used.
    #[test]
    fn the_clone_hint_explains_cloning() {
        let c = super::brush_hint("Clone");
        assert!(c.starts_with("Clone copies one spot of the picture onto another: Shift-click the spot to copy from"), "{c}");
        let other = super::brush_hint("Blur");
        assert!(
            !other.contains("clone source") && other.contains("choose Clone"),
            "{other}"
        );
    }
}

fn preset_params(p: &(&str, &str, &str)) -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_str(p.2).unwrap_or_default()
}

/// A choice in the brush's options bar.
enum BrushPick {
    Preset(usize),
    Recent(usize),
    Any,
    Settings,
}

/// What the brush paints with: its effect and, for a catalog operation, the
/// operation and its settings.
type BrushWith = (
    Pending,
    Option<(
        &'static Operation,
        serde_json::Map<String, serde_json::Value>,
    )>,
);

#[derive(Clone)]
struct Pending {
    cmd: Cmd,
    params: OpParams,
}

/// What an operation works on: the selected pixels, and the selection (for
/// the soft-edge weights, computed off the UI thread) unless it is the
/// whole image.
#[derive(Clone)]
struct Chosen {
    selected: Mask,
    selection: Option<(Selection, sel::Edge)>,
    scope: Scope,
}

/// Painting with the brush. Operations that allow it are computed once for
/// the whole image when the session starts (see `apply::pen_once`); dabs
/// reveal that result.
struct BrushSession {
    doc: u64,
    version: u64,
    effect: u64,
    /// The image when the session started: filters read from it, so strokes
    /// don't compound; the right button restores it.
    backup: Image,
    processed: Option<Image>,
    preparing: Option<Receiver<Image>>,
    /// OM-14: an effect made where the brush goes, a square at a time
    /// (`processed` starts as the picture and a square becomes the effect
    /// the first time a dab touches it).
    lazy: Option<LazySquares>,
    /// Brush events held back, in order, until the squares the first of
    /// them paints on are made.
    deferred: std::collections::VecDeque<Deferred>,
    stroke: Option<sel::Stroke>,
    last: Option<egui::Pos2>,
    /// The pressure at `last` (UX-274).
    last_pressure: f32,
    erase: bool,
    clone_ref: Option<egui::Pos2>,
    clone_offset: Option<(i64, i64)>,
    /// The layer painted on is fully opaque (no coverage to lay down).
    opaque: bool,
}

/// A brush event held back while the squares it paints on are made.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
enum Deferred {
    Down(bool),
    Dab(egui::Pos2, f32),
    Up,
}

/// OM-14: the squares of a picture, made when a dab first reaches them.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct LazySquares {
    op: &'static Operation,
    params: serde_json::Map<String, serde_json::Value>,
    cols: usize,
    rows: usize,
    done: Vec<bool>,
    /// Why a square could not be made (said once).
    failed: Option<String>,
    /// Make the squares next to the stroke ahead (off only in a test that
    /// counts the squares a stroke touches).
    prefetching: bool,
    /// The squares next to the stroke, made ahead by a worker while the
    /// brush moves (the newest wish replaces the older one).
    ahead: Option<Ahead>,
}

/// A worker making squares ahead of the brush (OM-14).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct Ahead {
    wanted: std::sync::Arc<(std::sync::Mutex<Option<Vec<usize>>>, std::sync::Condvar)>,
    made: Receiver<(usize, Result<Image, String>)>,
    /// Squares asked for and not yet taken back.
    pending: std::collections::HashSet<usize>,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
impl Drop for Ahead {
    fn drop(&mut self) {
        // An empty wish ends the worker.
        let (lock, cv) = &*self.wanted;
        if let Ok(mut w) = lock.lock() {
            *w = Some(Vec::new());
            cv.notify_all();
        }
    }
}

/// The side of a square of a locally made effect, in pixels.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
const SQUARE: usize = 256;

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
impl LazySquares {
    fn new(
        op: &'static Operation,
        params: serde_json::Map<String, serde_json::Value>,
        w: usize,
        h: usize,
    ) -> Self {
        let (cols, rows) = (w.div_ceil(SQUARE), h.div_ceil(SQUARE));
        LazySquares {
            op,
            params,
            cols,
            rows,
            done: vec![false; cols * rows],
            prefetching: true,
            failed: None,
            ahead: None,
        }
    }

    /// The rectangle of square `i`.
    fn square_at(cols: usize, i: usize, w: usize, h: usize) -> crate::core::Rect {
        let (tx, ty) = (i % cols, i / cols);
        crate::core::Rect {
            x: tx * SQUARE,
            y: ty * SQUARE,
            w: SQUARE.min(w - tx * SQUARE),
            h: SQUARE.min(h - ty * SQUARE),
        }
    }

    /// The squares `r` touches that are not made yet.
    fn missing(&self, r: crate::core::Rect) -> Vec<usize> {
        if r.w == 0 || r.h == 0 {
            return Vec::new();
        }
        let mut list = Vec::new();
        for ty in r.y / SQUARE..=((r.y + r.h - 1) / SQUARE).min(self.rows - 1) {
            for tx in r.x / SQUARE..=((r.x + r.w - 1) / SQUARE).min(self.cols - 1) {
                let i = ty * self.cols + tx;
                if !self.done[i] {
                    list.push(i);
                }
            }
        }
        list
    }

    /// Asks the worker (started on the first call) for `needed`, then for
    /// the squares around `around` (nearest first, when prefetching),
    /// dropping what it had not begun.
    #[cfg(not(target_arch = "wasm32"))]
    fn want(&mut self, needed: Vec<usize>, around: Option<crate::core::Rect>, backup: &Image) {
        let mut list = needed;
        if let Some(r) = around.filter(|r| r.w > 0 && r.h > 0 && self.prefetching) {
            let (x0, x1) = (r.x / SQUARE, (r.x + r.w - 1) / SQUARE);
            let (y0, y1) = (r.y / SQUARE, (r.y + r.h - 1) / SQUARE);
            let mut ring: Vec<usize> = Vec::new();
            for ty in y0.saturating_sub(1)..=(y1 + 1).min(self.rows - 1) {
                for tx in x0.saturating_sub(1)..=(x1 + 1).min(self.cols - 1) {
                    let i = ty * self.cols + tx;
                    if !self.done[i] && !list.contains(&i) {
                        ring.push(i);
                    }
                }
            }
            // The ring around the dab, nearest first.
            let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
            let cols = self.cols;
            ring.sort_by(|&a, &b| {
                let d = |i: usize| {
                    let (dx, dy) = ((i % cols) as f32 - cx, (i / cols) as f32 - cy);
                    dx * dx + dy * dy
                };
                d(a).total_cmp(&d(b))
            });
            list.extend(ring);
        }
        if list.is_empty() {
            return;
        }
        if self.ahead.is_none() {
            let wanted = std::sync::Arc::new((
                std::sync::Mutex::new(None::<Vec<usize>>),
                std::sync::Condvar::new(),
            ));
            let (tx, made) = mpsc::channel();
            let (op, params, cols) = (self.op, self.params.clone(), self.cols);
            let (src, w) = (backup.clone(), wanted.clone());
            std::thread::spawn(move || {
                let (lock, cv) = &*w;
                loop {
                    let next = {
                        let Ok(mut g) = lock.lock() else { return };
                        loop {
                            match g.take() {
                                Some(v) if v.is_empty() => return,
                                Some(mut v) => {
                                    let first = v.remove(0);
                                    if !v.is_empty() {
                                        *g = Some(v);
                                    }
                                    break first;
                                }
                                None => match cv.wait(g) {
                                    Ok(x) => g = x,
                                    Err(_) => return,
                                },
                            }
                        }
                    };
                    let sq = Self::square_at(cols, next, src.w, src.h);
                    let made = catalog::local_region(op, &params, &src, sq);
                    if tx.send((next, made)).is_err() {
                        return;
                    }
                }
            });
            self.ahead = Some(Ahead {
                wanted,
                made,
                pending: Default::default(),
            });
        }
        if let Some(a) = &mut self.ahead {
            a.pending = list.iter().copied().collect();
            let (lock, cv) = &*a.wanted;
            if let Ok(mut g) = lock.lock() {
                *g = Some(list);
                cv.notify_all();
            }
        }
    }

    /// Takes the squares the worker has made into `processed`; how many.
    #[cfg(not(target_arch = "wasm32"))]
    fn take_ahead(
        &mut self,
        backup: &Image,
        processed: &mut Image,
        mode: crate::engine::blend::BlendMode,
    ) -> usize {
        let Some(a) = &mut self.ahead else { return 0 };
        let mut n = 0;
        while let Ok((i, made)) = a.made.try_recv() {
            a.pending.remove(&i);
            if self.done[i] {
                continue;
            }
            let made = match made {
                Ok(m) => m,
                Err(e) => {
                    // The square stays as the picture was; the stroke goes on.
                    self.done[i] = true;
                    self.failed = Some(e);
                    continue;
                }
            };
            let sq = Self::square_at(self.cols, i, backup.w, backup.h);
            let blended =
                crate::engine::blend::Mix { mode, opacity: 100 }.apply(&backup.crop(sq), made);
            for y in 0..sq.h {
                processed.row_mut(sq.y + y)[sq.x..sq.x + sq.w].copy_from_slice(blended.row(y));
            }
            self.done[i] = true;
            n += 1;
        }
        n
    }

    /// Is the worker still making squares?
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn working(&self) -> bool {
        self.ahead.as_ref().is_some_and(|a| !a.pending.is_empty())
    }

    /// Makes the squares `r` touches that are not made yet, from `backup`,
    /// blended by `mode` into `processed`.
    #[cfg(not(target_arch = "wasm32"))]
    fn fill(
        &mut self,
        r: crate::core::Rect,
        backup: &Image,
        processed: &mut Image,
        mode: crate::engine::blend::BlendMode,
    ) -> Result<(), String> {
        if r.w == 0 || r.h == 0 {
            return Ok(());
        }
        for ty in r.y / SQUARE..=(r.y + r.h - 1) / SQUARE {
            for tx in r.x / SQUARE..=(r.x + r.w - 1) / SQUARE {
                if self.done[ty * self.cols + tx] {
                    continue;
                }
                let sq = Self::square_at(self.cols, ty * self.cols + tx, backup.w, backup.h);
                let made = catalog::local_region(self.op, &self.params, backup, sq)?;
                let blended =
                    crate::engine::blend::Mix { mode, opacity: 100 }.apply(&backup.crop(sq), made);
                for y in 0..sq.h {
                    processed.row_mut(sq.y + y)[sq.x..sq.x + sq.w].copy_from_slice(blended.row(y));
                }
                self.done[ty * self.cols + tx] = true;
            }
        }
        Ok(())
    }
}

struct Placing {
    frag: Fragment,
    rect: egui::Rect,
    tex: TextureHandle,
    /// L-10 (paste): placed on a new layer above the active one, as
    /// Photoshop pastes (not into the active layer).
    to_layer: bool,
}

enum State {
    Idle,
    Rubber {
        pending: Pending,
        roi: Rect,
        from: Option<egui::Pos2>,
        to: Option<egui::Pos2>,
    },
    Place(Placing),
}

enum Dialog {
    Op(Cmd, OpParams),
    /// An operation from the catalog, with a generated dialog.
    Catalog(
        &'static Operation,
        serde_json::Map<String, serde_json::Value>,
    ),
    /// File › Export.
    Export(formats::Export),
    /// Changing an adjustment layer (shown live; one history step on
    /// Apply, none on Cancel).
    Adjust {
        layer: u64,
        op: &'static Operation,
        params: serde_json::Map<String, serde_json::Value>,
        original: serde_json::Map<String, serde_json::Value>,
    },
    /// A new or changed text layer.
    TextLayer(text_ui::TextEdit),
    /// UX-299: File › New collage.
    Collage(Box<collage_ui::State>),
    /// UX-389: File › New from a layout.
    Layout(Box<layout_ui::State>),
    /// UX-392: File › Passport photo….
    #[cfg(not(target_arch = "wasm32"))]
    Passport(Box<passport_ui::State>),
    /// UX-391: File › Resize design for….
    Reflow(reflow_ui::State),
    WandOptions,
    /// UX-148: Select › Modify › Expand, Contract, Smooth or Border, with
    /// the amount in pixels.
    ModifySelection(crate::engine::Modify, usize),
    /// UX-151: Select › Save selection…: the name.
    SaveSelection(String),
    /// OM-2: Select › By words…: the words.
    SelectWords(String),
    /// UX-159: View › Add guide…: vertical or horizontal, and where.
    AddGuide(bool, String),
    /// UX-150: Select › Color Range…: the color and the fuzziness.
    ColorRange(crate::core::Rgb, i32),
    /// UX-306: Select › Gradient…: the area of a graduated or radial filter.
    Gradient(crate::engine::workspace::Gradient),
    /// Save As in the browser: the download's file name, and why the last
    /// one typed could not be used (UX-256).
    #[cfg(target_arch = "wasm32")]
    SaveName(String, Option<String>),
}

/// An operation running on a worker thread.
struct Job {
    doc: u64,
    title: &'static str,
    /// An undo step was recorded for it (dropped again if it fails).
    recorded: bool,
    /// A fill: where it applies (a transparent layer gains coverage there).
    fill: Option<Mask>,
    /// UX-205: how much of the layer it makes transparent (Cutout).
    clear: Option<Mask>,
    /// W-24: the Undo step to record when the new layers arrive, taking
    /// the old ones then (not copied before the job).
    stack_undo: Option<&'static str>,
    rx: Receiver<Result<(Output, LcgRand), String>>,
    /// UX-175: the panel whose Apply started it, to reopen with the error
    /// if it fails (spec/Panel.agda, apply-failed).
    reopen: Option<(
        &'static Operation,
        serde_json::Map<String, serde_json::Value>,
    )>,
}

/// What a job produces: the active layer's new pixels, or new layers
/// (geometry on a layered image).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
enum Output {
    Pixels(Image),
    /// L-111: a 16-bit layer's new pixels with their fractions.
    PixelsDeep(Image, crate::depth::Deep),
    Layers(Stack),
    /// A new selection (from a model), combined with the current one.
    Selection(Mask, crate::engine::Combine),
    /// A mask for the active layer (Remove background).
    LayerMask(Mask),
    /// An agent's tool call, worked out on a copy of the image: its reply,
    /// and the copy's layers and selection afterwards with the History
    /// labels of what changed.
    Agent {
        reply: Option<String>,
        after: Option<agent::After>,
    },
}

/// Live preview of the open dialog's operation, shown on the canvas.
#[derive(Default)]
struct Preview {
    /// Parameters of the result in `img`.
    key: String,
    img: Option<Image>,
    tex: Option<TextureHandle>,
    /// The job: None back when the operation failed (UX-175).
    computing: Option<(String, Receiver<Result<Image, String>>)>,
    doc: u64,
    version: u64,
    /// The texture is smoothed (the picture is zoomed out), like the
    /// document's own, so the preview looks as the result will.
    /// W-24: the reduction its texture was made at (UX-161), as the
    /// picture's; a full-size texture of a large picture took seconds.
    mip: usize,
    linear: bool,
    /// `img` is a quick preview of a smaller copy (UX-56): the picture's
    /// size, to draw it over; the full-size one follows.
    proxy_of: Option<(usize, usize)>,
    /// The job running is such a quick one.
    computing_proxy: bool,
    /// When the parameters last changed (the full-size preview waits for
    /// them to rest).
    changed: (String, f64),
    /// The parameters whose preview failed: not tried again until they
    /// change.
    failed: String,
    /// When the job in `computing` started.
    started: f64,
    /// The preview is on the graphics card (UX-319): this is its texture;
    /// there is no `img`.
    native: Option<egui::TextureId>,
    /// How long the last job took, seconds: a quick one (of a smaller
    /// copy), and a full-size one; 0 before there was one (UX-56).
    took: [f64; 2],
    /// New settings are waiting for the pointer to be let go (UX-56).
    held: bool,
    /// How many quick previews have been shown (UX-56, UX-428).
    quick_shown: usize,
}

/// UX-56: a preview that took longer than this (seconds) is not made again
/// while a slider or a handle is being dragged, only when it is let go.
const SLOW_PREVIEW: f64 = 0.3;

/// UX-56: whether settings changed during a drag wait for its end: a
/// preview that took `took` seconds last time would lag behind the drag
/// and hold up the one wanted when it ends.
fn waits_for_release(dragging: bool, took: f64) -> bool {
    dragging && took > SLOW_PREVIEW
}

pub struct App {
    egui: egui::Context,
    assets: Assets,
    docs: Vec<Doc>,
    active: usize,
    next_id: u64,
    tools: Tools,
    /// UX-266: the tool each toolbox slot shows (the group's last used),
    /// and the slot whose flyout is open.
    slot_tool: [Tool; tools::GROUPS.len()],
    flyout: Option<usize>,
    params: OpParams,
    show_toolbox: bool,
    state: State,
    dialog: Option<Dialog>,
    interaction: Interaction,
    job: Option<Job>,
    rng: LcgRand,
    fonts: Option<Vec<FontEntry>>,
    preview: Preview,
    /// The graphics card's compute side, where there is one (UX-319).
    gpu: Option<gpu_preview::GpuPreview>,
    /// UX-324: the canvas on an HDR screen.
    hdr: Option<hdr_screen::HdrScreen>,
    show_preview: bool,
    hover: Option<(usize, usize)>,
    /// A problem, shown to the person as a toast (UX-318).
    message: Option<String>,
    /// The toast showing `message`.
    toast: Option<Toast>,
    /// Good news for the status bar (normal color), until the time given.
    notice: Option<(String, f64)>,
    /// When a Paste event or a V release last started a paste (UX-1).
    paste_at: f64,
    /// The image whose close is awaiting Save / Don't save / Cancel (UX-4).
    closing: Option<u64>,
    /// Help › Keyboard shortcuts is showing (UX-11).
    show_shortcuts: bool,
    /// A mask stroke is under way: where its last dab was (UX-37).
    mask_stroke: Option<Option<egui::Pos2>>,
    /// The window's width class was looked at (a phone starts without the panel).
    phone_checked: bool,
    /// The text being typed, drawn on the picture: (what it was made from, texture) (UX-36).
    text_preview: Option<(u64, TextureHandle)>,
    /// Files that could not be opened in a row: (name, empty) (UX-18).
    failed_to_open: Vec<(String, bool)>,
    /// UX-18: the note of a picture just opened (incomplete, …),
    /// kept in front of a failure that follows it.
    open_note: Option<String>,
    /// What the last failure to open said, to tell when the message still is it.
    open_said: Option<String>,
    /// The operation the panel showed last frame (UX-8).
    shown_op: Option<String>,
    /// Whether a V key press is awaiting its release (UX-1).
    v_down: bool,
    about: bool,
    /// UX-327: the window on what only the desktop app does is open (at
    /// the feature named).
    desktop_teaser: Option<Option<&'static str>>,
    /// D-13: the release notes window is open.
    release_notes: bool,
    /// UX-148: the last Select › Modify amount, offered again.
    modify_amount: usize,
    /// UX-150: the last Color Range fuzziness, offered again.
    color_range_fuzz: i32,
    /// UX-306: the last Gradient selection's settings, offered again.
    gradient: crate::engine::workspace::Gradient,
    /// AS-88: a generative command's window, while it is open.
    generative: Option<generative_ui::Form>,
    /// G-4: Straighten's corners to fill with the picture model next.
    corners_after: Option<generative_ui::CornersAfter>,
    splash_until: f64,
    recent: Vec<PathBuf>,
    files: platform::Files,
    /// The .cube file loaded into Color lookup.
    cube_name: String,
    /// What Export's file will weigh (UX-59).
    export_size: Option<export_ui::ExportSize>,
    /// #615: the target size in File › Export and the fitting run.
    export_fit: export_ui::ExportFit,
    /// F-29: an AVIF being made in the browser's worker: the file's name
    /// and where its bytes will come from.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    export_job: Option<(String, ExportBytes)>,
    /// The canvas banner's words this frame, for tests.
    banner: Option<String>,
    /// Paste-from parameters while the file picker is open.
    paste_params: Option<OpParams>,
    brush_effect: Pending,
    /// What the brush painted with before the Clone stamp was taken up
    /// (UX-321).
    brush_before_clone: Option<BrushWith>,
    /// Off only in a test that counts the squares a stroke touches (OM-14).
    brush_no_prefetch: bool,
    /// A catalog operation as the brush's effect instead (C-6).
    brush_op: Option<(
        &'static Operation,
        serde_json::Map<String, serde_json::Value>,
    )>,
    /// Operations recently used as the brush's effect, newest first.
    brush_recent: Vec<(
        &'static Operation,
        serde_json::Map<String, serde_json::Value>,
    )>,
    /// The selector's text, this frame.
    brush_name: String,
    effect_gen: u64,
    /// UX-175: why the panel's last Apply failed: the operation, its
    /// settings then, and the message.
    /// what a failed preview said, taken back when its panel closes.
    preview_said: Option<String>,
    /// UX-196: the panel footer's place, pinned under the scrolling
    /// settings, while the dock is drawn; whether a footer used it.
    footer_slot: Option<egui::Ui>,
    footer_drawn: bool,
    /// UX-197: the clipboard tests see, in place of the system's.
    #[cfg(not(target_arch = "wasm32"))]
    test_clipboard: Option<(Image, Mask)>,
    panel_error: Option<(
        &'static str,
        serde_json::Map<String, serde_json::Value>,
        String,
    )>,
    /// UX-179: the name being typed for Save brush…, while it is open.
    brush_save_name: Option<String>,
    /// UX-177: the Ruler's line on a document (its id, the ends).
    ruler: Option<(u64, egui::Pos2, egui::Pos2)>,
    /// UX-178: File › Batch convert…, while open.
    #[cfg(not(target_arch = "wasm32"))]
    batch: Option<batch::Dialog>,
    /// #618: File › Export for platforms…, while open.
    #[cfg(not(target_arch = "wasm32"))]
    platforms: Option<platforms::Dialog>,
    /// #631: File › Check for a store…, while open.
    marketplace: Option<marketplace_ui::Dialog>,
    /// #640: File › Suggest alt text…, while open.
    #[cfg(not(target_arch = "wasm32"))]
    alt_text: Option<alt_ui::State>,
    /// #637: Edit › Take snapshot…: the name, while the window is open.
    snapshot_name: Option<String>,
    brush: Option<BrushSession>,
    /// A menu or popup was open when the frame started (Esc closes it
    /// before the canvas sees the key).
    popup_was_open: bool,
    /// A menu or popup was open as the last frame ended.
    popup_last: bool,
    /// UX-374: Undo or Redo from a tap with several fingers, run after the
    /// canvas's events.
    tap_cmd: Option<Cmd>,
    /// Last settings text written, to save only on change.
    saved_settings: String,
    /// UX-167: the gradients of the last .grd file loaded into Gradient map,
    /// to choose from.
    grd: Option<(String, Vec<formats::presets::PresetGradient>)>,
    /// The local MCP endpoint, while agents are allowed.
    #[cfg(not(target_arch = "wasm32"))]
    agent: Option<agent::AgentServer>,
    /// The last thing an agent did, and when (seconds of app time).
    #[cfg(not(target_arch = "wasm32"))]
    agent_activity: Option<(String, f64)>,
    /// The docked operation panel.
    panel: shell::Panel,
    gallery: shell::Gallery,
    looks: looks_ui::Looks,
    settings_warned: bool,
    /// The open panel's button reads "Use for brush" (the Brush tool is
    /// active and the operation can paint): the preview banner says so.
    panel_for_brush: bool,
    /// UX-424: the settings each operation was last applied with from its
    /// panel in this session: its panel opens with them.
    applied: std::collections::HashMap<&'static str, serde_json::Map<String, serde_json::Value>>,
    /// UX-424: the same for the window or tile of the older panels, which
    /// share one size.
    applied_size: std::collections::HashMap<Cmd, crate::ops::filters::FilterSize>,
    /// UX-422: the operation was chosen in the brush's own selector (Any
    /// operation…, Settings…), so it is for the brush; one chosen in a
    /// menu or the search is for the picture, whatever the tool.
    brush_asked: bool,
    /// The search open from the brush's selector has run its choice: the
    /// operation opening now is for the brush.
    brush_next: bool,
    /// UX-422: the panel offers "Use for brush" beside Apply, and it was
    /// pressed.
    pub(super) offer_brush: bool,
    pub(super) brush_pressed: bool,
    /// The open images kept for the next session.
    session: session_ui::Keeper,
    /// The Move tool's outline: (doc, version, layer) and its bounds.
    move_bounds_cache: Option<((u64, u64, usize), Option<crate::core::Rect>)>,
    /// M-9: the transform open on the Move tool, if one is.
    transform: Option<TransformSession>,
    /// The command palette, while open.
    palette: Option<shell::Palette>,
    /// The second view's zoom, while it is shown.
    split: Option<f32>,
    /// The second view has just been opened: it shows the middle of the
    /// main view's picture area (UX-99).
    second_fresh: bool,
    /// The window title last sent (UX-130).
    window_title: Option<String>,
    /// UX-118: the run of arrow-key nudges in progress: picture, layer,
    /// when it last moved, and the History steps after it.
    nudge_run: Option<(u64, u64, f64, usize)>,
    /// Blend of the operation about to run (set by the panel's Apply).
    next_mix: Mix,
    /// The Layers panel's opacity slider while dragged, and its name field
    /// while typed in.
    layer_opacity: Option<u8>,
    /// L-135: the styles Copy layer style took.
    style_clipboard: Vec<crate::engine::styles::LayerStyle>,
    layer_name: Option<String>,
    /// Layer thumbnails by (image, layer), with what they were made from.
    layer_thumbs: layers_ui::Thumbs,
    /// The histogram shown by Curves and Levels, and what it was made from
    /// (image, version or adjustment layer).
    hist: Option<((u64, u64), Arc<tone_ui::Histogram>)>,
    /// UX-305: the histogram of the preview shown, by the preview's key and size.
    preview_hist: Option<((String, usize, usize), Arc<tone_ui::Histogram>)>,
    /// UX-307: the clipping overlay texture and what it was made from.
    clip_overlay: Option<(String, TextureHandle)>,
    /// The crop tool's frame (for one image version).
    crop: Option<crop::CropBox>,
    crop_aspect: crop::Aspect,
    /// UX-295: the target chosen for the crop: 0 none, else 1 + its place in `crop::FITS`.
    crop_fit: usize,
    /// The prompt bar's assistant.
    #[cfg(not(target_arch = "wasm32"))]
    assist: assistant_ui::Assist,
    #[cfg(target_arch = "wasm32")]
    web_assist: web_assist::WebAssist,
    discovery: provider_ui::Discovery,
    onboarding: onboarding::Onboarding,
    #[cfg(not(target_arch = "wasm32"))]
    _model_guard: crate::assistant::local::StopOnDrop,
    /// An agent waiting for its tool call to finish off the UI thread, and
    /// agents' requests that wait for it.
    agent_waiting: Option<(std::sync::mpsc::Sender<Option<String>>, String)>,
    /// L-101: Delete with a group active asks: its contents too, or not.
    /// Holds the picture and the group asked about; the question closes
    /// when either is no longer the active one (an undo, say).
    delete_group_prompt: Option<(usize, u64)>,
    /// UX-257: the options bar as last drawn (where, scrolled how far,
    /// whether it overflows), and a touch swipe on it.
    bar: (egui::Rect, f32, bool),
    bar_swipe: Option<BarSwipe>,
    /// a macro being recorded, one playing, and the name asked for
    /// when recording stops.
    recording: Option<macros_ui::Recording>,
    player: Option<macros_ui::Player>,
    macro_name: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    agent_queue: std::collections::VecDeque<agent::Request>,
    /// The browser assistant's calls that wait for an offloaded one (W-24).
    #[cfg(target_arch = "wasm32")]
    web_queue: std::collections::VecDeque<(String, std::sync::mpsc::Sender<Option<String>>)>,
    /// The GUI driver, when started with --driver (testing), or on the
    /// web with `?driver` (W-22).
    driver: Option<Arc<driver::Shared>>,
    /// W-26: the widget tree mirrored into the page (always, on the web),
    /// and the tree it reads.
    #[cfg(target_arch = "wasm32")]
    a11y: Option<(web_a11y::Mirror, Arc<driver::Shared>)>,
    /// A model download the user is being offered.
    #[cfg(not(target_arch = "wasm32"))]
    model_download: Option<ai_ui::ModelDownload>,
    /// Tests: the on-device models count as not downloaded.
    #[cfg(not(target_arch = "wasm32"))]
    models_hidden_for_test: bool,
    /// UX-259: the open panel's Apply is pressed on the next frame (its
    /// model has just been downloaded).
    apply_now: bool,
    /// UX-330: how many spots each paint stroke in the Heal spots panel
    /// added, for Undo last.
    heal_groups: Vec<usize>,
    /// UX-332: how far Red eye looks for the pupil around a click (the
    /// size of the circle, in pixels).
    red_eye_size: u32,
}

/// The largest side of the copy a quick preview is made on (UX-56).
const PROXY_SIDE: usize = 2048;
/// UX-428: a picture of more pixels than this that is seen smaller than
/// it is previews first on a copy the size it is seen at.
const QUICK_PIXELS: usize = 1_000_000;
/// UX-428: the smallest side of that copy.
const QUICK_MIN_SIDE: usize = 512;

/// UX-56, UX-428: the longer side of the copy a quick preview is made on,
/// for a picture `w` × `h` whose longer side is seen `seen` screen pixels
/// long; None: it previews at full size at once. The side is rounded up
/// so that a small zoom keeps it. UX-430: an operation `slow` to preview
/// on a picture seen at about its size or larger previews first on a copy
/// half its size, sharp a moment later.
fn quick_side(w: usize, h: usize, seen: f32, slow: bool) -> Option<usize> {
    let longer = w.max(h);
    if w * h <= QUICK_PIXELS || !seen.is_finite() {
        return None;
    }
    let side = |len: usize| {
        len.max(QUICK_MIN_SIDE)
            .next_multiple_of(256)
            .min(PROXY_SIDE)
    };
    // Not for a copy nearly as large as the picture: that saves little.
    let worth = |s: usize| s * 4 <= longer * 3;
    let seen_side = side(seen.max(0.0).ceil() as usize);
    if worth(seen_side) {
        Some(seen_side)
    } else {
        Some(side(longer / 2)).filter(|&s| slow && worth(s))
    }
}

/// Does `op`'s panel show a live preview (UX-54, OM-15): every operation
/// except the two that change the picture's size or shape with a model,
/// Enlarge and Scan document, which run on Apply.
pub(crate) fn previews(op: &Operation) -> bool {
    // UX-425: Perspective shows its frame on the picture, not the result.
    !matches!(op.name, "upscale" | "scan_document" | "perspective")
}

/// OM-15: the side of the square of the picture a model effect that works
/// on small neighborhoods (Denoise) is previewed on, around the middle of
/// what the view shows, at full size; it takes seconds to make, not the
/// minute of the whole picture.
const MODEL_PREVIEW_SIDE: usize = 768;
/// G-6: the largest picture (pixels) whose preview Apply takes on the page's
/// own thread; a phone photo of 12 megapixels is under it.
const PREVIEW_COMMIT_MAX: usize = 12_500_000;

/// OM-15: where `op`'s preview is made, when not on the whole picture: the
/// square around `center`, its position rounded so that a small pan keeps
/// the preview that is there.
fn preview_region(op: &Operation, center: (f32, f32), w: usize, h: usize) -> Option<Rect> {
    if !matches!(op.name, "denoise" | "jpeg_ai")
        || w * h <= MODEL_PREVIEW_SIDE * MODEL_PREVIEW_SIDE * 2
    {
        return None;
    }
    let side_w = MODEL_PREVIEW_SIDE.min(w);
    let side_h = MODEL_PREVIEW_SIDE.min(h);
    let snap = |c: f32, side: usize, len: usize| -> usize {
        let cell = 256.0;
        let c = (c / cell).round() * cell;
        ((c - side as f32 / 2.0).max(0.0) as usize).min(len - side)
    };
    Some(Rect {
        x: snap(center.0, side_w, w),
        y: snap(center.1, side_h, h),
        w: side_w,
        h: side_h,
    })
}

/// G-7: Straighten with its corners filled in (on Apply only).
fn fills_corners(op: &Operation, params: &serde_json::Map<String, serde_json::Value>) -> bool {
    op.name == "straighten" && params.get("corners").and_then(|v| v.as_str()) == Some("fill_in")
}

fn catalog_key(op: &Operation, params: &serde_json::Map<String, serde_json::Value>) -> String {
    format!("{} {}", op.name, serde_json::Value::Object(params.clone()))
}

/// What a command's undo step and progress are called.
fn job_title(cmd: Cmd) -> &'static str {
    // History says what happened, not just the brush effect's name.
    if cmd == Cmd::FillPlain {
        n_("Fill with color")
    } else if cmd.title().is_empty() {
        n_("Processing")
    } else {
        cmd.title()
    }
}

/// M-9: a transform open on the Move tool: the active unit's layers as
/// they were when the first handle drag opened it, and the transform
/// composed since; the picture shows the result resampled from them, with
/// no history step until it closes (Enter, another tool, layer, image or
/// command: one step; Escape or Undo: none).
struct TransformSession {
    doc: u64,
    layer: u64,
    /// The image's history steps when it opened: another step recorded
    /// meanwhile (an agent's command) ends the session as it is.
    steps: usize,
    original: Vec<(usize, crate::engine::layers::Layer)>,
    selection: Option<Selection>,
    /// The selection's coverage, for the command (M-11).
    cover: Option<Mask>,
    /// The frame when it opened (M-7).
    bounds: crate::core::Rect,
    affine: crate::ops::transform::Affine,
    /// Whether the picture had unsaved changes when it opened.
    modified: bool,
    /// The panel or dialog open when it opened (`dialog_key`): opening
    /// another one closes the transform first (M-9).
    panel: Option<String>,
    /// M-9 (#453): on a big picture seen reduced, a drag is shown on a
    /// reduced copy; the picture itself is resampled once, when the drag
    /// ends.
    quick: Option<QuickTransform>,
    /// The picture does not show `affine` yet (the drag is shown quick).
    behind: bool,
}

/// A transform's drag shown on a copy of the picture `f` times smaller.
struct QuickTransform {
    f: usize,
    base: Stack,
    cover: Option<Mask>,
    tex: Option<egui::TextureHandle>,
}

/// M-9: a drag on a picture of at least this many pixels, seen at half
/// size or less, is shown on a reduced copy while it is made.
const QUICK_TRANSFORM_PIXELS: usize = 2_000_000;

/// Which panel or dialog is open, to tell when another one opens.
fn dialog_key(d: &Option<Dialog>) -> Option<String> {
    Some(match d.as_ref()? {
        Dialog::Op(cmd, _) => format!("op {}", cmd.title()),
        Dialog::Catalog(op, _) => format!("catalog {}", op.name),
        Dialog::Adjust { layer, .. } => format!("adjust {layer}"),
        other => format!("{:?}", std::mem::discriminant(other)),
    })
}

fn edge(e: tools::Edge) -> sel::Edge {
    match e {
        tools::Edge::Sharp => sel::Edge::Sharp,
        tools::Edge::Low => sel::Edge::SmoothLow,
        tools::Edge::Medium => sel::Edge::SmoothMedium,
        tools::Edge::High => sel::Edge::SmoothHigh,
    }
}

/// `profile`: the picture's color space, for the screen (F-4).
fn fragment_texture(
    ctx: &egui::Context,
    f: &Fragment,
    profile: Option<&std::sync::Arc<Vec<u8>>>,
) -> TextureHandle {
    let max_side = ctx.input(|i| i.max_texture_side);
    let (img, alpha) = if f.img.w.max(f.img.h) > max_side {
        // Too big for the GPU: shown reduced (UX-17), its edges as they are.
        let img = doc::for_texture(&f.img, max_side).into_owned();
        let fac = f.img.w.div_ceil(img.w).max(1);
        let a: Vec<u8> = (0..img.h)
            .flat_map(|y| (0..img.w).map(move |x| (x, y)))
            .map(|(x, y)| {
                f.alpha.data[(y * fac).min(f.img.h - 1) * f.img.w + (x * fac).min(f.img.w - 1)]
            })
            .collect();
        (img, a)
    } else {
        (f.img.clone(), f.alpha.data.clone())
    };
    let img = crate::formats::icc::out_of_space(img, profile);
    let rgba: Vec<u8> = img
        .px
        .iter()
        .zip(&alpha)
        .flat_map(|(p, a)| [p[0], p[1], p[2], if *a != 0 { 230 } else { 0 }])
        .collect();
    ctx.load_texture(
        "fragment",
        ColorImage::from_rgba_unmultiplied([img.w, img.h], &rgba),
        TextureOptions::LINEAR,
    )
}

/// What History says for an operation: a Look names which one; any other
/// names its main settings (UX-103).
fn history_title(
    op: &'static Operation,
    params: &serde_json::Map<String, serde_json::Value>,
) -> String {
    params
        .get("look")
        .and_then(|v| v.as_str())
        .filter(|_| op.name == "look")
        .and_then(crate::engine::looks::history_label)
        .map(str::to_string)
        .unwrap_or_else(|| catalog::history_text(op, params))
}

fn image_texture(ctx: &egui::Context, name: &str, img: &Image) -> TextureHandle {
    image_texture_with(ctx, name, img, TextureOptions::NEAREST)
}

fn image_texture_with(
    ctx: &egui::Context,
    name: &str,
    img: &Image,
    opts: TextureOptions,
) -> TextureHandle {
    let img = &*doc::for_texture(img, ctx.input(|i| i.max_texture_side));
    let raw: Vec<u8> = img.px.iter().flatten().copied().collect();
    ctx.load_texture(name, ColorImage::from_rgb([img.w, img.h], &raw), opts)
}

/// A task's result as a job's output: pixels, or a 16-bit layer's pixels
/// with their fractions (L-111), and the random generator's state if the
/// task made one.
fn pixels_output(
    out: crate::engine::work::Output,
    rng: Option<u32>,
) -> Result<(Output, Option<u32>), String> {
    use crate::engine::work::Output as W;
    match out {
        W::Image(i) => Ok((Output::Pixels(i), None)),
        W::Classic(i, s) => Ok((Output::Pixels(i), Some(s))),
        W::Deep(i, lo, s) => {
            let deep = crate::depth::Deep::new(&i, lo.px);
            Ok((Output::PixelsDeep(i, deep), s.or(rng)))
        }
        _ => Err("not a picture".to_string()),
    }
}

/// The active layer's new pixels; a fill on a transparent layer also lays
/// down coverage where it applied (`fill`).
fn commit_pixels(d: &mut Doc, img: Image, fill: Option<Mask>) {
    match fill {
        Some(cover)
            if (img.w, img.h) == (d.img.w, d.img.h)
                && (cover.w, cover.h) == (img.w, img.h)
                && !d.active_is_opaque() =>
        {
            let before = std::mem::replace(&mut d.img, img.clone());
            if before != img {
                d.raster_active_text();
            }
            d.paint_alpha(&before, &img, &cover, (0, 0));
            let painted = d.img.clone();
            d.set_image(painted);
        }
        _ => d.set_image(img),
    }
}

/// Run `cmd` on `src` and commit it through the selection's soft edge.
fn compute(
    cmd: Cmd,
    params: &OpParams,
    src: &Image,
    chosen: &Chosen,
    backup: Option<&Image>,
    rng: &mut LcgRand,
    mix: Mix,
) -> Image {
    let weights = chosen.selection.as_ref().map(|(s, e)| s.weights(*e));
    compute_parts(
        cmd,
        params,
        src,
        &chosen.selected,
        chosen.scope,
        weights.as_ref(),
        backup,
        rng,
        mix,
    )
}

/// [`compute`] from plain parts (W-24: what crosses to a Web Worker): the
/// selected area, the scope, and the selection's blend weights.
#[allow(clippy::too_many_arguments)]
fn compute_parts(
    cmd: Cmd,
    params: &OpParams,
    src: &Image,
    selected: &Mask,
    scope: Scope,
    weights: Option<&crate::selection::Weights>,
    backup: Option<&Image>,
    rng: &mut LcgRand,
    mix: Mix,
) -> Image {
    let roi = selected.bounds();
    let processed = {
        let mut ctx = Ctx {
            scope,
            mask: selected,
            rng,
            backup,
        };
        mix.apply(src, apply::apply(cmd, params, src, roi, &mut ctx))
    };
    match weights {
        Some(w) => {
            let mut out = src.clone();
            sel::commit(&mut out, &processed, w);
            out
        }
        None => processed,
    }
}

/// W-24: runs a classic command sent as a task (on a thread, or in
/// the browser's Web Worker). The layer's transparency, when it is to be
/// kept out of the work, comes as `images["layer_alpha"]` (gray).
pub fn run_classic(
    task: crate::engine::work::Task,
    img: Image,
    sel: Option<Mask>,
    weights: Option<Mask>,
    mut images: catalog::Images,
) -> Result<crate::engine::work::Output, String> {
    let crate::engine::work::Task::Classic {
        cmd,
        params,
        scope,
        mix,
        rng,
    } = task
    else {
        return Err("not a classic command".into());
    };
    let cmd = apply::worker_cmd(&cmd).ok_or(format!("unknown command `{cmd}`"))?;
    let params = apply::params_from_json(&params, images.remove("pattern"));
    let selected = sel.ok_or("no area")?;
    let backup = images.remove("backup");
    let hidden = images.remove("layer_alpha").map(|a| Mask {
        w: a.w,
        h: a.h,
        data: a.px.iter().map(|p| p[0]).collect(),
    });
    let mut rng = LcgRand::from_state(rng);
    let (src, restore) = match hidden {
        Some(a) => match crate::engine::layers::bleed_hidden(&img, &a) {
            Some(b) => (b, Some((img, a))),
            None => (img, None),
        },
        None => (img, None),
    };
    let mut out = compute_parts(
        cmd,
        &params,
        &src,
        &selected,
        apply::scope_from_json(&scope),
        weights
            .map(|m| crate::selection::Weights {
                w: m.w,
                h: m.h,
                data: m.data,
            })
            .as_ref(),
        backup.as_ref(),
        &mut rng,
        mix,
    );
    if let Some((orig, a)) = &restore {
        crate::engine::layers::restore_hidden(&mut out, orig, a);
    }
    Ok(crate::engine::work::Output::Classic(out, rng.state()))
}

/// W-24: lets tasks run classic commands (the worker calls it at start).
pub fn register_classic() {
    crate::engine::work::set_classic_runner(run_classic);
}

/// D-13: the release notes, CHANGELOG.md as built into this version.
const RELEASE_NOTES: &str = include_str!("../../CHANGELOG.md");

/// D-13: CHANGELOG.md drawn: its title, each version as a heading, its
/// lines and items.
fn release_notes_ui(ui: &mut egui::Ui) {
    for line in RELEASE_NOTES.lines() {
        let line = line.trim_end();
        if let Some(h) = line.strip_prefix("## ") {
            ui.add_space(10.0);
            ui.label(RichText::new(h).strong().size(17.0));
        } else if let Some(h) = line.strip_prefix("# ") {
            ui.label(RichText::new(h).strong().size(20.0));
        } else if let Some(item) = line.strip_prefix("- ") {
            ui.horizontal_wrapped(|ui| {
                ui.label("•");
                ui.label(item);
            });
        } else if !line.is_empty() {
            ui.label(line);
        }
    }
}

impl App {
    /// `agents`: allow AI agents from the start (the `--agents` flag), as
    /// if switched on in the Agents menu.
    pub fn new(cc: &eframe::CreationContext<'_>, files: Vec<PathBuf>, agents: bool) -> Self {
        // LC-20: before the driver's plugin, which reads the tree.
        cc.egui_ctx.add_plugin(crate::arabic::Readable);
        cc.egui_ctx.add_plugin(number_names::NumberNames);
        trackpad::install();
        pen_x11::install();
        web_pen::install();
        // W-24: the workers start loading now, not at the first
        // operation.
        #[cfg(target_arch = "wasm32")]
        worker::warm(&cc.egui_ctx);
        register_classic();
        let mut tools = Tools::default();
        let mut params = OpParams::default();
        #[cfg(not(target_arch = "wasm32"))]
        settings::pin_path();
        let loaded = settings::load(&mut tools, &mut params);
        #[cfg(not(target_arch = "wasm32"))]
        crate::ai::device::set_wanted(tools.ai_gpu);
        // AS-138: the built-in model chosen.
        #[cfg(not(target_arch = "wasm32"))]
        crate::assistant::local::set_choice(tools.model.builtin);
        // AS-128: the built-in model reads a new prompt before it is asked.
        #[cfg(not(target_arch = "wasm32"))]
        if !cfg!(test) {
            Self::read_prompt_ahead(&tools.model);
        }
        cc.egui_ctx.set_theme(tools.theme);
        // F-35: a monitor profile that cannot be read any more is dropped.
        if crate::formats::icc::set_monitor(&tools.monitor).is_err() {
            tools.monitor = Default::default();
        }
        // LC-5: the chosen language, else the system's; a page of the site
        // in a language opens the editor in it (W-39).
        if let Some(l) = crate::i18n::requested() {
            tools.language = Some(l);
        }
        crate::i18n::set(tools.language.unwrap_or_else(crate::i18n::system));
        // UX-164: egui's own Ctrl+plus, Ctrl+minus and Ctrl+0 scale the whole
        // interface at the end of every frame, on the same keys this program
        // uses to zoom the picture, and the scale was saved between runs. Off,
        // and back to normal at the start; View › Interface size changes it.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        cc.egui_ctx.set_zoom_factor(1.0);
        // egui's dark text (gray 140) is dim on our dark windows: brighter
        // body text, so dialogs and notes read comfortably.
        // Scroll bars that are always visible: content past the edge shows it.
        cc.egui_ctx
            .all_styles_mut(|s| s.spacing.scroll = egui::style::ScrollStyle::solid());
        widgets::legible_text(&cc.egui_ctx);
        widgets::apply_style(&cc.egui_ctx);
        let brush_effect = Pending {
            cmd: Cmd::FillPlain,
            params: params.clone(),
        };
        let mut app = App {
            egui: cc.egui_ctx.clone(),
            assets: Assets::load(&cc.egui_ctx),
            docs: Vec::new(),
            active: 0,
            next_id: 1,
            tools,
            params,
            slot_tool: std::array::from_fn(|i| tools::GROUPS[i].tools[0]),
            flyout: None,
            show_toolbox: loaded.show_toolbox,
            state: State::Idle,
            dialog: None,
            interaction: Interaction::default(),
            job: None,
            rng: LcgRand::default(),
            fonts: None,
            preview: Preview::default(),
            gpu: cc
                .wgpu_render_state
                .as_ref()
                .and_then(gpu_preview::GpuPreview::new),
            hdr: cc
                .wgpu_render_state
                .as_ref()
                .and_then(hdr_screen::HdrScreen::new),
            show_preview: true,
            hover: None,
            message: None,
            toast: None,
            about: false,
            desktop_teaser: None,
            release_notes: false,
            modify_amount: 4,
            color_range_fuzz: 40,
            gradient: Default::default(),
            generative: None,
            corners_after: None,
            // Short on the desktop, none on the web (its first click only
            // closes it; docs/requirements/usability.md, UX-28).
            splash_until: if cfg!(target_arch = "wasm32") {
                0.0
            } else {
                1.2
            },
            recent: loaded.recent,
            files: platform::Files::new(cc.egui_ctx.clone()),
            cube_name: String::new(),
            export_size: None,
            export_fit: export_ui::ExportFit::default(),
            export_job: None,
            banner: None,
            paste_params: None,
            brush_effect,
            brush_before_clone: None,
            brush_no_prefetch: false,
            brush_op: None,
            brush_recent: Vec::new(),
            brush_name: String::new(),
            notice: pixtorium_note(),
            paste_at: f64::NEG_INFINITY,
            closing: None,
            show_shortcuts: false,
            mask_stroke: None,
            phone_checked: false,
            text_preview: None,
            failed_to_open: Vec::new(),
            open_note: None,
            open_said: None,
            shown_op: None,
            v_down: false,
            effect_gen: 0,
            panel_error: None,
            #[cfg(not(target_arch = "wasm32"))]
            test_clipboard: None,
            footer_slot: None,
            footer_drawn: false,
            preview_said: None,
            brush_save_name: None,
            ruler: None,
            #[cfg(not(target_arch = "wasm32"))]
            batch: None,
            #[cfg(not(target_arch = "wasm32"))]
            platforms: None,
            marketplace: None,
            #[cfg(not(target_arch = "wasm32"))]
            alt_text: None,
            snapshot_name: None,
            brush: None,
            popup_was_open: false,
            popup_last: false,
            tap_cmd: None,
            saved_settings: String::new(),
            grd: None,
            #[cfg(not(target_arch = "wasm32"))]
            agent: None,
            #[cfg(not(target_arch = "wasm32"))]
            agent_activity: None,
            panel: shell::Panel::default(),
            gallery: shell::Gallery::default(),
            looks: looks_ui::Looks::default(),
            settings_warned: false,
            panel_for_brush: false,
            applied: Default::default(),
            applied_size: Default::default(),
            brush_asked: false,
            brush_next: false,
            offer_brush: false,
            brush_pressed: false,
            session: session_ui::Keeper::start(),
            move_bounds_cache: None,
            transform: None,
            palette: None,
            split: None,
            second_fresh: false,
            window_title: None,
            nudge_run: None,
            next_mix: Mix::default(),
            layer_opacity: None,
            style_clipboard: Vec::new(),
            layer_name: None,
            layer_thumbs: Default::default(),
            hist: None,
            preview_hist: None,
            clip_overlay: None,
            crop: None,
            crop_aspect: crop::Aspect::Free,
            crop_fit: 0,
            #[cfg(not(target_arch = "wasm32"))]
            assist: assistant_ui::Assist::new(),
            #[cfg(target_arch = "wasm32")]
            web_assist: web_assist::WebAssist::new(),
            discovery: provider_ui::Discovery::default(),
            onboarding: onboarding::Onboarding::default(),
            #[cfg(not(target_arch = "wasm32"))]
            _model_guard: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            model_download: None,
            #[cfg(not(target_arch = "wasm32"))]
            models_hidden_for_test: false,
            apply_now: false,
            heal_groups: Vec::new(),
            red_eye_size: 40,
            driver: None,
            #[cfg(target_arch = "wasm32")]
            a11y: None,
            agent_waiting: None,
            delete_group_prompt: None,
            bar: (egui::Rect::NOTHING, 0.0, false),
            bar_swipe: None,
            recording: None,
            player: None,
            macro_name: None,
            #[cfg(not(target_arch = "wasm32"))]
            agent_queue: Default::default(),
            #[cfg(target_arch = "wasm32")]
            web_queue: Default::default(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        if app.tools.agents || agents {
            app.set_agents(true);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = agents;
        app.saved_settings = app.settings_text();
        for f in files {
            app.open_path(f);
        }
        // The GUI driver (PIXTORIUM_DRIVER=port, set by --driver): the MCP
        // endpoint on that port, with the ui_ tools.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(port) = std::env::var("PIXTORIUM_DRIVER")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
        {
            let d = driver::Shared::new(&cc.egui_ctx);
            app.driver = Some(d.clone());
            // No splash in test runs: its first click would only close it.
            app.splash_until = 0.0;
            match agent::AgentServer::start(port, cc.egui_ctx.clone(), Some(d)) {
                Ok(s) => app.agent = Some(s),
                Err(e) => {
                    app.message = Some(tr_args(
                        "Can't start the GUI driver on port {port}: {e}",
                        &[("port", &port), ("e", &e)],
                    ))
                }
            }
        }
        // On the web, `?driver` or `?test` (W-22): window.pixtorium.
        // The tree is read for the page's mirror (W-26) and, with
        // `?driver`, the driver too: one plugin for both.
        #[cfg(target_arch = "wasm32")]
        {
            let d = driver::Shared::new(&cc.egui_ctx);
            let testing = crate::web_start::wants_driver(
                &web_sys::window()
                    .and_then(|w| w.location().search().ok())
                    .unwrap_or_default(),
            );
            app.a11y = web_a11y::Mirror::install(d.clone(), testing).map(|m| (m, d.clone()));
            if testing {
                app.driver = Some(d.clone());
                app.splash_until = 0.0;
                web_driver::install(d);
            }
        }
        app
    }

    /// Starts or stops the local MCP endpoint.
    #[cfg(not(target_arch = "wasm32"))]
    fn set_agents(&mut self, on: bool) {
        self.agent = None;
        self.tools.agents = on;
        if on {
            match agent::AgentServer::start(
                self.tools.agent_port,
                self.egui.clone(),
                self.driver.clone(),
            ) {
                Ok(s) => self.agent = Some(s),
                Err(e) => {
                    self.tools.agents = false;
                    self.message = Some(tr_args(
                        "Can't listen on port {port} for agents: {e}",
                        &[("port", &self.tools.agent_port), ("e", &e)],
                    ));
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn agent_url(&self) -> String {
        let port = self
            .agent
            .as_ref()
            .map_or(self.tools.agent_port, |s| s.port);
        format!("http://127.0.0.1:{port}/mcp")
    }

    /// Agents › Connect: one entry per agent (agents-connect.md, AC-1).
    #[cfg(not(target_arch = "wasm32"))]
    fn connect_menu(&mut self, ui: &mut egui::Ui, url: &str) {
        use crate::connect;
        let mut copy = None;
        ui.label(RichText::new(tr("Connect")).strong());
        ui.horizontal(|ui| {
            ui.label("Claude Code");
            let cmd = connect::claude_code_command(url);
            let button = ui.button(tr("Copy command")).on_hover_text(&cmd);
            // UX-342: named for its agent for assistive tools and the driver.
            let button = widgets::named(
                button,
                &tr_args("Copy command for {agent}", &[("agent", &"Claude Code")]),
            );
            if button.clicked() {
                copy = Some((
                    cmd,
                    tr("Claude Code command copied: paste it in a terminal"),
                ));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Codex");
            let cmd = connect::codex_command(url);
            let button = ui.button(tr("Copy command")).on_hover_text(format!(
                "{cmd}\n{}",
                tr("For the Codex app, CLI and IDE extension alike")
            ));
            let button = widgets::named(
                button,
                &tr_args("Copy command for {agent}", &[("agent", &"Codex")]),
            );
            if button.clicked() {
                copy = Some((cmd, tr("Codex command copied: paste it in a terminal")));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Claude Desktop");
            match connect::bridge_path() {
                Some(bridge) => {
                    let config = connect::claude_desktop_config();
                    if ui
                        .add_enabled(
                            config.is_some(),
                            egui::Button::new(tr("Add to Claude Desktop")),
                        )
                        .on_hover_text(config.as_ref().map_or(String::new(), |p| {
                            tr_args("Adds Pixtorium to {path}", &[("path", &p.display())])
                        }))
                        .clicked()
                        && let Some(config) = config
                    {
                        self.message = Some(
                            match connect::add_to_claude_desktop(&config, &bridge, url) {
                                Ok(()) => tr("Added. Restart Claude Desktop to connect.").into(),
                                Err(e) => shown(&e),
                            },
                        );
                        ui.close();
                    }
                    if ui.button(tr("Copy settings")).clicked() {
                        copy = Some((
                            connect::claude_desktop_snippet(&bridge, url),
                            tr("Settings copied: add them to claude_desktop_config.json"),
                        ));
                    }
                }
                None => {
                    ui.label(
                        RichText::new(tr("needs pixtorium-mcp beside Pixtorium"))
                            .weak()
                            .small(),
                    );
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("ChatGPT");
            ui.label(
                RichText::new(tr(
                    "connects only to servers on the internet, not to this computer",
                ))
                .weak()
                .small(),
            );
        });
        if let Some((text, done)) = copy {
            self.message = Some(
                match arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                    Ok(()) => done.to_string(),
                    Err(e) => tr_args("Can't copy to the clipboard: {e}", &[("e", &e)]),
                },
            );
            ui.close();
        }
    }

    /// Answers agents' requests on the UI thread, against the open tabs.
    #[cfg(not(target_arch = "wasm32"))]
    fn poll_agent(&mut self, ctx: &egui::Context) {
        // Outside agents (when allowed) and the prompt bar's assistant, in
        // order; while a call is worked on off the UI thread, the rest wait.
        let incoming: Vec<agent::Request> = self.assist.rx.try_iter().collect();
        self.agent_queue.extend(incoming);
        if let Some(server) = &self.agent {
            self.agent_queue.extend(server.requests.try_iter());
        }
        while self.job.is_none()
            && self.agent_waiting.is_none()
            && let Some(req) = self.agent_queue.pop_front()
        {
            // UX-259: a model that is not here is offered in the window,
            // and the agent is told so.
            if let Some(spec) = agent::model_needed(&req.body)
                && !self.model_ready(spec)
            {
                let said = agent::tool_failure(&req.body, &crate::ai::missing(spec));
                let _ = req.reply.send(self.offer_for_agent(Some(said)));
                continue;
            }
            // Heavy calls (operations, model selections) run on a copy of
            // the image on a worker thread, so the window stays responsive.
            if let Some(work) =
                agent::offload(&req.body, &self.docs, self.active, edge(self.tools.edge))
            {
                self.start_offload(work, req.reply, req.body, ctx);
                break;
            }
            let reply = self.serve(&req.body, ctx);
            let reply = self.offer_for_agent(reply);
            let _ = req.reply.send(reply);
        }
        // UX-133: the "Agent: …" label fades after 4 seconds; ask for the frame
        // that shows it fading, then stop (it asked for a frame every half
        // second for as long as the app ran once an agent had acted).
        if let Some(after) =
            agent_repaint_after(self.agent_activity.as_ref(), ctx.input(|i| i.time))
        {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(after));
        }
    }

    /// Starts an agent's heavy call on a copy, away from the UI (a thread,
    /// or the Web Worker: W-24); its reply goes to `reply` when it is done.
    fn start_offload(
        &mut self,
        work: agent::Offload,
        reply: std::sync::mpsc::Sender<Option<String>>,
        body: String,
        ctx: &egui::Context,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(what) = agent::describe(&body) {
            self.agent_activity = Some((what, ctx.input(|i| i.time)));
        }
        let doc = work.doc;
        let rng = self.rng.clone();
        let rx = platform::run_task(work.input(), platform::Lane::Job, ctx, move |r| {
            r.and_then(|o| match o {
                crate::engine::work::Output::Agent { reply, after } => {
                    Ok((Output::Agent { reply, after }, rng))
                }
                _ => Err("Unknown error.".to_string()),
            })
        });
        self.job = Some(Job {
            clear: None,
            reopen: None,
            doc,
            title: "Agent",
            recorded: false,
            fill: None,
            stack_undo: None,
            rx,
        });
        self.agent_waiting = Some((reply, body));
    }

    /// Answers one JSON-RPC request from an agent or the assistant against
    /// the open pictures (on the UI thread, whichever platform).
    fn serve(&mut self, body: &str, ctx: &egui::Context) -> Option<String> {
        let reply = self.serve_editor(body);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(what) = agent::describe(body) {
            self.agent_activity = Some((what, ctx.input(|i| i.time)));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = ctx;
        reply
    }

    /// `serve` for the editor's own commands (AS-88): the same tools,
    /// without the agent's status label.
    fn serve_editor(&mut self, body: &str) -> Option<String> {
        let before = self.active;
        let mut tabs = agent::Tabs {
            docs: &mut self.docs,
            active: &mut self.active,
            next_id: &mut self.next_id,
            edge: edge(self.tools.edge),
            backup: self.tools.backup,
            switched: false,
            panel: None,
            open: None,
            tool: None,
        };
        let reply = crate::mcp::handle(&mut tabs, body);
        let switched = tabs.switched;
        let open = tabs.open.take();
        if let Some(t) = tabs.tool {
            self.tools.tool = t;
        }
        if let Some(tab) = tabs.panel {
            self.panel.tab = tab;
            self.panel.visible = true;
        }
        if let Some((op, params)) = open {
            let mut full = catalog_ui::defaults(op);
            full.extend(params);
            self.dialog = Some(Dialog::Catalog(op, full));
            self.preview = Preview::default();
        }
        if switched || self.active != before {
            let a = self.active.min(self.docs.len().saturating_sub(1));
            self.switch_to(a);
        }
        reply
    }

    fn doc(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.active)
    }

    fn selection(&self) -> Option<&Selection> {
        self.docs.get(self.active)?.selection.as_ref()
    }

    /// UX-148: Select › Modify applied to the current selection; one
    /// history step; nothing left selected deselects.
    fn modify_selection(&mut self, how: crate::engine::Modify, amount: usize) {
        let Some(cur) = self.selection() else {
            return;
        };
        let kind = cur.kind;
        let mask = crate::engine::modify_mask(&cur.mask, how, amount);
        let next = Selection::new(mask, kind, false);
        self.set_selection(&how.label(amount), next);
    }

    /// UX-150: Color Range on the visible picture, as a soft selection
    /// (nothing close enough deselects); one history step.
    fn select_color_range(&mut self, color: crate::core::Rgb, fuzz: i32) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let mask = crate::engine::workspace::color_range_mask(&d.composite(), color, fuzz);
        let next = mask
            .data
            .iter()
            .any(|&v| v != 0)
            .then(|| Selection::from_soft(mask))
            .flatten();
        let empty = next.is_none();
        self.set_selection(n_("Select color range"), next);
        // an empty result says why, rather than closing silently.
        if empty {
            self.message = Some(tr(COLOR_RANGE_EMPTY).to_string());
        }
    }

    /// UX-306: a graduated or radial selection over the picture, soft.
    fn select_gradient(&mut self, g: crate::engine::workspace::Gradient) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let mask = crate::engine::workspace::gradient_mask(d.img.w, d.img.h, &g);
        let next = mask
            .data
            .iter()
            .any(|&v| v != 0)
            .then(|| Selection::from_soft(mask))
            .flatten();
        self.set_selection(
            if g.radial {
                n_("Select radial gradient")
            } else {
                n_("Select gradient")
            },
            next,
        );
    }

    /// UX-151: keeps the current selection under `name`, as it is; not a
    /// history step; an empty name or no selection does nothing.
    fn save_selection_as(&mut self, name: &str) {
        if name.is_empty() {
            return;
        }
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let Some(s) = d.selection.clone() else {
            return;
        };
        d.saved_selections.retain(|(n, _)| n != name);
        d.saved_selections.push((name.to_string(), s));
        self.message = Some(tr_args(
            "Saved the selection as \"{name}\" (Select › Load selection).",
            &[("name", &name)],
        ));
    }

    /// UX-151: a kept selection back, as a history step.
    fn load_saved_selection(&mut self, name: &str) {
        let Some(s) = self
            .docs
            .get(self.active)
            .and_then(|d| d.saved_selections.iter().find(|(n, _)| n == name))
            .map(|(_, s)| s.clone())
        else {
            return;
        };
        self.set_selection(&format!("{} {name}", n_("Load selection")), Some(s));
    }

    /// Change the selection as a history step (unless nothing changes).
    fn set_selection(&mut self, label: &str, s: Option<Selection>) {
        if let Some(d) = self.doc()
            && d.selection.as_ref().map(|x| &x.mask.data) != s.as_ref().map(|x| &x.mask.data)
        {
            d.change_selection(label, s);
        }
    }

    fn add_doc(&mut self, name: String, path: Option<PathBuf>, img: Image) {
        self.add_layered_doc(name, path, crate::i18n::as_person(|| Stack::new(img)));
    }

    fn add_layered_doc(&mut self, name: String, path: Option<PathBuf>, stack: Stack) {
        // W-23: in the browser, only what there is memory for.
        let px = stack.w as u64 * stack.h as u64;
        let layers = stack.layers.len().max(1) as u64;
        let need = px
            .saturating_mul(crate::mem::OPEN_PER_PIXEL + crate::mem::EDIT_PER_PIXEL * (layers - 1));
        if !self.room_for(need) {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.docs.push(Doc::from_stack(id, name, path, stack));
        self.switch_to(self.docs.len() - 1);
    }

    /// W-23: may a step needing about `need` more bytes start? If not,
    /// says why.
    fn room_for(&mut self, need: u64) -> bool {
        match crate::mem::room_for(need) {
            Ok(()) => true,
            Err(e) => {
                self.message = Some(shown(&e));
                false
            }
        }
    }

    /// W-23: the bytes an edit of the open picture needs, about.
    fn edit_need(&self) -> u64 {
        self.docs.get(self.active).map_or(0, |d| {
            (d.stack.w as u64 * d.stack.h as u64)
                .saturating_mul(crate::mem::EDIT_PER_PIXEL * crate::mem::EDIT_PEAK)
        })
    }

    fn switch_to(&mut self, i: usize) {
        self.active = i;
        self.state = State::Idle;
        self.interaction.clear();
        // The operation panel stays open and follows the new image
        // (spec/Panel.agda, after Photoshop's Properties panel).
        self.preview = Preview::default();
        self.gallery = shell::Gallery::default();
    }

    /// UX-154: what a dropped file is for: a curves, levels, gradient
    /// or lookup file dropped on its open panel loads there; an .xmp is a
    /// preset; anything else opens as a picture.
    fn drop_purpose(&self, name: &str) -> platform::Purpose {
        let name = name.to_lowercase();
        let panel = match &self.dialog {
            Some(Dialog::Catalog(op, _)) => op.name,
            _ => "",
        };
        match (name.rsplit('.').next().unwrap_or(""), panel) {
            ("acv", "curves") => platform::Purpose::Acv,
            ("grd", "gradient_map") => platform::Purpose::Grd,
            ("alv", "levels") => platform::Purpose::Alv,
            ("cube", "color_lookup") => platform::Purpose::Cube,
            ("xmp", _) => platform::Purpose::Preset,
            _ => platform::Purpose::Open,
        }
    }

    fn open_path(&mut self, path: PathBuf) {
        match crate::i18n::as_person(|| formats::open_layers_path_noted(&path)) {
            Ok((stack, notes)) => {
                let name = path
                    .file_name()
                    .map_or("image".into(), |n| n.to_string_lossy().into_owned());
                self.remember(&path);
                // By its content, as the opening is (a PDF named anything).
                let is_pdf = {
                    use std::io::Read;
                    let mut head = [0u8; 4];
                    std::fs::File::open(&path)
                        .and_then(|mut f| f.read_exact(&mut head))
                        .is_ok()
                        && formats::vector::is_pdf(&head)
                };
                let (pdf_name, pdf_path) = (name.clone(), path.clone());
                self.add_layered_doc(name, Some(path), stack);
                self.say_open_notes(&notes);
                if is_pdf && let Ok(bytes) = formats::read_file(&pdf_path) {
                    self.open_more_pdf_pages(&pdf_name, &bytes);
                }
            }
            Err(e) => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let empty = std::fs::metadata(&path).is_ok_and(|m| m.len() == 0);
                self.open_failed(&name, empty, &e.to_string());
            }
        }
    }

    /// The notes of a file that opened, with what the files opened before it
    /// could not be (UX-18, #564): a later file's note must not take the
    /// message of an earlier failure.
    fn say_open_notes(&mut self, notes: &[String]) {
        if notes.is_empty() {
            return;
        }
        let failure = self.open_said.clone().filter(|said| {
            self.message
                .as_deref()
                .is_some_and(|m| m.ends_with(said.as_str()))
        });
        let said = notes.iter().map(|n| shown(n)).collect::<Vec<_>>().join(" ");
        self.open_note = Some(said.clone());
        self.message = Some(match failure {
            Some(f) => format!("{said} {f}"),
            None => said,
        });
    }

    /// Says which files could not be opened, in plain words, all of them
    /// (UX-18).
    fn open_failed(&mut self, name: &str, empty: bool, detail: &str) {
        let current = self.message.as_deref().unwrap_or("");
        let note = self
            .open_note
            .clone()
            .filter(|n| current.starts_with(n.as_str()));
        if !self
            .open_said
            .as_deref()
            .is_some_and(|said| current.ends_with(said))
        {
            self.failed_to_open.clear();
        }
        self.failed_to_open.push((name.to_string(), empty));
        let said = open_failure(&self.failed_to_open, detail);
        self.open_said = Some(said.clone());
        self.message = Some(match note {
            Some(n) => format!("{n} {said}"),
            None => said,
        });
    }

    /// Put `path` at the top of the recent-files list.
    fn remember(&mut self, path: &std::path::Path) {
        let p = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.recent.retain(|r| *r != p);
        self.recent.insert(0, p);
        self.recent.truncate(settings::MAX_RECENT);
    }

    fn settings_text(&self) -> String {
        settings::serialize(&self.tools, &self.params, self.show_toolbox, &self.recent)
    }

    fn save_settings_if_changed(&mut self) {
        let text = self.settings_text();
        if text != self.saved_settings {
            // ST-8: said once; the editor carries on.
            if let Err(e) = settings::save(&text)
                && !self.settings_warned
            {
                self.settings_warned = true;
                self.message = Some(tr_args("Settings can't be kept here: {e}", &[("e", &e)]));
            }
            self.saved_settings = text;
        }
    }

    /// UX-154: a Photoshop curves file for the open Curves panel: its
    /// first curve that changes something (the composite first) fills the
    /// panel's curve and channel; the others are named as left out.
    fn load_acv(&mut self, name: &str, bytes: &[u8]) {
        let Some(Dialog::Catalog(op, params)) = &mut self.dialog else {
            return;
        };
        if op.name != "curves" {
            return;
        }
        match formats::presets::parse_acv(bytes) {
            Ok(curves) if curves.is_empty() => {
                self.message = Some(tr_args(
                    "{name} holds only identity curves: nothing to load.",
                    &[("name", &name)],
                ))
            }
            Ok(curves) => {
                let c = &curves[0];
                params.insert(
                    "points".into(),
                    serde_json::json!(c.points.iter().map(|p| [p[0], p[1]]).collect::<Vec<_>>()),
                );
                params.insert("channel".into(), serde_json::json!(c.channel));
                if curves.len() > 1 {
                    let left: Vec<&str> = curves[1..].iter().map(|c| c.channel).collect();
                    self.message = Some(tr_n(
                        "Loaded the {channel} curve of {name}. Its {left} curve can be loaded one at a time from an agent (add_curves_file adds them all as layers).",
                        "Loaded the {channel} curve of {name}. Its {left} curves can be loaded one at a time from an agent (add_curves_file adds them all as layers).",
                        left.len() as u64,
                        &[
                            ("channel", &c.channel),
                            ("name", &name),
                            ("left", &left.join(" and ")),
                        ],
                    ));
                }
            }
            Err(e) => {
                self.message = Some(tr_args(
                    "{name}: {e}",
                    &[("name", &name), ("e", &shown(&e.to_string()))],
                ))
            }
        }
    }

    /// UX-167: a Photoshop gradients file for the open Gradient map panel:
    /// the first gradient fills the panel and the rest can be chosen from a
    /// list beside the Load button.
    fn load_grd(&mut self, name: &str, bytes: &[u8]) {
        let Some(Dialog::Catalog(op, params)) = &mut self.dialog else {
            return;
        };
        if op.name != "gradient_map" {
            return;
        }
        match formats::presets::parse_grd(bytes) {
            Ok(list) => {
                set_gradient(params, &list[0]);
                let n = list.len();
                let title = &list[0].name;
                let said = if n > 1 {
                    tr_args(
                        "Loaded {title} (1 of {n} in {name}; pick another from the list)",
                        &[("title", title), ("n", &n), ("name", &name)],
                    )
                } else {
                    tr_args(
                        "Loaded {title} from {name}",
                        &[("title", title), ("name", &name)],
                    )
                };
                self.message = Some(if list[0].notes.is_empty() {
                    said
                } else {
                    let kept: Vec<String> = list[0].notes.iter().map(|n| tr_str(n)).collect();
                    tr_args(
                        "{said}. Not kept: {kept}.",
                        &[("said", &said), ("kept", &kept.join("; "))],
                    )
                });
                self.grd = Some((name.to_string(), list));
            }
            Err(e) => {
                self.message = Some(tr_args(
                    "{name}: {e}",
                    &[("name", &name), ("e", &shown(&e.to_string()))],
                ))
            }
        }
    }

    /// UX-156: a Photoshop levels file for the open Levels panel: its first
    /// set that changes something (the master set first) fills the panel;
    /// the others are named as left out.
    fn load_alv(&mut self, name: &str, bytes: &[u8]) {
        let Some(Dialog::Catalog(op, params)) = &mut self.dialog else {
            return;
        };
        if op.name != "levels" {
            return;
        }
        match formats::presets::parse_alv(bytes) {
            Ok(sets) if sets.is_empty() => {
                self.message = Some(tr_args(
                    "{name} holds only default levels: nothing to load.",
                    &[("name", &name)],
                ))
            }
            Ok(sets) => {
                let l = &sets[0];
                params.insert("channel".into(), serde_json::json!(l.channel));
                params.insert("in_black".into(), serde_json::json!(l.in_black));
                params.insert("in_white".into(), serde_json::json!(l.in_white));
                params.insert("gamma".into(), serde_json::json!(l.gamma));
                params.insert("out_black".into(), serde_json::json!(l.out_black));
                params.insert("out_white".into(), serde_json::json!(l.out_white));
                if sets.len() > 1 {
                    let left: Vec<&str> = sets[1..].iter().map(|l| l.channel).collect();
                    self.message = Some(tr_n(
                        "Loaded the {channel} set of {name}. Its {left} set can be loaded one at a time from an agent (add_levels_file adds them all as layers).",
                        "Loaded the {channel} set of {name}. Its {left} sets can be loaded one at a time from an agent (add_levels_file adds them all as layers).",
                        left.len() as u64,
                        &[
                            ("channel", &l.channel),
                            ("name", &name),
                            ("left", &left.join(" and ")),
                        ],
                    ));
                }
            }
            Err(e) => {
                self.message = Some(tr_args(
                    "{name}: {e}",
                    &[("name", &name), ("e", &shown(&e.to_string()))],
                ))
            }
        }
    }

    /// A .cube file for the open Color lookup panel (UX-53).
    fn load_cube(&mut self, name: &str, bytes: &[u8]) {
        let Some(Dialog::Catalog(op, params)) = &mut self.dialog else {
            return;
        };
        if op.name != "color_lookup" {
            return;
        }
        match crate::ops::develop::channels::parse_cube(&String::from_utf8_lossy(bytes)) {
            Some((n, table)) => {
                params.insert("size".into(), serde_json::json!(n));
                params.insert("table".into(), serde_json::json!(table));
                // The loaded table, not one that comes with Pixtorium (UX-331).
                params.insert("preset".into(), serde_json::json!("none"));
                self.cube_name = name.to_string();
            }
            None => {
                self.message = Some(tr_args(
                    "{name} is not a 3D color lookup table (.cube) that Pixtorium can read.",
                    &[("name", &name)],
                ))
            }
        }
    }

    /// Files arrive from the file picker (on the desktop at once, in the
    /// browser asynchronously) or dropped on the window.
    fn handle_picked(&mut self, p: platform::Picked) {
        if let Some(e) = &p.error {
            return self.open_failed(&p.name, false, e);
        }
        if p.bytes.is_empty() {
            self.open_failed(&p.name, true, "");
            return;
        }
        if p.purpose == platform::Purpose::Cube {
            self.load_cube(&p.name, &p.bytes);
            return;
        }
        if p.purpose == platform::Purpose::Acv {
            self.load_acv(&p.name, &p.bytes);
            return;
        }
        if p.purpose == platform::Purpose::Alv {
            self.load_alv(&p.name, &p.bytes);
            return;
        }
        if p.purpose == platform::Purpose::Grd {
            self.load_grd(&p.name, &p.bytes);
            return;
        }
        if p.purpose == platform::Purpose::Preset {
            self.import_preset(&p.name, &p.bytes);
            return;
        }
        let hint = Format::from_path(std::path::Path::new(&p.name));
        // W-23: a picture too large to hold is refused from its header,
        // before decoding it takes (and, in the browser, keeps) the memory.
        if let Err(e) = room_to_open(&p.bytes, hint, crate::mem::room_for) {
            self.message = Some(shown(&e));
            return;
        }
        let (stack, notes) =
            match crate::i18n::as_person(|| formats::open_layers_noted(&p.bytes, hint)) {
                Ok(s) => s,
                Err(e) => {
                    self.open_failed(&p.name, false, &e.to_string());
                    return;
                }
            };
        // Patterns and pasted pictures use the visible result; a paste
        // keeps its transparency (UX-75).
        let (img, alpha) = if p.purpose == platform::Purpose::Open {
            (Image::new(1, 1, [0; 3]), None)
        } else {
            let (img, alpha) = stack.composite_rgba(None);
            (img, Some(alpha))
        };
        match p.purpose {
            platform::Purpose::Open => {
                if let Some(path) = &p.path {
                    self.remember(path);
                }
                // A PDF of several pages: the other pages follow (#653).
                let pdf =
                    formats::vector::is_pdf(&p.bytes).then(|| (p.name.clone(), p.bytes.clone()));
                self.add_layered_doc(p.name, p.path, stack);
                self.say_open_notes(&notes);
                if let Some((name, bytes)) = pdf {
                    self.open_more_pdf_pages(&name, &bytes);
                }
            }
            platform::Purpose::Pattern => {
                if let Some(Dialog::Op(_, params)) = &mut self.dialog {
                    params.pattern = Some(Arc::new(img));
                    params.pattern_name = p.name;
                }
            }
            // Handled above, before decoding.
            platform::Purpose::Cube
            | platform::Purpose::Acv
            | platform::Purpose::Alv
            | platform::Purpose::Grd
            | platform::Purpose::Preset => {}
            platform::Purpose::PasteFrom => {
                if let Some(params) = self.paste_params.take() {
                    self.start_paste(apply::paste_fragment_with(img, alpha, &params));
                }
            }
            platform::Purpose::ClipboardNew => self.new_from_picture(img, alpha),
            platform::Purpose::Clipboard => {
                if self.docs.is_empty() {
                    self.add_doc(tr_args("Pasted {n}", &[("n", &self.next_id)]), None, img);
                    if let Some(d) = self.docs.last_mut() {
                        d.mark_unsaved();
                    }
                } else {
                    let params = self.params.clone();
                    self.start_paste(apply::paste_fragment_with(img, alpha, &params));
                }
            }
        }
    }

    /// In the browser, saving downloads the image (Save As asks for a name).
    #[cfg(target_arch = "wasm32")]
    fn save(&mut self, ask: bool) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        // UX-27, UX-372: a name that cannot be written (a Photoshop file),
        // or a flat one that would lose layers, asks for one, offered as
        // .ora when there is more than a flat file keeps, else .png.
        if ask || !formats::saves_in_place(std::path::Path::new(&doc.name), &doc.stack) {
            let layered = !formats::flat_file_keeps(&doc.stack);
            let name = formats::save_name(&doc.name, layered);
            self.dialog = Some(Dialog::SaveName(name, None));
        } else {
            let name = doc.name.clone();
            self.download(name);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn download(&mut self, name: String) {
        let mut name = formats::download_name(&name).unwrap_or(name);
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let layered = formats::is_layered_path(std::path::Path::new(&name));
        let format = match Format::from_path(std::path::Path::new(&name)) {
            Some(f) => f,
            None if layered => Format::Png,
            None => {
                name.push_str(".png");
                Format::Png
            }
        };
        let r = if layered {
            formats::ora::encode(&doc.current_stack())
        } else {
            formats::encode_stack(&doc.current_stack(), format)
        }
        .map_err(|e| e.to_string())
        .and_then(|bytes| platform::download(&name, &bytes));
        match r {
            Ok(()) => {
                // UX-27: as on the desktop, flattening says so.
                if !layered && doc.stack.layers.len() > 1 {
                    self.message = Some(
                        tr("Saved the visible result, flattened; save as .ora to keep the layers.")
                            .into(),
                    );
                }
                doc.name = name;
                doc.mark_clean();
            }
            Err(e) => self.message = Some(save_problem(&name, &e)),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save(&mut self, ask: bool) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let path = match (&doc.path, ask) {
            (Some(p), false) if formats::saves_in_place(p, &doc.stack) => Some(p.clone()),
            _ => {
                // A Photoshop file, or a flat file that would lose layers,
                // is offered as OpenRaster (UX-27, UX-372, shared with the
                // browser); a flat picture as its own name or PNG.
                let name = formats::save_name(&doc.name, !formats::flat_file_keeps(&doc.stack));
                if std::env::var_os("PIXTORIUM_NO_DIALOGS").is_some() {
                    return; // tests: as if canceled
                }
                let mut d = rfd::FileDialog::new()
                    .set_title(tr("Save As"))
                    .set_file_name(&name);
                if doc.stack.layers.len() > 1 {
                    d = d.add_filter(tr("OpenRaster (keeps layers)"), &["ora"]);
                }
                for f in Format::ALL {
                    d = d.add_filter(f.ui_description(), f.extensions());
                }
                d.save_file()
            }
        };
        let Some(path) = path else { return };
        let stack = doc.current_stack();
        let flattened = stack.layers.len() > 1 && !formats::is_layered_path(&path);
        match formats::save_layers(&path, &stack, None) {
            Ok(()) => {
                if flattened {
                    self.message = Some(
                        tr("Saved the visible result, flattened; save as .ora to keep the layers.")
                            .into(),
                    );
                }
                // F-13: a save to a format that drops the photo's details says so.
                if !stack.metadata.is_empty() {
                    let fmt = Format::from_path(&path).filter(|_| !formats::is_layered_path(&path));
                    // OpenRaster (no format here) keeps them beside the layers.
                    if let Some(f) = fmt.filter(|f| !formats::metadata::keeps(*f)) {
                        self.message = Some(shown(&formats::metadata::dropped_note(f)));
                    }
                }
                let p = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                self.recent.retain(|r| *r != p);
                self.recent.insert(0, p);
                self.recent.truncate(settings::MAX_RECENT);
                doc.name = path
                    .file_name()
                    .map_or(doc.name.clone(), |n| n.to_string_lossy().into_owned());
                doc.path = Some(path);
                doc.saved = Some(doc.composite());
                doc.mark_clean();
            }
            Err(e) => {
                let name = path
                    .file_name()
                    .map_or(doc.name.clone(), |n| n.to_string_lossy().into_owned());
                self.message = Some(save_problem(&name, &e.to_string()));
            }
        }
    }

    /// A menu command or shortcut.
    /// UX-197: the clipboard's picture as a new image, kept transparent
    /// where it is (desktop at once; the browser once it arrives).
    fn new_from_clipboard(&mut self) {
        #[cfg(target_arch = "wasm32")]
        self.files.paste_png(platform::Purpose::ClipboardNew);
        #[cfg(not(target_arch = "wasm32"))]
        match self.test_clipboard.clone().or_else(clipboard_image) {
            Some((img, alpha)) => self.new_from_picture(img, Some(alpha)),
            None => self.message = Some(tr("The clipboard holds no picture.").into()),
        }
    }

    /// UX-197: a new image of `img`, named "Pasted N", not yet saved.
    fn new_from_picture(&mut self, img: Image, alpha: Option<Mask>) {
        let mut stack = crate::i18n::as_person(|| crate::engine::layers::Stack::new(img));
        if let Some(a) = alpha.filter(|a| a.data.iter().any(|&v| v < 255))
            && let crate::engine::layers::Content::Pixels { alpha, .. } =
                &mut stack.layers[0].content
            && (a.w, a.h) == (alpha.w, alpha.h)
        {
            *alpha = a;
        }
        self.add_layered_doc(tr_args("Pasted {n}", &[("n", &self.next_id)]), None, stack);
        if let Some(d) = self.docs.last_mut() {
            d.mark_unsaved();
        }
        self.message = None;
    }

    /// UX-197: what the clipboard holds, for tests (never the real one).
    #[doc(hidden)]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_clipboard_for_test(&mut self, img: Image, alpha: Mask) {
        self.test_clipboard = Some((img, alpha));
    }

    fn invoke(&mut self, cmd: Cmd, ctx: &egui::Context) {
        // M-9: an open transform cancels on Undo and closes as its step
        // before any other command that touches the picture (looking at
        // it is not one).
        if self.transform.is_some() {
            if cmd == Cmd::Undo {
                self.transform_close(false);
                return;
            }
            if !matches!(
                cmd,
                Cmd::Zoom(_)
                    | Cmd::ZoomIn
                    | Cmd::ZoomOut
                    | Cmd::ZoomFit
                    | Cmd::AnimateSelection
                    | Cmd::Toolbox
                    | Cmd::About
                    | Cmd::Shortcuts
                    | Cmd::Feedback
                    | Cmd::Welcome
                    | Cmd::ReleaseNotes
                    | Cmd::DesktopApp
            ) {
                self.transform_close(true);
            }
        }
        if cmd == Cmd::NewFromClipboard {
            self.message = None;
            return self.new_from_clipboard();
        }
        if cmd == Cmd::NewFromDescription {
            self.message = None;
            return self.open_generative(crate::assistant::generative::Kind::Text);
        }
        if cmd == Cmd::NewCollage {
            self.message = None;
            return self.open_collage();
        }
        // Pasting with nothing open makes a new image of the picture
        // (UX-3).
        #[cfg(target_arch = "wasm32")]
        if cmd == Cmd::Paste && self.docs.is_empty() {
            self.files.paste_png(platform::Purpose::Clipboard);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if cmd == Cmd::Paste && self.docs.is_empty() && self.job.is_none() {
            self.message = None;
            match clipboard_image() {
                Some((img, _)) => {
                    self.add_doc(tr_args("Pasted {n}", &[("n", &self.next_id)]), None, img);
                    if let Some(d) = self.docs.last_mut() {
                        d.mark_unsaved();
                    }
                }
                None => self.message = Some(tr("The clipboard holds no picture.").into()),
            }
            return;
        }
        if cmd.needs_image() && (self.docs.is_empty() || self.job.is_some()) {
            return;
        }
        self.message = None;
        match cmd {
            Cmd::New | Cmd::Size | Cmd::PasteFrom => self.open_op_dialog(cmd),
            // Ctrl+V pastes at once; the transparency choices
            // are one step away (UX-3).
            Cmd::Paste => {
                let mut p = self.params.clone();
                p.paste_logic = apply::PasteLogic::Replace;
                self.execute(Cmd::Paste, p);
            }
            Cmd::PasteOptions => self.open_op_dialog(Cmd::Paste),
            Cmd::Open => self.files.request(platform::Purpose::Open, n_("Open")),
            Cmd::Save => self.save(false),
            Cmd::SaveAs => self.save(true),
            Cmd::Export => {
                if self.doc().is_some() {
                    self.dialog = Some(Dialog::Export(formats::Export::PRESETS[0].1));
                }
            }
            Cmd::Reload => {
                if let Some(d) = self.doc()
                    && let Some(img) = d.saved.clone()
                {
                    // From the file, with its layers, where there is one.
                    #[cfg(not(target_arch = "wasm32"))]
                    let stack = d
                        .path
                        .as_deref()
                        .and_then(|p| crate::i18n::as_person(|| formats::open_layers(p).ok()))
                        .unwrap_or_else(|| crate::i18n::as_person(|| Stack::new(img)));
                    #[cfg(target_arch = "wasm32")]
                    let stack = crate::i18n::as_person(|| Stack::new(img));
                    d.push_stack_undo(n_("Reload"));
                    d.set_stack(stack);
                    d.mark_clean();
                }
                self.state = State::Idle;
            }
            Cmd::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            // Closing the active picture asks first when it has changes
            // (UX-4).
            Cmd::Close => {
                if let Some(d) = self.docs.get(self.active) {
                    if d.modified {
                        self.closing = Some(d.id);
                    } else {
                        let i = self.active;
                        self.close_doc(i);
                    }
                }
            }
            Cmd::Undo => {
                self.state = State::Idle;
                if let Some(d) = self.doc() {
                    d.undo();
                }
            }
            Cmd::Redo => {
                self.state = State::Idle;
                if let Some(d) = self.doc() {
                    d.redo();
                }
            }
            Cmd::SelectAll => {
                let s = self
                    .docs
                    .get(self.active)
                    .and_then(|d| Selection::all(d.img.w, d.img.h));
                self.set_selection(n_("Select all"), s);
                self.record_step(Some(crate::engine::macros::Step::tool(
                    "select",
                    serde_json::json!({"shape": "all"}),
                )));
            }
            Cmd::SelectNone => {
                self.set_selection(n_("Deselect"), None);
                self.record_step(Some(crate::engine::macros::Step::tool(
                    "select",
                    serde_json::json!({"shape": "none"}),
                )));
            }
            Cmd::InvertSelection => {
                // Nothing selected means the whole picture is the target, and
                // its inverse is nothing: no selection, no history step
                // (#563; the toolbar button is disabled the same way).
                let Some(s) = self.selection().map(|s| s.inverted()) else {
                    return;
                };
                self.set_selection(n_("Invert selection"), s);
                self.record_step(Some(crate::engine::macros::Step::tool(
                    "select",
                    serde_json::json!({"shape": "invert"}),
                )));
            }
            Cmd::Zoom(z) => self.set_zoom(ZOOMS[z as usize]),
            Cmd::ZoomIn => self.zoom_by(1.25),
            Cmd::ZoomOut => self.zoom_by(0.8),
            Cmd::ZoomFit => {
                if let Some(d) = self.doc() {
                    d.fit_pending = true;
                }
            }
            Cmd::Toolbox => self.show_toolbox = !self.show_toolbox,
            Cmd::AnimateSelection => self.tools.animate = !self.tools.animate,
            Cmd::CreateBackup => self.tools.backup = !self.tools.backup,
            Cmd::MagicWandOptions => self.dialog = Some(Dialog::WandOptions),
            Cmd::About => self.about = true,
            Cmd::ReleaseNotes => self.release_notes = true,
            Cmd::DesktopApp => self.show_desktop_teaser(None),
            Cmd::Shortcuts => self.show_shortcuts = true,
            Cmd::Welcome => self.onboarding.show(),
            Cmd::Feedback => ctx.open_url(egui::OpenUrl::new_tab(feedback_url())),
            Cmd::Copy => {
                let p = self.params.clone();
                self.execute(Cmd::Copy, p);
            }
            Cmd::Cut => {
                if self.selection().is_some() {
                    self.invoke(Cmd::Copy, ctx);
                }
                self.clear_area(n_("Cut"));
            }
            Cmd::Clear => self.clear_area(n_("Clear")),
            Cmd::GenerativeFill => self.open_generative(crate::assistant::generative::Kind::Fill),
            Cmd::GenerativeExpand => {
                self.open_generative(crate::assistant::generative::Kind::Expand)
            }
            c if c.is_image_op() => self.open_op_dialog(c),
            _ => {}
        }
    }

    /// Zooms to `z`, keeping the picture point under the screen point `at`
    /// (or, `None`, under the middle of the view) where it is (UX-373).
    fn set_zoom_at(&mut self, z: f32, at: Option<egui::Pos2>) {
        // Two fingers that meet make the pinch's ratio 0 / 0: no zoom is
        // not a number (#466).
        if !z.is_finite() || z <= 0.0 {
            return;
        }
        if let Some(d) = self.doc() {
            let crossed = (d.zoom >= 1.0) != (z >= 1.0);
            let was = d.zoom;
            d.zoom = z.clamp(1.0 / 32.0, 32.0);
            if d.zoom != was {
                // A zoom in the same frame as an earlier one keeps the first
                // one's starting point.
                let from = d.zoom_anchor.map_or(was, |(_, z0)| z0);
                d.zoom_anchor = Some((at, from));
            }
            d.fit_mode = false;
            if crossed {
                d.mark_stale(); // texture filtering changes at 1:1
            }
        }
    }

    fn set_zoom(&mut self, z: f32) {
        self.set_zoom_at(z, None);
    }

    fn zoom_by(&mut self, f: f32) {
        self.zoom_by_at(f, None);
    }

    fn zoom_by_at(&mut self, f: f32, at: Option<egui::Pos2>) {
        if let Some(z) = self.docs.get(self.active).map(|d| d.zoom) {
            self.set_zoom_at(z * f, at);
        }
    }

    fn open_op_dialog(&mut self, cmd: Cmd) {
        self.brush_asked = std::mem::take(&mut self.brush_next);
        let mut params = self.params.clone();
        params.color = self.tools.color;
        apply::prepare(cmd, &mut params, self.docs.get(self.active).map(|d| &d.img));
        // UX-424: the size it was last applied with.
        if let Some(f) = self.applied_size.get(&cmd) {
            params.filter = *f;
        }
        if apply::needs_dialog(cmd) {
            self.preview = Preview::default();
            self.dialog = Some(Dialog::Op(cmd, params));
        } else {
            // UX-249: a command with nothing to set runs at once; the
            // operation open in the panel closes unapplied first, as when
            // another operation is chosen (spec/Panel.agda, open-op), so
            // its preview does not come back over the result.
            if matches!(self.dialog, Some(Dialog::Op(..) | Dialog::Catalog(..))) {
                self.dialog = None;
                self.close_preview();
            }
            self.execute(cmd, params);
        }
    }

    /// Parameters are known: set the brush's effect, or apply to the
    /// selection (or the whole image).
    fn execute(&mut self, cmd: Cmd, params: OpParams) {
        // kept in a macro being recorded.
        if cmd.is_image_op() {
            self.record_classic(cmd, &params, self.next_mix);
        }
        self.params = params.clone();
        if apply::has_size(cmd) {
            self.applied_size.insert(cmd, params.filter);
        }
        if self.for_brush() && cmd.paintable() {
            self.brush_effect = Pending { cmd, params };
            self.brush_op = None;
            self.effect_gen += 1;
            self.brush = None;
            return;
        }
        // W-23: room for the edit (a new size: for the picture at that size).
        let need = match cmd {
            Cmd::New => 0,
            Cmd::Size => (params.new_size.0 as u64 * params.new_size.1 as u64)
                .saturating_mul(crate::mem::OPEN_PER_PIXEL),
            _ => self.edit_need(),
        };
        if !self.room_for(need) {
            return;
        }
        match cmd {
            Cmd::New => return self.new_image(&params),
            Cmd::Size => {
                let (nw, nh) = params.new_size;
                if let Some(why) = size_refusal(nw, nh) {
                    self.message = Some(why);
                    return;
                }
                return self.run_geometry_task(
                    job_title(cmd),
                    crate::engine::work::Shape::Resize { w: nw, h: nh },
                    None,
                    Default::default(),
                );
            }
            #[cfg(target_arch = "wasm32")]
            Cmd::Paste => {
                // The picture arrives asynchronously (UX-38).
                self.files.paste_png(platform::Purpose::Clipboard);
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            Cmd::Paste => {
                let img = self.test_clipboard.clone().or_else(clipboard_image);
                match img {
                    Some((img, alpha)) => {
                        self.start_paste(apply::paste_fragment_with(img, Some(alpha), &params))
                    }
                    None => self.message = Some(tr("The clipboard holds no picture.").into()),
                }
                return;
            }
            Cmd::PasteFrom => {
                self.paste_params = Some(params);
                self.files
                    .request(platform::Purpose::PasteFrom, n_("Paste from"));
                return;
            }
            _ => {}
        }
        self.apply_to_selection(cmd, params);
    }

    fn new_image(&mut self, p: &OpParams) {
        let (w, h) = p.new_size;
        if let Some(why) = size_refusal(w, h) {
            self.message = Some(why);
            return;
        }
        self.add_doc(
            tr_args("Untitled {n}", &[("n", &self.next_id)]),
            None,
            Image::new(w, h, [255; 3]),
        );
    }

    /// The selection, or the whole image.
    fn chosen(&self) -> Option<Chosen> {
        let d = self.docs.get(self.active)?;
        Some(match &d.selection {
            Some(s) => Chosen {
                selected: s.mask.clone(),
                selection: Some((s.clone(), edge(self.tools.edge))),
                scope: Scope::Selection {
                    elliptic: s.elliptic,
                },
            },
            None => Chosen {
                selected: Mask::full(d.img.w, d.img.h),
                selection: None,
                scope: Scope::Whole,
            },
        })
    }

    fn apply_to_selection(&mut self, cmd: Cmd, params: OpParams) {
        let Some(chosen) = self.chosen() else { return };
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        // The whole picture without a selection (not found by a scan).
        let roi = match &d.selection {
            Some(_) => chosen.selected.bounds(),
            None => d.img.rect(),
        };
        let selected = d.selection.as_ref();
        match cmd {
            #[cfg(target_arch = "wasm32")]
            Cmd::Copy => {
                let _ = selected;
                // UX-75: with its transparency.
                let (img, alpha) = d.copied(roi);
                // F-4: what leaves the app is sRGB.
                let img = crate::formats::icc::out_of_space(img, d.stack.profile.as_ref());
                match formats::encode_rgba(&img, &alpha, Format::Png) {
                    Ok(png) => self.files.copy_png(
                        png,
                        tr_args(
                            "Copied {w} × {h} to the clipboard",
                            &[("w", &img.w), ("h", &img.h)],
                        ),
                    ),
                    Err(e) => self.message = Some(tr_args("Can't copy: {e}", &[("e", &e)])),
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Cmd::Copy => {
                // UX-75: with its transparency.
                let (img, alpha) = d.copied(roi);
                // F-4: what leaves the app is sRGB.
                let img = crate::formats::icc::out_of_space(img, d.stack.profile.as_ref());
                let raw: Vec<u8> = img
                    .px
                    .iter()
                    .zip(&alpha.data)
                    .flat_map(|(p, &a)| [p[0], p[1], p[2], a])
                    .collect();
                let r = arboard::Clipboard::new().and_then(|mut c| {
                    c.set_image(arboard::ImageData {
                        width: img.w,
                        height: img.h,
                        bytes: raw.into(),
                    })
                });
                match r {
                    Ok(()) => {
                        let until = self.egui.input(|i| i.time) + 4.0;
                        self.notice = Some((
                            tr_args(
                                "Copied {w} × {h} to the clipboard",
                                &[("w", &img.w), ("h", &img.h)],
                            ),
                            until,
                        ));
                    }
                    Err(e) => {
                        self.message =
                            Some(tr_args("Can't copy to the clipboard: {e}", &[("e", &e)]))
                    }
                }
            }
            Cmd::Clip if selected.is_none() => {
                self.message = Some(tr("Select the area to crop to first.").into())
            }
            Cmd::Clip => self.run_geometry_task(
                job_title(cmd),
                crate::engine::work::Shape::Crop {
                    x: roi.x,
                    y: roi.y,
                    w: roi.w,
                    h: roi.h,
                },
                None,
                Default::default(),
            ),
            Cmd::Rotate if selected.is_none() => {
                self.run_geometry_task(
                    job_title(cmd),
                    crate::engine::work::Shape::Rotate {
                        angle: params.angle,
                        background: params.color,
                    },
                    None,
                    Default::default(),
                );
            }
            Cmd::Move if selected.is_none() => {
                self.message = Some(tr("Select the area to duplicate first.").into())
            }
            Cmd::Rubber => {
                self.state = State::Rubber {
                    pending: Pending { cmd, params },
                    roi,
                    from: None,
                    to: None,
                };
            }
            c if apply::is_fragment_op(c) && selected.is_some() => {
                let elliptic = selected.is_some_and(|s| s.elliptic);
                if let Some(frag) =
                    apply::make_fragment(c, &params, &d.img, &chosen.selected, roi, elliptic)
                {
                    self.start_place(frag);
                    // UX-69: a flip changes the area in place, at once, as in
                    // Photoshop; only moving, turning and bending pieces are
                    // placed by hand.
                    if matches!(c, Cmd::FlipH | Cmd::FlipV) {
                        self.accept_place_as(job_title(c));
                    }
                }
            }
            _ => self.run_pixel(cmd, params, chosen),
        }
    }

    /// The operation open in the panel that is edited on the picture.
    fn drag_op(&self) -> Option<&'static Operation> {
        match &self.dialog {
            Some(Dialog::Catalog(op, _))
                if drags::on_canvas(op.name)
                    && self.panel.visible
                    && self.panel.tab == shell::DockTab::Operation =>
            {
                Some(op)
            }
            _ => None,
        }
    }

    /// Its arrows and grid nodes, for the canvas.
    fn drag_overlay(&self) -> (Vec<(egui::Pos2, egui::Pos2)>, Vec<egui::Pos2>) {
        let none = (Vec::new(), Vec::new());
        let (Some(Dialog::Catalog(op, params)), Some(d)) =
            (&self.dialog, self.docs.get(self.active))
        else {
            return none;
        };
        if self.drag_op().is_none() {
            return none;
        }
        let roi = d
            .selection
            .as_ref()
            .and_then(|s| catalog::mask_bounds(&s.mask))
            .unwrap_or(crate::core::Rect {
                x: 0,
                y: 0,
                w: d.img.w,
                h: d.img.h,
            });
        drags::overlay(op.name, params, roi)
    }

    /// The crop frame for the active image (the whole picture when the
    /// image or its version changed).
    /// UX-177: the Ruler's line on the open document, if any.
    fn ruler_line(&self) -> Option<(egui::Pos2, egui::Pos2)> {
        let d = self.docs.get(self.active)?;
        self.ruler.filter(|r| r.0 == d.id).map(|(_, a, b)| (a, b))
    }

    fn crop_box(&mut self) -> Option<crop::CropBox> {
        let d = self.docs.get(self.active)?;
        let img = vec2(d.img.w as f32, d.img.h as f32);
        let fresh = match &self.crop {
            Some(b) => b.doc != d.id || b.version != d.version,
            None => true,
        };
        if fresh {
            self.crop = Some(crop::CropBox::whole(d.id, d.version, img, self.crop_aspect));
        }
        self.crop
    }

    /// Crops to the frame (one history step).
    fn apply_crop(&mut self) {
        let Some(b) = self.crop_box() else { return };
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let target = crop::fit_for(self.crop_fit, self.crop_aspect);
        if b.is_whole(vec2(d.img.w as f32, d.img.h as f32)) && target.is_none() {
            self.message = Some(
                tr("Drag the frame's edges or corners to crop, or outside it to straighten.")
                    .into(),
            );
            return;
        }
        if let Some(op) = catalog::find("crop") {
            let mut params = b.params();
            if let Some((w, h)) = target {
                params.insert("out_width".into(), serde_json::json!(w));
                params.insert("out_height".into(), serde_json::json!(h));
            }
            self.run_catalog(op, params);
        }
        self.crop = None;
    }

    /// Where a fill applies on the active image: the selection's coverage,
    /// or everywhere.
    /// [`App::fill_cover`] for a catalog operation: a stroke covers its line,
    /// which lies outside the selection too.
    fn fill_cover_for(
        &self,
        op: &catalog::Operation,
        params: &serde_json::Map<String, serde_json::Value>,
    ) -> Option<Mask> {
        if matches!(op.name, "stroke" | "picture_hose" | "shape") {
            let d = self.docs.get(self.active)?;
            let sel = self.selection().map(|s| s.coverage(edge(self.tools.edge)));
            return Some(catalog::fill_cover(
                op,
                params,
                sel.as_ref(),
                d.img.w,
                d.img.h,
            ));
        }
        self.fill_cover()
    }

    fn fill_cover(&self) -> Option<Mask> {
        let d = self.docs.get(self.active)?;
        Some(
            self.selection()
                .map(|s| s.coverage(edge(self.tools.edge)))
                .unwrap_or_else(|| Mask::full(d.img.w, d.img.h)),
        )
    }

    /// Run a pixel operation on a worker thread.
    fn run_pixel(&mut self, cmd: Cmd, params: OpParams, chosen: Chosen) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let backup = d.last_backup().cloned();
        let mix = std::mem::take(&mut self.next_mix);
        let fill = apply::is_fill(cmd).then(|| self.fill_cover()).flatten();
        // W-24: run away from the page.
        if apply::worker_cmd(&format!("{cmd:?}")).is_some() {
            return self.run_classic_job(cmd, params, chosen, backup, mix, fill);
        }
        self.run_job_on(job_title(cmd), fill, move |src, mut rng| {
            let out = compute(cmd, &params, &src, &chosen, backup.as_ref(), &mut rng, mix);
            Ok((out, rng))
        });
    }

    /// W-24: a classic command's input as a task.
    #[allow(clippy::too_many_arguments)]
    fn classic_input(
        &self,
        cmd: Cmd,
        params: &OpParams,
        chosen: &Chosen,
        backup: Option<Image>,
        mix: Mix,
        src: Image,
        hidden: Option<&Mask>,
    ) -> crate::engine::work::Input {
        let mut images = catalog::Images::new();
        if let Some(b) = backup {
            images.insert("backup".into(), b);
        }
        if let Some(p) = &params.pattern {
            images.insert("pattern".into(), (**p).clone());
        }
        if let Some(a) = hidden {
            images.insert(
                "layer_alpha".into(),
                Image {
                    w: a.w,
                    h: a.h,
                    px: a.data.iter().map(|&v| [v, v, v]).collect(),
                },
            );
        }
        crate::engine::work::Input {
            task: crate::engine::work::Task::Classic {
                cmd: format!("{cmd:?}"),
                params: apply::params_to_json(params),
                scope: apply::scope_to_json(chosen.scope),
                mix,
                rng: self.rng.state(),
            },
            img: src,
            // The selection's blend weights, as bytes.
            alpha: chosen.selection.as_ref().map(|(s, e)| {
                let w = s.weights(*e);
                Mask {
                    w: w.w,
                    h: w.h,
                    data: w.data,
                }
            }),
            sel: Some(chosen.selected.clone()),
            images,
            stack: None,
        }
    }

    /// W-24: [`Self::run_pixel`] as a task, run on a thread on the
    /// desktop and in the Web Worker in the browser.
    fn run_classic_job(
        &mut self,
        cmd: Cmd,
        params: OpParams,
        chosen: Chosen,
        backup: Option<Image>,
        mix: Mix,
        fill: Option<Mask>,
    ) {
        let title = job_title(cmd);
        let keep_backup = self.tools.backup;
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        if let Some(why) = d.pixel_refusal() {
            self.message = Some(shown(why));
            return;
        }
        // Filters must not mix in the color under transparent pixels (not
        // for fills, which put color there).
        let hidden = d.stack.active_alpha().filter(|_| fill.is_none()).cloned();
        let mut input = self.classic_input(
            cmd,
            &params,
            &chosen,
            backup,
            mix,
            d.img.clone(),
            hidden.as_ref(),
        );
        // L-111.
        if fill.is_none()
            && let Some(lo) = d.deep_lo()
        {
            input
                .images
                .insert(crate::engine::work::DEEP_LO.to_string(), lo);
        }
        let ctx = self.egui.clone();
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        if keep_backup {
            d.push_undo(title);
        }
        let rx = platform::run_task(input, platform::Lane::Job, &ctx, |r| {
            let (out, state) = r.and_then(|o| pixels_output(o, None))?;
            Ok((out, LcgRand::from_state(state.unwrap_or_default())))
        });
        self.job = Some(Job {
            reopen: None,
            doc: d.id,
            title,
            recorded: keep_backup,
            fill,
            clear: None,
            stack_undo: None,
            rx,
        });
    }

    /// A job that fills: a transparent layer gains coverage where it
    /// applies (`cover`).
    fn run_job_on(
        &mut self,
        title: &'static str,
        fill: Option<Mask>,
        f: impl FnOnce(Image, LcgRand) -> Result<(Image, LcgRand), String> + Clone + Send + 'static,
    ) {
        self.run_job_labeled(title, None, fill, f)
    }

    /// [`Self::run_job_on`], with History saying `history` instead of the
    /// title (UX-103).
    fn run_job_labeled(
        &mut self,
        title: &'static str,
        history: Option<String>,
        fill: Option<Mask>,
        f: impl FnOnce(Image, LcgRand) -> Result<(Image, LcgRand), String> + Clone + Send + 'static,
    ) {
        let backup = self.tools.backup;
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        if let Some(why) = d.pixel_refusal() {
            self.message = Some(shown(why));
            return;
        }
        if backup {
            d.push_undo(history.as_deref().unwrap_or(title));
        }
        let recorded = backup;
        let src = d.img.clone();
        // L-111: on a 16-bit layer it runs on the picture and on its
        // neighbor, and the two results are taken together.
        let deep = d
            .stack
            .active_layer()
            .fractions()
            .filter(|_| fill.is_none())
            .cloned();
        // Filters must not mix in the color under transparent pixels (not
        // for fills, which put color there).
        let hidden = d.stack.active_alpha().filter(|_| fill.is_none()).cloned();
        let rng = self.rng.clone();
        let rx = platform::spawn(move || {
            let run =
                |src: Image, f: &dyn Fn(Image, LcgRand) -> Result<(Image, LcgRand), String>| {
                    let (src, restore) = match hidden.clone() {
                        Some(a) => match crate::engine::layers::bleed_hidden(&src, &a) {
                            Some(b) => (b, Some((src, a))),
                            None => (src, None),
                        },
                        None => (src, None),
                    };
                    f(src, rng.clone()).map(|(mut out, r)| {
                        if let Some((orig, a)) = &restore {
                            crate::engine::layers::restore_hidden(&mut out, orig, a);
                        }
                        (out, r)
                    })
                };
            // A panic in an operation must not take the program down.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let once = f.clone();
                let first = run(src.clone(), &move |i, r| once.clone()(i, r))?;
                let Some(d) = &deep else {
                    return Ok((Output::Pixels(first.0), first.1));
                };
                let near = run(crate::depth::neighbor(&src), &move |i, r| f.clone()(i, r))?;
                if (first.0.w, first.0.h) != (near.0.w, near.0.h) {
                    return Ok((Output::Pixels(first.0), first.1));
                }
                let (img, merged) = d.merge(&first.0, &near.0);
                Ok((Output::PixelsDeep(img, merged), first.1))
            }))
            .unwrap_or_else(|_| Err("Unknown error.".to_string()))
        });
        self.job = Some(Job {
            reopen: None,
            doc: d.id,
            title,
            recorded,
            fill,
            clear: None,
            stack_undo: None,
            rx,
        });
    }

    /// A change of size or geometry: on a layered image it applies to every
    /// layer (`Stack::map_geometry`). W-24: a task, run on a thread on the
    /// desktop and in a Web Worker in the browser.
    fn run_geometry_task(
        &mut self,
        title: &'static str,
        shape: crate::engine::work::Shape,
        sel: Option<Mask>,
        images: catalog::Images,
    ) {
        let backup = self.tools.backup;
        let ctx = self.egui.clone();
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        // UX-16: one layer like several: the whole stack is kept for
        // Undo and every layer changes with its transparency (the
        // one-layer shortcut kept only the pixels, so undoing a crop left
        // the stack at the cropped size, and it dropped the transparency).
        // The Undo step is recorded when the new layers arrive, with the
        // old ones moved into it (W-24: not copied now).
        let stack = d.current_stack();
        let input = crate::engine::work::Input {
            task: crate::engine::work::Task::Geometry(shape),
            img: Image::new(1, 1, [0; 3]),
            alpha: None,
            sel,
            images,
            stack: Some(stack),
        };
        let rng = self.rng.clone();
        let rx = platform::run_task(input, platform::Lane::Job, &ctx, move |r| {
            r.and_then(crate::engine::work::Output::stack)
                .map(|st| (Output::Layers(st), rng))
        });
        self.job = Some(Job {
            clear: None,
            reopen: None,
            doc: d.id,
            title,
            recorded: false,
            fill: None,
            stack_undo: backup.then_some(title),
            rx,
        });
    }

    #[doc(hidden)]
    /// For tests: the active layer's mask at a pixel.
    pub fn doc_alpha_for_test(&self, x: usize, y: usize) -> Option<u8> {
        match &self.docs.get(self.active)?.stack.active_layer().content {
            crate::engine::layers::Content::Pixels { alpha, .. } => {
                alpha.data.get(y * alpha.w + x).copied()
            }
            _ => None,
        }
    }

    #[doc(hidden)]
    /// For tests: the active layer's styles, as `kind:shown` words.
    pub fn styles_for_test(&self) -> Vec<String> {
        self.docs.get(self.active).map_or_else(Vec::new, |d| {
            d.stack
                .active_layer()
                .styles
                .iter()
                .map(|s| format!("{}:{}", s.kind.name(), s.enabled))
                .collect()
        })
    }

    #[doc(hidden)]
    pub fn mask_value_for_test(&self, x: usize, y: usize) -> Option<u8> {
        let m = self
            .docs
            .get(self.active)?
            .stack
            .active_layer()
            .mask
            .as_ref()?;
        m.data.get(y * m.w + x).copied()
    }

    #[doc(hidden)]
    /// For tests: a job that takes a few seconds and would replace the
    /// active layer with black.
    pub fn start_slow_job_for_test(&mut self) {
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        d.push_undo(n_("Slow"));
        let (tx, rx) = mpsc::channel();
        let img = Image::new(d.img.w, d.img.h, [0; 3]);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(4));
            let _ = tx.send(Ok((Output::Pixels(img), LcgRand::default())));
        });
        self.job = Some(Job {
            clear: None,
            reopen: None,
            doc: d.id,
            title: "Slow",
            recorded: true,
            fill: None,
            stack_undo: None,
            rx,
        });
    }

    /// Drops the running job: its result is thrown away and it leaves
    /// nothing in History (UX-35).
    fn cancel_job(&mut self) {
        let Some(job) = self.job.take() else { return };
        if job.recorded
            && let Some(d) = self.docs.iter_mut().find(|d| d.id == job.doc)
        {
            d.drop_last_undo();
        }
        if let Some((tx, body)) = self.agent_waiting.take() {
            let _ = tx.send(Some(agent::failure(&body, "canceled")));
        }
        self.notice = Some((tr("Stopped").into(), self.egui.input(|i| i.time) + 3.0));
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        match job.rx.try_recv() {
            Ok(r) => {
                let (id, recorded, job_label) = (job.doc, job.recorded, job.title);
                let reopen = job.reopen.clone();
                let (fill, clear, stack_undo) = self
                    .job
                    .take()
                    .map_or((None, None, None), |j| (j.fill, j.clear, j.stack_undo));
                match r {
                    Ok((out, rng)) => {
                        self.rng = rng;
                        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
                            match out {
                                Output::Pixels(img) => {
                                    commit_pixels(d, img, fill);
                                    if let Some(c) = &clear {
                                        d.clear_alpha(c);
                                    }
                                }
                                Output::PixelsDeep(img, deep) => {
                                    d.set_image_deep(img, deep);
                                    if let Some(c) = &clear {
                                        d.clear_alpha(c);
                                    }
                                }
                                Output::Layers(st) => match stack_undo {
                                    Some(label) => d.set_stack_recorded(label, st),
                                    None => d.set_stack(st),
                                },
                                Output::Selection(m, how) => {
                                    let cur =
                                        d.selection.as_ref().map(|s| s.coverage(sel::Edge::Sharp));
                                    let new = crate::engine::workspace::combine(cur, m, how, 0);
                                    let new = new.and_then(Selection::from_soft);
                                    d.change_selection(job_label, new);
                                }
                                Output::LayerMask(m) => {
                                    let note = background_note(&m);
                                    if let Err(e) = d.layer_command_named(
                                        &LayerCmd::MaskFromSelection,
                                        Some(&m),
                                        Some(job_label),
                                    ) {
                                        self.message = Some(shown(&e));
                                    } else if note.is_some() {
                                        // UX-93: say what it found, plainly.
                                        self.message = note;
                                    }
                                }
                                Output::Agent { reply, after } => {
                                    if let Some(a) = after {
                                        agent::adopt(d, a);
                                    }
                                    #[cfg(not(target_arch = "wasm32"))]
                                    let reply = self.offer_for_agent(reply);
                                    if let Some((tx, _)) = self.agent_waiting.take() {
                                        let _ = tx.send(reply);
                                    }
                                }
                            }
                        }
                        // The image went away: the agent still gets an answer.
                        if let Some((tx, body)) = self.agent_waiting.take() {
                            let _ = tx.send(Some(agent::failure(&body, "the image was closed")));
                        }
                    }
                    Err(e) => {
                        // A failed command changes nothing and leaves no
                        // history step (spec/History.agda).
                        if recorded && let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
                            d.drop_last_undo();
                        }
                        if let Some((tx, body)) = self.agent_waiting.take() {
                            let _ = tx.send(Some(agent::failure(&body, &e)));
                        }
                        // UX-175: a failed Apply from the panel reopens it,
                        // with the reason shown there; "Applied" goes.
                        match reopen {
                            Some((op, p)) => {
                                self.notice = None;
                                // The real reason replaces "could not be made".
                                self.message = None;
                                self.panel_error =
                                    Some((op.name, p.clone(), said_for(op.name, &e)));
                                self.dialog = Some(Dialog::Catalog(op, p));
                                self.panel.visible = true;
                                self.panel.tab = shell::DockTab::Operation;
                            }
                            None => self.message = Some(shown(&e)),
                        }
                    }
                }
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(30))
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.job = None;
                self.message = Some(tr("Operation failed.").into());
            }
        }
    }

    /// the status bar's reason from a failed preview goes (it was
    /// about that preview), unless something else was said since.
    fn take_back_preview_said(&mut self) {
        if let Some(said) = self.preview_said.take()
            && self.message.as_deref() == Some(said.as_str())
        {
            self.message = None;
        }
    }

    /// The panel closed: its preview, and what a failed one said, go.
    pub(super) fn close_preview(&mut self) {
        self.preview = Preview::default();
        self.take_back_preview_said();
    }

    /// F-4: Image › Color profile › Convert to sRGB.
    fn convert_to_srgb(&mut self) {
        if let Some(d) = self.docs.get_mut(self.active)
            && d.convert_to_srgb().is_some()
        {
            let until = self.egui.input(|i| i.time) + 4.0;
            self.notice = Some((tr("Convert to sRGB").to_string(), until));
        }
    }

    fn start_place(&mut self, frag: Fragment) {
        if frag.img.w == 0 || frag.img.h == 0 {
            return;
        }
        self.interaction.clear();
        let rect = egui::Rect::from_min_size(
            pos2(frag.x as f32, frag.y as f32),
            vec2(frag.img.w as f32, frag.img.h as f32),
        );
        let profile = self
            .docs
            .get(self.active)
            .and_then(|d| d.stack.profile.clone());
        let tex = fragment_texture(&self.egui, &frag, profile.as_ref());
        self.state = State::Place(Placing {
            frag,
            rect,
            tex,
            to_layer: false,
        });
    }

    /// L-10 (paste): a pasted picture, placed, then put on a new layer.
    fn start_paste(&mut self, mut frag: Fragment) {
        // F-4: a picture from outside is sRGB; into this picture's space.
        if let Some(d) = self.docs.get(self.active) {
            frag.img = crate::formats::icc::into_space(frag.img, d.stack.profile.as_ref());
        }
        self.start_place(frag);
        if let State::Place(p) = &mut self.state {
            p.to_layer = true;
        }
    }

    fn accept_place(&mut self) {
        self.accept_place_as(n_("Place"));
    }

    /// Places the floating piece, named `label` in History.
    fn accept_place_as(&mut self, label: &str) {
        let State::Place(pl) = std::mem::replace(&mut self.state, State::Idle) else {
            return;
        };
        let backup = self.tools.backup;
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let r = pl.rect;
        let (w, h) = (
            r.width().round().max(1.0) as usize,
            r.height().round().max(1.0) as usize,
        );
        if w.saturating_mul(h) > MAX_PIXELS {
            self.message = Some(tr("Fragment too large.").into());
            return;
        }
        if pl.to_layer {
            // L-10: its own layer, transparent around it; one step.
            let blank = Image::new(d.stack.w, d.stack.h, [0; 3]);
            let (img, alpha) = transform::place_fragment(
                &blank,
                &pl.frag,
                r.min.x.round() as i64,
                r.min.y.round() as i64,
                w,
                h,
            );
            return self.layer_cmd(LayerCmd::Paste { img, alpha });
        }
        let (img, mask) = transform::place_fragment(
            &d.img,
            &pl.frag,
            r.min.x.round() as i64,
            r.min.y.round() as i64,
            w,
            h,
        );
        if backup {
            d.push_undo(label);
        }
        d.set_image(img);
        // The placed fragment becomes the selection.
        d.selection = Selection::new(mask, AreaKind::Rect, false);
    }

    fn apply_rubber(&mut self) {
        let state = std::mem::replace(&mut self.state, State::Idle);
        let State::Rubber {
            mut pending,
            roi,
            from: Some(a),
            to: Some(b),
        } = state
        else {
            self.state = state;
            return;
        };
        let ip = |p: egui::Pos2| (p.x.round() as i64, p.y.round() as i64);
        pending.params.rubber = (ip(a), ip(b));
        let Some(chosen) = self.chosen() else { return };
        match (&chosen.selection, self.docs.get(self.active)) {
            (Some((s, _)), Some(d)) => {
                if let Some(f) = apply::make_fragment(
                    Cmd::Rubber,
                    &pending.params,
                    &d.img,
                    &s.mask,
                    roi,
                    s.elliptic,
                ) {
                    self.start_place(f);
                }
            }
            _ => self.run_pixel(pending.cmd, pending.params, chosen),
        }
    }

    fn handle_canvas(&mut self, events: Vec<Event>) {
        for e in events {
            match e {
                Event::Hover(h) => self.hover = h,
                Event::Split(at) => self.panel.split_at = at,
                // Esc closes menus and dialogs first; only then does it act
                // on the canvas.
                Event::Escape
                    if self.dialog.is_some() || self.popup_was_open || self.window_open() => {}
                // M-9: Escape cancels an open transform first.
                Event::Escape if self.transform.is_some() => self.transform_close(false),
                Event::Escape => match self.state {
                    State::Idle => self.set_selection(n_("Deselect"), None),
                    _ => self.state = State::Idle,
                },
                Event::Transform(a) => self.transform_live(a),
                Event::TransformBack(a) if a.is_identity() => self.transform_close(false),
                Event::TransformBack(a) => self.transform_live(a),
                Event::Picked(Some(c)) => self.tools.color = c,
                Event::Picked(None) => {
                    self.message = Some(tr(TRANSPARENT_PICK).into());
                }
                Event::CropSet(b) => self.crop = Some(b),
                Event::CropApply => self.apply_crop(),
                Event::Gradient(a, b) => {
                    // UX-180: one History step through the gradient operation.
                    if let Some(op) = catalog::find("gradient_line") {
                        let shape = match self.tools.gradient {
                            crate::ops::fill::Shape::Radial => "radial",
                            crate::ops::fill::Shape::Reflected => "reflected",
                            crate::ops::fill::Shape::Linear => "linear",
                        };
                        let mut p = serde_json::Map::new();
                        p.insert("points".into(), serde_json::json!([[a.x, a.y], [b.x, b.y]]));
                        p.insert("shape".into(), serde_json::json!(shape));
                        p.insert(
                            "from".into(),
                            serde_json::json!(catalog::to_hex(self.tools.color)),
                        );
                        p.insert(
                            "to".into(),
                            serde_json::json!(catalog::to_hex(self.tools.color2)),
                        );
                        self.run_catalog(op, p);
                    }
                }
                Event::Shape(a, b) => {
                    // S-2: one History step through the shape operation.
                    let t = &self.tools;
                    if t.shape_width == 0 && !(t.shape_fill && t.shape_kind.closed()) {
                        // L-3: nothing to draw is no step; say why.
                        self.message = Some(
                            tr("Nothing to draw: Width is 0 and Fill is off. Set a width or turn Fill on.").into(),
                        );
                    } else if let Some(op) = catalog::find("shape") {
                        let t = &self.tools;
                        let mut p = serde_json::Map::new();
                        p.insert("kind".into(), serde_json::json!(t.shape_kind.name()));
                        p.insert("points".into(), serde_json::json!([[a.x, a.y], [b.x, b.y]]));
                        p.insert("width".into(), serde_json::json!(t.shape_width));
                        p.insert("color".into(), serde_json::json!(catalog::to_hex(t.color)));
                        p.insert("fill".into(), serde_json::json!(t.shape_fill));
                        p.insert(
                            "fill_color".into(),
                            serde_json::json!(catalog::to_hex(t.shape_fill_color)),
                        );
                        p.insert("radius".into(), serde_json::json!(t.shape_radius));
                        self.run_catalog(op, p);
                    }
                }
                Event::Measure(a, b) => {
                    if let Some(d) = self.docs.get(self.active) {
                        self.ruler = Some((d.id, a, b));
                    }
                }
                Event::MoveLayer(dx, dy) => self.layer_cmd(LayerCmd::Offset(dx, dy)),
                Event::OpDrag(a, b) => {
                    if let Some(Dialog::Catalog(op, params)) = &mut self.dialog {
                        drags::apply_drag(op.name, params, a, b);
                    }
                }
                Event::OpPath(points) => {
                    let size = match &self.dialog {
                        Some(Dialog::Catalog(op, _))
                            if matches!(op.name, "red_eye" | "control_points") =>
                        {
                            self.red_eye_size
                        }
                        _ => self.tools.heal_size,
                    };
                    let radius = (size as f64 / 2.0).max(1.0);
                    if let Some(Dialog::Catalog(op, params)) = &mut self.dialog {
                        let added = drags::apply_path(op.name, params, &points, radius);
                        if added > 0 {
                            self.heal_groups.push(added);
                        }
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                Event::ObjectAt(p, how) => self.select_object_at(p, how.engine()),
                #[cfg(target_arch = "wasm32")]
                Event::ObjectAt(..) => self.message = Some(
                    tr("Object selection needs the desktop app (it runs a model on this computer).").into(),
                ),
                Event::Heal(points) => {
                    let r = (self.tools.heal_size as f64 / 2.0).max(1.0);
                    let spots: Vec<serde_json::Value> = points
                        .iter()
                        .map(|p| serde_json::json!([p.x as f64, p.y as f64, r]))
                        .collect();
                    if let Some(op) = catalog::find("heal") {
                        let mut params = serde_json::Map::new();
                        params.insert("spots".into(), serde_json::Value::Array(spots));
                        self.run_catalog(op, params);
                    }
                }
                Event::ShapeDone(shape, op) => {
                    let Some(d) = self.docs.get(self.active) else {
                        continue;
                    };
                    if shape.is_degenerate() {
                        continue;
                    }
                    let mask = shape.to_mask(d.img.w, d.img.h);
                    let (kind, elliptic) = match shape {
                        canvas::Shape::Rect(..) => (AreaKind::Rect, false),
                        canvas::Shape::Ellipse(..) => (AreaKind::Ellipse, true),
                        canvas::Shape::Polygon(_) => (AreaKind::Polygon, false),
                        canvas::Shape::Lasso(_) => (AreaKind::Freehand, false),
                    };
                    let label = match kind {
                        AreaKind::Ellipse => n_("Ellipse selection"),
                        AreaKind::Polygon => n_("Polygon selection"),
                        AreaKind::Freehand => n_("Lasso selection"),
                        _ => n_("Rectangle selection"),
                    };
                    let s = Selection::combine(d.selection.as_ref(), mask, kind, elliptic, op);
                    self.set_selection(label, s);
                }
                Event::WandClick(p, op) => {
                    let Some(d) = self.docs.get(self.active) else {
                        continue;
                    };
                    let (x, y) = (p.x.max(0.0) as usize, p.y.max(0.0) as usize);
                    if x >= d.img.w || y >= d.img.h {
                        continue;
                    }
                    let mode = if self.tools.wand_hsv {
                        sel::Match::Hsv
                    } else {
                        sel::Match::Rgb
                    };
                    let m = sel::magic_wand(
                        &d.img,
                        (x, y),
                        self.tools.wand_tolerance as i32,
                        mode,
                        self.tools.wand_unifold,
                    );
                    let s =
                        Selection::combine(d.selection.as_ref(), m, AreaKind::MagicWand, false, op);
                    self.set_selection(n_("Magic wand"), s);
                }
                Event::TextAt(p, op) => self.text_at(p, op),
                Event::MoveSelection(dx, dy) => {
                    let s = self.selection().and_then(|s| s.translated(dx, dy));
                    self.set_selection(n_("Move selection"), s);
                }
                Event::Deselect => self.set_selection(n_("Deselect"), None),
                Event::BrushDown { erase } => self.brush_event(Deferred::Down(erase)),
                Event::BrushDab(p, pressure)
                    if self.docs.get(self.active).is_some_and(|d| d.edit_mask) =>
                {
                    self.mask_dab(p, pressure)
                }
                Event::BrushDab(p, pressure) => self.brush_event(Deferred::Dab(p, pressure)),
                Event::BrushUp => {
                    self.mask_stroke = None;
                    self.brush_event(Deferred::Up);
                }
                // UX-374: two fingers tapped undo, three redo (as Edit's
                // commands do, once the canvas is done with this frame).
                Event::Tap(fingers) => {
                    self.tap_cmd = match fingers {
                        2 => Some(Cmd::Undo),
                        3 => Some(Cmd::Redo),
                        _ => None,
                    };
                }
                Event::CloneRef(p) => {
                    self.ensure_brush();
                    if let Some(s) = &mut self.brush {
                        s.clone_ref = Some(p);
                    }
                }
                Event::RubberSet(a, b) => {
                    if let State::Rubber { from, to, .. } = &mut self.state {
                        *from = Some(a);
                        *to = Some(b);
                    }
                }
                Event::RubberApply => self.apply_rubber(),
                Event::PlaceSet(r) => {
                    if let State::Place(pl) = &mut self.state {
                        pl.rect = r;
                    }
                }
                Event::PlaceAccept => self.accept_place(),
            }
        }
    }

    /// Keep a painting session for the current image and effect, preparing
    /// the effect in the background when it can be computed once.
    fn ensure_brush(&mut self) {
        // The Clone stamp clones; the brush gets back what it painted with
        // before (UX-321).
        match self.tools.tool {
            Tool::Clone if self.brush_effect_name() != "Clone" => {
                self.brush_before_clone = Some((self.brush_effect.clone(), self.brush_op.clone()));
                self.pick_brush(BrushPick::Preset(1));
            }
            Tool::Brush => {
                if let Some((effect, op)) = self.brush_before_clone.take() {
                    self.brush_effect = effect;
                    self.brush_op = op;
                    self.effect_gen += 1;
                    self.brush = None;
                }
            }
            _ => {}
        }
        if !self.tools.tool.paints() {
            self.brush = None;
            return;
        }
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        if self
            .brush
            .as_ref()
            .is_some_and(|s| s.doc == d.id && s.version == d.version && s.effect == self.effect_gen)
        {
            return;
        }
        let backup = d.img.clone();
        let fx = &self.brush_effect;
        if let Some((op, p)) = self.brush_op.clone() {
            // OM-14: an effect made from a small neighborhood is made
            // where the brush goes, a square at a time.
            #[cfg(not(target_arch = "wasm32"))]
            if catalog::is_local(op, &p) {
                self.brush = Some(BrushSession {
                    doc: d.id,
                    version: d.version,
                    effect: self.effect_gen,
                    processed: Some(backup.clone()),
                    deferred: Default::default(),
                    lazy: Some({
                        let mut l = LazySquares::new(op, p, backup.w, backup.h);
                        l.prefetching = !self.brush_no_prefetch;
                        l
                    }),
                    backup,
                    preparing: None,
                    stroke: None,
                    last: None,
                    last_pressure: 1.0,
                    erase: false,
                    clone_ref: None,
                    clone_offset: None,
                    opaque: true,
                });
                return;
            }
            // A catalog operation: computed once, for the whole picture;
            // W-24: away from the page.
            let src = backup.clone();
            let input = crate::engine::work::Input {
                task: crate::engine::work::Task::Op {
                    op: op.name.to_string(),
                    params: p,
                    mix: Mix::default(),
                    proxy: None,
                },
                img: src.clone(),
                alpha: None,
                sel: None,
                images: catalog::Images::new(),
                stack: None,
            };
            let preparing = Some(platform::run_task(
                input,
                platform::Lane::Job,
                &self.egui,
                move |r| {
                    r.and_then(crate::engine::work::Output::image)
                        .unwrap_or(src)
                },
            ));
            self.brush = Some(BrushSession {
                doc: d.id,
                version: d.version,
                effect: self.effect_gen,
                backup,
                processed: None,
                preparing,
                lazy: None,
                deferred: Default::default(),
                stroke: None,
                last: None,
                last_pressure: 1.0,
                erase: false,
                clone_ref: None,
                clone_offset: None,
                opaque: true,
            });
            return;
        }
        let preparing = apply::pen_once(fx.cmd).then(|| {
            let (cmd, params, src) = (fx.cmd, fx.params.clone(), backup.clone());
            let circle = self.tools.brush == tools::Brush::Circle;
            if apply::worker_cmd(&format!("{cmd:?}")).is_some() {
                // W-24: away from the page, as any classic command.
                let chosen = Chosen {
                    selected: Mask::full(src.w, src.h),
                    selection: None,
                    scope: Scope::Brush { circle },
                };
                let unchanged = src.clone();
                let input = self.classic_input(
                    cmd,
                    &params,
                    &chosen,
                    Some(src.clone()),
                    Mix::default(),
                    src,
                    None,
                );
                return platform::run_task(input, platform::Lane::Job, &self.egui, move |r| {
                    r.and_then(crate::engine::work::Output::image)
                        .unwrap_or(unchanged)
                });
            }
            let mut rng = self.rng.clone();
            platform::spawn(move || {
                let full = Mask::full(src.w, src.h);
                let mut ctx = Ctx {
                    scope: Scope::Brush { circle },
                    mask: &full,
                    rng: &mut rng,
                    backup: Some(&src),
                };
                apply::apply(cmd, &params, &src, src.rect(), &mut ctx)
            })
        });
        self.brush = Some(BrushSession {
            doc: d.id,
            version: d.version,
            effect: self.effect_gen,
            backup,
            processed: None,
            preparing,
            lazy: None,
            deferred: Default::default(),
            stroke: None,
            last: None,
            last_pressure: 1.0,
            erase: false,
            clone_ref: None,
            clone_offset: None,
            opaque: true,
        });
    }

    fn poll_brush(&mut self, ctx: &egui::Context) {
        let mode = self.tools.brush_mode;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(s) = &mut self.brush
            && let (Some(lazy), Some(pre)) = (&mut s.lazy, &mut s.processed)
            && lazy.ahead.is_some()
        {
            if lazy.take_ahead(&s.backup, pre, mode) > 0 {
                ctx.request_repaint();
            }
            if let Some(e) = lazy.failed.take() {
                self.message = Some(shown(&e));
            }
            if lazy.working() || !s.deferred.is_empty() {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
        // Held-back brush events go on, in order, as their squares come.
        #[cfg(not(target_arch = "wasm32"))]
        while let Some(front) = self
            .brush
            .as_ref()
            .and_then(|s| s.deferred.front().copied())
        {
            if let Deferred::Dab(p, pressure) = front {
                let from = self.brush.as_ref().and_then(|s| s.last);
                if !self.squares_for(p, pressure, from).is_empty() {
                    break;
                }
            }
            if let Some(s) = &mut self.brush {
                s.deferred.pop_front();
            }
            self.brush_do(front);
            ctx.request_repaint();
        }
        if let Some(s) = &mut self.brush
            && let Some(rx) = &s.preparing
        {
            match rx.try_recv() {
                Ok(img) => {
                    // UX-176: the effect blended onto the picture by the
                    // brush's mode, once, before any dab.
                    let img =
                        crate::engine::blend::Mix { mode, opacity: 100 }.apply(&s.backup, img);
                    s.processed = Some(img);
                    s.preparing = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30))
                }
                Err(mpsc::TryRecvError::Disconnected) => s.preparing = None,
            }
        }
    }

    /// A brush event: held back, with those after it, while the squares it
    /// paints on are made (OM-14), so the window keeps drawing and says so.
    fn brush_event(&mut self, e: Deferred) {
        if self.brush_waits_for(&e) {
            if let Some(s) = &mut self.brush {
                s.deferred.push_back(e);
            }
            self.want_squares();
            return;
        }
        self.brush_do(e);
    }

    fn brush_do(&mut self, e: Deferred) {
        match e {
            Deferred::Down(erase) => self.brush_down(erase),
            Deferred::Dab(p, pressure) => self.brush_dab(p, pressure),
            Deferred::Up => {
                if let Some(s) = &mut self.brush {
                    s.stroke = None;
                    s.last = None;
                }
            }
        }
    }

    /// The squares a dab at `p` paints on that are not made yet, reaching
    /// from the point `from` (or none).
    #[cfg(not(target_arch = "wasm32"))]
    fn squares_for(&self, p: egui::Pos2, pressure: f32, from: Option<egui::Pos2>) -> Vec<usize> {
        let Some(s) = &self.brush else {
            return Vec::new();
        };
        let Some(l) = &s.lazy else {
            return Vec::new();
        };
        let size = pressure::dab_size(
            self.tools.pen_size,
            self.size_pressure(pressure),
            self.tools.pressure_least,
        );
        // A turned square reaches a half again as far as its side.
        let reach = (size as f32 * 0.75).ceil() + 2.0;
        let from = from.unwrap_or(p);
        let (w, h) = (s.backup.w as f32, s.backup.h as f32);
        let x0 = (from.x.min(p.x) - reach).floor().clamp(0.0, w - 1.0) as usize;
        let y0 = (from.y.min(p.y) - reach).floor().clamp(0.0, h - 1.0) as usize;
        let x1 = (from.x.max(p.x) + reach).ceil().clamp(1.0, w) as usize;
        let y1 = (from.y.max(p.y) + reach).ceil().clamp(1.0, h) as usize;
        l.missing(crate::core::Rect {
            x: x0,
            y: y0,
            w: x1.saturating_sub(x0),
            h: y1.saturating_sub(y0),
        })
    }

    /// Does `e` have to wait: for the events before it, or for squares?
    fn brush_waits_for(&self, e: &Deferred) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(s) = &self.brush else { return false };
            if s.lazy.is_none() {
                return false;
            }
            if !s.deferred.is_empty() {
                return true;
            }
            if let Deferred::Dab(p, pressure) = e
                && !s.erase
                && self.brush_op.is_some()
            {
                return !self.squares_for(*p, *pressure, s.last).is_empty();
            }
        }
        let _ = e;
        false
    }

    /// Asks for the squares the held-back dabs need, and those around the
    /// last of them.
    fn want_squares(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(s) = &self.brush else { return };
            let mut from = s.last;
            let mut needed: Vec<usize> = Vec::new();
            let mut last_dab = None;
            for e in &s.deferred {
                if let Deferred::Dab(p, pressure) = e {
                    for i in self.squares_for(*p, *pressure, from) {
                        if !needed.contains(&i) {
                            needed.push(i);
                        }
                    }
                    from = Some(*p);
                    last_dab = Some((*p, *pressure));
                }
            }
            let around = last_dab.map(|(p, pressure)| {
                let size = pressure::dab_size(
                    self.tools.pen_size,
                    self.size_pressure(pressure),
                    self.tools.pressure_least,
                ) as f32;
                let r = size.ceil() as usize + 2;
                crate::core::Rect {
                    x: (p.x.max(0.0) as usize).saturating_sub(r),
                    y: (p.y.max(0.0) as usize).saturating_sub(r),
                    w: 2 * r,
                    h: 2 * r,
                }
            });
            if let Some(s) = &mut self.brush
                && let Some(l) = &mut s.lazy
            {
                let backup = &s.backup;
                let (bw, bh) = (backup.w, backup.h);
                let around = around.map(|mut r| {
                    r.w = r.w.min(bw.saturating_sub(r.x));
                    r.h = r.h.min(bh.saturating_sub(r.y));
                    r
                });
                l.want(needed, around, backup);
            }
        }
    }

    fn brush_down(&mut self, erase: bool) {
        self.ensure_brush();
        let backup = self.tools.backup;
        if let Some(why) = self.docs.get(self.active).and_then(|d| d.pixel_refusal()) {
            self.message = Some(shown(why));
            return;
        }
        if let (Some(s), Some(d)) = (&mut self.brush, self.docs.get_mut(self.active)) {
            s.opaque = d.active_is_opaque();
            // One undo step per stroke.
            if backup {
                d.push_undo(n_("Brush stroke"));
            }
            s.stroke = Some(sel::Stroke::begin(3));
            s.last = None;
            s.erase = erase;
            s.clone_offset = None;
        }
    }

    /// A dab of the brush on the active layer's mask: black hides, white
    /// shows, softened by the brush's softness (UX-37). One History step
    /// per stroke.
    fn mask_dab(&mut self, p: egui::Pos2, pressure: f32) {
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        if d.stack.active_layer().mask.is_none() {
            return;
        }
        if self.mask_stroke.is_none() {
            d.push_stack_undo(n_("Paint mask"));
            self.mask_stroke = Some(None);
        }
        let last = self.mask_stroke.flatten();
        let drives_size = self.tools.pressure_target.size();
        let size = pressure::dab_size(
            self.tools.pen_size,
            if drives_size { pressure } else { 1.0 },
            self.tools.pressure_least,
        ) as f32;
        let (value, soft) = (
            if self.tools.mask_reveal { 255.0 } else { 0.0 },
            self.tools.brush_edge != tools::Edge::Sharp,
        );
        let round = self.tools.brush == tools::Brush::Circle;
        let from = last.unwrap_or(p);
        let spacing = (size / 4.0).max(1.0);
        let n = ((from.distance(p) / spacing).ceil() as usize).max(1);
        if let Some(m) = d.stack.active_layer_mut().mask.as_mut() {
            let r = size / 2.0;
            for i in 1..=n {
                let c = if last.is_none() {
                    p
                } else {
                    from.lerp(p, i as f32 / n as f32)
                };
                let (x0, x1) = (
                    (c.x - r).floor().max(0.0) as usize,
                    ((c.x + r).ceil().max(0.0) as usize).min(m.w),
                );
                let (y0, y1) = (
                    (c.y - r).floor().max(0.0) as usize,
                    ((c.y + r).ceil().max(0.0) as usize).min(m.h),
                );
                for y in y0..y1 {
                    for x in x0..x1 {
                        let (dx, dy) = (x as f32 + 0.5 - c.x, y as f32 + 0.5 - c.y);
                        let dist = if round {
                            (dx * dx + dy * dy).sqrt()
                        } else {
                            dx.abs().max(dy.abs())
                        };
                        if dist > r {
                            continue;
                        }
                        let w = if soft {
                            (1.0 - dist / r).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        let v = &mut m.data[y * m.w + x];
                        *v = (*v as f32 + (value - *v as f32) * w).round() as u8;
                    }
                }
            }
        }
        d.touch();
        self.mask_stroke = Some(Some(p));
    }

    /// UX-352: the pressure a dab's size follows: full when the pressure
    /// drives only the opacity.
    #[cfg(not(target_arch = "wasm32"))]
    fn size_pressure(&self, pressure: f32) -> f32 {
        if self.tools.pressure_target.size() {
            pressure
        } else {
            1.0
        }
    }

    fn brush_dab(&mut self, p: egui::Pos2, pressure: f32) {
        let (Some(s), Some(d)) = (&mut self.brush, self.docs.get_mut(self.active)) else {
            return;
        };
        let Some(stroke) = s.stroke.as_mut() else {
            return;
        };
        let fx = &self.brush_effect;
        let catalog_fx = self.brush_op.is_some();
        // A catalog effect reads the precomputed picture, like Smoothing.
        let cmd = if catalog_fx { Cmd::Smoothing } else { fx.cmd };
        if (catalog_fx || apply::pen_once(cmd)) && !s.erase && s.processed.is_none() {
            return; // still preparing; the status bar says so
        }
        // UX-274: a dab's size follows the pressure along the stroke.
        let full = self.tools.pen_size;
        let least = self.tools.pressure_least;
        let target = self.tools.pressure_target;
        let dab = |pr: f32| {
            pressure::dab_size(full, if target.size() { pr } else { 1.0 }, least) as usize
        };
        let size = dab(pressure);
        let kind = if self.tools.brush == tools::Brush::Circle {
            sel::BrushKind::Circle
        } else {
            sel::BrushKind::Square
        };
        let mut pen = sel::PenParams {
            brush: sel::Brush { size, kind },
            edge: edge(self.tools.brush_edge),
            airbrush: 16000,
            angle: self.tools.brush_angle,
        };
        let push = cmd == Cmd::Move && fx.params.push;
        if cmd == Cmd::Move && !push && !s.erase && s.clone_offset.is_none() {
            let Some(r) = s.clone_ref else {
                self.message = Some(tr("Shift-click the spot to clone from first").into());
                return;
            };
            s.clone_offset = Some(((r.x - p.x).round() as i64, (r.y - p.y).round() as i64));
        }
        // Dabs along the drag (dabbing only at mouse-move events would
        // leave gaps on fast strokes).
        let from = s.last.unwrap_or(p);
        let spacing = (size as f32 / 2.0).max(1.0);
        let n = ((from.distance(p) / spacing).ceil() as usize).max(1);
        let from_pressure = if s.last.is_none() {
            pressure
        } else {
            s.last_pressure
        };
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut brush_error: Option<String> = None;
        for i in 1..=n {
            let c = if s.last.is_none() {
                p
            } else {
                from.lerp(p, i as f32 / n as f32)
            };
            let ci = (c.x.floor() as i32, c.y.floor() as i32);
            let size = dab(from_pressure + (pressure - from_pressure) * i as f32 / n as f32);
            pen.brush.size = size;
            // UX-203: the square dab's angle: along the stroke or as set,
            // turned at random by up to the jitter's share of a full turn.
            if kind == sel::BrushKind::Square {
                let base = if self.tools.angle_follow && from != p {
                    (p.y - from.y).atan2(p.x - from.x).to_degrees()
                } else {
                    self.tools.brush_angle
                };
                let jitter = if self.tools.angle_jitter > 0 {
                    (self.rng.rand() as f32 / 32767.0 - 0.5) * 3.6 * self.tools.angle_jitter as f32
                } else {
                    0.0
                };
                pen.angle = base + jitter;
            }
            // Everything happens on the dab's box only (a turned square's
            // is wider).
            let reach = sel::dab_reach(size, kind == sel::BrushKind::Square, pen.angle);
            let r = sel::dab_rect(ci, reach, d.img.w, d.img.h);
            if r.is_empty() {
                stroke.advance();
                continue;
            }
            let local = (ci.0 - r.x as i32, ci.1 - r.y as i32);
            let before = d.img.crop(r);
            let mut out = before.clone();
            let mut weights: Option<Mask> = None;
            // UX-352: how much of the dab paints, when pressure drives the
            // opacity. Fills paint over what the last dab left, so each
            // takes a smaller share to reach the opacity in all.
            let share = if target.opacity() && !s.erase {
                let pr = from_pressure + (pressure - from_pressure) * i as f32 / n as f32;
                let op = pressure::dab_opacity(pr, least);
                if apply::is_fill(cmd) || push {
                    pressure::dab_share(op, 2.0)
                } else {
                    op
                }
            } else {
                1.0
            };
            if s.erase {
                sel::paint_dab(
                    &mut out,
                    &s.backup.crop(r),
                    &before,
                    local,
                    &pen,
                    stroke,
                    &mut self.rng,
                );
            } else {
                // Fills accumulate on the current image, the rest reads the
                // image as it was when painting started.
                let source = if apply::is_fill(cmd) || push {
                    before.clone()
                } else {
                    s.backup.crop(r)
                };
                let processed = if push {
                    // B-9: the dab shows the picture as it was one
                    // step behind it along the stroke, so what is under the
                    // brush moves with it.
                    let (mx, my) = ((p.x - from.x) / n as f32, (p.y - from.y) / n as f32);
                    let (dx, dy) = (-(mx.round() as i64), -(my.round() as i64));
                    let (dx, dy) = if s.last.is_none() { (0, 0) } else { (dx, dy) };
                    sel::shifted(&d.img, r, dx, dy)
                } else if cmd == Cmd::Move {
                    let (dx, dy) = s.clone_offset.unwrap_or((0, 0));
                    let mut img = Image::new(r.w, r.h, fx.params.color);
                    for y in 0..r.h {
                        for x in 0..r.w {
                            let (sx, sy) = ((r.x + x) as i64 + dx, (r.y + y) as i64 + dy);
                            if sx >= 0
                                && sy >= 0
                                && (sx as usize) < s.backup.w
                                && (sy as usize) < s.backup.h
                            {
                                img.set(x, y, s.backup.get(sx as usize, sy as usize));
                            }
                        }
                    }
                    img
                } else if let Some(pre) = &mut s.processed {
                    // OM-14: the squares under this dab, made now if the
                    // brush has not been here.
                    #[cfg(not(target_arch = "wasm32"))]
                    if let Some(lazy) = &mut s.lazy
                        && let Err(e) = lazy.fill(r, &s.backup, pre, self.tools.brush_mode)
                    {
                        brush_error = Some(e);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if let Some(lazy) = &mut s.lazy {
                        let around = Some(r);
                        let backup = &s.backup;
                        lazy.want(Vec::new(), around, backup);
                    }
                    pre.crop(r)
                } else {
                    let full = Mask::full(r.w, r.h);
                    let mut ctx = Ctx {
                        scope: Scope::Brush {
                            circle: kind == sel::BrushKind::Circle,
                        },
                        mask: &full,
                        rng: &mut self.rng,
                        backup: Some(&s.backup),
                    };
                    apply::apply(cmd, &fx.params, &source, source.rect(), &mut ctx)
                };
                if !s.opaque {
                    // How strongly this dab applies, pixel by pixel: the
                    // same dab painted white over black.
                    let mut probe = Image::new(r.w, r.h, [0, 0, 0]);
                    let (white, black) = (Image::new(r.w, r.h, [255, 255, 255]), probe.clone());
                    sel::paint_dab(
                        &mut probe,
                        &white,
                        &black,
                        local,
                        &pen,
                        stroke,
                        &mut self.rng.clone(),
                    );
                    weights = Some(Mask {
                        w: r.w,
                        h: r.h,
                        data: probe.px.iter().map(|p| p[0]).collect(),
                    });
                }
                // UX-352: a light touch lays the dab on lightly.
                let processed = if share < 1.0 {
                    let mut faded = processed;
                    for (p, q) in faded.px.iter_mut().zip(&source.px) {
                        for k in 0..3 {
                            p[k] =
                                (q[k] as f32 + (p[k] as f32 - q[k] as f32) * share).round() as u8;
                        }
                    }
                    faded
                } else {
                    processed
                };
                if share < 1.0
                    && let Some(w) = &mut weights
                {
                    for v in &mut w.data {
                        *v = (*v as f32 * share).round() as u8;
                    }
                }
                // UX-181: the Color brush's dab in its own varied color.
                let processed =
                    if cmd == Cmd::FillPlain && !catalog_fx && self.tools.variation != [0; 3] {
                        let mut f = || self.rng.rand() as f32 / 16383.5 - 1.0;
                        let r = [f(), f(), f()];
                        let mut img = processed;
                        for p in &mut img.px {
                            *p = tools::vary(*p, self.tools.variation, r);
                        }
                        img
                    } else {
                        processed
                    };
                sel::paint_dab(
                    &mut out,
                    &processed,
                    &source,
                    local,
                    &pen,
                    stroke,
                    &mut self.rng,
                );
            }
            // Painting stays inside the selection.
            if let Some(selm) = &d.selection {
                for y in 0..r.h {
                    for x in 0..r.w {
                        if selm.mask.get(r.x + x, r.y + y) == 0 {
                            out.set(x, y, before.get(x, y));
                            if let Some(w) = &mut weights {
                                w.data[y * r.w + x] = 0;
                            }
                        }
                    }
                }
            }
            for y in 0..r.h {
                d.img.row_mut(r.y + y)[r.x..r.x + r.w].copy_from_slice(out.row(y));
            }
            if let Some(w) = &weights {
                // Painting on a transparent layer lays down coverage.
                d.paint_alpha(&before, &out, w, (r.x, r.y));
            }
            d.touch_rect(r);
            stroke.advance();
            if s.last.is_none() {
                break;
            }
        }
        s.last = Some(p);
        s.last_pressure = pressure;
        if let Some(e) = brush_error {
            self.message = Some(shown(&e));
        }
    }

    /// Keep the open dialog's live preview up to date (computed off the UI
    /// thread; the latest parameters win).
    fn update_preview(&mut self, ctx: &egui::Context) {
        if self.dialog.is_none()
            && let Some(g) = self.gpu.as_mut()
        {
            g.release();
            g.forget();
            self.preview.native = None;
        }
        // A layer hidden for comparing comes back once its panel is gone.
        if !matches!(self.dialog, Some(Dialog::Adjust { .. })) {
            for d in &mut self.docs {
                d.hide_live(None);
            }
        }
        let brush = self.for_brush();
        let selected = self.selection().is_some();
        let key = match &self.dialog {
            Some(Dialog::Op(cmd, params))
                if (apply::has_preview(*cmd) || apply::geometry_preview(*cmd, selected))
                    && !brush =>
            {
                apply::preview_key(*cmd, params)
            }
            Some(Dialog::Catalog(op, params)) if previews(op) => catalog_key(op, params),
            _ => return,
        };
        let mix = self.panel.mix;
        let region = match &self.dialog {
            Some(Dialog::Catalog(op, _)) => self.preview_region_now(op),
            _ => None,
        };
        let key = format!("{key} | {mix:?} | {region:?}");
        if !self.show_preview {
            return;
        }
        if self.docs.get(self.active).is_none() {
            return;
        }
        // UX-195: no preview (and no "could not be made") until the other
        // picture it needs is chosen; the panel shows the picture as it is.
        if let Some(Dialog::Catalog(op, p)) = &self.dialog
            && catalog_ui::missing_image(op, p)
        {
            return;
        }
        // UX-334: the preview of a model effect whose model is not here
        // offers the download (as Apply does) and waits for it, instead of
        // trying, failing and leaving only a message that names no way to
        // get it.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(Dialog::Catalog(op, p)) = &self.dialog
            && !fills_corners(op, p)
            && let Some(spec) = ai_ui::model_for(op.name, p)
            && !self.model_ready(spec)
        {
            if self.model_download.is_none() && self.preview.failed != key {
                self.preview.failed = key.clone();
                let again = ai_ui::AfterDownload::Run(Box::new(|app: &mut App| {
                    app.preview.failed.clear();
                    app.preview.key.clear();
                }));
                self.have_model(spec, Some(again));
            }
            return;
        }
        // UX-319: on the graphics card, where it can be.
        if self.gpu_preview_step(&key) {
            return;
        }
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        // A picture seen smaller than it is previews first on a copy the
        // size it is seen at, for operations that look the same at any
        // size (UX-56, UX-428); the full-size preview follows.
        let seen = d.img.w.max(d.img.h) as f32 * d.zoom * ctx.pixels_per_point();
        let slow =
            matches!(&self.dialog, Some(Dialog::Catalog(op, _)) if catalog::slow_to_preview(op));
        let quick_to = quick_side(d.img.w, d.img.h, seen, slow).filter(|_| {
            matches!(&self.dialog, Some(Dialog::Catalog(op, _)) if catalog::scale_free(op) || catalog::pixel_sized(op))
                && d.stack.layers.len() == 1
                && !selected
        });
        let quick = quick_to.is_some();
        // Zoomed out the document is smoothed; the preview is too.
        let linear = d.zoom < 1.0;
        let opts = if linear {
            TextureOptions::LINEAR
        } else {
            TextureOptions::NEAREST
        };
        if self.preview.linear != linear && self.preview.computing.is_none() {
            self.preview.linear = linear;
            self.preview.key.clear();
        }
        // W-24: zoomed to another reduction, the preview is made
        // again for it (its texture is reduced as the picture's is).
        let mip_for = |w: usize| doc::mip_factor(d.zoom * d.img.w as f32 / w.max(1) as f32);
        if let Some(img) = &self.preview.img
            && self.preview.computing.is_none()
            && mip_for(img.w) != self.preview.mip
        {
            self.preview.key.clear();
        }
        if let Some((k, rx)) = &self.preview.computing {
            match rx.try_recv() {
                Ok(Ok(img)) => {
                    // a reason a failed preview gave no longer holds.
                    if let Some(said) = self.preview_said.take()
                        && self.message.as_deref() == Some(said.as_str())
                    {
                        self.message = None;
                    }
                    let k = k.clone();
                    // On a layered image the preview shows the whole result
                    // (a geometry preview already is the whole picture).
                    let geometry = match &self.dialog {
                        Some(Dialog::Catalog(op, _)) => op.reach == Reach::Geometry,
                        Some(Dialog::Op(cmd, _)) => apply::geometry_preview(*cmd, selected),
                        _ => false,
                    };
                    let layered = self
                        .docs
                        .get(self.active)
                        .filter(|_| !geometry)
                        .and_then(|d| preview_composite(&d.stack, &img));
                    let shown = layered.as_ref().unwrap_or(&img);
                    // W-24: reduced as the picture's texture is at
                    // this zoom (UX-161), not uploaded at full size.
                    let mip = doc::mip_factor(d.zoom * d.img.w as f32 / shown.w.max(1) as f32);
                    self.preview.mip = mip;
                    let reduced;
                    let shown = if mip > 1 {
                        reduced = doc::reduce_by(shown, mip);
                        &reduced
                    } else {
                        shown
                    };
                    // F-4: shown in sRGB.
                    let shown = &*d.image_for_screen(shown);
                    match &mut self.preview.tex {
                        Some(t) => {
                            // W-21: no bigger than the GPU takes, like
                            // the first upload; drawn at the picture's size.
                            let shown = doc::for_texture(shown, ctx.input(|i| i.max_texture_side));
                            let raw: Vec<u8> = shown.px.iter().flatten().copied().collect();
                            t.set(ColorImage::from_rgb([shown.w, shown.h], &raw), opts);
                        }
                        None => {
                            self.preview.tex = Some(image_texture_with(ctx, "preview", shown, opts))
                        }
                    }
                    self.preview.proxy_of =
                        self.preview.computing_proxy.then_some((d.img.w, d.img.h));
                    self.preview.quick_shown += self.preview.computing_proxy as usize;
                    self.preview.took[!self.preview.computing_proxy as usize] =
                        ctx.input(|i| i.time) - self.preview.started;
                    self.preview.img = Some(img);
                    self.preview.key = k;
                    self.preview.computing = None;
                }
                // A full-size preview of parameters that changed since
                // gives way to a quick one of the new (UX-56).
                Err(mpsc::TryRecvError::Empty)
                    if *k != key && !self.preview.computing_proxy && quick =>
                {
                    self.preview.computing = None
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                    return;
                }
                Ok(Err(e)) => {
                    // The operation failed: say why once, and stop
                    // trying; the reason goes when the panel closes.
                    self.preview.failed = k.clone();
                    self.preview.computing = None;
                    let name = match &self.dialog {
                        Some(Dialog::Catalog(op, _)) => op.name,
                        _ => "",
                    };
                    let said = first_do(name, &e)
                        .map(|s| tr(s).to_string())
                        .unwrap_or_else(|| preview_problem(&e));
                    self.preview_said = Some(said.clone());
                    self.message = Some(said);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.preview.failed = k.clone();
                    self.preview.computing = None;
                    self.message = Some(preview_problem(""));
                }
            }
        }
        if self.preview.failed == key {
            return;
        }
        let now = ctx.input(|i| i.time);
        if self.preview.changed.0 != key {
            self.preview.changed = (key.clone(), now);
        }
        let stale = self.preview.doc != d.id || self.preview.version != d.version;
        let exact = self.preview.key != key || stale || self.preview.img.is_none();
        // A quick preview is refined to full size once the parameters rest.
        let refine = !exact && self.preview.proxy_of.is_some();
        if refine && self.preview.computing.is_none() && now - self.preview.changed.1 < 0.25 {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        }
        // A slow preview is not made for settings on their way past: it
        // waits until the slider or handle is let go (UX-56).
        let proxy = exact && quick;
        self.preview.held = exact
            && self.preview.computing.is_none()
            && waits_for_release(
                ctx.input(|i| i.pointer.any_down()),
                self.preview.took[!proxy as usize],
            );
        if self.preview.held {
            return;
        }
        if (exact || refine) && self.preview.computing.is_none() {
            let src = d.img.clone();
            self.preview.computing_proxy = proxy;
            // W-24: a catalog operation is a task, run away from the
            // page; the others still run here.
            let mut away: Option<crate::engine::work::Input> = None;
            let task: Box<dyn FnOnce() -> Result<Image, String> + Send> = match &self.dialog {
                Some(Dialog::Op(cmd, params)) if apply::geometry_preview(*cmd, selected) => {
                    let (cmd, params) = (*cmd, params.clone());
                    let src = if d.stack.layers.len() > 1 {
                        d.stack.flattened()
                    } else {
                        src
                    };
                    // W-24: run away from the page, as the change
                    // itself is; a size out of range previews the picture
                    // as it is.
                    use crate::engine::work::Shape;
                    let shape = if cmd == Cmd::Size {
                        let (w, h) = params.new_size;
                        (w > 0 && h > 0 && w.saturating_mul(h) <= MAX_PIXELS)
                            .then_some(Shape::Resize { w, h })
                    } else {
                        Some(Shape::Rotate {
                            angle: params.angle,
                            background: params.color,
                        })
                    };
                    match shape {
                        Some(shape) => {
                            away = Some(crate::engine::work::Input {
                                task: crate::engine::work::Task::Geometry(shape),
                                img: Image::new(1, 1, [0; 3]),
                                alpha: None,
                                sel: None,
                                images: catalog::Images::new(),
                                stack: Some(crate::engine::layers::Stack::new(src)),
                            });
                            Box::new(|| Err(String::new()))
                        }
                        None => Box::new(move || Ok(src)),
                    }
                }
                Some(Dialog::Op(cmd, params))
                    if apply::worker_cmd(&format!("{cmd:?}")).is_some() =>
                {
                    // W-24: run away from the page.
                    let Some(chosen) = self.chosen() else { return };
                    let backup = d.last_backup().cloned();
                    away = Some(self.classic_input(*cmd, params, &chosen, backup, mix, src, None));
                    Box::new(|| Err(String::new()))
                }
                Some(Dialog::Op(cmd, params)) => {
                    let Some(chosen) = self.chosen() else { return };
                    let (cmd, params) = (*cmd, params.clone());
                    let backup = d.last_backup().cloned();
                    let mut rng = self.rng.clone();
                    Box::new(move || {
                        Ok(compute(
                            cmd,
                            &params,
                            &src,
                            &chosen,
                            backup.as_ref(),
                            &mut rng,
                            mix,
                        ))
                    })
                }
                Some(Dialog::Catalog(op, params)) if op.reach == Reach::Geometry => {
                    // The whole picture changes shape: shown as all its
                    // layers would look (UX-54).
                    let (op, mut params) = (*op, params.clone());
                    // G-7: corners filled in on Apply (by the picture model
                    // or on this computer) are shown empty here: either is
                    // too slow, and the model may cost, to run on every change.
                    if fills_corners(op, &params) {
                        params.insert("corners".into(), serde_json::json!("color"));
                    }
                    let src = if d.stack.layers.len() > 1 {
                        d.stack.flattened()
                    } else {
                        src
                    };
                    // UX-175: a failure is no preview, not the picture
                    // unchanged. W-24: run away from the page.
                    away = Some(crate::engine::work::Input {
                        task: crate::engine::work::Task::Op {
                            op: op.name.to_string(),
                            params: params.clone(),
                            mix: Mix::default(),
                            proxy: None,
                        },
                        img: src,
                        alpha: None,
                        sel: None,
                        images: self.referenced_images(op, &params),
                        stack: None,
                    });
                    Box::new(|| Err(String::new()))
                }
                Some(Dialog::Catalog(op, params)) => {
                    // Quick: a copy about the size it is seen at (UX-56).
                    away = Some(crate::engine::work::Input {
                        task: crate::engine::work::Task::Op {
                            op: op.name.to_string(),
                            params: params.clone(),
                            mix,
                            proxy: quick_to.filter(|_| proxy),
                        },
                        sel: {
                            let chosen =
                                self.selection().map(|s| s.coverage(edge(self.tools.edge)));
                            match region {
                                // OM-15: only the square is made; what the
                                // selection leaves out stays out of it.
                                Some(r) => {
                                    let mut m = Mask::empty(src.w, src.h);
                                    for y in r.y..r.y + r.h {
                                        for x in r.x..r.x + r.w {
                                            let keep = chosen
                                                .as_ref()
                                                .map_or(255, |c| c.data[y * src.w + x]);
                                            m.data[y * src.w + x] = keep;
                                        }
                                    }
                                    Some(m)
                                }
                                None => chosen,
                            }
                        },
                        img: src,
                        alpha: None,
                        images: self.referenced_images(op, params),
                        stack: None,
                    });
                    Box::new(|| Err(String::new()))
                }
                _ => return,
            };
            self.preview.doc = d.id;
            self.preview.version = d.version;
            if stale {
                self.preview.img = None;
            }
            self.preview.started = ctx.input(|i| i.time);
            let rx = match away {
                Some(input) => platform::run_task(input, platform::Lane::Preview, ctx, |r| {
                    r.and_then(|o| match o {
                        // A geometry preview: the one layer's pixels.
                        crate::engine::work::Output::Stack(mut st) => {
                            match st.layers.pop().map(crate::engine::layers::Layer::into_data) {
                                Some(crate::engine::layers::LayerData {
                                    content: crate::engine::layers::Content::Pixels { img, .. },
                                    ..
                                }) => Ok(img),
                                _ => Err("not a picture".into()),
                            }
                        }
                        o => o.image(),
                    })
                }),
                None => platform::spawn(task),
            };
            self.preview.computing = Some((key, rx));
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
    }

    /// Other open images a catalog operation's parameters name.
    fn referenced_images(
        &self,
        op: &Operation,
        params: &serde_json::Map<String, serde_json::Value>,
    ) -> catalog::Images {
        catalog::image_refs(op, params)
            .into_iter()
            .filter_map(|id| {
                let d = self.docs.iter().find(|d| agent::is_doc(d, &id))?;
                Some((id, d.img.clone()))
            })
            .collect()
    }

    /// Other open images, for a dialog's image parameters.
    fn image_choices(&self) -> catalog_ui::ImageChoices {
        self.docs
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != self.active)
            .map(|(_, d)| (agent::doc_id(d), d.name.clone()))
            .collect()
    }

    /// C-6: can `op` be the brush's effect now (Brush tool, a pixel
    /// operation needing no other image or model)?
    pub(super) fn brushable(
        &self,
        op: &Operation,
        params: &serde_json::Map<String, serde_json::Value>,
    ) -> bool {
        self.for_brush() && self.can_paint(op, params)
    }

    /// The operation can be the brush's effect, and a painting tool is
    /// chosen.
    pub(super) fn can_paint(
        &self,
        op: &Operation,
        params: &serde_json::Map<String, serde_json::Value>,
    ) -> bool {
        self.tools.tool.paints()
            && catalog_ui::paints(op)
            && catalog::image_refs(op, params).is_empty()
    }

    /// UX-422: what is opening or open is for the brush: a painting tool
    /// is chosen and the operation came from its own selector.
    pub(super) fn for_brush(&self) -> bool {
        self.brush_asked && self.tools.tool.paints()
    }

    /// UX-422: "Use for brush" was pressed in a panel opened for the
    /// picture: from here it is the brush's.
    pub(super) fn take_brush_pressed(&mut self) -> bool {
        let hit = std::mem::take(&mut self.brush_pressed);
        self.brush_asked |= hit;
        hit
    }

    /// A catalog operation becomes the brush's effect; it is remembered
    /// among the recent ones (B-1).
    pub(super) fn set_brush_op(
        &mut self,
        op: &'static Operation,
        params: serde_json::Map<String, serde_json::Value>,
    ) {
        if !BRUSH_PRESETS
            .iter()
            .any(|p| p.1 == op.name && preset_params(p) == params)
        {
            self.brush_recent.retain(|(o, _)| o.name != op.name);
            self.brush_recent.insert(0, (op, params.clone()));
            self.brush_recent.truncate(5);
        }
        // OM-14: a model effect asks for its model first (UX-259).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(spec) = ai_ui::model_for(op.name, &params) {
            let again = params.clone();
            let then = ai_ui::AfterDownload::Run(Box::new(move |app: &mut App| {
                app.set_brush_op(op, again)
            }));
            if !self.have_model(spec, Some(then)) {
                return;
            }
        }
        self.brush_op = Some((op, params));
        self.effect_gen += 1;
        self.brush = None;
    }

    fn pick_brush(&mut self, pick: BrushPick) {
        // Another effect chosen with the Clone stamp: that is the Brush.
        if self.tools.tool == Tool::Clone
            && !matches!(pick, BrushPick::Preset(1) | BrushPick::Settings)
        {
            self.tools.tool = Tool::Brush;
            self.brush_before_clone = None;
        }
        let open_panel = |app: &mut App| {
            app.panel.visible = true;
            app.panel.tab = shell::DockTab::Operation;
        };
        match pick {
            BrushPick::Preset(0) => {
                self.brush_op = None;
                self.brush_effect = Pending {
                    cmd: Cmd::FillPlain,
                    params: OpParams {
                        color: self.tools.color,
                        ..self.params.clone()
                    },
                };
                self.effect_gen += 1;
            }
            BrushPick::Preset(2) => {
                self.brush_op = None;
                self.brush_effect = Pending {
                    cmd: Cmd::Move,
                    params: OpParams {
                        push: true,
                        ..self.params.clone()
                    },
                };
                self.effect_gen += 1;
            }
            BrushPick::Preset(1) => {
                self.brush_op = None;
                self.brush_effect = Pending {
                    cmd: Cmd::Move,
                    params: OpParams {
                        push: false,
                        ..self.params.clone()
                    },
                };
                self.effect_gen += 1;
                self.message = Some(tr("Shift-click the spot to clone from, then paint").into());
            }
            BrushPick::Preset(k) => {
                let p = &BRUSH_PRESETS[k];
                if let Some(op) = catalog::find(p.1) {
                    self.set_brush_op(op, preset_params(p));
                }
            }
            BrushPick::Recent(k) => {
                if let Some((op, params)) = self.brush_recent.get(k).cloned() {
                    self.set_brush_op(op, params);
                }
            }
            BrushPick::Any => {
                self.palette = Some(shell::Palette::for_brush());
            }
            BrushPick::Settings => {
                self.brush_asked = true;
                match self.brush_op.clone() {
                    Some((op, params)) => {
                        let mut full = catalog_ui::defaults(op);
                        full.extend(params);
                        self.preview = Preview::default();
                        self.dialog = Some(Dialog::Catalog(op, full));
                    }
                    None => {
                        self.dialog = Some(Dialog::Op(
                            self.brush_effect.cmd,
                            self.brush_effect.params.clone(),
                        ));
                    }
                }
                open_panel(self);
            }
        }
    }

    /// UX-179: keeps the brush as it is under `name` (replacing one of
    /// that name).
    fn save_brush_preset(&mut self, name: &str) {
        let effect = match &self.brush_op {
            Some((op, p)) => serde_json::json!({"op": op.name, "params": p}),
            None => serde_json::json!(match self.brush_effect_name().as_str() {
                n @ ("Clone" | "Push") => n,
                _ => "Color",
            }),
        };
        let t = &mut self.tools;
        let p = tools::BrushPreset {
            name: name.to_string(),
            size: t.pen_size,
            square: t.brush == tools::Brush::Square,
            edge: t.brush_edge,
            mode: t.brush_mode,
            color: t.color,
            effect,
        };
        match t.brush_presets.iter_mut().find(|q| q.name == name) {
            Some(q) => *q = p,
            None => t.brush_presets.push(p),
        }
        self.message = Some(tr_args("Saved the brush as \"{name}\"", &[("name", &name)]));
    }

    /// UX-179: brings saved brush `i` back.
    fn apply_brush_preset(&mut self, i: usize) {
        let Some(p) = self.tools.brush_presets.get(i).cloned() else {
            return;
        };
        let t = &mut self.tools;
        t.pen_size = p.size;
        t.pen_user = true;
        t.brush = if p.square {
            tools::Brush::Square
        } else {
            tools::Brush::Circle
        };
        t.brush_edge = p.edge;
        t.brush_mode = p.mode;
        t.color = p.color;
        match p.effect.as_str() {
            Some("Clone") => self.pick_brush(BrushPick::Preset(1)),
            Some("Push") => self.pick_brush(BrushPick::Preset(2)),
            Some(_) => self.pick_brush(BrushPick::Preset(0)),
            None => {
                let op = p.effect["op"].as_str().and_then(catalog::find);
                let params = p.effect["params"].as_object().cloned().unwrap_or_default();
                match op {
                    Some(op) => self.set_brush_op(op, params),
                    None => self.pick_brush(BrushPick::Preset(0)),
                }
            }
        }
        self.effect_gen += 1;
        self.brush = None;
    }

    /// What the brush paints with, as the selector names it.
    fn brush_effect_name(&self) -> String {
        match &self.brush_op {
            Some((op, p)) => BRUSH_PRESETS
                .iter()
                .find(|b| b.1 == op.name && preset_params(b) == *p)
                .map_or(catalog_ui::ui_title(op), |b| b.0.to_string()),
            None if self.brush_effect.cmd == Cmd::Move && self.brush_effect.params.push => {
                "Push".into()
            }
            None if self.brush_effect.cmd == Cmd::Move => "Clone".into(),
            None if self.brush_effect.cmd == Cmd::FillPlain => "Color".into(),
            None => self.brush_effect.cmd.title().into(),
        }
    }

    fn open_catalog(&mut self, op: &'static Operation) {
        self.brush_asked = std::mem::take(&mut self.brush_next);
        // UX-327: the browser says what the desktop app does with it.
        if catalog::teaser(op) {
            self.show_desktop_teaser(Some(op.name));
            return;
        }
        // UX-211: the effect chosen in a menu or the search.
        if let Some(v) = catalog_ui::take_variant(&self.egui, op)
            && let Some((name, _)) = catalog::variants(op)
        {
            let mut params = self.opening_params(op);
            params.insert(name.into(), serde_json::json!(v));
            self.preview = Preview::default();
            self.dialog = Some(Dialog::Catalog(op, params));
            return;
        }
        if op.params.is_empty() && self.brushable(op, &serde_json::Map::new()) {
            self.set_brush_op(op, serde_json::Map::new());
            return;
        }
        if op.params.is_empty() {
            self.run_catalog(op, serde_json::Map::new());
        } else {
            self.preview = Preview::default();
            self.dialog = Some(Dialog::Catalog(op, self.opening_params(op)));
        }
    }

    /// UX-424: what an operation's panel opens with: the settings it was
    /// last applied with from its panel in this session, else its
    /// defaults. What belongs to one picture is not kept: marks and other
    /// pictures, and the settings of `FOR_ONE_PICTURE`.
    fn opening_params(&self, op: &Operation) -> serde_json::Map<String, serde_json::Value> {
        let mut params = catalog_ui::defaults(op);
        if FOR_ONE_PICTURE.contains(&op.name) {
            return params;
        }
        if let Some(last) = self.applied.get(op.name) {
            for par in op.params {
                if matches!(
                    par.kind,
                    catalog::Kind::Image | catalog::Kind::Points { .. }
                ) {
                    continue;
                }
                if let Some(v) = last.get(par.name) {
                    params.insert(par.name.into(), v.clone());
                }
            }
        }
        params
    }

    /// A text-shaped selection with its bottom-left corner at `at` (the
    /// classic text areas).
    fn text_selection(&mut self, at: egui::Pos2, op: Combine, spec: &crate::text::TextSpec) {
        let font = crate::text::font_for(&spec.font);
        let mask = crate::text::render_text_mask(&spec.text, &font, spec.size);
        match (mask, self.docs.get(self.active)) {
            (Some(m), Some(d)) => {
                let (ox, oy) = (at.x.round() as i64, at.y.round() as i64 - m.h as i64);
                let mut full = Mask::empty(d.img.w, d.img.h);
                for y in 0..m.h {
                    for x in 0..m.w {
                        let (ix, iy) = (ox + x as i64, oy + y as i64);
                        if m.get(x, y) != 0
                            && ix >= 0
                            && iy >= 0
                            && (ix as usize) < full.w
                            && (iy as usize) < full.h
                        {
                            full.set(ix as usize, iy as usize, 255);
                        }
                    }
                }
                let s = Selection::combine(d.selection.as_ref(), full, AreaKind::Text, false, op);
                self.set_selection(n_("Text selection"), s);
            }
            _ => self.message = Some(tr("Can't render this text.").into()),
        }
    }

    /// The active layer's content bounds, for the Move tool's outline
    /// (computed once per change).
    fn move_bounds(&mut self) -> Option<crate::core::Rect> {
        if self.tools.tool != Tool::Move {
            return None;
        }
        let d = self.docs.get(self.active)?;
        let key = (d.id, d.version, d.stack.active);
        if let Some((k, b)) = self.move_bounds_cache
            && k == key
        {
            return b;
        }
        // L-100: a group moves with its contents: their bounds together.
        let b = d.stack.unit_bounds(d.stack.active);
        self.move_bounds_cache = Some((key, b));
        b
    }

    /// M-7: the Move tool's frame: the open transform's, or the content's
    /// box (the selection's on a plain pixel layer, M-11) at rest; none
    /// for a group, or when there is nothing in the layer.
    fn frame_view(&mut self) -> Option<canvas::Frame> {
        if self.tools.tool != Tool::Move {
            return None;
        }
        let d = self.docs.get(self.active)?;
        if let Some(s) = &self.transform
            && s.doc == d.id
        {
            return Some(canvas::Frame {
                bounds: s.bounds,
                affine: s.affine,
                open: true,
                lifts: s.cover.is_some(),
            });
        }
        if d.stack.active_layer().is_group() {
            return None;
        }
        let lifts = d
            .stack
            .transform_lifts(d.selection.as_ref().map(|s| &s.mask));
        let bounds = if lifts {
            d.selection.as_ref().map(|s| s.bounds)
        } else {
            self.move_bounds()
        }?;
        Some(canvas::Frame {
            bounds,
            affine: crate::ops::transform::Affine::IDENTITY,
            open: false,
            lifts,
        })
    }

    /// M-8, M-9: a drag on the frame took the transform to `a`: opened on
    /// the first one (unless it changes nothing), the result is shown from
    /// the original, resampled once.
    fn transform_live(&mut self, a: crate::ops::transform::Affine) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let (id, layer) = (d.id, d.stack.active_layer().id);
        if self.transform.as_ref().is_none_or(|s| s.doc != id) {
            if a.is_identity() {
                return;
            }
            // M-13: a lock says so and opens nothing.
            if let Some(why) = d.stack.refused(&LayerCmd::Transform(a)) {
                self.message = Some(shown(why));
                return;
            }
            let Some(bounds) = self.frame_view().map(|f| f.bounds) else {
                return;
            };
            let d = &self.docs[self.active];
            let cover = d
                .selection
                .as_ref()
                .filter(|s| d.stack.transform_lifts(Some(&s.mask)))
                .map(|s| s.coverage(edge(self.tools.edge)));
            self.transform = Some(TransformSession {
                doc: id,
                layer,
                steps: d.undo_steps(),
                original: d.unit_layers(),
                selection: d.selection.clone(),
                cover,
                bounds,
                affine: a,
                modified: d.modified,
                panel: dialog_key(&self.dialog),
                quick: None,
                behind: false,
            });
            // A refusal said before (a lock, M-13) is no longer the news.
            self.message = None;
        }
        let Some(s) = self.transform.as_mut() else {
            return;
        };
        s.affine = a;
        let d = &mut self.docs[self.active];
        // A big picture seen reduced: while the drag goes on, only a copy
        // at about the size it is seen is transformed.
        let f = ((1.0 / d.zoom).floor() as usize).clamp(1, 16);
        if self.interaction.framing()
            && f >= 2
            && d.img.w * d.img.h >= QUICK_TRANSFORM_PIXELS
            && s.original.iter().all(|(_, l)| l.text.is_none())
        {
            if s.quick.as_ref().is_none_or(|q| q.f != f) {
                let cover = s.cover.as_ref().map(|m| {
                    let (w, h) = (m.w.div_ceil(f), m.h.div_ceil(f));
                    crate::engine::layers::shrink_mask(m, f, w, h)
                });
                s.quick = Some(QuickTransform {
                    f,
                    base: d.transform_base(&s.original, f),
                    cover,
                    tex: None,
                });
            }
            let q = s.quick.as_mut().expect("the quick copy");
            let mut st = q.base.clone();
            let t = crate::ops::transform::Affine {
                dx: a.dx / f as f64,
                dy: a.dy / f as f64,
                ..a
            };
            if st.transform_active(&t, q.cover.as_ref()).is_ok() {
                let img = st.display(None);
                let mut raw: Vec<u8> = img.px.iter().flatten().copied().collect();
                d.for_screen(&mut raw);
                let ci = egui::ColorImage::from_rgb([img.w, img.h], &raw);
                match &mut q.tex {
                    Some(t) => t.set(ci, egui::TextureOptions::LINEAR),
                    None => {
                        q.tex = Some(self.egui.load_texture(
                            "transform-quick",
                            ci,
                            egui::TextureOptions::LINEAR,
                        ))
                    }
                }
                s.behind = true;
                return;
            }
        }
        s.behind = false;
        if let Some(q) = &mut s.quick {
            q.tex = None;
        }
        if let Err(e) = d.transform_live(&s.original, &a, s.cover.as_ref(), s.selection.clone()) {
            self.message = Some(shown(&e));
            let s = self.transform.take().expect("the open transform");
            self.docs[self.active].transform_cancel(&s.original, s.selection, s.modified);
        }
        self.move_bounds_cache = None;
    }

    /// M-9: the open transform closed: as one History step ("Transform
    /// layer", or "Move layer" when it only moved) or cancelled (the
    /// content as it was, no step).
    fn transform_close(&mut self, commit: bool) {
        let Some(s) = self.transform.take() else {
            return;
        };
        self.move_bounds_cache = None;
        let Some(d) = self.docs.iter_mut().find(|d| d.id == s.doc) else {
            return;
        };
        if commit {
            if let Err(e) =
                d.transform_commit(&s.original, &s.affine, s.cover.as_ref(), s.selection)
            {
                self.message = Some(shown(&e));
            }
        } else {
            d.transform_cancel(&s.original, s.selection, s.modified);
        }
    }

    /// M-9, each frame: the transform closes when another tool is chosen,
    /// another layer is active, another image is shown or a panel or
    /// dialog opens (another operation is about to run); it ends as it is
    /// when something else recorded a step meanwhile.
    fn transform_guard(&mut self) {
        let Some(s) = &self.transform else {
            return;
        };
        let Some(d) = self.docs.iter().find(|d| d.id == s.doc) else {
            self.transform = None;
            return;
        };
        if d.undo_steps() != s.steps {
            self.transform = None;
        } else if s.behind && !self.interaction.framing() {
            // The drag ended: the picture is resampled once, at full size.
            let a = s.affine;
            self.transform_live(a);
        } else if self.tools.tool != Tool::Move
            || dialog_key(&self.dialog) != s.panel
            || self.docs.get(self.active).is_none_or(|a| a.id != s.doc)
            || d.stack.active_layer().id != s.layer
        {
            self.transform_close(true);
        }
    }

    /// M-13, M-10: what the status line says for the Move tool: a lock, a
    /// text layer under a drag that would rasterize it, or the handles.
    fn move_hint(&self) -> String {
        let Some(d) = self.docs.get(self.active) else {
            return String::new();
        };
        let locks = d.stack.active_locks();
        if locks.place() {
            return tr("The layer's position is locked: it cannot be moved or transformed (Lock position in Layers)").into();
        }
        let l = d.stack.active_layer();
        let zone = self.interaction.zone;
        let open = self.transform.as_ref().is_some_and(|s| s.doc == d.id);
        if locks.pixels() {
            return tr("The layer's pixels are locked: it can be moved but not scaled or turned (Lock image pixels in Layers)").into();
        }
        if l.is_group() {
            return tr("Drag to move the group with its contents · arrow keys nudge it (a group has no transform handles)").into();
        }
        if l.text.is_some()
            && zone.is_some_and(|z| {
                z.shape(self.egui.input(|i| i.modifiers.shift))
                    == crate::ops::transform::Shape::Turned
            })
        {
            return tr("Turning or scaling one way makes the text a pixel layer; moving and corner-dragging keep it editable").into();
        }
        if open {
            return tr("Transforming: drag the handles again to adjust, inside to move · Enter applies as one step, Esc cancels").into();
        }
        // M-7: no frame, and why.
        if l.is_adjustment() && l.mask.is_none() {
            return tr("An adjustment layer without a mask has nothing to move or transform (add one with Layer › Layer mask)").into();
        }
        if let Some((key, None)) = self.move_bounds_cache
            && key == (d.id, d.version, d.stack.active)
            && !d
                .stack
                .transform_lifts(d.selection.as_ref().map(|s| &s.mask))
        {
            return tr("The layer is empty: there is nothing to move or transform").into();
        }
        match zone {
            Some(canvas::Zone::Rotate) => tr("Drag to turn about the center · Shift turns in 15° steps").into(),
            Some(canvas::Zone::Scale(canvas::Handle::L | canvas::Handle::R | canvas::Handle::T | canvas::Handle::B)) => tr("Drag to scale this way only").into(),
            Some(canvas::Zone::Scale(_)) => tr("Drag to scale, keeping the proportions · Shift scales freely").into(),
            _ => tr("Drag to move the layer · corners scale, sides stretch, just outside a corner turns · arrow keys nudge, Shift by 10").into(),
        }
    }

    /// Run a catalog operation on a worker thread, through the selection.
    fn run_catalog(
        &mut self,
        op: &'static Operation,
        params: serde_json::Map<String, serde_json::Value>,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(spec) = ai_ui::model_for(op.name, &params)
            && !self.model_ready(spec)
        {
            // UX-259: it runs once the model is downloaded.
            let again = ai_ui::AfterDownload::Run(Box::new(move |app: &mut App| {
                app.run_catalog(op, params);
                app.notify_applied(op.title);
            }));
            self.have_model(spec, Some(again));
            return;
        }
        // W-23: room for the edit; a resize or new canvas, for the picture
        // at its new size.
        let target = |k: &str| params.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
        let need = match op.name {
            "resize" | "canvas_size" => {
                let layers = self
                    .docs
                    .get(self.active)
                    .map_or(1, |d| d.stack.layers.len().max(1)) as u64;
                target("width")
                    .saturating_mul(target("height"))
                    .saturating_mul(
                        crate::mem::EDIT_PER_PIXEL * layers + crate::mem::OPEN_PER_PIXEL,
                    )
            }
            _ => self.edit_need(),
        };
        if !self.room_for(need) {
            return;
        }
        // kept in a macro being recorded.
        self.record_catalog(op.name, &params, self.next_mix);
        let sel = self.selection().map(|s| s.coverage(edge(self.tools.edge)));
        let images = self.referenced_images(op, &params);
        let mix = std::mem::take(&mut self.next_mix);
        if op.reach == Reach::Geometry && catalog::image_refs(op, &params).is_empty() {
            let params = match self.docs.get(self.active).map(|d| d.composite()) {
                Some(flat) => match catalog::resolve_auto(op, &params, &flat) {
                    Ok(p) => p,
                    Err(e) => {
                        self.message = Some(said_for(op.name, &e));
                        return;
                    }
                },
                None => params,
            };
            return self.run_geometry_task(
                op.title,
                crate::engine::work::Shape::Op {
                    op: op.name.to_string(),
                    params,
                },
                sel,
                images,
            );
        }
        if op.reach == Reach::Geometry
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.stack.layers.len() > 1)
        {
            // Brings in another image: works on the visible result.
            let backup = self.tools.backup;
            let Some(d) = self.docs.get_mut(self.active) else {
                return;
            };
            let flat = d.composite();
            match catalog::run(op, &params, &flat, sel.as_ref(), &images) {
                Ok(img) => {
                    if backup {
                        d.push_stack_undo(op.title);
                    }
                    d.set_stack(Stack::new(img));
                }
                Err(e) => self.message = Some(said_for(op.name, &e)),
            }
            return;
        }
        let fill = crate::engine::is_fill(op)
            .then(|| self.fill_cover_for(op, &params))
            .flatten();
        let label = history_title(op, &params);
        // UX-205: Cutout's transparent interior.
        let clear = match self.clearing_for(op, &params) {
            Ok(c) => c,
            Err(e) => {
                self.message = Some(said_for(op.name, &e));
                return;
            }
        };
        // L-122: on a float layer, an operation that knows light runs here,
        // on the light (the worker has only the picture).
        if mix.is_plain()
            && fill.is_none()
            && crate::engine::on_light::ON_LIGHT.contains(&op.name)
            && let Some(d) = self.docs.get_mut(self.active)
            // (Merge to HDR makes the layer 32-bit itself, so it runs here too.)
            && (d.stack.active_layer().light().is_some()
                || (op.name == "merge_to_hdr" && d.stack.active_layer().is_pixels()))
        {
            let backup = self.tools.backup;
            match d.apply_catalog(op, &params, sel.as_ref(), &images, backup, mix) {
                Ok(_) => {
                    let until = self.egui.input(|i| i.time) + 4.0;
                    self.notice = Some((
                        tr_args("Applied {op}", &[("op", &catalog_ui::ui_title(op))]),
                        until,
                    ));
                }
                Err(e) => self.message = Some(said_for(op.name, &e)),
            }
            return;
        }
        // W-24: run away from the page.
        let task = crate::engine::work::Task::Op {
            op: op.name.to_string(),
            params,
            mix,
            proxy: None,
        };
        self.run_task_job(op.title, Some(label), fill, task, sel, images);
        if let Some(j) = self.job.as_mut() {
            j.clear = clear;
        }
    }

    /// UX-205: how much of the active layer `op` makes transparent, or
    /// why it cannot.
    fn clearing_for(
        &self,
        op: &catalog::Operation,
        params: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Option<Mask>, String> {
        let Some(d) = self.docs.get(self.active) else {
            return Ok(None);
        };
        let sel = self.selection().map(|s| s.coverage(edge(self.tools.edge)));
        let c = catalog::clearing(op, params, sel.as_ref(), d.img.w, d.img.h)?;
        if c.is_some() && !d.stack.can_clear() {
            return Err(catalog::NO_TRANSPARENT_INTERIOR.into());
        }
        Ok(c)
    }

    /// W-24: [`App::run_job_labeled`] for a task, which runs on a
    /// thread on the desktop and in a Web Worker in the browser.
    fn run_task_job(
        &mut self,
        title: &'static str,
        history: Option<String>,
        fill: Option<Mask>,
        task: crate::engine::work::Task,
        sel: Option<Mask>,
        images: catalog::Images,
    ) {
        let backup = self.tools.backup;
        let ctx = self.egui.clone();
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        if let Some(why) = d.pixel_refusal() {
            self.message = Some(shown(why));
            return;
        }
        if backup {
            d.push_undo(history.as_deref().unwrap_or(title));
        }
        // Filters must not mix in the color under transparent pixels (not
        // for fills, which put color there).
        let alpha = d.stack.active_alpha().filter(|_| fill.is_none()).cloned();
        let mut images = images;
        if fill.is_none() {
            // L-111.
            images.extend(
                d.deep_lo()
                    .map(|lo| (crate::engine::work::DEEP_LO.to_string(), lo)),
            );
        }
        let input = crate::engine::work::Input {
            task,
            img: d.img.clone(),
            alpha,
            sel,
            images,
            stack: None,
        };
        let rng = self.rng.clone();
        let rx = platform::run_task(input, platform::Lane::Job, &ctx, move |r| {
            let (out, state) = r.and_then(|o| pixels_output(o, None))?;
            Ok((out, state.map_or(rng.clone(), LcgRand::from_state)))
        });
        self.job = Some(Job {
            reopen: None,
            doc: d.id,
            title,
            recorded: backup,
            fill,
            clear: None,
            stack_undo: None,
            rx,
        });
    }

    /// G-6, W-24: whether taking the preview on Apply is quick enough to do
    /// on the page's own thread. A larger picture runs in the background
    /// as before, so the page keeps drawing (a 24-megapixel picture paused
    /// it for a third of a second).
    fn preview_commits_quickly(&self) -> bool {
        self.docs
            .get(self.active)
            .is_some_and(|d| d.img.w * d.img.h <= PREVIEW_COMMIT_MAX)
    }

    /// The part of the picture a model effect previews now (OM-15), or
    /// `None` for the whole picture.
    fn preview_region_now(&self, op: &Operation) -> Option<Rect> {
        let d = self.docs.get(self.active)?;
        let c = d
            .view_center
            .map_or((d.img.w as f32 / 2.0, d.img.h as f32 / 2.0), |p| (p.x, p.y));
        preview_region(op, c, d.img.w, d.img.h)
    }

    /// The key a catalog operation's preview is kept under: Apply takes the
    /// preview only when it is the same (G-6: it had lost the region part,
    /// so every Apply ran the effect again).
    fn catalog_preview_key(
        &self,
        op: &Operation,
        params: &serde_json::Map<String, serde_json::Value>,
        mix: Mix,
    ) -> String {
        format!(
            "{} | {:?} | {:?}",
            catalog_key(op, params),
            mix,
            self.preview_region_now(op)
        )
    }

    /// G-4: Straighten's corners are filled by the picture model (set up)
    /// rather than on this computer.
    fn corners_by_model(
        &self,
        op: &Operation,
        params: &serde_json::Map<String, serde_json::Value>,
    ) -> bool {
        fills_corners(op, params) && self.tools.model.can_generate()
    }

    /// G-4: Apply of Straighten with Fill corners and a picture model: the
    /// turn (the angle found now when it is Auto) with the canvas grown, and
    /// the corners filled by Generative fill when its step is done.
    fn straighten_for_model(
        &mut self,
        op: &'static Operation,
        mut params: serde_json::Map<String, serde_json::Value>,
    ) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let (doc, size, before) = (d.id, (d.img.w, d.img.h), d.undo_steps());
        let angle = if params.get("auto").and_then(|v| v.as_bool()) == Some(true) {
            match crate::ops::develop::geometry::detect_tilt(&d.stack.flattened()) {
                Some(a) => a,
                None => {
                    self.message = Some(shown(crate::i18n::n_(
                        "Straighten found no horizon or long straight edges to level by: turn off Auto and set the angle by hand.",
                    )));
                    return;
                }
            }
        } else {
            params.get("angle").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32
        };
        for (k, v) in [
            ("auto", serde_json::json!(false)),
            ("angle", serde_json::json!(angle)),
            ("corners", serde_json::json!("color")),
        ] {
            params.insert(k.into(), v);
        }
        self.accept_catalog(op, params);
        if self.message.is_none() && angle != 0.0 {
            self.corners_after = Some(generative_ui::CornersAfter {
                doc,
                before,
                size,
                angle,
            });
        }
    }

    fn accept_catalog(
        &mut self,
        op: &'static Operation,
        params: serde_json::Map<String, serde_json::Value>,
    ) {
        // M-9: an open transform closes as its own step first.
        self.transform_close(true);
        // UX-424: its panel opens with these next time.
        self.applied.insert(op.name, params.clone());
        // A geometry preview is the flattened look; Apply runs on the layers.
        let ready = op.reach == Reach::Pixels
            && self.preview.proxy_of.is_none()
            && self.preview.img.is_some()
            && self.preview.key == self.catalog_preview_key(op, &params, self.next_mix)
            && self
                .docs
                .get(self.active)
                // L-111: the preview is 8 bits; a 16-bit layer runs again,
                // and so does one holding light (L-122) or about to (Merge
                // to HDR makes the layer 32-bit).
                .is_some_and(|d| {
                    d.id == self.preview.doc
                        && d.version == self.preview.version
                        && d.stack.active_layer().deep.is_none()
                        && d.stack.active_layer().light().is_none()
                        && op.name != "merge_to_hdr"
                })
            // OM-15: a model effect that previews a square of a large
            // picture runs on all of it (G-6: taken as it was, only the
            // square was made).
            && self.preview_region_now(op).is_none()
            && self.preview_commits_quickly();
        // G-6: a picture of one plain layer looks as its preview:
        // Straighten is applied from it, not run again.
        // Only Straighten: the other shape changes add layers, masks or
        // transparent areas the flattened preview does not hold.
        let same_shape_preview = op.name == "straighten"
            && self.preview_commits_quickly()
            // G-7: corners filled in on Apply are empty in the preview.
            && !fills_corners(op, &params)
            && self.preview.proxy_of.is_none()
            && self.preview.img.is_some()
            && self.preview.key == self.catalog_preview_key(op, &params, self.next_mix)
            && self.docs.get(self.active).is_some_and(|d| {
                d.id == self.preview.doc
                    && d.version == self.preview.version
                    && d.stack.layers.len() == 1
                    && d.stack.is_simple()
                    && d.stack.active_layer().deep.is_none()
                    && d.stack.active_layer().light.is_none()
            });
        if same_shape_preview {
            self.record_catalog(op.name, &params, self.next_mix);
            self.next_mix = Mix::default();
            let img = self.preview.img.take().unwrap();
            let label = history_title(op, &params);
            if let Some(d) = self.doc() {
                let resized = (img.w, img.h) != (d.img.w, d.img.h);
                d.set_stack_recorded(&label, Stack::new(img));
                if resized {
                    d.selection = None;
                }
            }
            self.preview = Preview::default();
            return;
        }
        if ready {
            self.record_catalog(op.name, &params, self.next_mix);
            self.next_mix = Mix::default();
            let img = self.preview.img.take().unwrap();
            let backup = self.tools.backup;
            let fill = crate::engine::is_fill(op)
                .then(|| self.fill_cover_for(op, &params))
                .flatten();
            let clear = self.clearing_for(op, &params);
            if let Some(d) = self.doc() {
                if let Some(why) = d.pixel_refusal() {
                    self.message = Some(shown(why));
                } else if let Err(why) = &clear {
                    self.message = Some(shown(why));
                } else {
                    if backup {
                        d.push_undo(&history_title(op, &params));
                    }
                    commit_pixels(d, img, fill);
                    if let Ok(Some(c)) = &clear {
                        d.clear_alpha(c);
                    }
                }
            }
        } else {
            self.run_catalog(op, params);
        }
        self.preview = Preview::default();
    }

    /// OK in a dialog: use the finished preview if it matches, else run it.
    fn accept_dialog(&mut self, cmd: Cmd, params: OpParams) {
        // M-9: an open transform closes as its own step first.
        self.transform_close(true);
        let key = format!("{} | {:?}", apply::preview_key(cmd, &params), self.next_mix);
        let ready = self.preview.img.is_some()
            && self.preview.key == key
            && !self.for_brush()
            && self.docs.get(self.active).is_some_and(|d| {
                d.id == self.preview.doc
                    && d.version == self.preview.version
                    && d.stack.active_layer().deep.is_none()
            })
            && apply::has_preview(cmd)
            && !(apply::is_fragment_op(cmd) && self.selection().is_some());
        if ready {
            self.record_classic(cmd, &params, self.next_mix);
            self.next_mix = Mix::default();
            let img = self.preview.img.take().unwrap();
            self.params = params;
            let backup = self.tools.backup;
            let fill = apply::is_fill(cmd).then(|| self.fill_cover()).flatten();
            if let Some(d) = self.doc() {
                if let Some(why) = d.pixel_refusal() {
                    self.message = Some(shown(why));
                } else {
                    if backup {
                        d.push_undo(job_title(cmd));
                    }
                    commit_pixels(d, img, fill);
                }
            }
        } else {
            self.execute(cmd, params);
        }
        self.preview = Preview::default();
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        let mut chosen_op: Option<&'static Operation> = None;
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut select_subject = false;
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut, unused_variables))]
        let mut fine_edges = self.tools.fine_edges;
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut select_sky = false;
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut select_words = false;
        #[cfg(not(target_arch = "wasm32"))]
        let mut select_part: Option<crate::ai::parts::Part> = None;
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut select_text = false;
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut, unused_variables))]
        let mut select_faces = false;
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut refine_edge = false;
        let mut modify_sel: Option<crate::engine::Modify> = None;
        let mut save_selection = false;
        let mut load_selection: Option<String> = None;
        let mut color_range = false;
        let mut gradient = false;
        let mut open_export = false;
        let mut open_recent: Option<PathBuf> = None;
        let mut sample_pick: Option<usize> = None;
        let has_doc = !self.docs.is_empty();
        let d = self.docs.get(self.active);
        let (can_undo, can_redo) = (
            d.is_some_and(|d| d.can_undo()),
            d.is_some_and(|d| d.can_redo()),
        );
        let has_sel = d.is_some_and(|d| d.selection.is_some());
        egui::MenuBar::new().ui(ui, |ui| {
            // On a phone the menus fold into one, so none is cut off
            // (docs/requirements/usability.md, UX-21).
            // UX-265: and when the names, in a longer language, would no
            // longer fit in the bar.
            let bar_needs = {
                let pad = ui.spacing().button_padding.x * 2.0 + ui.spacing().item_spacing.x;
                [
                    "File", "Edit", "Select", "Image", "Adjust", "Filters", "Layer", "Effects",
                    "View", "Agents", "Help",
                ]
                .iter()
                .map(|n| widgets::text_width(ui, tr(n)) + pad)
                .sum::<f32>()
                    // The Agents menu's icon, and room before the window's edge.
                    + 30.0
                    + 24.0
            };
            let narrow = ui.available_width() < 700.0f32.max(bar_needs);
            let mut menus = |ui: &mut egui::Ui| {
                ui.menu_button(tr("File"), |ui| {
                    ui.menu_button(tr("New"), |ui| {
                    item(ui, tr("New…"), Some("Ctrl+N"), Cmd::New, true, &mut chosen);
                    item(
                        ui,
                        tr("New from clipboard"),
                        None,
                        Cmd::NewFromClipboard,
                        true,
                        &mut chosen,
                    );
                    // UX-250, AS-91.
                    item(
                        ui,
                        tr("New from a description…"),
                        None,
                        Cmd::NewFromDescription,
                        true,
                        &mut chosen,
                    );
                    // UX-299.
                    item(ui, tr("New collage…"), None, Cmd::NewCollage, has_doc, &mut chosen);
                    // UX-389: a starting layout in the person's brand.
                    if ui.button(tr("New from a layout…")).clicked() {
                        self.open_layout();
                        ui.close();
                    }
                    });
                    item(ui, tr("Open…"), Some("Ctrl+O"), Cmd::Open, true, &mut chosen);
                    // UX-229.
                    ui.menu_button(tr("Open a sample"), |ui| {
                        if let Some(i) = Self::sample_items(ui) {
                            sample_pick = Some(i);
                        }
                    });
                    ui.add_enabled_ui(!self.recent.is_empty(), |ui| {
                        ui.menu_button(tr("Open recent"), |ui| {
                            for p in &self.recent {
                                let name = p.file_name().map_or_else(
                                    || p.display().to_string(),
                                    |n| n.to_string_lossy().into_owned(),
                                );
                                if ui
                                    .button(name)
                                    .on_hover_text(p.display().to_string())
                                    .clicked()
                                {
                                    open_recent = Some(p.clone());
                                    ui.close();
                                }
                            }
                        });
                    });
                    item(
                        ui,
                        tr("Close"),
                        if cfg!(target_arch = "wasm32") {
                            None
                        } else {
                            Some("Ctrl+W")
                        },
                        Cmd::Close,
                        has_doc,
                        &mut chosen,
                    );
                    item(ui, tr("Reload"), None, Cmd::Reload, has_doc, &mut chosen);
                    if ui
                        .add_enabled(
                            has_doc,
                            egui::Button::new(tr("Export…")).shortcut_text("Ctrl+Shift+E"),
                        )
                        .clicked()
                    {
                        open_export = true;
                        ui.close();
                    }
                    // UX-178: a folder of pictures, converted (desktop).
                    #[cfg(not(target_arch = "wasm32"))]
                    if ui.button(tr("Batch convert…")).clicked() {
                        self.batch = Some(batch::Dialog::default());
                        ui.close();
                    }
                    // What a picture is made ready for: a platform, a store, a
                    // page, an ID, the web.
                    ui.menu_button(tr("Prepare for"), |ui| {
                    // #618: one picture, a copy for every platform.
                    #[cfg(not(target_arch = "wasm32"))]
                    if ui
                        .add_enabled(has_doc, egui::Button::new(tr("Export for platforms…")))
                        .clicked()
                    {
                        self.platforms = Some(platforms::Dialog::default());
                        ui.close();
                    }
                    // #644: every open picture, a page each.
                    #[cfg(not(target_arch = "wasm32"))]
                    if ui
                        .add_enabled(has_doc, egui::Button::new(tr("Save all as PDF…")))
                        .clicked()
                    {
                        self.save_all_as_pdf();
                        ui.close();
                    }
                    // #640: a description for the web, from the picture reader.
                    #[cfg(not(target_arch = "wasm32"))]
                    if ui
                        .add_enabled(has_doc, egui::Button::new(tr("Suggest alt text…")))
                        .clicked()
                    {
                        self.open_alt_text();
                        ui.close();
                    }
                    // #631: the picture against a store's main-image rules.
                    if ui
                        .add_enabled(has_doc, egui::Button::new(tr("Check for a store…")))
                        .clicked()
                    {
                        self.marketplace = Some(marketplace_ui::Dialog::default());
                        ui.close();
                    }
                    // UX-392: a passport photo in one step (desktop).
                    #[cfg(not(target_arch = "wasm32"))]
                    if ui
                        .add_enabled(has_doc, egui::Button::new(tr("Passport photo…")))
                        .clicked()
                    {
                        self.open_passport();
                        ui.close();
                    }
                    // UX-391: the open design on another target's canvas.
                    if ui
                        .add_enabled(has_doc, egui::Button::new(tr("Resize design for…")))
                        .clicked()
                    {
                        self.open_reflow();
                        ui.close();
                    }
                    });
                    ui.separator();
                    item(ui, tr("Save"), Some("Ctrl+S"), Cmd::Save, has_doc, &mut chosen);
                    item(
                        ui,
                        tr("Save As…"),
                        Some("Ctrl+Shift+S"),
                        Cmd::SaveAs,
                        has_doc,
                        &mut chosen,
                    );
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        ui.separator();
                        item(ui, tr("Exit"), None, Cmd::Exit, true, &mut chosen);
                    }
                });
                // L-114: Image › Mode.
                let mut depth_cmd: Option<LayerCmd> = None;
                let mut to_srgb = false;
                for (title, items) in commands::image_menus() {
                    ui.menu_button(tr(title), |ui| {
                        ui.add_enabled_ui(has_doc && self.job.is_none(), |ui| {
                            let extra: &[&str] = match title {
                                "Adjust" => &["adjust"],
                                _ => &[],
                            };
                            // The best starting points first, then the classic
                            // commands, then the rest (UX-10).
                            let (first, then) =
                                catalog_ui::split_for_menu(title, catalog_ui::menu_ops_in(extra));
                            // UX-198: Adjust is grouped, as Photoshop's
                            // Image › Adjustments: the starting points and
                            // the three most used at the top, the rest in
                            // Tone, Color and Creative (in one list it ran
                            // past the bottom of the screen).
                            if title == "Adjust" {
                                let pick = |names: &[&str]| -> Vec<&'static Operation> {
                                    names
                                        .iter()
                                        .filter_map(|n| then.iter().find(|o| o.name == *n).copied())
                                        .collect()
                                };
                                let enabled = |_: Cmd| true;
                                chosen_op = chosen_op.or(catalog_ui::menu_items(ui, &first));
                                ui.separator();
                                chosen_op = chosen_op.or(catalog_ui::menu_items(
                                    ui,
                                    &pick(ADJUST_TOP),
                                ));
                                ui.separator();
                                ui.menu_button(tr("Tone"), |ui| {
                                    menu_list(ui, &items, &enabled, &mut chosen, &mut chosen_op);
                                    ui.separator();
                                    chosen_op = chosen_op
                                        .or(catalog_ui::menu_items(ui, &pick(ADJUST_TONE)));
                                });
                                ui.menu_button(tr("Color"), |ui| {
                                    chosen_op = chosen_op
                                        .or(catalog_ui::menu_items(ui, &pick(ADJUST_COLOR)));
                                });
                                ui.menu_button(tr("Creative"), |ui| {
                                    chosen_op = chosen_op
                                        .or(catalog_ui::menu_items(ui, &pick(ADJUST_CREATIVE)));
                                });
                                // Anything not grouped yet stays in sight.
                                let rest: Vec<&'static Operation> = then
                                    .iter()
                                    .filter(|o| {
                                        ![ADJUST_TOP, ADJUST_TONE, ADJUST_COLOR, ADJUST_CREATIVE]
                                            .iter()
                                            .any(|g| g.contains(&o.name))
                                    })
                                    .copied()
                                    .collect();
                                if !rest.is_empty() {
                                    // The graduated filter, local control
                                    // points and frequency separation: the
                                    // ones that work on a part of the picture.
                                    ui.separator();
                                    ui.menu_button(tr("Local"), |ui| {
                                        chosen_op = chosen_op.or(catalog_ui::menu_items(ui, &rest));
                                    });
                                }
                                return;
                            }
                            // UX-297: the one-tap styles, which people call
                            // filters, are in this menu: it opens the Gallery's
                            // Looks.
                            if title == "Filters" {
                                if ui
                                    .button(tr("Looks…"))
                                    .on_hover_text(tr("One-tap styles for the whole picture: color, warm & cool, film, mood, mono"))
                                    .clicked()
                                {
                                    self.panel.tab = shell::DockTab::Gallery;
                                    self.panel.visible = true;
                                    ui.close();
                                }
                                ui.separator();
                            }
                            if !first.is_empty() {
                                chosen_op = chosen_op.or(catalog_ui::menu_items(ui, &first));
                                ui.separator();
                            }
                            let enabled = |c: Cmd| match c {
                                Cmd::Undo => can_undo,
                                Cmd::Redo => can_redo,
                                Cmd::SelectNone | Cmd::InvertSelection | Cmd::Clip | Cmd::Move => has_sel,
                                _ => true,
                            };
                            menu_list(ui, &items, &enabled, &mut chosen, &mut chosen_op);
                            if !then.is_empty() {
                                ui.separator();
                                chosen_op = chosen_op.or(catalog_ui::menu_items(ui, &then));
                            }
                            // UX-202.
                            if title == "Edit" {
                                ui.separator();
                                ui.menu_button(tr("Snapshots"), |ui| self.snapshots_menu(ui));
                                self.macros_menu(ui);
                            }
                            if title == "Image" {
                                ui.separator();
                                let depth = self.docs.get(self.active).and_then(|d| d.stack.bits_mode());
                                ui.menu_button(tr("Mode"), |ui| {
                                    use crate::depth::Bits;
                                    for (bits, label, tip) in [
                                        (Bits::B8, tr("8 Bits/Channel"), None),
                                        (Bits::B16, tr("16 Bits/Channel"), None),
                                        // L-121.
                                        (
                                            Bits::B32,
                                            tr("32 Bits/Channel"),
                                            Some(tr("Floating-point light (half floats): brighter than white where the picture is, for HDR")),
                                        ),
                                    ] {
                                        let r = ui.add(egui::Button::new(label).selected(depth == Some(bits)));
                                        let r = match tip {
                                            Some(t) => r.on_hover_text(t),
                                            None => r,
                                        };
                                        if r.clicked() {
                                            depth_cmd = Some(LayerCmd::SetBits(bits));
                                            ui.close();
                                        }
                                    }
                                });
                                // F-4: the picture's color space.
                                let profile = self.docs.get(self.active).and_then(|d| d.stack.profile_name());
                                ui.menu_button(tr("Color profile"), |ui| {
                                    let shown = profile.clone().unwrap_or_else(|| "sRGB".into());
                                    ui.label(
                                        RichText::new(tr_args("This picture: {profile}", &[("profile", &shown)]))
                                            .weak(),
                                    );
                                    if ui
                                        .add_enabled(profile.is_some(), egui::Button::new(tr("Convert to sRGB")))
                                        .on_hover_text(tr(
                                            "Converts every layer's colors to sRGB, the space most screens and the web assume, and drops the profile",
                                        ))
                                        .clicked()
                                    {
                                        to_srgb = true;
                                        ui.close();
                                    }
                                });
                                ui.menu_button(tr("Combine with another image"), |ui| {
                                    chosen_op = chosen_op.or(catalog_ui::menu_items(
                                        ui,
                                        &catalog_ui::menu_ops_in(&["combine"]),
                                    ));
                                });
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            if title == "Select" {
                                ui.separator();
                                if ui
                                    .button(tr("Select subject"))
                                    .on_hover_text(
                                        tr("Selects the main subject of the photo (on-device model)"),
                                    )
                                    .clicked()
                                {
                                    select_subject = true;
                                    ui.close();
                                }
                                // #530: soft edges around hair, from a larger model.
                                ui.checkbox(&mut fine_edges, tr("Fine edges (hair)"))
                                    .on_hover_text(tr(
                                        "Cuts out the subject, and removes backgrounds, with soft edges around hair and fur. Uses a larger model (about 1 GB) and is slower.",
                                    ));
                                if ui
                                    .button(tr("Select sky"))
                                    .on_hover_text(
                                        tr("Selects the open sky: the smooth blue or bright area that reaches the top of the picture. Branches and skylines are left out."),
                                    )
                                    .clicked()
                                {
                                    select_sky = true;
                                    ui.close();
                                }
                                // Finding things by what they are (on-device models).
                                ui.menu_button(tr("Find"), |ui| {
                                ui.menu_button(tr("Person"), |ui| {
                                    for part in crate::ai::parts::Part::ALL {
                                        if ui.button(tr(part.title())).clicked() {
                                            select_part = Some(part);
                                            ui.close();
                                        }
                                    }
                                })
                                .response
                                .on_hover_text(tr(
                                    "Selects a part of every person in the picture: hair, skin, clothes, accessories (on-device model)",
                                ));
                                if ui
                                    .button(tr("All faces"))
                                    .on_hover_text(tr(
                                        "Selects the face of every person in the picture, to cover or retouch them (on-device model)",
                                    ))
                                    .clicked()
                                {
                                    select_faces = true;
                                    ui.close();
                                }
                                if ui
                                    .button(tr("All text"))
                                    .on_hover_text(tr(
                                        "Selects every line of text in the picture (on-device model)",
                                    ))
                                    .clicked()
                                {
                                    select_text = true;
                                    ui.close();
                                }
                                if ui
                                    .button(tr("By words…"))
                                    .on_hover_text(tr(
                                        "Selects what you name: “the sky”, “the person on the left”, “all the windows” (on-device models)",
                                    ))
                                    .clicked()
                                {
                                    select_words = true;
                                    ui.close();
                                }
                                });
                            }
                            if title == "Select" {
                                ui.separator();
                            }
                            if title == "Select"
                                && ui
                                    .button(tr("Color Range…"))
                                    .on_hover_text(
                                        tr("Selects every pixel close to a color, all over the picture, softly by how close it is (the eyedropper's color to start)"),
                                    )
                                    .clicked()
                            {
                                // UX-150.
                                color_range = true;
                                ui.close();
                            }
                            if title == "Select"
                                && ui
                                    .button(tr("Gradient…"))
                                    .on_hover_text(
                                        tr("Selects the area of a graduated or radial filter, softly: darken a sky, or lift a face, with the adjustment that follows"),
                                    )
                                    .clicked()
                            {
                                // UX-306.
                                gradient = true;
                                ui.close();
                            }
                            if title == "Select" {
                                ui.separator();
                            }
                            if title == "Select" {
                                // UX-148: Select › Modify.
                                ui.separator();
                                ui.add_enabled_ui(has_sel, |ui| {
                                    ui.menu_button(tr("Modify"), |ui| {
                                        for how in crate::engine::Modify::ALL {
                                            if ui
                                                .button(format!("{}…", tr(how.name())))
                                                .on_hover_text(tr(how.help()))
                                                .clicked()
                                            {
                                                modify_sel = Some(how);
                                                ui.close();
                                            }
                                        }
                                    });
                                });
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            if title == "Select"
                                && ui
                                    .add_enabled(has_sel, egui::Button::new(tr("Refine edge")))
                                    .on_hover_text(
                                        tr("The selection's edges follow the picture: hair, fur, leaves"),
                                    )
                                    .clicked()
                            {
                                refine_edge = true;
                                ui.close();
                            }
                            if title == "Select" {
                                ui.separator();
                                // UX-151: saved selections, kept under a name.
                                ui.menu_button(tr("Saved selections"), |ui| {
                                if ui
                                    .add_enabled(has_sel, egui::Button::new(tr("Save selection…")))
                                    .on_hover_text(tr("Keeps the selection under a name, to load again later"))
                                    .clicked()
                                {
                                    save_selection = true;
                                    ui.close();
                                }
                                let kept: Vec<String> = self
                                    .docs
                                    .get(self.active)
                                    .map(|d| d.saved_selections.iter().map(|(n, _)| n.clone()).collect())
                                    .unwrap_or_default();
                                ui.add_enabled_ui(!kept.is_empty(), |ui| {
                                    ui.menu_button(tr("Load selection"), |ui| {
                                        for n in &kept {
                                            if ui.button(n).clicked() {
                                                load_selection = Some(n.clone());
                                                ui.close();
                                            }
                                        }
                                    });
                                });
                                });
                            }
                        });
                    });
                }
                if to_srgb {
                    self.convert_to_srgb();
                }
                if let Some(c) = depth_cmd {
                    self.layer_cmd(c);
                }
                let mut layer_cmd: Option<LayerCmd> = None;
                #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
                let mut remove_bg = false;
                let mut adjust_op: Option<&'static Operation> = None;
                ui.menu_button(tr("Layer"), |ui| {
                    ui.add_enabled_ui(has_doc && self.job.is_none(), |ui| {
                        let d = self.docs.get(self.active);
                        let n = d.map_or(1, |d| d.stack.layers.len());
                        let a = d.map_or(0, |d| d.stack.active);
                        let has_mask = d.is_some_and(|d| d.stack.active_layer().mask.is_some());
                        let clipped = d.is_some_and(|d| d.stack.active_layer().clipped);
                        let group = d.is_some_and(|d| d.stack.active_layer().is_group());
                        let mut item =
                            |ui: &mut egui::Ui, label: &str, key: &str, on: bool, c: LayerCmd| {
                                if ui
                                    .add_enabled(
                                        on,
                                        egui::Button::new(label)
                                            .shortcut_text(shell::key_hint(key).unwrap_or("")),
                                    )
                                    .clicked()
                                {
                                    layer_cmd = Some(c);
                                    ui.close();
                                }
                            };
                        item(ui, tr("New layer"), "Ctrl+Shift+N", true, LayerCmd::New);
                        item(ui, tr("Duplicate layer"), "Ctrl+J", true, LayerCmd::Duplicate);
                        item(ui, tr("Delete layer"), "", n > 1, LayerCmd::Delete);
                        ui.separator();
                        ui.menu_button(tr("New adjustment layer"), |ui| {
                            if let Some(op) = layers_ui::adjustment_menu(ui) {
                                adjust_op = Some(op);
                                ui.close();
                            }
                        });
                        ui.menu_button(tr("New filter layer"), |ui| {
                            if let Some(op) = layers_ui::filter_menu(ui) {
                                adjust_op = Some(op);
                            }
                        });
                        ui.menu_button(tr("Layer mask"), |ui| {
                            item(
                                ui,
                                tr("Add from selection"),
                                "",
                                true,
                                LayerCmd::MaskFromSelection,
                            );
                            item(ui, tr("Invert"), "", has_mask, LayerCmd::InvertMask);
                            item(ui, tr("Delete"), "", has_mask, LayerCmd::DeleteMask);
                            item(ui, tr("Refine edge"), "", has_mask, LayerCmd::RefineMask(8));
                            item(ui, tr("Harden edge"), "", has_mask, LayerCmd::HardenMask);
                        });
                        ui.separator();
                        ui.menu_button(tr("Arrange"), |ui| {
                            item(ui, tr("Bring forward"), "Ctrl+]", a + 1 < n, LayerCmd::MoveUp);
                            item(ui, tr("Send backward"), "Ctrl+[", a > 0, LayerCmd::MoveDown);
                        });
                        ui.separator();
                        // L-100, L-101.
                        item(ui, tr("Group layer"), "Ctrl+G", true, LayerCmd::Group);
                        item(ui, tr("Ungroup"), "Ctrl+Shift+G", group, LayerCmd::Ungroup);
                        ui.separator();
                        item(
                            ui,
                            if group { tr("Merge group") } else { tr("Merge down") },
                            "Ctrl+E",
                            a > 0 || group,
                            LayerCmd::MergeDown,
                        );
                        item(ui, tr("Flatten image"), "", n > 1, LayerCmd::Flatten);
                        // L-19 (Photoshop's Alt+Ctrl+G).
                        item(
                            ui,
                            if clipped {
                                tr("Release clipping mask")
                            } else {
                                tr("Create clipping mask")
                            },
                            "Ctrl+Alt+G",
                            a > 0,
                            LayerCmd::Clip,
                        );
                        ui.separator();
                        item(
                            ui,
                            tr("Match colors to layers below"),
                            "",
                            a > 0,
                            LayerCmd::MatchBelow(80),
                        );
                        #[cfg(not(target_arch = "wasm32"))]
                    if ui
                        .button(tr("Remove background"))
                        .on_hover_text(
                            tr("Hides everything but the subject with a layer mask (on-device model)"),
                        )
                        .clicked()
                    {
                        remove_bg = true;
                        ui.close();
                    }
                    });
                });
                if let Some(c) = layer_cmd {
                    self.layer_cmd(c);
                    self.panel.tab = shell::DockTab::Layers;
                    self.panel.visible = true;
                }
                if let Some(op) = adjust_op {
                    self.add_adjustment(op);
                }
                #[cfg(not(target_arch = "wasm32"))]
                if remove_bg {
                    self.remove_background();
                }
                #[cfg(target_arch = "wasm32")]
                let _ = remove_bg;
                // UX-315: by what the effect looks like.
                ui.menu_button(tr("Effects"), |ui| {
                    ui.add_enabled_ui(has_doc && self.job.is_none(), |ui| {
                        for (name, items) in commands::effects_menus() {
                            ui.menu_button(tr(name), |ui| {
                                menu_list(ui, &items, &|_| true, &mut chosen, &mut chosen_op);
                            });
                        }
                    });
                });
                ui.menu_button(tr("View"), |ui| {
                    ui.add_enabled_ui(has_doc, |ui| {
                        item(
                            ui,
                            tr("Zoom in"),
                            Some("Ctrl++"),
                            Cmd::ZoomIn,
                            true,
                            &mut chosen,
                        );
                        item(
                            ui,
                            tr("Zoom out"),
                            Some("Ctrl+-"),
                            Cmd::ZoomOut,
                            true,
                            &mut chosen,
                        );
                        item(
                            ui,
                            tr("Fit in window"),
                            Some("Ctrl+0"),
                            Cmd::ZoomFit,
                            true,
                            &mut chosen,
                        );
                        item(
                            ui,
                            tr("Original size [1:1]"),
                            Some("Ctrl+1"),
                            Cmd::Zoom(4),
                            true,
                            &mut chosen,
                        );
                        ui.menu_button(tr("Zoom"), |ui| {
                            for (i, l) in [
                                (0, "1:8"),
                                (1, "1:6"),
                                (2, "1:4"),
                                (3, "1:2"),
                                (5, "2:1"),
                                (6, "4:1"),
                                (7, "6:1"),
                                (8, "8:1"),
                            ] {
                                item(ui, l, None, Cmd::Zoom(i), true, &mut chosen);
                            }
                        });
                    });
                    ui.separator();
                    // UX-323: what is above white, on an ordinary screen.
                    let light = self.docs.get(self.active).is_some_and(|d| d.stack.has_light());
                    ui.add_enabled_ui(light, |ui| {
                        ui.menu_button(tr("HDR view"), |ui| {
                            let now = self.docs.get(self.active).map_or(0, |d| d.view_ev);
                            for ev in [0i8, -1, -2, -3, -4] {
                                let label = if ev == 0 {
                                    tr("As it is (up to white)").to_string()
                                } else {
                                    tr_args("{n} stops darker", &[("n", &-ev)])
                                };
                                if ui.add(egui::Button::new(label).selected(now == ev)).clicked() {
                                    if let Some(d) = self.docs.get_mut(self.active) {
                                        d.view_ev = ev;
                                        d.mark_stale();
                                    }
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .on_hover_text(tr(
                            "Shows a picture with HDR light darker, so what is brighter than white can be seen on this screen; the picture is unchanged",
                        ));
                    });
                    // Preferences: how the program looks, not what it shows.
                    ui.menu_button(tr("Appearance"), |ui| {
                    ui.menu_button(tr("Theme"), |ui| {
                        use egui::ThemePreference as T;
                        for (t, l) in [
                            (T::Dark, tr("Dark")),
                            (T::Light, tr("Light")),
                            (T::System, tr("Follow system")),
                        ] {
                            if ui.radio_value(&mut self.tools.theme, t, l).clicked() {
                                ui.ctx().set_theme(t);
                            }
                        }
                    });
                    // F-35: the space the monitor shows, for a wide-gamut
                    // screen the system does not manage.
                    ui.menu_button(tr("Monitor profile"), |ui| {
                        use crate::formats::icc::Monitor;
                        let mut pick: Option<Monitor> = None;
                        for (m, l) in [
                            (Monitor::Srgb, tr("sRGB (no conversion)")),
                            (Monitor::DisplayP3, tr("Display P3")),
                            (Monitor::AdobeRgb, tr("Adobe RGB")),
                        ] {
                            if ui.radio(self.tools.monitor == m, l).clicked() {
                                pick = Some(m);
                            }
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        if ui.button(tr("Profile file…")).clicked()
                            && std::env::var_os("PIXTORIUM_NO_DIALOGS").is_none()
                            && let Some(p) = rfd::FileDialog::new()
                                .set_title(tr("Monitor profile"))
                                .add_filter("ICC profile", &["icc", "icm"])
                                .pick_file()
                        {
                            pick = Some(Monitor::File(p.display().to_string()));
                        }
                        if let Some(m) = pick {
                            match crate::formats::icc::set_monitor(&m) {
                                Ok(()) => {
                                    self.tools.monitor = m;
                                    // The pictures on screen are drawn again.
                                    for d in &mut self.docs {
                                        d.mark_stale();
                                    }
                                    ui.close();
                                }
                                Err(e) => {
                                    self.message = Some(tr_args(
                                        "The monitor profile was not used: {why}",
                                        &[("why", &e)],
                                    ));
                                }
                            }
                        }
                    });
                    // LC-5: the interface's language, each in its own name;
                    // the system's is marked, and a choice shows at once.
                    // A globe leads the entry: it is found in any language.
                    ui.menu_button(
                        format!("{} {}", egui_phosphor::regular::GLOBE, tr("Language")),
                        |ui| {
                        let system = crate::i18n::system();
                        let now = crate::i18n::current();
                        for l in crate::i18n::Lang::listed() {
                            if ui.radio(now == l, l.list_text(system)).clicked() {
                                crate::i18n::set(l);
                                crate::fonts::retry_failed();
                                self.tools.language = Some(l);
                                ui.ctx().request_repaint();
                                ui.close();
                            }
                        }
                        },
                    );
                    // UX-164: the whole interface's size (fonts and all), for
                    // this session; the keys Ctrl+plus, minus and 0 zoom the
                    // picture, not this.
                    ui.menu_button(tr("Interface size"), |ui| {
                        let z = ui.ctx().zoom_factor();
                        ui.label(tr_args("Now {n}%", &[("n", &format!("{:.0}", z * 100.0))]));
                        if ui.button(tr("Larger interface")).clicked() {
                            change_interface(ui.ctx(), 1);
                        }
                        if ui.button(tr("Smaller interface")).clicked() {
                            change_interface(ui.ctx(), -1);
                        }
                        if ui.button(tr("Normal interface size")).clicked() {
                            change_interface(ui.ctx(), 0);
                            ui.close();
                        }
                    });
                    });
                    ui.menu_button(tr("Show"), |ui| {
                    check(
                        ui,
                        tr("Animate selection"),
                        self.tools.animate,
                        Cmd::AnimateSelection,
                        &mut chosen,
                    );
                    // UX-155: a grid over the picture, and snapping to it.
                    ui.checkbox(&mut self.tools.rulers, tr("Show rulers"));
                    ui.checkbox(&mut self.tools.clipping, tr("Show clipping"))
                        .on_hover_text(tr(
                            "Paints the clipped highlights red and the clipped shadows blue over the picture",
                        ));
                    if ui.button(tr("Add guide…")).clicked() {
                        self.dialog = Some(Dialog::AddGuide(true, String::new()));
                        ui.close();
                    }
                    let any_guides = self.docs.get(self.active).is_some_and(|d| !d.guides.is_empty());
                    if ui
                        .add_enabled(any_guides, egui::Button::new(tr("Clear guides")))
                        .clicked()
                    {
                        if let Some(d) = self.docs.get_mut(self.active) {
                            d.guides.clear();
                        }
                        ui.close();
                    }
                    ui.checkbox(&mut self.tools.grid, tr("Show grid"));
                    ui.checkbox(&mut self.tools.snap, tr("Snap to grid and guides"));
                    ui.menu_button(tr("Grid spacing"), |ui| {
                        for n in [8u32, 16, 32, 64, 128, 256] {
                            if ui
                                .radio_value(&mut self.tools.grid_size, n, tr_args("{n} px", &[("n", &n)]))
                                .clicked()
                            {
                                ui.close();
                            }
                        }
                    });
                    });
                    ui.menu_button(tr("Panels"), |ui| {
                    check(ui, tr("Toolbox"), self.show_toolbox, Cmd::Toolbox, &mut chosen);
                    ui.checkbox(&mut self.panel.visible, tr("Operation panel"));
                    let mut second = self.split.is_some();
                    if ui.checkbox(&mut second, format!("{}\tCtrl+\\", tr("Second view"))).changed() {
                        self.split = second.then_some(0.5);
                        self.second_fresh = second;
                    }
                        if ui.button(tr("Layers panel")).clicked() {
                            self.panel.tab = shell::DockTab::Layers;
                            self.panel.visible = true;
                            ui.close();
                        }
                    });
                    ui.separator();
                    if ui.button(format!("{}\tCtrl+K", tr("Command palette…"))).clicked() {
                        self.palette = Some(shell::Palette::default());
                        ui.close();
                    }
                });
                #[cfg(not(target_arch = "wasm32"))]
                ui.menu_button(format!("{} {}", egui_phosphor::regular::ROBOT, tr("Agents")), |ui| {
                    ui.label(RichText::new(tr(AGENTS_BLURB)).weak().small());
                    ui.separator();
                    let mut on = self.agent.is_some();
                    if ui.checkbox(&mut on, tr("Let AI agents edit (MCP)")).changed() {
                        self.set_agents(on);
                    }
                    let url = self.agent_url();
                    ui.label(RichText::new(tr_args("Endpoint: {url}", &[("url", &url)])).weak());
                    ui.label(
                        RichText::new(tr("Local connections only; agents can open and save files."))
                            .weak()
                            .small(),
                    );
                    ui.separator();
                    self.connect_menu(ui, &url);
                });
                ui.menu_button(tr("Help"), |ui| {
                    item(
                        ui,
                        tr("Welcome and setup…"),
                        None,
                        Cmd::Welcome,
                        true,
                        &mut chosen,
                    );
                    item(ui, tr("Send feedback…"), None, Cmd::Feedback, true, &mut chosen);
                    item(
                        ui,
                        tr("Keyboard shortcuts…"),
                        None,
                        Cmd::Shortcuts,
                        true,
                        &mut chosen,
                    );
                    item(ui, tr("Release notes…"), None, Cmd::ReleaseNotes, true, &mut chosen);
                    // UX-327: the browser says what the desktop app adds.
                    if catalog::web_view() {
                        item(ui, tr("What the desktop app adds…"), None, Cmd::DesktopApp, true, &mut chosen);
                    }
                    ui.separator();
                    item(ui, tr("About Pixtorium…"), None, Cmd::About, true, &mut chosen);
                });
            };
            if narrow {
                ui.menu_button(format!("{} {}", egui_phosphor::regular::LIST, tr("Menu")), |ui| {
                    menus(ui)
                });
                if ui
                    .selectable_label(
                        self.panel.visible,
                        format!("{} {}", egui_phosphor::regular::SIDEBAR_SIMPLE, tr("Panel")),
                    )
                    .clicked()
                {
                    self.panel.visible = !self.panel.visible;
                }
            } else {
                menus(ui);
            }
        });
        #[cfg(not(target_arch = "wasm32"))]
        if select_sky {
            self.select_sky(crate::engine::Combine::Replace);
        }
        if select_words {
            self.dialog = Some(Dialog::SelectWords(String::new()));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if select_faces {
            self.select_faces(crate::engine::Combine::Replace);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if select_text {
            self.select_text(crate::engine::Combine::Replace);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(part) = select_part {
            self.select_part(part, crate::engine::Combine::Replace);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tools.fine_edges = fine_edges;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if select_subject {
            self.select_subject(crate::engine::Combine::Replace);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if refine_edge {
            self.refine_selection();
        }
        if let Some(how) = modify_sel {
            self.dialog = Some(Dialog::ModifySelection(how, self.modify_amount));
        }
        if save_selection {
            let n = self
                .docs
                .get(self.active)
                .map_or(0, |d| d.saved_selections.len())
                + 1;
            self.dialog = Some(Dialog::SaveSelection(format!("Selection {n}")));
        }
        if let Some(name) = load_selection {
            self.load_saved_selection(&name);
        }
        if color_range {
            self.dialog = Some(Dialog::ColorRange(self.tools.color, self.color_range_fuzz));
        }
        if gradient {
            self.dialog = Some(Dialog::Gradient(self.gradient));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = refine_edge;
        #[cfg(target_arch = "wasm32")]
        let _ = (select_subject, select_sky, select_words, select_text);
        if open_export {
            self.dialog = Some(Dialog::Export(formats::Export::PRESETS[0].1));
        }
        if let Some(c) = chosen {
            self.invoke(c, ui.ctx());
        }
        if let Some(op) = chosen_op {
            self.open_catalog(op);
        }
        if let Some(i) = sample_pick {
            self.open_sample_at(i);
        }
        if let Some(p) = open_recent {
            self.open_path(p);
        }
    }

    /// The tool options bar under the menus.
    /// UX-257: on a touch screen, a finger swiping the options bar
    /// sideways scrolls it, wherever it lands (on a slider too: the
    /// slider gets back what it held). The scroll offset to show, while
    /// swiping.
    fn bar_swipe_frame(&mut self, ctx: &egui::Context) -> Option<f32> {
        let (rect, offset, overflows) = self.bar;
        let (touch, pressed, down, origin, at) = ctx.input(|i| {
            (
                i.has_touch_screen(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.press_origin(),
                i.pointer.latest_pos(),
            )
        });
        if !touch || !overflows {
            self.bar_swipe = None;
            return None;
        }
        if pressed && let Some(o) = origin.filter(|o| rect.contains(*o)) {
            self.bar_swipe = Some(BarSwipe {
                origin: o,
                offset,
                values: BarValues::of(&self.tools),
                swiping: false,
            });
        }
        let mut s = self.bar_swipe?;
        if !down && !pressed {
            self.bar_swipe = None;
            return None;
        }
        let x = bar_swipe_offset(s.origin, at.unwrap_or(s.origin), s.offset, s.swiping)?;
        if !s.swiping {
            // What a slider under the finger took is given back.
            s.values.put(&mut self.tools);
            s.swiping = true;
            self.bar_swipe = Some(s);
        }
        Some(x)
    }

    fn options_bar(&mut self, ui: &mut egui::Ui) {
        let mut cmd = None;
        let mut cmd_crop = false;
        // UX-179: saved brushes, acted on after the bar is drawn.
        let mut preset_pick: Option<usize> = None;
        let mut preset_delete: Option<usize> = None;
        let mut preset_save: Option<String> = None;
        let mut save_name = self.brush_save_name.take();
        // UX-177: the Ruler's buttons, acted on after the bar is drawn.
        let mut ruler_straighten = false;
        let mut ruler_clear = false;
        let ruler_now = self.ruler_line();
        let mut brush_pick: Option<BrushPick> = None;
        self.brush_name = self.brush_effect_name();
        // UX-276: a window narrower than the strip scrolls it sideways.
        egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
        ui.horizontal(|ui| {
            // The same height for every tool, so the picture stays put
            // when the tool changes (UX-32).
            ui.set_min_height(30.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            match &mut self.state {
                State::Place(_) => {
                    ui.label(RichText::new(tr("Place")).strong());
                    ui.label(tr("Drag to move, drag the corners to resize (Ctrl keeps proportions, Shift-click = original size)"));
                    if ui.button(tr("✔ Apply")).clicked() {
                        self.accept_place();
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        self.state = State::Idle;
                    }
                    return;
                }
                State::Rubber { from, .. } => {
                    let ready = from.is_some();
                    ui.label(RichText::new(tr("Rubber")).strong());
                    ui.label(tr("Drag a point to where it should go"));
                    if ui.add_enabled(ready, egui::Button::new(tr("✔ Apply"))).clicked() {
                        self.apply_rubber();
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        self.state = State::Idle;
                    }
                    return;
                }
                State::Idle => {}
            }
            let t = &mut self.tools;
            ui.label(RichText::new(tr(t.tool.name())).strong());
            ui.separator();
            match t.tool {
                // the crop frame waits while an operation previews.
                Tool::Crop if self.dialog.is_some() => {
                    ui.label(RichText::new(tr("Crop waits until the open panel is applied or cancelled")).weak());
                }
                Tool::Brush | Tool::Clone => {
                    // Painting a mask: black hides, white shows (UX-37).
                    let mask_target = self.docs.get(self.active).is_some_and(|d| d.edit_mask);
                    if mask_target {
                        ui.label(tr("Painting the mask:"));
                        ui.selectable_value(&mut t.mask_reveal, false, tr("Hide"));
                        ui.selectable_value(&mut t.mask_reveal, true, tr("Reveal"));
                    } else {
                    let fx_cmd = self.brush_effect.cmd;
                    ui.label(tr("Paints with"));
                    // B-1: the effect selector.
                    egui::ComboBox::from_id_salt("brush-effect")
                        .width(120.0)
                        .height(480.0)
                        .selected_text(tr_str(&self.brush_name))
                        .show_ui(ui, |ui| {
                            for (k, p) in BRUSH_PRESETS.iter().enumerate() {
                                if ui.selectable_label(self.brush_name == p.0, tr(p.0)).clicked() {
                                    brush_pick = Some(BrushPick::Preset(k));
                                }
                            }
                            if !self.brush_recent.is_empty() {
                                ui.separator();
                                for (k, (op, _)) in self.brush_recent.iter().enumerate() {
                                    if ui.selectable_label(false, catalog_ui::ui_title(op)).clicked() {
                                        brush_pick = Some(BrushPick::Recent(k));
                                    }
                                }
                            }
                            ui.separator();
                            if ui.selectable_label(false, tr("Any operation…")).clicked() {
                                brush_pick = Some(BrushPick::Any);
                            }
                        });
                    if fx_cmd == Cmd::FillPlain
                        && self.brush_op.is_none()
                        && {
                            let r = widgets::swatch(ui, &mut t.color, 20.0, false).on_hover_text(tr("Brush color"));
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ColorButton, true, tr("Brush color")));
                            r.changed()
                        } {
                            self.brush_effect.params.color = t.color;
                            self.effect_gen += 1;
                        }
                    // B-5: the effect's settings.
                    let has_settings = match &self.brush_op {
                        Some((op, _)) => !op.params.is_empty(),
                        None => !matches!(fx_cmd, Cmd::FillPlain | Cmd::Move) && apply::needs_dialog(fx_cmd),
                    };
                    if has_settings
                        && ui.small_button(tr("Settings…")).on_hover_text(tr("Change the effect's settings")).clicked()
                    {
                        brush_pick = Some(BrushPick::Settings);
                    }
                    }
                    ui.separator();
                    // UX-132: named by its label.
                    let size_label = ui.label(tr("Size"));
                    let before = t.pen_size;
                    // UX-276: a short slider; the strip has to fit a laptop.
                    ui.spacing_mut().slider_width = 90.0;
                    ui.add(egui::Slider::new(&mut t.pen_size, tools::PEN_RANGE).logarithmic(true).suffix(tr(" px")))
                        .labelled_by(size_label.id)
                        .on_hover_text(tr("Brush size ([ and ] change it)"));
                    t.pen_user |= t.pen_size != before;
                    // UX-276: the shape and the softness are combos that carry
                    // their own names, not buttons and labels beside them.
                    let shape = egui::ComboBox::from_id_salt("brush-shape")
                        .width(70.0)
                        .selected_text(tr(match t.brush {
                            tools::Brush::Circle => "Round",
                            tools::Brush::Square => "Square",
                        }))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut t.brush, tools::Brush::Circle, tr("Round"));
                            ui.selectable_value(&mut t.brush, tools::Brush::Square, tr("Square"));
                        });
                    widgets::named_combo(shape.response, tr("Shape"));
                    edge_combo(ui, &mut t.brush_edge, n_("Softness"));
                    // UX-274: what decides how hard the brush presses.
                    let help = tr("What makes the brush thinner: nothing, a fast stroke, or a pen's or trackpad's light touch");
                    let r = egui::ComboBox::from_id_salt("brush-pressure")
                        .width(120.0)
                        .selected_text(format!("{}: {}", tr("Pressure"), tr(t.pressure.name())))
                        .show_ui(ui, |ui| {
                            for m in pressure::Pressure::ALL {
                                ui.selectable_value(&mut t.pressure, m, tr(m.name()));
                            }
                        })
                        .response
                        .on_hover_text(help);
                    widgets::named_combo(r, tr("Pressure"));
                    if t.pressure != pressure::Pressure::Off {
                        // UX-352: what the pressure drives.
                        let target = egui::ComboBox::from_id_salt("brush-pressure-target")
                            .width(130.0)
                            .selected_text(tr(t.pressure_target.name()))
                            .show_ui(ui, |ui| {
                                for m in pressure::Target::ALL {
                                    ui.selectable_value(&mut t.pressure_target, m, tr(m.name()));
                                }
                            })
                            .response
                            .on_hover_text(tr("What the pressure changes: the size of the brush, how strongly it paints, or both"));
                        widgets::named_combo(target, tr("Pressure controls"));
                        let least = ui.label(tr("Least"));
                        let mut v = t.pressure_least as u32;
                        ui.add(egui::Slider::new(&mut v, 0..=100).suffix("%"))
                            .labelled_by(least.id)
                            .on_hover_text(tr("How small or how light a dab gets with no pressure, as a share of the full brush or paint"));
                        t.pressure_least = v as u8;
                    }
                    // UX-176: the brush's blend mode; a change re-makes the
                    // effect it paints with.
                    let before = t.brush_mode;
                    let combo = egui::ComboBox::from_id_salt("brush-mode")
                        .selected_text(tr(t.brush_mode.name()))
                        .width(100.0)
                        .show_ui(ui, |ui| {
                            for m in crate::engine::blend::BlendMode::ALL {
                                ui.selectable_value(&mut t.brush_mode, m, tr(m.name()));
                            }
                        });
                    widgets::named_combo(combo.response, tr("Brush mode"));
                    if t.brush_mode != before {
                        self.effect_gen += 1;
                    }
                    // UX-181: color variation per dab (the Color brush).
                    // A popup that stays open while its sliders are dragged
                    // (a menu button here took the clicks of the bar after it).
                    let r = widgets::named(ui.button(tr("Variation")), tr("Variation"));
                    egui::Popup::from_toggle_button_response(&r)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.label(RichText::new(tr("How far each dab's color may vary")).weak());
                            for (i, (name, label)) in [(tr("Hue"), tr("Hue variation")), (tr("Saturation"), tr("Saturation variation")), (tr("Brightness"), tr("Brightness variation"))].into_iter().enumerate() {
                                let mut v = t.variation[i] as u32;
                                let r = ui.add(egui::Slider::new(&mut v, 0..=100).suffix(" %").text(name));
                                if widgets::named_slider(r, label, v as f64).changed() {
                                    t.variation[i] = v as u8;
                                }
                            }
                        });
                    // UX-203: the square brush's angle, as Photoshop's
                    // brush tip angle and Shape Dynamics (a round dab looks
                    // the same at any angle).
                    if t.brush == tools::Brush::Square {
                        let r = widgets::named(ui.button(tr("Angle")), tr("Brush angle"));
                        egui::Popup::from_toggle_button_response(&r)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| {
                                ui.add_enabled_ui(!t.angle_follow, |ui| {
                                    let r = ui.add(
                                        egui::Slider::new(&mut t.brush_angle, 0.0..=90.0)
                                            .suffix("°")
                                            .text(tr("Angle")),
                                    );
                                    widgets::named_slider(r, tr("Angle"), t.brush_angle as f64);
                                });
                                let mut j = t.angle_jitter as u32;
                                let r = ui.add(
                                    egui::Slider::new(&mut j, 0..=100)
                                        .suffix(" %")
                                        .text(tr("Jitter")),
                                );
                                if widgets::named_slider(r, tr("Angle jitter"), j as f64).changed() {
                                    t.angle_jitter = j as u8;
                                }
                                ui.checkbox(&mut t.angle_follow, tr("Along the stroke"))
                                    .on_hover_text(tr("Each dab turns to the stroke's direction"));
                            });
                    }
                    // UX-179: saved brushes.
                    ui.separator();
                    if !t.brush_presets.is_empty() {
                        let combo = egui::ComboBox::from_id_salt("brush-saved")
                            .selected_text(tr("Saved"))
                            .width(90.0)
                            .show_ui(ui, |ui| {
                                for (i, p) in t.brush_presets.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        if ui.selectable_label(false, &p.name).clicked() {
                                            preset_pick = Some(i);
                                        }
                                        let x = ui.small_button("×").on_hover_text(tr("Delete this brush"));
                                        if widgets::named(x, &tr_args("Delete {name}", &[("name", &p.name)])).clicked() {
                                            preset_delete = Some(i);
                                        }
                                    });
                                }
                            });
                        widgets::named_combo(combo.response, tr("Saved brushes"));
                    }
                    match &mut save_name {
                        Some(name) => {
                            // A fixed id: the field keeps the focus while the bar around it changes.
                            let r = ui.add(egui::TextEdit::singleline(name).id_salt("brush-save-name").desired_width(110.0).hint_text(tr("Name")));
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, tr("Brush name")));
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if (ui.button(tr("Save")).clicked() || enter) && !name.trim().is_empty() {
                                preset_save = Some(name.trim().to_string());
                            } else if ui.button(tr("Cancel")).clicked() {
                                preset_save = Some(String::new());
                            }
                        }
                        None => {
                            if ui.button(tr("Save brush…")).on_hover_text(tr("Keep this brush under a name")).clicked() {
                                save_name = Some(String::new());
                            }
                        }
                    }
                }
                Tool::Gradient => {
                    // UX-180: start and end colors, and the shape.
                    let r = widgets::swatch(ui, &mut t.color, 20.0, false).on_hover_text(tr("Start color"));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ColorButton, true, tr("Start color")));
                    if ui.small_button("⇄").on_hover_text(tr("Swap the colors")).clicked() {
                        std::mem::swap(&mut t.color, &mut t.color2);
                    }
                    let r = widgets::swatch(ui, &mut t.color2, 20.0, false).on_hover_text(tr("End color"));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ColorButton, true, tr("End color")));
                    use crate::ops::fill::Shape;
                    for (s, name) in [(Shape::Linear, tr("Linear")), (Shape::Radial, tr("Radial")), (Shape::Reflected, tr("Reflected"))] {
                        ui.selectable_value(&mut t.gradient, s, name);
                    }
                }
                Tool::Shape => {
                    // S-1: kind, stroke width and color, fill, corners;
                    // short sliders, so the selection buttons keep their
                    // room at the usual window width (UX-183).
                    use crate::ops::shapes::Kind;
                    ui.spacing_mut().slider_width = 80.0;
                    let combo = egui::ComboBox::from_id_salt("shape-kind")
                        .width(140.0)
                        .selected_text(tr(t.shape_kind.title()))
                        .show_ui(ui, |ui| {
                            for k in Kind::ALL {
                                ui.selectable_value(&mut t.shape_kind, k, tr(k.title()));
                            }
                        });
                    widgets::named_combo(combo.response, tr("Kind")).on_hover_text(tr("What to draw"));
                    let closed = t.shape_kind.closed();
                    let least = if closed { 0 } else { 1 };
                    t.shape_width = t.shape_width.max(least);
                    let r = strip_slider(ui, tr("Width"), egui::Slider::new(&mut t.shape_width, least..=100).suffix(tr(" px")));
                    widgets::named_slider(r, tr("Stroke width"), t.shape_width as f64)
                        .on_hover_text(if closed { tr("Stroke width; 0 draws no stroke") } else { tr("Line width") });
                    let r = widgets::swatch(ui, &mut t.color, 20.0, false).on_hover_text(tr("Stroke color"));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ColorButton, true, tr("Stroke color")));
                    if closed {
                        ui.checkbox(&mut t.shape_fill, tr("Fill")).on_hover_text(tr("Fill the inside"));
                        if t.shape_fill {
                            let r = widgets::swatch(ui, &mut t.shape_fill_color, 20.0, false).on_hover_text(tr("Fill color"));
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ColorButton, true, tr("Fill color")));
                        }
                    }
                    if t.shape_kind == Kind::Rounded {
                        let r = strip_slider(ui, tr("Corners"), egui::Slider::new(&mut t.shape_radius, 0..=200).suffix(tr(" px")));
                        widgets::named_slider(r, tr("Corner radius"), t.shape_radius as f64)
                            .on_hover_text(tr("Radius of the rounded corners"));
                    }
                    if t.shape_kind == Kind::Arrow {
                        ui.label(RichText::new(tr_args(
                            "Head {n} px",
                            &[("n", &crate::ops::shapes::head_length(t.shape_width as f64))]
                        )).weak())
                        .on_hover_text(tr("The head at the end of the drag follows the width"));
                    }
                }
                Tool::Ruler => {
                    if let Some((a, b)) = ruler_now {
                        ui.label(tools::ruler_text(a, b));
                        ruler_straighten = ui
                            .button(tr("Straighten"))
                            .on_hover_text(tr("Turn the picture so the line is level or upright"))
                            .clicked();
                        ruler_clear = ui.button(tr("Clear")).clicked();
                    } else {
                        ui.label(RichText::new(tr("Drag on the picture to measure")).weak());
                    }
                }
                Tool::Heal => {
                    let before = t.heal_size;
                    strip_slider(ui, tr("Size"), egui::Slider::new(&mut t.heal_size, 2..=400).logarithmic(true).suffix(tr(" px")));
                    t.heal_user |= t.heal_size != before;
                    ui.label(RichText::new(tr("[ and ] change the size")).weak());
                }
                Tool::Crop => {
                    let doc = self.docs.get(self.active).map(|d| vec2(d.img.w as f32, d.img.h as f32));
                    let mut aspect = self.crop_aspect;
                    egui::ComboBox::from_id_salt("crop-aspect")
                        .width(90.0)
                        .selected_text(tr_str(&aspect.name()))
                        .show_ui(ui, |ui| {
                            for (name, a) in crop::Aspect::CHOICES {
                                ui.selectable_value(&mut aspect, a, tr(name));
                            }
                        })
                        .response
                        .on_hover_text(tr("Proportions"));
                    if ui
                        .add_enabled(matches!(aspect, crop::Aspect::Ratio(..)), egui::Button::new(egui_phosphor::regular::ARROWS_CLOCKWISE))
                        .on_hover_text(tr("Portrait / landscape"))
                        .clicked()
                    {
                        aspect = aspect.swapped();
                    }
                    // UX-295: a target sets the proportions and the size at once.
                    let mut fit = self.crop_fit;
                    let fit_name = match crop::FITS.get(fit.wrapping_sub(1)) {
                        Some((n, ..)) => tr(n).to_string(),
                        None => tr("Fit for").to_string(),
                    };
                    let combo = egui::ComboBox::from_id_salt("crop-fit")
                        .width(110.0)
                        // All the targets show, without a scroll bar.
                        .height(320.0)
                        .selected_text(fit_name)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut fit, 0, tr("Any size"));
                            for (k, (name, _, _, why)) in crop::FITS.iter().enumerate() {
                                ui.selectable_value(&mut fit, k + 1, tr(name)).on_hover_text(tr(why));
                            }
                        })
                        .response
                        .on_hover_text(tr("Crop to the proportions and size a post, story or thumbnail needs"));
                    widgets::named_combo(combo, tr("Fit for"));
                    if fit != self.crop_fit {
                        self.crop_fit = fit;
                        if let Some((_, w, h, _)) = crop::FITS.get(fit.wrapping_sub(1)) {
                            aspect = crop::Aspect::of_size(*w, *h);
                        }
                    } else if aspect != self.crop_aspect && aspect != self.crop_aspect.swapped() {
                        // Other proportions by hand: no target any more
                        // (portrait / landscape keeps it).
                        self.crop_fit = 0;
                    }
                    let mut b = self.crop;
                    if aspect != self.crop_aspect {
                        self.crop_aspect = aspect;
                        if let (Some(b), Some(img)) = (&mut b, doc) {
                            b.aspect = aspect;
                            b.fit_aspect(img);
                        }
                    }
                    ui.separator();
                    if let (Some(bx), Some(img)) = (&mut b, doc) {
                        let mut angle = bx.angle;
                        if strip_slider(ui, tr("Straighten"), egui::Slider::new(&mut angle, -45.0..=45.0).step_by(0.1).suffix("°"))
                            .on_hover_text(tr("Or drag outside the frame"))
                            .changed()
                        {
                            bx.angle = angle;
                            bx.keep_inside(img);
                        }
                        ui.label(RichText::new(format!("{:.0} × {:.0}", bx.size.x, bx.size.y)).weak());
                        ui.separator();
                        let whole = bx.is_whole(img);
                        if ui.add_enabled(!whole, egui::Button::new(tr("✔ Crop"))).on_hover_text(tr("Enter or double-click")).clicked() {
                            cmd_crop = true;
                        }
                        if ui.add_enabled(!whole, egui::Button::new(tr("Reset"))).clicked() {
                            *bx = crop::CropBox::whole(bx.doc, bx.version, img, aspect);
                        }
                    }
                    self.crop = b;
                }
                Tool::Eyedropper => {
                    let [r, g, b] = t.color;
                    let (resp, p) = ui.allocate_painter(vec2(20.0, 20.0), egui::Sense::hover());
                    p.rect_filled(resp.rect, 5.0, Color32::from_rgb(r, g, b));
                    ui.label(tr_args("R {r}  G {g}  B {b}", &[("r", &r), ("g", &g), ("b", &b)]));
                    ui.separator();
                    ui.label(tr("Sample"));
                    for (n, name) in [(1u8, tr("1 pixel")), (3, "3 × 3"), (5, "5 × 5")] {
                        ui.selectable_value(&mut t.sample, n, name);
                    }
                }
                _ => {
                    edge_combo(ui, &mut t.edge, n_("Edge"));
                    if t.tool == Tool::Wand {
                        ui.separator();
                        // UX-83: each option says what it does.
                        let mut tol = t.wand_tolerance as i32;
                        strip_slider(ui, tr("Tolerance"), egui::Slider::new(&mut tol, 1..=100))
                            .on_hover_text(tr(WAND_TOLERANCE_HELP));
                        t.wand_tolerance = tol as u8;
                        ui.selectable_value(&mut t.wand_hsv, false, tr("RGB"))
                            .on_hover_text(tr(WAND_RGB_HELP));
                        ui.selectable_value(&mut t.wand_hsv, true, tr("HSV"))
                            .on_hover_text(tr(WAND_HSV_HELP));
                        ui.checkbox(&mut t.wand_unifold, tr("Contiguous"))
                            .on_hover_text(tr(WAND_CONTIGUOUS_HELP));
                    }
                }
            }
            let (has_sel, info) = match self.docs.get(self.active).and_then(|d| d.selection.as_ref()) {
                Some(s) => (true, tr_args("Selection {w} × {h}", &[("w", &s.bounds.w), ("h", &s.bounds.h)])),
                None => (false, tr("Whole image").to_string()),
            };
            // UX-183: the selection buttons only where there is room for
            // them; drawn into too little room they lay over the tool's own
            // controls and took their clicks (they are in Select as well).
            let room = ui.available_width();
            let wide = ui.ctx().content_rect().width() >= 600.0;
            // Short of room for the words, the buttons still show.
            let words = wide && room >= 280.0;
            if room >= 160.0 {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(has_sel, egui::Button::new(tr("Invert"))).clicked() {
                    cmd = Some(Cmd::InvertSelection);
                }
                if ui.add_enabled(has_sel, egui::Button::new(tr("None"))).clicked() {
                    cmd = Some(Cmd::SelectNone);
                }
                if ui.button(tr("All")).clicked() {
                    cmd = Some(Cmd::SelectAll);
                }
                // On a phone there is no room for the words.
                if words {
                    ui.label(RichText::new(info).weak());
                }
            });
            }
        });
        });
        match preset_save {
            Some(name) if !name.is_empty() => self.save_brush_preset(&name),
            Some(_) => {}
            None => self.brush_save_name = save_name,
        }
        if let Some(i) = preset_delete {
            if i < self.tools.brush_presets.len() {
                self.tools.brush_presets.remove(i);
            }
        } else if let Some(i) = preset_pick {
            self.apply_brush_preset(i);
        }
        if ruler_clear {
            self.ruler = None;
        }
        if ruler_straighten && let Some((a, b)) = ruler_now {
            let turn = tools::level_turn(tools::measure(a, b).1);
            if let Some(op) = catalog::find("straighten") {
                let mut p = serde_json::Map::new();
                p.insert("angle".into(), serde_json::json!(turn));
                p.insert("corners".into(), serde_json::json!("crop"));
                self.run_catalog(op, p);
            }
            self.ruler = None;
        }
        if cmd_crop {
            self.apply_crop();
        }
        if let Some(pick) = brush_pick {
            self.pick_brush(pick);
        }
        if let Some(c) = cmd {
            let ctx = ui.ctx().clone();
            if c == Cmd::FillPlain {
                let p = self.params.clone();
                self.brush_op = None;
                self.brush_effect = Pending {
                    cmd: c,
                    params: OpParams {
                        color: self.tools.color,
                        ..p
                    },
                };
                self.effect_gen += 1;
            } else {
                self.invoke(c, &ctx);
            }
        }
    }

    /// UX-128: a window of its own is over the picture (the welcome, the
    /// offer to restore, the shortcuts list, About, the command search): the
    /// keys it takes (Esc, Delete) are not also the picture's.
    fn window_open(&self) -> bool {
        self.onboarding.open
            || self.show_shortcuts
            || self.about
            || self.palette.is_some()
            || self.session.offer.is_some()
            || self.generative.is_some()
    }

    /// UX-122: Clear (or Cut): the selection's area of the active
    /// layer goes transparent (white on the bottom layer). With no
    /// selection nothing is cleared, and it says so.
    fn clear_area(&mut self, label: &str) {
        let Some(w) = self.selection().map(|s| s.coverage(edge(self.tools.edge))) else {
            self.message = Some(tr_args(
                "{label}: select an area first; it works inside the selection.",
                &[("label", &tr_str(label))],
            ));
            return;
        };
        if let Some(d) = self.docs.get_mut(self.active)
            && let Err(e) = d.clear_area(label, &w)
        {
            self.message = Some(shown(&e));
        }
        self.preview = Default::default();
    }

    /// UX-118: an arrow-key nudge of the active layer. Nudges of the same
    /// layer within [`NUDGE_RUN_SECS`] of each other are one History step;
    /// anything else in between (another step, another layer) starts a new
    /// one.
    fn nudge(&mut self, ctx: &egui::Context, dx: i64, dy: i64) {
        // M-8: while a transform is open the keys move it, in the same step.
        if let Some(s) = &self.transform {
            let a = crate::ops::transform::Affine {
                dx: s.affine.dx + dx as f64,
                dy: s.affine.dy + dy as f64,
                ..s.affine
            };
            self.transform_live(a);
            return;
        }
        let now = ctx.input(|i| i.time);
        let key = self
            .docs
            .get(self.active)
            .map(|d| (d.id, d.stack.active_layer().id, d.undo_steps()));
        self.layer_cmd(LayerCmd::Offset(dx, dy));
        let (Some((doc, layer, before)), Some(d)) = (key, self.docs.get_mut(self.active)) else {
            return;
        };
        let stepped = d.undo_steps() == before + 1;
        let continues = self.nudge_run.is_some_and(|(rd, rl, t, steps)| {
            rd == doc && rl == layer && now - t <= NUDGE_RUN_SECS && steps == before
        });
        if stepped && continues {
            d.merge_last_step_into_previous();
        }
        self.nudge_run = stepped.then(|| (doc, layer, now, d.undo_steps()));
    }

    /// UX-318: a problem as a toast over the corner of the work area, not
    /// a line in the status bar: it stays for a few seconds (longer while
    /// the pointer is on it) or until it is dismissed.
    fn show_toast(&mut self, ctx: &egui::Context, free: egui::Rect) {
        const SECS: f64 = 10.0;
        let now = ctx.input(|i| i.time);
        let Some(text) = self.message.clone() else {
            self.toast = None;
            return;
        };
        if self.toast.as_ref().is_none_or(|t| t.text != text) {
            self.toast = Some(Toast {
                text: text.clone(),
                since: now,
                closed: false,
            });
        }
        let Some(t) = self.toast.as_mut() else {
            return;
        };
        if t.closed || now - t.since > SECS {
            return;
        }
        let red = Color32::from_rgb(220, 90, 60);
        let width = (free.width() - 24.0).clamp(160.0, 460.0);
        let (mut close, mut hovered) = (false, false);
        egui::Area::new(egui::Id::new("toast"))
            .order(egui::Order::Foreground)
            .fixed_pos(free.right_bottom() - vec2(12.0, 12.0))
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .show(ctx, |ui| {
                let shown = egui::Frame::popup(ui.style())
                    .stroke(egui::Stroke::new(1.5, red))
                    .show(ui, |ui| {
                        ui.set_max_width(width - 24.0);
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new(egui_phosphor::regular::WARNING).color(red));
                            ui.add(egui::Label::new(RichText::new(&text)).wrap());
                            if ui
                                .small_button(egui_phosphor::regular::X)
                                .on_hover_text(tr("Dismiss"))
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                hovered = shown.response.hovered();
            });
        if close {
            t.closed = true;
        }
        if hovered {
            t.since += ctx.input(|i| i.stable_dt) as f64;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(
            (SECS - (now - t.since)).clamp(0.05, 1.0),
        ));
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let mut stop = false;
        let wide = status_is_wide(ui.available_width());
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // UX-112, UX-126: the right side first (the agent light, the zoom,
                // the size, the pixel under the pointer), then the hint and
                // the messages, cut to the room that is left.
                ui.scope(|ui| {
                    #[cfg(not(target_arch = "wasm32"))]
                    if self.agent.is_some() {
                        let now = ui.input(|i| i.time);
                        let recent = self.agent_activity.as_ref().filter(|(_, t)| now - t < AGENT_LABEL_SECS);
                        let (text, strong) = match recent {
                            Some((what, _)) => (tr_args("Agent: {what}", &[("what", &what)]), true),
                            None => (tr("Agents on").to_string(), false),
                        };
                        let color = ui.visuals().hyperlink_color;
                        let mut rt = RichText::new(text).color(color);
                        if strong {
                            rt = rt.strong();
                        }
                        let tip = tr_args("AI agents can edit the open images through MCP at {url}", &[("url", &self.agent_url())]);
                        ui.label(rt).on_hover_text(tip);
                        // A status light: filled while an agent is working.
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                        if strong {
                            ui.painter().circle_filled(r.center(), 4.0, color);
                        } else {
                            ui.painter().circle_stroke(r.center(), 3.5, egui::Stroke::new(1.5, color));
                        }
                        ui.separator();
                    }
                    if let Some(d) = self.docs.get(self.active) {
                        ui.label(format!("{:.0}%", d.zoom * 100.0));
                        if !wide {
                            return;
                        }
                        ui.separator();
                        ui.label(format!("{} × {}", d.img.w, d.img.h));
                        if let Some((x, y)) = self.hover.filter(|(x, y)| *x < d.img.w && *y < d.img.h) {
                            let alpha = d.stack.active_alpha().map_or(255, |m| {
                                if (m.w, m.h) == (d.img.w, d.img.h) { m.get(x, y) } else { 255 }
                            });
                            ui.separator();
                            ui.label(pixel_readout(x, y, d.img.get(x, y), alpha));
                        }
                    }
                });
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                // UX-258: on a narrow window (a phone) the words wrap onto more
                // lines, all of them readable without hovering; on a wide one
                // a long hint is cut, and shown whole on hover.
                let say = |ui: &mut egui::Ui, text: RichText| {
                    let l = egui::Label::new(text);
                    ui.add(if wide { l.truncate() } else { l.wrap() });
                };
                // recording a macro shows, as Photoshop's Actions do.
                if let Some(r) = &self.recording {
                    ui.label(
                        RichText::new(tr_args("\u{25cf} Recording a macro ({n})", &[("n", &r.steps.len())]))
                            .color(Color32::from_rgb(220, 60, 60)),
                    );
                }
                if let Some(job) = &self.job {
                    ui.spinner();
                    ui.label(format!("{}…", catalog_ui::title_shown(job.title)));
                    if ui.small_button(tr("Stop")).on_hover_text(tr("Cancel this and keep the picture as it was")).clicked() {
                        stop = true;
                    }
                } else if self.brush.as_ref().is_some_and(|s| s.preparing.is_some()) {
                    ui.spinner();
                    let what = self.brush_op.as_ref().map_or(self.brush_effect.cmd.ui_title().to_string(), |(op, _)| catalog_ui::ui_title(op));
                    ui.label(tr_args("Preparing {what}…", &[("what", &what)]));
                } else if self.brush.as_ref().is_some_and(|s| !s.deferred.is_empty()) {
                    ui.spinner();
                    let what = self.brush_op.as_ref().map_or(String::new(), |(op, _)| catalog_ui::ui_title(op));
                    ui.label(tr_args("Preparing {what}…", &[("what", &what)]));
                } else if self.brush.as_ref().and_then(|s| s.lazy.as_ref()).is_some_and(|l| l.working()) {
                    ui.spinner();
                    let what = self.brush_op.as_ref().map_or(String::new(), |(op, _)| catalog_ui::ui_title(op));
                    ui.label(tr_args("Preparing {what} around the brush…", &[("what", &what)]));
                } else if let Some((m, until)) = self.notice.clone().filter(|(_, t)| *t > ui.input(|i| i.time)) {
                    say(ui, RichText::new(m));
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(
                        (until - ui.input(|i| i.time)).max(0.0),
                    ));
                } else if self.docs.is_empty() {
                    ui.label(tr("Open an image to start (Ctrl+O), or drop files on the window"));
                } else {
                    let what = if self.selection().is_some() { tr("the selection") } else { tr("the whole image") };
                    let hint = match (&self.state, self.tools.tool) {
                        (State::Place(_), _) => tr("Drag to move, drag corners to resize (Ctrl keeps proportions); double-click or Apply").to_string(),
                        (State::Rubber { .. }, _) => tr("Drag a point to where it should go, then Apply").to_string(),
                        (_, Tool::Brush | Tool::Clone) => brush_hint(&self.brush_effect_name()).to_string(),
                        (_, Tool::Gradient) => tr_args("Drag from where the gradient starts to where it ends · in {what}", &[("what", &what)]),
                        (_, Tool::Shape) if self.tools.shape_kind.closed() => tr_args("Drag from one corner to the opposite one · Shift keeps it square (round) · in {what}", &[("what", &what)]),
                        (_, Tool::Shape) => tr_args("Drag from where the {shape} starts to where it ends · Shift keeps it at a multiple of 45° · in {what}", &[("shape", &tr(self.tools.shape_kind.title()).to_lowercase()), ("what", &what)]),
                        (_, Tool::Ruler) => match self.ruler_line() {
                            Some((a, b)) => tools::ruler_text(a, b),
                            None => tr("Drag on the picture to measure a distance and an angle").to_string(),
                        },
                        (_, Tool::Eyedropper) => tr("Click the image to pick the current color").to_string(),
                        (_, Tool::Move) => self.move_hint(),
                        (_, Tool::Object) => tr("Click an object to select it · Shift-click adds · Alt-click subtracts").to_string(),
                        (_, Tool::Heal) => tr("Click a blemish, or brush along a scratch; it heals from the texture around it").to_string(),
                        (_, Tool::Crop) if self.dialog.is_some() => tr("Crop waits until the open panel is applied or cancelled").to_string(),
                        (_, Tool::Crop) => tr("Drag the edges or corners to crop · drag inside to move · drag outside to straighten · Enter or double-click crops").to_string(),
                        (_, t) => {
                            let how = match t {
                                Tool::Polygon => tr("Click the corners, double-click to close"),
                                Tool::Text => tr("Click where the text starts"),
                                Tool::Wand => tr("Click a color"),
                                _ => tr("Drag to select"),
                            };
                            tr_args("{how} · Shift adds · Alt subtracts · drag inside to move · commands apply to {what}", &[("how", &how), ("what", &what)])
                        }
                    };
                    say(ui, RichText::new(hint).weak());
                }
                });
            });
        });
        if stop {
            self.cancel_job();
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        self.model_download_dialog(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.batch_dialog(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.platforms_dialog(ctx);
        self.marketplace_dialog(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.alt_text_dialog(ctx);
        self.snapshot_dialog(ctx);
        self.generative_window(ctx);
        match self.dialog.take() {
            Some(Dialog::Export(mut e)) => match self.export_dialog(ctx, &mut e) {
                Some(true) => self.do_export(e),
                Some(false) => {}
                None => self.dialog = Some(Dialog::Export(e)),
            },
            // Operations live in the docked panel (shell.rs).
            Some(d @ (Dialog::Op(..) | Dialog::Catalog(..) | Dialog::Adjust { .. })) => {
                self.dialog = Some(d)
            }
            #[cfg(target_arch = "wasm32")]
            Some(Dialog::SaveName(mut name, mut problem)) => {
                let mut result = None;
                egui::Modal::new(egui::Id::new("save-name")).show(ctx, |ui| {
                    ui.set_max_width(420.0);
                    ui.heading(tr("Save As"));
                    ui.label(tr("File name (the extension picks the format)"));
                    if ui.text_edit_singleline(&mut name).changed() {
                        problem = None;
                    }
                    if let Some(p) = &problem {
                        ui.label(RichText::new(p.as_str()).color(Color32::from_rgb(220, 80, 60)));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(tr("Download")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            result = Some(true);
                        }
                        if ui.button(tr("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            result = Some(false);
                        }
                    });
                });
                match result {
                    Some(true) => match formats::download_name(&name) {
                        Ok(name) => self.download(name),
                        Err(why) => self.dialog = Some(Dialog::SaveName(name, Some(shown(&why)))),
                    },
                    Some(false) => {}
                    None => self.dialog = Some(Dialog::SaveName(name, problem)),
                }
            }
            Some(Dialog::TextLayer(e)) => self.text_layer_dialog(ctx, e),
            Some(Dialog::Collage(st)) => self.collage_dialog(ctx, st),
            Some(Dialog::Layout(st)) => self.layout_dialog(ctx, st),
            #[cfg(not(target_arch = "wasm32"))]
            Some(Dialog::Passport(st)) => self.passport_dialog(ctx, st),
            Some(Dialog::Reflow(st)) => self.reflow_dialog(ctx, st),
            Some(Dialog::ColorRange(mut color, mut fuzz)) => {
                // UX-150: a color (the eyedropper's to start), a fuzziness,
                // OK or Cancel (Enter, Esc).
                let mut done = None;
                egui::Modal::new(egui::Id::new("color-range")).show(ctx, |ui| {
                    widgets::fit_narrow(ui, ctx);
                    ui.heading(tr("Color Range"));
                    ui.label(
                        RichText::new(tr(
                            "Selects every pixel close to the color, all over the picture, softly by how close it is.",
                        ))
                        .weak(),
                    );
                    ui.horizontal(|ui| {
                        ui.label(tr("Color"));
                        ui.color_edit_button_srgb(&mut color);
                        ui.label(RichText::new(tr("(pick one with the Eyedropper first)")).weak());
                    });
                    ui.add(egui::Slider::new(&mut fuzz, 1..=255).text(tr("Fuzziness")))
                        .on_hover_text(tr("How far a color may be from it and still count"));
                    ui.horizontal(|ui| {
                        if ui.button(tr("OK")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            done = Some(true);
                        }
                        if ui.button(tr("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            done = Some(false);
                        }
                    });
                });
                match done {
                    Some(true) => {
                        self.color_range_fuzz = fuzz;
                        self.select_color_range(color, fuzz);
                    }
                    Some(false) => {}
                    None => self.dialog = Some(Dialog::ColorRange(color, fuzz)),
                }
            }
            Some(Dialog::Gradient(mut g)) => {
                // UX-306: linear or radial, its sliders, OK or Cancel (Enter, Esc).
                let mut done = None;
                egui::Modal::new(egui::Id::new("gradient-selection")).show(ctx, |ui| {
                    widgets::fit_narrow(ui, ctx);
                    ui.heading(tr("Gradient selection"));
                    ui.label(
                        RichText::new(tr(
                            "Selects the area a graduated or radial filter would cover, fading out softly. Then adjust: only the selected area changes, fading with it.",
                        ))
                        .weak(),
                    );
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut g.radial, false, tr("Linear"));
                        ui.radio_value(&mut g.radial, true, tr("Radial"));
                    });
                    if g.radial {
                        ui.add(egui::Slider::new(&mut g.x, 0.0..=100.0).text(tr("Center x, %")));
                        ui.add(egui::Slider::new(&mut g.y, 0.0..=100.0).text(tr("Center y, %")));
                        ui.add(egui::Slider::new(&mut g.width, 1.0..=200.0).text(tr("Width, %")));
                        ui.add(egui::Slider::new(&mut g.height, 1.0..=200.0).text(tr("Height, %")));
                        ui.add(egui::Slider::new(&mut g.angle, -180.0..=180.0).text(tr("Angle, degrees")));
                        ui.add(egui::Slider::new(&mut g.feather, 0.0..=100.0).text(tr("Feather, %")));
                        ui.checkbox(&mut g.invert, tr("Outside the oval"));
                    } else {
                        ui.add(egui::Slider::new(&mut g.angle, -180.0..=180.0).text(tr("Angle, degrees")))
                            .on_hover_text(tr("0 selects the top and fades downward; 90 selects the left"));
                        ui.add(egui::Slider::new(&mut g.position, 0.0..=100.0).text(tr("Position, %")))
                            .on_hover_text(tr("Where the middle of the fall-off lies"));
                        ui.add(egui::Slider::new(&mut g.feather, 0.0..=100.0).text(tr("Feather, %")))
                            .on_hover_text(tr("The width of the fall-off"));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(tr("OK")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            done = Some(true);
                        }
                        if ui.button(tr("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            done = Some(false);
                        }
                    });
                });
                match done {
                    Some(true) => {
                        self.gradient = g;
                        self.select_gradient(g);
                    }
                    Some(false) => {}
                    None => self.dialog = Some(Dialog::Gradient(g)),
                }
            }
            Some(Dialog::AddGuide(mut vertical, mut at)) => {
                // UX-159: a guide at a position in pixels; OK or Cancel.
                let mut result = None;
                egui::Modal::new(egui::Id::new("add-guide")).show(ctx, |ui| {
                    ui.heading(tr("Add guide"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut vertical, true, tr("Vertical"));
                        ui.radio_value(&mut vertical, false, tr("Horizontal"));
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr("Position"));
                        ui.add(egui::TextEdit::singleline(&mut at).desired_width(80.0));
                        ui.label(tr("px"));
                    });
                    let ok = at.trim().parse::<f32>().is_ok();
                    ui.horizontal(|ui| {
                        let clicked = ui.add_enabled(ok, egui::Button::new(tr("OK"))).clicked();
                        if ok && (clicked || ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                            result = Some(true);
                        }
                        if ui.button(tr("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            result = Some(false);
                        }
                    });
                });
                match result {
                    Some(true) => {
                        if let (Ok(v), Some(d)) =
                            (at.trim().parse::<f32>(), self.docs.get_mut(self.active))
                        {
                            d.guides.push((vertical, v));
                        }
                    }
                    Some(false) => {}
                    None => self.dialog = Some(Dialog::AddGuide(vertical, at)),
                }
            }
            Some(Dialog::SelectWords(mut words)) => {
                // OM-2: a few words, Select or Cancel (Enter, Esc).
                let mut result = None;
                egui::Modal::new(egui::Id::new("select-words")).show(ctx, |ui| {
                    ui.heading(tr("Select by words"));
                    ui.label(
                        RichText::new(tr(
                            "Name what to select: “the sky”, “the person on the left”, “all the windows”.",
                        ))
                        .weak(),
                    );
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut words).hint_text(tr("What to select")),
                    );
                    if !edit.has_focus() && words.is_empty() {
                        edit.request_focus();
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!words.trim().is_empty(), egui::Button::new(tr("Select")))
                            .clicked()
                            || (ui.input(|i| i.key_pressed(egui::Key::Enter)) && !words.trim().is_empty())
                        {
                            result = Some(true);
                        }
                        if ui.button(tr("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            result = Some(false);
                        }
                    });
                });
                match result {
                    #[cfg(not(target_arch = "wasm32"))]
                    Some(true) => {
                        self.select_words(words.trim().to_string(), crate::engine::Combine::Replace)
                    }
                    Some(_) => {}
                    None => self.dialog = Some(Dialog::SelectWords(words)),
                }
            }
            Some(Dialog::SaveSelection(mut name)) => {
                // UX-151: a name, OK or Cancel (Enter, Esc).
                let mut result = None;
                egui::Modal::new(egui::Id::new("save-selection")).show(ctx, |ui| {
                    ui.heading(tr("Save selection"));
                    ui.label(tr("Name (one already kept under it is replaced)"));
                    ui.text_edit_singleline(&mut name);
                    ui.horizontal(|ui| {
                        if ui.button(tr("OK")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            result = Some(true);
                        }
                        if ui.button(tr("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            result = Some(false);
                        }
                    });
                });
                match result {
                    Some(true) => self.save_selection_as(name.trim()),
                    Some(false) => {}
                    None => self.dialog = Some(Dialog::SaveSelection(name)),
                }
            }
            Some(Dialog::ModifySelection(how, mut amount)) => {
                // UX-148: one amount, OK or Cancel (Enter, Esc).
                let mut done = None;
                egui::Modal::new(egui::Id::new("modify-selection")).show(ctx, |ui| {
                    ui.heading(tr_args("{how} selection", &[("how", &tr(how.name()))]));
                    ui.label(RichText::new(tr(how.help())).weak());
                    ui.add(
                        egui::Slider::new(&mut amount, 1..=100)
                            .suffix(" px")
                            .text(tr("Amount")),
                    );
                    ui.horizontal(|ui| {
                        if ui.button(tr("OK")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            done = Some(true);
                        }
                        if ui.button(tr("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            done = Some(false);
                        }
                    });
                });
                match done {
                    Some(true) => {
                        self.modify_amount = amount;
                        self.modify_selection(how, amount);
                    }
                    Some(false) => {}
                    None => self.dialog = Some(Dialog::ModifySelection(how, amount)),
                }
            }
            Some(Dialog::WandOptions) => {
                let mut close = false;
                egui::Modal::new(egui::Id::new("wand")).show(ctx, |ui| {
                    ui.heading(tr("Magic wand options"));
                    let mut tol = self.tools.wand_tolerance as i32;
                    ui.add(egui::Slider::new(&mut tol, 1..=100).text(tr("Tolerance")))
                        .on_hover_text(tr(WAND_TOLERANCE_HELP));
                    self.tools.wand_tolerance = tol as u8;
                    ui.horizontal(|ui| {
                        ui.label(tr("Matching"));
                        ui.radio_value(&mut self.tools.wand_hsv, false, "RGB")
                            .on_hover_text(tr(WAND_RGB_HELP));
                        ui.radio_value(&mut self.tools.wand_hsv, true, "HSV")
                            .on_hover_text(tr(WAND_HSV_HELP));
                    });
                    ui.checkbox(&mut self.tools.wand_unifold, tr("Contiguous"))
                        .on_hover_text(tr(WAND_CONTIGUOUS_HELP));
                    close = ui.button(tr("OK")).clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Enter));
                });
                if !close {
                    self.dialog = Some(Dialog::WandOptions);
                }
            }
            None => {}
        }

        self.desktop_teaser_window(ctx);

        // D-13.
        if self.release_notes {
            let mut open = true;
            // UX-346: centered like the other Help windows, inside the
            // screen, and closed by Esc.
            let screen = ctx.content_rect();
            egui::Window::new(tr("Release notes"))
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .default_size(vec2(
                    520.0_f32.min(screen.width() - 16.0),
                    480.0_f32.min(screen.height() - 16.0),
                ))
                .max_size(vec2(
                    (screen.width() - 16.0).max(120.0),
                    (screen.height() - 16.0).max(120.0),
                ))
                .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    if widgets::window_header(ui, tr("Release notes")) {
                        open = false;
                    }
                    egui::ScrollArea::vertical().show(ui, release_notes_ui);
                });
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                open = false;
            }
            self.release_notes = open;
        }

        let splash = ctx.input(|i| i.time) < self.splash_until;
        if self.about || splash {
            let r = egui::Modal::new(egui::Id::new("about")).show(ctx, |ui| {
                // Nothing but the frame around it: the text scrolls only in a
                // window too short for it (a larger interface, a tablet),
                // and OK is below it, always in reach.
                let screen = ctx.content_rect();
                let icon = if screen.height() < 520.0 { 72.0 } else { 128.0 };
                let ok_room = if self.about { 44.0 } else { 0.0 };
                widgets::tall_leaving(ui, 48.0 + ok_room, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Image::new(self.assets.get("app_icon"))
                                .fit_to_exact_size(vec2(icon, icon)),
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.heading(RichText::new("Pixtorium").strong());
                            ui.label(tr("An approachable, AI-native image editor"));
                            ui.label(
                                RichText::new(tr_args("Version {version}", &[("version", &env!("CARGO_PKG_VERSION"))]))
                                    .weak(),
                            );
                            // D-6.
                            ui.label(
                                RichText::new(tr(
                                    "Open beta: expect rough edges, and keep copies of pictures that matter",
                                ))
                                .color(Color32::from_rgb(220, 140, 40)),
                            );
                            ui.set_max_width((screen.width() - icon - 90.0).clamp(160.0, 560.0));
                            // UX-245: what sets it apart, and its lineage
                            // (the one place the predecessor is named).
                            ui.add_space(6.0);
                            ui.label(tr("Paint with just about any effect, filter or transformation: choose the Brush, then any command."));
                            ui.add_space(6.0);
                            ui.label(tr("Pixtorium is ideologically rooted in Picture Man, a popular image editor from the 90s that Igor Plotnikov, Pixtorium's author, helped develop early in his career."));
                            ui.hyperlink_to(tr("Picture Man on GitHub"), "https://github.com/gazillion101/pictureman");
                            // Credits for the models and libraries (NOTICE).
                            ui.hyperlink_to(tr("Third-party components and licenses"), "https://pixtorium.com/licenses/");
                            ui.add_space(8.0);
                            ui.label(RichText::new(tr("© 2026 Igor Plotnikov")).weak());
                        });
                    });
                });
                if self.about {
                    ui.add_space(6.0);
                    if ui.button(tr("OK")).clicked() {
                        self.about = false;
                    }
                }
            });
            if r.should_close() || (splash && ctx.input(|i| i.pointer.any_click())) {
                self.about = false;
                self.splash_until = 0.0;
            }
            if splash {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        if !matches!(
            self.dialog,
            None | Some(Dialog::Op(..)) | Some(Dialog::Catalog(..)) | Some(Dialog::Adjust { .. })
        ) || typing
            // L-101: the delete-group question is modal; keys wait for it.
            || self.delete_group_prompt.is_some()
        {
            return;
        }
        let (palette, second) = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut as K, Modifiers as M};
            (
                i.consume_shortcut(&K::new(M::COMMAND, Key::K)),
                i.consume_shortcut(&K::new(M::COMMAND, Key::Backslash)),
            )
        });
        if palette {
            self.palette = Some(shell::Palette::default());
        }
        if second {
            self.split = if self.split.is_some() {
                None
            } else {
                self.second_fresh = true;
                Some(0.5)
            };
        }
        // Export (before Ctrl+E, which egui would also match).
        if !self.docs.is_empty()
            && ctx.input_mut(|i| {
                i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::E,
                ))
            })
        {
            self.dialog = Some(Dialog::Export(formats::Export::PRESETS[0].1));
        }
        // Layer shortcuts (Photoshop's), before Ctrl+N and friends.
        let layer = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut as K, Modifiers as M};
            [
                (K::new(M::COMMAND | M::SHIFT, Key::N), LayerCmd::New),
                (K::new(M::COMMAND, Key::J), LayerCmd::Duplicate),
                (K::new(M::COMMAND, Key::E), LayerCmd::MergeDown),
                (K::new(M::COMMAND | M::ALT, Key::G), LayerCmd::Clip),
                // L-100, L-101 (Photoshop's); Shift first, as Ctrl+G would
                // also take it.
                (K::new(M::COMMAND | M::SHIFT, Key::G), LayerCmd::Ungroup),
                (K::new(M::COMMAND, Key::G), LayerCmd::Group),
                (K::new(M::COMMAND, Key::CloseBracket), LayerCmd::MoveUp),
                (K::new(M::COMMAND, Key::OpenBracket), LayerCmd::MoveDown),
            ]
            .into_iter()
            .find(|(k, _)| i.consume_shortcut(k))
            .map(|(_, c)| c)
        });
        if let Some(c) = layer
            && !self.docs.is_empty()
            && self.job.is_none()
        {
            self.layer_cmd(c);
        }
        // Ctrl+W closes the picture (not on the web, where it closes the
        // tab).
        #[cfg(not(target_arch = "wasm32"))]
        if !self.docs.is_empty()
            && ctx.input_mut(|i| {
                i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::W,
                ))
            })
        {
            self.invoke(Cmd::Close, ctx);
        }
        // egui turns Ctrl+C/V into Copy and Paste events and drops the key
        // press (docs/requirements/usability.md, UX-1); an image-only
        // clipboard gives no Paste event, only V's release with the command
        // key still down. Text fields keep these keys for themselves.
        let clipboard_cmd = {
            let typing = ctx.egui_wants_keyboard_input();
            let mut v_down = self.v_down;
            let found = ctx.input(|i| {
                let mut copy = false;
                let mut cut = false;
                let mut pasted = false;
                let mut v_orphan = false;
                for e in &i.events {
                    match e {
                        egui::Event::Copy => copy = true,
                        egui::Event::Cut => cut = true,
                        egui::Event::Paste(_) => pasted = true,
                        egui::Event::WindowFocused(false) => v_down = false,
                        // V's release without its press: the press was
                        // Ctrl+V, which egui turned into a Paste event (and
                        // sent none for an image-only clipboard).
                        egui::Event::Key {
                            key: egui::Key::V,
                            pressed,
                            ..
                        } => {
                            if !*pressed && !v_down {
                                v_orphan = true;
                            }
                            v_down = *pressed;
                        }
                        _ => {}
                    }
                }
                if copy {
                    Some((Cmd::Copy, i.time))
                } else if cut {
                    Some((Cmd::Cut, i.time))
                } else if pasted || (v_orphan && i.time - self.paste_at > 1.0) {
                    Some((Cmd::Paste, i.time))
                } else {
                    None
                }
            });
            self.v_down = v_down;
            if typing { None } else { found }
        };
        if let Some((c, t)) = clipboard_cmd {
            if c == Cmd::Paste {
                self.paste_at = t;
            }
            self.invoke(c, ctx);
        }
        let cmd = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut as K, Modifiers as M};
            let cs = M::COMMAND | M::SHIFT;
            [
                (K::new(cs, Key::Z), Cmd::Redo),
                (K::new(cs, Key::I), Cmd::InvertSelection),
                (K::new(cs, Key::S), Cmd::SaveAs),
                (K::new(M::COMMAND, Key::O), Cmd::Open),
                (K::new(M::COMMAND, Key::N), Cmd::New),
                (K::new(M::COMMAND, Key::S), Cmd::Save),
                (K::new(M::COMMAND, Key::Z), Cmd::Undo),
                (K::new(M::COMMAND, Key::Y), Cmd::Redo),
                (K::new(M::COMMAND, Key::A), Cmd::SelectAll),
                (K::new(M::COMMAND, Key::D), Cmd::SelectNone),
                (K::new(M::COMMAND, Key::C), Cmd::Copy),
                (K::new(M::COMMAND, Key::X), Cmd::Cut),
                (K::new(M::COMMAND, Key::V), Cmd::Paste),
                (K::new(M::COMMAND, Key::Num0), Cmd::ZoomFit),
                (K::new(M::COMMAND, Key::Num1), Cmd::Zoom(4)),
                (K::new(M::COMMAND, Key::Equals), Cmd::ZoomIn),
                (K::new(M::COMMAND, Key::Plus), Cmd::ZoomIn),
                (K::new(M::COMMAND, Key::Minus), Cmd::ZoomOut),
            ]
            .into_iter()
            .find(|(k, _)| i.consume_shortcut(k))
            .map(|(_, c)| c)
        });
        if let Some(c) = cmd {
            self.invoke(c, ctx);
        }
        // Delete and Backspace clear the selected area (Photoshop), unless a
        // text field has the keyboard.
        if !ctx.egui_wants_keyboard_input()
            && self.dialog.is_none()
            && !self.window_open()
            && ctx.input(|i| {
                i.modifiers.is_none()
                    && (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
            })
        {
            self.invoke(Cmd::Clear, ctx);
        }
        // [ and ] change the brush size (Photoshop).
        if self.tools.tool == Tool::Heal {
            let (smaller, larger) = ctx.input(|i| {
                (
                    !i.modifiers.command && i.key_pressed(egui::Key::OpenBracket),
                    !i.modifiers.command && i.key_pressed(egui::Key::CloseBracket),
                )
            });
            let s = self.tools.heal_size as f32;
            if smaller {
                self.tools.heal_size = ((s / 1.25).round() as u32).max(2);
            }
            if larger {
                self.tools.heal_size = ((s * 1.25).round() as u32).max(s as u32 + 1).min(400);
            }
            self.tools.heal_user |= smaller || larger;
        }
        if self.tools.tool.paints() {
            let (smaller, larger) = ctx.input(|i| {
                (
                    !i.modifiers.command && i.key_pressed(egui::Key::OpenBracket),
                    !i.modifiers.command && i.key_pressed(egui::Key::CloseBracket),
                )
            });
            if smaller || larger {
                self.tools.pen_size = tools::step_pen(self.tools.pen_size, larger);
                self.tools.pen_user = true;
            }
        }
        // Single-key tool shortcuts.
        if self.dialog.is_none() {
            let palette_open = self.palette.is_some() || self.window_open();
            let tool = ctx.input(|i| {
                if i.modifiers.any() || palette_open {
                    return None;
                }
                // UX-188: a tool this build lacks has no key.
                Tool::ALL
                    .into_iter()
                    .find(|t| t.here() && i.key_pressed(t.key()))
            });
            if let Some(t) = tool {
                // UX-266: the key of the tool in use goes on round its group.
                self.tools.tool = t.after_key(self.tools.tool, cfg!(target_arch = "wasm32"));
            }
        }
        self.transform_guard();
        // The Move tool: arrow keys nudge the active layer; Enter applies
        // an open transform (M-9).
        if self.tools.tool == Tool::Move
            && !ctx.egui_wants_keyboard_input()
            && !self.window_open()
            && matches!(
                self.dialog,
                None | Some(Dialog::Catalog(..)) | Some(Dialog::Adjust { .. })
            )
        {
            if self.transform.is_some() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.transform_close(true);
            }
            let (dx, dy) = ctx.input(|i| {
                let step = if i.modifiers.shift { 10 } else { 1 };
                let k = |key| i.key_pressed(key) as i64 * step;
                (
                    k(egui::Key::ArrowRight) - k(egui::Key::ArrowLeft),
                    k(egui::Key::ArrowDown) - k(egui::Key::ArrowUp),
                )
            });
            if dx != 0 || dy != 0 {
                self.nudge(ctx, dx, dy);
            }
        }
        // Ctrl + wheel (and pinch) zoom smoothly, about the pointer or the
        // fingers' midpoint (UX-373).
        let (zd, at) = ctx.input(|i| {
            (
                i.zoom_delta(),
                i.multi_touch()
                    .map(|t| t.center_pos)
                    .or_else(|| i.pointer.hover_pos()),
            )
        });
        if zd != 1.0 && zd.is_finite() && zd > 0.0 {
            self.zoom_by_at(zd, at);
        }
        let dropped: Vec<egui::DroppedFile> = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            let name = if f.name.is_empty() {
                f.path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            } else {
                f.name.clone()
            };
            let purpose = self.drop_purpose(&name);
            match (f.path, f.bytes) {
                // UX-154: a panel's file dropped from disk loads into
                // the panel, as in the browser.
                (Some(p), _) if purpose != platform::Purpose::Open => {
                    match formats::read_file(&p) {
                        Ok(bytes) => self.handle_picked(platform::Picked {
                            purpose,
                            name,
                            path: Some(p),
                            bytes,
                            error: None,
                        }),
                        Err(e) => {
                            self.message = Some(tr_args(
                                "Can't read {name}: {e}",
                                &[("name", &name), ("e", &e)],
                            ))
                        }
                    }
                }
                (Some(p), _) => self.open_path(p),
                (None, Some(bytes)) => self.handle_picked(match formats::check_size(bytes.len()) {
                    // F-16.
                    Err(e) => platform::Picked {
                        purpose,
                        name,
                        path: None,
                        bytes: Vec::new(),
                        error: Some(e.to_string()),
                    },
                    Ok(()) => platform::Picked {
                        purpose,
                        name,
                        path: None,
                        bytes: bytes.to_vec(),
                        error: None,
                    },
                }),
                _ => {}
            }
        }
        for note in self.files.notes() {
            let until = ctx.input(|i| i.time) + 4.0;
            self.notice = Some((note, until));
        }
        for p in self.files.poll() {
            self.handle_picked(p);
        }
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        let (mut close, mut switch) = (None, None);
        // UX-81: many tabs scroll sideways instead of widening
        // the picture's column, and the current one is brought into view.
        // (Kept until the tab is in view: the strip may not know its
        // size yet on the frame the current picture changes.)
        let seen = egui::Id::new("tabs-shown-active");
        let pending = egui::Id::new("tabs-bring-pending");
        let changed = ui.data(|d| d.get_temp::<usize>(seen)) != Some(self.active);
        let bring = changed || ui.data(|d| d.get_temp::<bool>(pending).unwrap_or(false));
        ui.data_mut(|d| d.insert_temp(seen, self.active));
        let mut still_hidden = false;
        let strip = egui::ScrollArea::horizontal()
            .id_salt("picture-tabs")
            .auto_shrink([false, true])
            .max_width(ui.available_width());
        strip.show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, d) in self.docs.iter().enumerate() {
                    let active = i == self.active;
                    let tab = egui::Frame::new()
                        .fill(if active {
                            ui.visuals().selection.bg_fill.gamma_multiply(0.35)
                        } else {
                            Color32::TRANSPARENT
                        })
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui.selectable_label(active, d.title()).clicked() && !active {
                                    switch = Some(i);
                                }
                                if ui.small_button("×").on_hover_text(tr("Close")).clicked() {
                                    close = Some(i);
                                }
                            });
                        });
                    if active && bring {
                        let (clip, r) = (ui.clip_rect(), tab.response.rect);
                        // A tab wider than the strip can never fit: in view
                        // once its start is.
                        let shown = clip.contains_rect(r)
                            || (r.width() >= clip.width() && clip.x_range().contains(r.left()));
                        if !shown {
                            tab.response.scroll_to_me(None);
                            still_hidden = true;
                        }
                    }
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(pending, still_hidden));
        if still_hidden {
            ui.ctx().request_repaint();
        }
        if let Some(i) = switch {
            self.switch_to(i);
        }
        if let Some(i) = close {
            if self.docs[i].modified {
                self.closing = Some(self.docs[i].id);
            } else {
                self.close_doc(i);
            }
        }
    }

    fn close_doc(&mut self, i: usize) {
        self.docs.remove(i);
        // The allocator keeps a closed picture's memory unless asked.
        crate::mem::give_back();
        let a = if i < self.active {
            self.active - 1
        } else {
            self.active
        };
        self.switch_to(a.min(self.docs.len().saturating_sub(1)));
    }

    /// Help › Keyboard shortcuts (UX-11).
    fn shortcuts_window(&mut self, ctx: &egui::Context) {
        if !self.show_shortcuts {
            return;
        }
        let (tools, keys) = shortcut_lists(cfg!(target_arch = "wasm32"));
        let mut open = true;
        // UX-288: in a narrow window the two lists stack, and the window
        // never grows past the screen (it scrolls instead).
        let screen = ctx.content_rect();
        let narrow = screen.width() < 1000.0;
        let tools_ui = |ui: &mut egui::Ui| {
            ui.label(RichText::new(tr("Tools")).strong());
            egui::Grid::new("tool-keys").show(ui, |ui| {
                for (k, n) in &tools {
                    ui.label(RichText::new(k.to_string()).monospace());
                    ui.label(tr(n));
                    ui.end_row();
                }
            });
        };
        let keys_ui = |ui: &mut egui::Ui| {
            ui.label(RichText::new(tr("Commands")).strong());
            egui::Grid::new("command-keys").show(ui, |ui| {
                for (k, n) in &keys {
                    ui.label(RichText::new(key_shown(k)).monospace());
                    ui.label(tr(n));
                    ui.end_row();
                }
            });
        };
        let mut window = egui::Window::new(tr("Keyboard shortcuts"));
        if !narrow {
            // UX-345: wide enough for both columns, which share the width
            // the window starts with.
            window = window.default_width(660.0_f32.min(screen.width() - 40.0));
        }
        window
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .scroll([true, true])
            .max_width((screen.width() - 16.0).max(120.0))
            .max_height((screen.height() - 16.0).max(120.0))
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                if widgets::window_header(ui, tr("Keyboard shortcuts")) {
                    open = false;
                }
                ui.label(tr("On a Mac, use ⌘ for Ctrl."));
                // UX-266: the toolbox's slots hold groups of tools.
                ui.label(tr(
                    "Press the key of the tool in use again to try the next tool in its group.",
                ));
                ui.add_space(6.0);
                if narrow {
                    tools_ui(ui);
                    ui.add_space(6.0);
                    keys_ui(ui);
                } else {
                    ui.columns(2, |cols| {
                        tools_ui(&mut cols[0]);
                        keys_ui(&mut cols[1]);
                    });
                }
            });
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.show_shortcuts = false;
        }
    }

    /// A picture to try the editor on (UX-25): the first sample.
    fn open_sample(&mut self) {
        // UX-269: the samples take turns, so the button shows something
        // new each time; the turn is kept between runs.
        let i = self.tools.sample_next % crate::engine::samples::SAMPLES.len();
        self.tools.sample_next = crate::engine::samples::after(i);
        self.open_sample_at(i);
    }

    /// UX-229: sample `i` of [`crate::engine::samples::SAMPLES`].
    fn open_sample_at(&mut self, i: usize) {
        let Some(s) = crate::engine::samples::SAMPLES.get(i) else {
            return;
        };
        match crate::i18n::as_person(|| formats::open_layers_noted(s.bytes, Some(Format::Jpeg))) {
            // The first keeps its old name, "Sample photo".
            Ok((stack, notes)) => {
                let name = if i == 0 {
                    tr("Sample photo")
                } else {
                    tr(s.title)
                };
                self.add_layered_doc(name.into(), None, stack);
                // As for a file: the HDR sample says it is one (UX-229).
                if !notes.is_empty() {
                    self.message =
                        Some(notes.iter().map(|n| shown(n)).collect::<Vec<_>>().join(" "));
                    self.open_note = self.message.clone();
                }
            }
            Err(e) => self.message = Some(tr_args("Can't open the sample: {e}", &[("e", &e)])),
        }
    }

    /// UX-229: the samples, one item each (with where it is from).
    fn sample_items(ui: &mut egui::Ui) -> Option<usize> {
        let mut pick = None;
        for (i, s) in crate::engine::samples::SAMPLES.iter().enumerate() {
            if ui.button(tr(s.title)).on_hover_text(tr(s.credit)).clicked() {
                pick = Some(i);
                ui.close();
            }
        }
        pick
    }

    /// With nothing open: where to begin (UX-11).
    fn welcome(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut recent_open = None;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.28).max(20.0));
            ui.label(
                RichText::new(tr("Open a picture to start"))
                    .size(22.0)
                    .strong(),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr("or drop a file anywhere on this window"))
                    .weak()
                    .size(15.0),
            );
            ui.add_space(16.0);
            // One row where it fits, two by two on a phone.
            let avail = ui.available_width();
            let w = 130.0;
            let narrow = avail < 4.0 * w + 3.0 * 8.0 + 16.0;
            let (per_row, bw) = if narrow {
                (2, ((avail - 24.0) / 2.0).clamp(90.0, w))
            } else {
                (4, w)
            };
            let items = [
                (n_("Open a picture…"), None),
                (n_("New image…"), None),
                (n_("Try a sample"), None),
                (
                    n_("Paste"),
                    Some(n_("Make a new image of the picture on the clipboard")),
                ),
            ];
            // UX-269: the sample button says which photo is next.
            let next = &crate::engine::samples::SAMPLES
                [self.tools.sample_next % crate::engine::samples::SAMPLES.len()];
            let sample_tip = tr_args(
                "Opens a different sample photo each time. Next: {title}. More in File › Open a sample",
                &[("title", &tr(next.title))],
            );
            let mut pick = None;
            for (r, row) in items.chunks(per_row).enumerate() {
                ui.horizontal(|ui| {
                    let used = row.len() as f32 * bw + (row.len() as f32 - 1.0) * 8.0;
                    ui.add_space(((avail - used) / 2.0).max(0.0));
                    for (k, (text, tip)) in row.iter().enumerate() {
                        let mut b = egui::Button::new(RichText::new(tr(text)).size(16.0))
                            .min_size(vec2(bw, 40.0));
                        let index = r * per_row + k;
                        if index == 0 {
                            b = b.selected(true);
                        }
                        let mut resp = ui.add(b);
                        if let Some(t) = tip {
                            resp = resp.on_hover_text(tr(t));
                        } else if index == 2 {
                            resp = resp.on_hover_text(&sample_tip);
                        }
                        if resp.clicked() {
                            pick = Some(index);
                        }
                    }
                });
            }
            match pick {
                Some(0) => self.invoke(Cmd::Open, &ctx),
                Some(1) => self.invoke(Cmd::New, &ctx),
                Some(2) => self.open_sample(),
                Some(3) => self.invoke(Cmd::Paste, &ctx),
                _ => {}
            }
            // UX-327: the browser says there is more in the desktop app.
            if catalog::web_view() {
                ui.add_space(20.0);
                ui.label(
                    RichText::new(tr(
                        "On-device AI and much faster effects are in the desktop app.",
                    ))
                    .weak(),
                );
                if ui.link(tr("See what the desktop app adds")).clicked() {
                    self.desktop_teaser = Some(None);
                }
            }
            if !self.recent.is_empty() {
                ui.add_space(24.0);
                ui.label(RichText::new(tr("Recent")).weak());
                for p in self.recent.iter().take(5) {
                    let name = p.file_name().map_or_else(
                        || p.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    if ui
                        .link(name)
                        .on_hover_text(p.display().to_string())
                        .clicked()
                    {
                        recent_open = Some(p.clone());
                    }
                }
            }
        });
        if let Some(p) = recent_open {
            self.open_path(p);
        }
    }

    /// Save changes to the image being closed? (UX-4)
    fn closing_dialog(&mut self, ctx: &egui::Context) {
        let Some(id) = self.closing else {
            return;
        };
        let Some(i) = self.docs.iter().position(|d| d.id == id) else {
            self.closing = None;
            return;
        };
        // 0 = keep open, 1 = save, 2 = don't save
        let mut choice = None;
        egui::Modal::new(egui::Id::new("close-image")).show(ctx, |ui| {
            ui.heading(tr_args(
                "Save changes to {name}?",
                &[("name", &self.docs[i].name)],
            ));
            ui.label(tr("Your changes will be lost if you don't save them."));
            ui.horizontal(|ui| {
                if ui.button(tr("Save")).clicked() {
                    choice = Some(1);
                }
                if ui.button(tr("Don't save")).clicked() {
                    choice = Some(2);
                }
                if ui.button(tr("Cancel")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    choice = Some(0);
                }
            });
        });
        match choice {
            Some(1) => {
                self.closing = None;
                self.switch_to(i);
                self.save(false);
                // Saved at once: close. Waiting for a file name: stay open.
                if let Some(j) = self.docs.iter().position(|d| d.id == id)
                    && !self.docs[j].modified
                {
                    self.close_doc(j);
                }
            }
            Some(2) => {
                self.closing = None;
                self.close_doc(i);
            }
            Some(_) => self.closing = None,
            None => {}
        }
    }
}

/// UX-83: what the magic wand's options do.
const WAND_TOLERANCE_HELP: &str = n_(
    "How different a color may be and still be selected: low picks only very close colors, high takes in more shades.",
);
const WAND_RGB_HELP: &str = n_(
    "Compare colors by their red, green and blue: a darker or lighter version of a color counts as different.",
);
const WAND_HSV_HELP: &str = n_(
    "Compare colors by their hue first: light and shade matter less, so a sky in sun and shadow is picked together.",
);
const WAND_CONTIGUOUS_HELP: &str = n_(
    "On: only the area connected to where you click. Off: every matching color anywhere in the picture.",
);

/// UX-82: what the selection's Edge and the brush's Softness do.
const EDGE_HELP: &str = n_(
    "How the selection's edge blends in: Sharp changes exactly the selected pixels; Soft, Softer and Softest fade the change out across a wider band around the edge, so it blends into the picture.",
);
const SOFTNESS_HELP: &str = n_(
    "How the brush's edge fades: Sharp paints a hard edge; Soft, Softer and Softest fade it out more and more.",
);

/// `label` is English (marked with `n_`); it is shown translated.
/// A tool strip's slider with its name before it, as every other control in
/// the strip has it (UX-278); the name also names the slider for assistive tools.
fn strip_slider(ui: &mut egui::Ui, label: &str, slider: egui::Slider<'_>) -> egui::Response {
    let name = ui.label(label);
    ui.add(slider).labelled_by(name.id)
}

fn edge_combo(ui: &mut egui::Ui, e: &mut tools::Edge, label: &'static str) {
    let help = tr(if label == "Edge" {
        EDGE_HELP
    } else {
        SOFTNESS_HELP
    });
    // The brush's Softness names itself inside the combo (UX-276).
    let inside = label != "Edge";
    if !inside {
        ui.label(tr(label)).on_hover_text(help);
    }
    let r = egui::ComboBox::from_id_salt(label)
        .width(if inside { 110.0 } else { 80.0 })
        .selected_text(if inside {
            format!("{}: {}", tr(label), tr(e.name()))
        } else {
            tr(e.name()).to_string()
        })
        .show_ui(ui, |ui| {
            for v in [
                tools::Edge::Sharp,
                tools::Edge::Low,
                tools::Edge::Medium,
                tools::Edge::High,
            ] {
                ui.selectable_value(e, v, tr(v.name()));
            }
        })
        .response
        .on_hover_text(help);
    widgets::named_combo(r, tr(label));
}

#[cfg(test)]
mod edge_help_tests {
    /// UX-82: the Edge and Softness settings say what they do.
    #[test]
    fn edge_and_softness_are_explained() {
        for h in [super::EDGE_HELP, super::SOFTNESS_HELP] {
            assert!(
                h.contains("Sharp") && h.contains("Soft") && h.contains("Softest"),
                "{h}"
            );
        }
        assert!(super::EDGE_HELP.contains("selected pixels"));
    }

    /// UX-83: the wand's options say what they do, in words.
    #[test]
    fn the_wand_options_are_explained() {
        for h in [
            super::WAND_TOLERANCE_HELP,
            super::WAND_RGB_HELP,
            super::WAND_HSV_HELP,
            super::WAND_CONTIGUOUS_HELP,
        ] {
            assert!(h.len() > 40 && !h.contains("Unifold"), "{h}");
        }
    }
}

/// A shortcut's key as shown: the keys are the keyboard's own words, except
/// the few written with words of the interface.
fn key_shown(key: &str) -> String {
    match key {
        "Ctrl+Plus / Minus" | "[ and ]" | "\\ (hold)" | "Space (hold)" => tr_str(key),
        _ => key.to_string(),
    }
}

/// Help › Keyboard shortcuts (UX-11): the tools' keys (every tool there
/// is) and the commands' keys, with "Ctrl+Shift+…" written one way, and
/// without the keys the browser keeps for itself (`web`).
#[allow(clippy::type_complexity)]
fn shortcut_lists(
    web: bool,
) -> (
    Vec<(String, &'static str)>,
    Vec<(&'static str, &'static str)>,
) {
    let tools = Tool::ALL
        .into_iter()
        .filter(|t| t.here_on(web))
        .map(|t| (t.key().name().to_string(), t.name()))
        .collect();
    let keys = [
        ("Ctrl+O", n_("Open")),
        ("Ctrl+N", n_("New image")),
        ("Ctrl+S", n_("Save")),
        ("Ctrl+Shift+S", n_("Save as")),
        ("Ctrl+Shift+E", n_("Export")),
        ("Ctrl+Z", n_("Undo")),
        ("Ctrl+Y", n_("Redo")),
        ("Ctrl+X", n_("Cut: copy the selection, then clear it")),
        ("Delete", n_("Clear the selected area")),
        ("Ctrl+C", n_("Copy")),
        ("Ctrl+V", n_("Paste")),
        ("Ctrl+A", n_("Select all")),
        ("Ctrl+D", n_("Deselect")),
        ("Ctrl+Shift+I", n_("Invert selection")),
        ("Ctrl+K", n_("Search commands")),
        ("Ctrl+W", n_("Close the picture")),
        ("Ctrl+Shift+N", n_("New layer")),
        ("Ctrl+J", n_("Duplicate layer")),
        ("Ctrl+E", n_("Merge layer down")),
        ("Ctrl+Alt+G", n_("Create or release clipping mask")),
        ("Ctrl+G", n_("Group the layer")),
        ("Ctrl+Shift+G", n_("Ungroup")),
        ("Ctrl+0", n_("Fit in window")),
        ("Ctrl+1", n_("Actual size")),
        (n_("Ctrl+Plus / Minus"), n_("Zoom")),
        ("Ctrl+\\", n_("Second view")),
        (n_("[ and ]"), n_("Brush size")),
        (
            "Enter",
            n_("Crop, accept a placed picture, or apply a transform"),
        ),
        (
            "Esc",
            n_("Close the operation panel, or cancel a transform"),
        ),
        (n_("\\ (hold)"), n_("Compare a preview with the original")),
        (
            n_("Space (hold)"),
            n_("Move the picture in the window: drag (the middle button does too)"),
        ),
    ]
    .into_iter()
    .filter(|(k, _)| shell::key_hint_on(k, web).is_some())
    .collect();
    (tools, keys)
}

#[cfg(test)]
mod shortcut_list_tests {
    use super::*;

    /// UX-11: every tool's key is listed, keys are written one way, and
    /// the browser's own keys are not offered on the web.
    #[test]
    fn the_shortcut_list_is_whole() {
        let (tools, keys) = shortcut_lists(false);
        for t in Tool::ALL {
            assert!(tools.iter().any(|(_, n)| *n == t.name()), "{}", t.name());
        }
        assert!(tools.iter().any(|(k, n)| k == "R" && *n == "Ruler"));
        assert!(tools.iter().any(|(k, n)| k == "G" && *n == "Gradient"));
        assert!(
            keys.iter()
                .any(|(k, n)| *k == "Ctrl+\\" && *n == "Second view")
        );
        assert!(keys.iter().all(|(k, _)| !k.starts_with("Shift+Ctrl")));
        assert!(keys.iter().any(|(k, _)| *k == "Ctrl+N"));
        let (tools, keys) = shortcut_lists(true);
        assert!(tools.iter().all(|(_, n)| *n != "Object selection"));
        for gone in ["Ctrl+N", "Ctrl+Shift+N", "Ctrl+W"] {
            assert!(keys.iter().all(|(k, _)| *k != gone), "{gone}");
        }
    }
}

fn item(
    ui: &mut egui::Ui,
    label: &str,
    shortcut: Option<&str>,
    cmd: Cmd,
    enabled: bool,
    chosen: &mut Option<Cmd>,
) {
    let mut b = egui::Button::new(label);
    if let Some(s) = shortcut.and_then(shell::key_hint) {
        b = b.shortcut_text(s);
    }
    // What it does, as the operations' items say (UX-57).
    let about = tr(apply::description(cmd));
    let r = ui.add_enabled(enabled, b);
    let r = if about.is_empty() {
        r
    } else {
        r.on_hover_text(about)
    };
    if r.clicked() {
        *chosen = Some(cmd);
        ui.close();
    }
}

fn check(ui: &mut egui::Ui, label: &str, on: bool, cmd: Cmd, chosen: &mut Option<Cmd>) {
    let mut v = on;
    if ui.checkbox(&mut v, label).clicked() {
        *chosen = Some(cmd);
    }
}

/// UX-198: the Adjust menu's groups (after its starting points).
pub(crate) const ADJUST_TOP: &[&str] = &["levels", "curves", "hue_saturation"];
pub(crate) const ADJUST_TONE: &[&str] = &[
    "smart_tune",
    "clarity",
    "dehaze",
    "tone_map",
    "dodge_burn",
    "threshold",
    "invert",
];
pub(crate) const ADJUST_COLOR: &[&str] = &[
    "color_balance",
    "color_mixer",
    "selective_color",
    "channel_mixer",
    "color_grade",
    "colorize",
    "gradient_map",
    "match_colors",
    "color_lookup",
];
pub(crate) const ADJUST_CREATIVE: &[&str] = &["vignette", "grain", "glow", "halation"];

/// UX-199: the toolbox's width (it was 48 and cut the buttons' right edge).
const TOOLBOX_WIDTH: f32 = 54.0;

fn menu_item(
    ui: &mut egui::Ui,
    m: &MenuItem,
    enabled: &dyn Fn(Cmd) -> bool,
    chosen: &mut Option<Cmd>,
    chosen_op: &mut Option<&'static Operation>,
) {
    match m {
        // Emboss has settings: its panel, with a preview (UX-57).
        MenuItem::Cmd(_, Cmd::Emboss, _) if catalog::find("emboss").is_some() => {
            if let Some(op) = catalog::find("emboss") {
                *chosen_op = chosen_op.or(catalog_ui::menu_items(ui, &[op]));
            }
        }
        MenuItem::Cmd(l, c, k) => item(ui, tr(l), *k, *c, enabled(*c), chosen),
        MenuItem::Sub(l, items) => {
            ui.menu_button(tr(l), |ui| {
                menu_list(ui, items, enabled, chosen, chosen_op);
            });
        }
        MenuItem::Op(_) => menu_list(ui, std::slice::from_ref(m), enabled, chosen, chosen_op),
        MenuItem::Sep => {
            ui.separator();
        }
    }
}

/// A menu's items (UX-315): operations that follow one another are drawn
/// together, an operation that is not offered here is left out, and no line
/// is drawn first, last or twice.
fn menu_list(
    ui: &mut egui::Ui,
    items: &[MenuItem],
    enabled: &dyn Fn(Cmd) -> bool,
    chosen: &mut Option<Cmd>,
    chosen_op: &mut Option<&'static Operation>,
) {
    let mut drew = false;
    let mut line = false;
    let mut i = 0;
    while i < items.len() {
        match &items[i] {
            MenuItem::Sep => {
                line = drew;
                i += 1;
            }
            MenuItem::Op(_) => {
                let mut ops = Vec::new();
                while let Some(MenuItem::Op(n)) = items.get(i) {
                    if let Some(op) = catalog::find(n).filter(|o| {
                        (catalog::here(o) || catalog::teaser(o)) && catalog_ui::offered(o)
                    }) {
                        ops.push(op);
                    }
                    i += 1;
                }
                if !ops.is_empty() {
                    if std::mem::take(&mut line) {
                        ui.separator();
                    }
                    *chosen_op = chosen_op.or(catalog_ui::menu_items(ui, &ops));
                    drew = true;
                }
            }
            m => {
                if std::mem::take(&mut line) {
                    ui.separator();
                }
                menu_item(ui, m, enabled, chosen, chosen_op);
                drew = true;
                i += 1;
            }
        }
    }
}

/// Where an export made in the worker will arrive: its bytes, or why not.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
type ExportBytes = std::sync::mpsc::Receiver<Result<Vec<u8>, String>>;

/// What end-to-end tests (and ad hoc checks) can observe of the app.
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct Observed {
    /// Open images: (name, width, height).
    pub tabs: Vec<(String, usize, usize)>,
    pub active: usize,
    /// The active image's undo steps, oldest first, and redo steps.
    pub history: Vec<String>,
    pub redo: Vec<String>,
    /// Title of the operation open in the panel.
    pub operation: Option<String>,
    /// Its parameters, as JSON (catalog operations).
    pub parameters: Option<String>,
    /// A job or preview is still being computed.
    pub busy: bool,
    /// Bounds of the active selection: (x, y, w, h).
    pub selection: Option<(usize, usize, usize, usize)>,
    /// The visible panel tab.
    pub dock_tab: String,
    pub tool: String,
    /// The assistant's transcript, one line per entry.
    pub assistant: Vec<String>,
    /// The active image's layers, bottom first, and the active one.
    pub layers: Vec<String>,
    /// L-100: how many groups each layer is inside.
    pub layer_depths: Vec<u8>,
    /// L-114: the bits per channel of the active image's pixel layers
    /// (8 or 16; 0 for a mix).
    pub bits: u8,
    pub active_layer: usize,
    pub message: Option<String>,
    /// The status bar's good news (UX-2).
    pub notice: Option<String>,
    /// The active image's zoom (1.0 = actual size).
    pub zoom: f32,
    /// View › Show clipping is on (UX-307).
    pub clipping: bool,
    /// The middle of what the view shows, in picture pixels (UX-302).
    pub view_center: Option<(f32, f32)>,
    /// The active image differs from what was loaded or saved.
    pub modified: bool,
    /// The text being typed is drawn on the picture.
    pub text_preview: bool,
    /// W-22: a pasted or moved piece waits to be placed (its Apply
    /// and Cancel bar is up).
    pub placing: bool,
    /// W-22: in the browser, the bytes the editor holds and the
    /// page's WebAssembly memory (it only grows), in MB; 0 on the desktop.
    pub memory_mb: (u64, u64),
    /// A preview is shown, smoothed like the zoomed-out picture (UX-46).
    pub preview_smoothed: bool,
    /// The preview is made and drawn on the graphics card (UX-319).
    pub preview_on_card: bool,
    /// Gallery thumbnails ready / total.
    pub gallery: (usize, usize),
    /// Looks thumbnails ready / total.
    pub looks: (usize, usize),
    /// The welcome's step, while it is open (UX-50).
    pub welcome: Option<usize>,
}

impl Observed {
    /// As JSON, for the web driver's `state()` (W-22).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "tabs": self.tabs.iter().map(|(n, w, h)| serde_json::json!({"name": n, "width": w, "height": h})).collect::<Vec<_>>(),
            "active": self.active,
            "history": self.history,
            "redo": self.redo,
            "operation": self.operation,
            "parameters": self.parameters.as_deref().and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok()),
            "busy": self.busy,
            "selection": self.selection.map(|(x, y, w, h)| serde_json::json!({"x": x, "y": y, "width": w, "height": h})),
            "dock_tab": self.dock_tab,
            "tool": self.tool,
            "assistant": self.assistant,
            "layers": self.layers,
            "layer_depths": self.layer_depths,
            "active_layer": self.active_layer,
            "message": self.message,
            "notice": self.notice,
            "zoom": self.zoom,
            "modified": self.modified,
            "text_preview": self.text_preview,
            "placing": self.placing,
            "memory_mb": {"held": self.memory_mb.0, "wasm": self.memory_mb.1, "peak": crate::mem::take_peak_mb()},
            "preview_smoothed": self.preview_smoothed,
            "preview_on_card": self.preview_on_card,
            "gallery": [self.gallery.0, self.gallery.1],
            "looks": [self.looks.0, self.looks.1],
            "welcome": self.welcome,
        })
    }
}

#[cfg(test)]
mod observed_json_tests {
    use super::Observed;

    #[test]
    fn the_state_as_json_names_its_fields() {
        let o = Observed {
            tabs: vec![("photo.jpg".into(), 640, 480)],
            busy: true,
            parameters: Some(r#"{"amount":30}"#.into()),
            selection: Some((1, 2, 3, 4)),
            ..Default::default()
        };
        let j = o.to_json();
        assert_eq!(j["tabs"][0]["name"], "photo.jpg");
        assert_eq!(j["tabs"][0]["width"], 640);
        assert_eq!(j["busy"], true);
        assert_eq!(j["parameters"]["amount"], 30);
        assert_eq!(j["selection"]["height"], 4);
        assert!(j["operation"].is_null());
        assert!(j.get("welcome").is_some());
    }
}

impl App {
    /// A snapshot of the state, for tests.
    #[doc(hidden)]
    pub fn observe(&self) -> Observed {
        let d = self.docs.get(self.active);
        Observed {
            welcome: self.onboarding.step(),
            tabs: self
                .docs
                .iter()
                .map(|d| (d.name.clone(), d.img.w, d.img.h))
                .collect(),
            active: self.active,
            history: d.map(|d| d.history()).unwrap_or_default(),
            redo: d.map(|d| d.redo_history()).unwrap_or_default(),
            operation: match &self.dialog {
                Some(Dialog::Op(cmd, _)) => Some(cmd.title().to_string()),
                Some(Dialog::Catalog(op, _)) => Some(op.title.to_string()),
                Some(Dialog::Adjust { op, .. }) => Some(format!("{} (adjustment layer)", op.title)),
                _ => None,
            },
            parameters: match &self.dialog {
                Some(Dialog::Catalog(_, p)) | Some(Dialog::Adjust { params: p, .. }) => {
                    Some(serde_json::Value::Object(p.clone()).to_string())
                }
                _ => None,
            },
            busy: self.job.is_some()
                || self.preview.computing.is_some()
                // AS-88: the picture model is working.
                || self.generative.as_ref().is_some_and(|g| g.busy())
                // A brush effect still being prepared paints nothing yet.
                || self.brush.as_ref().is_some_and(|b| b.preparing.is_some() || !b.deferred.is_empty())
                || {
                    #[cfg(not(target_arch = "wasm32"))]
                    let b = self.batch.as_ref().is_some_and(|d| d.busy())
                        || self.platforms.as_ref().is_some_and(|d| d.busy());
                    #[cfg(target_arch = "wasm32")]
                    let b = false;
                    b
                }
                || {
                #[cfg(not(target_arch = "wasm32"))]
                let b = self.assist.busy();
                #[cfg(target_arch = "wasm32")]
                let b = false;
                b
            },
            selection: d
                .and_then(|d| d.selection.as_ref())
                .map(|s| (s.bounds.x, s.bounds.y, s.bounds.w, s.bounds.h)),
            dock_tab: format!("{:?}", self.panel.tab),
            tool: self.tools.tool.name().to_string(),
            #[cfg(not(target_arch = "wasm32"))]
            assistant: self.assist.lines.iter().map(|l| format!("{l:?}")).collect(),
            // W-22: the browser's conversation too.
            #[cfg(target_arch = "wasm32")]
            assistant: self
                .web_assist
                .lines
                .iter()
                .map(|l| format!("{l:?}"))
                .collect(),
            layers: d
                .map(|d| d.stack.layers.iter().map(|l| l.name.clone()).collect())
                .unwrap_or_default(),
            layer_depths: d
                .map(|d| d.stack.layers.iter().map(|l| l.depth).collect())
                .unwrap_or_default(),
            bits: d.map_or(8, |d| d.stack.bits_mode().map_or(0, |b| b.count())),
            active_layer: d.map_or(0, |d| d.stack.active),
            message: self.message.clone(),
            notice: self.notice.as_ref().map(|(m, _)| m.clone()),
            zoom: d.map_or(1.0, |d| d.zoom),
            clipping: self.tools.clipping,
            view_center: d.and_then(|d| d.view_center).map(|p| (p.x, p.y)),
            modified: d.is_some_and(|d| d.modified),
            text_preview: self.text_preview.is_some(),
            placing: matches!(self.state, State::Place(_)),
            memory_mb: crate::mem::memory_mb(),
            preview_smoothed: self.preview.tex.is_some() && self.preview.linear,
            preview_on_card: self.preview.native.is_some(),
            gallery: self.gallery.progress(),
            looks: self.looks.progress(),
        }
    }

    /// Stops the brush from making squares ahead, for tests that count the
    /// squares a stroke touches.
    #[doc(hidden)]
    pub fn brush_prefetch_off_for_test(&mut self) {
        self.brush_no_prefetch = true;
        self.brush = None;
    }

    /// How many brush events are held back for squares being made (OM-16).
    #[doc(hidden)]
    pub fn brush_events_waiting_for_test(&self) -> usize {
        self.brush.as_ref().map_or(0, |b| b.deferred.len())
    }

    /// How many squares the worker still has to make for the brush.
    #[doc(hidden)]
    pub fn brush_squares_ahead_for_test(&self) -> usize {
        self.brush
            .as_ref()
            .and_then(|b| b.lazy.as_ref())
            .and_then(|l| l.ahead.as_ref())
            .map_or(0, |a| a.pending.len())
    }

    /// How many squares of a locally made brush effect (OM-14) are made.
    #[doc(hidden)]
    pub fn brush_squares_made_for_test(&self) -> usize {
        self.brush
            .as_ref()
            .and_then(|b| b.lazy.as_ref())
            .map_or(0, |l| l.done.iter().filter(|d| **d).count())
    }

    /// Opens an operation's panel by name, as an agent's show_panel does,
    /// for tests.
    #[doc(hidden)]
    pub fn open_operation_for_test(&mut self, name: &str) {
        if let Some(op) = catalog::find(name) {
            self.open_catalog(op);
        }
    }

    /// Shows the dock tab `n` (0 Operation, 1 Gallery, 2 Layers, 3 History,
    /// 4 Assistant), for tests.
    #[doc(hidden)]
    pub fn show_dock_tab_for_test(&mut self, n: usize) {
        use shell::DockTab::*;
        self.panel.tab = [Operation, Gallery, Layers, History, Assistant][n % 5];
        self.panel.visible = true;
    }

    /// UX-323: the active picture's HDR view, in stops, for tests.
    #[doc(hidden)]
    pub fn hdr_view_for_test(&self) -> Option<i8> {
        self.docs.get(self.active).map(|d| d.view_ev)
    }

    /// What the brush paints with, as its selector names it, for tests.
    #[doc(hidden)]
    pub fn brush_effect_for_test(&self) -> String {
        self.brush_effect_name()
    }

    /// The canvas pixel as drawn (all visible layers), for tests.
    #[doc(hidden)]
    pub fn shown_pixel_for_test(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        self.docs.get(self.active).map(|d| d.shown_pixel(x, y))
    }

    /// The preview banner's words, for tests.
    #[doc(hidden)]
    pub fn banner_for_test(&self) -> Option<String> {
        self.banner.clone()
    }

    /// The open operation's title.
    fn dialog_title(&self) -> String {
        match &self.dialog {
            Some(Dialog::Op(cmd, _)) => cmd.ui_title().to_string(),
            Some(Dialog::Catalog(op, _)) => catalog_ui::ui_title(op),
            _ => String::new(),
        }
    }

    /// Where the before/after divider is, when split, for tests.
    #[doc(hidden)]
    pub fn split_for_test(&self) -> Option<f32> {
        self.panel.split.then_some(self.panel.split_at)
    }

    /// The size of the second view's own texture (none while it shares the
    /// main view's), for tests.
    #[doc(hidden)]
    pub fn second_texture_size_for_test(&self) -> Option<[usize; 2]> {
        self.docs
            .get(self.active)
            .and_then(|d| d.second_texture_size())
    }

    /// The unedited picture shows instead of the preview (Hold to compare),
    /// for tests.
    #[doc(hidden)]
    pub fn comparing_for_test(&self) -> bool {
        self.panel.comparing
    }

    /// The finished preview is the quick one of a smaller copy, for tests.
    #[doc(hidden)]
    pub fn preview_is_quick_for_test(&self) -> bool {
        self.preview.proxy_of.is_some()
    }

    /// How many quick previews of a smaller copy have been shown, for
    /// tests.
    #[doc(hidden)]
    pub fn quick_previews_for_test(&self) -> usize {
        self.preview.quick_shown
    }

    /// New settings are waiting for the pointer to be let go before their
    /// preview is made, for tests.
    #[doc(hidden)]
    pub fn preview_held_for_test(&self) -> bool {
        self.preview.held
    }

    /// Says the last previews took this long (seconds), for tests.
    #[doc(hidden)]
    pub fn set_preview_took_for_test(&mut self, secs: f64) {
        self.preview.took = [secs; 2];
    }

    /// The size of the finished live preview, for tests.
    #[doc(hidden)]
    pub fn preview_size_for_test(&self) -> Option<(usize, usize)> {
        self.preview.img.as_ref().map(|i| (i.w, i.h))
    }

    /// A pixel of the finished live preview, for tests.
    #[doc(hidden)]
    pub fn preview_pixel_for_test(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        self.preview.img.as_ref().map(|i| i.get(x, y))
    }

    /// The live preview's texture size, for tests.
    #[doc(hidden)]
    pub fn preview_texture_size_for_test(&self) -> Option<[usize; 2]> {
        self.preview.tex.as_ref().map(|t| t.size())
    }

    /// A .cube file picked for Color lookup, for tests.
    #[doc(hidden)]
    pub fn load_cube_for_test(&mut self, name: &str, text: &str) {
        self.load_cube(name, text.as_bytes());
    }

    /// One setting of the open operation's panel, for tests (a choice in a
    /// pop-up cannot be clicked through the accessibility tree).
    #[doc(hidden)]
    pub fn set_dialog_param_for_test(&mut self, name: &str, value: serde_json::Value) {
        if let Some(Dialog::Catalog(_, params)) = &mut self.dialog {
            params.insert(name.into(), value);
        }
    }

    /// The window or tile size of the open older panel, for tests.
    #[doc(hidden)]
    pub fn set_dialog_size_for_test(&mut self, w: usize, h: usize) {
        if let Some(Dialog::Op(_, params)) = &mut self.dialog {
            params.filter = crate::ops::filters::FilterSize::new(w, h);
        }
    }

    /// Help › Welcome and setup, for tests.
    #[doc(hidden)]
    pub fn open_welcome_for_test(&mut self) {
        self.onboarding.show();
    }

    /// Help › About, for tests (a narrow window folds the menus).
    #[doc(hidden)]
    pub fn open_about_for_test(&mut self) {
        self.about = true;
    }

    /// Layer › Remove background, for tests (menus are hard to reach).
    #[doc(hidden)]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn remove_background_for_test(&mut self) {
        self.remove_background();
    }

    /// The current color (the toolbar's swatch).
    #[doc(hidden)]
    pub fn current_color_for_test(&self) -> crate::core::Rgb {
        self.tools.color
    }

    /// Offers a model's download, whether or not it is already here.
    #[doc(hidden)]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn offer_model_download_for_test(&mut self) {
        self.model_download = Some(ai_ui::ModelDownload::offer(&crate::ai::SUBJECT));
    }

    /// The on-device models count as not downloaded (`true`), or as they
    /// are (`false`).
    #[doc(hidden)]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn hide_models_for_test(&mut self, hide: bool) {
        self.models_hidden_for_test = hide;
    }

    /// The offered download finishes (as if the files had come): the offer
    /// closes and what waited for the model goes ahead.
    #[doc(hidden)]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn finish_model_download_for_test(&mut self) {
        self.models_hidden_for_test = false;
        if let Some(mut dl) = self.model_download.take() {
            let then = dl.then.take();
            self.after_download(dl.spec, then);
        }
    }

    /// Is a model download offered now?
    #[doc(hidden)]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn model_offered_for_test(&self) -> Option<&'static str> {
        self.model_download.as_ref().map(|d| d.spec.title)
    }

    #[doc(hidden)]
    /// UX-203: the brush's size, shape and angle, as its bar sets them.
    pub fn set_brush_for_test(&mut self, size: u32, square: bool, angle: f32) {
        self.tools.pen_size = size;
        self.tools.pen_user = true;
        self.tools.brush = if square {
            tools::Brush::Square
        } else {
            tools::Brush::Circle
        };
        self.tools.brush_angle = angle;
    }

    #[doc(hidden)]
    /// The assistant's provider, as the settings choose it (tests).
    pub fn set_provider_for_test(&mut self, id: &str) {
        self.tools.model.provider = id.into();
        self.tools.model.key.clear();
    }

    /// Whether the active layer is still a text layer (L-52 in tests).
    pub fn active_is_text_for_test(&self) -> bool {
        self.docs
            .get(self.active)
            .is_some_and(|d| d.stack.active_layer().text.is_some())
    }

    pub fn layer_command_for_test(&mut self, cmd: LayerCmd) {
        self.layer_cmd(cmd);
    }

    #[doc(hidden)]
    pub fn active_text_for_test(&self) -> Option<crate::text::TextSpec> {
        self.docs
            .get(self.active)?
            .stack
            .active_layer()
            .text
            .clone()
    }

    /// A pixel of the visible result (all layers).
    pub fn pixel(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        let d = self.docs.get(self.active)?;
        (x < d.img.w && y < d.img.h).then(|| d.composite().get(x, y))
    }

    /// A sample of the visible result at 16 bits (L-113).
    pub fn pixel16(&self, x: usize, y: usize) -> Option<[u16; 3]> {
        let d = self.docs.get(self.active)?;
        if x >= d.stack.w || y >= d.stack.h {
            return None;
        }
        let (v, _) = d.current_stack().composite_16(true);
        Some(v[y * d.stack.w + x])
    }
}

/// The feedback mail: to support@example.com, with the version and system
/// filled in (UX-30).
pub fn feedback_url() -> String {
    let body = format!(
        "\n\n---\nPixtorium {} ({}, {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        if cfg!(target_arch = "wasm32") {
            "web"
        } else {
            "desktop"
        }
    );
    let enc = |s: &str| {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect::<String>()
    };
    format!(
        "mailto:support@example.com?subject={}&body={}",
        enc("Pixtorium feedback"),
        enc(&body)
    )
}

/// A restart in software drawing says why (UX-13), for a while.
/// A problem on its way off the screen (UX-318).
struct Toast {
    text: String,
    since: f64,
    closed: bool,
}

fn pixtorium_note() -> Option<(String, f64)> {
    crate::recovery::restart_note().map(|n| (n, 40.0))
}

/// The picture on the clipboard, if there is one of a size we take.
#[cfg(not(target_arch = "wasm32"))]
/// The clipboard's picture and its coverage (UX-75).
fn clipboard_image() -> Option<(Image, Mask)> {
    let im = arboard::Clipboard::new()
        .and_then(|mut c| c.get_image())
        .ok()?;
    let (w, h) = (im.width, im.height);
    if !(w > 0 && h > 0 && im.bytes.len() >= w * h * 4 && w.saturating_mul(h) <= MAX_PIXELS) {
        return None;
    }
    let px = &im.bytes.as_chunks::<4>().0[..w * h];
    Some((
        Image {
            w,
            h,
            px: px.iter().map(|c| [c[0], c[1], c[2]]).collect(),
        },
        Mask {
            w,
            h,
            data: px.iter().map(|c| c[3]).collect(),
        },
    ))
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // LC-12, LC-13: the language's font, after a change of language.
        if let Some(problem) = crate::fonts::sync(&ctx) {
            self.message = Some(problem.to_string());
        }
        self.popup_was_open = ctx.any_popup_open();
        if !self.phone_checked {
            self.phone_checked = true;
            if ctx.content_rect().width() < 700.0 {
                self.panel.visible = false;
            }
        }
        // Debug builds can rehearse the GPU running out of memory
        // (docs/requirements/usability.md, UX-13).
        #[cfg(debug_assertions)]
        if std::env::var_os("PIXTORIUM_TEST_GPU_PANIC").is_some()
            && !crate::recovery::software_requested()
            && ctx.input(|i| i.time) > 4.0
        {
            panic!("Failed to create staging buffer for index data (rehearsal)");
        }
        #[cfg(target_arch = "wasm32")]
        if platform::fit_canvas() {
            ctx.request_repaint();
        }
        // Applied every frame: on the web the preference set at start-up
        // doesn't stick.
        if ctx.options(|o| o.theme_preference) != self.tools.theme {
            ctx.set_theme(self.tools.theme);
        }
        // The brush follows the image's size until the user picks one.
        if !self.tools.pen_user
            && let Some(d) = self.docs.get(self.active)
        {
            self.tools.pen_size = tools::suggested_pen(d.img.w, d.img.h);
        }
        if !self.tools.heal_user
            && let Some(d) = self.docs.get(self.active)
        {
            self.tools.heal_size = tools::suggested_heal(d.img.w, d.img.h);
        }
        self.poll_job(&ctx);
        self.fill_corners_after(&ctx);
        self.poll_export(&ctx);
        self.poll_macro(&ctx);
        // W-26: the page's elements follow the last frame's widgets.
        #[cfg(target_arch = "wasm32")]
        if let Some((m, d)) = &mut self.a11y {
            m.sync(d, &ctx);
        }
        // A test's tool calls go where the browser assistant's do.
        #[cfg(target_arch = "wasm32")]
        if let Some(d) = &self.driver {
            let calls = d.take_calls();
            self.web_queue.extend(calls);
        }
        #[cfg(target_arch = "wasm32")]
        self.poll_web_assist(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.assist.poll();
            self.poll_agent(&ctx);
            if let Some(d) = &self.driver {
                let o = self.observe();
                d.set_state(format!("{o:#?}"), o.busy);
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(d) = &self.driver {
            let o = self.observe();
            d.set_state(o.to_json().to_string(), o.busy);
        }
        self.ensure_brush();
        self.poll_brush(&ctx);
        // W-24: a large message to or from a worker is copied a part per
        // frame.
        #[cfg(target_arch = "wasm32")]
        {
            worker::pump();
            if worker::copying() {
                ctx.request_repaint();
            }
        }
        self.shortcuts(&ctx);
        self.update_preview(&ctx);

        let title = match self.docs.get(self.active) {
            Some(d) => format!("Pixtorium — {}", d.title()),
            None => "Pixtorium".into(),
        };
        // UX-130: only when it changes. A viewport command asks for a repaint,
        // so sending it every frame made every frame ask for the next: the app
        // never went idle (650% CPU of software drawing, a busy GPU).
        if let Some(t) = title_change(self.window_title.as_deref(), &title) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(t.clone()));
            self.window_title = Some(t);
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        if !self.docs.is_empty() {
            egui::Panel::top("options").show(ui, |ui| {
                // UX-193: a bar wider than the window (a phone in
                // landscape, the Brush's many settings) scrolls sideways
                // rather than running off the screen.
                let swipe = self.bar_swipe_frame(ui.ctx());
                let mut area = egui::ScrollArea::horizontal()
                    .id_salt("options-bar")
                    .auto_shrink([false, true]);
                if let Some(x) = swipe {
                    area = area.horizontal_scroll_offset(x);
                }
                let out = area.show(ui, |ui| {
                    if swipe.is_some() {
                        // UX-257: while a finger swipes the bar, its
                        // controls under the finger do not take the swipe
                        // (and look as they did).
                        ui.visuals_mut().disabled_alpha = 1.0;
                        ui.disable();
                    }
                    ui.add_space(3.0);
                    self.options_bar(ui);
                    ui.add_space(3.0);
                });
                self.bar = (
                    out.inner_rect,
                    out.state.offset.x,
                    out.content_size.x > out.inner_rect.width() + 1.0,
                );
            });
        }
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        #[cfg(not(target_arch = "wasm32"))]
        egui::Panel::bottom("prompt").show(ui, |ui| {
            ui.add_space(4.0);
            self.prompt_bar(ui);
            ui.add_space(4.0);
        });
        #[cfg(target_arch = "wasm32")]
        egui::Panel::bottom("prompt").show(ui, |ui| {
            ui.add_space(4.0);
            self.web_prompt_bar(ui);
            ui.add_space(4.0);
        });
        if self.show_toolbox {
            // UX-199: wide enough for the tool buttons (41 points from an
            // 8-point margin) and, in a short window, their scroll bar.
            egui::Panel::left("toolbox")
                .resizable(false)
                .exact_size(TOOLBOX_WIDTH)
                .show(ui, |ui| self.left_toolbar(ui));
        }
        // A newly opened operation shows its panel, whatever tab was up
        // (docs/requirements/usability.md, UX-8).
        let open_op = match &self.dialog {
            Some(Dialog::Op(c, _)) => Some(c.title().to_string()),
            Some(Dialog::Catalog(op, _)) | Some(Dialog::Adjust { op, .. }) => {
                Some(op.title.to_string())
            }
            _ => None,
        };
        if open_op != self.shown_op {
            if open_op.is_some() {
                self.panel.visible = true;
                self.panel.tab = shell::DockTab::Operation;
                // UX-76: the Text tool's "click where the text
                // starts" contradicts an open operation; the selection
                // tool, which operations work with, takes over.
                if self.tools.tool == Tool::Text {
                    self.tools.tool = Tool::Rect;
                }
            }
            self.shown_op = open_op;
        }
        // With no image, the panel still shows a command that makes one
        // (File › New).
        let imageless = matches!(&self.dialog, Some(Dialog::Op(c, _)) if !c.needs_image());
        if imageless {
            self.panel.visible = true;
            self.panel.tab = shell::DockTab::Operation;
        }
        if self.panel.visible && (!self.docs.is_empty() || imageless) {
            if ctx.content_rect().width() < 700.0 {
                // A phone: the panel is a sheet under the picture, not a
                // column beside it (UX-39).
                let h = ctx.content_rect().height();
                // UX-313: with an operation open the sheet starts taller, so
                // its first control is in view; the picture above keeps
                // enough room for the preview. (Its own id: a sheet the
                // person resized keeps its size apart from this one.)
                let op_open = self.dialog.is_some() && self.panel.tab == shell::DockTab::Operation;
                egui::Panel::bottom(if op_open {
                    "dock-sheet-op"
                } else {
                    "dock-sheet"
                })
                .resizable(true)
                .default_size(h * if op_open { 0.62 } else { 0.45 })
                .size_range(140.0..=h * 0.7)
                .show(ui, |ui| self.dock(ui));
            } else {
                egui::Panel::right("dock")
                    .resizable(true)
                    .default_size(320.0)
                    .size_range(260.0..=shell::DOCK_MAX_WIDTH)
                    .show(ui, |ui| self.dock(ui));
            }
        }
        if self.split.is_some() && !self.docs.is_empty() {
            egui::Panel::right("second-view")
                .resizable(true)
                .default_size(360.0)
                .show(ui, |ui| self.second_view(ui));
        }
        let central = egui::CentralPanel::default().show(ui, |ui| {
            if self.docs.is_empty() {
                self.welcome(ui);
                return;
            }
            self.tabs(ui);
            ui.separator();
            let mode = match &self.state {
                // Warp and Rubber, open in the panel, are edited on the picture.
                State::Idle if self.drag_op().is_some() => Mode::Drags,
                // no crop frame over an operation's preview; the
                // canvas takes no crop drags until the panel closes.
                State::Idle if self.tools.tool == Tool::Crop && self.dialog.is_some() => {
                    Mode::Tool(Tool::Crop)
                }
                State::Idle if self.tools.tool == Tool::Crop => match self.crop_box() {
                    Some(b) => Mode::Crop(b),
                    None => Mode::Tool(Tool::Rect),
                },
                State::Idle => Mode::Tool(self.tools.tool),
                State::Rubber { roi, from, to, .. } => Mode::Rubber {
                    roi: egui::Rect::from_min_size(
                        pos2(roi.x as f32, roi.y as f32),
                        vec2(roi.w as f32, roi.h as f32),
                    ),
                    from: *from,
                    to: *to,
                },
                State::Place(pl) => Mode::Place {
                    rect: pl.rect,
                    tex: pl.tex.id(),
                    orig: vec2(pl.frag.img.w as f32, pl.frag.img.h as f32),
                },
            };
            // The preview shows only while its panel is in front.
            let previewing = match &self.dialog {
                // Nothing to preview until there is a pattern.
                Some(Dialog::Op(
                    Cmd::PatternTiled | Cmd::PatternScaled | Cmd::PatternFitted,
                    p,
                )) => p.pattern.is_some(),
                Some(Dialog::Op(..)) => true,
                Some(Dialog::Catalog(op, _)) => previews(op),
                _ => false,
            } && self.show_preview
                && self.panel.visible
                && self.panel.tab == shell::DockTab::Operation
                && !self.panel.comparing;
            let display_size = self
                .preview
                .proxy_of
                .or_else(|| self.preview.img.as_ref().map(|i| (i.w, i.h)))
                .or_else(|| {
                    self.preview
                        .native
                        .and_then(|_| self.docs.get(self.active).map(|d| (d.img.w, d.img.h)))
                });
            let display = if previewing {
                self.preview
                    .native
                    .or_else(|| self.preview.tex.as_ref().map(|t| t.id()))
            } else if matches!(&self.dialog, Some(Dialog::TextLayer(e)) if !e.as_selection) {
                self.text_preview.as_ref().map(|(_, t)| t.id())
            } else {
                None
            };
            // A preview taking a moment says so on the picture, from the
            // start (UX-62).
            let updating = previewing
                && self.preview.computing.is_some()
                && ui.input(|i| i.time) - self.preview.started > 0.4;
            self.banner = None;
            // UX-377: the words name the button the panel has.
            let panel_words = if self.panel_for_brush {
                tr("Use for brush or Cancel in the panel")
            } else {
                tr("Apply or Cancel in the panel")
            };
            if display.is_some() || updating {
                let (title, how) = match &self.dialog {
                    _ if updating => (self.dialog_title(), tr("updating…")),
                    Some(Dialog::Op(cmd, _)) => (cmd.ui_title().to_string(), panel_words),
                    Some(Dialog::Catalog(op, _)) => (catalog_ui::ui_title(op), panel_words),
                    Some(Dialog::TextLayer(_)) => {
                        (tr("Text").to_string(), tr("OK or Cancel in the window"))
                    }
                    _ => (String::new(), tr("Apply or Cancel")),
                };
                shell::preview_banner(ui, &title, how, updating);
                self.banner = Some(format!("{title} — {how}"));
            }
            // M-9: a transform's drag on a big picture, shown quick.
            let quick = self
                .transform
                .as_ref()
                .filter(|s| s.behind && self.docs.get(self.active).is_some_and(|d| d.id == s.doc))
                .and_then(|s| s.quick.as_ref()?.tex.as_ref())
                .map(|t| t.id());
            let (display, display_size) = match (display, quick) {
                (None, Some(t)) => (
                    Some(t),
                    self.docs.get(self.active).map(|d| (d.img.w, d.img.h)),
                ),
                _ => (display, display_size),
            };
            // UX-324: on an HDR screen, the picture's light.
            let hdr = match (&mut self.hdr, display, self.docs.get_mut(self.active)) {
                (Some(h), None, Some(d)) => {
                    // The ordinary texture is kept up to date too.
                    d.texture(&ctx);
                    let max_side = ctx.input(|i| i.max_texture_side);
                    let busy = ctx.input(|i| i.pointer.any_down());
                    h.texture(d, max_side, busy)
                        .map(|t| (t, (d.img.w, d.img.h)))
                }
                _ => None,
            };
            if let Some(h) = &mut self.hdr {
                let open: Vec<u64> = self.docs.iter().map(|d| d.id).collect();
                h.keep_only(&open);
            }
            let (display, display_size) = match hdr {
                Some((t, size)) => (Some(t), Some(size)),
                None => (display, display_size),
            };
            let clipping = self.clipping_texture(&ctx, previewing);
            let (arrows, nodes) = self.drag_overlay();
            let outline = match (&self.dialog, self.drag_op()) {
                (Some(Dialog::Catalog(op, params)), Some(_)) => drags::outline(op.name, params),
                _ => Vec::new(),
            };
            let path_op = self.drag_op().is_some_and(|op| drags::takes_path(op.name));
            let layer_bounds = self.move_bounds();
            let frame = self.frame_view();
            let ruler = self.ruler_line();
            let tools = &self.tools;
            let it = &mut self.interaction;
            let events = match self.docs.get_mut(self.active) {
                Some(d) => {
                    let selection = d.selection.take();
                    let ev = canvas::canvas(
                        ui,
                        d,
                        it,
                        mode,
                        tools,
                        View {
                            selection: selection.as_ref(),
                            display,
                            display_size,
                            split: (previewing && display.is_some() && self.panel.split)
                                .then_some(self.panel.split_at),
                            arrows: &arrows,
                            nodes: &nodes,
                            outline: &outline,
                            path_op,
                            layer_bounds,
                            frame,
                            ruler,
                            popup: self.popup_last,
                            clipping,
                        },
                    );
                    d.selection = selection;
                    ev
                }
                None => Vec::new(),
            };
            self.handle_canvas(events);
            if let Some(cmd) = self.tap_cmd.take() {
                self.invoke(cmd, ui.ctx());
            }
        });
        self.show_toast(ui.ctx(), central.response.rect);
        self.dialogs(&ctx);
        self.delete_group_prompt_ui(&ctx);
        self.macro_name_ui(&ctx);
        self.closing_dialog(&ctx);
        self.shortcuts_window(&ctx);
        self.onboarding_window(&ctx);
        self.command_palette(&ctx);
        if self.job.is_none() {
            self.save_settings_if_changed();
        }
        self.session_frame(&ctx);
        fit_interface(&ctx);
        // For the next frame's canvas: a press then only closes the menu.
        self.popup_last = ctx.any_popup_open() || egui::Popup::is_any_open(&ctx);
    }

    /// The toolkit asks every thirty seconds and on closing the window:
    /// the session is kept on a thread of its own (ST-7: keeping a
    /// 102-megapixel RAW here held the window for 48 s, and again at each
    /// ask); closing the window waits for it in `on_exit`.
    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        self.keep_session_with(false);
    }

    fn on_exit(&mut self) {
        self.keep_session();
    }
}

/// UX-164: the largest interface size the window can hold: the
/// window (in points at 100 %) at least 640 × 480 points at that size;
/// never below 100 % (a phone stays at 100 %), never above 300 %.
pub fn interface_zoom_max(window_at_100: egui::Vec2) -> f32 {
    (window_at_100.x / 640.0)
        .min(window_at_100.y / 480.0)
        .clamp(1.0, 3.0)
}

/// UX-164: the window in points at 100 % interface size.
fn window_at_100(ctx: &egui::Context) -> egui::Vec2 {
    ctx.content_rect().size() * ctx.zoom_factor()
}

/// UX-164: one step larger (1), smaller (-1), or back to 100 % (0),
/// within what the window holds.
pub(crate) fn change_interface(ctx: &egui::Context, step: i8) {
    let z = ctx.zoom_factor();
    let max = interface_zoom_max(window_at_100(ctx));
    let next = match step {
        0 => 1.0,
        s if s > 0 => (z + 0.1).min(max),
        _ => (z - 0.1).max(0.5),
    };
    ctx.set_zoom_factor(next);
}

/// UX-164: a shrunken window brings the interface size down to what
/// it holds.
fn fit_interface(ctx: &egui::Context) {
    let max = interface_zoom_max(window_at_100(ctx));
    if ctx.zoom_factor() > max + 1e-3 {
        ctx.set_zoom_factor(max);
    }
}

#[cfg(test)]
mod interface_tests {
    use super::*;

    /// UX-164: the size stops where the window would be smaller than
    /// 640 × 480 points; at least 100 %, at most 300 %.
    #[test]
    fn the_interface_fits_the_window() {
        assert!((interface_zoom_max(egui::vec2(832.0, 545.0)) - 1.135).abs() < 0.01);
        assert_eq!(interface_zoom_max(egui::vec2(1920.0, 1080.0)), 2.25);
        assert_eq!(interface_zoom_max(egui::vec2(390.0, 844.0)), 1.0, "a phone");
        assert_eq!(interface_zoom_max(egui::vec2(5000.0, 4000.0)), 3.0);
    }

    /// UX-428: a picture seen smaller than it is previews first on a copy
    /// about the size it is seen at.
    #[test]
    fn a_quick_preview_is_the_size_the_picture_is_seen_at() {
        // A 1.5-megapixel photo seen 700 pixels across.
        assert_eq!(quick_side(1500, 1000, 700.0, false), Some(768));
        // Seen tiny: not below the smallest copy.
        assert_eq!(quick_side(3000, 2000, 100.0, false), Some(512));
        // A large picture: never above the largest.
        assert_eq!(quick_side(8000, 6000, 3000.0, false), Some(PROXY_SIDE));
        // Seen nearly at full size, or a small picture: full size at once.
        assert_eq!(quick_side(1500, 1000, 1400.0, false), None);
        assert_eq!(quick_side(1000, 1000, 300.0, false), None);
        assert_eq!(quick_side(120, 80, 40.0, false), None);
        assert_eq!(quick_side(3000, 2000, f32::NAN, false), None);
        // UX-430: a slow effect seen at full size: a copy half the size first.
        assert_eq!(quick_side(1500, 1000, 1500.0, true), Some(768));
        assert_eq!(quick_side(2000, 1500, 2000.0, true), Some(1024));
        // Zoomed in on a large one: never above the largest copy.
        assert_eq!(quick_side(3000, 2000, 6000.0, true), Some(PROXY_SIDE));
        // Seen small, slow or not: the size it is seen at.
        assert_eq!(quick_side(1500, 1000, 700.0, true), Some(768));
        // Too small a picture for it to be worth it.
        assert_eq!(quick_side(1000, 1000, 1000.0, true), None);
    }
}

/// UX-18: why the files in `failed` (name, empty) could not be
/// opened, in plain words; `detail` is the last one's error.
pub fn open_failure(failed: &[(String, bool)], detail: &str) -> String {
    let Some((name, empty)) = failed.last() else {
        return String::new();
    };
    let low = detail.to_ascii_lowercase();
    if detail.contains(crate::formats::NOT_A_FILE) || detail.contains(crate::formats::FILE_TOO_BIG)
    {
        // F-16.
        tr_args(
            "Can't open {name}: {detail}.",
            &[("name", name), ("detail", &shown(detail))],
        )
    } else if detail.contains("too large") {
        tr_args(
            "Can't open {name}: it is bigger than {mp} megapixels, the most Pixtorium can edit.",
            &[
                ("name", name),
                ("mp", &(crate::core::MAX_PIXELS / 1_000_000)),
            ],
        )
    } else if detail.contains(crate::formats::NOT_YET) {
        // F-2: a known format we cannot open yet: say which, and what to do.
        tr_args(
            "Can't open {name}: {detail}",
            &[("name", name), ("detail", &shown(detail))],
        )
    } else if failed.len() == 1 && detail.contains("HEIC picture") {
        tr_args(
            "Can't open {name}: it is a HEIC picture, but damaged or cut short.",
            &[("name", name)],
        )
    } else if failed.len() == 1 && detail.contains("AVIF picture") {
        tr_args(
            "Can't open {name}: it is an AVIF picture, but damaged or cut short.",
            &[("name", name)],
        )
    } else if failed.len() == 1 && (low.contains("no such file") || low.contains("cannot find the"))
    {
        // #565.
        tr_args(
            "Can't open {name}: the file is not there (any more).",
            &[("name", name)],
        )
    } else if failed.len() == 1
        && (low.contains("permission denied") || low.contains("access is denied"))
    {
        tr_args(
            "Can't open {name}: you don't have permission to read it.",
            &[("name", name)],
        )
    } else if failed.len() == 1 && *empty {
        tr_args("Can't open {name}: the file is empty.", &[("name", name)])
    } else if failed.len() == 1 {
        tr_args(
            "Can't open {name}: it isn't a picture Pixtorium can read, or it is damaged.",
            &[("name", name)],
        )
    } else {
        let list = failed
            .iter()
            .map(|(n, e)| {
                if *e {
                    tr_args("{name} (empty)", &[("name", n)])
                } else {
                    n.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        tr_args(
            "Can't open {list}: not pictures Pixtorium can read, or damaged.",
            &[("list", &list)],
        )
    }
}

#[cfg(test)]
mod open_failure_tests {
    use super::*;

    /// UX-18: one file in the singular, no decoder text; several
    /// listed.
    #[test]
    fn open_failures_read_plainly() {
        let one = |n: &str, e| vec![(n.to_string(), e)];
        assert_eq!(
            open_failure(&one("zero.jpg", true), ""),
            "Can't open zero.jpg: the file is empty."
        );
        let bad = open_failure(
            &one("x.jpg", false),
            "Format error decoding Jpeg: Illegal start bytes:6865",
        );
        assert_eq!(
            bad,
            "Can't open x.jpg: it isn't a picture Pixtorium can read, or it is damaged."
        );
        // #565: the real reason when the system gave one.
        assert_eq!(
            open_failure(
                &one("gone.png", false),
                "No such file or directory (os error 2)"
            ),
            "Can't open gone.png: the file is not there (any more)."
        );
        assert_eq!(
            open_failure(&one("locked.png", false), "Permission denied (os error 13)"),
            "Can't open locked.png: you don't have permission to read it."
        );
        let two = vec![("zero.jpg".to_string(), true), ("x.jpg".to_string(), false)];
        assert_eq!(
            open_failure(&two, ""),
            "Can't open zero.jpg (empty), x.jpg: not pictures Pixtorium can read, or damaged."
        );
    }
}

/// UX-194: why `name` could not be saved, in plain words with the
/// way out (as UX-18 does for opening), not the system's own text.
pub fn save_problem(name: &str, e: &str) -> String {
    let low = e.to_ascii_lowercase();
    let why = if low.contains("permission denied")
        || low.contains("read-only")
        || low.contains("access is denied")
    {
        tr("the file or its folder is read-only. Use File › Save As… to save it elsewhere.")
            .to_string()
    } else if low.contains("no space") || low.contains("disk full") || low.contains("quota") {
        tr("the disk is full. Free some space, or use File › Save As… to save it elsewhere.")
            .to_string()
    } else if low.contains("no such file") || low.contains("cannot find the path") {
        tr("its folder is no longer there. Use File › Save As… to choose another.").to_string()
    } else {
        // The system's words without its error number.
        let plain = match e.find(" (os error") {
            Some(k) => &e[..k],
            None => e,
        };
        tr_args("{plain}.", &[("plain", &shown(plain))])
    };
    tr_args(
        "Can't save {name}: {why}",
        &[("name", &name), ("why", &why)],
    )
}

#[cfg(test)]
mod save_problem_tests {
    use super::*;

    /// UX-194: the common causes in words, with the file named.
    #[test]
    fn save_failures_are_explained() {
        assert_eq!(
            save_problem("a.png", "Permission denied (os error 13)"),
            "Can't save a.png: the file or its folder is read-only. Use File › Save As… to save it elsewhere."
        );
        assert!(
            save_problem("a.png", "No space left on device (os error 28)")
                .contains("the disk is full")
        );
        assert!(
            save_problem("a.png", "No such file or directory (os error 2)")
                .contains("folder is no longer there")
        );
        assert_eq!(
            save_problem("a.png", "Broken pipe (os error 32)"),
            "Can't save a.png: Broken pipe."
        );
    }
}

/// UX-424: operations whose settings are measured on one picture (a new
/// size, a frame, corners, an angle found in it): their panels open at the
/// defaults each time.
const FOR_ONE_PICTURE: &[&str] = &[
    "canvas_size",
    "resize",
    "crop",
    "perspective",
    "straighten",
    "scan_document",
];

/// UX-423: what a person does first, where an operation failed for want of
/// something marked on the picture: its own error names parameters, which
/// is for an agent.
pub fn first_do(op: &str, e: &str) -> Option<&'static str> {
    let e = e.trim();
    Some(match op {
        "heal" if e.starts_with("spots:") => {
            n_("Click each spot on the picture first, or paint over it.")
        }
        "control_points" if e.starts_with("spots:") => {
            n_("Click on the picture first, where it should be adjusted.")
        }
        "perspective" if e.starts_with("corners:") => {
            n_("Give the four corners first, clockwise from the top left.")
        }
        "stroke" if e.contains("make a selection first") => {
            n_("Make a selection first: the line is drawn along its edge.")
        }
        "remove_object" if e.contains("select what to remove first") => {
            n_("Select what to remove first.")
        }
        _ => return None,
    })
}

/// Why `op` failed, in a person's words.
pub fn said_for(op: &str, e: &str) -> String {
    first_do(op, e).map_or_else(|| shown(e), |s| tr(s).to_string())
}

/// UX-190: why a panel shows no preview: the operation's own
/// sentence when it is written for people, else a plain fallback (an
/// agent-style "points: give 2 to 2 points" is not).
pub fn preview_problem(e: &str) -> String {
    let e = e.trim();
    let for_people = e.chars().next().is_some_and(char::is_uppercase)
        && !e.split_whitespace().next().unwrap_or("").ends_with(':');
    if for_people {
        shown(e)
    } else {
        tr("The preview could not be made; Apply may say why.").into()
    }
}

#[cfg(test)]
mod preview_problem_tests {
    use super::*;

    /// UX-190: a reason written for people is shown as it is.
    #[test]
    fn a_failed_preview_says_why() {
        let e = "Remove reel scratches needs an area at least 64 pixels each way.";
        assert_eq!(preview_problem(e), e);
        let generic = "The preview could not be made; Apply may say why.";
        assert_eq!(
            preview_problem("points: give 2 to 2 points, got 0"),
            generic
        );
        assert_eq!(preview_problem(""), generic);
    }

    /// UX-423: an operation that lacks something marked on the picture
    /// says what to do first, not which parameter to give; each sentence
    /// answers the error the operation really gives.
    #[test]
    fn a_missing_mark_is_asked_for_in_a_persons_words() {
        use crate::engine::catalog;
        let img = Image::new(64, 64, [90, 120, 150]);
        for name in [
            "heal",
            "control_points",
            "perspective",
            "stroke",
            "remove_object",
        ] {
            let op = catalog::find(name).unwrap();
            let e = catalog::run(
                op,
                &serde_json::Map::new(),
                &img,
                None,
                &catalog::Images::new(),
            )
            .expect_err(name);
            let said = said_for(name, &e);
            assert!(first_do(name, &e).is_some(), "{name}: {e}");
            assert!(
                !said.contains('[') && !said.starts_with(name),
                "{name}: {said}"
            );
            assert!(said.ends_with('.'), "{said}");
        }
        // Another failure of the same operation is said as it is.
        assert_eq!(
            said_for("heal", "No room for the edit."),
            "No room for the edit."
        );
        assert_eq!(first_do("blur", "spots: give 1 to 200 points"), None);
    }
}

/// UX-133: how long until the agent activity label needs its next frame:
/// while it is recent, every half second or when it fades; never once faded.
/// What a live preview of the active layer's new pixels shows: the whole
/// picture with them, transparent parts over the checkerboard as the
/// canvas draws them. `None` when the preview shows as it is (one opaque
/// layer, or a preview of another size).
fn preview_composite(stack: &crate::engine::layers::Stack, img: &Image) -> Option<Image> {
    ((img.w, img.h) == (stack.w, stack.h) && (stack.layers.len() > 1 || !stack.is_simple()))
        .then(|| stack.display(Some(img)))
}

#[cfg(test)]
mod preview_composite_tests {
    use super::*;

    /// A transparent part of a one-layer picture previews over the
    /// checkerboard, not as the white its pixels hold.
    #[test]
    fn transparency_shows_in_the_preview() {
        let mut stack = crate::engine::layers::Stack::new(Image::new(16, 16, [255, 255, 255]));
        if let crate::engine::layers::Content::Pixels { alpha, .. } = &mut stack.layers[0].content {
            alpha.data.fill(0);
        }
        let preview = Image::new(16, 16, [255, 255, 255]);
        let shown = preview_composite(&stack, &preview).expect("composited");
        // The checkerboard's darker squares.
        assert_eq!(shown.get(0, 0), [204, 204, 204]);
        assert_eq!(shown.get(8, 0), [255, 255, 255]);
        // An opaque picture's preview shows as it is.
        let opaque = crate::engine::layers::Stack::new(Image::new(16, 16, [0, 0, 0]));
        assert!(preview_composite(&opaque, &preview).is_none());
    }
}

pub fn agent_repaint_after(activity: Option<&(String, f64)>, now: f64) -> Option<f64> {
    let (_, at) = activity?;
    let left = AGENT_LABEL_SECS - (now - at);
    (left > 0.0).then(|| left.min(0.5))
}

/// How long the "Agent: …" label shows after an agent's last action.
pub const AGENT_LABEL_SECS: f64 = 4.0;

/// UX-130: the window title to send, if it differs from the one sent last.
pub fn title_change(sent: Option<&str>, now: &str) -> Option<String> {
    (sent != Some(now)).then(|| now.to_string())
}

/// UX-118: nudges this close together are one step.
const NUDGE_RUN_SECS: f64 = 1.5;

/// UX-126: the width the status bar's right side keeps, in points.
pub fn status_reserved(wide: bool) -> f32 {
    if wide { 400.0 } else { 56.0 }
}

/// UX-112: whether the status bar has room for the size and the pixel under
/// the pointer beside its hint (on a phone only the zoom is shown).
pub fn status_is_wide(width: f32) -> bool {
    width >= 700.0
}

#[cfg(test)]
mod feedback_tests {
    #[test]
    fn feedback_goes_to_support_with_the_version() {
        let u = super::feedback_url();
        assert!(
            u.starts_with("mailto:support@example.com?subject=Pixtorium%20feedback&body="),
            "{u}"
        );
        assert!(u.contains(env!("CARGO_PKG_VERSION")));
        assert!(!u.contains(' ') && !u.contains('\n'));
    }
}

/// UX-167: a gradient's stops into the Gradient map's parameters.
fn set_gradient(
    params: &mut serde_json::Map<String, serde_json::Value>,
    g: &formats::presets::PresetGradient,
) {
    params.insert("stops".into(), serde_json::json!(g.stops));
}

#[cfg(test)]
mod classic_task_tests {
    use super::*;

    /// W-24: a classic command sent as a task (through its bytes)
    /// gives the pixels and the random state it gives here, with a
    /// selection and without.
    #[test]
    fn classic_commands_cross_and_run_the_same() {
        register_classic();
        let mut src = Image::new(48, 32, [0; 3]);
        for (i, p) in src.px.iter_mut().enumerate() {
            *p = [(i * 7) as u8, (i * 3) as u8, (i / 5) as u8];
        }
        let mut part = Mask::empty(48, 32);
        for y in 8..24 {
            for x in 10..40 {
                part.set(x, y, 255);
            }
        }
        let selection = Selection::new(part.clone(), AreaKind::Rect, false);
        for (selected, chosen_sel) in [
            (Mask::full(48, 32), None),
            (part.clone(), selection.map(|s| (s, sel::Edge::Sharp))),
        ] {
            let chosen = Chosen {
                selected: selected.clone(),
                scope: if chosen_sel.is_some() {
                    Scope::Selection { elliptic: false }
                } else {
                    Scope::Whole
                },
                selection: chosen_sel,
            };
            for cmd in [
                Cmd::Mosaic,
                Cmd::Scatter,
                Cmd::Deformations,
                Cmd::Minimum,
                Cmd::FillFluctuated,
                Cmd::RgbTv,
            ] {
                let params = OpParams::default();
                let mut rng = LcgRand::from_state(77);
                let here = compute(cmd, &params, &src, &chosen, None, &mut rng, Mix::default());
                let weights = chosen.selection.as_ref().map(|(s, e)| {
                    let w = s.weights(*e);
                    Mask {
                        w: w.w,
                        h: w.h,
                        data: w.data,
                    }
                });
                let input = crate::engine::work::Input {
                    task: crate::engine::work::Task::Classic {
                        cmd: format!("{cmd:?}"),
                        params: apply::params_to_json(&params),
                        scope: apply::scope_to_json(chosen.scope),
                        mix: Mix::default(),
                        rng: 77,
                    },
                    img: src.clone(),
                    alpha: weights,
                    sel: Some(chosen.selected.clone()),
                    images: catalog::Images::new(),
                    stack: None,
                };
                let bytes = crate::engine::work::encode_input(&input);
                let back = crate::engine::work::decode_input(&bytes).unwrap();
                let out = crate::engine::work::run(back).unwrap();
                let out = crate::engine::work::decode_output(&crate::engine::work::encode_output(
                    &Ok(out),
                ))
                .unwrap();
                let crate::engine::work::Output::Classic(img, state) = out else {
                    panic!("{cmd:?}: not a classic result")
                };
                assert_eq!(img, here, "{cmd:?}");
                assert_eq!(state, rng.state(), "{cmd:?}: the random state");
            }
        }
    }
}

#[cfg(test)]
mod preview_region_tests {
    use super::*;

    /// OM-15: Denoise previews on a square around the middle of the view,
    /// kept inside the picture, and on the whole picture when that is small.
    #[test]
    fn denoise_previews_on_a_square_around_the_view() {
        let op = catalog::find("denoise").unwrap();
        assert!(
            preview_region(
                catalog::find("jpeg_ai").unwrap(),
                (2000.0, 1500.0),
                4000,
                3000
            )
            .is_some()
        );
        assert_eq!(preview_region(op, (50.0, 50.0), 800, 600), None, "small");
        let r = preview_region(op, (2000.0, 1500.0), 4000, 3000).unwrap();
        assert_eq!((r.w, r.h), (MODEL_PREVIEW_SIDE, MODEL_PREVIEW_SIDE));
        assert!(r.x + r.w <= 4000 && r.y + r.h <= 3000);
        // A small pan keeps the same square; a large one moves it.
        let near = preview_region(op, (2040.0, 1480.0), 4000, 3000).unwrap();
        assert_eq!((near.x, near.y), (r.x, r.y));
        let far = preview_region(op, (3500.0, 1500.0), 4000, 3000).unwrap();
        assert_ne!(far.x, r.x);
        // At the corner it stays on the picture.
        let c = preview_region(op, (3990.0, 2990.0), 4000, 3000).unwrap();
        assert_eq!((c.x + c.w, c.y + c.h), (4000, 3000));
        // Other operations preview on the whole picture.
        let other = catalog::find("line_drawing").unwrap();
        assert_eq!(preview_region(other, (2000.0, 1500.0), 4000, 3000), None);
    }
}

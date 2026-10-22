//! Neighborhood "Processings" and "Effects" filters: Smoothing, Hand
//! drawing, Scatter, Faceted glass, Mosaic, Emboss, Graham filter,
//! Outlining, Minimum, Maximum, Median filter, Sharpening and Heavy
//! sharpening.
//!
//! They extend the basic neighborhood filters (`crate::ops::{filters,
//! effects}`):
//!
//! * **Every filter** has a *channel* selector (Composite, Red, Green,
//!   Blue, Hue, Value, Saturation). [`Channel`] has the details.
//! * Emboss has an illumination angle and its own background color. It is
//!   a 2-D directional derivative, not a horizontal difference.
//! * Outlining is `c - min` (not `2c - min`), and it takes a filter size.
//!   Mosaic tiles are anchored at multiples of the tile size in both
//!   directions. Scatter draws two `rand()` values per pixel from one
//!   running random stream (no reseeding per row).
//! * "Graham filter" is the "Cleaning background" algorithm, and "Median
//!   filter" is "Spot removing". Smoothing, Hand drawing, Faceted glass,
//!   Minimum, Maximum, Sharpening and Heavy sharpening match the basic
//!   filters in Composite mode; the unit tests check this.
//!
//! Every function returns a full-size copy of `src` with only the ROI
//! processed. Reads outside the ROI clamp to the image. The window for
//! output `(x, y)` covers columns `x - fx/2 ..= x - fx/2 + fx - 1` and rows
//! `y - fy/2 ..= y - fy/2 + fy - 1`.

use crate::core::{Image, LcgRand, Rect, Rgb};

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

/// The "Channel" control of every filter dialog. It defaults to
/// Composite.
///
/// * `Composite` processes R, G and B independently.
/// * `Red` / `Green` / `Blue` process that channel only. The other two
///   channels are copied from the source pixel.
/// * `Hue` / `Value` / `Saturation` convert each pixel to integer HSV
///   ([`rgb_to_hsv_int`]): H in 0..=1535 (256 per sextant),
///   S = (max-min)·256/max in 0..=256, V = max in 0..=255. The filter then
///   runs on that one component, and the result goes back to RGB with the
///   other two components unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Channel {
    #[default]
    Composite,
    Red,
    Green,
    Blue,
    Hue,
    Value,
    Saturation,
}

impl Channel {
    /// From the stored index (`0..=6`); out-of-range values map to
    /// `Composite`.
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Channel::Red,
            2 => Channel::Green,
            3 => Channel::Blue,
            4 => Channel::Hue,
            5 => Channel::Value,
            6 => Channel::Saturation,
            _ => Channel::Composite,
        }
    }
}

/// Filter size `N×M`, default 3×3. The dialog's scroll range is 2..=15
/// when it opens. Once an image is attached it becomes 2..=W/5 and
/// 2..=H/5. Any size ≥ 1 is accepted. Sizes larger than `2·dim+1` are
/// reduced to that, which keeps the work bounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterSize {
    pub w: usize,
    pub h: usize,
}

impl FilterSize {
    pub const MIN: usize = 2;
    pub const DIALOG_MAX: usize = 15;
    pub const fn new(w: usize, h: usize) -> Self {
        FilterSize { w, h }
    }
    /// Upper scroll limits once an image is attached: `(W/5, H/5)`.
    pub fn max_for_image(w: usize, h: usize) -> (usize, usize) {
        (w / 5, h / 5)
    }
}

impl Default for FilterSize {
    fn default() -> Self {
        FilterSize { w: 3, h: 3 }
    }
}

/// Parameters shared by the filters with the "Filter size and color
/// channel" dialog: Smoothing, Hand drawing, Faceted glass, Mosaic, Graham
/// filter, Outlining, Minimum, Maximum and Median filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SizeParams {
    pub size: FilterSize,
    pub channel: Channel,
}

pub type SmoothingParams = SizeParams;
pub type HandDrawingParams = SizeParams;
pub type FacetedGlassParams = SizeParams;
pub type MosaicParams = SizeParams;
pub type GrahamParams = SizeParams;
pub type OutliningParams = SizeParams;
pub type MinimumParams = SizeParams;
pub type MaximumParams = SizeParams;
pub type MedianParams = SizeParams;

/// Sharpening and Heavy sharpening show only the "Select channel" dialog.
/// They are always 3×3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ChannelParams {
    pub channel: Channel,
}

pub type SharpeningParams = ChannelParams;
pub type HeavySharpeningParams = ChannelParams;

/// Scatter (menu "Effects/Scatter") parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScatterParams {
    pub size: FilterSize,
    pub channel: Channel,
    /// State of the `LcgRand` stream when processing starts.
    /// The stream is never reseeded; a fresh stream starts at 1, which is
    /// the default here.
    pub seed: u32,
}

impl Default for ScatterParams {
    fn default() -> Self {
        ScatterParams {
            size: FilterSize::default(),
            channel: Channel::Composite,
            seed: 1,
        }
    }
}

/// Emboss parameters (the "Emboss parameters" dialog).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmbossParams {
    /// "Angle of illumination" in degrees (any integer), default 0.
    pub angle: i32,
    /// "Background color", default 128 each; remembered between uses.
    pub color: Rgb,
    pub channel: Channel,
}

impl Default for EmbossParams {
    fn default() -> Self {
        EmbossParams {
            angle: 0,
            color: [128, 128, 128],
            channel: Channel::Composite,
        }
    }
}

// ---------------------------------------------------------------------------
// Integer HSV and an exact inverse
// ---------------------------------------------------------------------------

/// Hue range: 6 sextants × 256.
pub const HUE_MAX: i32 = 1535;
/// Saturation range: `(max-min)*256/max`.
pub const SAT_MAX: i32 = 256;

/// RGB → (H 0..=1535, S 0..=256, V 0..=255), C integer
/// division (truncating). Ties are resolved R first, then G.
pub fn rgb_to_hsv_int(p: Rgb) -> (i32, i32, i32) {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let v = mx;
    let s = if mx == 0 { 0 } else { (mx - mn) * 256 / mx };
    if s == 0 {
        return (0, 0, v);
    }
    let d = mx - mn;
    let rc = (mx - r) * 256 / d;
    let gc = (mx - g) * 256 / d;
    let bc = (mx - b) * 256 / d;
    let mut h = if mx == r {
        bc - gc
    } else if mx == g {
        rc - bc + 0x200
    } else {
        gc - rc + 0x400
    };
    if h < 0 {
        h += 0x600;
    }
    (h, s, v)
}

/// Exact HSV of a pixel in the same units as [`rgb_to_hsv_int`], kept as
/// floats so an unprocessed component is reproduced exactly.
fn rgb_to_hsv_f(p: Rgb) -> (f64, f64, f64) {
    let (r, g, b) = (p[0] as f64, p[1] as f64, p[2] as f64);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    if mx == 0.0 || d == 0.0 {
        return (0.0, 0.0, mx);
    }
    let s = d * 256.0 / mx;
    let h6 = if mx == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h6 * 256.0, s, mx)
}

/// HSV (integer units) → RGB, rounded.
///
/// Works on full-precision `V` and rounds once, so an unprocessed pixel
/// comes back exactly (an inverse on `V>>2` with truncating `>>8` products
/// would lose its two low bits).
fn hsv_to_rgb_f(h: f64, s: f64, v: f64) -> Rgb {
    let s = (s / 256.0).clamp(0.0, 1.0);
    let v = v.clamp(0.0, 255.0);
    if s == 0.0 {
        let q = v.round() as u8;
        return [q, q, q];
    }
    let h6 = (h / 256.0).rem_euclid(6.0);
    let c = v * s;
    let x = c * (1.0 - ((h6 % 2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let q = |t: f64| (t + m).round().clamp(0.0, 255.0) as u8;
    [q(r1), q(g1), q(b1)]
}

// ---------------------------------------------------------------------------
// Planes: one integer component over the part of the image the window can see
// ---------------------------------------------------------------------------

/// One component plane covering `area` (a sub-rectangle of the image that
/// contains every clamped coordinate a window over the ROI can reach).
struct Plane {
    area: Rect,
    img_w: isize,
    img_h: isize,
    v: Vec<i32>,
    /// Largest value the component can take (255 for R/G/B/V, 1535 for H,
    /// 256 for S).
    max: i32,
}

impl Plane {
    #[inline]
    fn at(&self, x: isize, y: isize) -> i32 {
        let x = x.clamp(0, self.img_w - 1) as usize;
        let y = y.clamp(0, self.img_h - 1) as usize;
        self.v[(y - self.area.y) * self.area.w + (x - self.area.x)]
    }
}

#[derive(Clone, Copy)]
enum Comp {
    R,
    G,
    B,
    H,
    S,
    V,
}

fn comp_value(p: Rgb, c: Comp) -> i32 {
    match c {
        Comp::R => p[0] as i32,
        Comp::G => p[1] as i32,
        Comp::B => p[2] as i32,
        Comp::H => rgb_to_hsv_int(p).0,
        Comp::S => rgb_to_hsv_int(p).1,
        Comp::V => rgb_to_hsv_int(p).2,
    }
}

fn comp_max(c: Comp) -> i32 {
    match c {
        Comp::H => HUE_MAX,
        Comp::S => SAT_MAX,
        _ => 255,
    }
}

fn comps(ch: Channel) -> &'static [Comp] {
    match ch {
        Channel::Composite => &[Comp::R, Comp::G, Comp::B],
        Channel::Red => &[Comp::R],
        Channel::Green => &[Comp::G],
        Channel::Blue => &[Comp::B],
        Channel::Hue => &[Comp::H],
        Channel::Value => &[Comp::V],
        Channel::Saturation => &[Comp::S],
    }
}

fn clip_roi(src: &Image, roi: Rect) -> Rect {
    let x = roi.x.min(src.w);
    let y = roi.y.min(src.h);
    Rect {
        x,
        y,
        w: roi.w.min(src.w - x),
        h: roi.h.min(src.h - y),
    }
}

/// Window size reduced to something bounded: a window wider than `2·dim+1`
/// sees nothing new except more copies of the edge pixels.
fn eff(n: usize, dim: usize) -> usize {
    n.clamp(1, dim.saturating_mul(2).saturating_add(1))
}

/// Image area a `(fx, fy)` window over `roi` can touch, after clamping.
fn reach(src: &Image, roi: Rect, fx: usize, fy: usize) -> Rect {
    let x0 = roi.x.saturating_sub(fx);
    let y0 = roi.y.saturating_sub(fy);
    let x1 = (roi.x + roi.w).saturating_add(fx).min(src.w);
    let y1 = (roi.y + roi.h).saturating_add(fy).min(src.h);
    Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}

fn build_plane(src: &Image, area: Rect, c: Comp) -> Plane {
    let mut v = Vec::with_capacity(area.w * area.h);
    for y in area.y..area.y + area.h {
        for &p in &src.row(y)[area.x..area.x + area.w] {
            v.push(comp_value(p, c));
        }
    }
    Plane {
        area,
        img_w: src.w as isize,
        img_h: src.h as isize,
        v,
        max: comp_max(c),
    }
}

/// Write per-component results (row-major over `roi`) back into a copy of
/// `src`.
fn commit(src: &Image, roi: Rect, ch: Channel, results: &[Vec<i32>]) -> Image {
    let mut out = src.clone();
    for dy in 0..roi.h {
        let y = roi.y + dy;
        for dx in 0..roi.w {
            let x = roi.x + dx;
            let i = dy * roi.w + dx;
            let p = src.get(x, y);
            let cl = |v: i32| v.clamp(0, 255) as u8;
            let q = match ch {
                Channel::Composite => [cl(results[0][i]), cl(results[1][i]), cl(results[2][i])],
                Channel::Red => [cl(results[0][i]), p[1], p[2]],
                Channel::Green => [p[0], cl(results[0][i]), p[2]],
                Channel::Blue => [p[0], p[1], cl(results[0][i])],
                Channel::Hue | Channel::Value | Channel::Saturation => {
                    let new = results[0][i];
                    let (hi, si, vi) = rgb_to_hsv_int(p);
                    let old = match ch {
                        Channel::Hue => hi,
                        Channel::Saturation => si,
                        _ => vi,
                    };
                    if new == old {
                        p
                    } else {
                        let (h, s, v) = rgb_to_hsv_f(p);
                        let n = new as f64;
                        match ch {
                            Channel::Hue => hsv_to_rgb_f(n, s, v),
                            Channel::Saturation => hsv_to_rgb_f(h, n, v),
                            _ => hsv_to_rgb_f(h, s, n),
                        }
                    }
                }
            };
            out.set(x, y, q);
        }
    }
    out
}

/// Common driver: build the planes for `params.channel`, run `kernel` on
/// each, and commit.
fn run<K>(src: &Image, roi: Rect, ch: Channel, fx: usize, fy: usize, kernel: K) -> Image
where
    K: Fn(&Plane, Rect, Comp) -> Vec<i32>,
{
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return src.clone();
    }
    let area = reach(src, roi, fx, fy);
    let results: Vec<Vec<i32>> = comps(ch)
        .iter()
        .map(|&c| kernel(&build_plane(src, area, c), roi, c))
        .collect();
    commit(src, roi, ch, &results)
}

// ---------------------------------------------------------------------------
// Window helpers
// ---------------------------------------------------------------------------

/// Sliding extreme over a 1-D sequence: `out[j] = op(seq[j..j+n])`.
fn slide_extreme(seq: &[i32], n: usize, take_max: bool) -> Vec<i32> {
    use std::collections::VecDeque;
    let mut out = Vec::with_capacity((seq.len() + 1).saturating_sub(n));
    let mut dq: VecDeque<usize> = VecDeque::new();
    let better = |a: i32, b: i32| if take_max { a >= b } else { a <= b };
    for (i, &v) in seq.iter().enumerate() {
        while let Some(&k) = dq.back() {
            if better(v, seq[k]) {
                dq.pop_back();
            } else {
                break;
            }
        }
        dq.push_back(i);
        if let Some(&k) = dq.front()
            && k + n <= i
        {
            dq.pop_front();
        }
        if i + 1 >= n {
            out.push(seq[*dq.front().unwrap_or(&i)]);
        }
    }
    out
}

/// Per-pixel window min or max over the ROI, done separably.
fn window_extreme(pl: &Plane, roi: Rect, fx: usize, fy: usize, take_max: bool) -> Vec<i32> {
    let (hx, hy) = ((fx / 2) as isize, (fy / 2) as isize);
    // Horizontal pass over every row the vertical pass needs.
    let rows: Vec<Vec<i32>> = (0..roi.h + fy - 1)
        .map(|r| {
            let y = roi.y as isize - hy + r as isize;
            let seq: Vec<i32> = (0..roi.w + fx - 1)
                .map(|i| pl.at(roi.x as isize - hx + i as isize, y))
                .collect();
            slide_extreme(&seq, fx, take_max)
        })
        .collect();
    let mut out = vec![0; roi.w * roi.h];
    for dx in 0..roi.w {
        let col: Vec<i32> = rows.iter().map(|r| r[dx]).collect();
        for (dy, v) in slide_extreme(&col, fy, take_max).into_iter().enumerate() {
            out[dy * roi.w + dx] = v;
        }
    }
    out
}

/// Window sums over the ROI (i64, cannot overflow).
fn window_sum(pl: &Plane, roi: Rect, fx: usize, fy: usize) -> Vec<i64> {
    let (hx, hy) = ((fx / 2) as isize, (fy / 2) as isize);
    let rows: Vec<Vec<i64>> = (0..roi.h + fy - 1)
        .map(|r| {
            let y = roi.y as isize - hy + r as isize;
            let seq: Vec<i64> = (0..roi.w + fx - 1)
                .map(|i| pl.at(roi.x as isize - hx + i as isize, y) as i64)
                .collect();
            let mut acc: i64 = seq[..fx].iter().sum();
            let mut o = Vec::with_capacity(roi.w);
            o.push(acc);
            for j in 1..roi.w {
                acc += seq[j + fx - 1] - seq[j - 1];
                o.push(acc);
            }
            o
        })
        .collect();
    let mut out = vec![0i64; roi.w * roi.h];
    for dx in 0..roi.w {
        let mut acc: i64 = rows[..fy].iter().map(|r| r[dx]).sum();
        out[dx] = acc;
        for dy in 1..roi.h {
            acc += rows[dy + fy - 1][dx] - rows[dy - 1][dx];
            out[dy * roi.w + dx] = acc;
        }
    }
    out
}

/// Runs `f(hist, x, y)` for every ROI pixel with `hist` the value histogram
/// of its window. The histogram slides along each row.
fn with_window_hist<F>(pl: &Plane, roi: Rect, fx: usize, fy: usize, mut f: F)
where
    F: FnMut(&[u32], usize, usize),
{
    let (hx, hy) = ((fx / 2) as isize, (fy / 2) as isize);
    let mut hist = vec![0u32; pl.max as usize + 1];
    for dy in 0..roi.h {
        let y = (roi.y + dy) as isize;
        hist.iter_mut().for_each(|h| *h = 0);
        let x0 = roi.x as isize - hx;
        for k in 0..fy as isize {
            for i in 0..fx as isize {
                hist[pl.at(x0 + i, y - hy + k) as usize] += 1;
            }
        }
        f(&hist, roi.x, roi.y + dy);
        for dx in 1..roi.w {
            let out_col = x0 + dx as isize - 1;
            let in_col = out_col + fx as isize;
            for k in 0..fy as isize {
                hist[pl.at(out_col, y - hy + k) as usize] -= 1;
                hist[pl.at(in_col, y - hy + k) as usize] += 1;
            }
            f(&hist, roi.x + dx, roi.y + dy);
        }
    }
}

fn sizes(src: &Image, s: FilterSize) -> (usize, usize) {
    (eff(s.w, src.w), eff(s.h, src.h))
}

// ---------------------------------------------------------------------------
// Smoothing, Minimum, Maximum, Median, Graham, Outlining, Hand drawing
// ---------------------------------------------------------------------------

/// **Processings/Smoothing**. Box mean over the `N×M` window,
/// `sum / (N·M)` with truncating unsigned division. On Hue it is a plain
/// arithmetic mean of hue numbers (not circular).
pub fn smoothing(src: &Image, roi: Rect, params: &SmoothingParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    let area = (fx * fy) as i64;
    run(src, roi, params.channel, fx, fy, |pl, r, _| {
        window_sum(pl, r, fx, fy)
            .into_iter()
            .map(|s| (s / area) as i32)
            .collect()
    })
}

/// **Processings/Minimum**: per-component minimum over the window.
///
/// On H and S the running minimum starts at the component's own maximum,
/// so a hue or saturation above 255 can be the result.
pub fn minimum(src: &Image, roi: Rect, params: &MinimumParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    run(src, roi, params.channel, fx, fy, |pl, r, _| {
        window_extreme(pl, r, fx, fy, false)
    })
}

/// **Processings/Maximum**: per-component maximum over the window.
pub fn maximum(src: &Image, roi: Rect, params: &MaximumParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    run(src, roi, params.channel, fx, fy, |pl, r, _| {
        window_extreme(pl, r, fx, fy, true)
    })
}

/// **Processings/Median filter** (also known as "Spot removing").
/// Sliding-histogram median.
///
/// The median is the smallest `v` with `count(<= v) >= (N·M+1)/2` (not
/// `(N·M)/2`, which is one rank below the median for odd windows). The
/// histogram bins are wide enough that a window of ≥ 256 equal values
/// (reachable with the W/5 size limit) cannot wrap, and S = 256 has its
/// own bin.
pub fn median(src: &Image, roi: Rect, params: &MedianParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    let half = (fx * fy).div_ceil(2) as u32;
    run(src, roi, params.channel, fx, fy, |pl, r, _| {
        let mut out = Vec::with_capacity(r.w * r.h);
        with_window_hist(pl, r, fx, fy, |hist, _, _| {
            let mut cum = 0u32;
            let mut v = 0usize;
            while v < hist.len() {
                cum += hist[v];
                if cum >= half {
                    break;
                }
                v += 1;
            }
            out.push(v.min(hist.len() - 1) as i32);
        });
        out
    })
}

/// **Processings/Graham filter** (also known as "Cleaning background"). A
/// sigma filter: it averages the window values `v` with
/// `c-40 < v < c+40`, where `c` is the center, and divides the sum by the
/// count with truncation. The ±40 is in component units, so on Hue it is
/// ±40/256 of a sextant. The sum is 32-bit, so it cannot overflow.
pub fn graham_filter(src: &Image, roi: Rect, params: &GrahamParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    run(src, roi, params.channel, fx, fy, |pl, r, _| {
        let mut out = Vec::with_capacity(r.w * r.h);
        with_window_hist(pl, r, fx, fy, |hist, x, y| {
            let c = pl.at(x as isize, y as isize);
            let lo = (c - 39).max(0) as usize;
            let hi = ((c + 39) as usize).min(hist.len() - 1);
            let (mut sum, mut cnt) = (0i64, 0i64);
            for (v, &n) in hist.iter().enumerate().take(hi + 1).skip(lo) {
                sum += v as i64 * n as i64;
                cnt += n as i64;
            }
            // The center always qualifies, so cnt > 0.
            out.push(if cnt > 0 { (sum / cnt) as i32 } else { c });
        });
        out
    })
}

/// **Processings/Outlining**: `out = c - min(window)`.
///
/// The result is the plain difference, dark except at edges (not
/// `clamp(2c - min, 0, 255)` on a fixed 3×3), and the window size can be
/// set.
///
/// On H and S the minimum starts at the component's own maximum, as in
/// [`minimum`].
pub fn outlining(src: &Image, roi: Rect, params: &OutliningParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    run(src, roi, params.channel, fx, fy, |pl, r, _| {
        let mn = window_extreme(pl, r, fx, fy, false);
        let mut out = Vec::with_capacity(r.w * r.h);
        for dy in 0..r.h {
            for dx in 0..r.w {
                let c = pl.at((r.x + dx) as isize, (r.y + dy) as isize);
                out.push(c - mn[dy * r.w + dx]);
            }
        }
        out
    })
}

/// **Effects/Hand drawing**. With `mn`/`mx` the
/// window min/max, `c` the center and `half = mn/2`:
/// `out = M` if `mx == 0`, else `(c - half)·M / (mx - half)` (truncating),
/// where `M` is the component's own maximum: 255 for R/G/B/V, 1535 for H,
/// 256 for S, so hue is not squeezed into 0..255.
pub fn hand_drawing(src: &Image, roi: Rect, params: &HandDrawingParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    run(src, roi, params.channel, fx, fy, |pl, r, _| {
        let mn = window_extreme(pl, r, fx, fy, false);
        let mx = window_extreme(pl, r, fx, fy, true);
        let m = pl.max as i64;
        let mut out = Vec::with_capacity(r.w * r.h);
        for dy in 0..r.h {
            for dx in 0..r.w {
                let i = dy * r.w + dx;
                let c = pl.at((r.x + dx) as isize, (r.y + dy) as isize) as i64;
                let half = (mn[i] / 2) as i64;
                let hi = mx[i] as i64;
                out.push(if hi == 0 {
                    m as i32
                } else {
                    ((c - half) * m / (hi - half)) as i32
                });
            }
        }
        out
    })
}

// ---------------------------------------------------------------------------
// Sharpening / Heavy sharpening (fixed 3x3)
// ---------------------------------------------------------------------------

fn sharpen_with(src: &Image, roi: Rect, ch: Channel, f: fn(i64, i64) -> i64) -> Image {
    run(src, roi, ch, 3, 3, |pl, r, _| {
        let mut out = Vec::with_capacity(r.w * r.h);
        for dy in 0..r.h {
            for dx in 0..r.w {
                let (x, y) = ((r.x + dx) as isize, (r.y + dy) as isize);
                let c = pl.at(x, y) as i64;
                let mut s = 0i64;
                for ky in -1..=1 {
                    for kx in -1..=1 {
                        s += pl.at(x + kx, y + ky) as i64;
                    }
                }
                out.push(f(c, s).clamp(0, pl.max as i64) as i32);
            }
        }
        out
    })
}

/// **Processings/Sharpening**, fixed 3×3, channel dialog only. With `S`
/// the 3×3 sum including the center `c`:
/// `out = (17c - S)/8`, truncating, clamped to `0..=M`.
///
/// Negative overshoot clamps to 0 instead of being mirrored by `abs()`,
/// and H/S clamp to their own maximum, not 255.
pub fn sharpening(src: &Image, roi: Rect, params: &SharpeningParams) -> Image {
    sharpen_with(src, roi, params.channel, |c, s| (17 * c - s) / 8)
}

/// **Processings/Heavy sharpening**, fixed 3×3:
/// `out = (32c - 3·N8)/8 = (35c - 3S)/8`, truncating, clamped to `0..=M`.
/// Truncation and an arithmetic shift (floor) differ only for negative
/// values, which are clamped to 0. Same clamping as [`sharpening`].
pub fn heavy_sharpening(src: &Image, roi: Rect, params: &HeavySharpeningParams) -> Image {
    sharpen_with(src, roi, params.channel, |c, s| (35 * c - 3 * s) / 8)
}

// ---------------------------------------------------------------------------
// Emboss
// ---------------------------------------------------------------------------

/// Fixed-point direction `(trunc(cos·4096), trunc(sin·4096))` of the
/// illumination angle.
///
/// Degrees are converted with the exact π/180 (an approximation like
/// `3.14/180` gives `cos·4096 = 3` instead of 0 at 90°, and the error
/// grows with the angle).
pub fn emboss_direction(angle: i32) -> (i64, i64) {
    let a = (angle as f64).to_radians();
    ((a.cos() * 4096.0) as i64, (a.sin() * 4096.0) as i64)
}

/// **Effects/Emboss**, fixed 3×3.
/// Per component:
/// `out = clamp(((p(x,y+1) - p(x,y-1))·C + (p(x+1,y) - p(x-1,y))·S) / 4096 + bg, 0, M)`
/// with `(C, S)` from [`emboss_direction`]. The division truncates toward
/// zero. `bg` is the background color's matching component: R/G/B, or its
/// H/S/V for the HSV channels. At 90° this is the horizontal difference
/// `p(x+1) - p(x-1) + bg`.
///
/// The HSV channels convert the full background color and clamp H/S to
/// their own maximum, not 255.
pub fn emboss(src: &Image, roi: Rect, params: &EmbossParams) -> Image {
    let (cs, sn) = emboss_direction(params.angle);
    let (bh, bs, bv) = rgb_to_hsv_int(params.color);
    let color = params.color;
    run(src, roi, params.channel, 3, 3, |pl, r, comp| {
        let bg = match comp {
            Comp::R => color[0] as i64,
            Comp::G => color[1] as i64,
            Comp::B => color[2] as i64,
            Comp::H => bh as i64,
            Comp::S => bs as i64,
            Comp::V => bv as i64,
        };
        let mut out = Vec::with_capacity(r.w * r.h);
        for dy in 0..r.h {
            for dx in 0..r.w {
                let (x, y) = ((r.x + dx) as isize, (r.y + dy) as isize);
                let gy = (pl.at(x, y + 1) - pl.at(x, y - 1)) as i64;
                let gx = (pl.at(x + 1, y) - pl.at(x - 1, y)) as i64;
                let v = (gy * cs + gx * sn) / 4096 + bg;
                out.push(v.clamp(0, pl.max as i64) as i32);
            }
        }
        out
    })
}

// ---------------------------------------------------------------------------
// Mosaic, Faceted glass, Scatter (pixel-moving effects)
// ---------------------------------------------------------------------------

/// Runs a pixel-moving effect: `pick(x, y)` gives the source coordinate
/// (unclamped) for each ROI pixel. Every selected component is taken from
/// that pixel.
fn moving<P>(src: &Image, roi: Rect, ch: Channel, fx: usize, fy: usize, mut pick: P) -> Image
where
    P: FnMut(usize, usize) -> (isize, isize),
{
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return src.clone();
    }
    let mut picks = Vec::with_capacity(roi.w * roi.h);
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            picks.push(pick(x, y));
        }
    }
    let area = reach(src, roi, fx, fy);
    let results: Vec<Vec<i32>> = comps(ch)
        .iter()
        .map(|&c| {
            let pl = build_plane(src, area, c);
            picks.iter().map(|&(sx, sy)| pl.at(sx, sy)).collect()
        })
        .collect();
    commit(src, roi, ch, &results)
}

/// **Effects/Mosaic**. Tiles of `N×M` anchored at
/// image coordinates that are multiples of `N` and `M`. Each tile is filled
/// with its sample at `(tile_x + (N-1)/2, tile_y + (M-1)/2)`.
pub fn mosaic(src: &Image, roi: Rect, params: &MosaicParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    moving(src, roi, params.channel, fx, fy, |x, y| {
        let tx = x - x % fx + (fx - 1) / 2;
        let ty = y - y % fy + (fy - 1) / 2;
        (tx as isize, ty as isize)
    })
}

/// **Effects/Faceted glass**. Each `N×M` tile
/// shows its neighborhood minified 2×: source column `x + x%N - N/2`,
/// source row `y + (y + M/2)%M - M/2`.
pub fn faceted_glass(src: &Image, roi: Rect, params: &FacetedGlassParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    moving(src, roi, params.channel, fx, fy, |x, y| {
        let sx = x as isize + (x % fx) as isize - (fx / 2) as isize;
        let sy = y as isize + ((y + fy / 2) % fy) as isize - (fy / 2) as isize;
        (sx, sy)
    })
}

/// **Effects/Scatter**. Each pixel,
/// in row-major order over the ROI, draws `dx = rand() % N` and then
/// `dy = rand() % M`. It copies the selected components of pixel
/// `(x - N/2 + dx, y - M/2 + dy)`. The random stream is never reseeded: it
/// continues from [`ScatterParams::seed`].
///
/// The buffer column is clamped to `roi.w + N - 1`, so picks near the
/// right edge of the area are not pulled left.
pub fn scatter(src: &Image, roi: Rect, params: &ScatterParams) -> Image {
    let (fx, fy) = sizes(src, params.size);
    let mut rng = LcgRand::new(params.seed);
    let (hx, hy) = ((fx / 2) as isize, (fy / 2) as isize);
    moving(src, roi, params.channel, fx, fy, |x, y| {
        let dx = (rng.rand() % fx as i32) as isize;
        let dy = (rng.rand() % fy as i32) as isize;
        (x as isize - hx + dx, y as isize - hy + dy)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{effects as e_ref, filters as f_ref};

    fn gradient(w: usize, h: usize) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                im.set(
                    x,
                    y,
                    [
                        (x * 255 / w.max(1)) as u8,
                        (y * 255 / h.max(1)) as u8,
                        ((x * 37 + y * 91) % 256) as u8,
                    ],
                );
            }
        }
        im
    }

    fn all_ops(src: &Image, roi: Rect, ch: Channel) -> Vec<Image> {
        let sp = SizeParams {
            size: FilterSize::new(3, 3),
            channel: ch,
        };
        let cp = ChannelParams { channel: ch };
        vec![
            smoothing(src, roi, &sp),
            hand_drawing(src, roi, &sp),
            scatter(
                src,
                roi,
                &ScatterParams {
                    channel: ch,
                    ..Default::default()
                },
            ),
            faceted_glass(src, roi, &sp),
            mosaic(src, roi, &sp),
            emboss(
                src,
                roi,
                &EmbossParams {
                    channel: ch,
                    angle: 45,
                    ..Default::default()
                },
            ),
            graham_filter(src, roi, &sp),
            outlining(src, roi, &sp),
            minimum(src, roi, &sp),
            maximum(src, roi, &sp),
            median(src, roi, &sp),
            sharpening(src, roi, &cp),
            heavy_sharpening(src, roi, &cp),
        ]
    }

    const CHANNELS: [Channel; 7] = [
        Channel::Composite,
        Channel::Red,
        Channel::Green,
        Channel::Blue,
        Channel::Hue,
        Channel::Value,
        Channel::Saturation,
    ];

    #[test]
    fn deterministic_and_roi_only() {
        let im = gradient(17, 13);
        let roi = Rect {
            x: 4,
            y: 3,
            w: 6,
            h: 5,
        };
        for ch in CHANNELS {
            let a = all_ops(&im, roi, ch);
            let b = all_ops(&im, roi, ch);
            assert_eq!(a, b);
            for out in &a {
                for y in 0..im.h {
                    for x in 0..im.w {
                        if !roi.contains(x, y) {
                            assert_eq!(out.get(x, y), im.get(x, y), "{ch:?} ({x},{y})");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn degenerate_sizes_do_not_panic() {
        for (w, h) in [(1, 1), (1, 7), (7, 1), (2, 2)] {
            let im = gradient(w, h);
            for ch in CHANNELS {
                let _ = all_ops(&im, im.rect(), ch);
                // ROI at the edge, partly outside the image, and empty.
                let _ = all_ops(
                    &im,
                    Rect {
                        x: w - 1,
                        y: h - 1,
                        w: 5,
                        h: 5,
                    },
                    ch,
                );
                let _ = all_ops(&im, Rect::default(), ch);
            }
            // Huge sizes are bounded.
            let big = SizeParams {
                size: FilterSize::new(usize::MAX, usize::MAX),
                channel: Channel::Composite,
            };
            let _ = smoothing(&im, im.rect(), &big);
            let _ = median(&im, im.rect(), &big);
            let _ = mosaic(&im, im.rect(), &big);
            let _ = scatter(
                &im,
                im.rect(),
                &ScatterParams {
                    size: FilterSize::new(usize::MAX, 3),
                    ..Default::default()
                },
            );
        }
    }

    #[test]
    fn hsv_roundtrip_identity() {
        // A filter that returns its input leaves every pixel exactly as it was.
        let im = gradient(16, 16);
        for ch in [Channel::Hue, Channel::Value, Channel::Saturation] {
            let p = SizeParams {
                size: FilterSize::new(1, 1),
                channel: ch,
            };
            assert_eq!(smoothing(&im, im.rect(), &p), im);
            assert_eq!(median(&im, im.rect(), &p), im);
        }
        // Integer HSV known values.
        assert_eq!(rgb_to_hsv_int([255, 0, 0]), (0, 256, 255));
        assert_eq!(rgb_to_hsv_int([0, 255, 0]), (512, 256, 255));
        assert_eq!(rgb_to_hsv_int([0, 0, 255]), (1024, 256, 255));
        assert_eq!(rgb_to_hsv_int([255, 0, 128]), (1407, 256, 255)); // bc = 127*256/255 = 127 (truncated), gc = 256
        assert_eq!(rgb_to_hsv_int([255, 0, 128]).0, 1536 - 129);
        assert_eq!(rgb_to_hsv_int([100, 100, 100]), (0, 0, 100));
    }

    #[test]
    fn composite_matches_the_reference_where_unchanged() {
        let im = gradient(23, 19);
        let r = im.rect();
        for s in [(3, 3), (5, 3), (2, 2), (4, 5)] {
            let sz = f_ref::FilterSize::new(s.0, s.1);
            let p = SizeParams {
                size: FilterSize::new(s.0, s.1),
                channel: Channel::Composite,
            };
            assert_eq!(smoothing(&im, r, &p), f_ref::smoothing(&im, r, sz), "{s:?}");
            assert_eq!(minimum(&im, r, &p), f_ref::minimum(&im, r, sz));
            assert_eq!(maximum(&im, r, &p), f_ref::maximum(&im, r, sz));
            assert_eq!(median(&im, r, &p), f_ref::spot_removing(&im, r, sz));
            assert_eq!(
                hand_drawing(&im, r, &p),
                e_ref::hand_drawing(&im, r, s.0, s.1)
            );
            assert_eq!(
                graham_filter(&im, r, &p),
                e_ref::cleaning_background(&im, r, s.0, s.1)
            );
            assert_eq!(
                faceted_glass(&im, r, &p),
                e_ref::faceted_glass(&im, r, s.0, s.1)
            );
        }
        let cp = ChannelParams::default();
        assert_eq!(sharpening(&im, r, &cp), f_ref::sharpening(&im, r));
        assert_eq!(
            heavy_sharpening(&im, r, &cp),
            f_ref::heavy_sharpening(&im, r)
        );
    }

    #[test]
    fn outlining_is_c_minus_min() {
        let mut im = Image::new(5, 5, [40; 3]);
        im.set(2, 2, [200, 100, 50]);
        let out = outlining(&im, im.rect(), &SizeParams::default());
        assert_eq!(out.get(2, 2), [160, 60, 10]); // c - min, not 2c - min (255, 160, 60)
        assert_eq!(out.get(0, 0), [0, 0, 0]);
    }

    #[test]
    fn mosaic_tiles_anchored_at_multiples() {
        let im = gradient(20, 20);
        let p = SizeParams {
            size: FilterSize::new(4, 4),
            channel: Channel::Composite,
        };
        let out = mosaic(&im, im.rect(), &p);
        for y in 4..8 {
            for x in 8..12 {
                assert_eq!(out.get(x, y), im.get(9, 5));
            }
        }
    }

    #[test]
    fn emboss_known_values() {
        assert_eq!(emboss_direction(0), (4096, 0));
        assert_eq!(emboss_direction(90), (0, 4096));
        // Horizontal ramp, angle 90: p(x+1) - p(x-1) + 128.
        let mut im = Image::new(6, 3, [0; 3]);
        for y in 0..3 {
            for x in 0..6 {
                im.set(x, y, [(x * 10) as u8; 3]);
            }
        }
        let p = EmbossParams {
            angle: 90,
            ..Default::default()
        };
        let out = emboss(&im, im.rect(), &p);
        assert_eq!(out.get(2, 1), [148; 3]);
        assert_eq!(out.get(0, 1), [138; 3]); // edge replicated: p(1) - p(0)
        // Angle 0 on a horizontal ramp: no vertical gradient, flat background.
        let out = emboss(&im, im.rect(), &EmbossParams::default());
        assert_eq!(out.get(2, 1), [128; 3]);
        // 270° flips the horizontal sign: -20 + color.
        let p = EmbossParams {
            angle: 270,
            color: [10, 20, 30],
            ..Default::default()
        };
        let out = emboss(&im, im.rect(), &p);
        assert_eq!(out.get(2, 1), [0, 0, 10]);
        // Single channel: only red is embossed.
        let p = EmbossParams {
            angle: 90,
            channel: Channel::Red,
            ..Default::default()
        };
        let out = emboss(&im, im.rect(), &p);
        assert_eq!(out.get(2, 1), [148, 20, 20]);
    }

    #[test]
    fn scatter_uses_running_rand() {
        let im = gradient(10, 4);
        let roi = Rect {
            x: 2,
            y: 1,
            w: 3,
            h: 2,
        };
        let out = scatter(&im, roi, &ScatterParams::default());
        let mut r = LcgRand::new(1);
        for y in 1..3 {
            for x in 2..5 {
                let dx = (r.rand() % 3) as isize;
                let dy = (r.rand() % 3) as isize;
                let p = im.get_clamped(x as isize - 1 + dx, y as isize - 1 + dy);
                assert_eq!(out.get(x as usize, y as usize), p);
            }
        }
    }

    #[test]
    fn channel_modes_touch_one_channel() {
        let im = gradient(12, 12);
        let p = SizeParams {
            size: FilterSize::new(5, 5),
            channel: Channel::Green,
        };
        let out = smoothing(&im, im.rect(), &p);
        for (a, b) in out.px.iter().zip(&im.px) {
            assert_eq!(a[0], b[0]);
            assert_eq!(a[2], b[2]);
        }
        assert_ne!(out, im);
        // Value smoothing keeps grays gray.
        let mut g = Image::new(6, 6, [0; 3]);
        for (i, p) in g.px.iter_mut().enumerate() {
            *p = [(i * 7) as u8; 3];
        }
        let out = smoothing(
            &g,
            g.rect(),
            &SizeParams {
                channel: Channel::Value,
                ..Default::default()
            },
        );
        assert!(out.px.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        // Saturation minimum on a color next to a gray desaturates it.
        let mut c = Image::new(3, 1, [100, 100, 100]);
        c.set(1, 0, [200, 50, 50]);
        let out = minimum(
            &c,
            c.rect(),
            &SizeParams {
                channel: Channel::Saturation,
                ..Default::default()
            },
        );
        assert_eq!(out.get(1, 0), [200, 200, 200]);
    }

    #[test]
    fn plausible_defaults_on_gradient() {
        let im = gradient(32, 24);
        let r = im.rect();
        let s = smoothing(&im, r, &SizeParams::default());
        // Smoothing a linear ramp leaves the interior almost unchanged.
        let d = (s.get(10, 10)[0] as i32 - im.get(10, 10)[0] as i32).abs();
        assert!(d <= 1);
        let m = median(&im, r, &SizeParams::default());
        assert_eq!(m.get(10, 10)[0], im.get(10, 10)[0]);
        let e = emboss(&im, r, &EmbossParams::default());
        assert!(e.px.iter().all(|p| p[1] >= 128)); // green rises downwards
    }
}

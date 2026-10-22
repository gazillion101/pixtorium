//! Fill area: plain / fluctuated color, gradients, patterns.
//!
//! IMPORTANT — row order.  The geometric formulas below for tile
//! anchoring, pattern scaling and noise row order are defined on bottom-up
//! row numbers (row 0 is the *bottom* of the picture). Those functions take
//! ordinary top-down `Image`s and convert internally with `yb = h - 1 - y`.
//! The gradients do not: UX-146 has them run top to bottom and reach
//! both colors, as Photoshop does.
//!

use crate::core::{Image, LcgRand, Rect, Rgb};

/// Default system color, pure blue (0, 0, 255); changed with
/// Options/Color/Select (the color picker) or Options/Color/Pick up.
pub const DEFAULT_SYSTEM_COLOR: Rgb = [0, 0, 255];

/// Default gradient border colors: every channel of both colors is 100.
pub const DEFAULT_GRADIENT_COLORS: (Rgb, Rgb) = ([100, 100, 100], [100, 100, 100]);

#[inline]
fn bu(h: usize, y: usize) -> usize {
    h - 1 - y
}

/// ROI rows in bottom-up numbering: (first bu row, count).
fn roi_bu(src: &Image, roi: Rect) -> (usize, usize) {
    let y1 = (roi.y + roi.h).min(src.h);
    let h = y1.saturating_sub(roi.y);
    (src.h - y1, h)
}

fn roi_x(src: &Image, roi: Rect) -> (usize, usize) {
    let x1 = (roi.x + roi.w).min(src.w);
    (roi.x, x1.saturating_sub(roi.x))
}

// ---------------------------------------------------------------------------
// Plain / Fluctuated color
// ---------------------------------------------------------------------------

/// Fill/Color/Plain: every ROI pixel = the system color.
pub fn fill_plain(src: &Image, roi: Rect, color: Rgb) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    for y in roi.y..(roi.y + roi.h).min(src.h) {
        for x in x0..x0 + w {
            out.set(x, y, color);
        }
    }
    out
}

/// Parameters of the Fluctuated color dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fluctuation {
    /// "Grain size" slider: 1..=16, shown as "%dx%d" (horizontal and
    /// vertical grain, always equal).  Line step 1, page step 4.  Default 3.
    pub grain: i32,
    /// "Depth" slider: 1..=100, line 1 / page 4.  Default 50.
    pub depth: i32,
}

impl Default for Fluctuation {
    fn default() -> Self {
        Fluctuation {
            grain: 3,
            depth: 50,
        }
    }
}

/// 2-D autoregressive noise generator, one row per call.
struct Noise {
    a: i32,
    b: i32,
    amp: i32,
    cur: Vec<i16>,
    prev: Vec<i16>,
}

impl Noise {
    /// A generator for rows of `n` samples, amplitude `depth*8`, grain
    /// `grain_x` by `grain_y`.
    fn new(n: usize, amp8: i32, gx: i32, gy: i32) -> Self {
        let coef = |g: i32| -> i32 {
            let m = ((g as f64) - 1.0).max(0.1);
            ((-1.0 / m).exp() * 64.0) as i32
        };
        let a = coef(gx);
        let b = coef(gy);
        let f = |c: i32| (c * c) as f64 * -0.000244140625 + 1.0;
        let amp = ((f(b) * f(a)).sqrt() * amp8 as f64) as i32;
        Noise {
            a,
            b,
            amp,
            cur: vec![0; n],
            prev: vec![0; n],
        }
    }

    /// Uniform in -amp..=amp: rand() % (2*amp+1) - amp.
    fn uni(&self, rng: &mut LcgRand) -> i16 {
        let span = 2 * self.amp + 1;
        (rng.rand() % span - self.amp) as i16
    }

    /// Returns the new row (the second field is unused, but its first
    /// sample is still drawn, so the random sequence stays the same).
    fn next_row(&mut self, rng: &mut LcgRand) -> &[i16] {
        let n = self.cur.len();
        self.cur[0] = self.uni(rng);
        let _second_field = self.uni(rng);
        for i in 1..n {
            let r = self.uni(rng);
            let h = ((self.cur[i - 1] as i32 * self.a) / 64) as i16;
            self.cur[i] = h.wrapping_add(r);
        }
        for i in 1..n {
            let v = ((self.prev[i] as i32 * self.b) / 64) as i16;
            self.cur[i] = self.cur[i].wrapping_add(v);
        }
        std::mem::swap(&mut self.cur, &mut self.prev);
        &self.prev
    }
}

/// `a * b / c` in 64 bits, rounded to nearest, halves away from zero.
fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    let p = a as i64 * b as i64;
    let neg = (p < 0) != (c < 0);
    let q = (p.abs() + (c.abs() as i64) / 2) / c.abs() as i64;
    (if neg { -q } else { q }) as i32
}

/// Fill/Color/Fluctuated:
/// the system color plus correlated noise.
///
/// Noise: AR(1) in x and y with coefficients `a = trunc(64*exp(-1/max(g-1,0.1)))`
/// (/64), amplitude `trunc(sqrt((1-a²/4096)(1-a²/4096)) * depth*8)`, uniform
/// innovations `rand() % (2A+1) - A`.  Rows are ROI width + 10 wide; 4 warm-up
/// rows are generated first; the pixel at ROI column i uses sample i+10.
/// Each row consumes width+11 rand() calls.  Per pixel:
/// `d = MulDiv(n, max(R,G,B of color), 255) / 8` (C truncation), and each
/// channel = clamp(c + d).  Rows are produced bottom-up.
///
/// There is no reseeding (`rand()` continues from the session's state);
/// pass the session's `LcgRand`.
pub fn fill_fluctuated(
    src: &Image,
    roi: Rect,
    color: Rgb,
    p: Fluctuation,
    rng: &mut LcgRand,
) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    let (yb0, h) = roi_bu(src, roi);
    if w == 0 || h == 0 {
        return out;
    }
    let maxc = color[0].max(color[1]).max(color[2]) as i32;
    let mut noise = Noise::new(w + 10, p.depth << 3, p.grain, p.grain);
    for _ in 0..4 {
        noise.next_row(rng);
    }
    for yb in yb0..yb0 + h {
        let row = noise.next_row(rng).to_vec();
        let y = bu(src.h, yb);
        for i in 0..w {
            let d = mul_div(row[i + 10] as i32, maxc, 255);
            let d = d / 8;
            let px = [
                (color[0] as i32 + d).clamp(0, 255) as u8,
                (color[1] as i32 + d).clamp(0, 255) as u8,
                (color[2] as i32 + d).clamp(0, 255) as u8,
            ];
            out.set(x0 + i, y, px);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Gradient
// ---------------------------------------------------------------------------

/// How the radial gradient measures distance; depends on the current area
/// tool (and the pen shape).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialShape {
    /// Default (rectangle, polygon, whole, text, wand, freehand, square pen):
    /// Euclidean distance, radius = half the ROI diagonal.
    Diagonal,
    /// Ellipse area: y distance scaled by w/h, radius = w/2.
    Ellipse,
    /// Pen area with the circle pen: Euclidean, radius = max(w/2, h/2).
    Circle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradientKind {
    /// Color #1 at the top row, color #2 at the bottom (UX-146: as
    /// Photoshop).
    Vertical,
    /// Color #1 at the left, color #2 at the right.
    Horizontal,
    /// Color #1 at the center, color #2 at the border.
    Radial(RadialShape),
}

/// UX-146: how far along the gradient the pixel at (`i`, `j`) of a
/// `w`×`h` area is, 0 at color #1 and exactly 1 at color #2: the first and
/// last row or column for the straight kinds (`t = i / (w - 1)`, so both
/// ends are reached; a one-pixel axis is all color #1), and for the radial
/// kinds the distance from the center `((w - 1) / 2, (h - 1) / 2)` over the
/// half-diagonal (Diagonal: the corners are exactly color #2), the half
/// width and half height (Ellipse: the inscribed ellipse touches the sides),
/// or the larger half side (Circle), clamped at 1 beyond.
fn gradient_fraction(kind: GradientKind, i: usize, j: usize, w: usize, h: usize) -> f64 {
    let along = |p: usize, n: usize| {
        if n <= 1 {
            0.0
        } else {
            p as f64 / (n - 1) as f64
        }
    };
    match kind {
        GradientKind::Vertical => along(j, h),
        GradientKind::Horizontal => along(i, w),
        GradientKind::Radial(shape) => {
            let (rx, ry) = ((w as f64 - 1.0) / 2.0, (h as f64 - 1.0) / 2.0);
            let (dx, dy) = (i as f64 - rx, j as f64 - ry);
            let d = match shape {
                RadialShape::Diagonal => {
                    let r = (rx * rx + ry * ry).sqrt();
                    if r > 0.0 {
                        (dx * dx + dy * dy).sqrt() / r
                    } else {
                        0.0
                    }
                }
                RadialShape::Ellipse => {
                    let fx = if rx > 0.0 { dx / rx } else { 0.0 };
                    let fy = if ry > 0.0 { dy / ry } else { 0.0 };
                    (fx * fx + fy * fy).sqrt()
                }
                RadialShape::Circle => {
                    let r = rx.max(ry);
                    if r > 0.0 {
                        (dx * dx + dy * dy).sqrt() / r
                    } else {
                        0.0
                    }
                }
            };
            d.clamp(0.0, 1.0)
        }
    }
}

/// Gradient LUT: `((255-t)*c1 + t*c2) / 255` per channel.
pub fn gradient_lut(c1: Rgb, c2: Rgb) -> [Rgb; 256] {
    let mut t = [[0u8; 3]; 256];
    for (i, e) in t.iter_mut().enumerate() {
        for c in 0..3 {
            e[c] = (((255 - i as i32) * c1[c] as i32 + i as i32 * c2[c] as i32) / 255) as u8;
        }
    }
    t
}

/// Fill/Gradient.  Always relative to the ROI (the selection's bounding
/// box), committed through the selection mask by the caller.  `c1`/`c2` are
/// the Gradient dialog's color #1 and #2.
///
/// UX-146: the geometry is [`gradient_fraction`]'s (copy Photoshop):
/// color #1 at the top, left or center, color #2 reached exactly at the
/// bottom, right or border, so the far end is never one step short. Each
/// pixel is the exact mix rounded; [`gradient_dithered`] is the one the
/// commands use.
pub fn gradient(src: &Image, roi: Rect, kind: GradientKind, c1: Rgb, c2: Rgb) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    let (y0, h) = roi_rows(src, roi);
    for j in 0..h {
        for i in 0..w {
            let t = gradient_fraction(kind, i, j, w, h);
            let mut px = [0u8; 3];
            for c in 0..3 {
                let v = c1[c] as f64 + (c2[c] as f64 - c1[c] as f64) * t;
                px[c] = v.round().clamp(0.0, 255.0) as u8;
            }
            out.set(x0 + i, y0 + j, px);
        }
    }
    out
}

/// ROI rows in top-down numbering: (first row, count).
fn roi_rows(src: &Image, roi: Rect) -> (usize, usize) {
    let y0 = roi.y.min(src.h);
    let y1 = (roi.y + roi.h).min(src.h);
    (y0, y1.saturating_sub(y0))
}

/// 8×8 ordered-dither thresholds, 0..64.
const BAYER8: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

/// UX-96: the same gradient as [`gradient`] (same geometry, same
/// ends), but worked out in floating point and dithered: a gentle ramp of
/// a few levels no longer shows flat bands, as with Photoshop's gradient
/// (its Dither option is on by default). Where the colors are equal, or
/// at a pixel whose exact value is a whole level, the result is exact.
pub fn gradient_dithered(src: &Image, roi: Rect, kind: GradientKind, c1: Rgb, c2: Rgb) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    let (y0, h) = roi_rows(src, roi);
    for j in 0..h {
        let y = y0 + j;
        for i in 0..w {
            let t = gradient_fraction(kind, i, j, w, h);
            let thr = (BAYER8[y % 8][(x0 + i) % 8] as f64 + 0.5) / 64.0;
            let mut px = [0u8; 3];
            for c in 0..3 {
                let v = c1[c] as f64 + (c2[c] as f64 - c1[c] as f64) * t;
                px[c] = (v + thr - 1e-9).floor().clamp(0.0, 255.0) as u8;
            }
            out.set(x0 + i, y, px);
        }
    }
    out
}

/// UX-180: the Gradient tool's shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Along the drag.
    Linear,
    /// Outward from the start.
    Radial,
    /// Along the drag, both ways from the start.
    Reflected,
}

/// UX-180: a gradient from point `a` (color `c1`) to point `b` (color `c2`)
/// in `roi`, as Photoshop's Gradient tool: before the start `c1`, past the
/// end `c2`; dithered like [`gradient_dithered`]. Points are in pixels,
/// pixel centers at +0.5.
pub fn gradient_between(
    src: &Image,
    roi: Rect,
    a: (f64, f64),
    b: (f64, f64),
    shape: Shape,
    c1: Rgb,
    c2: Rgb,
) -> Image {
    let mut out = src.clone();
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (dx * dx + dy * dy).max(1e-9);
    for y in roi.y..(roi.y + roi.h).min(src.h) {
        for x in roi.x..(roi.x + roi.w).min(src.w) {
            let (px, py) = (x as f64 + 0.5 - a.0, y as f64 + 0.5 - a.1);
            let along = (px * dx + py * dy) / len2;
            let t = match shape {
                Shape::Linear => along,
                Shape::Reflected => along.abs(),
                Shape::Radial => ((px * px + py * py) / len2).sqrt(),
            }
            .clamp(0.0, 1.0);
            let thr = (BAYER8[y % 8][x % 8] as f64 + 0.5) / 64.0;
            let mut v = [0u8; 3];
            for c in 0..3 {
                let f = c1[c] as f64 + (c2[c] as f64 - c1[c] as f64) * t;
                v[c] = (f + thr - 1e-9).floor().clamp(0.0, 255.0) as u8;
            }
            out.set(x, y, v);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Pattern
// ---------------------------------------------------------------------------

/// Fill/Pattern/Tiled.  The pattern is an image file chosen with the
/// standard Open dialog (any readable format) and freed afterwards.  Tiles
/// are anchored at the image origin (bottom-left in bottom-up rows): pixel (x, yb) <- pattern
/// (x mod pw, yb mod ph), not at the ROI.
pub fn pattern_tiled(src: &Image, roi: Rect, pat: &Image) -> Image {
    let mut out = src.clone();
    if pat.w == 0 || pat.h == 0 {
        return out;
    }
    let (x0, w) = roi_x(src, roi);
    let (yb0, h) = roi_bu(src, roi);
    for yb in yb0..yb0 + h {
        let pyb = yb % pat.h;
        for x in x0..x0 + w {
            out.set(x, bu(src.h, yb), pat.get(x % pat.w, bu(pat.h, pyb)));
        }
    }
    out
}

/// Shared bilinear resampler of Scaled and Fitted: pattern window (offx, offy, winw, winh) stretched over the
/// whole image W×H, 4-bit fractional weights, `>>8` truncation; only the
/// ROI is written.  Two cached pattern rows with exact reload rules.
fn pattern_resample(
    src: &Image,
    roi: Rect,
    pat: &Image,
    offx: i64,
    offy: i64,
    winw: i64,
    winh: i64,
) -> Image {
    let mut out = src.clone();
    let (pw, ph) = (pat.w as i64, pat.h as i64);
    let (big_w, big_h) = (src.w as i64, src.h as i64);
    let (x0, w) = roi_x(src, roi);
    let (yb0, h) = roi_bu(src, roi);
    if pw == 0 || ph == 0 || w == 0 || h == 0 {
        return out;
    }
    let pat_row = |syb: i64| -> Vec<Rgb> {
        let mut v = pat.row(bu(pat.h, syb as usize)).to_vec();
        v.push(*v.last().unwrap()); // buf[pw] = buf[pw-1]
        v
    };
    // Two pattern row buffers, filled by the reloads below.
    let mut buf1 = vec![[0u8; 3]; pat.w + 1];
    let mut buf2 = vec![[0u8; 3]; pat.w + 1];
    let mut prev: i64 = -2;
    for yb in yb0..yb0 + h {
        let ybi = yb as i64;
        let sy = winh * ybi / big_h + offy;
        if sy != prev {
            if sy < ph {
                if sy == prev + 1 {
                    buf1.copy_from_slice(&buf2);
                } else {
                    buf1 = pat_row(sy);
                }
                if sy + 1 < ph {
                    buf2 = pat_row(sy + 1);
                }
            }
            prev = sy;
        }
        let fy = ((((winh * ybi) << 4) / big_h) & 15) as u32;
        let y = bu(src.h, yb);
        for x in x0..x0 + w {
            let xi = x as i64;
            let sx = (winw * xi / big_w + offx).min(pw) as usize;
            let fx = ((((winw * xi) << 4) / big_w) & 15) as u32;
            let w00 = (16 - fx) * (16 - fy);
            let w10 = fx * (16 - fy);
            let w01 = (16 - fx) * fy;
            let w11 = fx * fy;
            let sx1 = (sx + 1).min(pat.w); // sx < pw always in practice
            let mut px = [0u8; 3];
            for c in 0..3 {
                let s = w00 * buf1[sx][c] as u32
                    + w10 * buf1[sx1][c] as u32
                    + w01 * buf2[sx][c] as u32
                    + w11 * buf2[sx1][c] as u32;
                px[c] = ((s >> 8) & 0xff) as u8;
            }
            out.set(x, y, px);
        }
    }
    out
}

/// Fill/Pattern/Scaled: the pattern stretched
/// (bilinear, 1/16 steps) to the size of the whole image; the ROI shows the
/// corresponding part.
pub fn pattern_scaled(src: &Image, roi: Rect, pat: &Image) -> Image {
    pattern_resample(src, roi, pat, 0, 0, pat.w as i64, pat.h as i64)
}

/// Fill/Pattern/Fitted: like Scaled but the
/// pattern is first center-cropped to the image's aspect ratio
/// ("cover", aspect preserved): if ph*W > pw*H the window is pw × pw*H/W
/// at y offset (ph-winh)/2, else ph*W/H × ph at x offset (pw-winw)/2.
pub fn pattern_fitted(src: &Image, roi: Rect, pat: &Image) -> Image {
    let (pw, ph) = (pat.w as i64, pat.h as i64);
    let (big_w, big_h) = (src.w as i64, src.h as i64);
    if pw == 0 || ph == 0 || big_w == 0 || big_h == 0 {
        return src.clone();
    }
    let (offx, offy, winw, winh) = if ph * big_w > pw * big_h {
        let winh = pw * big_h / big_w;
        (0, (ph - winh) / 2, pw, winh)
    } else {
        let winw = ph * big_w / big_h;
        ((pw - winw) / 2, 0, winw, ph)
    };
    pattern_resample(src, roi, pat, offx, offy, winw, winh)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UX-180: linear runs from the start color to the end color along the
    /// drag (each end held beyond it), radial grows outward, reflected
    /// mirrors; only the roi changes.
    #[test]
    fn gradient_between_points() {
        let src = Image::new(100, 20, [7, 7, 7]);
        let all = Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 20,
        };
        let (black, white) = ([0, 0, 0], [255, 255, 255]);
        let g = gradient_between(
            &src,
            all,
            (20.0, 10.0),
            (80.0, 10.0),
            Shape::Linear,
            black,
            white,
        );
        assert_eq!(g.get(5, 10), black, "before the start");
        assert_eq!(g.get(95, 10), white, "past the end");
        assert!(
            (120..136).contains(&g.get(50, 10)[0]),
            "{:?}",
            g.get(50, 10)
        );
        assert!(g.get(35, 3)[0] < g.get(65, 3)[0], "rises along the drag");
        let r = gradient_between(
            &src,
            all,
            (50.0, 10.0),
            (70.0, 10.0),
            Shape::Radial,
            black,
            white,
        );
        assert!(r.get(50, 10)[0] < 20 && r.get(30, 10)[0] > 240 && r.get(70, 10)[0] > 240);
        let m = gradient_between(
            &src,
            all,
            (50.0, 10.0),
            (70.0, 10.0),
            Shape::Reflected,
            black,
            white,
        );
        assert!(
            (m.get(39, 10)[0] as i32 - m.get(60, 10)[0] as i32).abs() <= 2,
            "mirrored"
        );
        let half = gradient_between(
            &src,
            Rect {
                x: 0,
                y: 0,
                w: 50,
                h: 20,
            },
            (0.0, 0.0),
            (100.0, 0.0),
            Shape::Linear,
            black,
            white,
        );
        assert_eq!(half.get(70, 5), [7, 7, 7], "outside the roi kept");
    }

    #[test]
    fn plain_fills_roi_only() {
        let src = Image::new(3, 2, [1, 2, 3]);
        let out = fill_plain(
            &src,
            Rect {
                x: 1,
                y: 0,
                w: 2,
                h: 1,
            },
            [9, 8, 7],
        );
        assert_eq!(out.get(0, 0), [1, 2, 3]);
        assert_eq!(out.get(1, 0), [9, 8, 7]);
        assert_eq!(out.get(2, 1), [1, 2, 3]);
    }

    #[test]
    fn noise_coefficients() {
        let n = Noise::new(10, 400, 3, 3);
        assert_eq!(n.a, 38); // 64*exp(-0.5) = 38.8
        let n1 = Noise::new(10, 400, 1, 1);
        assert_eq!(n1.a, 0);
        assert_eq!(n1.amp, 400);
        // sqrt((1-38²/4096)²)*400 = (1-0.352539)*400 = 258.98
        assert_eq!(n.amp, 258);
    }

    #[test]
    fn fluctuated_is_deterministic_and_bounded() {
        let src = Image::new(20, 10, [0, 0, 0]);
        let mut r1 = LcgRand::new(1);
        let mut r2 = LcgRand::new(1);
        let a = fill_fluctuated(
            &src,
            src.rect(),
            [100, 150, 200],
            Fluctuation::default(),
            &mut r1,
        );
        let b = fill_fluctuated(
            &src,
            src.rect(),
            [100, 150, 200],
            Fluctuation::default(),
            &mut r2,
        );
        assert_eq!(a, b);
        // rand() consumption: (4 + rows) * (w + 11)
        let mut r3 = LcgRand::new(1);
        for _ in 0..(4 + 10) * (20 + 11) {
            r3.rand();
        }
        assert_eq!(r1.rand(), r3.rand());
        // the same offset d is added to all channels
        for p in &a.px {
            let d = p[0] as i32 - 100;
            assert_eq!(p[1] as i32 - 150, d);
            assert_eq!(p[2] as i32 - 200, d);
        }
        assert!(a.px.iter().any(|p| p[0] != 100));
    }

    #[test]
    fn mul_div_rounds() {
        assert_eq!(mul_div(3, 1, 2), 2);
        assert_eq!(mul_div(-3, 1, 2), -2);
        assert_eq!(mul_div(100, 255, 255), 100);
    }

    /// UX-146: Vertical runs top to bottom, and both ends are
    /// exactly the two colors, for every kind and in both the exact and
    /// the dithered gradient.
    #[test]
    fn gradient_runs_the_way_its_name_says_and_reaches_both_colors() {
        let src = Image::new(1, 4, [0, 0, 0]);
        let out = gradient(&src, src.rect(), GradientKind::Vertical, [0; 3], [255; 3]);
        assert_eq!(out.get(0, 0), [0, 0, 0], "color #1 at the top");
        assert_eq!(out.get(0, 1), [85, 85, 85]);
        assert_eq!(out.get(0, 2), [170, 170, 170]);
        assert_eq!(out.get(0, 3), [255, 255, 255], "color #2 at the bottom");
        let src = Image::new(11, 1, [0, 0, 0]);
        for f in [gradient, gradient_dithered] {
            let out = f(
                &src,
                src.rect(),
                GradientKind::Horizontal,
                [255, 0, 0],
                [0, 0, 255],
            );
            assert_eq!(out.get(0, 0), [255, 0, 0], "left is `from`");
            assert_eq!(out.get(10, 0), [0, 0, 255], "right is exactly `to`");
        }
        // A 21-row vertical, as in the report: top is `from`, bottom `to`.
        let src = Image::new(11, 21, [9, 9, 9]);
        for f in [gradient, gradient_dithered] {
            let out = f(&src, src.rect(), GradientKind::Vertical, [0; 3], [255; 3]);
            assert_eq!(out.get(5, 0), [0, 0, 0]);
            assert_eq!(out.get(5, 20), [255, 255, 255]);
        }
        // Radial: the center is `from`, the farthest corner exactly `to`.
        let src = Image::new(21, 11, [9, 9, 9]);
        for f in [gradient, gradient_dithered] {
            let out = f(
                &src,
                src.rect(),
                GradientKind::Radial(RadialShape::Diagonal),
                [0; 3],
                [255; 3],
            );
            assert_eq!(out.get(10, 5), [0, 0, 0]);
            for (x, y) in [(0, 0), (20, 0), (0, 10), (20, 10)] {
                assert_eq!(out.get(x, y), [255, 255, 255], "corner ({x}, {y})");
            }
        }
        // A one-pixel-wide area is all color #1; nothing divides by zero.
        let src = Image::new(1, 1, [0, 0, 0]);
        for kind in [
            GradientKind::Vertical,
            GradientKind::Horizontal,
            GradientKind::Radial(RadialShape::Diagonal),
            GradientKind::Radial(RadialShape::Ellipse),
            GradientKind::Radial(RadialShape::Circle),
        ] {
            assert_eq!(
                gradient(&src, src.rect(), kind, [7; 3], [200; 3]).get(0, 0),
                [7, 7, 7]
            );
        }
    }

    /// UX-96: a gentle ramp is dithered, not banded.
    #[test]
    fn a_gentle_gradient_is_dithered_not_banded() {
        let src = Image::new(64, 300, [0, 0, 0]);
        let (a, b) = ([0x7a, 0x9a, 0xd0], [0x8a, 0xa8, 0xdc]);
        let out = gradient_dithered(&src, src.rect(), GradientKind::Vertical, a, b);
        // The dither never strays more than one level from the exact value.
        for y in 0..300usize {
            let t = y as f64 / 299.0; // top-down fraction (UX-146)
            for x in 0..64usize {
                let got = out.get(x, y);
                for c in 0..3 {
                    let exact = a[c] as f64 + (b[c] as f64 - a[c] as f64) * t;
                    assert!((got[c] as f64 - exact).abs() < 1.0, "({x}, {y}) {got:?}");
                }
            }
        }
        assert_eq!(out.get(0, 0), a, "top-left pixel is exactly color #1");
        assert_eq!(out.get(0, 299), b, "bottom-left pixel is exactly color #2");
        // Inside a band the rows are not flat: two levels alternate.
        let mid = 158;
        let levels: std::collections::BTreeSet<u8> = (0..64).map(|x| out.get(x, mid)[0]).collect();
        assert!(levels.len() >= 2, "a row has {levels:?}");
        // The average of a row still follows the ramp.
        let avg = |y: usize| (0..64).map(|x| out.get(x, y)[0] as f64).sum::<f64>() / 64.0;
        let expect = 0x7a as f64 + 16.0 * mid as f64 / 299.0;
        assert!((avg(mid) - expect).abs() < 0.6, "{} vs {expect}", avg(mid));
        // Equal colors stay exactly equal.
        let flat = gradient_dithered(&src, src.rect(), GradientKind::Horizontal, a, a);
        assert!(flat.px.iter().all(|p| *p == a));
    }

    /// The dithered gradient draws the same picture as the engine's, inside
    /// a selection too (a sub-rectangle), whatever the kind: close to it
    /// everywhere inside, untouched outside.
    #[test]
    fn dithered_gradient_matches_the_engines_geometry() {
        let src = Image::new(90, 70, [9, 9, 9]);
        let roi = Rect {
            x: 10,
            y: 12,
            w: 50,
            h: 40,
        };
        for kind in [
            GradientKind::Vertical,
            GradientKind::Horizontal,
            GradientKind::Radial(RadialShape::Diagonal),
            GradientKind::Radial(RadialShape::Ellipse),
            GradientKind::Radial(RadialShape::Circle),
        ] {
            let (a, b) = ([0, 0, 0], [255, 255, 255]);
            let exact = gradient(&src, roi, kind, a, b);
            let dith = gradient_dithered(&src, roi, kind, a, b);
            let mut total = 0;
            for y in 0..70 {
                for x in 0..90 {
                    let inside = (10..60).contains(&x) && (12..52).contains(&y);
                    let (e, d) = (exact.get(x, y)[0] as i32, dith.get(x, y)[0] as i32);
                    if inside {
                        // UX-146: both share one geometry; the dither is
                        // within a level of the rounded exact value.
                        assert!((e - d).abs() <= 1, "{kind:?} ({x}, {y}): {e} vs {d}");
                        total += (e - d).abs();
                    } else {
                        assert_eq!(d, 9, "{kind:?} outside at ({x}, {y})");
                    }
                }
            }
            assert!(
                total < 6 * 50 * 40,
                "{kind:?}: mean difference {}",
                total / 2000
            );
        }
    }

    #[test]
    fn gradient_radial_center_and_corner() {
        let src = Image::new(5, 5, [0, 0, 0]);
        let out = gradient(
            &src,
            src.rect(),
            GradientKind::Radial(RadialShape::Diagonal),
            [0, 0, 0],
            [255, 0, 0],
        );
        assert_eq!(out.get(2, 2), [0, 0, 0]);
        // UX-146: the corner is exactly color #2 (it was one step short).
        assert_eq!(out.get(0, 0)[0], 255);
        // Halfway along the half-diagonal: (1, 1) is sqrt(2) of sqrt(8).
        assert_eq!(out.get(1, 1)[0], 128);
        let out = gradient(
            &src,
            src.rect(),
            GradientKind::Radial(RadialShape::Ellipse),
            [0, 0, 0],
            [255, 0, 0],
        );
        assert_eq!(out.get(0, 2)[0], 255); // the side's middle touches the ellipse
        assert_eq!(out.get(2, 0)[0], 255);
        assert_eq!(out.get(0, 0)[0], 255); // beyond it, clamped
        let out = gradient(
            &src,
            src.rect(),
            GradientKind::Radial(RadialShape::Circle),
            [0, 0, 0],
            [255, 0, 0],
        );
        assert_eq!(out.get(0, 2)[0], 255);
        assert_eq!(out.get(2, 1)[0], 128);
    }

    #[test]
    fn tiled_anchor_bottom_left() {
        let mut pat = Image::new(2, 2, [0, 0, 0]);
        pat.set(0, 1, [1, 1, 1]); // bottom-left of the pattern
        let src = Image::new(4, 3, [9, 9, 9]);
        let out = pattern_tiled(&src, src.rect(), &pat);
        assert_eq!(out.get(0, 2), [1, 1, 1]); // image bottom-left
        assert_eq!(out.get(2, 2), [1, 1, 1]);
        assert_eq!(out.get(0, 0), [1, 1, 1]); // yb = 2 -> pattern bu row 0
        assert_eq!(out.get(1, 2), [0, 0, 0]);
    }

    #[test]
    fn scaled_identity_size() {
        let mut pat = Image::new(3, 3, [0, 0, 0]);
        for (i, p) in pat.px.iter_mut().enumerate() {
            *p = [i as u8 * 10, 0, 0];
        }
        let src = Image::new(3, 3, [0, 0, 0]);
        let out = pattern_scaled(&src, src.rect(), &pat);
        assert_eq!(out, pat);
        let out = pattern_fitted(&src, src.rect(), &pat);
        assert_eq!(out, pat);
    }

    #[test]
    fn fitted_crops_center() {
        // pattern 4 wide x 2 high, image 2x2 -> window 2x2 at offx 1
        let mut pat = Image::new(4, 2, [0, 0, 0]);
        for y in 0..2 {
            for x in 0..4 {
                pat.set(x, y, [x as u8 * 50, 0, 0]);
            }
        }
        let src = Image::new(2, 2, [0, 0, 0]);
        let out = pattern_fitted(&src, src.rect(), &pat);
        assert_eq!(out.get(0, 0)[0], 50);
        assert_eq!(out.get(1, 1)[0], 100);
    }
}

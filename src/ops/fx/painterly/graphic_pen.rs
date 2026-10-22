//! Effects → Graphic pen.
//!
//! Every pixel is binarized against a threshold that is modulated by random
//! noise smeared along a short straight stroke, which gives the look of an
//! engraving / pen hatching at the chosen angle. See `specs/painterly.md`.
//!
//! Algorithm (per-pixel work selected by channel, see the spec):
//!
//! 1. Stroke kernel: `c = trunc(cos(angle·0.017444…)·4096)`,
//!    `s = trunc(sin(angle·0.017444…)·4096)` (the factor is 3.14/180, not
//!    π/180). `W = max(1, |c·len / 4096|)`, `H = max(1, |s·len / 4096|)`
//!    (C division, truncating). A `W×H` mask gets one DDA line drawn
//!    plus its end point: from `(0,0)` to `(W-1,H-1)` when `c` and
//!    `s` have the same sign, from `(0,H-1)` to `(W-1,0)` otherwise.
//! 2. Noise: an image of `(roi.w + W) × (roi.h + H)` pixels is filled row by
//!    row with `rand() & 255` for R, G, B (three calls per pixel), seeded
//!    with 1234 when "Freeze" is on (the default) or with
//!    [`GraphicPenParams::seed`] otherwise.
//! 3. For the pixel at ROI-local `(lx, ly)`, `n` = integer mean of the noise
//!    channel over the stroke pixels placed at `(lx+dx, ly+dy)` (the stroke's
//!    top-left corner sits on the pixel), `t = threshold·n / 128` and the
//!    processed value becomes `255` if `t < value` else `0`.
//!
//! Channels: RGB (each channel against its own noise channel), Red, Green,
//! Blue (that channel only, the others kept), Hue, Value, Saturation (via an
//! 8-bit HSV conversion, see [`rgb_to_hsv`] / [`hsv_to_rgb`]).

use crate::core::{Image, LcgRand, Rect, Rgb};

/// "Channel:" selector (parameter 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PenChannel {
    /// 0: R, G and B each binarized against its own noise channel.
    #[default]
    Rgb,
    /// 1: red only (noise R).
    Red,
    /// 2: green only (noise G).
    Green,
    /// 3: blue only (noise B).
    Blue,
    /// 4: hue (noise B). The hue is always set to 0 (red), see
    /// [`graphic_pen`].
    Hue,
    /// 5: HSV value binarized to 0/255 (noise G).
    Value,
    /// 6: HSV saturation binarized to 0/255 (noise R).
    Saturation,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraphicPenParams {
    /// "Angle (degrees)", parameter 2, default 45. Any integer (no
    /// clamp).
    pub angle: i32,
    /// "Strokes length", parameter 1, default 16 (pixels). The sign is
    /// irrelevant (the kernel size is an absolute value). `|len|` is
    /// clamped to [`MAX_STROKE_LENGTH`].
    pub stroke_length: i32,
    /// "Threshold", parameter 0, default 128. Scales the noise: the
    /// effective threshold
    /// is `threshold·n/128` with `n` the mean noise (~127 for long strokes).
    pub threshold: i32,
    /// "Channel", parameter 3, default RGB.
    pub channel: PenChannel,
    /// "Freeze", parameter 4, default on: the noise is seeded with 1234 so
    /// repeated runs give the same strokes.
    pub freeze: bool,
    /// Seed used when `freeze` is off; explicit for determinism.
    pub seed: u32,
}

impl Default for GraphicPenParams {
    fn default() -> Self {
        GraphicPenParams {
            angle: 45,
            stroke_length: 16,
            threshold: 128,
            channel: PenChannel::Rgb,
            freeze: true,
            seed: 0,
        }
    }
}

/// Seed of "Freeze".
pub const FROZEN_SEED: u32 = 1234;
/// Limit on `|stroke_length|` (kernel up to 4096×4096 pixels).
pub const MAX_STROKE_LENGTH: i32 = 4096;
/// Degrees → radians factor, 3.14/180.
const DEG: f64 = 0.017444444444444446;

/// The stroke kernel: size and the list of set mask pixels `(dx, dy)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub w: usize,
    pub h: usize,
    pub points: Vec<(usize, usize)>,
}

/// Stroke kernel (see the module docs).
///
/// For `sin == 0 && cos > 0` (angle 0 only, given the 3.14/180 factor) the
/// line is the horizontal `(0,0)-(W-1,0)`, as every other branch draws with
/// `H == 1`.
pub fn stroke_kernel(angle: i32, stroke_length: i32) -> Stroke {
    let len = stroke_length.unsigned_abs().min(MAX_STROKE_LENGTH as u32) as i64;
    let a = angle as f64 * DEG;
    let c = (a.cos() * 4096.0).trunc() as i64;
    let s = (a.sin() * 4096.0).trunc() as i64;
    // Multiply, then a truncating signed division by 4096, then `abs`.
    let w = ((c * len) / 4096).unsigned_abs().max(1) as usize;
    let h = ((s * len) / 4096).unsigned_abs().max(1) as usize;
    let (x1, y1, x2, y2) = if (s > 0 && c < 0) || (s < 0 && c > 0) {
        (0, h as i64 - 1, w as i64 - 1, 0)
    } else {
        (0, 0, w as i64 - 1, h as i64 - 1)
    };
    let mut points = Vec::with_capacity(w.max(h) + 1);
    line_dda(x1, y1, x2, y2, |x, y| points.push((x as usize, y as usize)));
    // The end point is set explicitly after the DDA (which excludes it).
    points.push((x2 as usize, y2 as usize));
    points.sort_unstable();
    points.dedup();
    Stroke { w, h, points }
}

/// A DDA line, as GDI's `LineDDA` (the end point is not reported).
fn line_dda(mut x: i64, mut y: i64, x2: i64, y2: i64, mut f: impl FnMut(i64, i64)) {
    let (mut dx, mut dy) = (x2 - x, y2 - y);
    let xadd = if dx < 0 {
        dx = -dx;
        -1
    } else {
        1
    };
    let yadd = if dy < 0 {
        dy = -dy;
        -1
    } else {
        1
    };
    if dx > dy {
        let mut err = 2 * dy - dx;
        let erradd = 2 * dy - 2 * dx;
        for _ in 0..dx {
            f(x, y);
            if err > 0 {
                y += yadd;
                err += erradd;
            } else {
                err += 2 * dy;
            }
            x += xadd;
        }
    } else {
        let mut err = 2 * dx - dy;
        let erradd = 2 * dx - 2 * dy;
        for _ in 0..dy {
            f(x, y);
            if err > 0 {
                x += xadd;
                err += erradd;
            } else {
                err += 2 * dx;
            }
            y += yadd;
        }
    }
}

/// Integer RGB → HSV: `h` in `0..0x600` (256 per sextant), `s` in
/// `0..=256` (note: 256 when the minimum component is 0), `v` = max.
pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (i32, i32, i32) {
    let (r, g, b) = (r as i32, g as i32, b as i32);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let v = max;
    if max == 0 {
        return (0, 0, v);
    }
    let s = ((max - min) << 8) / max;
    if s == 0 {
        return (0, 0, v);
    }
    let d = max - min;
    let rc = ((max - r) << 8) / d;
    let gc = ((max - g) << 8) / d;
    let bc = ((max - b) << 8) / d;
    let mut h = if r == max {
        bc - gc
    } else if g == max {
        rc - bc + 0x200
    } else {
        gc - rc + 0x400
    };
    if h < 0 {
        h += 0x600;
    }
    (h, s, v)
}

/// Integer HSV → RGB (inverse of [`rgb_to_hsv`]). `v` is reduced
/// to `v >> 2` for the products and the derived components are multiplied
/// back by 4, so they come out as multiples of 4.
pub fn hsv_to_rgb(h: i32, s: i32, v: i32) -> Rgb {
    if s == 0 {
        let v = v as u8;
        return [v, v, v];
    }
    let h = if h == 0x600 { 0 } else { h };
    let f = h & 0xff;
    let v4 = v >> 2;
    let p = ((256 - s) * v4) >> 8;
    let q = ((256 - ((f * s) >> 8)) * v4) >> 8;
    let t = ((256 - (((255 - f) * s) >> 8)) * v4) >> 8;
    let (r, g, b) = match h >> 8 {
        0 => (v, t * 4, p * 4),
        1 => (q * 4, v, p * 4),
        2 => (p * 4, v, t * 4),
        3 => (p * 4, q * 4, v),
        4 => (t * 4, p * 4, v),
        5 => (v, p * 4, q * 4),
        // Unreachable for h in 0..0x600.
        _ => (v, v, v),
    };
    [r as u8, g as u8, b as u8]
}

/// Streams the noise image row by row, keeping the last `h` rows.
struct Noise {
    rng: LcgRand,
    width: usize,
    rows: Vec<Vec<Rgb>>,
    generated: usize,
}

impl Noise {
    fn new(seed: u32, width: usize, keep: usize) -> Self {
        Noise {
            rng: LcgRand::new(seed),
            width,
            rows: vec![Vec::new(); keep],
            generated: 0,
        }
    }
    /// Makes rows `..upto` available.
    fn generate_until(&mut self, upto: usize) {
        let keep = self.rows.len();
        while self.generated < upto {
            let mut row = std::mem::take(&mut self.rows[self.generated % keep]);
            row.clear();
            for _ in 0..self.width {
                // SetPixel(x, y, rand, rand, rand) = (R, G, B).
                let r = self.rng.rand() as u8;
                let g = self.rng.rand() as u8;
                let b = self.rng.rand() as u8;
                row.push([r, g, b]);
            }
            self.rows[self.generated % keep] = row;
            self.generated += 1;
        }
    }
    #[inline]
    fn get(&self, x: usize, y: usize) -> Rgb {
        self.rows[y % self.rows.len()][x]
    }
}

/// Effective threshold `threshold·n/128`.
///
/// Clamped to 0..=255 (a threshold of 300 with `n = 127` acts like 255,
/// not like its low byte 41; negative thresholds act like 0).
#[inline]
fn effective_threshold(threshold: i32, n: i32) -> i32 {
    (((threshold as i64) * n as i64) / 128).clamp(0, 255) as i32
}

#[inline]
fn binarize(t: i32, value: i32) -> i32 {
    if t < value { 255 } else { 0 }
}

/// Graphic pen. Returns a copy of `src` with the pixels inside `roi`
/// processed.
///
/// Hue channel: the scaled threshold is compared with the hue and the hue
/// set to either `0x600` or `0`, which [`hsv_to_rgb`] treats identically,
/// so every pixel just gets hue 0 (red) with its saturation and value kept
/// — the noise and the threshold have no effect.
pub fn graphic_pen(src: &Image, roi: Rect, p: &GraphicPenParams) -> Image {
    let mut out = src.clone();
    let x0 = roi.x.min(src.w);
    let y0 = roi.y.min(src.h);
    let rw = roi.w.min(src.w - x0);
    let rh = roi.h.min(src.h - y0);
    if rw == 0 || rh == 0 {
        return out;
    }
    let stroke = stroke_kernel(p.angle, p.stroke_length);
    let count = stroke.points.len() as i32;
    let seed = if p.freeze { FROZEN_SEED } else { p.seed };
    let mut noise = Noise::new(seed, rw + stroke.w, stroke.h);

    for ly in 0..rh {
        noise.generate_until(ly + stroke.h);
        for lx in 0..rw {
            // Mean noise along the stroke (sum of noise·255 / (count·255)).
            let mut sum = [0i32; 3];
            for &(dx, dy) in &stroke.points {
                let n = noise.get(lx + dx, ly + dy);
                sum[0] += n[0] as i32;
                sum[1] += n[1] as i32;
                sum[2] += n[2] as i32;
            }
            let n = [sum[0] / count, sum[1] / count, sum[2] / count];
            let t = |c: usize| effective_threshold(p.threshold, n[c]);
            let x = x0 + lx;
            let y = y0 + ly;
            let [r, g, b] = src.get(x, y);
            let (ri, gi, bi) = (r as i32, g as i32, b as i32);
            let px: Rgb = match p.channel {
                PenChannel::Rgb => [
                    binarize(t(0), ri) as u8,
                    binarize(t(1), gi) as u8,
                    binarize(t(2), bi) as u8,
                ],
                PenChannel::Red => [binarize(t(0), ri) as u8, g, b],
                PenChannel::Green => [r, binarize(t(1), gi) as u8, b],
                PenChannel::Blue => [r, g, binarize(t(2), bi) as u8],
                PenChannel::Hue => {
                    let (h, s, v) = rgb_to_hsv(r, g, b);
                    // `t·1536/255 < h ? 0x600 : 0` — both mean hue 0.
                    let th = t(2) * 0x600 / 255;
                    let h = if th < h { 0x600 } else { 0 };
                    hsv_to_rgb(h, s, v)
                }
                PenChannel::Value => {
                    let (h, s, v) = rgb_to_hsv(r, g, b);
                    hsv_to_rgb(h, s, binarize(t(1), v))
                }
                PenChannel::Saturation => {
                    let (h, s, v) = rgb_to_hsv(r, g, b);
                    hsv_to_rgb(h, binarize(t(0), s), v)
                }
            };
            out.set(x, y, px);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let v = ((x + y) * 255 / (w + h).max(2)) as u8;
                img.set(x, y, [v, 255 - v, (x * 7 % 256) as u8]);
            }
        }
        img
    }

    #[test]
    fn kernel_45_degrees() {
        // cos/sin(45·0.0174444)·4096 = 2897 / 2895 → 11×11, main diagonal.
        let k = stroke_kernel(45, 16);
        assert_eq!((k.w, k.h), (11, 11));
        assert_eq!(k.points, (0..11).map(|i| (i, i)).collect::<Vec<_>>());
    }

    #[test]
    fn kernel_135_degrees_is_anti_diagonal() {
        let k = stroke_kernel(135, 16);
        assert_eq!((k.w, k.h), (11, 11));
        assert!(k.points.contains(&(0, 10)) && k.points.contains(&(10, 0)));
        assert_eq!(k.points.len(), 11);
    }

    #[test]
    fn kernel_angle_0_and_tiny() {
        let k = stroke_kernel(0, 16);
        assert_eq!((k.w, k.h), (16, 1));
        assert_eq!(k.points.len(), 16);
        let k = stroke_kernel(30, 0);
        assert_eq!((k.w, k.h, k.points.len()), (1, 1, 1));
        let k = stroke_kernel(i32::MIN, i32::MIN);
        assert!(k.w <= MAX_STROKE_LENGTH as usize && k.h <= MAX_STROKE_LENGTH as usize);
    }

    #[test]
    fn hsv_known_values() {
        assert_eq!(rgb_to_hsv(255, 0, 0), (0, 256, 255));
        assert_eq!(rgb_to_hsv(0, 0, 255), (0x400, 256, 255));
        assert_eq!(rgb_to_hsv(10, 10, 10), (0, 0, 10));
        assert_eq!(hsv_to_rgb(0, 256, 255), [255, 0, 0]);
        assert_eq!(hsv_to_rgb(0x400, 256, 255), [0, 0, 255]);
        assert_eq!(hsv_to_rgb(0x200, 0, 77), [77, 77, 77]);
    }

    #[test]
    fn hue_mode_turns_blue_red() {
        let src = Image::new(4, 4, [0, 0, 255]);
        let p = GraphicPenParams {
            channel: PenChannel::Hue,
            ..Default::default()
        };
        let out = graphic_pen(&src, src.rect(), &p);
        assert!(out.px.iter().all(|&c| c == [255, 0, 0]));
    }

    #[test]
    fn zero_threshold_binarises_on_nonzero() {
        let mut src = Image::new(5, 3, [10, 0, 200]);
        src.set(0, 0, [0, 0, 0]);
        let p = GraphicPenParams {
            threshold: 0,
            ..Default::default()
        };
        let out = graphic_pen(&src, src.rect(), &p);
        assert_eq!(out.get(0, 0), [0, 0, 0]);
        assert_eq!(out.get(4, 2), [255, 0, 255]);
    }

    #[test]
    fn deterministic_and_seeded() {
        let src = gradient(40, 30);
        let p = GraphicPenParams::default();
        assert_eq!(
            graphic_pen(&src, src.rect(), &p),
            graphic_pen(&src, src.rect(), &p)
        );
        let a = GraphicPenParams {
            freeze: false,
            seed: 7,
            ..Default::default()
        };
        let b = GraphicPenParams {
            seed: 8,
            ..a.clone()
        };
        assert_ne!(
            graphic_pen(&src, src.rect(), &a),
            graphic_pen(&src, src.rect(), &b)
        );
    }

    #[test]
    fn outside_roi_untouched() {
        let src = gradient(30, 20);
        let roi = Rect {
            x: 5,
            y: 4,
            w: 10,
            h: 8,
        };
        for ch in [PenChannel::Rgb, PenChannel::Hue, PenChannel::Saturation] {
            let p = GraphicPenParams {
                channel: ch,
                ..Default::default()
            };
            let out = graphic_pen(&src, roi, &p);
            for y in 0..src.h {
                for x in 0..src.w {
                    if !roi.contains(x, y) {
                        assert_eq!(out.get(x, y), src.get(x, y));
                    }
                }
            }
        }
    }

    #[test]
    fn odd_sizes_do_not_panic() {
        for (w, h) in [(1, 1), (1, 9), (9, 1), (2, 3)] {
            let src = gradient(w, h);
            for ch in [
                PenChannel::Rgb,
                PenChannel::Red,
                PenChannel::Green,
                PenChannel::Blue,
                PenChannel::Hue,
                PenChannel::Value,
                PenChannel::Saturation,
            ] {
                for (angle, len) in [(45, 16), (-30, 1000), (90, 0), (0, -5)] {
                    let p = GraphicPenParams {
                        angle,
                        stroke_length: len,
                        channel: ch,
                        threshold: i32::MAX,
                        ..Default::default()
                    };
                    let _ = graphic_pen(&src, src.rect(), &p);
                }
            }
            let edge = Rect {
                x: w - 1,
                y: h - 1,
                w: 10,
                h: 10,
            };
            let _ = graphic_pen(&src, edge, &GraphicPenParams::default());
            let _ = graphic_pen(
                &src,
                Rect {
                    x: w + 3,
                    y: 0,
                    w: 2,
                    h: 2,
                },
                &GraphicPenParams::default(),
            );
        }
    }

    #[test]
    fn default_output_is_binary_and_follows_brightness() {
        let mut src = Image::new(64, 16, [0, 0, 0]);
        for y in 0..16 {
            for x in 0..64 {
                let v = (x * 4) as u8;
                src.set(x, y, [v, v, v]);
            }
        }
        let out = graphic_pen(&src, src.rect(), &GraphicPenParams::default());
        assert!(out.px.iter().all(|c| c.iter().all(|&v| v == 0 || v == 255)));
        let white = |x0: usize, x1: usize| {
            (0..16)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|&(x, y)| out.get(x, y)[0] == 255)
                .count()
        };
        // Dark side mostly black, bright side mostly white.
        assert!(white(0, 16) < white(48, 64));
        assert!(white(0, 8) < 20);
        assert!(white(56, 64) > 100);
    }
}

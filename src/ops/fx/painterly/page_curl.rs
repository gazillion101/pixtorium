//! Effects → Page Curl.
//!
//! The processed rectangle is rolled up like a sheet of paper around a cone
//! whose apex sits at one corner of the rectangle. The roll ends in a circle
//! of radius `r` (the cross-section of the cone's open end); the part of the
//! sheet that has been rolled away reveals the background color, the outer
//! side of the roll shows the image darkened toward its rim, and the
//! visible back side of the sheet gets banded "metallic" shading. A cheap
//! 8-neighbor average smooths every place where the region changes along a
//! row.
//!
//! Parts: a geometry routine per direction, a row routine, a per-pixel
//! classifier per direction and the back-side shading. Golden tests below;
//! see `specs/painterly.md`.
//!
//! Coordinates: the effect works in its work area, whose row 0 is the
//! *bottom* row (bottom-up order, matching the direction icons). Here `xw = x - roi.x`, `yw = roi.h - 1 - (y - roi.y)`.

use crate::core::{Image, Rect, Rgb};

/// Which corner of the rectangle is peeled and where the apex of the roll
/// sits. Names are `<revealed corner>From<side of the apex>`, in the usual
/// top-down image orientation. The discriminant is the direction code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CurlDirection {
    /// 0: apex at the bottom-left corner, roll along the left
    /// edge, the top-left area is revealed.
    TopLeftFromBottom = 0,
    /// 1: apex at the top-right corner, roll along the top edge,
    /// the top-left area is revealed.
    TopLeftFromRight = 1,
    /// 2: apex bottom-right, roll along the bottom edge, the
    /// bottom-left area is revealed.
    BottomLeftFromRight = 2,
    /// 3: apex top-left, roll along the left edge, the
    /// bottom-left area is revealed.
    BottomLeftFromTop = 3,
    /// 4: apex bottom-right, roll along the right edge, the
    /// top-right area is revealed.
    TopRightFromBottom = 4,
    /// 5: apex top-left, roll along the top edge, the top-right
    /// area is revealed.
    TopRightFromLeft = 5,
    /// 6: apex bottom-left, roll along the bottom edge, the
    /// bottom-right area is revealed.
    BottomRightFromLeft = 6,
    /// 7 (default): apex top-right, roll along the right edge,
    /// the bottom-right area is revealed.
    #[default]
    BottomRightFromTop = 7,
}

impl CurlDirection {
    pub const ALL: [CurlDirection; 8] = [
        CurlDirection::TopLeftFromBottom,
        CurlDirection::TopLeftFromRight,
        CurlDirection::BottomLeftFromRight,
        CurlDirection::BottomLeftFromTop,
        CurlDirection::TopRightFromBottom,
        CurlDirection::TopRightFromLeft,
        CurlDirection::BottomRightFromLeft,
        CurlDirection::BottomRightFromTop,
    ];

    /// From the direction code 0..=7. Out-of-range codes give the default.
    pub fn from_code(c: u32) -> Self {
        Self::ALL.get(c as usize).copied().unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageCurlParams {
    /// "Curl phase" 1..=99 (default 10). The roll's half-angle is `phase · π/200`.
    pub phase: u32,
    /// "Direction" (default 7).
    pub direction: CurlDirection,
    /// Background color shown where the sheet is rolled away (default
    /// black).
    pub background: Rgb,
}

impl Default for PageCurlParams {
    fn default() -> Self {
        PageCurlParams {
            phase: 10,
            direction: CurlDirection::default(),
            background: [0, 0, 0],
        }
    }
}

pub const PHASE_MIN: u32 = 1;
pub const PHASE_MAX: u32 = 99;

/// Round to f32 (a single-precision store).
#[inline]
fn f32r(v: f64) -> f64 {
    v as f32 as f64
}

/// `floor()` then truncation to an integer. Saturates instead of wrapping for absurd sizes.
#[inline]
fn floor_i(v: f64) -> i64 {
    let f = v.floor();
    if f.is_nan() { 0 } else { f as i64 }
}

/// Geometry computed once per run.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Geometry {
    /// The tangent points P1 = (p0, p1), P2 = (p2, p3)
    /// and the circle center (p4, p5), work-area coordinates, floored.
    p: [i64; 6],
    /// `floor(r)`.
    ri: i64,
    /// Slopes ×1024 (f32) of the rays from the apex through P1 and P2.
    k30: f64,
    k34: f64,
}

/// 0.01570799946784973f ≈ π/200.
const K_ANGLE: f32 = 0.015_708;
/// 0.21220658719539642f = 2/(3π): radius factor for directions 0, 3, 4, 7.
const K_RADIUS_H: f32 = 0.212_206_59;
/// 0.28937262296676636f: radius factor for directions 1, 2, 5, 6.
const K_RADIUS_W: f32 = 0.289_372_62;
const F01: f32 = 0.1;

fn geometry(phase: u32, dir: usize, w: i64, h: i64) -> Geometry {
    let use_w = matches!(dir, 1 | 2 | 5 | 6);
    let s = if use_w { w } else { h };
    let kf = if use_w { K_RADIUS_W } else { K_RADIUS_H } as f64;
    let sf = s as f64;
    // A: distance of the circle center from the apex, along the edge.
    let a = f32r((phase as f64 * K_ANGLE as f64).tan() * sf);
    let half = (s / 2) as f64;
    let ak = a * kf;
    let r = f32r(if ak <= half { ak } else { half });
    let ri = floor_i(r);
    let dd = sf - r; // exact, kept in double precision
    let df = f32r(dd); // the stored float copy
    let al = (a / dd).atan();
    let alf = f32r(al);
    let be = ((al.cos() / df) * r).clamp(-1.0, 1.0).asin();
    let bef = f32r(be);
    // The routines differ in which intermediates were rounded to float
    // before cos/sin; kept per direction so that the floors match the
    // golden results.
    let g1 = be + alf;
    let g2 = bef + alf;
    let dl = alf - bef;
    let dlf = f32r(dl);
    let (cg, sg) = match dir {
        0 | 3 => (f32r(g1).cos(), f32r(g1).sin()),
        1 | 2 => (g1.cos(), f32r(g1).sin()),
        _ => (g2.cos(), f32r(g2).sin()),
    };
    let (cd, sd) = match dir {
        0 | 3 | 4 | 7 => (dl.cos(), dlf.sin()),
        _ => (dlf.cos(), dl.sin()),
    };
    let (wf, hf) = (w as f64, h as f64);
    let ratio = |n: i64, d: i64| n as f64 / d as f64;
    let (p, k30, k34);
    match dir {
        0 => {
            p = [
                floor_i(a + r * cg),
                floor_i(df - r * sg),
                floor_i(a - r * cd),
                floor_i(df + r * sd),
                floor_i(a),
                floor_i(df),
            ];
            k30 = ratio(p[0], p[1] + 1);
            k34 = ratio(p[2], p[3] + 1);
        }
        1 => {
            let ha = hf - a;
            p = [
                floor_i((cg + 1.0) * r),
                floor_i(ha - r * sg),
                floor_i((1.0 - sd) * r),
                floor_i(ha + r * cd),
                floor_i(r),
                floor_i(ha),
            ];
            k30 = ratio(w - p[0], h - p[1] + 1);
            k34 = ratio(w - p[2], h - p[3] + 1);
        }
        2 => {
            p = [
                floor_i((cg + 1.0) * r),
                floor_i(r * sg + a),
                floor_i((1.0 - sd) * r),
                floor_i(a - r * cd),
                floor_i(r),
                floor_i(a),
            ];
            k30 = ratio(w - p[0], p[1] + 1);
            k34 = ratio(w - p[2], p[3] + 1);
        }
        3 => {
            p = [
                floor_i(r * cg + a),
                floor_i((sg + 1.0) * r),
                floor_i(a - r * cd),
                floor_i((1.0 - sd) * r),
                floor_i(a),
                floor_i(r),
            ];
            k30 = ratio(p[0], h - p[1] + 1);
            k34 = ratio(p[2], h - p[3] + 1);
        }
        4 => {
            let wa = wf - a;
            p = [
                floor_i(wa - r * cg),
                floor_i(df - r * sg),
                floor_i(wa + r * cd),
                floor_i(df + r * sd),
                floor_i(wa),
                floor_i(df),
            ];
            k30 = ratio(w - p[0], p[1] + 1);
            k34 = ratio(w - p[2], p[3] + 1);
        }
        5 => {
            let ha = hf - a;
            p = [
                floor_i(df - r * cg),
                floor_i(ha - r * sg),
                floor_i(df + r * sd),
                floor_i(ha + r * cd),
                floor_i(df),
                floor_i(ha),
            ];
            k30 = ratio(p[0], h - p[1] + 1);
            k34 = ratio(p[2], h - p[3] + 1);
        }
        6 => {
            p = [
                floor_i(df - r * cg),
                floor_i(a + r * sg),
                floor_i(df + r * sd),
                floor_i(a - r * cd),
                floor_i(df),
                floor_i(a),
            ];
            k30 = ratio(p[0], p[1] + 1);
            k34 = ratio(p[2], p[3] + 1);
        }
        _ => {
            let wa = wf - a;
            p = [
                floor_i(wa - r * cg),
                floor_i((sg + 1.0) * r),
                floor_i(wa + r * cd),
                floor_i((1.0 - sd) * r),
                floor_i(wa),
                floor_i(r),
            ];
            k30 = ratio(w - p[0], h - p[1] + 1);
            k34 = ratio(w - p[2], h - p[3] + 1);
        }
    }
    Geometry {
        p,
        ri,
        k30: f32r(k30 * 1024.0),
        k34: f32r(k34 * 1024.0),
    }
}

/// Back-side shading: piecewise-linear bands of
/// `u = 1 - t` (`t` = position across the roll, 0 at the P2 ray).
fn back_shade(t: f64) -> i64 {
    let u = f32r(1.0 - t);
    let v = if u < 0.075 {
        u * 666.7 + 50.0
    } else if u < 0.125 {
        (u - F01 as f64).abs() * 500.0 + 50.0
    } else if u < 0.375 {
        (u - 0.25).abs() * 800.0
    } else if u < 0.625 {
        (u - 0.5).abs() * -1240.0 + 255.0
    } else if u < 0.875 {
        (u - 0.75).abs() * 500.0 + 50.0
    } else if u < 0.93 {
        (u - 0.9025f32 as f64).abs() * -1818.2 + 150.0
    } else {
        (u - 0.93f32 as f64) * -1400.0 + 100.0
    };
    floor_i(v)
}

/// Region codes of the classifier.
type Region = u8;

/// Per-direction classifier and shader.
struct Mapper {
    g: Geometry,
    dir: usize,
    w: i64,
    h: i64,
}

impl Mapper {
    /// `src`: the channel value; `left`: the previous output pixel of the row for the pixel itself, the
    /// neighbor's own value when antialiasing; `bg`: background channel.
    /// `(x, y)`: work-area coordinates relative to the rectangle.
    fn map(&self, src: u8, left: i64, bg: u8, x: i64, y: i64) -> (i64, Region) {
        let g = &self.g;
        let d = self.dir;
        let (w, h) = (self.w, self.h);
        let num = if matches!(d, 1 | 2 | 4 | 7) { w - x } else { x };
        let den = if matches!(d, 1 | 3 | 5 | 7) {
            h - y + 1
        } else {
            y + 1
        };
        // den is 0 only for a neighbor one pixel outside the rectangle;
        // f64 division then gives ±inf/NaN.
        let q = f32r(num as f64 / den as f64 * 1024.0);
        let dx = x - g.p[4];
        let dy = y - g.p[5];
        let outside_circle =
            dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy)) > g.ri.saturating_mul(g.ri);
        let plus = matches!(d, 0 | 3 | 4 | 7);
        let (t, beyond, back_q) = if plus {
            let t = f32r((q - g.k34) / ((g.k30 - g.k34) + F01 as f64));
            // Unordered (NaN) counts as "below".
            (t, g.k30 < q || q.is_nan(), g.k34 < q || q.is_nan())
        } else {
            let t = f32r((g.k34 - q) / ((g.k34 - g.k30) + F01 as f64));
            (t, g.k30 > q, g.k34 > q)
        };
        if beyond {
            // Region 0: the flat, untouched part of the sheet.
            return (src as i64, 0);
        }
        let p = &g.p;
        let (on_back, in_bg) = match d {
            0 => (p[0] > x && p[3] > y, x < p[4]),
            1 => (p[1] < y && p[2] < x, y > p[5]),
            2 => (p[1] > y && p[2] < x, y < p[5]),
            3 => (p[0] > x && p[3] < y, x < p[4]),
            4 => (p[0] < x && p[3] > y, x > p[4]),
            5 => (p[1] < y && p[2] > x, y > p[5]),
            6 => (p[1] > y && p[2] > x, y < p[5]),
            _ => (p[0] < x && p[3] < y, x > p[4]),
        };
        if on_back && back_q && outside_circle {
            // Region 1: back of the sheet on the roll.
            let sum = left + (src >> 1) as i64 + 2 * back_shade(t);
            let v = (sum as u32) / 3; // unsigned division
            return (v.min(255) as i64, 1);
        }
        if in_bg && outside_circle {
            // Region 2: revealed background.
            return (bg as i64, 2);
        }
        // Region 3: outside of the roll and its end circle, darkened as
        // sqrt(t). For t < 0 (or not finite) the factor is 0.
        let tt = if t.is_finite() && t > 0.0 { t } else { 0.0 };
        (floor_i(tt.sqrt() * src as f64), 3)
    }
}

/// Page Curl.
///
/// Per row of the rectangle, left to right, with `prev` = the previous
/// output pixel (initially the source pixel at the row's left edge) and
/// `prev_region` = 0:
/// 1. classify and shade the pixel, per channel ([`Mapper::map`]);
/// 2. if the region differs from `prev_region`, remember it and replace
///    every channel by `(prev + Σ map(n)) >> 3` over the 7 neighbors other
///    than the left one (each mapped with its own value as `left`); the
///    center pixel itself is not included.
///
/// Matches the golden results on random images, ROIs, phases and
/// directions (≈ 1 pixel in 5000 differs by ±1 because of extended vs.
/// IEEE double rounding).
pub fn page_curl(src: &Image, roi: Rect, params: &PageCurlParams) -> Image {
    let mut out = src.clone();
    if src.w == 0 || src.h == 0 || roi.is_empty() || roi.x >= src.w || roi.y >= src.h {
        return out;
    }
    let (rx0, ry0) = (roi.x, roi.y);
    let rw = roi.w.min(src.w - rx0);
    let rh = roi.h.min(src.h - ry0);
    let phase = params.phase.clamp(PHASE_MIN, PHASE_MAX);
    let dir = params.direction as usize;
    let (w, h) = (rw as i64, rh as i64);
    let m = Mapper {
        g: geometry(phase, dir, w, h),
        dir,
        w,
        h,
    };
    // Channels are independent, so their order does not matter.
    let bg = params.background;
    // Neighbor offsets in work-area coordinates (the left one, (-1, 0), is
    // replaced by the previous output pixel).
    const NEIGHBORS: [(i64, i64); 7] =
        [(-1, -1), (0, -1), (1, -1), (1, 0), (-1, 1), (0, 1), (1, 1)];
    // Work-area (xw, yw) → image pixel. Rows/columns outside the image are
    // clamped.
    let fetch = |xw: i64, yw: i64| -> Rgb {
        let xi = rx0 as i64 + xw;
        let yi = ry0 as i64 + (h - 1 - yw);
        src.get_clamped(xi as isize, yi as isize)
    };
    for iy in 0..rh {
        let y_img = ry0 + iy;
        let yw = h - 1 - iy as i64;
        let p0 = src.get(rx0, y_img);
        let mut prev = [p0[0] as i64, p0[1] as i64, p0[2] as i64];
        let mut prev_region: Region = 0;
        for ix in 0..rw {
            let xw = ix as i64;
            let s = src.get(rx0 + ix, y_img);
            let mut res = [0i64; 3];
            let mut region = 0;
            for c in 0..3 {
                let (v, r) = m.map(s[c], prev[c], bg[c], xw, yw);
                res[c] = v;
                region = r;
            }
            if region != prev_region {
                prev_region = region;
                let nb = NEIGHBORS.map(|(dx, dy)| (fetch(xw + dx, yw + dy), xw + dx, yw + dy));
                for c in 0..3 {
                    let mut acc = prev[c];
                    for &(p, nx, ny) in &nb {
                        acc += m.map(p[c], p[c] as i64, bg[c], nx, ny).0;
                    }
                    res[c] = acc >> 3;
                }
            }
            // All values are 0..=255 here.
            let o: Rgb = [res[0] as u8, res[1] as u8, res[2] as u8];
            out.set(rx0 + ix, y_img, o);
            prev = [o[0] as i64, o[1] as i64, o[2] as i64];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pat(w: usize, h: usize) -> Image {
        let mut im = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                im.set(
                    x,
                    y,
                    [
                        ((x * 37 + y * 11) % 256) as u8,
                        ((x * 5 + y * 29 + 7) % 256) as u8,
                        ((x * x + 3 * y * y + 13) % 256) as u8,
                    ],
                );
            }
        }
        im
    }

    fn fnv(img: &Image) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for p in &img.px {
            for &b in p {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    fn params(phase: u32, d: usize) -> PageCurlParams {
        PageCurlParams {
            phase,
            direction: CurlDirection::ALL[d],
            background: [200, 100, 50],
        }
    }

    /// FNV-1a of the whole 16×12 output of `pat`, background (200,100,50),
    /// golden reference results. `true` = whole image as ROI,
    /// `false` = ROI (3,2) 9×7.
    const GOLDEN: &[(usize, u32, bool, u64)] = &[
        (0, 1, true, 0x5f944573226366e7),
        (0, 10, true, 0xe089c8d7b4fe9d11),
        (0, 35, true, 0x67e4cc52390a6019),
        (0, 60, true, 0x472418d4e8d3834e),
        (0, 99, true, 0x23f4f71619343b18),
        (0, 40, false, 0xcf7639070ac62d35),
        (1, 1, true, 0x25d0428e991c23c1),
        (1, 10, true, 0x71bc9ec376a6086d),
        (1, 35, true, 0xcf2dc9ee8db1a7dc),
        (1, 60, true, 0x1f1797909b6ca2a1),
        (1, 99, true, 0xcd67e114373ee068),
        (1, 40, false, 0x41eb37ab1d615175),
        (2, 1, true, 0x5e756c87945faf19),
        (2, 10, true, 0x0260cb2c83dff3b8),
        (2, 35, true, 0x45bee1abd56cf9e9),
        (2, 60, true, 0x3962e52ec1421acf),
        (2, 99, true, 0xcd67e114373ee068),
        (2, 40, false, 0xd8bf2f9e9941d8d1),
        (3, 1, true, 0xbc0f1580831b56b6),
        (3, 10, true, 0x1c5f7e34d6839481),
        (3, 35, true, 0x62d16f0dcc6dafab),
        (3, 60, true, 0x163c5653e3945f3e),
        (3, 99, true, 0xcd67e114373ee068),
        (3, 40, false, 0xe9640ea85f02fe9a),
        (4, 1, true, 0xf8cf6e6da0cdeb81),
        (4, 10, true, 0x2d9e35fad02211f4),
        (4, 35, true, 0x3468551313bd17ae),
        (4, 60, true, 0x4cb6efddf03600f5),
        (4, 99, true, 0xeb269cfd9b4db143),
        (4, 40, false, 0x155a6d47f141d97a),
        (5, 1, true, 0x28284efe5bc24238),
        (5, 10, true, 0x80443d2fedec337f),
        (5, 35, true, 0x230415fd04e812f6),
        (5, 60, true, 0x111224856864147b),
        (5, 99, true, 0x5bb2afad823c5fbc),
        (5, 40, false, 0x4fe433e3ba2f0637),
        (6, 1, true, 0xecc6afaf376bd04f),
        (6, 10, true, 0xe35620bd43fd1cab),
        (6, 35, true, 0xb05dae06597b0410),
        (6, 60, true, 0x7256089a36947914),
        (6, 99, true, 0xb5105a23029e1729),
        (6, 40, false, 0x0d070640a6216199),
        (7, 1, true, 0xe19a62af30613c13),
        (7, 10, true, 0x6f12ff2ab8ed69f1),
        (7, 35, true, 0x64b5f7bbfb6eb63e),
        (7, 60, true, 0x3eb9cfefed21b422),
        (7, 99, true, 0xcd67e114373ee068),
        (7, 40, false, 0x28fbe3c6a0197426),
    ];

    #[test]
    fn matches_the_golden_results() {
        let src = pat(16, 12);
        let mut bad = vec![];
        for &(d, ph, full, want) in GOLDEN {
            let roi = if full {
                src.rect()
            } else {
                Rect {
                    x: 3,
                    y: 2,
                    w: 9,
                    h: 7,
                }
            };
            let got = fnv(&page_curl(&src, roi, &params(ph, d)));
            if got != want {
                bad.push((d, ph, full));
            }
        }
        assert!(bad.is_empty(), "mismatches: {bad:?}");
    }

    /// 9×7 `pat`, phase 30, direction 7, golden reference output.
    const GOLDEN_9X7: [u8; 189] = [
        0, 7, 13, 37, 12, 14, 74, 17, 17, 111, 22, 22, 148, 27, 29, 185, 32, 38, 222, 37, 49, 3,
        42, 62, 113, 78, 61, 11, 36, 16, 48, 41, 17, 85, 46, 20, 122, 51, 25, 159, 56, 32, 196, 61,
        41, 233, 66, 52, 159, 82, 68, 142, 92, 68, 22, 65, 25, 59, 70, 26, 96, 75, 29, 133, 80, 34,
        170, 85, 41, 207, 90, 50, 244, 95, 61, 175, 99, 69, 166, 103, 65, 33, 94, 40, 70, 99, 41,
        107, 104, 44, 144, 109, 49, 181, 114, 56, 218, 119, 65, 161, 117, 84, 130, 131, 113, 176,
        106, 65, 44, 123, 61, 81, 128, 62, 118, 133, 65, 155, 138, 70, 192, 143, 77, 167, 144, 99,
        130, 146, 121, 158, 118, 80, 200, 100, 50, 55, 152, 88, 92, 157, 89, 129, 162, 92, 166,
        167, 97, 177, 158, 105, 153, 141, 98, 118, 141, 117, 174, 111, 67, 200, 100, 50, 66, 181,
        121, 103, 186, 122, 140, 191, 125, 177, 196, 130, 169, 159, 108, 152, 125, 88, 170, 120,
        80, 200, 100, 50, 200, 100, 50,
    ];

    #[test]
    fn known_pixels_direction7() {
        let got = page_curl(
            &pat(9, 7),
            Rect {
                x: 0,
                y: 0,
                w: 9,
                h: 7,
            },
            &params(30, 7),
        );
        let flat: Vec<u8> = got.px.iter().flat_map(|p| p.iter().copied()).collect();
        assert_eq!(flat.as_slice(), &GOLDEN_9X7[..]);
    }

    #[test]
    fn deterministic_and_roi_respected() {
        let src = pat(20, 15);
        let roi = Rect {
            x: 4,
            y: 3,
            w: 10,
            h: 8,
        };
        for d in 0..8 {
            let p = params(50, d);
            let a = page_curl(&src, roi, &p);
            assert_eq!(a, page_curl(&src, roi, &p));
            for y in 0..src.h {
                for x in 0..src.w {
                    if !roi.contains(x, y) {
                        assert_eq!(a.get(x, y), src.get(x, y));
                    }
                }
            }
        }
    }

    #[test]
    fn tiny_and_edge_cases_do_not_panic() {
        for &(w, h) in &[(1, 1), (1, 7), (7, 1), (2, 2), (3, 1)] {
            let src = pat(w, h);
            for d in 0..8 {
                for ph in [0, 1, 50, 99, 1000] {
                    let _ = page_curl(&src, src.rect(), &params(ph, d));
                }
            }
        }
        let src = pat(10, 10);
        for d in 0..8 {
            let _ = page_curl(
                &src,
                Rect {
                    x: 8,
                    y: 8,
                    w: 5,
                    h: 5,
                },
                &params(60, d),
            );
            let _ = page_curl(
                &src,
                Rect {
                    x: 9,
                    y: 0,
                    w: 1,
                    h: 10,
                },
                &params(60, d),
            );
            let _ = page_curl(
                &src,
                Rect {
                    x: 0,
                    y: 0,
                    w: 0,
                    h: 3,
                },
                &params(60, d),
            );
            let _ = page_curl(
                &src,
                Rect {
                    x: 20,
                    y: 0,
                    w: 3,
                    h: 3,
                },
                &params(60, d),
            );
        }
        // Huge rectangle geometry must not overflow.
        let g = geometry(99, 7, 1 << 26, 1 << 26);
        assert!(g.ri > 0);
    }

    #[test]
    fn default_on_gradient_is_plausible() {
        let mut src = Image::new(64, 48, [0, 0, 0]);
        for y in 0..48 {
            for x in 0..64 {
                src.set(x, y, [(x * 4) as u8, (y * 5) as u8, 128]);
            }
        }
        let p = PageCurlParams {
            background: [0, 255, 0],
            ..Default::default()
        };
        assert_eq!(p.phase, 10);
        assert_eq!(p.direction, CurlDirection::BottomRightFromTop);
        let out = page_curl(&src, src.rect(), &p);
        // The left side is untouched; background shows at the bottom right.
        assert_eq!(out.get(0, 0), src.get(0, 0));
        assert_eq!(out.get(5, 40), src.get(5, 40));
        assert_eq!(out.get(63, 47), [0, 255, 0]);
        let changed = (0..src.px.len())
            .filter(|&i| out.px[i] != src.px[i])
            .count();
        assert!(changed > 20 && changed < src.px.len() / 2, "{changed}");
    }

    #[test]
    fn geometry_known_values() {
        // Golden reference geometry, rectangle 100×80.
        let g = geometry(10, 0, 100, 80);
        assert_eq!((g.p, g.ri), ([15, 76, 10, 77, 12, 77], 2));
        assert_eq!((g.k30 as f32, g.k34 as f32), (199.480_51, 131.282_06));
        let g = geometry(60, 1, 100, 80);
        assert_eq!((g.p, g.ri), ([45, -98, 8, -33, 39, -58], 39));
        let g = geometry(10, 7, 100, 80);
        assert_eq!((g.p, g.ri), ([84, 3, 89, 2, 87, 2], 2));
        assert_eq!(g.k30 as f32, 210.051_28);
    }

    #[test]
    fn back_shade_bands() {
        assert_eq!(back_shade(1.0), 50); // u = 0
        assert_eq!(back_shade(0.5), 255); // u = 0.5
        assert_eq!(back_shade(0.75), 0); // u = 0.25
        assert_eq!(back_shade(0.0), 2); // u = 1: (1 - 0.93f)·-1400 + 100
    }
}

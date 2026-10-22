//! Effects → Patches ("Patchwork effect").
//!
//! The effect copies the area, stamps `2·nx × 2·ny` brush-shaped
//! patches on it (`nx = w / step_x`, `ny = h / step_y`),
//! each filled with the *source* color at its center, then embosses the
//! result (`Depth`), and writes it back.
//!
//! Patch `k` (rand() = `LcgRand::rand`, seeded with `seed`):
//! ```text
//! cy = (rand() % ny)·step_y + jy,   cx = (rand() % nx)·step_x + jx
//! jx = ((u32)(rand() - 16383) % step_x)·random/100      (unsigned!)
//! jy = ((u32)(rand() - 16383) % step_y)·random/100
//! ```
//! The brush mask (`size × size`, 0 or 255; gray for a custom brush) is
//! built once from the angle (`cos/sin·128`, truncated) and rebuilt per
//! patch when "Angle auto selection" finds an edge. Mask value `m` blends
//! `p = (p·(255-m) + c·m) / 255` (255 = replace, 0 = skip).
//!
//! Everything runs on the bottom-up work area (`crate::ops::fx::accidents::wa_from_roi`):
//! rows, angles and random placement are oriented in that frame.

use crate::ops::fx::accidents::{Image, LcgRand, Rect, Rgb, clip_roi, wa_from_roi, wa_to_roi};

/// `0.01745277777…`: the degrees-to-radians factor (slightly off π/180).
const DEG: f64 = 0.017_452_777_777_777_78;

/// A gray brush image for "From file..." (rows top to bottom, 255 = paint).
#[derive(Clone, Debug, PartialEq)]
pub struct GrayBrush {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

/// "Shape" menu.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum PatchShape {
    /// Ellipse with semi-axes `size/2` and `size/2·aspect/100`.
    #[default]
    Elliptic,
    /// Union of the ellipse and the same ellipse turned by 90°.
    DoubleElliptic,
    /// Rectangle inset by `0.22·size` (across) and `aspect`% of that (along).
    Rectangular,
    /// "From file...": the brush image's gray levels (`(r+g+b)/3`).
    Custom(GrayBrush),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PatchesParams {
    /// "Size": brush size in pixels, dialog 1..=128, default 20.
    pub size: u32,
    /// "Angle": brush rotation in degrees, 0..=180, default 0.
    pub angle: u32,
    /// "Aspect", 5..=100 %, default 100.
    pub aspect: u32,
    /// "Depth": emboss reach, 2..=10, default 3.
    pub depth: u32,
    /// "Brush Step" X, 1..=128, default 10.
    pub step_x: u32,
    /// "Brush Step" Y, 1..=128, default 10.
    pub step_y: u32,
    /// "Random (%)": placement jitter, 0..=100, default 100.
    pub random: u32,
    /// "Shape", default Elliptic.
    pub shape: PatchShape,
    /// "Angle auto selection": turn each patch along the strongest local
    /// edge. Default off.
    pub auto_angle: bool,
    /// `rand()` state (1 is the generator's default state).
    pub seed: u32,
}

impl Default for PatchesParams {
    fn default() -> Self {
        PatchesParams {
            size: 20,
            angle: 0,
            aspect: 100,
            depth: 3,
            step_x: 10,
            step_y: 10,
            random: 100,
            shape: PatchShape::Elliptic,
            auto_angle: false,
            seed: 1,
        }
    }
}

/// Brush shape function `f(x, y)` for each shape: 0 = inside (paint),
/// 255 = outside.
struct Brush<'a> {
    size: i64,
    aspect: i64,
    shape: &'a PatchShape,
    /// Custom brush rows in work-area (bottom-up) order.
    custom: Option<(usize, usize, Vec<u8>)>,
}

impl Brush<'_> {
    fn ellipse(&self, x: i64, y: i64, c: i64, s: i64) -> u8 {
        let h = self.size / 2;
        let (xc, yc) = (x - h, y - h);
        let u = (yc * s + xc * c) >> 7;
        let v = (xc * s - yc * c) >> 7;
        let q = 100 * v / self.aspect;
        let qn = -(100 * v) / self.aspect;
        let val = q * qn - u * u + self.size * self.size / 4;
        if val < 0 { 255 } else { 0 }
    }

    fn rect(&self, x: i64, y: i64, c: i64, s: i64) -> u8 {
        let n = self.size;
        let h = n / 2;
        let (xc, yc) = (x - h, y - h);
        let u = ((yc * s + xc * c) >> 7) + h;
        let v = ((xc * s - yc * c) >> 7) + h;
        let m = n * 11 / 50;
        let a = self.aspect * m / 100;
        if (n - u - a).min(u - a) < 0 {
            return 255;
        }
        if (n - m - v).min(v - m) < 0 { 255 } else { 0 }
    }

    fn custom(&self, x: i64, y: i64, c: i64, s: i64) -> u8 {
        let Some((bw, bh, data)) = &self.custom else {
            return 255;
        };
        let n = self.size;
        let h = n / 2;
        let (xc, yc) = (x - h, y - h);
        let u = ((xc * c + yc * s) >> 7) + h;
        let v = ((xc * s - yc * c) >> 7) + h;
        let (bw, bh) = (*bw as i64, *bh as i64);
        let m = bw.max(bh);
        let mut cx = m * u / n;
        let mut cy = m * v / n;
        if m == bw {
            cy += (bh - m) / 2;
        } else {
            cx += (bw - m) / 2;
        }
        if cx < 0 || cx >= bw || cy < 0 || cy >= bh {
            return 255;
        }
        255 - data[(cy * bw + cx) as usize]
    }

    fn f(&self, x: i64, y: i64, c: i64, s: i64) -> u8 {
        match self.shape {
            PatchShape::Elliptic => self.ellipse(x, y, c, s),
            PatchShape::DoubleElliptic => self.ellipse(x, y, c, s).min(self.ellipse(x, y, -s, c)),
            PatchShape::Rectangular => self.rect(x, y, c, s),
            PatchShape::Custom(_) => self.custom(x, y, c, s),
        }
    }

    /// `mask[y·size + x] = 255 - f(x, y)`.
    fn mask(&self, c: i64, s: i64, out: &mut [u8]) {
        let n = self.size as usize;
        for y in 0..n {
            for x in 0..n {
                out[y * n + x] = 255 - self.f(x as i64, y as i64, c, s);
            }
        }
    }
}

/// "Angle auto selection": the strongest of the
/// horizontal/vertical channel-sum differences inside the brush square.
/// Returns the new `(cos, sin)·128`, or `None` (angle unchanged) if flat.
fn auto_angle(wa: &Image, x: i64, y: i64, size: i64) -> Option<(i64, i64)> {
    let (w, h) = (wa.w as i64, wa.h as i64);
    let half = size / 2;
    let xlo = (x - half).clamp(0, w);
    let xhi = (x + half).clamp(0, w);
    let ylo = (y - half).clamp(0, h);
    let yhi = (y + half).clamp(0, h);
    let sum = |px: i64, py: i64| {
        let p = wa.get_clamped(px as isize, py as isize);
        p[0] as i64 + p[1] as i64 + p[2] as i64
    };
    let (mut best, mut bgx, mut bgy) = (0i64, 0i64, 0i64);
    for r in ylo + 1..yhi {
        let mut left = sum(xlo, r);
        for c in xlo + 1..xhi {
            let up = sum(c, r - 1);
            let cur = sum(c, r);
            let gx = cur - left;
            let gy = cur - up;
            left = cur;
            let mag = gx * gx + gy * gy;
            if mag > best {
                best = mag;
                bgx = gx;
                bgy = gy;
            }
        }
    }
    let m2 = bgx * bgx + bgy * bgy;
    if m2 == 0 {
        return None;
    }
    let n = (m2 as f64).sqrt() as i64;
    Some((-(bgy * 128 / n), bgx * 128 / n))
}

/// Stamps one patch centered at `(x, y)`.
fn paint(dst: &mut Image, src: &Image, mask: &[u8], size: i64, x: i64, y: i64) {
    let (w, h) = (dst.w as i64, dst.h as i64);
    let half = size / 2;
    let x0 = (x - half).clamp(0, w);
    let x1 = (x + half).clamp(0, w);
    let y0 = (y - half).clamp(0, h);
    let y1 = (y + half).clamp(0, h);
    // The patch color is read clamped to the area.
    let col = src.get_clamped(x as isize, y as isize);
    let mut my = ((y0 - y + half).rem_euclid(size)) as usize;
    let mx0 = ((x0 - x + half).rem_euclid(size)) as usize;
    let n = size as usize;
    for py in y0..y1 {
        let mut mx = mx0;
        for px in x0..x1 {
            let m = mask[my * n + mx] as u32;
            if m == 255 {
                dst.set(px as usize, py as usize, col);
            } else if m != 0 {
                let p = dst.get(px as usize, py as usize);
                let mut o: Rgb = [0; 3];
                for k in 0..3 {
                    o[k] = ((p[k] as u32 * (255 - m) + col[k] as u32 * m) / 255) as u8;
                }
                dst.set(px as usize, py as usize, o);
            }
            mx = if mx + 1 == n { 0 } else { mx + 1 };
        }
        my = if my + 1 == n { 0 } else { my + 1 };
    }
}

/// The "Depth" emboss.
///
/// A ring of `depth` row copies; for row `y`, `a` = newest ring row at
/// column `x + depth/2 - 1`, `b` = oldest ring row at column `x - depth/2`
/// (columns clamped); where `a ≠ b` the pixel becomes `clamp(2a - b)`,
/// elsewhere it keeps the painted color. The ring starts up by loading
/// `depth` rows, then rotates once more before row 0, so for the first
/// rows the older window rows are one row too high.
fn emboss(img: &mut Image, depth: usize) {
    let (w, h) = (img.w, img.h);
    let snap = img.clone();
    let d = depth;
    let half = (d / 2) as i64;
    let mut ring = vec![0usize; d];
    for k in 0..d {
        ring.rotate_left(1);
        ring[d - 1] = (k as i64 - half).max(0) as usize;
    }
    for y in 0..h {
        ring.rotate_left(1);
        ring[d - 1] = (y + d / 2).min(h - 1);
        let (ra, rb) = (ring[d - 1], ring[0]);
        for x in 0..w {
            let xa = (x as i64 + half - 1).clamp(0, w as i64 - 1) as usize;
            let xb = (x as i64 - half).clamp(0, w as i64 - 1) as usize;
            let a = snap.get(xa, ra);
            let b = snap.get(xb, rb);
            if a != b {
                let mut o: Rgb = [0; 3];
                for k in 0..3 {
                    o[k] = (2 * a[k] as i32 - b[k] as i32).clamp(0, 255) as u8;
                }
                img.set(x, y, o);
            }
        }
    }
}

/// Effects → Patches.
pub fn patches(src: &Image, roi: Rect, p: &PatchesParams) -> Image {
    let mut out = src.clone();
    let Some(r) = clip_roi(src, roi) else {
        return out;
    };
    let wa = wa_from_roi(src, r);
    let mut res = wa.clone();
    let (w, h) = (wa.w as i64, wa.h as i64);
    let size = p.size.clamp(1, 1024) as i64;
    let aspect = p.aspect.clamp(5, 100) as i64;
    let dx = p.step_x.max(1) as i64;
    let dy = p.step_y.max(1) as i64;
    let random = p.random.min(100) as i64;
    let depth = p.depth.clamp(1, 64) as usize;

    let custom = match &p.shape {
        PatchShape::Custom(b) if b.w > 0 && b.h > 0 && b.data.len() >= b.w * b.h => {
            let mut d = Vec::with_capacity(b.w * b.h);
            for k in 0..b.h {
                d.extend_from_slice(&b.data[(b.h - 1 - k) * b.w..(b.h - k) * b.w]);
            }
            Some((b.w, b.h, d))
        }
        _ => None,
    };
    let brush = Brush {
        size,
        aspect,
        shape: &p.shape,
        custom,
    };
    let a = (p.angle.min(3600) as f64) * DEG;
    let (mut c, mut s) = ((a.cos() * 128.0) as i64, (a.sin() * 128.0) as i64);
    let n = size as usize;
    let mut mask = vec![0u8; n * n];
    brush.mask(c, s, &mut mask);

    let mut rng = LcgRand::new(p.seed);
    let (nx, ny) = (w / dx, h / dy);
    // No patches at all when the area is smaller than one step.
    for _ in 0..2 * ny {
        for _ in 0..2 * nx {
            let cy0 = (rng.rand() as i64 % ny) * dy;
            let cx0 = (rng.rand() as i64 % nx) * dx;
            // Unsigned: the "centered" jitter is never negative.
            let jx = ((rng.rand() - 0x3fff) as u32 % dx as u32) as i64 * random / 100;
            let jy = ((rng.rand() - 0x3fff) as u32 % dy as u32) as i64 * random / 100;
            let (x, y) = (cx0 + jx, cy0 + jy);
            if p.auto_angle
                && let Some((nc, ns)) = auto_angle(&wa, x, y, size)
            {
                c = nc;
                s = ns;
                brush.mask(c, s, &mut mask);
            }
            paint(&mut res, &wa, &mask, size, x, y);
        }
    }
    emboss(&mut res, depth);
    wa_to_roi(&mut out, r, &res);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::accidents::testutil::*;

    fn brush(shape: &PatchShape, size: i64, aspect: i64) -> Vec<u8> {
        let b = Brush {
            size,
            aspect,
            shape,
            custom: None,
        };
        let mut m = vec![0; (size * size) as usize];
        b.mask(128, 0, &mut m);
        m
    }

    #[test]
    fn brush_shapes() {
        // Circle of diameter 9 (S²/4 = 20): center and the 4 axis points at
        // distance 4 inside, corners outside.
        let m = brush(&PatchShape::Elliptic, 9, 100);
        assert_eq!(m[4 * 9 + 4], 255);
        assert_eq!(m[4 * 9], 255);
        assert_eq!(m[0], 0);
        // Aspect 50: v-axis (rows) halved.
        let m = brush(&PatchShape::Elliptic, 9, 50);
        assert_eq!(m[4 * 9], 255);
        assert_eq!(m[4], 0);
        // Double ellipse = ellipse ∪ ellipse·90°.
        let e = brush(&PatchShape::Elliptic, 9, 50);
        let d = brush(&PatchShape::DoubleElliptic, 9, 50);
        assert_eq!(d[4], 255);
        assert!(d.iter().zip(&e).all(|(a, b)| a >= b));
        // Rectangle, size 20: margin 4 → columns/rows 4..=16 inside.
        let m = brush(&PatchShape::Rectangular, 20, 100);
        assert_eq!(m[10 * 20 + 4], 255);
        assert_eq!(m[10 * 20 + 3], 0);
        assert_eq!(m[4 * 20 + 10], 255);
        assert_eq!(m[3 * 20 + 10], 0);
    }

    #[test]
    fn custom_brush_is_gray_coverage() {
        let g = GrayBrush {
            w: 2,
            h: 2,
            data: vec![255, 255, 255, 255],
        };
        let shape = PatchShape::Custom(g.clone());
        let b = Brush {
            size: 4,
            aspect: 100,
            shape: &shape,
            custom: Some((2, 2, g.data)),
        };
        let mut m = vec![0; 16];
        b.mask(128, 0, &mut m);
        // v = h - (y - h) runs 4..1 over the rows, so brush row 0 maps to
        // brush y = 2·4/4 = 2, outside the 2-row image (an off-by-one of
        // the mapping): the first mask row stays empty.
        assert!(m[..4].iter().all(|&v| v == 0));
        assert!(m[4..].iter().all(|&v| v == 255));
    }

    #[test]
    fn emboss_known_values() {
        // Depth 3 on a vertical step: a = (x, y+1), b = (x-1, y-1).
        let mut img = Image::new(4, 4, [100; 3]);
        for y in 0..4 {
            img.set(2, y, [200; 3]);
            img.set(3, y, [200; 3]);
        }
        emboss(&mut img, 3);
        // At x = 2: a = 200, b (x = 1) = 100 → 2·200 - 100 = 255 (clamped).
        assert_eq!(img.get(2, 2), [255; 3]);
        // At x = 3: a = b = 200 → untouched.
        assert_eq!(img.get(3, 2), [200; 3]);
        // At x = 1: a (x = 1) = 100, b (x = 0) = 100 → untouched.
        assert_eq!(img.get(1, 2), [100; 3]);
    }

    #[test]
    fn flat_image_stays_flat() {
        let img = Image::new(40, 30, [77, 88, 99]);
        let out = patches(&img, img.rect(), &PatchesParams::default());
        assert_eq!(out, img);
    }

    #[test]
    fn deterministic_roi_and_smoke() {
        let img = gradient(64, 48);
        let roi = Rect {
            x: 6,
            y: 5,
            w: 45,
            h: 33,
        };
        let shapes = [
            PatchShape::Elliptic,
            PatchShape::DoubleElliptic,
            PatchShape::Rectangular,
            PatchShape::Custom(GrayBrush {
                w: 3,
                h: 2,
                data: vec![0, 128, 255, 255, 128, 0],
            }),
        ];
        for shape in shapes {
            for auto in [false, true] {
                let p = PatchesParams {
                    shape: shape.clone(),
                    auto_angle: auto,
                    angle: 30,
                    ..Default::default()
                };
                let a = patches(&img, roi, &p);
                assert_eq!(a, patches(&img, roi, &p));
                assert_outside_untouched(&img, &a, roi);
                assert_ne!(a, img);
                smoke(|i, r| patches(i, r, &p));
            }
        }
        let wild = PatchesParams {
            size: u32::MAX,
            angle: u32::MAX,
            aspect: 0,
            depth: u32::MAX,
            step_x: 0,
            step_y: u32::MAX,
            random: u32::MAX,
            shape: PatchShape::Custom(GrayBrush {
                w: 5,
                h: 5,
                data: vec![],
            }),
            auto_angle: true,
            seed: 0,
        };
        smoke(|i, r| patches(i, r, &wild));
        let small = PatchesParams {
            size: 1,
            step_x: 1,
            step_y: 1,
            depth: 2,
            ..Default::default()
        };
        smoke(|i, r| patches(i, r, &small));
    }
}

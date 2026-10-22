//! Effects → "Automatic brush" and Effects → "Oil paint".
//!
//! Both scatter brush dabs over the processed rectangle on a jittered grid;
//! each dab is painted with the source color under its center. Oil paint is
//! the same painting followed by the brush engine's relief pass, which gives
//! the strokes an embossed, impasto look. Both take the same brush
//! settings.

use crate::core::{Image, LcgRand, Rect, Rgb};

use crate::ops::fx::painterly::brush::{self, Area, BrushMask, BrushShape};

/// Parameters of Automatic brush.
#[derive(Clone, Debug, PartialEq)]
pub struct AutoBrushParams {
    /// Brush square side, 1..=128, default 20.
    pub size: u32,
    /// Grid step X, 1..=128, default 10.
    pub step_x: u32,
    /// Grid step Y, 1..=128, default 10.
    pub step_y: u32,
    /// Jitter in percent of the step,
    /// 0..=100, default 100.
    pub random: u32,
    /// Brush direction in degrees, 0..=180,
    /// default 45.
    pub angle: i32,
    /// Brush thickness in percent of its
    /// length, 5..=100, default 30.
    pub aspect: i32,
    /// Soft edge width in tenths of the size,
    /// 0..=10, default 3.
    pub edge: i32,
    /// Brush shape. Not saved; always starts as Elliptic.
    pub shape: BrushShape,
    /// Angle auto selection: orient each dab along the strongest
    /// edge under it instead of using `angle`. Default off.
    pub auto_angle: bool,
    /// Seed of the linear congruential `rand()` (default 1).
    pub seed: u32,
}

impl Default for AutoBrushParams {
    fn default() -> Self {
        AutoBrushParams {
            size: 20,
            step_x: 10,
            step_y: 10,
            random: 100,
            angle: 45,
            aspect: 30,
            edge: 3,
            shape: BrushShape::Elliptic,
            auto_angle: false,
            seed: 1,
        }
    }
}

/// Parameters of Oil paint: the same settings and defaults as Automatic brush.
pub type OilPaintParams = AutoBrushParams;

/// Upper bound for the grid steps (the UI allows 1..=128; scripts could
/// pass anything).
const MAX_STEP: u32 = 1 << 16;

/// Automatic brush.
pub fn automatic_brush(src: &Image, roi: Rect, params: &AutoBrushParams) -> Image {
    run(src, roi, params, false, false)
}

/// Oil paint: Automatic brush followed by [`brush::relief_pass`] over the whole rectangle.
pub fn oil_paint(src: &Image, roi: Rect, params: &OilPaintParams) -> Image {
    run(src, roi, params, true, false)
}

/// `unsigned_jitter` selects the unsigned jitter
/// `((unsigned)(rand() - 0x3fff) % step)`, always >= 0 (used by the golden
/// tests).
fn run(src: &Image, roi: Rect, p: &AutoBrushParams, oil: bool, unsigned_jitter: bool) -> Image {
    let mut out = src.clone();
    let roi = brush::intersect(roi, src.rect());
    if roi.is_empty() || src.px.len() < src.w * src.h {
        return out;
    }
    // The rectangle is copied into a work area of its own; dabs paint there.
    let mut canvas = src.crop(roi);
    let size = (p.size as usize).clamp(1, brush::MAX_BRUSH_SIZE);
    let (mut c, mut s) = brush::direction_from_angle(p.angle);
    let mut mask = BrushMask::new(&p.shape, size, p.aspect, p.edge, c, s);

    let step_x = p.step_x.clamp(1, MAX_STEP) as i64;
    let step_y = p.step_y.clamp(1, MAX_STEP) as i64;
    let random = p.random.min(100) as i64;
    let (left, top) = (roi.x as i64, roi.y as i64);
    let nx = roi.w as i64 / step_x;
    let ny = roi.h as i64 / step_y;
    let mut rng = LcgRand::new(p.seed);
    let area = Area::of_rect(canvas.rect());

    // The jitter is `((rand() - 0x3fff) % step) * random / 100` with the
    // signed remainder, so the offset is symmetric (an unsigned remainder
    // would be always >= 0 and drift dabs right and down by up to a step).
    let jitter = |r: i32, step: i64| {
        if unsigned_jitter {
            ((r.wrapping_sub(0x3fff) as u32 as i64) % step) * random / 100
        } else {
            ((r as i64 - 0x3fff) % step) * random / 100
        }
    };

    for _ in 0..2 * ny {
        for _ in 0..2 * nx {
            let y = (rng.rand() as i64 % ny) * step_y + top;
            let x = (rng.rand() as i64 % nx) * step_x + left;
            let dx = jitter(rng.rand(), step_x);
            let dy = jitter(rng.rand(), step_y);
            let (px, py) = (x + dx, y + dy);
            if p.auto_angle
                && let Some((nc, ns)) = edge_direction(src, roi, px, py, size)
            {
                c = nc;
                s = ns;
                mask = BrushMask::new(&p.shape, size, p.aspect, p.edge, c, s);
            }
            let color: Rgb = src.get_clamped(px as isize, py as isize);
            brush::dab(
                &mut canvas,
                area,
                (px - left) as isize,
                (py - top) as isize,
                &mask,
                color,
                |_, _, m| m,
            );
        }
    }
    if oil {
        let r = canvas.rect();
        brush::relief_pass(&mut canvas, r, |_, _| true);
    }
    for y in 0..roi.h {
        let dst = &mut out.row_mut(roi.y + y)[roi.x..roi.x + roi.w];
        dst.copy_from_slice(canvas.row(y));
    }
    out
}

/// "Angle auto selection": looks at the source inside the brush square around `(px, py)`
/// (clamped to `[0, roi right] x [0, roi bottom]`), computes for every pixel
/// `gx = S(x,y) - S(x-1,y)`, `gy = S(x,y) - S(x,y-1)` with `S = R+G+B`, and
/// takes the pixel with the largest `gx^2 + gy^2` (first one wins ties).
/// The brush direction becomes the edge tangent
/// `c = -(gy*128)/n`, `s = (gx*128)/n` with `n = trunc(sqrt(gx^2+gy^2))`.
/// Returns `None` for a flat window: then the previous direction and mask
/// stay in use.
fn edge_direction(src: &Image, roi: Rect, px: i64, py: i64, size: usize) -> Option<(i32, i32)> {
    let h = (size / 2) as i64;
    let right = (roi.x + roi.w) as i64;
    let bottom = (roi.y + roi.h) as i64;
    let x0 = (px - h).clamp(0, right);
    let x1 = (px + h).clamp(0, right);
    let y0 = (py - h).clamp(0, bottom);
    let y1 = (py + h).clamp(0, bottom);
    let sum = |x: i64, y: i64| {
        let p = src.get(x as usize, y as usize);
        p[0] as i64 + p[1] as i64 + p[2] as i64
    };
    let (mut best, mut bgx, mut bgy) = (0i64, 0i64, 0i64);
    for r in (y0 + 1)..y1 {
        if x0 >= x1 {
            break;
        }
        let mut left = sum(x0, r);
        for col in (x0 + 1)..x1 {
            let cur = sum(col, r);
            let gx = cur - left;
            let gy = cur - sum(col, r - 1);
            let mag = gx * gx + gy * gy;
            if mag > best {
                best = mag;
                bgx = gx;
                bgy = gy;
            }
            left = cur;
        }
    }
    if best == 0 {
        return None;
    }
    let n = brush::isqrt(best).max(1);
    let s = (bgx << 7) / n;
    let c = -((bgy << 7) / n);
    Some((c as i32, s as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                img.set(
                    x,
                    y,
                    [(x * 255 / w.max(1)) as u8, (y * 255 / h.max(1)) as u8, 128],
                );
            }
        }
        img
    }

    fn checker(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                if (x / 8 + y / 8) % 2 == 0 {
                    img.set(x, y, [230, 40, 40]);
                } else {
                    img.set(x, y, [20, 60, 200]);
                }
            }
        }
        img
    }

    fn golden_src(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                img.set(
                    x,
                    y,
                    [
                        (((x * 37 + y * 11) ^ (x * y)) & 255) as u8,
                        ((x * 255 / w) & 255) as u8,
                        (((x / 4 + y / 3) % 2) * 200 + 20) as u8,
                    ],
                );
            }
        }
        img
    }

    fn fnv(px: &[Rgb]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for p in px {
            for &b in p {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    /// Golden results of the painting loop (dab placement, rand order, auto
    /// angle, dab blending and, for `oil = 1`, the relief pass):
    /// ((image w, h, roi, size, step x, step y, random, angle, aspect, edge,
    /// auto, seed, oil), FNV-1a of the processed rectangle).
    #[test]
    fn matches_the_golden_results() {
        type Case = (
            (
                usize,
                usize,
                (usize, usize, usize, usize),
                u32,
                u32,
                u32,
                u32,
                i32,
                i32,
                i32,
                u32,
                u32,
                u32,
            ),
            u64,
        );
        let cases: [Case; 6] = [
            (
                (40, 30, (0, 0, 40, 30), 20, 10, 10, 100, 45, 30, 3, 0, 1, 1),
                0x6632dfe171b3c15b,
            ),
            (
                (40, 30, (0, 0, 40, 30), 20, 10, 10, 100, 45, 30, 3, 0, 1, 0),
                0x7f2197c56f677531,
            ),
            (
                (50, 40, (7, 5, 31, 29), 9, 4, 6, 60, 120, 70, 0, 0, 99, 1),
                0xf03be778088884ea,
            ),
            (
                (50, 40, (7, 5, 31, 29), 13, 5, 3, 100, 10, 30, 5, 1, 5, 1),
                0xa29e16742895db4a,
            ),
            (
                (50, 40, (3, 2, 40, 33), 16, 7, 7, 100, 45, 30, 3, 1, 1, 0),
                0x15276e0960d170f0,
            ),
            (
                (20, 20, (0, 0, 20, 20), 3, 1, 1, 0, 0, 100, 0, 0, 1, 1),
                0xb6372c3946e67916,
            ),
        ];
        for (
            (w, h, (rx, ry, rw, rh), size, sx, sy, random, angle, aspect, edge, auto, seed, oil),
            hash,
        ) in cases
        {
            let img = golden_src(w, h);
            let roi = Rect {
                x: rx,
                y: ry,
                w: rw,
                h: rh,
            };
            let p = AutoBrushParams {
                size,
                step_x: sx,
                step_y: sy,
                random,
                angle,
                aspect,
                edge,
                shape: BrushShape::Elliptic,
                auto_angle: auto != 0,
                seed,
            };
            let out = run(&img, roi, &p, oil != 0, true);
            assert_eq!(
                fnv(&out.crop(roi).px),
                hash,
                "case size {size} seed {seed} oil {oil}"
            );
        }
    }

    #[test]
    fn deterministic() {
        let img = checker(48, 40);
        for oil in [false, true] {
            let p = AutoBrushParams::default();
            let a = run(&img, img.rect(), &p, oil, false);
            let b = run(&img, img.rect(), &p, oil, false);
            assert_eq!(a, b);
            let p2 = AutoBrushParams { seed: 7, ..p };
            assert_ne!(a, run(&img, img.rect(), &p2, oil, false));
        }
    }

    #[test]
    fn outside_roi_untouched() {
        let img = checker(50, 40);
        let roi = Rect {
            x: 10,
            y: 8,
            w: 25,
            h: 20,
        };
        for oil in [false, true] {
            for auto_angle in [false, true] {
                let p = AutoBrushParams {
                    auto_angle,
                    ..Default::default()
                };
                let out = run(&img, roi, &p, oil, false);
                for y in 0..img.h {
                    for x in 0..img.w {
                        if !roi.contains(x, y) {
                            assert_eq!(out.get(x, y), img.get(x, y));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn tiny_images_and_edge_rois() {
        let shapes = [
            BrushShape::Elliptic,
            BrushShape::Star,
            BrushShape::Custom(Image::new(3, 2, [255, 255, 255])),
        ];
        for (w, h) in [(1, 1), (1, 9), (9, 1), (3, 3)] {
            let img = gradient(w, h);
            for shape in &shapes {
                for oil in [false, true] {
                    let p = AutoBrushParams {
                        shape: shape.clone(),
                        step_x: 1,
                        step_y: 1,
                        auto_angle: true,
                        ..Default::default()
                    };
                    let out = run(&img, img.rect(), &p, oil, false);
                    assert_eq!((out.w, out.h), (w, h));
                }
            }
        }
        let img = gradient(20, 20);
        let roi = Rect {
            x: 15,
            y: 15,
            w: 10,
            h: 10,
        };
        let _ = automatic_brush(&img, roi, &AutoBrushParams::default());
        let _ = oil_paint(
            &img,
            Rect {
                x: 0,
                y: 19,
                w: 20,
                h: 1,
            },
            &AutoBrushParams::default(),
        );
        let _ = oil_paint(
            &img,
            Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            &AutoBrushParams::default(),
        );
    }

    #[test]
    fn extreme_parameters_do_not_panic() {
        let img = gradient(30, 30);
        let p = AutoBrushParams {
            size: u32::MAX,
            step_x: 0,
            step_y: u32::MAX,
            random: u32::MAX,
            angle: i32::MIN,
            aspect: 0,
            edge: i32::MAX,
            ..Default::default()
        };
        let _ = automatic_brush(&img, img.rect(), &p);
        let p = AutoBrushParams {
            size: 0,
            step_x: 1,
            step_y: 1,
            aspect: -3,
            edge: -1,
            ..p
        };
        let _ = oil_paint(&img, img.rect(), &p);
    }

    #[test]
    fn default_result_is_plausible() {
        // A flat image stays flat under Automatic brush (every dab paints the
        // color that is already there).
        let flat = Image::new(40, 30, [90, 120, 150]);
        assert_eq!(
            automatic_brush(&flat, flat.rect(), &AutoBrushParams::default()),
            flat
        );
        // On a gradient the colors stay within the source range and the
        // image changes.
        let img = gradient(64, 48);
        let out = automatic_brush(&img, img.rect(), &AutoBrushParams::default());
        assert_ne!(out, img);
        for p in &out.px {
            assert_eq!(p[2], 128);
        }
        let oil = oil_paint(&img, img.rect(), &AutoBrushParams::default());
        assert_ne!(oil, out);
    }

    #[test]
    fn known_first_dab() {
        // 20x20 image, step 10 -> nx = ny = 2; random 0 so no jitter. With
        // seed 1 the first rand() values are 41, 18467, ... so the first dab
        // is at y = (41 % 2)*10 = 10, x = (18467 % 2)*10 = 10. A size-2
        // elliptic brush with edge 0 covers exactly pixel (9..11) x (9..11)
        // minus the corners outside the circle: h = 1, cells (0..2)^2,
        // d = 1 - u^2 - q^2 >= 0 only for the center cell (1,1) and its
        // in-line neighbors, so the dab paints (10, 10) with its own color.
        let mut img = Image::new(20, 20, [0, 0, 0]);
        img.set(10, 10, [255, 255, 255]);
        let p = AutoBrushParams {
            size: 2,
            random: 0,
            angle: 0,
            aspect: 100,
            edge: 0,
            ..Default::default()
        };
        let mut rng = LcgRand::new(1);
        assert_eq!((rng.rand(), rng.rand()), (41, 18467));
        let out = automatic_brush(&img, img.rect(), &p);
        // The white pixel spreads to the mask cells of the first dab
        // centered on it: (9, 10) (u = -1, v = 0 -> d = 0) and (10, 9).
        assert_eq!(out.get(10, 10), [255, 255, 255]);
        assert_eq!(out.get(9, 10), [255, 255, 255]);
        assert_eq!(out.get(10, 9), [255, 255, 255]);
    }
}

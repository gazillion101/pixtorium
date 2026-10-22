//! UX-205: Effects › Stylize › Cutout, a cut-out
//! look: the selection becomes a hole in the picture, and the picture's
//! edge casts a shadow into it, at an angle and a distance.
//!
//! The selection is made hard (above 127 is in), padded
//! by Blur pixels of nothing and blurred with Deriche's fourth-order
//! recursive Gaussian (columns first, rounded to 8 bits after each pass),
//! sigma so that it falls to 1/255 at Blur + 1 pixels. A pixel's shadow is
//! how far outside the selection the blurred mask is at the point Shift
//! pixels back toward the light, times Opacity. The interior is filled
//! with a color, kept, or made transparent (the shadow then stays, on its
//! own).
//!
//! The offset is exact and rounded (Angle 60, Shift 10 moves 5 pixels).
//! Typed values are held to their ranges. The fill and shadow colors are
//! the operation's own (white and black to start), not the foreground and
//! background colors.

use crate::core::{Image, Mask, Rect, Rgb};

/// What happens inside the hole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interior {
    Fill,
    Keep,
    Transparent,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Light from, degrees: 0 the top, 90 the left.
    pub angle: i32,
    /// How far the shadow falls, pixels (0..100).
    pub shift: i32,
    /// How soft its edge is, pixels (1..50).
    pub blur: i32,
    /// How dark it is, % (0..100).
    pub opacity: i32,
    pub interior: Interior,
    pub fill: Rgb,
    pub shadow: Rgb,
}

/// Deriche's coefficients for `sigma`: (n, d, nm), index 0..4.
fn coefficients(sigma: f64) -> ([f64; 5], [f64; 5], [f64; 5]) {
    let s = (2.0 * std::f64::consts::PI).sqrt() * sigma;
    let (a0, a1, c0, c1) = (1.6803 / s, 3.735 / s, -0.6803 / s, -0.2598 / s);
    let (b0, b1) = (-1.783 / sigma, -1.723 / sigma);
    let (w0, w1) = (0.6318 / sigma, 1.997 / sigma);
    let e = f64::exp;
    let (sw0, cw0, sw1, cw1) = (w0.sin(), w0.cos(), w1.sin(), w1.cos());
    let n0 = a0 + c0;
    let n1 =
        e(b1) * (c1 * sw1 - (2.0 * a0 + c0) * cw1) + e(b0) * (a1 * sw0 - (2.0 * c0 + a0) * cw0);
    let n2 = 2.0 * e(b0 + b1) * ((a0 + c0) * cw1 * cw0 - a1 * cw1 * sw0 - c1 * cw0 * sw1)
        + c0 * e(2.0 * b0)
        + a0 * e(2.0 * b1);
    let n3 = e(b1 + 2.0 * b0) * (c1 * sw1 - c0 * cw1) + e(b0 + 2.0 * b1) * (a1 * sw0 - a0 * cw0);
    let d1 = -2.0 * e(b1) * cw1 - 2.0 * e(b0) * cw0;
    let d2 = 4.0 * cw1 * cw0 * e(b0 + b1) + e(2.0 * b1) + e(2.0 * b0);
    let d3 = -2.0 * cw1 * e(b1 + 2.0 * b0) - 2.0 * cw0 * e(b0 + 2.0 * b1);
    let d4 = e(2.0 * b0 + 2.0 * b1);
    let n = [n0, n1, n2, n3, 0.0];
    let d = [0.0, d1, d2, d3, d4];
    let nm = [0.0, n1 - d1 * n0, n2 - d2 * n0, n3 - d3 * n0, -d4 * n0];
    (n, d, nm)
}

/// Blur's sigma.
fn sigma(blur: i32) -> f64 {
    let t = (((blur * 10) as f64) * (0.1f32 as f64)).abs() + 1.0;
    (-(t * t) / (2.0 * (1.0f64 / 255.0).ln())).sqrt()
}

/// One line through the recursive Gaussian (it starts and ends in the
/// zero padding, so the edge terms are nothing).
fn line(x: &[u8], c: &([f64; 5], [f64; 5], [f64; 5]), out: &mut [u8]) {
    let (n, d, nm) = c;
    let len = x.len();
    let mut yp = vec![0f64; len];
    let mut ym = vec![0f64; len];
    for i in 0..len {
        let k_max = i.min(4);
        let j = len - 1 - i;
        for k in 0..=k_max {
            yp[i] += x[i - k] as f64 * n[k] - yp[i - k] * d[k];
            ym[j] += x[j + k] as f64 * nm[k] - ym[j + k] * d[k];
        }
    }
    for i in 0..len {
        out[i] = ((yp[i] + ym[i]) as f32).round_ties_even().clamp(0.0, 255.0) as u8;
    }
}

/// The hard selection in `bx` (the box grown by `b`), blurred: columns
/// first, then rows, each rounded to 8 bits.
fn blurred(hard: &[u8], bw: usize, bh: usize, b: i32) -> Vec<u8> {
    let c = coefficients(sigma(b));
    let mut buf = hard.to_vec();
    let mut col = vec![0u8; bh];
    let mut out = vec![0u8; bh.max(bw)];
    for x in 0..bw {
        for y in 0..bh {
            col[y] = buf[y * bw + x];
        }
        line(&col, &c, &mut out[..bh]);
        for y in 0..bh {
            buf[y * bw + x] = out[y];
        }
    }
    for y in 0..bh {
        let row = buf[y * bw..(y + 1) * bw].to_vec();
        line(&row, &c, &mut buf[y * bw..(y + 1) * bw]);
    }
    buf
}

/// The shadow's strength (0..255) at every pixel of `roi`, row by row, or
/// None when nothing is selected there.
pub fn strength(mask: &Mask, roi: Rect, p: &Params) -> Option<Vec<u8>> {
    let inside = |x: usize, y: usize| mask.get(x, y) > 127;
    // The hard selection's box within roi.
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            if inside(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    if x0 > x1 {
        return None;
    }
    let b = p.blur.clamp(1, 50);
    let bu = b as usize;
    let (bw, bh) = (x1 - x0 + 1 + 2 * bu, y1 - y0 + 1 + 2 * bu);
    let mut hard = vec![0u8; bw * bh];
    for y in y0..=y1 {
        for x in x0..=x1 {
            if inside(x, y) {
                hard[(y - y0 + bu) * bw + (x - x0 + bu)] = 255;
            }
        }
    }
    let m = blurred(&hard, bw, bh, b);
    // From the light: exact, rounded (not chopped).
    let t = ((p.angle.clamp(0, 360) - 90) as f64).to_radians();
    let shift = p.shift.clamp(0, 100) as f64;
    let (sx, sy) = (
        (shift * t.cos()).round() as i64,
        (shift * t.sin()).round() as i64,
    );
    let opacity = p.opacity.clamp(0, 100) as u32;
    let (ox, oy) = (x0 as i64 - b as i64, y0 as i64 - b as i64);
    let mut s = Vec::with_capacity(roi.w * roi.h);
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let (mx, my) = (x as i64 - sx - ox, y as i64 + sy - oy);
            let v = if mx >= 0 && my >= 0 && (mx as usize) < bw && (my as usize) < bh {
                m[my as usize * bw + mx as usize] as u32
            } else {
                0
            };
            s.push(((255 - v) * opacity / 100) as u8);
        }
    }
    Some(s)
}

/// Cutout on `roi` of `src` with the selection `mask` (image-sized; a
/// full mask makes the whole area the hole, its shadow cast by the
/// picture's edge). In Transparent the interior takes the shadow's color;
/// [`clearing`] says how much of it to make transparent.
pub fn cutout(src: &Image, roi: Rect, mask: &Mask, p: &Params) -> Image {
    let mut out = src.clone();
    let Some(s) = strength(mask, roi, p) else {
        return out;
    };
    let mut i = 0;
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let s = s[i] as u32;
            i += 1;
            let under = match p.interior {
                Interior::Fill => p.fill,
                Interior::Keep => src.get(x, y),
                Interior::Transparent => {
                    out.set(x, y, p.shadow);
                    continue;
                }
            };
            let mix =
                |c: usize| (((255 - s) * under[c] as u32 + s * p.shadow[c] as u32) / 255) as u8;
            out.set(x, y, [mix(0), mix(1), mix(2)]);
        }
    }
    out
}

/// UX-235: with nothing selected, Cutout makes a frame: the hole is the
/// picture inset by `frame` % of its short side, and where it is cut
/// from (the rim) and its box. A picture too small for a rim is all hole.
pub fn frame_hole(w: usize, h: usize, frame: i32) -> (Mask, Rect) {
    let m = (w.min(h) as f32 * frame.clamp(0, 30) as f32 / 100.0).round() as usize;
    let m = if 2 * m + 1 >= w.min(h) { 0 } else { m };
    let hole = Rect {
        x: m,
        y: m,
        w: w - 2 * m,
        h: h - 2 * m,
    };
    let mut mask = Mask::empty(w, h);
    for y in hole.y..hole.y + hole.h {
        for x in hole.x..hole.x + hole.w {
            mask.set(x, y, 255);
        }
    }
    (mask, hole)
}

/// UX-235: in a frame, Shift and Blur are for a picture 400 pixels on its
/// short side and grow with a larger one, so the frame looks the same at
/// any size (10 pixels on a 4000-pixel photo is a hairline).
pub fn for_frame(p: &Params, w: usize, h: usize) -> Params {
    let k = (w.min(h) as f32 / 400.0).max(1.0);
    Params {
        shift: ((p.shift as f32 * k).round() as i32).min(400),
        blur: ((p.blur as f32 * k).round() as i32).clamp(1, 200),
        ..*p
    }
}

/// UX-235: the frame, `color` around the picture, the picture showing
/// through the cut-out with the rim's shadow falling into it.
pub fn framed(src: &Image, p: &Params, frame: i32, color: Rgb) -> Image {
    let p = &for_frame(p, src.w, src.h);
    let (mask, hole) = frame_hole(src.w, src.h, frame);
    let mut rimmed = src.clone();
    for y in 0..src.h {
        for x in 0..src.w {
            if mask.get(x, y) == 0 {
                rimmed.set(x, y, color);
            }
        }
    }
    cutout(&rimmed, hole, &mask, p)
}

/// In Transparent, how much of each pixel to clear (image-sized, 0..255):
/// what is left is the shadow, as opaque as it is strong; outside the
/// selection nothing. None for the other interiors.
pub fn clearing(mask: &Mask, roi: Rect, p: &Params) -> Option<Mask> {
    if p.interior != Interior::Transparent {
        return None;
    }
    let s = strength(mask, roi, p)?;
    let mut m = Mask::empty(mask.w, mask.h);
    let mut i = 0;
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let k = (255 - s[i] as u32) * mask.get(x, y) as u32 / 255;
            m.set(x, y, k as u8);
            i += 1;
        }
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 8 x 8 picture of the worked examples, x and y 2..5 selected.
    fn square() -> Mask {
        let mut m = Mask::empty(8, 8);
        for y in 2..6 {
            for x in 2..6 {
                m.set(x, y, 255);
            }
        }
        m
    }

    fn all() -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: 8,
            h: 8,
        }
    }

    /// UX-235: with nothing selected, a frame: the rim in its color, the
    /// picture kept in the middle, the rim's shadow on the hole's upper
    /// left edge.
    #[test]
    fn nothing_selected_makes_a_frame() {
        let src = Image::new(200, 100, [100, 150, 200]);
        let p = Params {
            angle: 45,
            shift: 10,
            blur: 3,
            opacity: 50,
            interior: Interior::Keep,
            fill: [255, 255, 255],
            shadow: [0, 0, 0],
        };
        let out = framed(&src, &p, 7, [246, 243, 236]);
        assert_eq!(out.get(2, 50), [246, 243, 236], "rim");
        assert_eq!(out.get(100, 50), [100, 150, 200], "the picture");
        let edge = out.get(10, 50);
        assert!(edge[2] < 160, "shadow inside the left edge: {edge:?}");
        let (mask, hole) = frame_hole(3, 3, 7);
        assert_eq!((hole.w, mask.get(1, 1)), (3, 255), "too small for a rim");
    }

    #[test]
    fn the_recursive_gaussian_matches_the_reference() {
        let run = |x: &[u8], b: i32| {
            let mut o = vec![0; x.len()];
            line(x, &coefficients(sigma(b)), &mut o);
            o
        };
        let mut imp = vec![0u8; 9];
        imp[4] = 255;
        assert_eq!(run(&imp, 1), [0, 0, 1, 42, 169, 42, 1, 0, 0]);
        let mut imp = vec![0u8; 13];
        imp[6] = 255;
        assert_eq!(run(&imp, 3), [0, 0, 0, 4, 21, 60, 85, 60, 21, 4, 0, 0, 0]);
        let step = [0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 0];
        assert_eq!(
            run(&step, 2),
            [0, 10, 71, 184, 245, 255, 255, 245, 184, 71, 10, 0]
        );
    }

    /// The worked example "Fill": white fill, black shadow from the upper
    /// left; the hole reads the blurred mask one pixel up and left.
    #[test]
    fn fill_matches_the_worked_example() {
        let p = Params {
            angle: 45,
            shift: 2,
            blur: 1,
            opacity: 100,
            interior: Interior::Fill,
            fill: [255, 255, 255],
            shadow: [0, 0, 0],
        };
        let out = cutout(&Image::new(8, 8, [0, 0, 0]), all(), &square(), &p);
        let want = [
            [7, 36, 43, 43],
            [36, 177, 212, 212],
            [43, 212, 255, 255],
            [43, 212, 255, 255],
        ];
        for (j, row) in want.iter().enumerate() {
            for (i, &v) in row.iter().enumerate() {
                assert_eq!(out.get(2 + i, 2 + j), [v, v, v], "({}, {})", 2 + i, 2 + j);
            }
        }
    }

    /// "Keep": the picture stays, darkened by the shadow at half opacity,
    /// light from the left.
    #[test]
    fn keep_matches_the_worked_example() {
        let p = Params {
            angle: 90,
            shift: 1,
            blur: 1,
            opacity: 50,
            interior: Interior::Keep,
            fill: [255, 255, 255],
            shadow: [0, 0, 0],
        };
        let out = cutout(&Image::new(8, 8, [200, 100, 50]), all(), &square(), &p);
        assert_eq!(out.get(2, 2), [114, 57, 28]);
        assert_eq!(out.get(3, 2), [169, 84, 42]);
        assert_eq!(out.get(4, 3), [200, 100, 50]);
        assert_eq!(out.get(2, 5), [114, 57, 28]);
    }

    /// "Transparent": the hole takes the shadow's color, and what is left
    /// of each pixel is as opaque as the shadow is strong.
    #[test]
    fn transparent_matches_the_worked_example() {
        let p = Params {
            angle: 180,
            shift: 2,
            blur: 2,
            opacity: 100,
            interior: Interior::Transparent,
            fill: [255, 255, 255],
            shadow: [10, 20, 30],
        };
        let out = cutout(&Image::new(8, 8, [200, 100, 50]), all(), &square(), &p);
        assert_eq!(out.get(3, 3), [10, 20, 30]);
        let clear = clearing(&square(), all(), &p).unwrap();
        let alpha = |x, y| 255 - clear.get(x, y);
        let want = [
            [78, 20, 20, 78],
            [122, 79, 79, 122],
            [204, 187, 187, 204],
            [248, 245, 245, 248],
        ];
        for (j, row) in want.iter().enumerate() {
            for (i, &v) in row.iter().enumerate() {
                assert_eq!(alpha(2 + i, 2 + j), v, "({}, {})", 2 + i, 2 + j);
            }
        }
        assert_eq!(clear.get(0, 0), 0, "nothing outside the selection");
    }

    /// The offset is exact: Angle 60, Shift 10 moves 5 rows, not 4.
    #[test]
    fn the_offset_is_rounded_not_chopped() {
        let t = ((60 - 90) as f64).to_radians();
        assert_eq!((10.0 * t.sin()).round() as i64, -5);
        let none = Mask::empty(8, 8);
        let p = Params {
            angle: 45,
            shift: 2,
            blur: 1,
            opacity: 100,
            interior: Interior::Fill,
            fill: [255, 255, 255],
            shadow: [0, 0, 0],
        };
        assert_eq!(
            strength(&none, all(), &p),
            None,
            "nothing selected, nothing to do"
        );
    }
}

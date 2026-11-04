//! Filters › Blur › Tilt-shift and Radial blur (UX-353): the blurs of a
//! blur gallery, which change over the picture.
//!
//! - Tilt-shift: a sharp band across the picture, at an angle, with blur
//!   growing away from it up to `amount`, so a landscape looks like a
//!   miniature; a little saturation and contrast added (`pop`) completes
//!   the look. The varying blur is made from a few blurred copies of the
//!   picture, each pixel taking the blend of the two nearest its own blur.
//! - Radial blur: each pixel averaged along a circle around the center
//!   (spin) or along the line to it (zoom), with a circle of the picture
//!   left sharp.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::{prepared, rows, wide_blurred};

/// Tilt-shift's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct TiltParams {
    /// The sharp band's angle, degrees from horizontal.
    pub angle: i32,
    /// A point on the band, percent of the area's width and height.
    pub center_x: u32,
    pub center_y: u32,
    /// The band's width, percent of the area's shorter side.
    pub focus: u32,
    /// How far the blur takes to reach its full strength, percent of the
    /// shorter side.
    pub transition: u32,
    /// The strongest blur, pixels.
    pub amount: u32,
    /// Saturation and contrast added, percent.
    pub pop: u32,
}

impl Default for TiltParams {
    fn default() -> Self {
        TiltParams {
            angle: 0,
            center_x: 50,
            center_y: 50,
            focus: 25,
            transition: 40,
            amount: 24,
            pop: 25,
        }
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The planes (red, green, blue, 0..1) of colors.
fn planes(c: &[[f32; 3]]) -> [Vec<f32>; 3] {
    [0, 1, 2].map(|k| c.iter().map(|q| q[k]).collect())
}

/// Paints `roi` of `src` with a tilt-shift blur; pixels outside are
/// unchanged.
pub fn tilt_shift(src: &Image, roi: Rect, p: &TiltParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let side = w.min(h) as f32;
    let (sin, cos) = (p.angle as f32).to_radians().sin_cos();
    // The band runs along (cos, sin); its normal is (-sin, cos).
    let (cx, cy) = (
        p.center_x.min(100) as f32 / 100.0 * w as f32,
        p.center_y.min(100) as f32 / 100.0 * h as f32,
    );
    let half = p.focus.min(100) as f32 / 100.0 * side / 2.0;
    let reach = p.transition.clamp(1, 100) as f32 / 100.0 * side * 0.75 + 1.0;
    let sigma_max = (p.amount.max(1) as f32 / 2.0).max(0.5);
    // Copies at growing blur: none, then four.
    let levels: Vec<f32> = [0.0, 0.15, 0.3, 0.55, 1.0]
        .iter()
        .map(|f| f * sigma_max)
        .collect();
    let src_planes = planes(&c);
    let copies: Vec<[Vec<f32>; 3]> = levels
        .iter()
        .map(|&s| {
            if s <= 0.0 {
                src_planes.clone()
            } else {
                [0, 1, 2].map(|k| wide_blurred(&src_planes[k], w, h, s))
            }
        })
        .collect();
    let pop = p.pop.min(100) as f32 / 100.0;
    let pixels = rows(h, |y| {
        (0..w)
            .map(|x| {
                let d = ((x as f32 + 0.5 - cx) * -sin + (y as f32 + 0.5 - cy) * cos).abs();
                let s = smoothstep(half, half + reach, d) * sigma_max;
                // The two copies this pixel's blur lies between.
                let i = levels
                    .iter()
                    .rposition(|&l| l <= s)
                    .unwrap_or(0)
                    .min(levels.len() - 2);
                let t = ((s - levels[i]) / (levels[i + 1] - levels[i]).max(1e-6)).clamp(0.0, 1.0);
                let at = y * w + x;
                let mut px = [0.0f32; 3];
                for k in 0..3 {
                    px[k] = copies[i][k][at] * (1.0 - t) + copies[i + 1][k][at] * t;
                }
                // The miniature's color: richer and a little harder.
                let luma = 0.3 * px[0] + 0.59 * px[1] + 0.11 * px[2];
                px.map(|v| {
                    let v = luma + (v - luma) * (1.0 + 0.6 * pop);
                    ((v - 0.5) * (1.0 + 0.25 * pop) + 0.5).clamp(0.0, 1.0)
                })
            })
            .collect()
    });
    for y in 0..h {
        for x in 0..w {
            out.set(
                roi.x + x,
                roi.y + y,
                pixels[y * w + x].map(|v| (v * 255.0).round() as u8),
            );
        }
    }
    out
}

/// How a radial blur smears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radial {
    /// Around the center, as a turning picture.
    Spin,
    /// Along the line to the center, as a zoom during the exposure.
    Zoom,
}

/// Radial blur's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct RadialParams {
    pub method: Radial,
    /// How strong, percent: a spin of up to 60 degrees, a zoom of up to a
    /// half of the distance to the center.
    pub amount: u32,
    /// The center, percent of the area's width and height.
    pub center_x: u32,
    pub center_y: u32,
    /// The sharp circle around the center, percent of the shorter side.
    pub clear: u32,
}

impl Default for RadialParams {
    fn default() -> Self {
        RadialParams {
            method: Radial::Spin,
            amount: 30,
            center_x: 50,
            center_y: 50,
            clear: 10,
        }
    }
}

/// The color of the planes at a point (bilinear, edges held).
fn sample(pl: &[Vec<f32>; 3], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
    let (x, y) = (
        (x - 0.5).clamp(0.0, w as f32 - 1.0),
        (y - 0.5).clamp(0.0, h as f32 - 1.0),
    );
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    [0, 1, 2].map(|k| {
        let top = pl[k][y0 * w + x0] * (1.0 - tx) + pl[k][y0 * w + x1] * tx;
        let bottom = pl[k][y1 * w + x0] * (1.0 - tx) + pl[k][y1 * w + x1] * tx;
        top * (1.0 - ty) + bottom * ty
    })
}

/// Paints `roi` of `src` with a radial blur; pixels outside are unchanged.
pub fn radial_blur(src: &Image, roi: Rect, p: &RadialParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let side = w.min(h) as f32;
    let (cx, cy) = (
        p.center_x.min(100) as f32 / 100.0 * w as f32,
        p.center_y.min(100) as f32 / 100.0 * h as f32,
    );
    let clear = p.clear.min(100) as f32 / 100.0 * side / 2.0;
    let strength = p.amount.min(100) as f32 / 100.0;
    let pl = planes(&c);
    let pixels = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let r = (dx * dx + dy * dy).sqrt();
                // Sharp in the circle, blurring in over a fifth of the size.
                let f = smoothstep(clear, clear + 0.2 * side, r) * strength;
                if f <= 0.0 {
                    return c[y * w + x];
                }
                // About a sample for each pixel the smear covers, so a long
                // smear is not stepped.
                let length = match p.method {
                    Radial::Spin => r * f * 60.0f32.to_radians(),
                    Radial::Zoom => r * f * 0.5,
                };
                let n = ((length / 1.2) as usize).clamp(8, 160);
                let mut sum = [0.0f32; 3];
                for k in 0..n {
                    let u = k as f32 / (n - 1) as f32 - 0.5;
                    let (sx, sy) = match p.method {
                        Radial::Spin => {
                            let (s, co) = (u * f * 60.0f32.to_radians()).sin_cos();
                            (cx + dx * co - dy * s, cy + dx * s + dy * co)
                        }
                        Radial::Zoom => {
                            let z = 1.0 + u * f * 0.5;
                            (cx + dx * z, cy + dy * z)
                        }
                    };
                    let q = sample(&pl, w, h, sx, sy);
                    for j in 0..3 {
                        sum[j] += q[j];
                    }
                }
                sum.map(|v| v / n as f32)
            })
            .collect()
    });
    for y in 0..h {
        for x in 0..w {
            out.set(
                roi.x + x,
                roi.y + y,
                pixels[y * w + x].map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of fine vertical stripes: sharp where they stay.
    fn stripes(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let v = if x % 2 == 0 { 20 } else { 235 };
                img.set(x, y, [v, v, v]);
            }
        }
        img
    }

    /// How much the stripes vary along a row (contrast left).
    fn contrast(img: &Image, y: usize, x0: usize, x1: usize) -> i32 {
        let v: Vec<i32> = (x0..x1).map(|x| img.get(x, y)[0] as i32).collect();
        v.iter().max().unwrap() - v.iter().min().unwrap()
    }

    /// The band stays sharp and the blur grows away from it.
    #[test]
    fn tilt_shift_keeps_a_band_sharp_and_blurs_away_from_it() {
        let img = stripes(120, 120);
        let p = TiltParams {
            pop: 0,
            ..TiltParams::default()
        };
        let out = tilt_shift(&img, img.rect(), &p);
        let mid = contrast(&out, 60, 20, 100);
        let near = contrast(&out, 30, 20, 100);
        let far = contrast(&out, 4, 20, 100);
        assert!(mid > 200, "the band is sharp: {mid}");
        assert!(far < mid / 3, "far from it is blurred: {far} against {mid}");
        assert!(far <= near && near <= mid, "blur grows: {mid} {near} {far}");
    }

    /// The band follows the angle.
    #[test]
    fn tilt_shift_band_turns_with_the_angle() {
        let img = stripes(120, 120);
        // A band at 90 degrees is vertical: the middle column is sharp,
        // the edge ones are not (stripes are vertical, so look across a column).
        let p = TiltParams {
            angle: 90,
            pop: 0,
            ..TiltParams::default()
        };
        let out = tilt_shift(&img, img.rect(), &p);
        let col = |x: usize| -> i32 {
            let v: Vec<i32> = (50..70).map(|y| out.get(x, y)[0] as i32).collect();
            let s = v.iter().max().unwrap() - v.iter().min().unwrap();
            // Along a column the stripes do not change; compare neighbors.
            let n = (out.get(x, 60)[0] as i32 - out.get((x + 1).min(119), 60)[0] as i32).abs();
            s.max(n)
        };
        assert!(
            col(60) > col(4),
            "sharp in the middle: {} against {}",
            col(60),
            col(4)
        );
    }

    /// Outside the area nothing changes, and a flat picture stays flat
    /// (without pop).
    #[test]
    fn tilt_shift_stays_in_its_area_and_keeps_flat_flat() {
        let img = stripes(80, 60);
        let roi = Rect {
            x: 10,
            y: 10,
            w: 40,
            h: 30,
        };
        let out = tilt_shift(&img, roi, &TiltParams::default());
        assert_eq!(out.get(5, 5), img.get(5, 5));
        assert_eq!(out.get(70, 50), img.get(70, 50));
        let flat = Image::new(50, 40, [120, 90, 60]);
        let p = TiltParams {
            pop: 0,
            ..TiltParams::default()
        };
        assert_eq!(tilt_shift(&flat, flat.rect(), &p), flat);
    }

    /// Pop makes the colors richer.
    #[test]
    fn pop_adds_saturation() {
        let img = Image::new(40, 40, [150, 100, 90]);
        let out = tilt_shift(
            &img,
            img.rect(),
            &TiltParams {
                pop: 100,
                ..TiltParams::default()
            },
        );
        let spread = |i: &Image| {
            let p = i.get(20, 20);
            p[0] as i32 - p[2] as i32
        };
        assert!(spread(&out) > spread(&img), "{:?}", out.get(20, 20));
    }

    /// A bright dot far from the center smears along a circle with a spin
    /// and along the line to the center with a zoom.
    #[test]
    fn spin_smears_along_the_circle_and_zoom_along_the_ray() {
        let mut img = Image::new(121, 121, [0, 0, 0]);
        // A dot to the right of the center.
        for y in 59..62 {
            for x in 99..102 {
                img.set(x, y, [255, 255, 255]);
            }
        }
        let spin = radial_blur(
            &img,
            img.rect(),
            &RadialParams {
                amount: 40,
                ..RadialParams::default()
            },
        );
        // Along the circle: vertically, as the dot is to the right.
        assert!(
            spin.get(100, 66)[0] > 20,
            "spin smears up and down: {:?}",
            spin.get(100, 66)
        );
        assert!(
            spin.get(112, 60)[0] < 10,
            "not outward: {:?}",
            spin.get(112, 60)
        );
        let zoom = radial_blur(
            &img,
            img.rect(),
            &RadialParams {
                method: Radial::Zoom,
                amount: 100,
                ..RadialParams::default()
            },
        );
        assert!(
            zoom.get(106, 60)[0] > 20,
            "zoom smears outward: {:?}",
            zoom.get(106, 60)
        );
        assert!(
            zoom.get(100, 68)[0] < 10,
            "not around: {:?}",
            zoom.get(100, 68)
        );
    }

    /// The circle around the center stays sharp.
    #[test]
    fn the_center_stays_sharp() {
        let img = stripes(100, 100);
        let out = radial_blur(
            &img,
            img.rect(),
            &RadialParams {
                amount: 100,
                clear: 30,
                ..RadialParams::default()
            },
        );
        assert_eq!(out.get(50, 50), img.get(50, 50));
        assert_eq!(out.get(52, 48), img.get(52, 48));
    }
}

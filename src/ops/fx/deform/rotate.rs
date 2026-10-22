//! Transformation → Rotate → Area / Image.
//!
//! Two tools in one module:
//! * **Rotate Area** (dialog "Choosing rotation angle": Angle edit-updown,
//!   Preview toggle, Interpolate check box) rotates the picture *inside* the
//!   selection about the center of the selection's bounding box; the canvas
//!   and the selection keep their place.
//! * **Rotate Image** (Angle, Background color button "Fill color",
//!   Interpolate) rotates the whole image; the canvas grows to the bounding
//!   box of the rotated picture and the uncovered corners take the fill color.
//!
//! Parameters: the angle is kept in 1/100 degree (default 9000 = 90°); the
//! dialog edits it in 0.1° steps (one decimal, limit 3599 → 0..359.9°, value
//! ×10 on read-back). `Interpolate` defaults to on. The fill color defaults to
//! 0,0,0 = black.
//!
//! Fixed-point maths (both tools):
//! * `a = angle_centi · 0.0001745277777777778` (π taken as 3.1415),
//!   `C = trunc(cos a · 4096.5)`, `S = trunc(sin a · 4096.5)`.
//!   With that π the right angles give exact `C, S ∈ {0, ±4096}`.
//! * Coordinates are in 1/16 pixel relative to the center of the destination
//!   rectangle (`u`, `v`); the source position is
//!   `sx = (C·u − S·v)/4096 + cx`, `sy = (C·v + S·u)/4096 + cy` with C-style
//!   truncating division. Work-area rows are bottom-up (page 0 at the bottom),
//!   and the code computes in that frame. With `src = R(θ)·dst` in a y-up
//!   frame a positive angle turns the picture **clockwise** on screen — the
//!   opposite sense to `transform::rotate`, whose mapping is `R(−θ)`.
//! * Sampling: nearest = `floor(s/16)`; Interpolate = 4-tap bilinear with
//!   weights from a 16×16 table `T[a][b] = a·b·256/225`:
//!   `(p00·T[15−fx][15−fy] + p10·T[fx][15−fy] + p11·T[fx][fy] + p01·T[fy][15−fx]) >> 8`.
//!   `T[15][15]` is 256, so integer positions are exact copies (a byte table
//!   would clamp it to 255 and darken them by one level). Other weight sums
//!   are 253..256 (truncation). At the last column/row the right/lower
//!   neighbor is the pixel itself (`fx = 0`).
//!
//! **Center convention.** Both the destination and the source use pixel
//! centers (`u = 16·i + 8 − 8·W`, `cx = 8·w − 8`), which makes multiples of
//! 90° exact. Mixing conventions (`u = 16·i − 8·W`, the left edge of the
//! destination pixel, with a source center of `8·w + 8`) would put the
//! rotation center half a pixel off along the rotated axes: at 0° every
//! interpolated pixel would be a 50/50 blend with its right/lower neighbor,
//! and at 90° Rotate Image would fill the whole first row with the background
//! color and drop the first source column.
//!
//! Compared with `transform::rotate` and `rotate_fragment`: angle resolution
//! 0.1° instead of whole degrees; nearest sampling available (Interpolate
//! off); the bilinear weights go through the table (>> 8) instead of `/225`;
//! Rotate Area works in place (`rotate_fragment` cuts the selection out as a
//! floating fragment); Rotate Image takes a fill color from its own dialog and
//! always uses the absolute-value bounding box.

use crate::core::{Image, MAX_PIXELS, Rect, Rgb};

use crate::ops::fx::deform::common::clamp_roi;

/// 0.01° in radians with π ≈ 3.1415.
const CENTI_DEG_TO_RAD: f64 = 0.0001745277777777778;

#[derive(Clone, Debug, PartialEq)]
pub struct RotateAreaParams {
    /// Degrees, clockwise on screen; kept in 1/100°, edited in 0.1° steps in
    /// 0..359.9. Default 90.
    pub angle: f64,
    /// Bilinear sampling (default on); off = nearest pixel.
    pub interpolate: bool,
}

impl Default for RotateAreaParams {
    fn default() -> Self {
        RotateAreaParams {
            angle: 90.0,
            interpolate: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RotateImageParams {
    /// Degrees, clockwise on screen (default 90).
    pub angle: f64,
    /// Bilinear sampling (default on).
    pub interpolate: bool,
    /// Color of the uncovered corners (default black).
    pub fill: Rgb,
}

impl Default for RotateImageParams {
    fn default() -> Self {
        RotateImageParams {
            angle: 90.0,
            interpolate: true,
            fill: [0, 0, 0],
        }
    }
}

/// Angle in hundredths of a degree, reduced to (−36000, 36000).
fn centi(angle: f64) -> i64 {
    if !angle.is_finite() {
        return 0;
    }
    ((angle % 360.0) * 100.0).round() as i64
}

/// Bring a 1/100° angle into 0..=36000.
fn normalize_centi(mut a: i64) -> i64 {
    if a > 36000 {
        a -= 36000 * ((a - 1) / 36000);
    }
    if a < 0 {
        a += 36000 * ((35999 - a) / 36000);
    }
    a
}

/// `(C, S) = (trunc(cos·4096.5), trunc(sin·4096.5))`.
pub fn rotation_coeffs(angle_centi: i64) -> (i64, i64) {
    let a = angle_centi as f64 * CENTI_DEG_TO_RAD;
    (
        (a.cos() * 4096.5).trunc() as i64,
        (a.sin() * 4096.5).trunc() as i64,
    )
}

/// C-style truncating division by 4096.
#[inline]
fn div4096(v: i64) -> i64 {
    v / 4096
}

/// Bilinear weight table `T[16a + b] = a·b·256/225`. `T[15][15]` stays 256
/// rather than being clamped to a byte (255), which would darken every exactly
/// aligned sample by one level (`255·v >> 8`); the same holds in `rubber`.
fn weight(a: i64, b: i64) -> u32 {
    (a * b * 256 / 225) as u32
}

/// Inverse mapping shared by both tools: destination pixel `(i, j)` of a
/// `dw × dh` rectangle → source position in 1/16 px relative to a `sw × sh`
/// rectangle with the same center (pixel-center convention, see module docs).
pub fn rotate_map(
    c: i64,
    s: i64,
    (dw, dh): (i64, i64),
    (sw, sh): (i64, i64),
    i: i64,
    j: i64,
) -> (i64, i64) {
    // Pixel centers on both sides (see the module docs on the center convention).
    let u = 16 * i + 8 - 8 * dw;
    let v = 16 * j + 8 - 8 * dh;
    let sx = div4096(c * u - s * v) + 8 * sw - 8;
    let sy = div4096(c * v + s * u) + 8 * sh - 8;
    (sx, sy)
}

/// Sample `src` at `(sx, sy)` (1/16 px, absolute). The caller has checked that
/// `floor(s/16)` is inside the image.
fn sample(src: &Image, sx: i64, sy: i64, interpolate: bool) -> Rgb {
    let (mut x, mut y) = (sx >> 4, sy >> 4);
    if !interpolate {
        return src.get(x as usize, y as usize);
    }
    let (mut fx, mut fy) = (sx & 15, sy & 15);
    let (w, h) = (src.w as i64, src.h as i64);
    let x1 = if x >= w - 1 {
        x = w - 1;
        fx = 0;
        x
    } else {
        x + 1
    };
    let y1 = if y >= h - 1 {
        y = h - 1;
        fy = 0;
        y
    } else {
        y + 1
    };
    let w00 = weight(15 - fx, 15 - fy);
    let w10 = weight(fx, 15 - fy);
    let w11 = weight(fx, fy);
    let w01 = weight(fy, 15 - fx);
    let p00 = src.get(x as usize, y as usize);
    let p10 = src.get(x1 as usize, y as usize);
    let p11 = src.get(x1 as usize, y1 as usize);
    let p01 = src.get(x as usize, y1 as usize);
    let mut out = [0u8; 3];
    for k in 0..3 {
        let v =
            p00[k] as u32 * w00 + p10[k] as u32 * w10 + p11[k] as u32 * w11 + p01[k] as u32 * w01;
        out[k] = (v >> 8).min(255) as u8;
    }
    out
}

/// In the bottom-up work-area frame (pass a ROI with `y` counted from the
/// bottom): the rectangle (x, y, w, h) — possibly extending past the image — whose
/// pixels Rotate Area may use as sources: the selection's bounding box grown to
/// the rotated box plus a one-pixel border.
pub fn rotate_area_source_rect(roi: Rect, angle: f64) -> (i64, i64, i64, i64) {
    let a = normalize_centi(36000 - centi(angle));
    let (c, s) = rotation_coeffs(a);
    let (w, h) = (roi.w as i64, roi.h as i64);
    let nw = div4096((s * h).abs() + (c * w).abs());
    let nh = div4096((s * w).abs() + (c * h).abs());
    // (w − W')/2 truncates toward zero.
    (
        roi.x as i64 + (w - nw) / 2 - 1,
        roi.y as i64 + (h - nh) / 2 - 1,
        nw + 2,
        nh + 2,
    )
}

/// Transformation → Rotate → Area: every pixel of `roi` takes the picture
/// rotated by `angle` about the center of `roi`. Sources may come from outside
/// the ROI (the corners of a rotated rectangle show the surrounding image) but
/// only from [`rotate_area_source_rect`] clipped to the image, minus that
/// clipped rectangle's last column and row (its right/bottom edge is
/// exclusive); destination pixels whose source falls outside are left
/// unchanged.
///
/// This is the in-place mode. A floating-fragment mode (the rotated
/// bounding-box size, pixels whose source lies outside the selection shape
/// transparent) is what `rotate_fragment` does; it is not repeated here.
pub fn rotate_area(src: &Image, roi: Rect, params: &RotateAreaParams) -> Image {
    let Some(r) = clamp_roi(roi, src.w, src.h) else {
        return src.clone();
    };
    // All maths in the bottom-up work-area frame.
    let src = &flip_rows(src);
    let r = Rect {
        y: src.h - (r.y + r.h),
        ..r
    };
    let mut out = src.clone();
    let (c, s) = rotation_coeffs(centi(params.angle));
    let (ex, ey, ew, eh) = rotate_area_source_rect(r, params.angle);
    let (iw, ih) = (src.w as i64, src.h as i64);
    let vx0 = ex.max(0);
    let vy0 = ey.max(0);
    let vx1 = (ex + ew).min(iw) - 1;
    let vy1 = (ey + eh).min(ih) - 1;
    let (w, h) = (r.w as i64, r.h as i64);
    for j in 0..h {
        for i in 0..w {
            let (sx, sy) = rotate_map(c, s, (w, h), (w, h), i, j);
            let (sx, sy) = (sx + 16 * r.x as i64, sy + 16 * r.y as i64);
            let (x, y) = (sx >> 4, sy >> 4);
            if x < vx0 || x >= vx1 || y < vy0 || y >= vy1 {
                continue;
            }
            out.set(
                r.x + i as usize,
                r.y + j as usize,
                sample(src, sx, sy, params.interpolate),
            );
        }
    }
    flip_rows(&out)
}

/// Top-down `Image` ↔ bottom-up work-area row order (its own inverse).
fn flip_rows(img: &Image) -> Image {
    let mut out = img.clone();
    for y in 0..img.h {
        out.row_mut(img.h - 1 - y).copy_from_slice(img.row(y));
    }
    out
}

/// Output size of Rotate Image:
/// `W' = (|h·S| + |w·C|)/4096`, `H' = (|w·S| + |h·C|)/4096`.
pub fn rotate_image_size(w: usize, h: usize, angle: f64) -> (usize, usize) {
    let (c, s) = rotation_coeffs(centi(angle));
    let (w, h) = (w as i64, h as i64);
    let nw = div4096((h * s).abs() + (w * c).abs()).max(1);
    let nh = div4096((w * s).abs() + (h * c).abs()).max(1);
    (nw as usize, nh as usize)
}

/// Transformation → Rotate → Image: rotate the whole picture by `angle`
/// (clockwise on screen) onto a canvas of [`rotate_image_size`]; destination
/// pixels whose source (`floor(s/16)`) is outside the image take `fill`.
/// Returns `None` if the new canvas would exceed [`MAX_PIXELS`] or the source
/// is empty.
pub fn rotate_image(src: &Image, params: &RotateImageParams) -> Option<Image> {
    if src.w == 0 || src.h == 0 {
        return None;
    }
    let (nw, nh) = rotate_image_size(src.w, src.h, params.angle);
    if nw.checked_mul(nh).is_none_or(|n| n > MAX_PIXELS) {
        return None;
    }
    let (c, s) = rotation_coeffs(centi(params.angle));
    let src = &flip_rows(src);
    let (w, h) = (src.w as i64, src.h as i64);
    let mut out = Image::new(nw, nh, params.fill);
    for j in 0..nh as i64 {
        for i in 0..nw as i64 {
            let (sx, sy) = rotate_map(c, s, (nw as i64, nh as i64), (w, h), i, j);
            let (x, y) = (sx >> 4, sy >> 4);
            if x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            out.set(
                i as usize,
                j as usize,
                sample(src, sx, sy, params.interpolate),
            );
        }
    }
    Some(flip_rows(&out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::deform::common::{gradient, outside_unchanged};

    fn nearest(angle: f64) -> RotateImageParams {
        RotateImageParams {
            angle,
            interpolate: false,
            fill: [1, 2, 3],
        }
    }

    #[test]
    fn coefficients_at_right_angles() {
        assert_eq!(rotation_coeffs(0), (4096, 0));
        assert_eq!(rotation_coeffs(9000), (0, 4096));
        assert_eq!(rotation_coeffs(18000), (-4096, 0));
        assert_eq!(rotation_coeffs(27000), (0, -4096));
        // 45°: cos(0.7853749)·4096.5 = 2896.73…
        assert_eq!(rotation_coeffs(4500), (2896, 2896));
    }

    #[test]
    fn weight_table_values() {
        assert_eq!(weight(15, 15), 256); // not clamped to a byte (255)
        assert_eq!(weight(8, 8), 72);
        assert_eq!(weight(15, 1), 17);
        assert_eq!(weight(0, 9), 0);
    }

    #[test]
    fn image_90_is_exact_clockwise() {
        let img = gradient(5, 3);
        let r = rotate_image(&img, &nearest(90.0)).unwrap();
        assert_eq!((r.w, r.h), (3, 5));
        // Clockwise on screen: dst(x, y) = src(y, H − 1 − x).
        for y in 0..5 {
            for x in 0..3 {
                assert_eq!(r.get(x, y), img.get(y, 2 - x), "{x},{y}");
            }
        }
        let p = RotateImageParams {
            interpolate: true,
            ..nearest(180.0)
        };
        let r = rotate_image(&img, &p).unwrap();
        // Exact positions are exact copies (a byte weight table would lose one level here).
        assert_eq!(r.get(0, 0), img.get(4, 2));
    }

    #[test]
    fn image_zero_angle_nearest_is_identity() {
        let img = gradient(6, 4);
        assert_eq!(rotate_image(&img, &nearest(0.0)).unwrap(), img);
        assert_eq!(rotate_image(&img, &nearest(360.0)).unwrap(), img);
    }

    #[test]
    fn image_45_grows_and_fills_corners() {
        let img = gradient(20, 10);
        let r = rotate_image(&img, &nearest(45.0)).unwrap();
        // (|10·2896| + |20·2896|)/4096 = 21
        assert_eq!((r.w, r.h), (21, 21));
        assert_eq!(r.get(0, 0), [1, 2, 3]);
        assert_ne!(r.get(10, 10), [1, 2, 3]);
        assert_eq!(r, rotate_image(&img, &nearest(45.0)).unwrap());
    }

    #[test]
    fn area_default_rotates_inside_roi_only() {
        let img = gradient(16, 12);
        let roi = Rect {
            x: 3,
            y: 2,
            w: 8,
            h: 8,
        };
        let p = RotateAreaParams {
            angle: 90.0,
            interpolate: false,
        };
        let out = rotate_area(&img, roi, &p);
        assert!(outside_unchanged(&img, &out, roi));
        for j in 0..8 {
            for i in 0..8 {
                assert_eq!(out.get(3 + i, 2 + j), img.get(3 + j, 2 + 7 - i));
            }
        }
        let d = rotate_area(&img, roi, &RotateAreaParams::default());
        assert_ne!(d, img);
        assert!(outside_unchanged(&img, &d, roi));
        assert_eq!(d, rotate_area(&img, roi, &RotateAreaParams::default()));
    }

    #[test]
    fn area_source_rect_matches_original() {
        // 45° on 10×10 at (5,5): W' = H' = (2896·10·2)/4096 = 14,
        // x0 = 5 + (10 − 14)/2 − 1 = 2, size 16.
        let r = rotate_area_source_rect(
            Rect {
                x: 5,
                y: 5,
                w: 10,
                h: 10,
            },
            45.0,
        );
        assert_eq!(r, (2, 2, 16, 16));
    }

    #[test]
    fn degenerate_sizes_do_not_panic() {
        for (w, h) in [(1, 1), (1, 9), (9, 1)] {
            let img = gradient(w, h);
            for a in [0.0, 33.3, 90.0, 180.0, -270.0, 1e9, f64::NAN] {
                let _ = rotate_image(
                    &img,
                    &RotateImageParams {
                        angle: a,
                        ..Default::default()
                    },
                );
                let p = RotateAreaParams {
                    angle: a,
                    interpolate: true,
                };
                let _ = rotate_area(&img, img.rect(), &p);
                let _ = rotate_area(
                    &img,
                    Rect {
                        x: w - 1,
                        y: h - 1,
                        w: 5,
                        h: 5,
                    },
                    &p,
                );
                let _ = rotate_area(
                    &img,
                    Rect {
                        x: 40,
                        y: 40,
                        w: 5,
                        h: 5,
                    },
                    &p,
                );
            }
        }
        assert!(rotate_image(&Image::new(0, 0, [0; 3]), &RotateImageParams::default()).is_none());
    }
}

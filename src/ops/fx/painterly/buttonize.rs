//! Effects → Stylize → Buttonize.
//!
//! Embosses the selection's shape so it looks like a raised button: the
//! edges that face the light get lighter, the opposite edges darker, and
//! everything away from the outline stays exactly as it was.
//!
//! ```text
//! M      = selection > 127 ? 255 : 0     (whole area when nothing is selected)
//! sigma  = (B + 1) / sqrt(2 ln 255)      (the kernel falls to 1/255 at B + 1)
//! P      = Gaussian(M, sigma), rounded to 0..=255, zeros outside the area
//! theta  = (A' + 180) deg,  A' = 90 - Angle   (see "Angle:" below)
//! t      = trunc((g_up·100cos theta + g_x·100sin theta) · 0.01)
//!          g = central differences of P, not halved
//! bump   = clamp(127 + t · max(1, B / 5), 0, 255)
//! v'     = clamp(v + (bump·C)/50 - (127·C)/50, 0, 255)   (integer, truncating)
//! ```
//!
//! Flat parts of the blurred mask give bump 127, which cancels exactly, so
//! the inside of the selection (away from its edge) and everything far from
//! it are bit-identical. Contrast 0 changes nothing; 50 adds `bump - 127`.
//!
//! Blur: a direct separable Gaussian with this sigma (kernel cut at 4
//! sigma), rounded to whole levels. A 4th-order recursive (Deriche)
//! Gaussian gives the same bevel up to a level here and there.
//!
//! Angle: as elsewhere in Pixtorium, the direction the light comes from,
//! counter-clockwise from the right (0 = from the right, 90 = from the
//! top), so the default 45 lights the upper-right edges. In bottom-up row
//! order that is `A = 90 - Angle`.
//!
//! Only `roi` changes; blending through the (soft) selection is left to the
//! caller, so the outer half of the ramp is dropped. A feathered selection
//! is still made hard (> 127) for the bump.
//!
//! A Border size of 0 is raised to 1.

use crate::core::{Image, Mask, Rect};
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

/// Border size range.
pub const BORDER_MIN: u32 = 1;
pub const BORDER_MAX: u32 = 50;

/// Buttonize `roi` of `src` along the shape of `mask` (selection coverage,
/// image-sized; a full mask bevels the area's own border). `angle` is the
/// light's direction in degrees counter-clockwise from the right, `border`
/// the bevel width in pixels (1..=50), `contrast` the strength in % (50 is
/// gain 1). Pixels outside `roi` are copied unchanged.
pub fn buttonize(
    src: &Image,
    roi: Rect,
    mask: &Mask,
    angle: f32,
    border: u32,
    contrast: u32,
) -> Image {
    let mut out = src.clone();
    let roi = clip(roi, src);
    if roi.is_empty() || contrast == 0 {
        return out;
    }
    let b = border.max(BORDER_MIN);
    let sigma = (b as f64 + 1.0) / (2.0 * 255f64.ln()).sqrt();
    let r = (4.0 * sigma).ceil() as usize;
    // The buffer covers roi and everything the blur and the differences
    // can reach; beyond it the mask is zero (zero padding).
    let pad = r + 1;
    let (bw, bh) = (roi.w + 2 * pad, roi.h + 2 * pad);
    let (ox, oy) = (roi.x as isize - pad as isize, roi.y as isize - pad as isize);

    // 1. The hard mask, zero outside roi.
    let mut m = vec![0f32; bw * bh];
    for y in 0..roi.h {
        let my = roi.y + y;
        if my >= mask.h {
            break;
        }
        for x in 0..roi.w {
            let mx = roi.x + x;
            if mx < mask.w && mask.data[my * mask.w + mx] > 127 {
                m[(y + pad) * bw + x + pad] = 255.0;
            }
        }
    }

    // 2. Blur, rounded to whole levels.
    let p = blur(&m, bw, bh, sigma, r);

    // 3. Emboss into a bump around 127, and 4. add it to every channel.
    let a_orig = 90.0 - angle as f64;
    let theta = (a_orig + 180.0).to_radians();
    let sn = theta.sin() * 100.0;
    let cs = theta.cos() * 100.0;
    let k = (b / 5).max(1) as i32;
    let c = contrast as i32;
    let off = 127 * c / 50;
    let at = |x: usize, y: usize| p[y * bw + x];
    for y in 0..roi.h {
        let by = y + pad;
        for x in 0..roi.w {
            let bx = x + pad;
            // Rows of the buffer grow downward (bottom-up order is reversed).
            let g_up = at(bx, by - 1) - at(bx, by + 1);
            let g_x = at(bx + 1, by) - at(bx - 1, by);
            let t = ((g_up as f64 * cs + g_x as f64 * sn) * 0.01).trunc() as i32;
            let bump = (127 + t * k).clamp(0, 255);
            let e = bump * c / 50;
            if e == off {
                continue;
            }
            let (ix, iy) = ((ox + bx as isize) as usize, (oy + by as isize) as usize);
            let px = &mut out.px[iy * src.w + ix];
            for v in px.iter_mut() {
                *v = (*v as i32 - off + e).clamp(0, 255) as u8;
            }
        }
    }
    out
}

fn clip(r: Rect, img: &Image) -> Rect {
    let x = r.x.min(img.w);
    let y = r.y.min(img.h);
    Rect {
        x,
        y,
        w: r.w.min(img.w - x),
        h: r.h.min(img.h - y),
    }
}

/// A separable Gaussian over a `w` × `h` plane with zeros beyond it,
/// rounded and clamped to 0..=255.
fn blur(m: &[f32], w: usize, h: usize, sigma: f64, r: usize) -> Vec<i32> {
    let mut k: Vec<f64> = (0..=2 * r)
        .map(|i| {
            let d = i as f64 - r as f64;
            (-(d * d) / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let s: f64 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= s);

    // Columns first.
    let col_row = |y: usize| -> Vec<f32> {
        let mut row = vec![0f64; w];
        for (i, kv) in k.iter().enumerate() {
            let sy = y as isize + i as isize - r as isize;
            if sy < 0 || sy >= h as isize {
                continue;
            }
            let src = &m[sy as usize * w..(sy as usize + 1) * w];
            for (o, &v) in row.iter_mut().zip(src) {
                *o += kv * v as f64;
            }
        }
        row.into_iter().map(|v| v as f32).collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let cols: Vec<Vec<f32>> = (0..h).into_par_iter().map(col_row).collect();
    #[cfg(target_arch = "wasm32")]
    let cols: Vec<Vec<f32>> = (0..h).map(col_row).collect();

    let row_row = |src: &Vec<f32>| -> Vec<i32> {
        (0..w)
            .map(|x| {
                let mut acc = 0f64;
                for (i, kv) in k.iter().enumerate() {
                    let sx = x as isize + i as isize - r as isize;
                    if sx >= 0 && sx < w as isize {
                        acc += kv * src[sx as usize] as f64;
                    }
                }
                ((acc as f32).round() as i32).clamp(0, 255)
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<i32>> = cols.par_iter().map(row_row).collect();
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<i32>> = cols.iter().map(row_row).collect();
    rows.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAY: [u8; 3] = [128, 128, 128];

    /// A 100 × 100 gray picture with a selected 40 × 40 square at (30, 30).
    fn setup() -> (Image, Mask, Rect) {
        let img = Image::new(100, 100, GRAY);
        let mut m = Mask::empty(100, 100);
        let r = Rect {
            x: 30,
            y: 30,
            w: 40,
            h: 40,
        };
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                m.set(x, y, 255);
            }
        }
        (img, m, r)
    }

    fn lum(img: &Image, x: usize, y: usize) -> i32 {
        img.get(x, y).iter().map(|&v| v as i32).sum::<i32>() / 3
    }

    /// How far into the square from its top edge the bevel reaches.
    fn band_from_top(img: &Image) -> usize {
        (30..50).take_while(|&y| img.get(50, y) != GRAY).count()
    }

    #[test]
    fn inside_away_from_the_edge_is_unchanged() {
        let (img, m, r) = setup();
        let out = buttonize(&img, r, &m, 45.0, 10, 50);
        for y in 46..54 {
            for x in 46..54 {
                assert_eq!(out.get(x, y), GRAY, "({x}, {y})");
            }
        }
    }

    #[test]
    fn lit_edges_lighter_far_edges_darker() {
        let (img, m, r) = setup();
        let out = buttonize(&img, r, &m, 45.0, 10, 50);
        // Light from the upper right: top and right edges lighter.
        assert!(lum(&out, 50, 31) > 128, "top {}", lum(&out, 50, 31));
        assert!(lum(&out, 68, 50) > 128, "right {}", lum(&out, 68, 50));
        // Bottom and left edges darker.
        assert!(lum(&out, 50, 68) < 128, "bottom {}", lum(&out, 50, 68));
        assert!(lum(&out, 31, 50) < 128, "left {}", lum(&out, 31, 50));
        // Every channel gets the same change.
        let p = out.get(50, 31);
        assert!(p[0] == p[1] && p[1] == p[2]);
    }

    #[test]
    fn angle_zero_lights_the_right_and_ninety_the_top() {
        let (img, m, r) = setup();
        let right = buttonize(&img, r, &m, 0.0, 10, 50);
        assert!(lum(&right, 68, 50) > 128);
        assert!(lum(&right, 31, 50) < 128);
        assert_eq!(right.get(50, 31), GRAY, "an edge along the light");
        let top = buttonize(&img, r, &m, 90.0, 10, 50);
        assert!(lum(&top, 50, 31) > 128);
        assert!(lum(&top, 50, 68) < 128);
        assert_eq!(top.get(68, 50), GRAY, "an edge along the light");
    }

    #[test]
    fn contrast_zero_changes_nothing() {
        let (img, m, r) = setup();
        assert_eq!(buttonize(&img, r, &m, 45.0, 10, 0), img);
    }

    #[test]
    fn more_contrast_is_stronger() {
        let (img, m, r) = setup();
        let a = buttonize(&img, r, &m, 45.0, 10, 25);
        let b = buttonize(&img, r, &m, 45.0, 10, 100);
        assert!(lum(&b, 50, 31) > lum(&a, 50, 31));
        assert!(lum(&b, 50, 68) < lum(&a, 50, 68));
    }

    #[test]
    fn larger_border_widens_the_band() {
        let (img, m, r) = setup();
        let thin = band_from_top(&buttonize(&img, r, &m, 45.0, 2, 50));
        let wide = band_from_top(&buttonize(&img, r, &m, 45.0, 12, 50));
        assert!(thin >= 1);
        assert!(wide > thin, "{wide} vs {thin}");
    }

    #[test]
    fn no_selection_bevels_the_picture_border() {
        let img = Image::new(60, 40, GRAY);
        let out = buttonize(&img, img.rect(), &Mask::full(60, 40), 45.0, 5, 50);
        assert!(lum(&out, 30, 0) > 128, "top");
        assert!(lum(&out, 59, 20) > 128, "right");
        assert!(lum(&out, 30, 39) < 128, "bottom");
        assert!(lum(&out, 0, 20) < 128, "left");
        assert_eq!(out.get(30, 20), GRAY, "the middle");
    }

    #[test]
    fn nothing_outside_roi_changes() {
        let (img, m, _) = setup();
        let roi = Rect {
            x: 20,
            y: 25,
            w: 40,
            h: 30,
        };
        let out = buttonize(&img, roi, &m, 45.0, 10, 100);
        for y in 0..100 {
            for x in 0..100 {
                if !roi.contains(x, y) {
                    assert_eq!(out.get(x, y), GRAY, "({x}, {y})");
                }
            }
        }
        assert_ne!(out, img);
    }

    #[test]
    fn follows_the_selection_shape_not_its_box() {
        // An L-shaped selection: the inner corner gets a bevel too.
        let img = Image::new(80, 80, GRAY);
        let mut m = Mask::empty(80, 80);
        for y in 10..70 {
            for x in 10..70 {
                if x < 40 || y >= 40 {
                    m.set(x, y, 255);
                }
            }
        }
        let roi = crate::engine::catalog::mask_bounds(&m).unwrap();
        let out = buttonize(&img, roi, &m, 45.0, 6, 50);
        // The step's right edge (x = 39) faces the light from the right.
        assert!(lum(&out, 38, 25) > 128);
        // The top of the lower arm (y = 40) faces the light from the top.
        assert!(lum(&out, 55, 41) > 128);
    }
}

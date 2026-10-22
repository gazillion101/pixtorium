//! Effects → 3D Mosaic.
//!
//! The area is cut into `cell_x × cell_y` tiles (anchored at the area's
//! top-left corner; the last column/row of tiles is cut short). Every tile is
//! filled with its rounded average color and drawn as a beveled tile: a
//! flat inner face, inset by `border` pixels from each side and shifted by a
//! random offset of up to ±`defect` pixels, and four trapezoidal side faces
//! (left, top, bottom, right) whose brightness is the average plus a shade
//! proportional to `relief` and to the tile's own brightness.

use crate::ops::fx::accidents::{Image, LcgRand, Rect, clip_roi, wa_from_roi, wa_to_roi};

#[derive(Clone, Debug, PartialEq)]
pub struct Mosaic3dParams {
    /// Tile width, dialog range 2..=32, default 10.
    pub cell_x: u32,
    /// Tile height, dialog range 2..=32, default 10.
    pub cell_y: u32,
    /// Bevel width, 0..=min(cell_x, cell_y)/2, default 5.
    pub border: u32,
    /// Maximum random displacement of the flat face, 0..=border, default 0.
    pub defect: u32,
    /// Bevel shading strength, 1..=32, default 5.
    pub relief: u32,
    /// Seed of the `LcgRand` stream; default 1 (the generator's default
    /// state).
    pub seed: u32,
}

impl Default for Mosaic3dParams {
    fn default() -> Self {
        Mosaic3dParams {
            cell_x: 10,
            cell_y: 10,
            border: 5,
            defect: 0,
            relief: 5,
            seed: 1,
        }
    }
}

/// The color of one pixel of a tile.
///
/// `xi`, `r`: position inside the tile; `cw`, `nr`: tile width/height;
/// `(l, t, rt, b)`: left/top/right/bottom edges of the flat face;
/// `d` = relief shade, `d2 = 4d/5`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn face_shade(
    xi: i64,
    r: i64,
    cw: i64,
    nr: i64,
    l: i64,
    t: i64,
    rt: i64,
    b: i64,
    d: i64,
    d2: i64,
) -> Option<i64> {
    if xi >= l && xi <= rt && r >= t && r <= b {
        return None; // flat face: the average itself
    }
    // Left face: below the line (0,0)-(l,t) and above (0,nr)-(l,b).
    let left_lo = xi * t - r * l; // <= 0
    let left_hi = (b - nr) * xi + (nr - r) * l - 1; // >= 0
    if xi < l && left_hi >= 0 && left_lo <= 0 {
        return Some(-d);
    }
    // Top face: above the line (cw-1,0)-(rt,t).
    let top = (xi - cw + 1) * t + 1 + r * (cw - rt - 1);
    if t > r && left_lo > 0 && top <= 0 {
        return Some(d2 - d);
    }
    // Bottom face: below the line (rt,b)-(cw,nr).
    let bot = (nr - b) * (xi - rt) + (b - r) * (cw - rt) - 1;
    if b < r && left_hi <= 0 && bot <= 0 {
        return Some(d);
    }
    // Everything else is the right face.
    Some(d + d2)
}

/// 3D Mosaic. Bands of tiles start every `cell_y` rows, counted in row-index
/// order of the bottom-up work area.
pub fn mosaic3d(src: &Image, roi: Rect, p: &Mosaic3dParams) -> Image {
    let mut out = src.clone();
    let Some(r) = clip_roi(src, roi) else {
        return out;
    };
    let roi_clip = r;
    // Dialog clamps; the cell limit 32 is only a UI
    // limit and is relaxed here to the image size.
    let cx = (p.cell_x.max(2) as usize).min(src.w.max(2));
    let cy = (p.cell_y.max(2) as usize).min(src.h.max(2));
    let border = (p.border as i64).min((cx / 2).min(cy / 2) as i64);
    let defect = (p.defect as i64).min(border);
    let relief = p.relief.clamp(1, 1024) as i64;
    let mut rng = LcgRand::new(p.seed);
    // Work in bottom-up row order: bands start at the
    // area's bottom line, and "top"/"bottom" below are in row-index terms
    // (row-index top = picture bottom).
    let src_wa = wa_from_roi(src, r);
    let mut res = src_wa.clone();
    let (src, r) = (&src_wa, src_wa.rect());

    let mut ty = r.y;
    while ty < r.y + r.h {
        let nr = cy.min(r.y + r.h - ty);
        let mut tx = r.x;
        while tx < r.x + r.w {
            let cw = cx.min(r.x + r.w - tx);
            // Rounded average (signed truncating division, count/2 added first).
            let mut sum = [0i64; 3];
            for yy in ty..ty + nr {
                for xx in tx..tx + cw {
                    let c = src.get(xx, yy);
                    for k in 0..3 {
                        sum[k] += c[k] as i64;
                    }
                }
            }
            let n = (nr * cw) as i64;
            let avg = sum.map(|s| (s + n / 2) / n);
            // Two rand() calls per tile: horizontal then vertical offset.
            let dx = (rng.rand() as i64 % (defect + 1)) * 2 - defect;
            let dy = (rng.rand() as i64 % (defect + 1)) * 2 - defect;
            let (cwi, nri) = (cw as i64, nr as i64);
            let l = dx + border;
            let rt = cwi + dx - border;
            let t = border + dy;
            let b = nri - border + dy;
            let gray = (avg[0] + avg[1] + avg[2]) / 3;
            let d = (gray - 64) * relief / 16; // truncating toward zero
            let d2 = d * 4 / 5;
            for xi in 0..cwi {
                for ri in 0..nri {
                    let px = match face_shade(xi, ri, cwi, nri, l, t, rt, b, d, d2) {
                        None => avg.map(|v| v as u8),
                        Some(s) => avg.map(|v| (v + s).clamp(0, 255) as u8),
                    };
                    res.set(tx + xi as usize, ty + ri as usize, px);
                }
            }
            tx += cw;
        }
        ty += nr;
    }
    wa_to_roi(&mut out, roi_clip, &res);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::accidents::testutil::*;

    #[test]
    fn flat_gray_tile_known_values() {
        // Gray 192: d = (192-64)*5/16 = 40, d2 = 32.
        let img = Image::new(10, 10, [192; 3]);
        let out = mosaic3d(&img, img.rect(), &Mosaic3dParams::default());
        // Row index 0 is the picture's bottom line (image y = 9 - row).
        assert_eq!(out.get(5, 4), [192; 3]); // flat face (row 5, col 5)
        assert_eq!(out.get(0, 4), [152; 3]); // left: 192-40
        assert_eq!(out.get(5, 9), [184; 3]); // row 0 (picture bottom): 192+32-40
        assert_eq!(out.get(5, 0), [232; 3]); // row 9 (picture top): 192+40
        assert_eq!(out.get(9, 4), [255; 3]); // right: 192+72 → 255
    }

    #[test]
    fn dark_tiles_invert_the_bevel() {
        let img = Image::new(10, 10, [32; 3]);
        let out = mosaic3d(&img, img.rect(), &Mosaic3dParams::default());
        // d = (32-64)*5/16 = -10, d2 = -8.
        assert_eq!(out.get(0, 4), [42; 3]);
        assert_eq!(out.get(9, 4), [14; 3]);
    }

    #[test]
    fn deterministic_roi_and_smoke() {
        let img = gradient(37, 23);
        let roi = Rect {
            x: 4,
            y: 3,
            w: 25,
            h: 15,
        };
        let p = Mosaic3dParams {
            defect: 3,
            ..Default::default()
        };
        let a = mosaic3d(&img, roi, &p);
        assert_eq!(a, mosaic3d(&img, roi, &p));
        assert_outside_untouched(&img, &a, roi);
        smoke(|i, r| mosaic3d(i, r, &p));
        let huge = Mosaic3dParams {
            cell_x: u32::MAX,
            cell_y: u32::MAX,
            border: u32::MAX,
            defect: u32::MAX,
            relief: u32::MAX,
            seed: u32::MAX,
        };
        smoke(|i, r| mosaic3d(i, r, &huge));
    }

    #[test]
    fn default_on_gradient_is_tiled() {
        let img = gradient(40, 40);
        let out = mosaic3d(&img, img.rect(), &Mosaic3dParams::default());
        assert_ne!(out, img);
        // Tiles are anchored at the bottom-left; the flat face of the first
        // tile (cols 0..10, picture rows 30..40) is its rounded average.
        let c = out.get(5, 34);
        let avg_r = (0..10).map(|x| img.get(x, 0)[0] as u32).sum::<u32>() / 10;
        assert!((c[0] as i32 - avg_r as i32).abs() <= 1);
    }
}

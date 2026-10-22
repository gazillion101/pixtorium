//! Lens blur: what is nearer or farther than the focus is blurred more the
//! farther it is in depth, as a wide-aperture lens would. Depth comes from
//! a model (`ai::depth`); here only the optics. Blurring is done in linear
//! light (so bright points spread into bright discs) and by normalized
//! convolution over the out-of-focus parts only, so a sharp subject does
//! not bleed into the blurred background around it.

use super::color::{Planes, par_each};
use super::guided::box_mean;
use crate::core::{Image, Rect};

pub struct Lens {
    /// Blur radius, in pixels, of what is farthest from the focus.
    pub amount: f32,
    /// The depth in focus, 0 (far) ..1 (near).
    pub focus: f32,
    /// Depth either side of the focus kept sharp.
    pub range: f32,
    /// Brightens highlights before blurring (0..1): bokeh.
    pub bokeh: f32,
}

/// The depth of the focus: around `at` (pixels) if given, else the middle
/// of the picture.
pub fn focus_depth(depth: &[f32], w: usize, h: usize, at: Option<(f32, f32)>) -> f32 {
    let (cx, cy, r) = match at {
        Some((x, y)) => (x, y, (w.max(h) as f32 * 0.02).max(2.0)),
        None => (w as f32 / 2.0, h as f32 / 2.0, w.min(h) as f32 * 0.15),
    };
    let mut v = Vec::new();
    let (x0, x1) = ((cx - r).max(0.0) as usize, ((cx + r) as usize).min(w));
    let (y0, y1) = ((cy - r).max(0.0) as usize, ((cy + r) as usize).min(h));
    for y in y0..y1 {
        v.extend_from_slice(&depth[y * w + x0..y * w + x1]);
    }
    if v.is_empty() {
        return 0.5;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// Approximately a disc blur of radius `r`: three box blurs.
fn soft(p: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let b = ((r / 2.0).round() as usize).max(1);
    let a = box_mean(p, w, h, b);
    let a = box_mean(&a, w, h, b);
    box_mean(&a, w, h, b)
}

pub fn lens_blur(src: &Image, roi: Rect, depth: &[f32], lens: &Lens) -> Image {
    let (w, h) = (src.w, src.h);
    if lens.amount < 0.5 || depth.len() != w * h {
        return src.clone();
    }
    let full = src.rect();
    let mut p = Planes::from_image(src, full);
    // How out of focus each pixel is, 0..1.
    let mut t: Vec<f32> = depth.to_vec();
    let (f, r) = (lens.focus, lens.range.max(0.0));
    par_each(&mut t, |_, d| {
        let x = ((*d - f).abs() - r) / 0.35;
        let x = x.clamp(0.0, 1.0);
        *d = x * x * (3.0 - 2.0 * x);
    });
    // UX-125: the depth map is a coarse segmentation, so a thick trunk
    // or a twig tip had hard patches of the wrong blur. The map follows the
    // picture's own color edges (guided filter), so what is one thing in the
    // picture is blurred as one thing.
    let edge_r = ((lens.amount / 3.0).round() as usize).clamp(2, 24);
    let guide: [&[f32]; 3] = [&p.c[0], &p.c[1], &p.c[2]];
    t = super::guided::guided_color(guide, &t, w, h, edge_r, 0.002)
        .into_iter()
        .map(|v| v.clamp(0.0, 1.0))
        .collect();
    // Bokeh: highlights brighter before they spread.
    if lens.bokeh > 0.0 {
        let k = lens.bokeh * 4.0;
        let tt = &t;
        p.map(|i, rgb| {
            let l = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
            let s = ((l - 0.6) / 0.4).clamp(0.0, 1.0);
            let g = 1.0 + k * s * s * tt[i];
            rgb.map(|v| v * g)
        });
    }
    // Blurred versions at four radii, over the out-of-focus parts only.
    const LEVELS: usize = 4;
    let weight_blur: Vec<Vec<f32>> = (1..=LEVELS)
        .map(|k| soft(&t, w, h, lens.amount * k as f32 / LEVELS as f32))
        .collect();
    let mut blurred: Vec<[Vec<f32>; 3]> = Vec::with_capacity(LEVELS);
    for (k, wb) in weight_blur.iter().enumerate() {
        let radius = lens.amount * (k + 1) as f32 / LEVELS as f32;
        let planes = std::array::from_fn(|c| {
            let weighted: Vec<f32> = p.c[c].iter().zip(&t).map(|(v, a)| v * a).collect();
            let mut b = soft(&weighted, w, h, radius);
            for (i, v) in b.iter_mut().enumerate() {
                *v = if wb[i] > 1e-4 { *v / wb[i] } else { p.c[c][i] };
            }
            b
        });
        blurred.push(planes);
    }
    let mut out = p.c.clone();
    for (c, plane) in out.iter_mut().enumerate() {
        let (orig, bl, tt) = (&p.c[c], &blurred, &t);
        par_each(plane, |i, v| {
            let x = tt[i] * LEVELS as f32;
            let k = (x.floor() as usize).min(LEVELS);
            let frac = x - k as f32;
            let at = |k: usize| if k == 0 { orig[i] } else { bl[k - 1][c][i] };
            *v = if k >= LEVELS {
                at(LEVELS)
            } else {
                at(k) * (1.0 - frac) + at(k + 1) * frac
            };
        });
    }
    // UX-104: what is nearer than the focus is blurred over what
    // lies behind it, not only within itself: a defocused branch against a
    // sharp sky is a soft, translucent shape that spreads past its own
    // outline, not a flat cut-out with a hard edge.
    let near: Vec<f32> = t
        .iter()
        .zip(depth)
        .map(|(&t, &d)| if d > f { t } else { 0.0 })
        .collect();
    if near.iter().any(|&v| v > 0.01) {
        // How blurred the near things around each pixel are, 0..1.
        let reach = soft(&near, w, h, lens.amount);
        let near_sq: Vec<f32> = near.iter().map(|v| v * v).collect();
        let reach_sq = soft(&near_sq, w, h, lens.amount);
        let level: Vec<f32> = reach
            .iter()
            .zip(&reach_sq)
            .map(|(a, b)| {
                if *a > 1e-4 {
                    (b / a).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect();
        // Per level: the coverage of the near things and their color.
        let cover: Vec<Vec<f32>> = (1..=LEVELS)
            .map(|k| soft(&near, w, h, lens.amount * k as f32 / LEVELS as f32))
            .collect();
        let color: Vec<[Vec<f32>; 3]> = (1..=LEVELS)
            .map(|k| {
                let radius = lens.amount * k as f32 / LEVELS as f32;
                std::array::from_fn(|c| {
                    let weighted: Vec<f32> = p.c[c].iter().zip(&near).map(|(v, a)| v * a).collect();
                    let mut b = soft(&weighted, w, h, radius);
                    for (i, v) in b.iter_mut().enumerate() {
                        *v = if cover[k - 1][i] > 1e-4 {
                            *v / cover[k - 1][i]
                        } else {
                            p.c[c][i]
                        };
                    }
                    b
                })
            })
            .collect();
        // What lies behind the near things: the picture around them, with
        // them left out, so a thin branch is seen against its surroundings
        // (and a soft one lets them through).
        let behind_w: Vec<f32> = near.iter().map(|v| 1.0 - v).collect();
        let rb = (lens.amount / 6.0).max(4.0);
        let behind_cover = soft(&behind_w, w, h, rb);
        let behind: [Vec<f32>; 3] = std::array::from_fn(|c| {
            let weighted: Vec<f32> = p.c[c].iter().zip(&behind_w).map(|(v, a)| v * a).collect();
            let mut b = soft(&weighted, w, h, rb);
            for (i, v) in b.iter_mut().enumerate() {
                *v = if behind_cover[i] > 0.05 {
                    *v / behind_cover[i]
                } else {
                    p.c[c][i]
                };
            }
            b
        });
        for (c, plane) in out.iter_mut().enumerate() {
            let (cv, cl, lv, bh, nr) = (&cover, &color, &level, &behind[c], &near);
            par_each(plane, |i, v| {
                // Under a near pixel the base is what is behind it.
                *v = *v * (1.0 - nr[i]) + bh[i] * nr[i];
                let x = (lv[i] * LEVELS as f32 - 1.0).clamp(0.0, (LEVELS - 1) as f32);
                let k = (x.floor() as usize).min(LEVELS - 2);
                let frac = x - k as f32;
                let a = (cv[k][i] * (1.0 - frac) + cv[k + 1][i] * frac).clamp(0.0, 1.0);
                let col = cl[k][c][i] * (1.0 - frac) + cl[k + 1][c][i] * frac;
                // Weaker where there are only faint near things.
                let a = a * (lv[i] * 4.0).min(1.0);
                *v = *v * (1.0 - a) + col * a;
            });
        }
    }
    p.c = out;
    let mut res = src.clone();
    let mut blurred_img = src.clone();
    p.write(&mut blurred_img, full);
    for y in roi.y..roi.y + roi.h {
        res.row_mut(y)[roi.x..roi.x + roi.w]
            .copy_from_slice(&blurred_img.row(y)[roi.x..roi.x + roi.w]);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stripes (lots of detail) everywhere; depth: a near square in the
    /// middle on a far background.
    fn scene() -> (Image, Vec<f32>) {
        let (w, h) = (120, 80);
        let mut img = Image::new(w, h, [0, 0, 0]);
        let mut depth = vec![0.1f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let v = if (x / 2) % 2 == 0 { 230 } else { 30 };
                img.set(x, y, [v, v, v]);
                if (40..80).contains(&x) && (20..60).contains(&y) {
                    depth[y * w + x] = 0.9;
                }
            }
        }
        (img, depth)
    }

    fn contrast(img: &Image, x0: usize, x1: usize, y: usize) -> i32 {
        let v: Vec<i32> = (x0..x1).map(|x| img.get(x, y)[0] as i32).collect();
        v.iter().max().unwrap() - v.iter().min().unwrap()
    }

    #[test]
    fn the_focus_stays_sharp_and_the_rest_blurs() {
        let (img, depth) = scene();
        let lens = Lens {
            amount: 12.0,
            focus: focus_depth(&depth, 120, 80, None),
            range: 0.1,
            bokeh: 0.0,
        };
        assert!((lens.focus - 0.9).abs() < 1e-6, "the middle is in focus");
        let out = lens_blur(&img, img.rect(), &depth, &lens);
        assert_eq!(contrast(&out, 50, 70, 40), 200, "subject untouched");
        assert!(contrast(&out, 5, 25, 40) < 40, "background blurred");
        // Focusing on the background instead swaps them.
        let back = Lens {
            focus: focus_depth(&depth, 120, 80, Some((10.0, 10.0))),
            ..lens
        };
        let out = lens_blur(&img, img.rect(), &depth, &back);
        assert_eq!(contrast(&out, 5, 25, 40), 200);
        assert!(contrast(&out, 50, 70, 40) < 40);
    }

    /// UX-125: a depth boundary that misses the picture's own edge by
    /// a few pixels is pulled onto it: the bright strip between the two
    /// (labeled near, but one thing with the bright far side) is blurred with
    /// the far side, not left as a sharp sliver.
    #[test]
    fn the_blur_follows_the_pictures_edge_not_a_misplaced_depth_edge() {
        let (w, h) = (100, 60);
        let mut img = Image::new(w, h, [20, 20, 20]);
        let mut depth = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                // Dark left half, bright right half with fine texture.
                if x >= 50 {
                    let v = if (x + y) % 2 == 0 { 250 } else { 170 };
                    img.set(x, y, [v, v, v]);
                }
                // Depth: near up to x = 55 (5 pixels past the picture's edge).
                depth[y * w + x] = if x < 55 { 1.0 } else { 0.0 };
            }
        }
        let lens = Lens {
            amount: 12.0,
            focus: 1.0,
            range: 0.1,
            bokeh: 0.0,
        };
        let out = lens_blur(&img, img.rect(), &depth, &lens);
        // The textured strip x = 51..55 is mislabeled in focus. Its texture is
        // flattened (blurred with its bright neighbors) instead of kept.
        let strip: Vec<i32> = (51..55).map(|x| out.get(x, 30)[0] as i32).collect();
        let spread = strip.iter().max().unwrap() - strip.iter().min().unwrap();
        let sharp = 250 - 170;
        assert!(spread < sharp, "strip still sharp: {strip:?}");
        // The dark side, well inside the focus, is untouched.
        assert_eq!(out.get(10, 30), [20, 20, 20]);
    }

    #[test]
    fn a_sharp_subject_does_not_bleed_into_the_blur() {
        // A white subject on a dark, flat background.
        let (w, h) = (100, 60);
        let mut img = Image::new(w, h, [20, 20, 20]);
        let mut depth = vec![0.0f32; w * h];
        for y in 20..40 {
            for x in 40..60 {
                img.set(x, y, [250, 250, 250]);
                depth[y * w + x] = 1.0;
            }
        }
        let lens = Lens {
            amount: 20.0,
            focus: 1.0,
            range: 0.05,
            bokeh: 0.0,
        };
        let out = lens_blur(&img, img.rect(), &depth, &lens);
        // Right next to the subject, the background is still dark.
        assert!(out.get(37, 30)[0] < 40, "{:?}", out.get(37, 30));
        assert_eq!(out.get(50, 30), [250, 250, 250]);
    }

    /// UX-104: a thin near thing (a branch) against a sharp
    /// background is a soft, see-through shape that spreads past its own
    /// outline, not an opaque cut-out.
    #[test]
    fn a_blurred_near_branch_is_translucent_and_spreads() {
        let (w, h) = (160, 100);
        // A sharp, striped background, in focus (far = depth 0.1).
        let mut img = Image::new(w, h, [0, 0, 0]);
        let mut depth = vec![0.1f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let v = if (x / 3 + y / 3) % 2 == 0 { 200 } else { 120 };
                img.set(x, y, [v, v, v]);
            }
        }
        // A dark vertical branch, 4 px wide, near (depth 0.9).
        for y in 0..h {
            for x in 78..82 {
                img.set(x, y, [20, 20, 20]);
                depth[y * w + x] = 0.9;
            }
        }
        let lens = Lens {
            amount: 16.0,
            focus: 0.1,
            range: 0.05,
            bokeh: 0.0,
        };
        let out = lens_blur(&img, img.rect(), &depth, &lens);
        let mid = out.get(80, 50);
        // See-through: far lighter than the branch's own dark.
        assert!(mid[0] > 60, "the branch is opaque: {mid:?}");
        // But there: darker than the background around.
        assert!(mid[0] < 190, "the branch vanished: {mid:?}");
        // It spreads: a few pixels beside it are darker than the same
        // background without it (the stripes average 160).
        let mean = |x0: usize, x1: usize| {
            let mut sum = 0.0;
            let mut n = 0.0;
            for y in 36..60 {
                for x in x0..x1 {
                    sum += out.get(x, y)[0] as f32;
                    n += 1.0;
                }
            }
            sum / n
        };
        let beside = mean(83, 89) as i32;
        let bg = 160;
        assert!(beside < bg - 3, "no spread: {beside} against {bg}");
    }
}

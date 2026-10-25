//! Select sky (docs/requirements/usability.md, UX-135): the open sky of a
//! photo, found without a model.
//!
//! The sky is the smooth, blue or bright region that touches the top of
//! the picture. It is grown from the top edge across neighbors that change
//! gently (a sky is a gradient, never a hard edge), kept to colors near what
//! the sky looks like on that row (the haze over far mountains drifts away
//! from it), and softened at the edge. Branches, wires and skylines stop the
//! growth; holes small enough to be a bird or a cloud's dark edge are
//! filled. A picture without such a region has no sky: that is an error,
//! not a guess.

use crate::core::{Image, Mask};

/// The working size: the longer side, in pixels.
const WORK: usize = 320;
/// The biggest step between neighbors that still counts as one surface:
/// brightness, and the blue-minus-red difference (0..255).
const STEP: f32 = 1.8;
/// The biggest step along a steady gradient (a sunset's sky changes a few
/// levels a row, which is no edge), and how far a step may differ from the
/// one before it for the gradient to count as steady.
const STEP_BIG: f32 = 8.0;
const STEADY: f32 = 2.2;
/// How far a pixel may be from its row's sky color.
const NEAR: f32 = 34.0;
/// The share of the picture below which there is no sky to speak of.
const LEAST: f32 = 0.02;

/// The sky of `img` as a mask (255 = sky), or why there is none.
pub fn sky_mask(img: &Image) -> Result<Mask, String> {
    let (w, h) = (img.w, img.h);
    if w < 8 || h < 8 {
        return Err(crate::i18n::en_args(
            "This picture is too small to find a sky in.",
            &[],
        ));
    }
    let scale = (WORK as f32 / w.max(h) as f32).min(1.0);
    let (sw, sh) = (
        ((w as f32 * scale).round() as usize).max(8),
        ((h as f32 * scale).round() as usize).max(8),
    );
    let small = if (sw, sh) == (w, h) {
        img.clone()
    } else {
        crate::ops::transform::resize(img, sw, sh)
    };
    let sky = grow(&small).ok_or_else(|| {
        "No open sky found: the top of the picture is not smooth blue or bright sky. Select it by hand (Polygon or Lasso) or with Select object."
            .to_string()
    })?;
    let share = sky.iter().filter(|&&v| v).count() as f32 / (sw * sh) as f32;
    if share < LEAST {
        return Err(crate::i18n::en_args(
            "No open sky found: only a sliver of the picture looks like sky. Select it by hand (Polygon or Lasso) or with Select object.",
            &[],
        ));
    }
    // Back to the picture's size, soft at the edge.
    let plane: Vec<f32> = sky.iter().map(|&v| if v { 1.0 } else { 0.0 }).collect();
    let big = bilinear(&plane, sw, sh, w, h);
    let data = big
        .iter()
        .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        .collect();
    // The edge follows the picture, not the working grid.
    Ok(super::guided::refine_mask(
        img,
        &Mask { w, h, data },
        (w.max(h) / 160).clamp(3, 12),
    ))
}

/// Bilinear resize of a float plane.
fn bilinear(src: &[f32], w: usize, h: usize, nw: usize, nh: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        let fy = ((y as f32 + 0.5) * h as f32 / nh as f32 - 0.5).clamp(0.0, h as f32 - 1.0);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(h - 1);
        for x in 0..nw {
            let fx = ((x as f32 + 0.5) * w as f32 / nw as f32 - 0.5).clamp(0.0, w as f32 - 1.0);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(w - 1);
            let top = src[y0 * w + x0] * (1.0 - tx) + src[y0 * w + x1] * tx;
            let bot = src[y1 * w + x0] * (1.0 - tx) + src[y1 * w + x1] * tx;
            out.push(top * (1.0 - ty) + bot * ty);
        }
    }
    out
}

/// What the grown region needs to look like to be sky: blue-ish, or bright
/// and nearly colorless (overcast, haze), or warm and bright (a sunset).
fn looks_like_sky(c: [f32; 3]) -> bool {
    let l = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
    let blue = c[2] >= c[0] + 12.0 && c[2] >= c[1];
    let overcast = l >= 150.0 && sat < 0.18;
    let warm = l >= 110.0 && c[0] >= c[2] + 25.0 && sat > 0.2 && sat < 0.7 && c[0] >= c[1];
    blue || overcast || warm
}

fn grow(img: &Image) -> Option<Vec<bool>> {
    let (w, h) = (img.w, img.h);
    // A 3x3 box smooth, so film grain and JPEG noise are not an edge.
    let at = |x: isize, y: isize| {
        img.px[(y.clamp(0, h as isize - 1) as usize) * w + x.clamp(0, w as isize - 1) as usize]
    };
    let mut px = vec![[0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = [0f32; 3];
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let p = at(x as isize + dx, y as isize + dy);
                    for c in 0..3 {
                        s[c] += p[c] as f32;
                    }
                }
            }
            px[y * w + x] = [s[0] / 9.0, s[1] / 9.0, s[2] / 9.0];
        }
    }
    let lum = |p: [f32; 3]| 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2];
    let blue = |p: [f32; 3]| p[2] - p[0];
    let same = |a: [f32; 3], b: [f32; 3]| {
        (lum(a) - lum(b)).abs() <= STEP && (blue(a) - blue(b)).abs() <= STEP
    };
    // The change from `a` to `b`: in lightness and in blue-minus-red.
    let delta = |a: [f32; 3], b: [f32; 3]| (lum(b) - lum(a), blue(b) - blue(a));
    // The sky must start at the top edge: seeds are its smooth pixels.
    let mut sky = vec![false; w * h];
    let mut stack: Vec<usize> = Vec::new();
    for x in 0..w {
        let i = x;
        let below = px[w + x];
        if looks_like_sky(px[i]) && same(px[i], below) {
            sky[i] = true;
            stack.push(i);
        }
    }
    if stack.is_empty() {
        return None;
    }
    // Grow across gentle steps, and across steady gradients: a step as big
    // as a sunset's rows make is fine when the one before it was the same.
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        // The gradient already running down through this pixel (for the top
        // row, the one it starts).
        let before = Some(if y > 0 {
            delta(px[i - w], px[i])
        } else {
            delta(px[i], px[i + w])
        });
        let mut go = |j: usize, down: bool| {
            if sky[j] {
                return;
            }
            let step = delta(px[i], px[j]);
            // A sunset is a gradient from the top down: only there is a big
            // step let through (haze between hills changes sideways too).
            let steady = down
                && before.is_some_and(|b| {
                    (step.0 - b.0).abs() <= STEADY
                        && (step.1 - b.1).abs() <= STEADY
                        && step.0.abs() <= STEP_BIG
                        && step.1.abs() <= STEP_BIG
                });
            if (same(px[i], px[j]) && looks_like_sky(px[j])) || steady {
                sky[j] = true;
                stack.push(j);
            }
        };
        if x > 0 {
            go(i - 1, false);
        }
        if x + 1 < w {
            go(i + 1, false);
        }
        if y > 0 {
            go(i - w, false);
        }
        if y + 1 < h {
            go(i + w, true);
        }
    }
    // Keep to the row's own sky color: haze over mountains drifts from it
    // a step at a time, which the growth alone cannot tell.
    let mut keep = sky.clone();
    for y in 0..h {
        let row: Vec<[f32; 3]> = (0..w)
            .filter(|&x| sky[y * w + x])
            .map(|x| px[y * w + x])
            .collect();
        if row.len() < 3 {
            continue;
        }
        let median = |c: usize| {
            let mut v: Vec<f32> = row.iter().map(|p| p[c]).collect();
            v.sort_by(|a, b| a.total_cmp(b));
            v[v.len() / 2]
        };
        let m = [median(0), median(1), median(2)];
        for x in 0..w {
            if sky[y * w + x] {
                let p = px[y * w + x];
                let d =
                    ((p[0] - m[0]).powi(2) + (p[1] - m[1]).powi(2) + (p[2] - m[2]).powi(2)).sqrt();
                keep[y * w + x] = d <= NEAR;
            }
        }
    }
    // Holes inside the sky are sky when small (a bird, the dark rim of a
    // cloud), and when they are a cloud: bigger, but white or gray and
    // bright, and wholly surrounded by sky.
    let limit = (w * h) / 300;
    let cloud_limit = w * h / 8;
    let mut seen = vec![false; w * h];
    for start in 0..w * h {
        if keep[start] || seen[start] {
            continue;
        }
        let mut region = vec![start];
        seen[start] = true;
        let (mut k, mut open) = (0, false);
        while k < region.len() {
            let i = region[k];
            k += 1;
            let (x, y) = (i % w, i / w);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                open = true;
            }
            let mut push = |j: usize| {
                if !keep[j] && !seen[j] {
                    seen[j] = true;
                    region.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < w {
                push(i + 1);
            }
            if y > 0 {
                push(i - w);
            }
            if y + 1 < h {
                push(i + w);
            }
        }
        let cloud = || {
            let n = region.len() as f32;
            let mean = |c: usize| region.iter().map(|&i| px[i][c]).sum::<f32>() / n;
            let m = [mean(0), mean(1), mean(2)];
            let (hi, lo) = (m[0].max(m[1]).max(m[2]), m[0].min(m[1]).min(m[2]));
            lum(m) >= 150.0 && hi > 0.0 && (hi - lo) / hi < 0.3
        };
        if !open && (region.len() <= limit || (region.len() <= cloud_limit && cloud())) {
            for i in region {
                keep[i] = true;
            }
        }
    }
    Some(keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A landscape: a blue sky that gets lighter toward the horizon above a
    /// noisy green ground, with a dark branch across the sky.
    fn landscape() -> Image {
        let (w, h) = (240usize, 180usize);
        let mut px = vec![[0u8; 3]; w * h];
        let mut seed = 12345u32;
        for y in 0..h {
            for x in 0..w {
                px[y * w + x] = if y < 110 {
                    let t = y as f32 / 110.0;
                    [
                        (110.0 + 70.0 * t) as u8,
                        (150.0 + 50.0 * t) as u8,
                        (230.0 - 10.0 * t) as u8,
                    ]
                } else {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let n = (seed >> 24) as i32 % 60 - 30;
                    [
                        (50 + n).clamp(0, 255) as u8,
                        (110 + n).clamp(0, 255) as u8,
                        (40 + n / 2).clamp(0, 255) as u8,
                    ]
                };
            }
        }
        // A dark branch: a line from the top left, across the sky.
        for x in 0..120usize {
            let y = 20 + x / 3;
            for dy in 0..3 {
                px[(y + dy) * w + x] = [40, 30, 20];
            }
        }
        Image { w, h, px }
    }

    fn at(m: &Mask, x: usize, y: usize) -> u8 {
        m.data[y * m.w + x]
    }

    #[test]
    fn the_sky_is_found_and_the_ground_is_not() {
        let img = landscape();
        let m = sky_mask(&img).unwrap();
        assert_eq!((m.w, m.h), (img.w, img.h));
        // Open sky, away from the branch, from the top to the horizon.
        for (x, y) in [(200, 5), (150, 60), (230, 100), (10, 100)] {
            assert!(at(&m, x, y) > 240, "sky at {x},{y}: {}", at(&m, x, y));
        }
        // The ground, and the branch itself.
        for (x, y) in [(10, 150), (120, 140), (230, 175), (60, 40)] {
            assert!(at(&m, x, y) < 15, "not sky at {x},{y}: {}", at(&m, x, y));
        }
        let share = m.data.iter().filter(|&&v| v > 127).count() as f32 / m.data.len() as f32;
        assert!((0.55..0.62).contains(&share), "share {share}");
    }

    /// A sunset is a steep gradient from the top down: dark blue through
    /// purple to orange. It is all sky (it was cut off a third of the way
    /// down), and the textured ground below it is not.
    #[test]
    fn a_sunset_is_all_sky() {
        let (w, h, horizon) = (300usize, 240usize, 130usize);
        let mut px = vec![[0u8; 3]; w * h];
        let mut seed = 77u32;
        for y in 0..h {
            for x in 0..w {
                px[y * w + x] = if y < horizon {
                    let t = y as f32 / horizon as f32;
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let n = ((seed >> 27) as f32 - 16.0) * 0.15;
                    [
                        (20.0 + 230.0 * t + n).clamp(0.0, 255.0) as u8,
                        (40.0 + 120.0 * t + n).clamp(0.0, 255.0) as u8,
                        (110.0 - 40.0 * t + n).clamp(0.0, 255.0) as u8,
                    ]
                } else {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let n = (seed >> 25) as u8 % 50;
                    [15 + n, 40 + n, 20 + n]
                };
            }
        }
        let m = sky_mask(&Image { w, h, px }).unwrap();
        for y in (2..horizon - 3).step_by(9) {
            assert!(at(&m, 150, y) > 240, "sky at row {y}: {}", at(&m, 150, y));
        }
        for y in (horizon + 4..h).step_by(11) {
            assert!(at(&m, 150, y) < 15, "ground at row {y}: {}", at(&m, 150, y));
        }
    }

    /// A bright cloud or the sun, surrounded by sky, is in the sky; a
    /// colored object (a red balloon of the same size) is not.
    #[test]
    fn a_cloud_in_the_sky_is_sky_and_a_balloon_is_not() {
        let (w, h) = (240usize, 180usize);
        for (blob, inside) in [([250.0, 250.0, 250.0], true), ([220.0, 30.0, 30.0], false)] {
            let mut px = vec![[0u8; 3]; w * h];
            for y in 0..h {
                for x in 0..w {
                    let sky = [
                        90.0 + 40.0 * y as f32 / 120.0,
                        140.0 + 30.0 * y as f32 / 120.0,
                        230.0,
                    ];
                    let d = (((x as f32 - 120.0).powi(2) + (y as f32 - 50.0).powi(2)).sqrt()
                        / 24.0)
                        .min(1.0);
                    // Soft white edge for the cloud, hard for the balloon.
                    let k = if inside {
                        (1.0 - d).powf(0.5)
                    } else if d < 1.0 {
                        1.0
                    } else {
                        0.0
                    };
                    px[y * w + x] = if y < 120 {
                        [0, 1, 2].map(|c| (sky[c] * (1.0 - k) + blob[c] * k) as u8)
                    } else {
                        [20, 60, 25]
                    };
                }
            }
            let m = sky_mask(&Image { w, h, px }).unwrap();
            assert!(at(&m, 20, 20) > 240);
            if inside {
                assert!(
                    at(&m, 120, 50) > 240,
                    "the cloud centre: {}",
                    at(&m, 120, 50)
                );
            } else {
                assert!(at(&m, 120, 50) < 15, "the balloon: {}", at(&m, 120, 50));
            }
        }
    }

    #[test]
    fn a_picture_with_no_sky_says_so() {
        // Green all over, and a wall: neither is sky.
        let green = Image {
            w: 64,
            h: 48,
            px: vec![[40, 120, 50]; 64 * 48],
        };
        let e = sky_mask(&green).unwrap_err();
        assert!(e.starts_with("No open sky found"), "{e}");
        let tiny = Image {
            w: 4,
            h: 4,
            px: vec![[0; 3]; 16],
        };
        assert!(sky_mask(&tiny).is_err());
        // Blue only at the very bottom: not the sky.
        let mut px = vec![[40u8, 120, 50]; 64 * 48];
        for p in px.iter_mut().skip(64 * 46) {
            *p = [100, 150, 230];
        }
        assert!(sky_mask(&Image { w: 64, h: 48, px }).is_err());
    }

    #[test]
    fn an_overcast_sky_and_a_sunset_count() {
        for sky in [[205u8, 207, 210], [235, 150, 90]] {
            let (w, h) = (96usize, 64usize);
            let mut px = vec![sky; w * h];
            for p in px.iter_mut().skip(w * 40) {
                *p = [30, 60, 30];
            }
            let m = sky_mask(&Image { w, h, px }).unwrap();
            assert!(at(&m, 48, 10) > 240, "{sky:?}");
            assert!(at(&m, 48, 55) < 15, "{sky:?}");
        }
    }
}

//! Panorama (UX-366): shots of one scene that overlap, placed where they fit
//! and blended into one picture.
//!
//! Each shot is placed by finding the shift at which its edges match the
//! picture so far in their overlap (a coarse search on reduced copies, then a
//! refinement at full size), so a panorama turned on a tripod, or a scan in
//! pieces, joins without being told where. The exposure of a shot is matched
//! to the picture so far in the overlap, and the shots are blended by how far
//! each pixel is from its shot's edge, so that no seam shows.

use crate::core::Image;

/// A shot placed on the canvas: its top-left corner, and the gain that
/// matches its exposure.
#[derive(Clone, Debug)]
struct Placed {
    x: i64,
    y: i64,
    gain: f32,
}

fn luma(p: [u8; 3]) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// A plane of floats with a validity mask.
struct Plane {
    w: usize,
    h: usize,
    v: Vec<f32>,
    ok: Vec<bool>,
}

/// The edges of a grayscale plane (the size of its gradient), which do not
/// change with the exposure.
fn edges(w: usize, h: usize, g: &[f32], ok: &[bool]) -> Plane {
    let at = |x: i64, y: i64| {
        g[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    let mut v = vec![0.0; w * h];
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let (dx, dy) = (at(x + 1, y) - at(x - 1, y), at(x, y + 1) - at(x, y - 1));
            v[y as usize * w + x as usize] = (dx * dx + dy * dy).sqrt();
        }
    }
    Plane {
        w,
        h,
        v,
        ok: ok.to_vec(),
    }
}

/// A grayscale copy of the canvas so far, reduced by `k`, with what is
/// covered.
fn reduced_canvas(
    shots: &[&Image],
    placed: &[Placed],
    k: usize,
) -> (usize, usize, i64, i64, Vec<f32>, Vec<bool>) {
    let (x0, y0, x1, y1) = bounds(shots, placed);
    let (w, h) = (
        ((x1 - x0) as usize).div_ceil(k),
        ((y1 - y0) as usize).div_ceil(k),
    );
    let mut sum = vec![0.0f32; w * h];
    let mut wt = vec![0.0f32; w * h];
    for (img, p) in shots.iter().zip(placed) {
        for y in 0..img.h {
            for x in 0..img.w {
                let (cx, cy) = (
                    ((p.x + x as i64 - x0) as usize) / k,
                    ((p.y + y as i64 - y0) as usize) / k,
                );
                if cx < w && cy < h {
                    sum[cy * w + cx] += luma(img.get(x, y)) * p.gain;
                    wt[cy * w + cx] += 1.0;
                }
            }
        }
    }
    let ok: Vec<bool> = wt.iter().map(|&c| c > (k * k) as f32 * 0.5).collect();
    let v = sum
        .iter()
        .zip(&wt)
        .map(|(s, c)| if *c > 0.0 { s / c } else { 0.0 })
        .collect();
    (w, h, x0, y0, v, ok)
}

fn reduced(img: &Image, k: usize) -> (usize, usize, Vec<f32>) {
    let (w, h) = (img.w.div_ceil(k), img.h.div_ceil(k));
    let mut sum = vec![0.0f32; w * h];
    let mut n = vec![0.0f32; w * h];
    for y in 0..img.h {
        for x in 0..img.w {
            sum[(y / k) * w + x / k] += luma(img.get(x, y));
            n[(y / k) * w + x / k] += 1.0;
        }
    }
    (w, h, sum.iter().zip(&n).map(|(s, c)| s / c).collect())
}

/// How well `shot` fits `canvas` with its corner at `(dx, dy)`: the
/// zero-mean normalized correlation of their edges over the overlap, and the
/// overlap's size; `None` when the overlap is under `least` pixels.
fn fit(canvas: &Plane, shot: &Plane, dx: i64, dy: i64, least: usize, step: usize) -> Option<f32> {
    let (x0, x1) = (dx.max(0), (dx + shot.w as i64).min(canvas.w as i64));
    let (y0, y1) = (dy.max(0), (dy + shot.h as i64).min(canvas.h as i64));
    if x1 <= x0 || y1 <= y0 || (((x1 - x0) * (y1 - y0)) as usize) < least {
        return None;
    }
    let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0f64, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let (ci, si) = (
                y as usize * canvas.w + x as usize,
                (y - dy) as usize * shot.w + (x - dx) as usize,
            );
            if canvas.ok[ci] && shot.ok[si] {
                let (a, b) = (canvas.v[ci] as f64, shot.v[si] as f64);
                n += 1.0;
                sa += a;
                sb += b;
                saa += a * a;
                sbb += b * b;
                sab += a * b;
            }
            x += step as i64;
        }
        y += step as i64;
    }
    if n < (least / (step * step)).max(16) as f64 {
        return None;
    }
    let (va, vb) = (saa - sa * sa / n, sbb - sb * sb / n);
    if va < 1e-6 || vb < 1e-6 {
        return None;
    }
    Some(((sab - sa * sb / n) / (va * vb).sqrt()) as f32)
}

/// Where the top-left corner of `shot` goes on the canvas of `shots` placed
/// so far; `None` when no shift makes them fit.
fn locate(shots: &[&Image], placed: &[Placed], shot: &Image) -> Option<(i64, i64)> {
    let k = (shot.w.max(shot.h) / 64).max(1);
    let (cw, ch, cx0, cy0, cv, cok) = reduced_canvas(shots, placed, k);
    let canvas = edges(cw, ch, &cv, &cok);
    let (sw, sh, sv) = reduced(shot, k);
    let sok = vec![true; sw * sh];
    let small = edges(sw, sh, &sv, &sok);
    let least = ((sw * sh) as f32 * 0.12) as usize;
    let mut best: Option<(f32, i64, i64)> = None;
    for dy in -(sh as i64) + 1..ch as i64 {
        for dx in -(sw as i64) + 1..cw as i64 {
            if let Some(s) = fit(&canvas, &small, dx, dy, least.max(24), 1)
                && best.is_none_or(|b| s > b.0)
            {
                best = Some((s, dx, dy));
            }
        }
    }
    let (score, dx, dy) = best?;
    if score < 0.25 {
        return None;
    }
    // Refine at full size around the coarse place.
    let (fw, fh, fx0, fy0, fv, fok) = reduced_canvas(shots, placed, 1);
    let full = edges(fw, fh, &fv, &fok);
    let (gw, gh, gv) = reduced(shot, 1);
    let gok = vec![true; gw * gh];
    let own = edges(gw, gh, &gv, &gok);
    let (bx, by) = ((cx0 - fx0) + dx * k as i64, (cy0 - fy0) + dy * k as i64);
    let step = (shot.w.max(shot.h) / 400).max(1);
    let mut best_full: Option<(f32, i64, i64)> = None;
    let r = k as i64 + 1;
    for ey in -r..=r {
        for ex in -r..=r {
            if let Some(s) = fit(&full, &own, bx + ex, by + ey, (gw * gh) / 12, step)
                && best_full.is_none_or(|b| s > b.0)
            {
                best_full = Some((s, bx + ex, by + ey));
            }
        }
    }
    let (_, x, y) = best_full?;
    // Back to the coordinates of the first shot.
    Some((x + fx0, y + fy0))
}

fn bounds(shots: &[&Image], placed: &[Placed]) -> (i64, i64, i64, i64) {
    let mut b = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for (img, p) in shots.iter().zip(placed) {
        b = (
            b.0.min(p.x),
            b.1.min(p.y),
            b.2.max(p.x + img.w as i64),
            b.3.max(p.y + img.h as i64),
        );
    }
    b
}

/// The gain that matches `shot`'s exposure to the canvas in their overlap.
fn gain_for(shots: &[&Image], placed: &[Placed], shot: &Image, at: (i64, i64)) -> f32 {
    let (mut sc, mut ss, mut n) = (0.0f64, 0.0f64, 0.0f64);
    for (img, p) in shots.iter().zip(placed) {
        let (x0, x1) = (
            at.0.max(p.x),
            (at.0 + shot.w as i64).min(p.x + img.w as i64),
        );
        let (y0, y1) = (
            at.1.max(p.y),
            (at.1 + shot.h as i64).min(p.y + img.h as i64),
        );
        let mut y = y0;
        while y < y1 {
            let mut x = x0;
            while x < x1 {
                sc += (luma(img.get((x - p.x) as usize, (y - p.y) as usize)) * p.gain) as f64;
                ss += luma(shot.get((x - at.0) as usize, (y - at.1) as usize)) as f64;
                n += 1.0;
                x += 3;
            }
            y += 3;
        }
    }
    if n < 16.0 || ss < 1.0 {
        1.0
    } else {
        ((sc / ss) as f32).clamp(0.5, 2.0)
    }
}

/// What a panorama says about how it was made.
#[derive(Debug)]
pub struct Joined {
    pub image: Image,
    /// Each shot's corner on the picture.
    pub places: Vec<(i64, i64)>,
}

/// The shots joined, in the order given (each fitted to those before it),
/// with `match_exposure` matching their brightness in the overlaps; why they
/// cannot be.
pub fn join(shots: &[&Image], match_exposure: bool) -> Result<Joined, String> {
    let Some(first) = shots.first() else {
        return Err("panorama: no pictures".into());
    };
    if shots.len() < 2 {
        return Err("panorama: give at least two pictures".into());
    }
    let mut placed = vec![Placed {
        x: 0,
        y: 0,
        gain: 1.0,
    }];
    for (i, shot) in shots.iter().enumerate().skip(1) {
        let (x, y) = locate(&shots[..i], &placed, shot).ok_or_else(|| {
            format!(
                "panorama: picture {} does not overlap the others enough to be placed; the shots need about a third in common",
                i + 1
            )
        })?;
        let gain = if match_exposure {
            gain_for(&shots[..i], &placed, shot, (x, y))
        } else {
            1.0
        };
        placed.push(Placed { x, y, gain });
    }
    let (x0, y0, x1, y1) = bounds(shots, &placed);
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if crate::core::checked_area(w, h).is_none() {
        return Err(format!("panorama: {w}x{h} is too large"));
    }
    let mut sum = vec![[0.0f32; 3]; w * h];
    let mut wt = vec![0.0f32; w * h];
    for (img, p) in shots.iter().zip(&placed) {
        for y in 0..img.h {
            let dy = y.min(img.h - 1 - y) as f32 + 1.0;
            for x in 0..img.w {
                let dx = x.min(img.w - 1 - x) as f32 + 1.0;
                // How far from the shot's own edge: the blend weight.
                let wgt = dx.min(dy);
                let (cx, cy) = (
                    (p.x + x as i64 - x0) as usize,
                    (p.y + y as i64 - y0) as usize,
                );
                let px = img.get(x, y);
                let i = cy * w + cx;
                for c in 0..3 {
                    sum[i][c] += px[c] as f32 * p.gain * wgt;
                }
                wt[i] += wgt;
            }
        }
    }
    let mut out = Image::new(w, h, [0; 3]);
    for i in 0..w * h {
        if wt[i] > 0.0 {
            out.px[i] =
                std::array::from_fn(|c| (sum[i][c] / wt[i]).round().clamp(0.0, 255.0) as u8);
        }
    }
    let _ = first;
    Ok(Joined {
        image: out,
        places: placed.iter().map(|p| (p.x - x0, p.y - y0)).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(x: i64, y: i64) -> f32 {
        let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA6B);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 12;
        (h >> 8) as f32 / (1u32 << 24) as f32
    }

    /// A textured scene (value noise of several scales, with a few strong
    /// edges): what a photograph of anything has.
    fn scene(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let mut v = 0.0;
                for (o, s) in [(0, 4usize), (1, 9), (2, 23)] {
                    let (fx, fy) = (x as f32 / s as f32, y as f32 / s as f32);
                    let (xi, yi) = (fx.floor() as i64, fy.floor() as i64);
                    let (tx, ty) = (fx - fx.floor(), fy - fy.floor());
                    let a = hash(xi + o * 1000, yi) * (1.0 - tx) + hash(xi + 1 + o * 1000, yi) * tx;
                    let b = hash(xi + o * 1000, yi + 1) * (1.0 - tx)
                        + hash(xi + 1 + o * 1000, yi + 1) * tx;
                    v += (a * (1.0 - ty) + b * ty) * [0.3, 0.4, 0.5][o as usize];
                }
                let edge = if (x / 40 + y / 55) % 3 == 0 {
                    40.0
                } else {
                    0.0
                };
                let g = (v * 150.0 + edge).clamp(0.0, 255.0) as u8;
                img.set(x, y, [g, (g as f32 * 0.9) as u8, (g as f32 * 0.8) as u8]);
            }
        }
        img
    }

    fn window(scene: &Image, x: usize, y: usize, w: usize, h: usize, gain: f32) -> Image {
        let mut out = Image::new(w, h, [0; 3]);
        for yy in 0..h {
            for xx in 0..w {
                let p = scene.get(x + xx, y + yy);
                out.set(xx, yy, p.map(|v| (v as f32 * gain).clamp(0.0, 255.0) as u8));
            }
        }
        out
    }

    /// Three overlapping windows of a scene are placed where they were cut
    /// from (to a pixel or two), and the picture is the scene's size.
    #[test]
    fn shots_are_placed_where_they_were_cut() {
        let s = scene(520, 260);
        let (a, b, c) = (
            window(&s, 0, 10, 260, 220, 1.0),
            window(&s, 170, 0, 260, 220, 1.0),
            window(&s, 330, 25, 190, 220, 1.0),
        );
        let j = join(&[&a, &b, &c], false).unwrap();
        let near = |got: (i64, i64), want: (i64, i64)| {
            (got.0 - want.0).abs() <= 2 && (got.1 - want.1).abs() <= 2
        };
        // Relative to the first shot: the second is 170 right and 10 up.
        let (pa, pb, pc) = (j.places[0], j.places[1], j.places[2]);
        assert!(
            near((pb.0 - pa.0, pb.1 - pa.1), (170, -10)),
            "{pa:?} {pb:?}"
        );
        assert!(near((pc.0 - pa.0, pc.1 - pa.1), (330, 15)), "{pa:?} {pc:?}");
        assert!(
            (j.image.w as i64 - 520).abs() <= 3 && (j.image.h as i64 - 245).abs() <= 3,
            "{}x{}",
            j.image.w,
            j.image.h
        );
    }

    /// The joined picture is the scene where the shots agree, and a shot
    /// that was brighter is matched in the overlap, so no step shows.
    #[test]
    fn exposure_is_matched_and_the_seam_does_not_show() {
        let s = scene(400, 200);
        let a = window(&s, 0, 0, 240, 200, 1.0);
        let b = window(&s, 160, 0, 240, 200, 1.35);
        let matched = join(&[&a, &b], true).unwrap().image;
        let plain = join(&[&a, &b], false).unwrap().image;
        // Compare the right end with the scene: matching brings it back.
        let err = |img: &Image| {
            let mut e = 0.0;
            for y in 20..180 {
                for x in 300..390 {
                    e += (img.get(x, y)[0] as f32 - s.get(x, y)[0] as f32).abs();
                }
            }
            e / (160.0 * 90.0)
        };
        assert!(
            err(&matched) < err(&plain) * 0.6,
            "{} vs {}",
            err(&matched),
            err(&plain)
        );
        assert!(err(&matched) < 14.0, "{}", err(&matched));
        // No step across the seam: the average along columns changes smoothly.
        let col = |x: usize| (0..200).map(|y| matched.get(x, y)[0] as f32).sum::<f32>() / 200.0;
        let jump = (170..230)
            .map(|x| (col(x + 1) - col(x)).abs())
            .fold(0.0, f32::max);
        assert!(jump < 14.0, "{jump}");
    }

    /// Unrelated pictures, one picture, or no picture are refused in words.
    #[test]
    fn what_cannot_be_joined_is_said() {
        let a = scene(200, 120);
        let mut b = Image::new(200, 120, [0; 3]);
        for y in 0..120 {
            for x in 0..200 {
                let v = (hash(x as i64 + 5000, y as i64 + 9000) * 255.0) as u8;
                b.set(x, y, [v, v, v]);
            }
        }
        let e = join(&[&a, &b], false).unwrap_err();
        assert!(e.contains("overlap"), "{e}");
        assert!(join(&[&a], false).is_err());
        assert!(join(&[], false).is_err());
    }

    /// It runs through the catalog, as the panel and agents use it.
    #[test]
    fn it_runs_through_the_catalog() {
        use crate::engine::catalog::{self, Images};
        use serde_json::{Map, Value, json};
        let s = scene(360, 160);
        let (a, b) = (
            window(&s, 0, 0, 220, 160, 1.0),
            window(&s, 140, 0, 220, 160, 1.0),
        );
        let mut images = Images::new();
        images.insert("right".into(), b);
        let op = catalog::find("panorama").unwrap();
        let params: Map<String, Value> = json!({"second": "right"}).as_object().unwrap().clone();
        let out = catalog::run(op, &params, &a, None, &images).unwrap();
        assert!(
            (out.w as i64 - 360).abs() <= 3 && out.h == 160,
            "{}x{}",
            out.w,
            out.h
        );
        assert_eq!(catalog::schema(op)["required"], json!(["second"]));
    }
}

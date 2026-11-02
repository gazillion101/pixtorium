//! Dehaze: removes haze, fog and mist by the dark channel prior (He, Sun,
//! Tang, 2009) with a guided-filter refinement of the transmission (He and
//! Sun's fast version, whose coefficients are found on a reduced copy and
//! applied at full size).
//!
//! The model is `I = J t + A (1 - t)`: the picture is the scene `J` seen
//! through haze of transmission `t`, lit by the atmosphere's light `A`. In
//! a haze-free patch some channel is dark, so the dark channel of the
//! picture measures the haze. The estimate is made on a copy reduced to at
//! most [`WORK`] pixels, with patches a fixed fraction of its size, so the
//! preview on a smaller copy and the full picture agree.
//!
//! The known failures are handled: `A` is the mean of the brightest half
//! of the haziest 0.1 % of the dark channel, which a tiny specular point
//! cannot reach (the patch minimum is dark there); the transmission never
//! falls under [`T_MIN`], so a sky or a white wall, which look like
//! thick haze, are only mildly changed; the guided filter follows the
//! picture's edges, so no halos; and `amount` takes only that share of
//! the haze away (0 changes nothing).

use super::color::{Planes, par_each};
use super::guided::box_mean;
use crate::core::{Image, Rect};

/// The longest side of the copy the haze is measured on.
const WORK: usize = 512;
/// Patch radius, as a fraction of the longest side of the working copy.
const PATCH: f32 = 0.015;
/// How much of the dark channel counts as haze (keeps a trace of
/// distance).
const OMEGA: f32 = 0.95;
/// The least transmission: at most 1 / `T_MIN` times more contrast.
const T_MIN: f32 = 0.4;
/// The guided filter's regularization, on the guide in 0..~1.
const EPS: f32 = 1e-3;

/// Box-reduced copy of the planes by `s`.
fn reduce(p: &Planes, s: usize) -> Planes {
    let (lw, lh) = (p.w.div_ceil(s), p.h.div_ceil(s));
    let mut c = [
        vec![0f32; lw * lh],
        vec![0f32; lw * lh],
        vec![0f32; lw * lh],
    ];
    for k in 0..3 {
        par_each(&mut c[k], |i, v| {
            let (x, y) = (i % lw, i / lw);
            let (mut acc, mut n) = (0f32, 0f32);
            for yy in y * s..((y + 1) * s).min(p.h) {
                for xx in x * s..((x + 1) * s).min(p.w) {
                    acc += p.c[k][yy * p.w + xx];
                    n += 1.0;
                }
            }
            *v = acc / n;
        });
    }
    Planes { w: lw, h: lh, c }
}

/// The minimum over the (2r+1)² box, clipped at the borders.
fn min_filter(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut tmp = vec![0f32; w * h];
    par_each(&mut tmp, |i, v| {
        let (x, y) = (i % w, i / w);
        let row = &src[y * w..(y + 1) * w];
        *v = row[x.saturating_sub(r)..(x + r + 1).min(w)]
            .iter()
            .fold(f32::MAX, |a, b| a.min(*b));
    });
    let mut out = vec![0f32; w * h];
    par_each(&mut out, |i, v| {
        let (x, y) = (i % w, i / w);
        let mut m = f32::MAX;
        for yy in y.saturating_sub(r)..(y + r + 1).min(h) {
            m = m.min(tmp[yy * w + x]);
        }
        *v = m;
    });
    out
}

/// The atmospheric light: the mean color of the brighter half of the
/// pixels with the haziest 0.1 % of the (patch) dark channel.
fn atmosphere(p: &Planes, dark: &[f32]) -> [f32; 3] {
    let n = p.len();
    let take = (n / 1000).max(n.min(16));
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_unstable_by(|&a, &b| dark[b].total_cmp(&dark[a]));
    order.truncate(take);
    let lum = p.luminance();
    order.sort_unstable_by(|&a, &b| lum[b].total_cmp(&lum[a]));
    order.truncate(take.div_ceil(2));
    let mut a = [0f32; 3];
    for &i in &order {
        for (k, v) in a.iter_mut().enumerate() {
            *v += p.c[k][i];
        }
    }
    // Never darker than a dim gray: a dark scene has no haze to measure.
    a.map(|v| (v / order.len() as f32).max(0.05))
}

/// The guide the transmission follows: the picture's brightness relative
/// to the atmosphere, in a perceptual (square root) scale.
fn guide(p: &Planes, a: [f32; 3]) -> Vec<f32> {
    let mut g = vec![0f32; p.len()];
    par_each(&mut g, |i, v| {
        let m = (0..3).map(|k| p.c[k][i] / a[k]).sum::<f32>() / 3.0;
        *v = m.clamp(0.0, 4.0).sqrt();
    });
    g
}

/// Bilinear lookup in a `lw` x `lh` map for pixel (x, y) of a picture
/// reduced by `s`.
#[inline]
fn lookup(m: &[f32], lw: usize, lh: usize, s: usize, x: usize, y: usize) -> f32 {
    let fy = ((y as f32 + 0.5) / s as f32 - 0.5).clamp(0.0, (lh - 1) as f32);
    let fx = ((x as f32 + 0.5) / s as f32 - 0.5).clamp(0.0, (lw - 1) as f32);
    let (x0, y0) = (fx as usize, fy as usize);
    let (x1, y1) = ((x0 + 1).min(lw - 1), (y0 + 1).min(lh - 1));
    let (tx, ty) = (fx.fract(), fy.fract());
    let top = m[y0 * lw + x0] * (1.0 - tx) + m[y0 * lw + x1] * tx;
    let bot = m[y1 * lw + x0] * (1.0 - tx) + m[y1 * lw + x1] * tx;
    top * (1.0 - ty) + bot * ty
}

/// The transmission of every pixel of `p` (0..1, at least [`T_MIN`]), and
/// the atmospheric light.
pub fn transmission(p: &Planes) -> (Vec<f32>, [f32; 3]) {
    let s = p.w.max(p.h).div_ceil(WORK).max(1);
    let small = reduce(p, s);
    let (lw, lh) = (small.w, small.h);
    let r = ((lw.max(lh) as f32 * PATCH).round() as usize).max(1);
    // Dark channel of the reduced copy, and the atmosphere from it.
    let mut min_c = vec![0f32; small.len()];
    par_each(&mut min_c, |i, v| {
        *v = small.c[0][i].min(small.c[1][i]).min(small.c[2][i])
    });
    let a = atmosphere(&small, &min_filter(&min_c, lw, lh, r));
    // Transmission from the dark channel of the picture over the light.
    let mut rel = vec![0f32; small.len()];
    par_each(&mut rel, |i, v| {
        *v = (0..3)
            .map(|k| small.c[k][i] / a[k])
            .fold(f32::MAX, f32::min)
            .max(0.0)
    });
    let raw: Vec<f32> = min_filter(&rel, lw, lh, r)
        .iter()
        .map(|d| (1.0 - OMEGA * d).clamp(0.0, 1.0))
        .collect();
    // Guided filter of it by the picture (coefficients on the reduced copy).
    let g = guide(&small, a);
    let rg = (4 * r).min(lw.max(lh));
    let sq = |x: &[f32], y: &[f32]| -> Vec<f32> { x.iter().zip(y).map(|(a, b)| a * b).collect() };
    let (mg, mt) = (box_mean(&g, lw, lh, rg), box_mean(&raw, lw, lh, rg));
    let (mgg, mgt) = (
        box_mean(&sq(&g, &g), lw, lh, rg),
        box_mean(&sq(&g, &raw), lw, lh, rg),
    );
    let n = small.len();
    let (mut ca, mut cb) = (vec![0f32; n], vec![0f32; n]);
    for i in 0..n {
        let var = (mgg[i] - mg[i] * mg[i]).max(0.0);
        let cov = mgt[i] - mg[i] * mt[i];
        ca[i] = cov / (var + EPS);
        cb[i] = mt[i] - ca[i] * mg[i];
    }
    let (ca, cb) = (box_mean(&ca, lw, lh, rg), box_mean(&cb, lw, lh, rg));
    // At full size: t = a·guide + b, with a and b looked up.
    let gf = guide(p, a);
    let mut t = vec![0f32; p.len()];
    par_each(&mut t, |i, v| {
        let (x, y) = (i % p.w, i / p.w);
        let q = lookup(&ca, lw, lh, s, x, y) * gf[i] + lookup(&cb, lw, lh, s, x, y);
        *v = q.clamp(T_MIN, 1.0);
    });
    (t, a)
}

/// Dehaze: takes `amount` percent (0..100) of the haze out of `roi`.
pub fn dehaze(src: &Image, roi: Rect, amount: f32) -> Image {
    if amount <= 0.0 || roi.is_empty() {
        return src.clone();
    }
    let mut p = Planes::from_image(src, roi);
    let (t, a) = transmission(&p);
    let k = (amount / 100.0).min(1.0);
    p.map(|i, c| {
        // Only the share `k` of the haze is taken away.
        let te = 1.0 - k * (1.0 - t[i]);
        std::array::from_fn(|j| ((c[j] - a[j]) / te + a[j]).max(0.0))
    });
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::develop::color::{Encoder, decode_lut};

    /// A clear scene: saturated and dark patches, fine and coarse.
    fn clear(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let (bx, by) = (x / 5, y / 5);
                let hsh = (bx * 7919 + by * 104_729 + bx * by * 31) % 97;
                let low = (hsh * 3 % 40) as u8;
                let hi = 90 + (hsh * 5 % 160) as u8;
                let mid = (low as u16 + hi as u16) as u8 / 2;
                let px = match hsh % 3 {
                    0 => [hi, low, mid],
                    1 => [low, hi, mid],
                    _ => [mid, low, hi],
                };
                img.set(x, y, px);
            }
        }
        img
    }

    /// I = J t + A (1 - t) in linear light, the depth (1 - t) growing
    /// from the bottom to the top of the picture.
    fn hazy(j: &Image, a: [f32; 3], t_far: f32, t_near: f32) -> Image {
        let lut = decode_lut();
        let enc = Encoder::new();
        let mut out = j.clone();
        for y in 0..j.h {
            let f = y as f32 / (j.h - 1).max(1) as f32;
            let t = t_far + (t_near - t_far) * f;
            for x in 0..j.w {
                let p = j.get(x, y);
                out.set(
                    x,
                    y,
                    std::array::from_fn(|k| enc.encode(lut[p[k] as usize] * t + a[k] * (1.0 - t))),
                );
            }
        }
        out
    }

    fn psnr(a: &Image, b: &Image) -> f64 {
        let mut se = 0f64;
        for (p, q) in a.px.iter().zip(&b.px) {
            for k in 0..3 {
                let d = p[k] as f64 - q[k] as f64;
                se += d * d;
            }
        }
        10.0 * (255.0 * 255.0 / (se / (a.px.len() * 3) as f64).max(1e-9)).log10()
    }

    fn luma_sd(img: &Image) -> f64 {
        let l: Vec<f64> = img
            .px
            .iter()
            .map(|p| 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64)
            .collect();
        let m = l.iter().sum::<f64>() / l.len() as f64;
        (l.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / l.len() as f64).sqrt()
    }

    fn mean_dark(img: &Image) -> f64 {
        img.px
            .iter()
            .map(|p| p[0].min(p[1]).min(p[2]) as f64)
            .sum::<f64>()
            / img.px.len() as f64
    }

    fn fit(img: &Image, long: usize) -> Image {
        let k = long as f32 / img.w.max(img.h) as f32;
        let (w, h) = (
            ((img.w as f32 * k) as usize).max(1),
            ((img.h as f32 * k) as usize).max(1),
        );
        crate::ops::transform::resize(img, w, h)
    }

    const AIR: [f32; 3] = [0.82, 0.86, 0.95];

    #[test]
    fn haze_gets_contrast_and_a_lower_airlight() {
        let j = clear(120, 90);
        let h = hazy(&j, AIR, 0.4, 0.9);
        let out = dehaze(&h, h.rect(), 100.0);
        assert!(luma_sd(&out) > luma_sd(&h) * 1.2);
        assert!(mean_dark(&out) < mean_dark(&h) * 0.8);
        assert!(psnr(&out, &j) > psnr(&h, &j) + 2.0);
    }

    #[test]
    fn a_haze_free_picture_is_nearly_unchanged() {
        let j = clear(120, 90);
        let out = dehaze(&j, j.rect(), 100.0);
        assert!(psnr(&out, &j) > 24.0, "{}", psnr(&out, &j));
        let mean = |i: &Image| i.px.iter().map(|p| p[1] as f64).sum::<f64>() / i.px.len() as f64;
        assert!((mean(&out) - mean(&j)).abs() < 6.0);
    }

    #[test]
    fn amount_zero_is_identity_and_more_is_more() {
        let h = hazy(&clear(60, 40), AIR, 0.4, 0.9);
        assert_eq!(dehaze(&h, h.rect(), 0.0), h);
        let (a, b) = (dehaze(&h, h.rect(), 30.0), dehaze(&h, h.rect(), 90.0));
        assert!(luma_sd(&h) < luma_sd(&a) && luma_sd(&a) < luma_sd(&b));
    }

    /// A white and a sky-blue area stay white and blue, not gray: the
    /// transmission floor limits what a bright region is taken for.
    #[test]
    fn sky_and_white_objects_stay() {
        let mut j = clear(120, 90);
        for y in 0..30 {
            for x in 0..120 {
                j.set(x, y, [150, 190, 245]); // sky
            }
        }
        for y in 60..80 {
            for x in 20..50 {
                j.set(x, y, [250, 250, 250]); // a white wall
            }
        }
        let out = dehaze(&j, j.rect(), 100.0);
        let sky = out.get(60, 10);
        assert!(sky[2] > sky[0] + 40, "blue stays blue: {sky:?}");
        assert!(
            sky[2] > 200 && sky[1] > 150,
            "not darkened to gray: {sky:?}"
        );
        let wall = out.get(35, 70);
        assert!(wall.iter().all(|&v| v > 235), "{wall:?}");
        // With haze over it all, the sky is not turned to gray either.
        let h = hazy(&j, AIR, 0.5, 0.9);
        let (was, sky) = (h.get(60, 10), dehaze(&h, h.rect(), 100.0).get(60, 10));
        let lum = |p: [u8; 3]| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32;
        assert!(sky[2] > sky[0] + 20, "still blue: {sky:?}");
        assert!(
            lum(sky) > lum(was) * 0.7,
            "not darkened: {was:?} -> {sky:?}"
        );
    }

    /// No halo: a dark object's edge against hazy sky is not brightened
    /// beyond its surroundings on the far side.
    #[test]
    fn edges_get_no_halo() {
        let mut j = Image::new(160, 80, [200, 220, 250]);
        for y in 0..80 {
            for x in 60..100 {
                j.set(x, y, [30, 40, 30]);
            }
        }
        let h = hazy(&j, AIR, 0.5, 0.5);
        let out = dehaze(&h, h.rect(), 100.0);
        let sky_far = out.get(10, 40)[1] as i32;
        let sky_near = out.get(54, 40)[1] as i32;
        assert!((sky_far - sky_near).abs() <= 12, "{sky_far} vs {sky_near}");
        let obj_mid = out.get(80, 40)[1] as i32;
        let obj_edge = out.get(63, 40)[1] as i32;
        assert!((obj_mid - obj_edge).abs() <= 12, "{obj_mid} vs {obj_edge}");
    }

    #[test]
    fn tiny_pictures_do_not_crash() {
        for (w, h) in [(1, 1), (3, 3), (1, 7), (5, 2), (2, 2)] {
            let img = clear(w, h);
            let out = dehaze(&img, img.rect(), 70.0);
            assert_eq!((out.w, out.h), (w, h));
        }
        let e = Image::new(0, 0, [0, 0, 0]);
        assert_eq!(dehaze(&e, e.rect(), 50.0), e);
    }

    #[test]
    fn it_is_deterministic() {
        let h = hazy(&clear(97, 61), AIR, 0.4, 0.9);
        assert_eq!(dehaze(&h, h.rect(), 60.0), dehaze(&h, h.rect(), 60.0));
    }

    /// The preview works on a smaller copy: the same look (UX-56).
    #[test]
    fn a_smaller_copy_looks_the_same() {
        let j = crate::formats::load_bytes(include_bytes!("../../../assets/sample.jpg"), None)
            .expect("the sample");
        let big = fit(&j, 1600);
        let small = fit(&j, 400);
        let a = dehaze(&hazy(&big, AIR, 0.35, 0.9), big.rect(), 70.0);
        let b = dehaze(&hazy(&small, AIR, 0.35, 0.9), small.rect(), 70.0);
        let a_small = fit(&a, 400);
        assert!(psnr(&a_small, &b) > 30.0, "{}", psnr(&a_small, &b));
    }

    /// A real photograph, hazed with a depth that grows toward the top:
    /// the result is closer to the clear original.
    #[test]
    fn a_hazed_photo_comes_back_closer_to_the_original() {
        let j = crate::formats::load_bytes(include_bytes!("../../../assets/sample.jpg"), None)
            .expect("the sample");
        let j = fit(&j, 640);
        let h = hazy(&j, AIR, 0.35, 0.9);
        let before = psnr(&h, &j);
        let after = psnr(&dehaze(&h, h.rect(), 100.0), &j);
        eprintln!("PSNR hazy {before:.2} dB, dehazed {after:.2} dB");
        assert!(after > before + 3.0, "{before} -> {after}");
    }

    /// On a float layer's light the values above white stay (L-122).
    #[test]
    fn works_on_light_above_white() {
        use crate::engine::{catalog, on_light};
        let j = clear(48, 36);
        let lut = decode_lut();
        let px: Vec<[half::f16; 3]> = (0..48 * 36)
            .map(|i| {
                let p = j.px[i];
                let t = 0.5 + 0.4 * (i / 48) as f32 / 36.0;
                std::array::from_fn(|k| {
                    // The scene up to four times white at one corner.
                    let boost = if i % 48 > 40 && i / 48 < 6 { 4.0 } else { 1.0 };
                    half::f16::from_f32(lut[p[k] as usize] * boost * t + AIR[k] * (1.0 - t))
                })
            })
            .collect();
        let (img, light) = crate::depth::Light::from_samples(48, 36, px);
        let op = catalog::find("dehaze").unwrap();
        let p = serde_json::json!({"amount": 100})
            .as_object()
            .unwrap()
            .clone();
        let (out, l2) = on_light::run(op, &p, &img, &light, None, &catalog::Images::new())
            .unwrap()
            .unwrap();
        assert!(l2.matches(&out));
        assert!(
            l2.px.iter().any(|p| p[0].to_f32() > 1.5),
            "above white kept"
        );
        let (before, after) = (luma_sd(&img), luma_sd(&out));
        assert!(after > before, "{before} -> {after}");
    }
}

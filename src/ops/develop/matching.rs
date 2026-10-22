//! Matching colors: one picture (or layer) takes on the color and
//! brightness of another, by moving its statistics in OKLab (Reinhard et
//! al. 2001's color transfer, in a perceptual space). The classical
//! counterpart of "harmonize": a pasted element made to sit in its scene.

use super::color::{Planes, decode_lut, fit_gamut, oklab};
use crate::core::{Image, Mask};

/// Mean and spread of OKLab L, a, b.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub mean: [f32; 3],
    pub sd: [f32; 3],
}

/// Statistics of `img`, each pixel weighted by `weight` (0..255; None =
/// all equally). None when nothing is weighted.
pub fn stats(img: &Image, weight: Option<&Mask>) -> Option<Stats> {
    let lut = decode_lut();
    // A sample is enough for statistics.
    let step = (img.px.len() / 400_000).max(1);
    let (mut sum, mut sq, mut total) = ([0f64; 3], [0f64; 3], 0f64);
    for i in (0..img.px.len()).step_by(step) {
        let w = weight.map_or(1.0, |m| m.data[i] as f64 / 255.0);
        if w <= 0.0 {
            continue;
        }
        let p = img.px[i];
        let lab = oklab([lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize]]);
        for c in 0..3 {
            sum[c] += w * lab[c] as f64;
            sq[c] += w * (lab[c] as f64).powi(2);
        }
        total += w;
    }
    if total <= 0.0 {
        return None;
    }
    let mean: [f32; 3] = std::array::from_fn(|c| (sum[c] / total) as f32);
    let sd: [f32; 3] = std::array::from_fn(|c| {
        ((sq[c] / total - (sum[c] / total).powi(2)).max(0.0).sqrt() as f32).max(1e-4)
    });
    Some(Stats { mean, sd })
}

/// Moves `src`'s colors from statistics `from` toward `to` by
/// `strength` (0..1). Without `brightness`, lightness stays as it is and
/// only color is matched.
pub fn transfer(src: &Image, from: &Stats, to: &Stats, strength: f32, brightness: bool) -> Image {
    let mut p = Planes::from_image(src, src.rect());
    let k = strength.clamp(0.0, 1.0);
    // Spreads change less than means: matching contrast exactly looks
    // harsh on small elements.
    let scale: [f32; 3] = std::array::from_fn(|c| (to.sd[c] / from.sd[c]).clamp(0.5, 2.0));
    p.map(|_, rgb| {
        let lab = oklab(rgb);
        let mut out = lab;
        for c in 0..3 {
            if c == 0 && !brightness {
                continue;
            }
            let moved = (lab[c] - from.mean[c]) * scale[c] + to.mean[c];
            out[c] = lab[c] + (moved - lab[c]) * k;
        }
        fit_gamut(out)
    });
    let mut out = src.clone();
    p.write(&mut out, src.rect());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tinted(r: u8, g: u8, b: u8) -> Image {
        let mut img = Image::new(40, 30, [0, 0, 0]);
        for (i, p) in img.px.iter_mut().enumerate() {
            let v = (i % 40) as i32 * 3 - 60;
            *p = [
                (r as i32 + v).clamp(0, 255) as u8,
                (g as i32 + v).clamp(0, 255) as u8,
                (b as i32 + v).clamp(0, 255) as u8,
            ];
        }
        img
    }

    #[test]
    fn a_blue_picture_takes_on_a_warm_scenes_color() {
        let (blue, warm) = (tinted(90, 110, 170), tinted(190, 140, 90));
        let (sb, sw) = (stats(&blue, None).unwrap(), stats(&warm, None).unwrap());
        let out = transfer(&blue, &sb, &sw, 1.0, true);
        let so = stats(&out, None).unwrap();
        for c in 0..3 {
            assert!(
                (so.mean[c] - sw.mean[c]).abs() < 0.02,
                "channel {c}: {} vs {}",
                so.mean[c],
                sw.mean[c]
            );
        }
        // Half strength lands half way; strength 0 changes nothing.
        let half = stats(&transfer(&blue, &sb, &sw, 0.5, true), None).unwrap();
        assert!((half.mean[2] - (sb.mean[2] + sw.mean[2]) / 2.0).abs() < 0.02);
        assert_eq!(transfer(&blue, &sb, &sw, 0.0, true), blue);
    }

    #[test]
    fn color_only_keeps_lightness() {
        let (dark, bright) = (tinted(40, 40, 90), tinted(220, 200, 150));
        let (sd, sb) = (stats(&dark, None).unwrap(), stats(&bright, None).unwrap());
        let out = stats(&transfer(&dark, &sd, &sb, 1.0, false), None).unwrap();
        assert!((out.mean[0] - sd.mean[0]).abs() < 0.02, "lightness kept");
        assert!((out.mean[2] - sb.mean[2]).abs() < 0.03, "color moved");
    }

    #[test]
    fn weights_choose_the_pixels() {
        let mut img = Image::new(10, 1, [255, 0, 0]);
        for x in 5..10 {
            img.set(x, 0, [0, 0, 255]);
        }
        let mut w = Mask::empty(10, 1);
        w.data[..5].fill(255);
        let red = stats(&img, Some(&w)).unwrap();
        assert!(red.mean[1] > 0.1, "only the red half: a = {}", red.mean[1]);
        assert!(stats(&img, Some(&Mask::empty(10, 1))).is_none());
    }
}

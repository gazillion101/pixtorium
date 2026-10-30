//! Enhancement → Skin makeup.
//!
//! Smooths and tones skin, leaving everything else alone. Four stages:
//!
//! 1. **Skin mask.** Each pixel and the picked skin color go to an integer
//!    HSV (hue 0..239, saturation 0..256, value = max channel). The mask
//!    (0..255) is the product of hue closeness (around the hue circle; the
//!    hue penalty is divided by a factor that grows as the pixel's own
//!    saturation falls, so hue hardly counts for near-grey pixels),
//!    saturation closeness and value closeness.
//! 2. **Smoothing.** A 7x7 sigma filter: per channel, the mean of the window
//!    samples strictly within ±T of the center, `T = 2·smoothing + 4`,
//!    blended with the source pixel by the raw mask.
//! 3. **Feathering.** The mask is blurred three times with a 3x3 box.
//! 4. **Tone.** `Y = (30R + 59G + 11B) / 100`; each channel becomes
//!    `X + (X - Y)·saturation/100 + luminance` (plus `redness` on R only),
//!    clamped, then blended over the smoothed pixel by the blurred mask.
//!
//! Works on 8-bit RGB.
//!
//! The mask is clamped to 0..255 (a mask of −1, saturation distance exactly
//! 256 with the hue and value matching, is 0, not a wrapped 255 with full
//! weight).
//! The 3x3 mask blur also covers the border (edge pixels repeat), so no
//! 1-pixel frame is left unfeathered.
//! The windows read the picture around the selection (clipped to the
//! picture), so results near the edges of the processing rectangle do not
//! depend on the selection.
//! Smoothing is clamped to 1..10 (so a scripted value ≤ −2 cannot divide
//! by zero).

use crate::core::{Image, Rect, Rgb};
use crate::ops::develop::color::{par_each, par_fill};
use crate::ops::fx::enhance_b::common::{clamp_u8, clip_roi};

#[derive(Clone, Debug, PartialEq)]
pub struct SkinParams {
    /// The picked skin color (not persisted). Default
    /// 0x8080C0 = R 192, G 128, B 128.
    pub skin: Rgb,
    /// "Level": 1..=10, sets the sigma threshold `T = 2·smoothing + 4`.
    /// Default 8.
    pub smoothing: i32,
    /// Offset added to all three channels, -50..=50. Default 0.
    pub luminance: i32,
    /// Chroma gain around the luma in %, -50..=50. Default 0.
    pub saturation: i32,
    /// Offset added to R only, -50..=50. Default 0.
    pub redness: i32,
}

impl Default for SkinParams {
    fn default() -> Self {
        // Level 8, Luminance/Saturation/Redness 0, color 0x8080C0.
        SkinParams {
            skin: [192, 128, 128],
            smoothing: 8,
            luminance: 0,
            saturation: 0,
            redness: 0,
        }
    }
}

/// Integer HSV: hue 0..239,
/// saturation 0..256, value = max channel.
fn hsv8(c: Rgb) -> (i32, i32, i32) {
    let (r, g, b) = (c[0] as i32, c[1] as i32, c[2] as i32);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let s = if mx == 0 { 0 } else { (mx - mn) * 256 / mx };
    if s == 0 {
        return (0, 0, mx);
    }
    let d = mx - mn;
    let rr = (mx - r) * 40 / d;
    let gg = (mx - g) * 40 / d;
    let bb = (mx - b) * 40 / d;
    let mut h = if r == mx {
        bb - gg
    } else if g == mx {
        rr - bb + 80
    } else {
        gg - rr + 160
    };
    if h < 0 {
        h += 240;
    }
    (h, s, mx)
}

/// Raw skin weight 0..=255 of one pixel against the reference HSV.
fn skin_weight(c: Rgb, (h0, s0, v0): (i32, i32, i32)) -> u8 {
    let (h, s, v) = hsv8(c);
    let k = match s {
        0 => 100,
        1 => 10,
        2 => 9,
        3 => 8,
        4 => 7,
        5..=6 => 6,
        7..=8 => 5,
        9..=10 => 4,
        11..=15 => 3,
        16..=20 => 2,
        _ => 1,
    };
    let c = (120 - (h - h0).abs()).abs();
    let hue = 255 + ((c - 120) * 255 / 120) / k;
    let fs = 255 - (s - s0).abs();
    let fv = 255 - (v - v0).abs();
    let m = hue * fs * fv / 255 / 255;
    m.clamp(0, 255) as u8
}

pub fn skin_makeup(src: &Image, roi: Rect, p: &SkinParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let reference = hsv8(p.skin);
    let t = 2 * p.smoothing.clamp(1, 10) + 4;
    let lum = p.luminance.clamp(-50, 50);
    let sat = p.saturation.clamp(-50, 50);
    let red = p.redness.clamp(-50, 50);

    // The mask over the roi plus a 3-pixel halo (three 3x3 blurs reach that
    // far), clipped to the picture.
    const HALO: usize = 3;
    let ex = roi.x.saturating_sub(HALO);
    let ey = roi.y.saturating_sub(HALO);
    let ew = (roi.x + roi.w + HALO).min(src.w) - ex;
    let eh = (roi.y + roi.h + HALO).min(src.h) - ey;
    let mut mask = vec![0u8; ew * eh];
    par_each(&mut mask, |k, slot| {
        *slot = skin_weight(src.get(ex + k % ew, ey + k / ew), reference);
    });
    let raw = mask.clone();

    // Three 3x3 box blurs, edge pixels repeated.
    let mut tmp = vec![0u8; ew * eh];
    for _ in 0..3 {
        tmp.copy_from_slice(&mask);
        for j in 0..eh {
            for i in 0..ew {
                let mut sum = 0u32;
                for dj in -1isize..=1 {
                    let jj = (j as isize + dj).clamp(0, eh as isize - 1) as usize;
                    for di in -1isize..=1 {
                        let ii = (i as isize + di).clamp(0, ew as isize - 1) as usize;
                        sum += tmp[jj * ew + ii] as u32;
                    }
                }
                mask[j * ew + i] = (sum / 9) as u8;
            }
        }
    }

    par_fill(&mut out, roi, |x, y| {
        let (x, y) = (roi.x + x, roi.y + y);
        let y0 = y.saturating_sub(3);
        let y1 = (y + 3).min(src.h - 1);
        {
            let mi = (y - ey) * ew + (x - ex);
            let c = src.get(x, y);

            // Sigma smoothing, weighted by the raw mask.
            let mr = raw[mi] as i32;
            let mut s = c;
            if mr != 0 {
                let x0 = x.saturating_sub(3);
                let x1 = (x + 3).min(src.w - 1);
                let mut sum = [0i32; 3];
                let mut n = [0i32; 3];
                for yy in y0..=y1 {
                    for xx in x0..=x1 {
                        let q = src.get(xx, yy);
                        for ch in 0..3 {
                            let (cv, qv) = (c[ch] as i32, q[ch] as i32);
                            if cv - t < qv && qv < cv + t {
                                sum[ch] += qv;
                                n[ch] += 1;
                            }
                        }
                    }
                }
                for ch in 0..3 {
                    // n >= 1: the center always qualifies (t > 0).
                    let avg = sum[ch] / n[ch];
                    s[ch] = ((c[ch] as i32 * (255 - mr) + avg * mr) / 255) as u8;
                }
            }

            // Tone, weighted by the blurred mask.
            let m = mask[mi] as i32;
            if m != 0 {
                let (r, g, b) = (s[0] as i32, s[1] as i32, s[2] as i32);
                let yl = (30 * r + 59 * g + 11 * b) / 100;
                let adj = [
                    clamp_u8(r + (r - yl) * sat / 100 + red + lum),
                    clamp_u8(g + (g - yl) * sat / 100 + lum),
                    clamp_u8(b + (b - yl) * sat / 100 + lum),
                ];
                for ch in 0..3 {
                    s[ch] = ((adj[ch] as i32 * m + (255 - m) * s[ch] as i32) / 255) as u8;
                }
            }
            Some(s)
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, smoke};

    const SKIN: Rgb = [192, 128, 128];
    // Saturated blue leaning to cyan, the hue opposite the default skin's:
    // its mask weight is about 10 of 255.
    const BLUE: Rgb = [10, 120, 235];

    /// Left half a noisy skin patch, right half a noisy saturated blue one.
    fn patches() -> Image {
        let (w, h) = (40, 20);
        let mut img = Image::new(w, h, [0; 3]);
        let mut seed = 12345u32;
        for y in 0..h {
            for x in 0..w {
                let base = if x < w / 2 { SKIN } else { BLUE };
                let mut c = base;
                for ch in 0..3 {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    let noise = ((seed >> 16) % 13) as i32 - 6;
                    c[ch] = clamp_u8(base[ch] as i32 + noise);
                }
                img.set(x, y, c);
            }
        }
        img
    }

    /// Sum over channels of each channel's variance over x in xs,
    /// y in 4..16 (away from the seam and the border).
    fn variance(img: &Image, xs: std::ops::Range<usize>) -> f64 {
        let mut total = 0.0;
        for ch in 0..3 {
            let mut v = Vec::new();
            for y in 4..16 {
                for x in xs.clone() {
                    v.push(img.get(x, y)[ch] as f64);
                }
            }
            let mean = v.iter().sum::<f64>() / v.len() as f64;
            total += v.iter().map(|a| (a - mean).powi(2)).sum::<f64>() / v.len() as f64;
        }
        total
    }

    fn mean_channel(img: &Image, xs: std::ops::Range<usize>, ch: usize) -> f64 {
        let mut s = 0.0;
        let mut n = 0.0;
        for y in 4..16 {
            for x in xs.clone() {
                s += img.get(x, y)[ch] as f64;
                n += 1.0;
            }
        }
        s / n
    }

    fn diff(a: &Image, b: &Image, xs: std::ops::Range<usize>) -> i64 {
        let mut d = 0;
        for y in 4..16 {
            for x in xs.clone() {
                for ch in 0..3 {
                    d += (a.get(x, y)[ch] as i64 - b.get(x, y)[ch] as i64).abs();
                }
            }
        }
        d
    }

    #[test]
    fn hsv_of_the_default_color() {
        assert_eq!(hsv8(SKIN), (0, 85, 192));
        assert_eq!(hsv8([0, 255, 0]), (80, 256, 255));
        assert_eq!(hsv8([0, 0, 255]), (160, 256, 255));
        assert_eq!(hsv8([7, 7, 7]), (0, 0, 7));
        assert_eq!(skin_weight(SKIN, hsv8(SKIN)), 255);
    }

    #[test]
    fn smooths_skin_not_blue() {
        let img = patches();
        let out = skin_makeup(&img, img.rect(), &SkinParams::default());
        let (vs0, vs1) = (variance(&img, 4..16), variance(&out, 4..16));
        let (vb0, vb1) = (variance(&img, 24..36), variance(&out, 24..36));
        assert!(vs1 < vs0 * 0.1, "skin variance {vs0} -> {vs1}");
        assert!(vb1 > vb0 * 0.7, "blue variance {vb0} -> {vb1}");
    }

    #[test]
    fn more_smoothing_changes_more() {
        let img = patches();
        let lo = skin_makeup(
            &img,
            img.rect(),
            &SkinParams {
                smoothing: 1,
                ..SkinParams::default()
            },
        );
        let hi = skin_makeup(
            &img,
            img.rect(),
            &SkinParams {
                smoothing: 10,
                ..SkinParams::default()
            },
        );
        assert!(diff(&img, &lo, 4..16) < diff(&img, &hi, 4..16));
    }

    #[test]
    fn luminance_brightens_skin_not_blue() {
        let img = patches();
        let base = skin_makeup(&img, img.rect(), &SkinParams::default());
        let out = skin_makeup(
            &img,
            img.rect(),
            &SkinParams {
                luminance: 50,
                ..SkinParams::default()
            },
        );
        for ch in 0..3 {
            let skin = mean_channel(&out, 4..16, ch) - mean_channel(&base, 4..16, ch);
            let blue = mean_channel(&out, 24..36, ch) - mean_channel(&base, 24..36, ch);
            assert!(skin > 30.0, "skin channel {ch} +{skin}");
            assert!(blue.abs() < 3.0, "blue channel {ch} {blue}");
        }
    }

    #[test]
    fn redness_lowers_red_on_skin() {
        let img = patches();
        let base = skin_makeup(&img, img.rect(), &SkinParams::default());
        let out = skin_makeup(
            &img,
            img.rect(),
            &SkinParams {
                redness: -50,
                ..SkinParams::default()
            },
        );
        assert!(mean_channel(&out, 4..16, 0) < mean_channel(&base, 4..16, 0) - 30.0);
        for ch in 1..3 {
            assert_eq!(
                mean_channel(&out, 4..16, ch),
                mean_channel(&base, 4..16, ch)
            );
        }
    }

    #[test]
    fn far_skin_color_and_zero_tone_change_nothing() {
        // Pure blue picture, the skin color its opposite hue at full
        // saturation: every mask weight is 0.
        let mut img = Image::new(12, 9, [0, 0, 255]);
        img.set(3, 3, [0, 0, 200]);
        let p = SkinParams {
            skin: [255, 255, 0],
            ..SkinParams::default()
        };
        assert_eq!(skin_makeup(&img, img.rect(), &p), img);
    }

    #[test]
    fn roi_and_determinism() {
        let img = patches();
        let roi = Rect {
            x: 5,
            y: 3,
            w: 22,
            h: 10,
        };
        let p = SkinParams {
            luminance: 20,
            saturation: -30,
            redness: 10,
            ..SkinParams::default()
        };
        let a = skin_makeup(&img, roi, &p);
        assert_eq!(a, skin_makeup(&img, roi, &p));
        assert_outside_untouched(&img, &a, roi);
        assert_ne!(a, img);
    }

    #[test]
    fn no_panic() {
        smoke(|i, r| skin_makeup(i, r, &SkinParams::default()));
        let wild = SkinParams {
            skin: [0, 0, 0],
            smoothing: i32::MIN,
            luminance: i32::MAX,
            saturation: i32::MIN,
            redness: i32::MAX,
        };
        smoke(|i, r| skin_makeup(i, r, &wild));
    }
}

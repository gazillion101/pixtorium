//! Color: white balance, vibrance and saturation, black and white.

use super::color::{Planes, decode_lut, fit_gamut, oklab, par_each};
use crate::core::{Image, Rect, Rgb};

/// CIE 1931 xy of a black body at `t` kelvin (Kim et al. 2002 cubic fit
/// of the Planckian locus, 1667..25000 K).
pub fn planckian_xy(t: f32) -> (f32, f32) {
    let t = t.clamp(1667.0, 25000.0) as f64;
    let (t2, t3) = (t * t, t * t * t);
    let x = if t <= 4000.0 {
        -0.266_123_9e9 / t3 - 0.234_358_9e6 / t2 + 0.877_695_6e3 / t + 0.179_910
    } else {
        -3.025_846_9e9 / t3 + 2.107_037_9e6 / t2 + 0.222_634_7e3 / t + 0.240_390
    };
    let (x2, x3) = (x * x, x * x * x);
    let y = if t <= 2222.0 {
        -1.106_381_4 * x3 - 1.348_110_20 * x2 + 2.185_558_32 * x - 0.202_196_83
    } else if t <= 4000.0 {
        -0.954_947_6 * x3 - 1.374_185_93 * x2 + 2.091_370_15 * x - 0.167_488_67
    } else {
        3.081_758_0 * x3 - 5.873_386_7 * x2 + 3.751_129_9 * x - 0.370_014_83
    };
    (x as f32, y as f32)
}

/// Linear sRGB of the white with chromaticity (x, y), luminance 1.
fn xy_to_linear(x: f32, y: f32) -> [f32; 3] {
    let (xx, yy, zz) = (x / y, 1.0, (1.0 - x - y) / y);
    [
        3.240_454_2 * xx - 1.537_138_5 * yy - 0.498_531_4 * zz,
        -0.969_266 * xx + 1.876_010_8 * yy + 0.041_556 * zz,
        0.055_643_4 * xx - 0.204_025_9 * yy + 1.057_225_2 * zz,
    ]
}

/// Channel gains that keep luminance.
fn normalized(g: [f32; 3]) -> [f32; 3] {
    let y = 0.2126 * g[0] + 0.7152 * g[1] + 0.0722 * g[2];
    g.map(|v| v / y.max(1e-6))
}

/// How white balance is set.
#[derive(Clone, Copy, Debug)]
pub enum Balance {
    /// Warmer (+) or cooler (−), and magenta (+) or green (−): −100..100.
    Manual { temperature: f32, tint: f32 },
    /// Estimated from the picture.
    Auto,
    /// This color should be neutral gray (an eyedropper's pick).
    Neutral(Rgb),
}

/// The illuminant estimated from a picture, as linear RGB: the median of
/// gray world, white patch (99.5th percentile) and shades of gray (p = 6,
/// Finlayson and Trezzi 2004).
pub fn estimate_illuminant(p: &Planes) -> [f32; 3] {
    // About a million samples are plenty for statistics.
    let step = (p.len() / 1_000_000).max(1);
    let sample = |c: usize| -> Vec<f32> { p.c[c].iter().step_by(step).copied().collect() };
    let planes = [sample(0), sample(1), sample(2)];
    let n = planes[0].len().max(1) as f64;
    let mut gray = [0f64; 3];
    let mut sog = [0f64; 3];
    for c in 0..3 {
        for &v in &planes[c] {
            gray[c] += v as f64;
            sog[c] += (v as f64).powi(6);
        }
        gray[c] /= n;
        sog[c] = (sog[c] / n).powf(1.0 / 6.0);
    }
    let patch: [f64; 3] = std::array::from_fn(|c| {
        let mut v = planes[c].clone();
        if v.is_empty() {
            return 1.0;
        }
        let k = ((v.len() as f64 * 0.995) as usize).min(v.len() - 1);
        let (_, x, _) = v.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
        *x as f64
    });
    let unit = |e: [f64; 3]| {
        let s = e[0] + e[1] + e[2];
        e.map(|v| if s > 0.0 { v / s } else { 1.0 / 3.0 })
    };
    let (a, b, c) = (unit(gray), unit(patch), unit(sog));
    std::array::from_fn(|k| {
        let mut v = [a[k], b[k], c[k]];
        v.sort_by(|x, y| x.total_cmp(y));
        v[1] as f32
    })
}

/// Channel gains for a white balance (luminance kept).
pub fn balance_gains(p: &Planes, b: Balance) -> [f32; 3] {
    match b {
        Balance::Manual { temperature, tint } => {
            // Re-light from 6500 K to a warmer or cooler white.
            let target = 6500.0 * 2f32.powf(-temperature / 100.0);
            let (x0, y0) = planckian_xy(6500.0);
            let (x1, y1) = planckian_xy(target);
            let (w0, w1) = (xy_to_linear(x0, y0), xy_to_linear(x1, y1));
            let mut g: [f32; 3] = std::array::from_fn(|c| w1[c] / w0[c].max(1e-6));
            g[1] *= 2f32.powf(-tint / 100.0 * 0.35);
            normalized(g)
        }
        Balance::Auto => {
            let e = estimate_illuminant(p);
            normalized(e.map(|v| 1.0 / v.max(1e-4)))
        }
        Balance::Neutral(rgb) => {
            let lut = decode_lut();
            let c = rgb.map(|v| lut[v as usize].max(1e-4));
            normalized(c.map(|v| 1.0 / v))
        }
    }
}

pub fn white_balance(src: &Image, roi: Rect, b: Balance, strength: f32) -> Image {
    let mut p = Planes::from_image(src, roi);
    let g = balance_gains(&p, b).map(|v| 1.0 + (v - 1.0) * strength);
    if g.iter().all(|v| (v - 1.0).abs() < 1e-6) {
        return src.clone();
    }
    for c in 0..3 {
        for v in &mut p.c[c] {
            *v *= g[c];
        }
    }
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

/// OKLCh hue in degrees.
fn hue_deg(lab: [f32; 3]) -> f32 {
    lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0)
}

/// Vibrance (saturates the dull colors most and spares skin) and
/// saturation, −100..100, on OKLCh chroma.
pub fn vibrance(src: &Image, roi: Rect, vibrance: f32, saturation: f32) -> Image {
    if vibrance == 0.0 && saturation == 0.0 {
        return src.clone();
    }
    let mut p = Planes::from_image(src, roi);
    let (v, s) = (vibrance / 100.0, saturation / 100.0);
    let open = super::color::light_mode();
    p.map(|_, rgb| {
        let lab = oklab(rgb);
        let c = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
        if c < 1e-5 {
            return rgb;
        }
        let mut k = 1.0 + s;
        if v != 0.0 {
            // Dull colors (low chroma) gain most; skin (orange hues,
            // about 30..75° in OKLCh) about half as much.
            let dull = (1.0 - c / 0.25).clamp(0.0, 1.0);
            let h = hue_deg(lab);
            let skin = (1.0 - ((h - 52.0).abs() / 30.0)).clamp(0.0, 1.0);
            let gain = if v > 0.0 {
                v * dull * (1.0 - 0.5 * skin)
            } else {
                v
            };
            k *= 1.0 + gain;
        }
        let k = k.max(0.0);
        super::color::fit_gamut_open([lab[0], lab[1] * k, lab[2] * k], open)
    });
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

/// Smooths the color of a noisy photo and leaves its lightness alone: the
/// two color axes of OKLab are averaged over a neighborhood of `radius`
/// pixels, counting only neighbors of a similar lightness and color
/// (`protect`, 0..1: how strictly), so edges keep their color. `amount` is
/// how much of the smoothed color replaces the original, 0..1.
pub fn reduce_color_noise(
    src: &Image,
    roi: Rect,
    amount: f32,
    radius: usize,
    protect: f32,
) -> Image {
    if amount <= 0.0 || radius == 0 {
        return src.clone();
    }
    let mut p = Planes::from_image(src, roi);
    let (w, h) = (p.w, p.h);
    let mut lab = vec![[0f32; 3]; w * h];
    par_each(&mut lab, |i, v| {
        *v = oklab([p.c[0][i], p.c[1][i], p.c[2][i]])
    });
    let step = (radius / 3).max(1) as isize;
    let reach = (radius as isize / step).max(1);
    let sigma_s = (radius as f32 / 2.0).max(0.5);
    let sl = 0.03 + 0.12 * (1.0 - protect);
    let sc = 0.04 + 0.20 * (1.0 - protect);
    let side = (2 * reach + 1) as usize;
    // The distance weight of each offset, the same for every pixel.
    let near: Vec<f32> = (0..side * side)
        .map(|k| {
            let (dx, dy) = ((k % side) as isize - reach, (k / side) as isize - reach);
            let d2 = ((dx * step) * (dx * step) + (dy * step) * (dy * step)) as f32;
            (-(d2 / (2.0 * sigma_s * sigma_s))).exp()
        })
        .collect();
    let mut out = vec![[0f32; 3]; w * h];
    par_each(&mut out, |i, o| {
        let (x, y) = ((i % w) as isize, (i / w) as isize);
        let c = lab[i];
        let (mut sa, mut sb, mut sw) = (0f32, 0f32, 0f32);
        for dy in -reach..=reach {
            let yy = y + dy * step;
            if yy < 0 || yy >= h as isize {
                continue;
            }
            for dx in -reach..=reach {
                let xx = x + dx * step;
                if xx < 0 || xx >= w as isize {
                    continue;
                }
                let n = lab[yy as usize * w + xx as usize];
                let dl = (n[0] - c[0]) / sl;
                let da = (n[1] - c[1]) / sc;
                let db = (n[2] - c[2]) / sc;
                let wt = near[((dy + reach) as usize) * side + (dx + reach) as usize]
                    * (-(dl * dl) - (da * da + db * db)).exp();
                sa += wt * n[1];
                sb += wt * n[2];
                sw += wt;
            }
        }
        let (a, b) = if sw > 0.0 {
            (sa / sw, sb / sw)
        } else {
            (c[1], c[2])
        };
        *o = [c[0], c[1] + (a - c[1]) * amount, c[2] + (b - c[2]) * amount];
    });
    for i in 0..w * h {
        let rgb = fit_gamut(out[i]);
        (p.c[0][i], p.c[1][i], p.c[2][i]) = (rgb[0], rgb[1], rgb[2]);
    }
    let mut img = src.clone();
    p.write(&mut img, roi);
    img
}

/// The color ranges of the color mixer, as OKLCh hue centers in degrees:
/// reds, oranges, yellows, greens, aquas, blues, purples, magentas.
pub const MIXER_HUES: [f32; 8] = [29.0, 55.0, 105.0, 142.0, 195.0, 264.0, 300.0, 336.0];

/// How much each of the eight ranges counts at hue `h` (degrees): the two
/// ranges whose centers enclose it, eased between them, the rest zero; the
/// weights add up to one.
pub fn mixer_weights(h: f32) -> [f32; 8] {
    let mut w = [0f32; 8];
    let n = MIXER_HUES.len();
    for k in 0..n {
        let a = MIXER_HUES[k];
        let b = MIXER_HUES[(k + 1) % n];
        let span = (b - a).rem_euclid(360.0);
        let d = (h - a).rem_euclid(360.0);
        if d < span {
            let t = d / span;
            let t = t * t * (3.0 - 2.0 * t);
            w[k] = 1.0 - t;
            w[(k + 1) % n] = t;
            break;
        }
    }
    w
}

/// Hue, saturation and luminance per color range, −100..100 each (`adj`
/// is [hue, saturation, luminance] for each of [`MIXER_HUES`]): hue turns
/// a range up to 30° either way, saturation scales its chroma, luminance
/// lightens or darkens it by up to a quarter of the scale. Grays stay
/// as they are; the work is in OKLCh.
pub fn color_mixer(src: &Image, roi: Rect, adj: &[[f32; 3]; 8]) -> Image {
    if adj.iter().all(|a| a.iter().all(|&v| v == 0.0)) {
        return src.clone();
    }
    let mut p = Planes::from_image(src, roi);
    p.map(|_, rgb| {
        let lab = oklab(rgb);
        let c = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
        if c < 1e-5 {
            return rgb;
        }
        let w = mixer_weights(hue_deg(lab));
        let (mut dh, mut ds, mut dl) = (0f32, 0f32, 0f32);
        for (wk, a) in w.iter().zip(adj) {
            dh += wk * a[0];
            ds += wk * a[1];
            dl += wk * a[2];
        }
        // Pale colors move less: a gray has no hue to turn.
        let x = (c / 0.05).clamp(0.0, 1.0);
        let grip = x * x * (3.0 - 2.0 * x);
        let h = hue_deg(lab) + dh * 0.3 * grip;
        let c2 = c * (1.0 + ds / 100.0 * grip).max(0.0);
        let l2 = (lab[0] + dl / 100.0 * 0.25 * grip).clamp(0.0, 1.0);
        let (sin, cos) = h.to_radians().sin_cos();
        fit_gamut([l2, c2 * cos, c2 * sin])
    });
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

/// Black and white with a filter per color (Photoshop's six sliders, in
/// percent: how bright each color turns out). Works on encoded values,
/// as Photoshop does.
#[derive(Clone, Copy, Debug)]
pub struct Mixer {
    pub reds: f32,
    pub yellows: f32,
    pub greens: f32,
    pub cyans: f32,
    pub blues: f32,
    pub magentas: f32,
}

impl Mixer {
    /// Photoshop's defaults.
    pub const DEFAULT: Mixer = Mixer {
        reds: 40.0,
        yellows: 60.0,
        greens: 40.0,
        cyans: 60.0,
        blues: 20.0,
        magentas: 80.0,
    };

    pub fn preset(name: &str) -> Option<Mixer> {
        Some(match name {
            "default" => Mixer::DEFAULT,
            // Like a colored filter on the lens: its color turns light,
            // the opposite dark.
            "red filter" => Mixer {
                reds: 120.0,
                yellows: 110.0,
                greens: -10.0,
                cyans: -50.0,
                blues: -50.0,
                magentas: 120.0,
            },
            "yellow filter" => Mixer {
                reds: 120.0,
                yellows: 110.0,
                greens: 40.0,
                cyans: -30.0,
                blues: -50.0,
                magentas: 30.0,
            },
            "green filter" => Mixer {
                reds: -40.0,
                yellows: 120.0,
                greens: 40.0,
                cyans: 40.0,
                blues: -50.0,
                magentas: -20.0,
            },
            "blue filter" => Mixer {
                reds: -50.0,
                yellows: -50.0,
                greens: -10.0,
                cyans: 120.0,
                blues: 110.0,
                magentas: 120.0,
            },
            "high contrast" => Mixer {
                reds: 120.0,
                yellows: 100.0,
                greens: -40.0,
                cyans: -50.0,
                blues: -60.0,
                magentas: 90.0,
            },
            "infrared" => Mixer {
                reds: -40.0,
                yellows: 235.0,
                greens: 144.0,
                cyans: -68.0,
                blues: -3.0,
                magentas: -107.0,
            },
            _ => return None,
        })
    }

    /// The gray for a color: its smallest channel, plus the secondary
    /// (the color two channels share above it) and the primary (what one
    /// channel has above that), each weighted by its slider.
    pub fn gray(&self, p: Rgb) -> f32 {
        let [r, g, b] = p.map(|v| v as f32);
        let m = r.min(g).min(b);
        let (r, g, b) = (r - m, g - m, b - m);
        let w = |pct: f32| pct / 100.0;
        // One of r, g, b is zero now.
        let v = if b == 0.0 {
            let sec = r.min(g);
            let (pri, wp) = if r > g {
                (r - g, w(self.reds))
            } else {
                (g - r, w(self.greens))
            };
            sec * w(self.yellows) + pri * wp
        } else if r == 0.0 {
            let sec = g.min(b);
            let (pri, wp) = if g > b {
                (g - b, w(self.greens))
            } else {
                (b - g, w(self.blues))
            };
            sec * w(self.cyans) + pri * wp
        } else {
            let sec = r.min(b);
            let (pri, wp) = if r > b {
                (r - b, w(self.reds))
            } else {
                (b - r, w(self.blues))
            };
            sec * w(self.magentas) + pri * wp
        };
        (m + v).clamp(0.0, 255.0)
    }
}

pub fn black_and_white(src: &Image, roi: Rect, mixer: &Mixer, tint: Option<(Rgb, f32)>) -> Image {
    let mut out = src.clone();
    super::color::par_each(&mut out.px, |i, px| {
        let (x, y) = (i % src.w, i / src.w);
        if x < roi.x || x >= roi.x + roi.w || y < roi.y || y >= roi.y + roi.h {
            return;
        }
        {
            let g = mixer.gray(*px);
            let mut v = [g; 3];
            if let Some((c, amount)) = tint {
                // Toning: the tint color at the gray's brightness, most in
                // the midtones; black and white stay neutral.
                let lum =
                    (0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32).max(1.0);
                let t = g / 255.0;
                let weight = amount * 4.0 * t * (1.0 - t);
                for k in 0..3 {
                    v[k] = g + weight * (g * c[k] as f32 / lum - g);
                }
            }
            *px = v.map(|x| (x.clamp(0.0, 255.0) + 0.5) as u8);
        }
    });
    out
}

/// UX-147: Hue / saturation's saturation, as Photoshop's: on the
/// encoded color's HSL, keeping hue and lightness `L = (max + min) / 2`.
/// `amount` is −1..1: at −1 every pixel is the gray of its lightness (pure
/// red becomes #808080, not white); at +1 every colored pixel is fully
/// saturated, reached gradually (`S' = S + (1 − S) · amount`); a gray stays
/// gray. Because hue and lightness are fixed, each channel moves toward or
/// away from `L` by one factor, `S' / S`.
pub fn hsl_saturation(src: &Image, roi: Rect, amount: f32) -> Image {
    let amount = amount.clamp(-1.0, 1.0);
    let mut out = src.clone();
    if amount == 0.0 {
        return out;
    }
    let x1 = (roi.x + roi.w).min(src.w);
    let y1 = (roi.y + roi.h).min(src.h);
    for y in roi.y.min(src.h)..y1 {
        for p in &mut out.row_mut(y)[roi.x.min(x1)..x1] {
            let (mx, mn) = (
                p[0].max(p[1]).max(p[2]) as f32,
                p[0].min(p[1]).min(p[2]) as f32,
            );
            if mx == mn {
                continue;
            }
            let l = (mx + mn) / 2.0;
            let s = (mx - mn) / (255.0 - (2.0 * l - 255.0).abs());
            let k = if amount < 0.0 {
                1.0 + amount
            } else {
                (s + (1.0 - s) * amount) / s
            };
            for c in p.iter_mut() {
                *c = (l + (*c as f32 - l) * k).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn color_noise_is_smoothed_and_lightness_and_edges_are_kept() {
        // A flat mid-gray field with color blotches: the color noise goes.
        let (w, h) = (40usize, 40usize);
        let mut img = Image::new(w, h, [128, 128, 128]);
        for (i, p) in img.px.iter_mut().enumerate() {
            let s = ((i * 2654435761usize) >> 7).is_multiple_of(2);
            *p = if s { [140, 120, 128] } else { [116, 136, 128] };
        }
        let roi = Rect { x: 0, y: 0, w, h };
        let spread = |im: &Image| {
            let v: Vec<f32> = im.px.iter().map(|p| p[0] as f32 - p[1] as f32).collect();
            let m = v.iter().sum::<f32>() / v.len() as f32;
            (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len() as f32).sqrt()
        };
        let out = reduce_color_noise(&img, roi, 1.0, 6, 0.5);
        assert!(
            spread(&out) < spread(&img) * 0.4,
            "{} -> {}",
            spread(&img),
            spread(&out)
        );
        // Nothing asked: as it was.
        assert_eq!(reduce_color_noise(&img, roi, 0.0, 6, 0.5).px, img.px);
        // A hard edge between red and blue stays red and blue.
        let mut e = Image::new(w, h, [200, 40, 40]);
        for y in 0..h {
            for x in w / 2..w {
                e.px[y * w + x] = [40, 40, 200];
            }
        }
        let o = reduce_color_noise(&e, roi, 1.0, 6, 0.5);
        assert!(
            o.px[20 * w + 18][0] > 170 && o.px[20 * w + 21][2] > 170,
            "{:?} {:?}",
            o.px[20 * w + 18],
            o.px[20 * w + 21]
        );
    }

    #[test]
    fn the_mixer_ranges_add_up_to_one_everywhere() {
        for d in 0..720 {
            let w = mixer_weights(d as f32 * 0.5);
            let sum: f32 = w.iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "hue {}: {w:?}", d as f32 * 0.5);
            assert!(w.iter().all(|&v| (0.0..=1.0).contains(&v)));
        }
        // At a range's center it counts alone.
        for (k, &h) in MIXER_HUES.iter().enumerate() {
            assert!((mixer_weights(h)[k] - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn the_color_mixer_changes_one_range_and_spares_the_rest() {
        let blue = [40u8, 90, 200];
        let green = [60u8, 170, 60];
        let gray = [120u8, 120, 120];
        let mut img = Image::new(3, 1, [0, 0, 0]);
        img.px = vec![blue, green, gray];
        let roi = Rect {
            x: 0,
            y: 0,
            w: 3,
            h: 1,
        };
        let mut adj = [[0f32; 3]; 8];
        adj[5] = [0.0, -100.0, -50.0]; // blues: no color, darker
        let out = color_mixer(&img, roi, &adj);
        let chroma = |p: [u8; 3]| p.iter().max().unwrap() - p.iter().min().unwrap();
        assert!(
            chroma(out.px[0]) < 25,
            "the blue lost its color: {:?}",
            out.px[0]
        );
        assert!(out.px[0][2] < blue[2], "and got darker: {:?}", out.px[0]);
        assert_eq!(out.px[1], green, "the green is left alone");
        assert_eq!(out.px[2], gray, "the gray is left alone");
        // Nothing asked: the picture is as it was.
        assert_eq!(color_mixer(&img, roi, &[[0.0; 3]; 8]).px, img.px);
        // Hue: reds turned toward orange move the hue the right way.
        let mut img2 = Image::new(1, 1, [200, 40, 40]);
        img2.px = vec![[200, 40, 40]];
        let roi1 = Rect {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        };
        let mut adj = [[0f32; 3]; 8];
        adj[0][0] = 100.0;
        let o = color_mixer(&img2, roi1, &adj).px[0];
        assert!(o[1] > 40 && o[2] < 60, "a red turned toward orange: {o:?}");
    }

    use super::*;

    /// UX-147: saturation keeps lightness, −1 is gray of the same
    /// lightness, +1 is full saturation reached gradually, gray stays gray.
    #[test]
    fn hsl_saturation_keeps_lightness() {
        let mut img = Image::new(4, 1, [0, 0, 0]);
        img.set(0, 0, [255, 0, 0]);
        img.set(1, 0, [0x3a, 0x6f, 0xe0]);
        img.set(2, 0, [120, 120, 120]);
        img.set(3, 0, [140, 120, 100]); // a muted orange
        let gray = hsl_saturation(&img, img.rect(), -1.0);
        assert_eq!(
            gray.get(0, 0),
            [128, 128, 128],
            "red at -100 is mid gray, not white"
        );
        assert_eq!(gray.get(1, 0), [141, 141, 141], "L = (224 + 58) / 2");
        assert_eq!(gray.get(2, 0), [120, 120, 120]);
        let half = hsl_saturation(&img, img.rect(), -0.5);
        assert_eq!(half.get(0, 0), [191, 64, 64], "halfway to its gray");
        let full = hsl_saturation(&img, img.rect(), 1.0);
        assert_eq!(full.get(2, 0), [120, 120, 120], "gray stays gray");
        let o = full.get(3, 0);
        assert_eq!(
            (o[0], o[2]),
            (240, 0),
            "fully saturated at the same lightness"
        );
        assert_eq!(o[0] as u32 + o[2] as u32, 240, "max + min = 2L");
        // Gradual: a quarter, a half and all of the way differ, in order.
        let chroma = |p: Rgb| p.iter().max().unwrap() - p.iter().min().unwrap();
        let q = chroma(hsl_saturation(&img, img.rect(), 0.25).get(3, 0));
        let h = chroma(hsl_saturation(&img, img.rect(), 0.5).get(3, 0));
        assert!(
            chroma(img.get(3, 0)) < q && q < h && h < chroma(o),
            "{q} {h}"
        );
        assert_eq!(hsl_saturation(&img, img.rect(), 0.0).px, img.px);
    }

    #[test]
    fn planckian_locus_matches_known_whites() {
        let (x, y) = planckian_xy(6500.0);
        assert!(
            (x - 0.3135).abs() < 0.002 && (y - 0.3237).abs() < 0.003,
            "{x} {y}"
        );
        let (x, _) = planckian_xy(2856.0); // illuminant A
        assert!((x - 0.4476).abs() < 0.003, "{x}");
    }

    #[test]
    fn warmer_raises_red_and_lowers_blue_keeping_grays_balanced() {
        let img = Image::new(4, 4, [128, 128, 128]);
        let out = white_balance(
            &img,
            img.rect(),
            Balance::Manual {
                temperature: 50.0,
                tint: 0.0,
            },
            1.0,
        );
        let p = out.get(0, 0);
        assert!(p[0] > 128 && p[2] < 128, "{p:?}");
        let same = white_balance(
            &img,
            img.rect(),
            Balance::Manual {
                temperature: 0.0,
                tint: 0.0,
            },
            1.0,
        );
        assert_eq!(same, img);
    }

    #[test]
    fn auto_and_neutral_remove_a_color_cast() {
        use super::super::color::{Encoder, srgb_to_linear};
        let enc = Encoder::new();
        let mut img = Image::new(30, 30, [0, 0, 0]);
        for y in 0..30 {
            for x in 0..30 {
                // A gray ramp under a bluish light (a cast multiplies
                // linear light).
                let v = srgb_to_linear((20 + x * 6) as f32 / 255.0);
                img.set(
                    x,
                    y,
                    [
                        enc.encode(v * 0.75),
                        enc.encode(v * 0.9),
                        enc.encode(v * 1.3),
                    ],
                );
            }
        }
        for b in [Balance::Auto, Balance::Neutral(img.get(15, 15))] {
            let out = white_balance(&img, img.rect(), b, 1.0);
            let p = out.get(15, 15);
            let spread = p.iter().max().unwrap() - p.iter().min().unwrap();
            assert!(spread <= 6, "{b:?}: {p:?}");
        }
    }

    #[test]
    fn vibrance_boosts_dull_colors_more_than_vivid_ones() {
        let mut img = Image::new(2, 1, [0, 0, 0]);
        img.set(0, 0, [120, 130, 150]); // dull blue
        img.set(1, 0, [20, 60, 230]); // vivid blue
        let out = vibrance(&img, img.rect(), 60.0, 0.0);
        let chroma = |p: Rgb| (p.iter().max().unwrap() - p.iter().min().unwrap()) as f32;
        let dull = chroma(out.get(0, 0)) / chroma(img.get(0, 0));
        let vivid = chroma(out.get(1, 0)) / chroma(img.get(1, 0));
        assert!(dull > 1.2 && vivid < dull, "dull ×{dull}, vivid ×{vivid}");
        let gray = vibrance(&img, img.rect(), 0.0, -100.0).get(1, 0);
        assert!(
            gray[0].abs_diff(gray[2]) <= 1,
            "saturation −100 is gray: {gray:?}"
        );
    }

    #[test]
    fn black_and_white_weights_follow_photoshop() {
        let m = Mixer::DEFAULT;
        assert_eq!(m.gray([255, 0, 0]).round(), 102.0); // reds 40 %
        assert_eq!(m.gray([255, 255, 0]).round(), 153.0); // yellows 60 %
        assert_eq!(m.gray([0, 0, 255]).round(), 51.0); // blues 20 %
        assert_eq!(m.gray([90, 90, 90]), 90.0); // grays stay
        let img = Image::new(2, 2, [200, 40, 40]);
        let red = black_and_white(
            &img,
            img.rect(),
            &Mixer::preset("red filter").unwrap(),
            None,
        )
        .get(0, 0);
        let blue = black_and_white(
            &img,
            img.rect(),
            &Mixer::preset("blue filter").unwrap(),
            None,
        )
        .get(0, 0);
        assert!(red[0] > blue[0] && red[0] == red[1]);
    }
}

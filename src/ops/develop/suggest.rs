//! Suggestions for a picture, after a quick look at a small copy of it:
//! a color cast, under- or overexposure, crushed shadows, flat contrast,
//! dull color. Each is a concrete operation with settings, so a click
//! does it at once (no language model needed).

use serde_json::{Value, json};

use super::color::{Planes, oklab};
use crate::core::Image;

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    /// The chip's words.
    pub label: &'static str,
    /// Why, for the tooltip.
    pub why: String,
    pub op: &'static str,
    pub params: Value,
}

fn percentile(v: &mut [f32], q: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let k = ((v.len() as f32 * q) as usize).min(v.len() - 1);
    *v.select_nth_unstable_by(k, |a, b| a.total_cmp(b)).1
}

/// How far the brightest parts' color may lean (as a share of their
/// brightness, %) before it is a cast.
const CAST: f32 = 20.0;

/// The full-resolution square at the center the noise is measured on.
const NOISE_SIDE: usize = 512;
/// The noise (in 0..255 levels) above which a photo is grainy.
const GRAINY: f64 = 12.0;

/// Noise as a standard deviation in 0..255 levels (Immerkær's estimator on
/// the luma of a full-resolution square at the center): a clean photo is
/// about 1 to 3, a grainy one 8 and more.
pub fn noise(img: &Image) -> f64 {
    let (cw, ch) = (img.w.min(NOISE_SIDE), img.h.min(NOISE_SIDE));
    if cw < 3 || ch < 3 {
        return 0.0;
    }
    let (x0, y0) = ((img.w - cw) / 2, (img.h - ch) / 2);
    let l = |x: usize, y: usize| {
        let q = img.get(x0 + x, y0 + y);
        q[0] as f64 * 0.299 + q[1] as f64 * 0.587 + q[2] as f64 * 0.114
    };
    let mut sum = 0.0;
    for y in 1..ch - 1 {
        for x in 1..cw - 1 {
            let v = l(x - 1, y - 1) - 2.0 * l(x, y - 1) + l(x + 1, y - 1) - 2.0 * l(x - 1, y)
                + 4.0 * l(x, y)
                - 2.0 * l(x + 1, y)
                + l(x - 1, y + 1)
                - 2.0 * l(x, y + 1)
                + l(x + 1, y + 1);
            sum += v.abs();
        }
    }
    (std::f64::consts::PI / 2.0).sqrt() * sum / (6.0 * (cw - 2) as f64 * (ch - 2) as f64)
}

/// At most four suggestions, the most useful first.
pub fn suggest(img: &Image) -> Vec<Suggestion> {
    let small = crate::engine::thumbnail(img, 256);
    let p = Planes::from_image(&small, small.rect());
    if p.is_empty() {
        return Vec::new();
    }
    let lum = p.luminance();
    let n = lum.len() as f32;
    let mut out = Vec::new();

    // A color cast: the color of the brightest tenth (clouds, walls, paper:
    // what should be near white), not counting what is blown out. A large
    // blue sky or skin moves the estimated light but not these much
    // (AS-133: 10 of 12 fine sight pictures left alone, against 6 of 12).
    let chroma: Vec<f32> = (0..p.len())
        .map(|i| {
            let l = oklab(p.get(i));
            (l[1] * l[1] + l[2] * l[2]).sqrt()
        })
        .collect();
    let mean_chroma = chroma.iter().sum::<f32>() / n;
    // Luma of the 8-bit values, as the eye weighs them.
    let luma8 = |q: &[u8; 3]| {
        (q[0] as f32 * 0.299 + q[1] as f32 * 0.587 + q[2] as f32 * 0.114).round() as usize
    };
    let mut hist = [0usize; 256];
    for q in &small.px {
        hist[luma8(q).min(255)] += 1;
    }
    let (mut acc, target) = (0usize, small.px.len() * 9 / 10);
    let top = hist
        .iter()
        .position(|&c| {
            acc += c;
            acc > target
        })
        .unwrap_or(255);
    let bright: Vec<[u8; 3]> = small
        .px
        .iter()
        .copied()
        .filter(|q| (top..250).contains(&luma8(q)))
        .collect();
    let (warm, green) = if bright.is_empty() {
        (0.0, 0.0)
    } else {
        let mut m = [0.0f32; 3];
        for q in &bright {
            for c in 0..3 {
                m[c] += q[c] as f32;
            }
        }
        let k = bright.len() as f32;
        let m = [m[0] / k, m[1] / k, m[2] / k];
        let avg = ((m[0] + m[1] + m[2]) / 3.0).max(1.0);
        (
            (m[0] - m[2]) / avg * 100.0,
            (m[1] - (m[0] + m[2]) / 2.0) / avg * 100.0,
        )
    };
    if mean_chroma > 0.01 && (warm.abs() > CAST || green.abs() > CAST) {
        let why = if warm.abs() >= green.abs() && warm < 0.0 {
            crate::i18n::en_args(
                "The light looks bluish; white balance makes grays gray.",
                &[],
            )
        } else if green.abs() > warm.abs() && green > 0.0 {
            crate::i18n::en_args(
                "The light looks greenish; white balance makes grays gray.",
                &[],
            )
        } else {
            crate::i18n::en_args("The light looks warm; white balance makes grays gray.", &[])
        };
        out.push(Suggestion {
            label: crate::i18n::n_("Fix color cast"),
            why,
            op: "white_balance",
            params: json!({"method": "auto"}),
        });
    }

    // Exposure, from the log-average luminance (mid gray is 0.18).
    let logavg = (lum.iter().map(|&y| (y as f64 + 1e-4).ln()).sum::<f64>() / n as f64).exp() as f32;
    let clipped = lum.iter().filter(|&&y| y > 0.97).count() as f32 / n;
    let crushed = lum.iter().filter(|&&y| y < 0.003).count() as f32 / n;
    // Or nothing bright at all: the brightest tenth starts under 60 %.
    if logavg < 0.07 || top < 153 {
        // AS-134: enough in one step for both: the average to mid gray,
        // and the brightest tenth past 60 % (an 8-bit value scales by
        // 2^(ev/2.2)); with nothing bright, no pulling the highlights down.
        let by_avg = (0.18 / logavg.max(1e-3)).log2() * 0.6;
        let by_top = 2.2 * (165.0 / top.max(1) as f32).log2();
        let ev = by_avg.max(by_top).clamp(0.3, 1.5);
        let params = if top < 153 {
            json!({"exposure": (ev * 10.0).round() / 10.0})
        } else {
            json!({"exposure": (ev * 10.0).round() / 10.0, "highlights": -20})
        };
        out.push(Suggestion {
            label: crate::i18n::n_("Brighten"),
            why: crate::i18n::n_("The picture is dark overall.").into(),
            op: "light",
            params,
        });
    } else if crushed > 0.12 {
        out.push(Suggestion {
            label: crate::i18n::n_("Lift shadows"),
            why: crate::i18n::n_("Much of the picture is lost in the shadows.").into(),
            op: "light",
            params: json!({"shadows": 50}),
        });
    }
    if clipped > 0.04 {
        out.push(Suggestion {
            label: crate::i18n::n_("Recover highlights"),
            why: crate::i18n::n_("Bright areas are close to pure white.").into(),
            op: "light",
            params: json!({"highlights": -60}),
        });
    }

    // Grain, measured on the full picture (the small copy hides it).
    if noise(img) > GRAINY {
        out.push(Suggestion {
            label: crate::i18n::n_("Reduce noise"),
            why: crate::i18n::n_("The picture is grainy.").into(),
            op: "reduce_noise",
            params: json!({"method": "edge_preserving"}),
        });
    }

    // Flat contrast: the encoded range from the 2nd to the 98th percentile.
    let mut enc: Vec<f32> = lum
        .iter()
        .map(|&y| super::color::linear_to_srgb(y))
        .collect();
    let span = percentile(&mut enc, 0.98) - percentile(&mut enc, 0.02);
    if span < 0.55 {
        out.push(Suggestion {
            label: crate::i18n::n_("Add contrast"),
            why: crate::i18n::n_("The tones sit in a narrow range; the picture looks flat.").into(),
            op: "light",
            params: json!({"contrast": 30, "whites": 20, "blacks": -20}),
        });
    }

    // Dull color (but not a black and white picture).
    if (0.01..0.035).contains(&mean_chroma) {
        out.push(Suggestion {
            label: crate::i18n::n_("More color"),
            why: crate::i18n::n_("The colors are muted.").into(),
            op: "vibrance",
            params: json!({"vibrance": 40}),
        });
    }

    if out.len() < 4 {
        out.push(Suggestion {
            label: crate::i18n::n_("Make it better"),
            why: crate::i18n::n_(
                "One step: color, range, exposure, a little clarity and vibrance.",
            )
            .into(),
            op: "auto_enhance",
            params: json!({}),
        });
    }
    out.truncate(4);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(img: &Image) -> Vec<&'static str> {
        suggest(img).iter().map(|s| s.label).collect()
    }

    fn scene(f: impl Fn(usize, usize) -> [u8; 3]) -> Image {
        let mut img = Image::new(120, 80, [0, 0, 0]);
        for y in 0..80 {
            for x in 0..120 {
                img.set(x, y, f(x, y));
            }
        }
        img
    }

    #[test]
    fn a_good_picture_only_gets_the_general_suggestion() {
        // Full range, neutral, colorful enough.
        let img = scene(|x, y| {
            let v = (x * 255 / 119) as u8;
            [v, ((y * 255 / 79) as u8).max(v / 2), 255 - v]
        });
        let l = labels(&img);
        assert!(
            !l.contains(&"Brighten") && !l.contains(&"Add contrast"),
            "{l:?}"
        );
        assert!(l.contains(&"Make it better"));
    }

    #[test]
    fn problems_are_noticed() {
        let dark = scene(|x, _| [(x / 8) as u8, (x / 9) as u8, (x / 10) as u8]);
        assert!(labels(&dark).contains(&"Brighten"), "{:?}", labels(&dark));
        let flat = scene(|x, _| [110 + (x / 6) as u8, 100 + (x / 6) as u8, 90 + (x / 6) as u8]);
        assert!(
            labels(&flat).contains(&"Add contrast"),
            "{:?}",
            labels(&flat)
        );
        let blue = scene(|x, y| {
            [
                (x + y) as u8 / 2,
                (x + y) as u8 / 2 + 20,
                (x + y) as u8 / 2 + 70,
            ]
        });
        assert_eq!(labels(&blue)[0], "Fix color cast", "{:?}", labels(&blue));
        let blown = scene(|x, _| {
            if x < 30 {
                [255, 255, 255]
            } else {
                [120, 100, 90]
            }
        });
        assert!(
            labels(&blown).contains(&"Recover highlights"),
            "{:?}",
            labels(&blown)
        );
    }

    #[test]
    fn every_suggestion_is_a_valid_operation() {
        let img = scene(|x, _| [(x / 8) as u8, 100, 120]);
        for s in suggest(&img) {
            let op = crate::engine::catalog::find(s.op).unwrap();
            crate::engine::catalog::check(op, s.params.as_object().unwrap()).unwrap();
        }
    }
}

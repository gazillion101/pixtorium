//! AS-133: what the editor measures of the picture, for the model to answer
//! "if it is too dark", "whether it is tilted" from facts: brightness and
//! clipping, color balance, whether it has color at all, noise, and the tilt
//! of its long straight lines. Measurements, not verdicts: a request to
//! change something is done whatever they say.

use crate::core::Image;
use serde_json::{Value, json};

/// The longest side the tones and colors are measured on.
const SIDE: usize = 512;
/// The longest side the tilt is looked for on.
const TILT_SIDE: usize = 1024;
/// The full-resolution square the noise is measured on.
const NOISE_CROP: usize = 512;

/// A copy whose longest side is at most `side` (box average).
fn smaller(img: &Image, side: usize) -> Image {
    let long = img.w.max(img.h);
    if long <= side {
        return img.clone();
    }
    let k = long.div_ceil(side);
    let (w, h) = (img.w.div_ceil(k), img.h.div_ceil(k));
    let mut out = Image::new(w, h, [0, 0, 0]);
    for y in 0..h {
        for x in 0..w {
            let mut s = [0u32; 3];
            let mut n = 0u32;
            for yy in y * k..((y + 1) * k).min(img.h) {
                for xx in x * k..((x + 1) * k).min(img.w) {
                    let p = img.get(xx, yy);
                    for c in 0..3 {
                        s[c] += p[c] as u32;
                    }
                    n += 1;
                }
            }
            let n = n.max(1);
            out.set(x, y, [(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8]);
        }
    }
    out
}

fn luma(p: [u8; 3]) -> f64 {
    (p[0] as f64 * 0.299 + p[1] as f64 * 0.587 + p[2] as f64 * 0.114) / 255.0
}

/// Noise as a standard deviation in 0..255 levels (Immerkær's estimator on
/// the luma of a full-resolution square at the center): a clean photo is
/// about 1 to 3, a grainy one 8 and more.
pub fn noise(img: &Image) -> f64 {
    let (cw, ch) = (img.w.min(NOISE_CROP), img.h.min(NOISE_CROP));
    if cw < 3 || ch < 3 {
        return 0.0;
    }
    let (x0, y0) = ((img.w - cw) / 2, (img.h - ch) / 2);
    let l = |x: usize, y: usize| luma(img.get(x0 + x, y0 + y)) * 255.0;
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

/// The measurements, as numbers (`image_info`'s `measured`).
pub fn measure(img: &Image) -> Value {
    let s = smaller(img, SIDE);
    let n = (s.w * s.h).max(1) as f64;
    let (mut sum, mut hi, mut lo, mut chroma) = (0.0, 0.0, 0.0, 0.0);
    let mut hist = [0u32; 256];
    for p in &s.px {
        let l = luma(*p);
        sum += l;
        hist[(l * 255.0).round() as usize] += 1;
        if l >= 250.0 / 255.0 {
            hi += 1.0;
        }
        if l <= 5.0 / 255.0 {
            lo += 1.0;
        }
        let (mx, mn) = (
            p.iter().max().copied().unwrap_or(0),
            p.iter().min().copied().unwrap_or(0),
        );
        chroma += (mx - mn) as f64;
    }
    // The brightest tenth: where it starts (a well-exposed photo reaches
    // well up; an underexposed one has nothing bright), and its color (a
    // cast shows most in what should be near white: clouds, walls, paper).
    let mut acc = 0u32;
    let target = (0.9 * n) as u32;
    let top = hist
        .iter()
        .position(|&c| {
            acc += c;
            acc > target
        })
        .unwrap_or(255);
    let top_tenth = (top as f64 / 255.0 * 100.0).round();
    let (mut mid, mut mid_n) = ([0.0f64; 3], 0.0);
    for p in &s.px {
        let l = (luma(*p) * 255.0).round() as usize;
        if l >= top && l < 250 {
            for c in 0..3 {
                mid[c] += p[c] as f64;
            }
            mid_n += 1.0;
        }
    }
    let (warm, green) = if mid_n > 0.0 {
        let m = [mid[0] / mid_n, mid[1] / mid_n, mid[2] / mid_n];
        let avg = ((m[0] + m[1] + m[2]) / 3.0).max(1.0);
        (
            (m[0] - m[2]) / avg * 100.0,
            (m[1] - (m[0] + m[2]) / 2.0) / avg * 100.0,
        )
    } else {
        (0.0, 0.0)
    };
    let tilt = crate::ops::develop::geometry::detect_tilt(&smaller(img, TILT_SIDE));
    json!({
        "brightness": (sum / n * 100.0).round(),
        "brightest_tenth": top_tenth,
        "blown_out": (hi / n * 1000.0).round() / 10.0,
        "black": (lo / n * 1000.0).round() / 10.0,
        "warmth": warm.round(),
        "green": green.round(),
        "colorfulness": (chroma / n).round(),
        "noise": (noise(img) * 10.0).round() / 10.0,
        "tilt": tilt.map(|t| (t as f64 * 10.0).round() / 10.0),
    })
}

/// What the measurements say, as the editor's verdict (AS-133, 2026-11-25):
/// exposure, color and noise, each one plain phrase, so the model relays a
/// fact instead of weighing numbers (the built-in model read "28 % average"
/// as fine on a picture darkened 1.7 stops). The tilt is left out: the
/// detector finds lines that lean in level pictures too.
pub fn verdicts(m: &Value) -> [&'static str; 3] {
    let f = |k: &str| m[k].as_f64().unwrap_or(0.0);
    let exposure = if f("blown_out") > 5.0 {
        "overexposed (bright parts blown out)"
    } else if f("brightest_tenth") < 60.0 {
        "underexposed (nothing in it is bright)"
    } else {
        "fine"
    };
    let (warm, green) = (f("warmth"), f("green"));
    let color = if f("colorfulness") < 4.0 {
        "black and white (no color)"
    } else if warm.abs() > 20.0 && warm.abs() >= green.abs() {
        if warm > 0.0 {
            "a yellow-orange cast"
        } else {
            "a blue cast"
        }
    } else if green > 20.0 {
        "a green cast"
    } else if green < -20.0 {
        "a magenta cast"
    } else {
        "natural, no cast"
    };
    let noise = if f("noise") > 12.0 {
        "noisy (grainy)"
    } else if f("noise") > 8.0 {
        "a little grain"
    } else {
        "clean"
    };
    [exposure, color, noise]
}

/// The line the model reads at the end of the request's notes.
pub fn line(m: &Value) -> String {
    let [exposure, color, noise] = verdicts(m);
    format!(
        "\n[Measured by the editor: exposure {exposure}; color {color}; noise {noise}. A question about these (is it too dark, is it noisy) is answered in words from it, with an offer to fix, and nothing is changed until the person asks; to fix what is wrong, fix what it names. A request to change something is done as asked, whatever this says.]"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(v: u8) -> Image {
        Image::new(64, 48, [v, v, v])
    }

    /// AS-133: a dark gray is dark, a mid gray neutral and colorless, and
    /// noise shows as noise.
    #[test]
    fn the_measurements_follow_the_picture() {
        let dark = measure(&gray(20));
        let mid = measure(&gray(128));
        assert!(dark["brightness"].as_f64().unwrap() < 15.0, "{dark}");
        assert!(
            (40.0..60.0).contains(&mid["brightness"].as_f64().unwrap()),
            "{mid}"
        );
        assert_eq!(mid["warmth"], 0.0);
        assert!(mid["colorfulness"].as_f64().unwrap() < 1.0);
        assert!(mid["noise"].as_f64().unwrap() < 0.5);
        let mut grainy = gray(128);
        let mut seed = 7u32;
        for p in grainy.px.iter_mut() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = (128 + ((seed >> 16) % 61) as i32 - 30) as u8;
            *p = [v, v, v];
        }
        assert!(measure(&grainy)["noise"].as_f64().unwrap() > 8.0);
        let blue = measure(&Image::new(64, 48, [100, 120, 160]));
        assert!(blue["warmth"].as_f64().unwrap() < -12.0, "{blue}");
    }

    /// The line gives verdicts, and says the request comes first.
    #[test]
    fn the_line_gives_verdicts_and_puts_requests_first() {
        let l = line(&measure(&gray(128)));
        assert!(
            l.contains("A request to change something is done as asked"),
            "{l}"
        );
        assert!(l.contains("color black and white"), "{l}");
        assert!(line(&measure(&gray(40))).contains("exposure underexposed"));
        assert!(line(&measure(&gray(252))).contains("exposure overexposed"));
        let blue = line(&measure(&Image::new(64, 48, [100, 130, 200])));
        assert!(
            blue.contains("color a blue cast") && blue.contains("noise clean"),
            "{blue}"
        );
        let natural = line(&measure(&Image::new(64, 48, [180, 175, 170])));
        assert!(natural.contains("exposure fine"), "{natural}");
    }
}

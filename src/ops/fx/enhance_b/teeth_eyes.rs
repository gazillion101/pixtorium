//! Enhancement → Whiten teeth, Brighten eyes (UX-301).
//!
//! Small portrait retouches that work where the person selected them (the
//! selection is the caller's: these work on the rectangle and the result is
//! blended by it). Both work in OKLab, where lightness and yellowness are
//! separate: teeth lose their yellow and gain lightness, the whites of eyes
//! gain lightness and lose a little color, and what is not like a tooth or
//! an eye white (red lips and gums, the dark of a pupil or a gap between
//! teeth) is spared by weights that fall to 0 there.

use crate::core::{Image, Rect};
use crate::ops::develop::color::{fit_gamut, linear_to_srgb, oklab, srgb_to_linear};
use crate::ops::develop::color::{par_each, par_fill};

fn to_lab(p: [u8; 3]) -> [f32; 3] {
    oklab([
        srgb_to_linear(p[0] as f32 / 255.0),
        srgb_to_linear(p[1] as f32 / 255.0),
        srgb_to_linear(p[2] as f32 / 255.0),
    ])
}

fn from_lab(lab: [f32; 3]) -> [u8; 3] {
    let c = fit_gamut(lab);
    [0, 1, 2].map(|i| (linear_to_srgb(c[i].clamp(0.0, 1.0)) * 255.0).round() as u8)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Teeth: `whiten` (0..100) pulls the yellow out, `brighten` (0..100)
/// lifts the lightness.
pub fn whiten_teeth(src: &Image, roi: Rect, whiten: i32, brighten: i32) -> Image {
    let mut out = src.clone();
    let (k, up) = (
        whiten.clamp(0, 100) as f32 / 100.0,
        brighten.clamp(0, 100) as f32 / 100.0,
    );
    let area = Rect {
        x: roi.x,
        y: roi.y,
        w: (roi.x + roi.w).min(src.w).saturating_sub(roi.x),
        h: (roi.y + roi.h).min(src.h).saturating_sub(roi.y),
    };
    par_fill(&mut out, area, |x, y| {
        let (x, y) = (roi.x + x, roi.y + y);
        {
            let mut lab = to_lab(src.get(x, y));
            let chroma = lab[1].hypot(lab[2]);
            // Teeth are pale and not very colorful; lips and gums are
            // colorful, a gap between teeth is dark.
            let w = (1.0 - smooth(0.08, 0.16, chroma)) * smooth(0.35, 0.6, lab[0]);
            if w <= 0.0 {
                return None;
            }
            lab[2] -= lab[2].max(0.0) * k * 0.85 * w;
            lab[1] *= 1.0 - 0.3 * k * w;
            lab[0] += (1.0 - lab[0]) * up * 0.35 * w;
            Some(from_lab(lab))
        }
    });
    out
}

/// Eyes: `brighten` (0..100) lightens the whites and takes a little color
/// out of them, `detail` (0..100) adds local contrast to the iris and lashes.
pub fn brighten_eyes(src: &Image, roi: Rect, brighten: i32, detail: i32) -> Image {
    let mut out = src.clone();
    let (up, det) = (
        brighten.clamp(0, 100) as f32 / 100.0,
        detail.clamp(0, 100) as f32 / 100.0,
    );
    let x1 = (roi.x + roi.w).min(src.w);
    let y1 = (roi.y + roi.h).min(src.h);
    if x1 <= roi.x || y1 <= roi.y {
        return out;
    }
    let (w, h) = (x1 - roi.x, y1 - roi.y);
    let mut lab = vec![[0f32; 3]; w * h];
    par_each(&mut lab, |i, v| {
        *v = to_lab(src.get(roi.x + i % w, roi.y + i / w));
    });
    // The lightness around each pixel (a 5 × 5 box), before anything changes.
    let before: Vec<f32> = lab.iter().map(|l| l[0]).collect();
    let around = |x: usize, y: usize| -> f32 {
        let (mut sum, mut n) = (0.0, 0.0);
        for yy in y.saturating_sub(2)..=(y + 2).min(h - 1) {
            for xx in x.saturating_sub(2)..=(x + 2).min(w - 1) {
                sum += before[yy * w + xx];
                n += 1.0;
            }
        }
        sum / n
    };
    par_fill(
        &mut out,
        Rect {
            x: roi.x,
            y: roi.y,
            w,
            h,
        },
        |x, y| {
            {
                let i = y * w + x;
                let l = lab[i];
                // The whites are light; the pupil and lashes are dark.
                let white = smooth(0.4, 0.8, l[0]);
                let mut v = l;
                v[0] += (1.0 - l[0]) * 0.45 * up * white;
                v[1] *= 1.0 - 0.35 * up * white;
                v[2] *= 1.0 - 0.35 * up * white;
                // Local contrast, strongest on the darker parts.
                v[0] += (before[i] - around(x, y)) * 1.4 * det * (1.0 - 0.5 * white);
                Some(from_lab(v))
            }
        },
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(c: [u8; 3]) -> Image {
        Image::new(12, 12, c)
    }

    fn yellowness(p: [u8; 3]) -> f32 {
        to_lab(p)[2]
    }

    #[test]
    fn teeth_lose_their_yellow_and_lips_do_not() {
        let tooth = [226, 204, 150];
        let lip = [196, 70, 84];
        for (c, sparing) in [(tooth, false), (lip, true)] {
            let src = flat(c);
            let out = whiten_teeth(&src, src.rect(), 100, 50);
            let (a, b) = (to_lab(c), to_lab(out.get(5, 5)));
            if sparing {
                let moved: i32 = (0..3)
                    .map(|i| (c[i] as i32 - out.get(5, 5)[i] as i32).abs())
                    .sum();
                assert!(
                    moved <= 12,
                    "lips are left alone: {:?} -> {:?}",
                    c,
                    out.get(5, 5)
                );
            } else {
                assert!(b[2] < a[2] * 0.5, "yellow {} -> {}", a[2], b[2]);
                assert!(b[0] > a[0], "and lighter");
            }
        }
        // Nothing asked, nothing done; outside the rectangle, untouched.
        let src = flat(tooth);
        assert_eq!(whiten_teeth(&src, src.rect(), 0, 0), src);
        let part = whiten_teeth(
            &src,
            Rect {
                x: 0,
                y: 0,
                w: 6,
                h: 12,
            },
            100,
            100,
        );
        assert_eq!(part.get(11, 5), tooth);
        assert!(yellowness(part.get(2, 5)) < yellowness(tooth));
    }

    #[test]
    fn eyes_brighten_the_whites_and_keep_the_dark() {
        let white = [176, 176, 176];
        let dark = [24, 20, 18];
        let src = flat(white);
        let out = brighten_eyes(&src, src.rect(), 100, 0);
        assert!(out.get(5, 5)[0] > white[0] + 15, "{:?}", out.get(5, 5));
        let src = flat(dark);
        let out = brighten_eyes(&src, src.rect(), 100, 0);
        let moved: i32 = (0..3)
            .map(|i| (dark[i] as i32 - out.get(5, 5)[i] as i32).abs())
            .sum();
        assert!(moved <= 6, "a pupil stays dark: {:?}", out.get(5, 5));
        // Detail sharpens an edge: the light side gets lighter, the dark darker.
        let mut edge = flat([90, 90, 90]);
        for y in 0..12 {
            for x in 6..12 {
                edge.set(x, y, [150, 150, 150]);
            }
        }
        let out = brighten_eyes(&edge, edge.rect(), 0, 100);
        assert!(out.get(5, 6)[0] < 90, "darker beside the edge");
        assert!(out.get(6, 6)[0] > 150, "lighter beside the edge");
        assert_eq!(brighten_eyes(&edge, edge.rect(), 0, 0), edge);
    }
}

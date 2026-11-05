//! Effects › Retro & glitch (UX-356): Solarize, Kaleidoscope, Glitch (with
//! RGB split) and Pixel sort.
//!
//! - Solarize: tones above a threshold fold back down, as when a print is
//!   exposed to light during development.
//! - Kaleidoscope: a wedge of the picture mirrored round a center.
//! - Glitch: the color channels pulled apart (RGB split) and, in glitch
//!   mode, bands of the picture shoved sideways, as a broken signal does.
//! - Pixel sort: runs of pixels in a brightness range sorted by brightness,
//!   along rows or columns, so they stream.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::{prepared, rows};

/// The planes (red, green, blue, 0..1) of colors.
fn planes(c: &[[f32; 3]]) -> [Vec<f32>; 3] {
    [0, 1, 2].map(|k| c.iter().map(|q| q[k]).collect())
}

/// The value of a plane at a point (bilinear, edges held).
pub(crate) fn bilinear(v: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let (x, y) = (
        (x - 0.5).clamp(0.0, w as f32 - 1.0),
        (y - 0.5).clamp(0.0, h as f32 - 1.0),
    );
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    let top = v[y0 * w + x0] * (1.0 - tx) + v[y0 * w + x1] * tx;
    let bottom = v[y1 * w + x0] * (1.0 - tx) + v[y1 * w + x1] * tx;
    top * (1.0 - ty) + bottom * ty
}

/// Writes colors (0..1) of an area back into `out`.
fn put(out: &mut Image, roi: Rect, w: usize, pixels: &[[f32; 3]]) {
    for (i, p) in pixels.iter().enumerate() {
        out.set(
            roi.x + i % w,
            roi.y + i / w,
            p.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8),
        );
    }
}

/// A small seeded generator.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// 0..1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// Solarize's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SolarizeParams {
    /// Tones above this fold back, percent.
    pub threshold: u32,
    /// How much of the effect, percent.
    pub strength: u32,
}

impl Default for SolarizeParams {
    fn default() -> Self {
        SolarizeParams {
            threshold: 50,
            strength: 100,
        }
    }
}

/// Solarizes `roi` of `src`; pixels outside are unchanged.
pub fn solarize(src: &Image, roi: Rect, p: &SolarizeParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, _h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let t = p.threshold.clamp(1, 99) as f32 / 100.0;
    let k = p.strength.min(100) as f32 / 100.0;
    let pixels: Vec<[f32; 3]> = c
        .iter()
        .map(|q| {
            q.map(|v| {
                let folded = if v <= t { v } else { (2.0 * t - v).max(0.0) };
                v + (folded - v) * k
            })
        })
        .collect();
    put(&mut out, roi, w, &pixels);
    out
}

/// Kaleidoscope's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct KaleidoParams {
    /// How many wedges the circle is cut into.
    pub segments: u32,
    /// The turn of the pattern, degrees.
    pub angle: i32,
    /// The center, percent of the area's width and height.
    pub center_x: u32,
    pub center_y: u32,
    /// How much of the picture the wedge shows: 100 is as it is, more
    /// shows less of it, larger.
    pub zoom: u32,
}

impl Default for KaleidoParams {
    fn default() -> Self {
        KaleidoParams {
            segments: 6,
            angle: 0,
            center_x: 50,
            center_y: 50,
            zoom: 100,
        }
    }
}

/// Makes a kaleidoscope of `roi` of `src`; pixels outside are unchanged.
pub fn kaleidoscope(src: &Image, roi: Rect, p: &KaleidoParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let pl = planes(&c);
    let n = p.segments.clamp(2, 48) as f32;
    let seg = std::f32::consts::TAU / n;
    let turn = (p.angle as f32).to_radians();
    let (cx, cy) = (
        p.center_x.min(100) as f32 / 100.0 * w as f32,
        p.center_y.min(100) as f32 / 100.0 * h as f32,
    );
    let scale = 100.0 / p.zoom.clamp(10, 800) as f32;
    let pixels = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let r = (dx * dx + dy * dy).sqrt();
                let theta = dy.atan2(dx) - turn;
                // Into the first wedge, mirrored at its middle.
                let mut phi = theta.rem_euclid(seg);
                if phi > seg / 2.0 {
                    phi = seg - phi;
                }
                let phi = phi + turn;
                let (sx, sy) = (cx + phi.cos() * r * scale, cy + phi.sin() * r * scale);
                [0, 1, 2].map(|k| bilinear(&pl[k], w, h, sx, sy))
            })
            .collect()
    });
    put(&mut out, roi, w, &pixels);
    out
}

/// What a glitch does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlitchMode {
    /// Only the channels pulled apart.
    RgbSplit,
    /// Channels pulled apart, and bands shoved sideways.
    Glitch,
}

/// Glitch's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct GlitchParams {
    pub mode: GlitchMode,
    /// How far the red and blue channels are pulled apart, pixels.
    pub shift: u32,
    /// The direction they are pulled in, degrees from horizontal.
    pub angle: i32,
    /// How many bands are shoved (glitch).
    pub bands: u32,
    /// How far the bands go, percent of the width (glitch).
    pub amount: u32,
    pub seed: u32,
}

impl Default for GlitchParams {
    fn default() -> Self {
        GlitchParams {
            mode: GlitchMode::Glitch,
            shift: 8,
            angle: 0,
            bands: 14,
            amount: 40,
            seed: 1,
        }
    }
}

/// Glitches `roi` of `src`; pixels outside are unchanged.
pub fn glitch(src: &Image, roi: Rect, p: &GlitchParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let pl = planes(&c);
    // Each band: its rows, and how far it is shoved.
    let mut rng = Rng(p.seed.wrapping_mul(2_654_435_761).max(1));
    let mut shove = vec![0.0f32; h];
    if p.mode == GlitchMode::Glitch {
        for _ in 0..p.bands.min(200) {
            let top = (rng.unit() * h as f32) as usize;
            let height = ((0.005 + 0.07 * rng.unit()) * h as f32).max(1.0) as usize;
            let by = (rng.unit() * 2.0 - 1.0) * p.amount.min(100) as f32 / 100.0 * w as f32 * 0.25;
            for row in shove.iter_mut().skip(top).take(height) {
                *row += by;
            }
        }
    }
    let (s, co) = (p.angle as f32).to_radians().sin_cos();
    let d = p.shift as f32;
    let pixels = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (px, py) = (x as f32 + 0.5 - shove[y], y as f32 + 0.5);
                // A band that is shoved is also pulled apart more.
                let extra = if shove[y] != 0.0 {
                    1.0 + shove[y].abs() / w as f32 * 4.0
                } else {
                    1.0
                };
                let (ox, oy) = (d * co * extra, d * s * extra);
                [
                    bilinear(&pl[0], w, h, px - ox, py - oy),
                    bilinear(&pl[1], w, h, px, py),
                    bilinear(&pl[2], w, h, px + ox, py + oy),
                ]
            })
            .collect()
    });
    put(&mut out, roi, w, &pixels);
    out
}

/// Which way pixels are sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDirection {
    Horizontal,
    Vertical,
}

/// Pixel sort's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SortParams {
    pub direction: SortDirection,
    /// Only pixels with a brightness between these (percent) are sorted.
    pub low: u32,
    pub high: u32,
    /// Light ones first.
    pub light_first: bool,
}

impl Default for SortParams {
    fn default() -> Self {
        SortParams {
            direction: SortDirection::Horizontal,
            low: 20,
            high: 92,
            light_first: false,
        }
    }
}

fn lightness(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

/// Sorts the runs of `roi` of `src` whose brightness is in range; pixels
/// outside the area are unchanged.
pub fn pixel_sort(src: &Image, roi: Rect, p: &SortParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let (lo, hi) = (
        p.low.min(100) as f32 / 100.0,
        p.high.min(100) as f32 / 100.0,
    );
    let mut result = c.clone();
    // A line is a row or a column: the indices of its pixels, in order.
    let (lines, length) = match p.direction {
        SortDirection::Horizontal => (h, w),
        SortDirection::Vertical => (w, h),
    };
    let index = |line: usize, i: usize| match p.direction {
        SortDirection::Horizontal => line * w + i,
        SortDirection::Vertical => i * w + line,
    };
    for line in 0..lines {
        let mut i = 0;
        while i < length {
            let l = lightness(c[index(line, i)]);
            if l < lo || l > hi {
                i += 1;
                continue;
            }
            let start = i;
            while i < length {
                let l = lightness(c[index(line, i)]);
                if l < lo || l > hi {
                    break;
                }
                i += 1;
            }
            let mut run: Vec<[f32; 3]> = (start..i).map(|k| c[index(line, k)]).collect();
            run.sort_by(|a, b| {
                lightness(*a)
                    .partial_cmp(&lightness(*b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            if p.light_first {
                run.reverse();
            }
            for (k, px) in run.into_iter().enumerate() {
                result[index(line, start + k)] = px;
            }
        }
    }
    put(&mut out, roi, w, &result);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let v = (x * 255 / (w - 1)) as u8;
                img.set(x, y, [v, v, v]);
            }
        }
        img
    }

    /// Tones above the threshold fold back; those below stay.
    #[test]
    fn solarize_folds_the_light_tones() {
        let img = ramp(101, 4);
        let out = solarize(&img, img.rect(), &SolarizeParams::default());
        // 30 % stays, 80 % becomes 20 %.
        assert!((out.get(30, 0)[0] as i32 - img.get(30, 0)[0] as i32).abs() <= 1);
        assert!(
            (out.get(80, 0)[0] as i32 - (255 - img.get(80, 0)[0] as i32)).abs() <= 2,
            "{:?}",
            out.get(80, 0)
        );
        // No effect with no strength.
        let none = solarize(
            &img,
            img.rect(),
            &SolarizeParams {
                strength: 0,
                ..Default::default()
            },
        );
        assert_eq!(none, img);
    }

    /// A kaleidoscope is mirror symmetric about the axis of its wedges.
    #[test]
    fn kaleidoscope_is_symmetric() {
        let mut img = Image::new(81, 81, [0, 0, 0]);
        for y in 0..81 {
            for x in 0..81 {
                img.set(x, y, [(x * 3) as u8, (y * 3) as u8, ((x + y) * 2) as u8]);
            }
        }
        let out = kaleidoscope(
            &img,
            img.rect(),
            &KaleidoParams {
                segments: 4,
                center_x: 50,
                center_y: 50,
                ..Default::default()
            },
        );
        // About the horizontal axis through the center (y = 40.5): the pixel
        // above and the one below match.
        for (x, dy) in [(10usize, 5usize), (60, 12), (25, 30)] {
            let a = out.get(x, 40 - dy);
            let b = out.get(x, 40 + dy + 1);
            for k in 0..3 {
                assert!(
                    (a[k] as i32 - b[k] as i32).abs() <= 6,
                    "({x}, {dy}) {a:?} {b:?}"
                );
            }
        }
        // The area limits the work.
        let roi = Rect {
            x: 10,
            y: 10,
            w: 40,
            h: 40,
        };
        let o = kaleidoscope(&img, roi, &KaleidoParams::default());
        assert_eq!(o.get(2, 2), img.get(2, 2));
    }

    /// RGB split pulls red and blue apart along the angle; green stays.
    #[test]
    fn rgb_split_pulls_the_channels_apart() {
        let mut img = Image::new(60, 20, [0, 0, 0]);
        for y in 0..20 {
            for x in 28..32 {
                img.set(x, y, [255, 255, 255]);
            }
        }
        let p = GlitchParams {
            mode: GlitchMode::RgbSplit,
            shift: 6,
            angle: 0,
            ..Default::default()
        };
        let out = glitch(&img, img.rect(), &p);
        // The red channel is shifted one way, the blue the other.
        let col = |x: usize| out.get(x, 10);
        assert!(
            col(36)[0] > 200 && col(36)[2] < 30,
            "red reaches right: {:?}",
            col(36)
        );
        assert!(
            col(24)[2] > 200 && col(24)[0] < 30,
            "blue reaches left: {:?}",
            col(24)
        );
        assert!(col(30)[1] > 200, "green stays");
        // No shift, no bands: nothing changes.
        let same = glitch(
            &img,
            img.rect(),
            &GlitchParams {
                mode: GlitchMode::RgbSplit,
                shift: 0,
                ..Default::default()
            },
        );
        assert_eq!(same, img);
    }

    /// Glitch shoves bands by the seed and it is repeatable.
    #[test]
    fn glitch_bands_follow_the_seed() {
        let img = ramp(80, 60);
        let p = GlitchParams {
            shift: 0,
            bands: 10,
            amount: 60,
            ..Default::default()
        };
        let a = glitch(&img, img.rect(), &p);
        assert_eq!(a, glitch(&img, img.rect(), &p));
        assert_ne!(a, img, "some bands move");
        assert_ne!(
            a,
            glitch(
                &img,
                img.rect(),
                &GlitchParams {
                    seed: 7,
                    ..p.clone()
                }
            )
        );
        // A row that moved is a shifted copy of the ramp: some rows differ.
        let moved = (0..60).filter(|&y| a.get(30, y) != img.get(30, y)).count();
        assert!(moved > 0 && moved < 60, "{moved}");
    }

    /// Runs in the range are sorted; pixels out of it stay where they are.
    #[test]
    fn pixel_sort_sorts_the_runs_in_range() {
        let mut img = Image::new(12, 3, [0, 0, 0]);
        // Dark (out of range), a shuffled run in range, light (out of range).
        let row = [5u8, 200, 90, 160, 120, 140, 250, 252];
        for y in 0..3 {
            for (x, v) in row.iter().enumerate() {
                img.set(x, y, [*v, *v, *v]);
            }
        }
        let p = SortParams {
            low: 30,
            high: 70,
            ..Default::default()
        };
        let out = pixel_sort(&img, img.rect(), &p);
        let got: Vec<u8> = (0..8).map(|x| out.get(x, 1)[0]).collect();
        // 90, 160, 120, 140 are 35 %, 63 %, 47 %, 55 %: sorted dark first.
        assert_eq!(got, vec![5, 200, 90, 120, 140, 160, 250, 252], "{got:?}");
        let light = pixel_sort(
            &img,
            img.rect(),
            &SortParams {
                light_first: true,
                ..p.clone()
            },
        );
        let got: Vec<u8> = (0..8).map(|x| light.get(x, 1)[0]).collect();
        assert_eq!(got, vec![5, 200, 160, 140, 120, 90, 250, 252]);
    }

    /// Vertical sorting works down the columns.
    #[test]
    fn pixel_sort_can_sort_down_columns() {
        let mut img = Image::new(3, 8, [0, 0, 0]);
        let col = [150u8, 100, 130, 110, 140, 120, 160, 105];
        for x in 0..3 {
            for (y, v) in col.iter().enumerate() {
                img.set(x, y, [*v, *v, *v]);
            }
        }
        let out = pixel_sort(
            &img,
            img.rect(),
            &SortParams {
                direction: SortDirection::Vertical,
                low: 30,
                high: 80,
                ..Default::default()
            },
        );
        let got: Vec<u8> = (0..8).map(|y| out.get(1, y)[0]).collect();
        let mut want = col.to_vec();
        want.sort();
        assert_eq!(got, want);
    }
}

//! Smart tune: a
//! one-step correction chosen by the kind of picture. A point operation:
//! three 256-entry tables, one per channel, built once (from the area's
//! histograms for the three automatic types, fixed curves for the seven
//! scenes) and applied to every pixel of the area.
//!
//! Integer arithmetic (C division truncates toward zero), and a fixed
//! floating-point order for Auto colors. A channel with one value only (a
//! flat area) stays as it is, so a uniform picture is left unchanged;
//! Auto colors leaves a channel with no spread as it is and balances the
//! others (no division by zero); the type is always one of the ten.

use crate::core::{Image, Rect};

/// The ten types, in list order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    AutoLevels,
    AutoColors,
    AutoContrast,
    LightShadow,
    InsideFlash,
    InsideRoom,
    HeavyShadow,
    DaylightBright,
    Faded,
    DaylightCloudy,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::AutoLevels,
        Kind::AutoColors,
        Kind::AutoContrast,
        Kind::LightShadow,
        Kind::InsideFlash,
        Kind::InsideRoom,
        Kind::HeavyShadow,
        Kind::DaylightBright,
        Kind::Faded,
        Kind::DaylightCloudy,
    ];

    /// The control points of a scene's curve, at 0, 64, 128, 192 and 256.
    fn points(self) -> Option<[i32; 5]> {
        Some(match self {
            Kind::LightShadow => [0, 72, 140, 196, 255],
            Kind::InsideFlash => [0, 49, 99, 161, 255],
            Kind::InsideRoom => [15, 77, 145, 212, 257],
            Kind::HeavyShadow => [21, 94, 162, 214, 272],
            Kind::DaylightBright => [5, 54, 116, 191, 272],
            Kind::Faded => [5, 42, 99, 176, 272],
            Kind::DaylightCloudy => [22, 103, 180, 241, 300],
            _ => return None,
        })
    }
}

type Table = [u8; 256];

fn identity() -> Table {
    std::array::from_fn(|i| i as u8)
}

fn clamp255(v: i64) -> u8 {
    v.clamp(0, 255) as u8
}

/// A scene's curve: straight segments between the control points, the
/// remainder truncated toward zero (so values round toward the next point).
fn curve(p: [i32; 5]) -> Table {
    std::array::from_fn(|i| {
        let k = i / 64;
        let (a, b) = (p[k] as i64, p[k + 1] as i64);
        clamp255(b + ((a - b) * (64 * (k as i64 + 1) - i as i64)) / 64)
    })
}

/// `255 · (i − low) / (high − low)` for every i, clamped.
fn stretch(low: i64, high: i64) -> Table {
    std::array::from_fn(|i| clamp255((255 * (i as i64 - low)) / (high - low)))
}

/// The area's histograms, one per channel.
fn histograms(src: &Image, roi: Rect) -> ([[f64; 256]; 3], usize) {
    let mut h = [[0.0; 256]; 3];
    for y in roi.y..roi.y + roi.h {
        for p in &src.row(y)[roi.x..roi.x + roi.w] {
            for c in 0..3 {
                h[c][p[c] as usize] += 1.0;
            }
        }
    }
    (h, roi.w * roi.h)
}

/// Each channel's darkest and brightest values once 0.5 % of the pixels
/// are set aside at each end (the first value where the running count
/// passes that share).
fn clip_points(h: &[[f64; 256]; 3], n: usize) -> ([i64; 3], [i64; 3]) {
    let t = n as f64 * 0.005;
    let (mut low, mut high) = ([0i64; 3], [0i64; 3]);
    for c in 0..3 {
        let mut s = 0.0;
        for v in 0..256 {
            s += h[c][v];
            if s > t {
                low[c] = v as i64;
                break;
            }
        }
        s = 0.0;
        for k in 0..256 {
            s += h[c][255 - k];
            if s > t {
                high[c] = 255 - k as i64;
                break;
            }
        }
    }
    (low, high)
}

/// The clip points after the flat-channel guard (a flat channel's high is
/// one above its low), whether each channel was flat, and their averages
/// (Auto contrast's single stretch).
struct Points {
    low: [i64; 3],
    high: [i64; 3],
    flat: [bool; 3],
    avg_low: i64,
    avg_high: i64,
}

fn points(h: &[[f64; 256]; 3], n: usize) -> Points {
    let (low, mut high) = clip_points(h, n);
    let mut flat = [false; 3];
    for c in 0..3 {
        if low[c] == high[c] {
            flat[c] = true;
            high[c] += 1;
        }
    }
    let avg_low = low.iter().sum::<i64>() / 3;
    let mut avg_high = high.iter().sum::<i64>() / 3;
    if avg_low == avg_high {
        avg_high += 1;
    }
    Points {
        low,
        high,
        flat,
        avg_low,
        avg_high,
    }
}

/// Auto colors: each channel's mean and spread brought to the three's
/// common ones (pulled toward the ends by how far the spreads differ),
/// the ends rescaled to 0..255, then widened by Auto contrast's margins.
fn auto_colors(h: &[[f64; 256]; 3], n: usize, pts: &Points) -> [Table; 3] {
    let inv_n = 1.0 / n as f64;
    let mut mean = [0.0f64; 3];
    let mut sd = [0.0f64; 3];
    for c in 0..3 {
        let mut s = 0.0;
        for i in 0..256 {
            s += i as f64 * h[c][i];
        }
        mean[c] = inv_n * s;
        let mut var = 0.0;
        for i in 0..256 {
            let d = i as f64 - mean[c];
            var += inv_n * h[c][i] * d * d;
        }
        sd[c] = var.sqrt();
    }
    // A channel with no spread is left as it is, and the others are
    // balanced among themselves (no division by zero).
    let live: Vec<usize> = (0..3).filter(|&c| sd[c] > 0.0).collect();
    if live.is_empty() {
        return [identity(), identity(), identity()];
    }
    let third = 1.0 / live.len() as f64;
    let m = live.iter().rev().map(|&c| mean[c]).sum::<f64>() * third;
    let s = live.iter().rev().map(|&c| sd[c]).sum::<f64>() * third;
    let inv_s = 1.0 / s;
    let mut rmax = 0.0f64;
    for &c in &live {
        let mut r = inv_s * sd[c];
        if r < 1.0 {
            r = 1.0 / r;
        }
        rmax = rmax.max(r);
    }
    let k = 1.0 / (rmax * rmax);
    let (mut lo, mut hi) = ([0.0f64; 3], [0.0f64; 3]);
    for &c in &live {
        let inv_sd = 1.0 / sd[c];
        lo[c] = ((-mean[c]) * inv_sd * s + m) * k;
        hi[c] = 255.0 - (255.0 - ((255.0 - mean[c]) * inv_sd * s + m)) * k;
    }
    let dmin = live.iter().map(|&c| lo[c]).fold(f64::INFINITY, f64::min);
    let dmax = live
        .iter()
        .map(|&c| hi[c])
        .fold(f64::NEG_INFINITY, f64::max);
    let q = 1.0 / (dmax - dmin);
    let d = pts.avg_high - pts.avg_low;
    let off_low = (pts.avg_low * 255) / d;
    let off_high = ((255 - pts.avg_high) * 255) / d;
    let mut out = [identity(), identity(), identity()];
    for &c in &live {
        let l = (lo[c] - dmin) * q * 255.0 - off_low as f64;
        let hh = (hi[c] - dmin) * q * 255.0 + off_high as f64;
        let w = hh - l;
        out[c] = std::array::from_fn(|i| {
            let v = (w * i as f64) * (1.0 / 255.0) + l;
            clamp255(v.trunc() as i64)
        });
    }
    out
}

/// The three tables for `kind` from the area's pixels.
pub fn tables(src: &Image, roi: Rect, kind: Kind) -> [Table; 3] {
    if let Some(p) = kind.points() {
        let t = curve(p);
        return [t, t, t];
    }
    if roi.w == 0 || roi.h == 0 {
        return [identity(), identity(), identity()];
    }
    let (h, n) = histograms(src, roi);
    let pts = points(&h, n);
    match kind {
        Kind::AutoLevels => std::array::from_fn(|c| {
            if pts.flat[c] {
                identity()
            } else {
                stretch(pts.low[c], pts.high[c])
            }
        }),
        Kind::AutoContrast => {
            let t = if pts.flat.iter().all(|&f| f) {
                identity()
            } else {
                stretch(pts.avg_low, pts.avg_high)
            };
            [t, t, t]
        }
        _ => auto_colors(&h, n, &pts),
    }
}

/// The picture with the area tuned as `kind` says.
pub fn smart_tune(src: &Image, roi: Rect, kind: Kind) -> Image {
    let t = tables(src, roi, kind);
    let mut out = src.clone();
    for y in roi.y..roi.y + roi.h {
        for p in &mut out.row_mut(y)[roi.x..roi.x + roi.w] {
            *p = [
                t[0][p[0] as usize],
                t[1][p[1] as usize],
                t[2][p[2] as usize],
            ];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(px: [[u8; 3]; 4]) -> Image {
        let mut img = Image::new(2, 2, [0; 3]);
        img.px.copy_from_slice(&px);
        img
    }

    fn tuned(px: [[u8; 3]; 4], kind: Kind) -> Vec<[u8; 3]> {
        let src = picture(px);
        smart_tune(&src, src.rect(), kind).px
    }

    /// The spec's first worked example, all ten types.
    #[test]
    fn the_ten_types_on_a_small_picture() {
        let a = [[10, 20, 30], [50, 60, 70], [100, 110, 120], [200, 210, 220]];
        let want: [(Kind, [[u8; 3]; 4]); 10] = [
            (
                Kind::AutoLevels,
                [[0, 0, 0], [53, 53, 53], [120, 120, 120], [255, 255, 255]],
            ),
            (
                Kind::AutoContrast,
                [[0, 0, 13], [40, 53, 67], [107, 120, 134], [241, 255, 255]],
            ),
            (
                Kind::AutoColors,
                [[5, 8, 11], [55, 59, 62], [118, 122, 125], [245, 248, 252]],
            ),
            (
                Kind::LightShadow,
                [[12, 23, 34], [57, 68, 79], [111, 121, 132], [204, 213, 222]],
            ),
            (
                Kind::InsideFlash,
                [[8, 16, 23], [39, 46, 54], [78, 85, 93], [173, 188, 203]],
            ),
            (
                Kind::InsideRoom,
                [[25, 35, 45], [64, 74, 84], [116, 126, 137], [218, 225, 232]],
            ),
            (
                Kind::HeavyShadow,
                [
                    [33, 44, 56],
                    [79, 90, 101],
                    [133, 143, 154],
                    [222, 231, 240],
                ],
            ),
            (
                Kind::DaylightBright,
                [[13, 21, 28], [44, 51, 60], [89, 99, 109], [202, 214, 227]],
            ),
            (
                Kind::Faded,
                [[11, 17, 23], [34, 40, 48], [75, 83, 92], [188, 203, 218]],
            ),
            (
                Kind::DaylightCloudy,
                [
                    [35, 48, 60],
                    [86, 98, 111],
                    [147, 159, 171],
                    [249, 255, 255],
                ],
            ),
        ];
        for (kind, w) in want {
            assert_eq!(tuned(a, kind), w.to_vec(), "{kind:?}");
        }
    }

    /// The spec's third example: a color cast.
    #[test]
    fn a_color_cast_is_corrected() {
        let a = [
            [40, 80, 120],
            [60, 90, 100],
            [80, 100, 140],
            [100, 130, 160],
        ];
        assert_eq!(
            tuned(a, Kind::AutoLevels),
            vec![[0, 0, 85], [85, 51, 0], [170, 102, 170], [255, 255, 255]]
        );
        assert_eq!(
            tuned(a, Kind::AutoContrast),
            vec![[0, 31, 210], [0, 76, 120], [31, 120, 255], [120, 255, 255]]
        );
        assert_eq!(
            tuned(a, Kind::AutoColors),
            vec![[0, 36, 191], [0, 80, 105], [58, 125, 255], [144, 255, 255]]
        );
    }

    /// The scenes' curves at sample points (the spec's table), including
    /// Inside flash's 255 → 254.
    #[test]
    fn the_scene_curves() {
        let at = |k: Kind, i: usize| curve(k.points().unwrap())[i];
        assert_eq!(
            [0, 1, 32, 63, 64, 100, 127, 128, 191, 192, 200, 254, 255]
                .map(|i| at(Kind::LightShadow, i)),
            [0, 2, 36, 71, 72, 111, 139, 140, 196, 196, 204, 254, 255]
        );
        assert_eq!(at(Kind::InsideFlash, 255), 254);
        assert_eq!(
            [0, 1, 32, 63, 64, 100, 127, 128, 191, 192, 200, 254, 255]
                .map(|i| at(Kind::DaylightCloudy, i)),
            [22, 24, 63, 102, 103, 147, 179, 180, 241, 241, 249, 255, 255]
        );
    }

    /// A uniform picture stays as it is (not black), and Auto colors
    /// leaves a flat channel alone.
    #[test]
    fn flat_pictures_and_channels_are_left_alone() {
        let flat = [[128, 128, 128]; 4];
        for kind in [Kind::AutoLevels, Kind::AutoContrast, Kind::AutoColors] {
            assert_eq!(tuned(flat, kind), flat.to_vec(), "{kind:?}");
        }
        // Blue is flat; red and green still stretch.
        let one = [[10, 20, 77], [50, 60, 77], [100, 110, 77], [200, 210, 77]];
        let out = tuned(one, Kind::AutoColors);
        assert!(out.iter().all(|p| p[2] == 77), "{out:?}");
        assert_eq!(
            tuned(one, Kind::AutoLevels)
                .iter()
                .map(|p| p[2])
                .collect::<Vec<_>>(),
            vec![77; 4]
        );
    }

    /// Only the area changes; its statistics are the area's.
    #[test]
    fn only_the_area_is_tuned() {
        let mut src = Image::new(4, 1, [0; 3]);
        src.px
            .copy_from_slice(&[[0, 0, 0], [100, 100, 100], [150, 150, 150], [255, 255, 255]]);
        let out = smart_tune(
            &src,
            Rect {
                x: 1,
                y: 0,
                w: 2,
                h: 1,
            },
            Kind::AutoLevels,
        );
        assert_eq!(
            out.px,
            vec![[0, 0, 0], [0, 0, 0], [255, 255, 255], [255, 255, 255]]
        );
    }
}

//! Layers ▸ Multi Layer: a scene of layers, each an image
//! (optionally with a gray mask image) placed at an offset over the
//! destination and combined with one of seven operations.  The dialog,
//! scene files and the output window are UI; the per-pixel math is here.
//!
//! Compositing: layer 0 is copied (or the background color is used), then
//! every shown layer i >= 1 is applied in order (24-bit or gray, with or
//! without a mask).  Each layer carries its operation, Difference factor,
//! Scale, Offset, Percent, key model, key color, tolerance and position.
//!
//! Operation list order: Blend, Add, Subtract, Combine, Difference,
//! Lighter, Darker; the selected index is the operation code.

use crate::core::{Image, Rect, Rgb};

use crate::ops::fx::texture_fill::util::clamp_u8;

/// Per-row operation, in list order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LayerOp {
    /// 0 "Blend": the layer pixel replaces the destination
    /// (with a mask: mask-weighted blend).
    #[default]
    Blend,
    /// 1 "Add": `(s + d) * 100 / Scale + Offset`.
    Add,
    /// 2 "Subtract": `(d - s) * Scale / 100 + Offset`.
    Subtract,
    /// 3 "Combine": `(s * P + d * (1000 - P)) / 1000`, P = Percent in 0.1 %.
    Combine,
    /// 4 "Difference": `|d - s| * F / 10`, F = factor in 0.1.
    Difference,
    /// 5 "Lighter": take the layer where it is lighter than the destination.
    Lighter,
    /// 6 "Darker": take the layer where it is darker.
    Darker,
}

/// "Transparency" list: how the key color is matched; with a single
/// channel selected the layer itself is used as gray made from that
/// channel (the pixel is overwritten).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum KeyModel {
    /// Euclidean RGB distance `trunc(sqrt(dR²+dG²+dB²))`.
    #[default]
    Rgb,
    Red,
    Green,
    Blue,
    /// `(R+G+B+2)/3` against `(kR+kG+kB)/3`.
    Gray,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerParams {
    pub op: LayerOp,
    /// "Shift X / Y": position of the layer's top-left corner in the
    /// destination (top-down).
    pub offset_x: i64,
    pub offset_y: i64,
    /// "Scale" in percent, default 100: divisor for Add,
    /// multiplier for Subtract.
    pub scale: i32,
    /// "Offset", default 0: added after Add/Subtract.
    pub offset: i32,
    /// Combine proportion in 0.1 % (shown as "Percent"), default 500.
    pub percent: i32,
    /// Difference gain in 0.1, default 10 (= 1.0).
    pub factor: i32,
    /// Transparency color, default black.
    pub key_color: Rgb,
    pub key_model: KeyModel,
    /// "Value": pixels whose key distance is <= this are
    /// transparent.  Default 0, so exact key-color pixels (black by
    /// default) are transparent.
    pub tolerance: i32,
}

impl Default for LayerParams {
    /// New-layer defaults: everything 0 except Difference 10,
    /// Scale 100, Percent 500.
    fn default() -> Self {
        LayerParams {
            op: LayerOp::Blend,
            offset_x: 0,
            offset_y: 0,
            scale: 100,
            offset: 0,
            percent: 500,
            factor: 10,
            key_color: [0, 0, 0],
            key_model: KeyModel::Rgb,
            tolerance: 0,
        }
    }
}

/// The layer pixel as seen through the key model and its distance from the key color.
pub fn key_distance(s: Rgb, key: Rgb, model: KeyModel) -> (Rgb, i32) {
    let d = |a: u8, b: u8| (a as i32 - b as i32).abs();
    match model {
        KeyModel::Rgb => {
            let sq: i32 = (0..3).map(|c| d(s[c], key[c]).pow(2)).sum();
            (s, (sq as f64).sqrt() as i32)
        }
        KeyModel::Red => ([s[0]; 3], d(s[0], key[0])),
        KeyModel::Green => ([s[1]; 3], d(s[1], key[1])),
        KeyModel::Blue => ([s[2]; 3], d(s[2], key[2])),
        KeyModel::Gray => {
            let v = (s[0] as i32 + s[1] as i32 + s[2] as i32 + 2) / 3;
            let k = (key[0] as i32 + key[1] as i32 + key[2] as i32) / 3;
            ([v as u8; 3], (v - k).abs())
        }
    }
}

/// One channel of an operation: `None` = leave the destination as is
/// (Lighter/Darker when the condition fails).  `s` is the layer value
/// already scaled by the source weight.
///
/// A negative Add/Subtract result clamps to 0.
pub fn op_channel(op: LayerOp, d: i32, s: i32, p: &LayerParams) -> Option<i32> {
    let off = p.offset.clamp(-65535, 65535) as i64;
    let (d64, s64) = (d as i64, s as i64);
    let v: i64 = match op {
        LayerOp::Blend => s64,
        LayerOp::Add => (s64 + d64) * 100 / p.scale.clamp(1, 1_000_000) as i64 + off,
        LayerOp::Subtract => (d64 - s64) * p.scale.clamp(-1_000_000, 1_000_000) as i64 / 100 + off,
        LayerOp::Combine => {
            let pc = p.percent.clamp(0, 1000) as i64;
            (s64 * pc + d64 * (1000 - pc)) / 1000
        }
        LayerOp::Difference => (d64 - s64).abs() * p.factor.clamp(0, 1_000_000) as i64 / 10,
        LayerOp::Lighter => {
            if d < s {
                s64
            } else {
                return None;
            }
        }
        LayerOp::Darker => {
            if d > s {
                s64
            } else {
                return None;
            }
        }
    };
    Some(v.clamp(0, 255) as i32)
}

/// Apply one layer to `base`.  Only destination pixels inside `roi` and
/// under the layer are touched.
///
/// * Without a mask: pixels with key distance <= tolerance are skipped;
///   the rest get the full operation result (source weight 256,
///   destination weight 0).
/// * With a mask ("Use mask"; gray image of the layer's size, its red
///   channel is used): no key test; m = 0 skips;
///   `Ws = 256*m/255`, `Wd = 256 - Ws`, the layer value is pre-scaled
///   `s' = s*Ws >> 8`, and `out = (v*Ws + d*Wd) >> 8`.  Blend with the
///   RGB model uses `Ws = m`, `Wd = 256 - trunc(256m/255)`, `out = (d*Wd +
///   s*m) >> 8`, without pre-scaling.
pub fn composite_layer(
    base: &Image,
    roi: Rect,
    layer: &Image,
    mask: Option<&Image>,
    p: &LayerParams,
) -> Image {
    let mut out = base.clone();
    if let Some(m) = mask
        && (m.w != layer.w || m.h != layer.h)
    {
        return out;
    }
    let x_lo = (roi.x as i64).max(p.offset_x).max(0);
    let y_lo = (roi.y as i64).max(p.offset_y).max(0);
    let x_hi = (roi.x.saturating_add(roi.w) as i64)
        .min(base.w as i64)
        .min(p.offset_x.saturating_add(layer.w as i64));
    let y_hi = (roi.y.saturating_add(roi.h) as i64)
        .min(base.h as i64)
        .min(p.offset_y.saturating_add(layer.h as i64));
    for y in y_lo..y_hi.max(y_lo) {
        for x in x_lo..x_hi.max(x_lo) {
            let (lx, ly) = ((x - p.offset_x) as usize, (y - p.offset_y) as usize);
            let (xu, yu) = (x as usize, y as usize);
            let s = layer.get(lx, ly);
            let d = base.get(xu, yu);
            let px = match mask {
                None => {
                    let (s, dist) = key_distance(s, p.key_color, p.key_model);
                    if dist <= p.tolerance {
                        continue;
                    }
                    let mut c = d;
                    for k in 0..3 {
                        if let Some(v) = op_channel(p.op, d[k] as i32, s[k] as i32, p) {
                            c[k] = v as u8;
                        }
                    }
                    c
                }
                Some(m) => {
                    let m = m.get(lx, ly)[0] as i32;
                    if m == 0 {
                        continue;
                    }
                    let (s, _) = key_distance(s, p.key_color, p.key_model);
                    let mut c = d;
                    if p.op == LayerOp::Blend && p.key_model == KeyModel::Rgb {
                        let wd = 256 - 256 * m / 255;
                        for k in 0..3 {
                            c[k] = clamp_u8((d[k] as i32 * wd + s[k] as i32 * m) >> 8);
                        }
                    } else {
                        let ws = (m << 8) / 255;
                        let wd = 256 - ws;
                        for k in 0..3 {
                            let sk = if p.op == LayerOp::Blend {
                                s[k] as i32
                            } else {
                                (s[k] as i32 * ws) >> 8
                            };
                            if let Some(v) = op_channel(p.op, d[k] as i32, sk, p) {
                                c[k] = clamp_u8((v * ws + d[k] as i32 * wd) >> 8);
                            }
                        }
                    }
                    c
                }
            };
            out.set(xu, yu, px);
        }
    }
    out
}

/// Apply a whole scene: layers in order over `base` (layer 0 of the
/// scene), each with its optional mask.
pub fn multi_layer(
    base: &Image,
    roi: Rect,
    layers: &[(Image, Option<Image>, LayerParams)],
) -> Image {
    let mut cur = base.clone();
    for (img, mask, p) in layers {
        cur = composite_layer(&cur, roi, img, mask.as_ref(), p);
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                im.set(x, y, [(x * 40 % 256) as u8, (y * 30 % 256) as u8, 100]);
            }
        }
        im
    }

    #[test]
    fn op_values() {
        let p = LayerParams::default();
        assert_eq!(op_channel(LayerOp::Add, 100, 60, &p), Some(160));
        assert_eq!(
            op_channel(
                LayerOp::Add,
                200,
                100,
                &LayerParams {
                    scale: 200,
                    ..p.clone()
                }
            ),
            Some(150)
        );
        assert_eq!(op_channel(LayerOp::Subtract, 100, 60, &p), Some(40));
        assert_eq!(op_channel(LayerOp::Subtract, 60, 100, &p), Some(0)); // clamped, not wrapped to 255
        assert_eq!(op_channel(LayerOp::Combine, 100, 200, &p), Some(150));
        assert_eq!(op_channel(LayerOp::Difference, 30, 100, &p), Some(70));
        assert_eq!(op_channel(LayerOp::Lighter, 30, 100, &p), Some(100));
        assert_eq!(op_channel(LayerOp::Lighter, 130, 100, &p), None);
        assert_eq!(op_channel(LayerOp::Darker, 130, 100, &p), Some(100));
        assert_eq!(
            op_channel(LayerOp::Add, 1, 1, &LayerParams { scale: 0, ..p }),
            Some(200)
        );
    }

    #[test]
    fn key_models() {
        assert_eq!(
            key_distance([3, 4, 0], [0, 0, 0], KeyModel::Rgb),
            ([3, 4, 0], 5)
        );
        assert_eq!(
            key_distance([10, 20, 30], [0, 0, 0], KeyModel::Green),
            ([20; 3], 20)
        );
        assert_eq!(
            key_distance([10, 20, 31], [3, 3, 3], KeyModel::Gray),
            ([21; 3], 18)
        );
    }

    #[test]
    fn replace_with_black_key_and_offset() {
        let base = Image::new(6, 5, [50, 50, 50]);
        let mut layer = Image::new(3, 2, [200, 10, 10]);
        layer.set(1, 0, [0, 0, 0]); // transparent by default key
        let p = LayerParams {
            offset_x: 2,
            offset_y: 1,
            ..Default::default()
        };
        let out = composite_layer(&base, base.rect(), &layer, None, &p);
        assert_eq!(out.get(2, 1), [200, 10, 10]);
        assert_eq!(out.get(3, 1), [50, 50, 50]); // keyed out
        assert_eq!(out.get(4, 2), [200, 10, 10]);
        assert_eq!(out.get(1, 1), [50, 50, 50]);
        assert_eq!(out.get(2, 3), [50, 50, 50]);
        // ROI clips
        let roi = Rect {
            x: 0,
            y: 0,
            w: 3,
            h: 5,
        };
        let out = composite_layer(&base, roi, &layer, None, &p);
        assert_eq!(out.get(4, 2), [50, 50, 50]);
    }

    #[test]
    fn masked_blend() {
        let base = Image::new(2, 1, [0, 0, 0]);
        let layer = Image::new(2, 1, [255, 255, 255]);
        let mut mask = Image::new(2, 1, [255; 3]);
        mask.set(1, 0, [128; 3]);
        let out = composite_layer(
            &base,
            base.rect(),
            &layer,
            Some(&mask),
            &LayerParams::default(),
        );
        // m=255: Wd = 0, out = 255*255>>8 = 254
        assert_eq!(out.get(0, 0), [254; 3]);
        // m=128: Wd = 256-128 = 128, out = 255*128>>8 = 127
        assert_eq!(out.get(1, 0), [127; 3]);
        let p = LayerParams {
            op: LayerOp::Add,
            ..Default::default()
        };
        let out = composite_layer(&base, base.rect(), &layer, Some(&mask), &p);
        // Ws = 256*128/255 = 128, s' = 127, v = 127, out = 127*128>>8 = 63
        assert_eq!(out.get(1, 0), [63; 3]);
    }

    #[test]
    fn deterministic_and_robust() {
        let base = ramp(9, 7);
        let layer = ramp(5, 4);
        let roi = Rect {
            x: 1,
            y: 1,
            w: 6,
            h: 5,
        };
        for op in [
            LayerOp::Blend,
            LayerOp::Add,
            LayerOp::Subtract,
            LayerOp::Combine,
            LayerOp::Difference,
            LayerOp::Lighter,
            LayerOp::Darker,
        ] {
            for model in [KeyModel::Rgb, KeyModel::Red, KeyModel::Gray] {
                let p = LayerParams {
                    op,
                    key_model: model,
                    offset_x: 2,
                    offset_y: -1,
                    ..Default::default()
                };
                let a = composite_layer(&base, roi, &layer, None, &p);
                assert_eq!(a, composite_layer(&base, roi, &layer, None, &p));
                for y in 0..base.h {
                    for x in 0..base.w {
                        if !roi.contains(x, y) {
                            assert_eq!(a.get(x, y), base.get(x, y));
                        }
                    }
                }
                let _ = composite_layer(&base, roi, &layer, Some(&layer), &p);
            }
        }
        let far = LayerParams {
            offset_x: i64::MAX,
            offset_y: i64::MIN,
            ..Default::default()
        };
        assert_eq!(
            composite_layer(&base, base.rect(), &layer, None, &far),
            base
        );
        let one = Image::new(1, 1, [9; 3]);
        let _ = composite_layer(&one, one.rect(), &ramp(1, 5), None, &LayerParams::default());
        let _ = multi_layer(
            &base,
            base.rect(),
            &[(layer.clone(), None, LayerParams::default())],
        );
    }
}

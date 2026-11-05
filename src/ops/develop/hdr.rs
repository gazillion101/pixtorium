//! HDR (UX-365): Merge to HDR recovers the light of a scene from a bracket of
//! shots (a floating-point picture, brighter than white where the scene is),
//! and Tone map brings such light into the range a screen shows, keeping the
//! detail and squeezing only the large-scale differences of brightness.
//!
//! Both work in linear light through [`Planes`], so on a 32-bit layer they
//! read and write the light itself (L-122).

use super::color::{Planes, decode_lut};
use super::guided::box_mean;
use crate::core::{Image, Rect};

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn encode(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// A blur of a plane by three box passes.
fn blur3(p: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let r = r.max(1);
    let a = box_mean(p, w, h, r);
    let a = box_mean(&a, w, h, r);
    box_mean(&a, w, h, r)
}

/// The value below which `share` (0..1) of `v` lies.
fn percentile(v: &[f32], share: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    let k = ((s.len() - 1) as f32 * share).round() as usize;
    *s.select_nth_unstable_by(k, f32::total_cmp).1
}

pub struct ToneMap {
    /// Exposure after mapping, in hundredths of a stop: the brightest parts
    /// end just under white, and this moves them from there.
    pub exposure: i32,
    /// How much the large-scale brightness differences are squeezed, 0..100.
    pub compress: u32,
    /// How much of the fine detail is kept (100: all of it), 0..200.
    pub detail: u32,
    /// How much of the color is kept, 0..200.
    pub saturation: u32,
}

/// `src` tone mapped inside `roi`: the brightest parts end just under white.
pub fn tone_map(src: &Image, roi: Rect, p: &ToneMap) -> Image {
    if roi.is_empty() {
        return src.clone();
    }
    let mut planes = Planes::from_image(src, roi);
    let (w, h) = (planes.w, planes.h);
    let n = w * h;
    let gain = 2.0f32.powf(p.exposure as f32 / 100.0);
    let lum: Vec<f32> = (0..n)
        .map(|i| luma([planes.c[0][i], planes.c[1][i], planes.c[2][i]]))
        .collect();
    let log: Vec<f32> = lum.iter().map(|l| l.max(1e-4).ln()).collect();
    // The large-scale brightness and the detail on top of it.
    let base = blur3(&log, w, h, (w.min(h) / 24).max(2));
    let detail: Vec<f32> = log.iter().zip(&base).map(|(l, b)| l - b).collect();
    let hi = percentile(&base, 0.995);
    // The squeeze: 0 leaves the large-scale differences, 100 squeezes them
    // to a fifth.
    let k = 1.0 - 0.8 * p.compress.min(100) as f32 / 100.0;
    let keep = p.detail.min(200) as f32 / 100.0;
    let sat = p.saturation.min(200) as f32 / 100.0;
    let white = 0.92f32.ln();
    let (c0, c1, c2) = (
        planes.c[0].clone(),
        planes.c[1].clone(),
        planes.c[2].clone(),
    );
    planes.map(|i, _| {
        let out = ((base[i] - hi) * k + detail[i] * keep + white).exp() * gain;
        let l = luma([c0[i], c1[i], c2[i]]).max(1e-4);
        let col = [c0[i], c1[i], c2[i]];
        std::array::from_fn(|j| (out * (col[j] / l).max(0.0).powf(sat)).clamp(0.0, 1.0))
    });
    let mut out = src.clone();
    planes.write(&mut out, roi);
    out
}

/// How much to trust a sample of encoded value `e` (0..1): most in the
/// middle, least at the ends where a shot is black or clipped.
fn trust(e: f32) -> f32 {
    (1.0 - (2.0 * e - 1.0).abs().powi(6)).max(1e-3)
}

/// How many stops brighter `shot` is than the reference, from the pixels
/// both show well (the median of the ratios of their light).
fn stops_apart(reference: &Planes, shot: &Planes) -> f32 {
    let mut ratios = Vec::new();
    for i in (0..reference.len()).step_by(3) {
        let r = luma([reference.c[0][i], reference.c[1][i], reference.c[2][i]]);
        let s = luma([shot.c[0][i], shot.c[1][i], shot.c[2][i]]);
        let (er, es) = (encode(r), encode(s));
        if (0.12..0.88).contains(&er) && (0.12..0.88).contains(&es) && r > 1e-4 {
            ratios.push((s / r).log2());
        }
    }
    if ratios.len() < 8 {
        0.0
    } else {
        percentile(&ratios, 0.5)
    }
}

/// A shot to merge, and its exposure relative to the reference in hundredths
/// of a stop (positive: brighter), or `None` to find it from the pictures.
pub struct Shot<'a> {
    pub img: &'a Image,
    pub stops: Option<i32>,
}

/// The light of `src` and `shots` (all one size) merged inside `roi`; why
/// they cannot be.
pub fn merge_to_hdr(src: &Image, roi: Rect, shots: &[Shot]) -> Result<Image, String> {
    if shots.iter().any(|s| (s.img.w, s.img.h) != (src.w, src.h)) {
        return Err(format!(
            "merge_to_hdr: the shots must have the same size ({}x{}); resize one first",
            src.w, src.h
        ));
    }
    if roi.is_empty() {
        return Ok(src.clone());
    }
    let reference = Planes::from_image(src, roi);
    let n = reference.len();
    // The shots' light. (They are 8-bit pictures: read here, not through
    // `Planes::from_image`, which on a floating-point layer reads its light.)
    let lut = decode_lut();
    let decoded: Vec<Planes> = shots
        .iter()
        .map(|s| {
            let mut c = [vec![0f32; n], vec![0f32; n], vec![0f32; n]];
            for i in 0..n {
                let p = s.img.px[(roi.y + i / roi.w) * s.img.w + roi.x + i % roi.w];
                for (k, plane) in c.iter_mut().enumerate() {
                    plane[i] = lut[p[k] as usize];
                }
            }
            Planes {
                w: roi.w,
                h: roi.h,
                c,
            }
        })
        .collect();
    let apart: Vec<f32> = decoded
        .iter()
        .zip(shots)
        .map(|(d, s)| {
            s.stops
                .map_or_else(|| stops_apart(&reference, d), |v| v as f32 / 100.0)
        })
        .collect();
    let mut merged = Planes {
        w: roi.w,
        h: roi.h,
        c: [vec![0f32; n], vec![0f32; n], vec![0f32; n]],
    };
    for k in 0..3 {
        for i in 0..n {
            // The reference first, then each shot in its light as the
            // reference would have seen it.
            let v = reference.c[k][i];
            let (mut sum, mut total) = (v * trust(encode(v)), trust(encode(v)));
            for (d, st) in decoded.iter().zip(&apart) {
                let l = d.c[k][i];
                let wgt = trust(encode(l));
                sum += l * 2.0f32.powf(-st) * wgt;
                total += wgt;
            }
            merged.c[k][i] = sum / total;
        }
    }
    let mut out = src.clone();
    merged.write(&mut out, roi);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::depth::Light;

    /// A scene of radiance rising from deep shadow to far above white, along
    /// a row, with a little texture.
    fn radiance(x: usize, w: usize) -> f32 {
        let t = x as f32 / (w - 1) as f32;
        0.01 * (800.0f32).powf(t)
    }

    /// The 8-bit shot of the scene at `stops` from the reference.
    fn shot(w: usize, h: usize, stops: f32) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let r = radiance(x, w) * (1.0 + 0.1 * ((y % 4) as f32 - 1.5)) * 2.0f32.powf(stops);
                let v = (encode(r) * 255.0 + 0.5) as u8;
                img.set(x, y, [v; 3]);
            }
        }
        img
    }

    fn whole(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    /// Three shots recover light the middle one clipped, and the stops
    /// between them are found from the pictures themselves.
    #[test]
    fn a_bracket_recovers_light_beyond_white() {
        let (w, h) = (96, 8);
        let (dark, mid, bright) = (shot(w, h, -3.0), shot(w, h, 0.0), shot(w, h, 3.0));
        // The reference clips at the bright end: its light cannot exceed 1.
        let (_, light) = Light::from_samples(
            w,
            h,
            mid.px
                .iter()
                .map(|p| {
                    p.map(|v| {
                        half::f16::from_f32(crate::ops::develop::color::decode_lut()[v as usize])
                    })
                })
                .collect(),
        );
        let mut max_in = 0f32;
        for p in &light.px {
            max_in = max_in.max(p[0].to_f32());
        }
        assert!(max_in <= 1.001);
        // Merge, on light as a 32-bit layer does.
        let input: Vec<[f32; 3]> = light.px.iter().map(|p| p.map(|v| v.to_f32())).collect();
        let (res, written) = crate::ops::develop::color::on_light(w, h, input, || {
            merge_to_hdr(
                &mid,
                whole(&mid),
                &[
                    Shot {
                        img: &dark,
                        stops: None,
                    },
                    Shot {
                        img: &bright,
                        stops: None,
                    },
                ],
            )
        });
        res.unwrap();
        let out = written.expect("it wrote light");
        // The right end of the scene is 8 times white; the merge has it.
        let right = out[w - 1][1];
        let want = radiance(w - 1, w);
        assert!(
            (right / want - 1.0).abs() < 0.25,
            "recovered {right}, scene {want}"
        );
        // The dark end too, where the middle shot is nearly black.
        let left = out[0][1];
        assert!(
            (left / radiance(0, w) - 1.0).abs() < 0.35,
            "recovered {left}, scene {}",
            radiance(0, w)
        );
        // And the middle of the scene is where it was.
        let mid_x = w / 2;
        assert!((out[mid_x][1] / radiance(mid_x, w) - 1.0).abs() < 0.2);
    }

    /// Stated stops are used as given, and the shots must be of one size.
    #[test]
    fn stated_stops_and_sizes() {
        let (w, h) = (64, 6);
        let (mid, bright) = (shot(w, h, 0.0), shot(w, h, 3.0));
        let ok = merge_to_hdr(
            &mid,
            whole(&mid),
            &[Shot {
                img: &bright,
                stops: Some(300),
            }],
        )
        .unwrap();
        let wrong = merge_to_hdr(
            &mid,
            whole(&mid),
            &[Shot {
                img: &bright,
                stops: Some(0),
            }],
        )
        .unwrap();
        assert_ne!(ok, wrong);
        let small = shot(32, 6, 0.0);
        let e = merge_to_hdr(
            &mid,
            whole(&mid),
            &[Shot {
                img: &small,
                stops: None,
            }],
        )
        .unwrap_err();
        assert!(e.contains("same size"), "{e}");
    }

    fn hdr_row(w: usize, h: usize) -> (Image, Light) {
        let px = (0..w * h)
            .map(|i| {
                let x = i % w;
                let big = if x < w / 2 { 0.05 } else { 6.0 };
                let tex = 1.0 + 0.15 * (((i / w) + x) % 2) as f32;
                [half::f16::from_f32(big * tex); 3]
            })
            .collect();
        Light::from_samples(w, h, px)
    }

    fn on_light(img: &Image, light: &Light, p: &ToneMap) -> Vec<[f32; 3]> {
        let input: Vec<[f32; 3]> = light.px.iter().map(|q| q.map(|v| v.to_f32())).collect();
        let (_, written) = crate::ops::develop::color::on_light(img.w, img.h, input, || {
            tone_map(img, whole(img), p)
        });
        written.expect("wrote light")
    }

    fn map(compress: u32, detail: u32) -> ToneMap {
        ToneMap {
            exposure: 0,
            compress,
            detail,
            saturation: 100,
        }
    }

    /// Light far above white is brought under it, the order of brightness
    /// is kept, and the squeeze closes the gap between dark and bright halves.
    #[test]
    fn tone_mapping_brings_light_into_range() {
        let (img, light) = hdr_row(64, 16);
        let out = on_light(&img, &light, &map(100, 100));
        let max = out.iter().map(|p| p[1]).fold(0.0, f32::max);
        assert!(max <= 1.0, "{max}");
        assert!(max > 0.6, "the highlights are not dim: {max}");
        let (dark, bright) = (out[16 * 4 + 10][1], out[16 * 4 + 54][1]);
        assert!(bright > dark, "order kept");
        let before = 6.0 / 0.05;
        assert!(
            bright / dark < before / 3.0,
            "the gap closes: {} vs {before}",
            bright / dark
        );
        // No squeeze leaves the gap far wider.
        let weak = on_light(&img, &light, &map(0, 100));
        assert!(weak[16 * 4 + 54][1] / weak[16 * 4 + 10][1] > bright / dark);
    }

    /// The detail setting sets how much of the fine texture stays.
    #[test]
    fn detail_keeps_the_texture() {
        let (img, light) = hdr_row(64, 16);
        let spread = |o: &[[f32; 3]]| {
            let row = 16 * 4;
            let v: Vec<f32> = (46..62).map(|x| o[row + x][1]).collect();
            v.iter().cloned().fold(0.0, f32::max) - v.iter().cloned().fold(1.0, f32::min)
        };
        let flat = on_light(&img, &light, &map(80, 0));
        let full = on_light(&img, &light, &map(80, 150));
        assert!(
            spread(&full) > spread(&flat) + 0.02,
            "{} {}",
            spread(&full),
            spread(&flat)
        );
    }

    /// Saturation 0 is gray; exposure darkens or brightens first; an 8-bit
    /// picture works too, and the area limits it.
    #[test]
    fn saturation_exposure_8_bit_and_area() {
        let mut img = Image::new(40, 30, [200, 120, 60]);
        let r = whole(&img);
        let gray = tone_map(
            &img,
            r,
            &ToneMap {
                exposure: 0,
                compress: 50,
                detail: 100,
                saturation: 0,
            },
        );
        let px = gray.get(20, 15);
        assert!((px[0] as i32 - px[2] as i32).abs() <= 2, "{px:?}");
        let colored = tone_map(&img, r, &map(50, 100));
        assert!(colored.get(20, 15)[0] > colored.get(20, 15)[2] + 30);
        let dim = tone_map(
            &img,
            r,
            &ToneMap {
                exposure: -200,
                ..map(50, 100)
            },
        );
        assert!(dim.get(20, 15)[1] < colored.get(20, 15)[1]);
        img.set(2, 2, [255, 255, 255]);
        let part = Rect {
            x: 20,
            y: 0,
            w: 20,
            h: 30,
        };
        let half_done = tone_map(&img, part, &map(100, 100));
        assert_eq!(half_done.get(2, 2), img.get(2, 2), "outside the area");
        assert_ne!(half_done.get(30, 15), img.get(30, 15));
    }
    /// Through a document, as an agent or the panel runs them: the layer
    /// becomes 32-bit with light beyond white, Undo takes it all back, and Tone
    /// map then brings the light under white and keeps the layer 32-bit.
    #[test]
    fn merge_then_tone_map_through_a_document() {
        use crate::engine::{Document, catalog::Images};
        use serde_json::{Map, Value, json};
        let (w, h) = (96, 8);
        let (dark, mid, bright) = (shot(w, h, -3.0), shot(w, h, 0.0), shot(w, h, 3.0));
        let mut images = Images::new();
        images.insert("dark".into(), dark);
        images.insert("bright".into(), bright);
        let mut doc = Document::new(mid.clone(), None);
        assert_eq!(doc.stack.bits_mode(), Some(crate::depth::Bits::B8));
        let params: Map<String, Value> = json!({"second": "dark", "third": "bright"})
            .as_object()
            .unwrap()
            .clone();
        doc.apply("merge_to_hdr", &params, &images, Default::default())
            .unwrap();
        assert_eq!(
            doc.stack.bits_mode(),
            Some(crate::depth::Bits::B32),
            "the layer holds light"
        );
        let light = doc.stack.active_layer().light().expect("light");
        let top = light.px.iter().map(|p| p[1].to_f32()).fold(0.0, f32::max);
        assert!(top > 3.0, "light far beyond white: {top}");
        // One step; Undo gives the 8-bit picture back.
        assert_eq!(doc.history.len(), 1);
        doc.undo();
        assert_eq!(doc.stack.bits_mode(), Some(crate::depth::Bits::B8));
        assert_eq!(doc.stack.flattened(), mid);
        doc.redo();
        let params: Map<String, Value> = json!({"compress": 100}).as_object().unwrap().clone();
        doc.apply("tone_map", &params, &Images::new(), Default::default())
            .unwrap();
        assert_eq!(
            doc.stack.bits_mode(),
            Some(crate::depth::Bits::B32),
            "still 32-bit"
        );
        let light = doc.stack.active_layer().light().expect("light");
        let top = light.px.iter().map(|p| p[1].to_f32()).fold(0.0, f32::max);
        assert!(top <= 1.0, "tone mapped into range: {top}");
        // The whole scene shows: the dark end is no longer black.
        let shown = doc.stack.flattened();
        assert!(shown.get(w / 8, 4)[1] > 20 && shown.get(w - 2, 4)[1] > 150);
    }
    /// A merge that is refused (a shot of another size, a missing shot) leaves
    /// the layer 8-bit and the History as it was.
    #[test]
    fn a_refused_merge_changes_nothing() {
        use crate::engine::{Document, catalog::Images};
        use serde_json::{Map, Value, json};
        let mid = shot(64, 6, 0.0);
        let mut images = Images::new();
        images.insert("odd".into(), shot(32, 6, 1.0));
        let mut doc = Document::new(mid.clone(), None);
        let odd: Map<String, Value> = json!({"second": "odd"}).as_object().unwrap().clone();
        let e = doc
            .apply("merge_to_hdr", &odd, &images, Default::default())
            .unwrap_err();
        assert!(e.contains("same size"), "{e}");
        let gone: Map<String, Value> = json!({"second": "gone"}).as_object().unwrap().clone();
        assert!(
            doc.apply("merge_to_hdr", &gone, &images, Default::default())
                .is_err()
        );
        assert_eq!(doc.stack.bits_mode(), Some(crate::depth::Bits::B8));
        assert!(doc.history.is_empty());
        assert_eq!(doc.stack.flattened(), mid);
    }
}

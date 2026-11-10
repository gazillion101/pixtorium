//! Merging several pictures of one scene into one (UX-359): exposure
//! fusion of a bracket (the best exposed parts of each shot, no HDR file
//! needed) and focus stacking (the sharpest parts of each shot).
//!
//! Each shot gets a weight per pixel (how contrasty, colorful and well
//! exposed it is there, or how sharp); the weights are normalized across the
//! shots and the shots are blended level by level of a Laplacian pyramid,
//! so that seams between a shot and the next do not show.

use crate::core::{Image, Rect};

/// A plane of floats.
#[derive(Clone)]
struct Plane {
    w: usize,
    h: usize,
    d: Vec<f32>,
}

impl Plane {
    fn zeros(w: usize, h: usize) -> Plane {
        Plane {
            w,
            h,
            d: vec![0.0; w * h],
        }
    }
    fn at(&self, x: i64, y: i64) -> f32 {
        let (x, y) = (
            x.clamp(0, self.w as i64 - 1) as usize,
            y.clamp(0, self.h as i64 - 1) as usize,
        );
        self.d[y * self.w + x]
    }
}

/// Half the size, after a light blur.
fn reduce(p: &Plane) -> Plane {
    let (w, h) = (p.w.div_ceil(2), p.h.div_ceil(2));
    let k = [1.0, 4.0, 6.0, 4.0, 1.0];
    let mut tmp = Plane::zeros(w, p.h);
    for y in 0..p.h {
        for x in 0..w {
            let c = (2 * x) as i64;
            tmp.d[y * w + x] = (0..5)
                .map(|i| k[i] * p.at(c + i as i64 - 2, y as i64))
                .sum::<f32>()
                / 16.0;
        }
    }
    let mut out = Plane::zeros(w, h);
    for y in 0..h {
        for x in 0..w {
            let c = (2 * y) as i64;
            out.d[y * w + x] = (0..5)
                .map(|i| k[i] * tmp.at(x as i64, c + i as i64 - 2))
                .sum::<f32>()
                / 16.0;
        }
    }
    out
}

/// `p` bilinearly enlarged to `w` x `h`.
fn expand(p: &Plane, w: usize, h: usize) -> Plane {
    let mut out = Plane::zeros(w, h);
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * p.h as f32 / h as f32 - 0.5).max(0.0);
        let y0 = fy.floor() as i64;
        let ty = fy - y0 as f32;
        for x in 0..w {
            let fx = ((x as f32 + 0.5) * p.w as f32 / w as f32 - 0.5).max(0.0);
            let x0 = fx.floor() as i64;
            let tx = fx - x0 as f32;
            let a = p.at(x0, y0) * (1.0 - tx) + p.at(x0 + 1, y0) * tx;
            let b = p.at(x0, y0 + 1) * (1.0 - tx) + p.at(x0 + 1, y0 + 1) * tx;
            out.d[y * w + x] = a * (1.0 - ty) + b * ty;
        }
    }
    out
}

fn gaussian_pyramid(p: Plane, levels: usize) -> Vec<Plane> {
    let mut v = vec![p];
    for _ in 1..levels {
        let next = reduce(v.last().expect("a level"));
        v.push(next);
    }
    v
}

fn laplacian_pyramid(p: Plane, levels: usize) -> Vec<Plane> {
    let g = gaussian_pyramid(p, levels);
    let mut out = Vec::new();
    for k in 0..levels {
        if k + 1 == levels {
            out.push(g[k].clone());
        } else {
            let up = expand(&g[k + 1], g[k].w, g[k].h);
            let mut l = g[k].clone();
            for (a, b) in l.d.iter_mut().zip(&up.d) {
                *a -= b;
            }
            out.push(l);
        }
    }
    out
}

/// What decides a shot's weight at a pixel.
#[derive(Clone, Copy, Debug)]
pub enum Weights {
    /// Exposure fusion: exponents for contrast, saturation and exposure.
    Exposure {
        contrast: f32,
        saturation: f32,
        exposure: f32,
    },
    /// Focus stacking: how sharply the sharpest shot wins (1 or more).
    Sharpness { sharpness: f32 },
}

fn gray(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// The weight plane of one shot.
fn weight(shot: &[[f32; 3]], w: usize, h: usize, how: Weights) -> Plane {
    let mut g = Plane::zeros(w, h);
    for (o, c) in g.d.iter_mut().zip(shot) {
        *o = gray(*c);
    }
    // |Laplacian| of the lightness: contrast, or sharpness.
    let mut lap = Plane::zeros(w, h);
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let v = 4.0 * g.at(x, y)
                - g.at(x - 1, y)
                - g.at(x + 1, y)
                - g.at(x, y - 1)
                - g.at(x, y + 1);
            lap.d[(y as usize) * w + x as usize] = v.abs();
        }
    }
    let mut out = Plane::zeros(w, h);
    match how {
        Weights::Exposure {
            contrast,
            saturation,
            exposure,
        } => {
            for i in 0..w * h {
                let c = shot[i];
                let mean = (c[0] + c[1] + c[2]) / 3.0;
                let sat = (((c[0] - mean).powi(2) + (c[1] - mean).powi(2) + (c[2] - mean).powi(2))
                    / 3.0)
                    .sqrt();
                let well: f32 = c
                    .iter()
                    .map(|v| (-(v - 0.5).powi(2) / (2.0 * 0.2 * 0.2)).exp())
                    .product();
                out.d[i] = (lap.d[i] + 1e-3).powf(contrast)
                    * (sat + 1e-3).powf(saturation)
                    * (well + 1e-3).powf(exposure);
            }
        }
        Weights::Sharpness { sharpness } => {
            // The sharpness of a neighborhood, not of one pixel.
            let mut near = lap;
            for _ in 0..2 {
                near = reduce_blur(&near);
            }
            for i in 0..w * h {
                out.d[i] = (near.d[i] + 1e-4).powf(sharpness.max(1.0));
            }
        }
    }
    out
}

/// A blur that keeps the size (reduce, then expand).
fn reduce_blur(p: &Plane) -> Plane {
    expand(&reduce(p), p.w, p.h)
}

/// `shots` (all the size of `roi`'s part) fused; `None` unless there are two
/// or more of one size.
pub fn fuse(shots: &[&Image], roi: Rect, how: Weights) -> Option<Image> {
    let first = shots.first()?;
    if shots.len() < 2 || shots.iter().any(|s| (s.w, s.h) != (first.w, first.h)) {
        return None;
    }
    let roi = crate::ops::fx::painterly::brush::intersect(roi, first.rect());
    if roi.is_empty() {
        return Some((*first).clone());
    }
    let (w, h) = (roi.w, roi.h);
    let levels = ((w.min(h) as f32).log2().floor() as usize).clamp(1, 7);
    let data: Vec<Vec<[f32; 3]>> = shots
        .iter()
        .map(|s| {
            s.crop(roi)
                .px
                .iter()
                .map(|q| q.map(|v| v as f32 / 255.0))
                .collect()
        })
        .collect();
    let mut weights: Vec<Plane> = data.iter().map(|d| weight(d, w, h, how)).collect();
    // Normalize across the shots.
    for i in 0..w * h {
        let sum: f32 = weights.iter().map(|p| p.d[i]).sum();
        for p in &mut weights {
            p.d[i] /= sum.max(1e-12);
        }
    }
    let wp: Vec<Vec<Plane>> = weights
        .into_iter()
        .map(|p| gaussian_pyramid(p, levels))
        .collect();
    let mut blended: [Vec<Plane>; 3] =
        std::array::from_fn(|_| (0..levels).map(|_| Plane::zeros(0, 0)).collect());
    for ch in 0..3 {
        let mut acc: Vec<Plane> = Vec::new();
        for (s, d) in data.iter().enumerate() {
            let mut plane = Plane::zeros(w, h);
            for (o, c) in plane.d.iter_mut().zip(d) {
                *o = c[ch];
            }
            let lp = laplacian_pyramid(plane, levels);
            if acc.is_empty() {
                acc = lp.iter().map(|l| Plane::zeros(l.w, l.h)).collect();
            }
            for k in 0..levels {
                for (a, (l, wt)) in acc[k].d.iter_mut().zip(lp[k].d.iter().zip(&wp[s][k].d)) {
                    *a += l * wt;
                }
            }
        }
        blended[ch] = acc;
    }
    let mut out = (*first).clone();
    let mut planes: Vec<Plane> = Vec::new();
    for ch in 0..3 {
        let b = &blended[ch];
        let mut cur = b[levels - 1].clone();
        for k in (0..levels - 1).rev() {
            let mut up = expand(&cur, b[k].w, b[k].h);
            for (a, l) in up.d.iter_mut().zip(&b[k].d) {
                *a += l;
            }
            cur = up;
        }
        planes.push(cur);
    }
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            out.set(
                roi.x + x,
                roi.y + y,
                std::array::from_fn(|c| (planes[c].d[i].clamp(0.0, 1.0) * 255.0).round() as u8),
            );
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: usize, h: usize, v: u8) -> Image {
        Image::new(w, h, [v, v, v])
    }

    /// A scene of a gradient and a dark and a bright patch.
    fn scene(w: usize, h: usize, gain: f32) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let base = 0.15 + 0.7 * (x as f32 / w as f32);
                let detail = if (x / 4 + y / 4) % 2 == 0 {
                    0.06
                } else {
                    -0.06
                };
                let v = ((base + detail) * gain).clamp(0.0, 1.0);
                img.set(x, y, [(v * 255.0) as u8; 3]);
            }
        }
        img
    }

    fn mean(img: &Image) -> f32 {
        img.px.iter().map(|p| p[0] as f32).sum::<f32>() / img.px.len() as f32
    }

    /// Fusing a dark, a normal and a bright shot gives something between
    /// them, and keeps the detail that the extremes lost.
    #[test]
    fn a_bracket_fuses_to_something_between_its_shots() {
        let (under, mid, over) = (scene(64, 48, 0.45), scene(64, 48, 1.0), scene(64, 48, 1.9));
        let r = Rect {
            x: 0,
            y: 0,
            w: 64,
            h: 48,
        };
        let f = fuse(
            &[&mid, &under, &over],
            r,
            Weights::Exposure {
                contrast: 1.0,
                saturation: 1.0,
                exposure: 1.0,
            },
        )
        .unwrap();
        assert_eq!((f.w, f.h), (64, 48));
        assert!(
            mean(&f) > mean(&under) && mean(&f) < mean(&over),
            "{} {} {}",
            mean(&under),
            mean(&f),
            mean(&over)
        );
        // The bright end of the over shot is clipped; the fusion is not.
        let clipped = (0..48).filter(|y| over.get(63, *y)[0] == 255).count();
        let fused = (0..48).filter(|y| f.get(63, *y)[0] == 255).count();
        assert!(fused <= clipped);
    }

    /// Focus stacking takes each place from the shot that is sharp there.
    #[test]
    fn a_stack_takes_each_part_from_its_sharp_shot() {
        let (w, h) = (64, 32);
        let mut left_sharp = flat(w, h, 128);
        let mut right_sharp = flat(w, h, 128);
        for y in 0..h {
            for x in 0..w {
                let checker = if (x + y) % 2 == 0 { 200u8 } else { 60u8 };
                if x < w / 2 {
                    left_sharp.set(x, y, [checker; 3]);
                } else {
                    right_sharp.set(x, y, [checker; 3]);
                }
            }
        }
        let r = Rect { x: 0, y: 0, w, h };
        let f = fuse(
            &[&left_sharp, &right_sharp],
            r,
            Weights::Sharpness { sharpness: 2.0 },
        )
        .unwrap();
        let var = |img: &Image, x0: usize, x1: usize| {
            let v: Vec<f32> = (0..h)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .map(|(x, y)| img.get(x, y)[0] as f32)
                .collect();
            let m = v.iter().sum::<f32>() / v.len() as f32;
            v.iter().map(|a| (a - m).powi(2)).sum::<f32>() / v.len() as f32
        };
        assert!(
            var(&f, 4, 24) > 1500.0,
            "the left keeps its detail: {}",
            var(&f, 4, 24)
        );
        assert!(
            var(&f, 40, 60) > 1500.0,
            "the right keeps its detail: {}",
            var(&f, 40, 60)
        );
    }

    /// Mismatched sizes, or one shot, are not fused; a roi is the only part
    /// changed.
    #[test]
    fn it_needs_shots_of_one_size_and_leaves_what_is_outside_the_roi() {
        let a = scene(32, 32, 1.0);
        let b = scene(32, 24, 1.0);
        let r = Rect {
            x: 0,
            y: 0,
            w: 32,
            h: 32,
        };
        let how = Weights::Exposure {
            contrast: 1.0,
            saturation: 1.0,
            exposure: 1.0,
        };
        assert!(fuse(&[&a, &b], r, how).is_none());
        assert!(fuse(&[&a], r, how).is_none());
        let dark = scene(32, 32, 0.4);
        let part = Rect {
            x: 8,
            y: 8,
            w: 16,
            h: 16,
        };
        let f = fuse(&[&a, &dark], part, how).unwrap();
        assert_eq!(f.get(2, 2), a.get(2, 2), "outside the roi");
        assert_eq!(f.get(30, 30), a.get(30, 30));
    }

    /// One tiny picture does not break the pyramid.
    #[test]
    fn small_pictures_work() {
        let a = flat(3, 2, 100);
        let b = flat(3, 2, 200);
        let r = Rect {
            x: 0,
            y: 0,
            w: 3,
            h: 2,
        };
        let f = fuse(&[&a, &b], r, Weights::Sharpness { sharpness: 1.0 }).unwrap();
        assert_eq!((f.w, f.h), (3, 2));
    }
    fn scene_images() -> (Image, Image, Image) {
        (scene(48, 32, 0.5), scene(48, 32, 1.0), scene(48, 32, 1.8))
    }

    /// Merge exposures and Focus stack run through the catalog as the
    /// panel and the agents use them: the third shot is optional, a wrong
    /// size is refused in words, and a missing second shot too.
    #[test]
    fn the_operations_run_through_the_catalog() {
        use crate::engine::catalog::{self, Images};
        use serde_json::{Map, Value, json};
        let (dark, mid, bright) = scene_images();
        let mut images = Images::new();
        images.insert("dark".into(), dark);
        images.insert("bright".into(), bright);
        images.insert("odd".into(), scene(40, 30, 1.0));
        let params = |v: Value| -> Map<String, Value> { v.as_object().unwrap().clone() };
        for name in ["exposure_fusion", "focus_stack"] {
            let op = catalog::find(name).unwrap();
            let two =
                catalog::run(op, &params(json!({"second": "dark"})), &mid, None, &images).unwrap();
            let three = catalog::run(
                op,
                &params(json!({"second": "dark", "third": "bright"})),
                &mid,
                None,
                &images,
            )
            .unwrap();
            assert_eq!((two.w, two.h), (48, 32));
            assert_ne!(two, three, "{name}: the third shot counts");
            let e = catalog::run(op, &params(json!({"second": "odd"})), &mid, None, &images)
                .unwrap_err();
            assert!(e.contains("same size"), "{e}");
            assert!(catalog::run(op, &params(json!({})), &mid, None, &images).is_err());
            // The schema asks for the second shot only.
            let schema = catalog::schema(op);
            assert_eq!(schema["required"], json!(["second"]), "{name}");
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    fn peak_mb() -> u64 {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmHWM:"))
                    .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
            })
            .unwrap_or(0)
            / 1024
    }

    /// #638: time and peak memory of a fusion of three 45 MP shots. Run:
    /// cargo test --release --lib -- --ignored --nocapture merge_cost_on_big_files
    #[test]
    #[ignore = "a measurement"]
    fn merge_cost_on_big_files() {
        let (w, h) = (8000usize, 5600usize);
        let shot = |k: u8| {
            let mut img = Image::new(w, h, [0; 3]);
            for y in 0..h {
                for x in 0..w {
                    let v = (((x / 40 + y / 40) % 2) * 120) as u8 + k;
                    img.set(x, y, [v, v / 2, 255 - v]);
                }
            }
            img
        };
        let shots = [shot(10), shot(60), shot(100)];
        let refs: Vec<&Image> = shots.iter().collect();
        let base = peak_mb();
        for how in [
            Weights::Exposure {
                contrast: 1.0,
                saturation: 1.0,
                exposure: 1.0,
            },
            Weights::Sharpness { sharpness: 4.0 },
        ] {
            let t = std::time::Instant::now();
            let out = fuse(&refs, Rect { x: 0, y: 0, w, h }, how).unwrap();
            eprintln!(
                "FUSE {:?}: {} x {} in {:.1} s, peak {} MB (inputs alone {} MB)",
                how,
                out.w,
                out.h,
                t.elapsed().as_secs_f32(),
                peak_mb(),
                base
            );
        }
    }
}

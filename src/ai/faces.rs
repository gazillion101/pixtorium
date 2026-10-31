//! BE-1: faces and their 478 points, with YuNet (finds faces and their
//! eyes) and MediaPipe's face landmark model (places the points on a
//! square crop around one face, its eyes level).

use ort::value::Tensor;

use super::{FACES, err, with_session};
use crate::core::Image;
use crate::ops::develop::face::{Face, LEFT_EYE_CORNER, RIGHT_EYE_CORNER};

const DETECTOR: &str = "yunet-2023mar.onnx";
const LANDMARKS: &str = "face-landmarks.onnx";
/// YuNet's input side.
const Y: usize = 640;
/// The landmark model's input side.
const L: usize = 256;
/// BE-1: faces narrower than this are left alone.
pub const MIN_FACE: f32 = 40.0;

/// A face YuNet found: its box and its eyes (in the picture).
#[derive(Clone, Copy, Debug)]
struct Found {
    score: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    /// The face's right eye (on the picture's left) and its left eye.
    eyes: [[f32; 2]; 2],
}

fn overlap(a: &Found, b: &Found) -> f32 {
    let ix = ((a.x + a.w).min(b.x + b.w) - a.x.max(b.x)).max(0.0);
    let iy = ((a.y + a.h).min(b.y + b.h) - a.y.max(b.y)).max(0.0);
    let i = ix * iy;
    i / (a.w * a.h + b.w * b.h - i)
}

/// YuNet's faces in `img`, best first, overlapping ones dropped.
fn detect(img: &Image) -> Result<Vec<Found>, String> {
    let k = Y as f32 / img.w.max(img.h) as f32;
    let (nw, nh) = (
        ((img.w as f32 * k).round() as usize).clamp(1, Y),
        ((img.h as f32 * k).round() as usize).clamp(1, Y),
    );
    let small = crate::ops::transform::resize(img, nw, nh);
    // BGR, 0 to 255, the rest of the square black.
    let mut input = vec![0f32; 3 * Y * Y];
    for y in 0..nh {
        for x in 0..nw {
            let p = small.get(x, y);
            for c in 0..3 {
                input[c * Y * Y + y * Y + x] = p[2 - c] as f32;
            }
        }
    }
    let outs = with_session(&FACES, DETECTOR, |s| {
        let t = Tensor::from_array(([1usize, 3, Y, Y], input)).map_err(err)?;
        let out = s.run(ort::inputs!["input" => t]).map_err(err)?;
        let mut all = Vec::new();
        for stride in [8usize, 16, 32] {
            let get = |name: &str| -> Result<Vec<f32>, String> {
                let (_, d) = out[format!("{name}_{stride}").as_str()]
                    .try_extract_tensor::<f32>()
                    .map_err(err)?;
                Ok(d.to_vec())
            };
            all.push((stride, get("cls")?, get("obj")?, get("bbox")?, get("kps")?));
        }
        Ok(all)
    })?;
    let mut found = Vec::new();
    for (stride, cls, obj, bbox, kps) in outs {
        let cols = Y / stride;
        let s = stride as f32;
        for i in 0..cls.len() {
            let score = (cls[i].clamp(0.0, 1.0) * obj[i].clamp(0.0, 1.0)).sqrt();
            if score < 0.6 {
                continue;
            }
            let (r, c) = ((i / cols) as f32, (i % cols) as f32);
            let b = &bbox[4 * i..4 * i + 4];
            let (cx, cy) = ((c + b[0]) * s, (r + b[1]) * s);
            let (w, h) = (b[2].exp() * s, b[3].exp() * s);
            let eye = |j: usize| {
                [
                    (kps[10 * i + 2 * j] + c) * s / k,
                    (kps[10 * i + 2 * j + 1] + r) * s / k,
                ]
            };
            found.push(Found {
                score,
                x: (cx - w / 2.0) / k,
                y: (cy - h / 2.0) / k,
                w: w / k,
                h: h / k,
                eyes: [eye(0), eye(1)],
            });
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Found> = Vec::new();
    for f in found {
        if kept.iter().all(|g| overlap(&f, g) < 0.3) {
            kept.push(f);
        }
    }
    Ok(kept)
}

/// The landmark model's points for the square of side `side` centered at
/// `c` and turned by `angle` (the eye line's), in the picture, with the
/// face's presence (0 to 1).
fn place(img: &Image, c: [f32; 2], side: f32, angle: f32) -> Result<(Vec<[f32; 2]>, f32), String> {
    let (ca, sa) = (angle.cos(), angle.sin());
    let k = side / L as f32;
    // A crop pixel's place in the picture.
    let to_img = |u: f32, v: f32| {
        let (du, dv) = ((u - L as f32 / 2.0) * k, (v - L as f32 / 2.0) * k);
        [c[0] + du * ca - dv * sa, c[1] + du * sa + dv * ca]
    };
    let mut input = vec![0f32; L * L * 3];
    for v in 0..L {
        for u in 0..L {
            let [x, y] = to_img(u as f32 + 0.5, v as f32 + 0.5);
            let p = bilinear(img, x - 0.5, y - 0.5);
            let i = (v * L + u) * 3;
            input[i..i + 3].copy_from_slice(&p.map(|q| q / 255.0));
        }
    }
    let (pts, presence) = with_session(&FACES, LANDMARKS, |s| {
        let t = Tensor::from_array(([1usize, L, L, 3], input)).map_err(err)?;
        let out = s.run(ort::inputs!["input_12" => t]).map_err(err)?;
        let (_, p) = out["Identity"].try_extract_tensor::<f32>().map_err(err)?;
        let (_, q) = out["Identity_1"].try_extract_tensor::<f32>().map_err(err)?;
        Ok((p.to_vec(), q[0]))
    })?;
    let points = pts.chunks(3).map(|p| to_img(p[0], p[1])).collect();
    Ok((points, 1.0 / (1.0 + (-presence).exp())))
}

/// `img` at (x, y), bilinear, black outside.
fn bilinear(img: &Image, x: f32, y: f32) -> [f32; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let at = |xi: f32, yi: f32| -> [f32; 3] {
        if xi < 0.0 || yi < 0.0 || xi >= img.w as f32 || yi >= img.h as f32 {
            [0.0; 3]
        } else {
            img.get(xi as usize, yi as usize).map(|v| v as f32)
        }
    };
    let (a, b, c, d) = (
        at(x0, y0),
        at(x0 + 1.0, y0),
        at(x0, y0 + 1.0),
        at(x0 + 1.0, y0 + 1.0),
    );
    std::array::from_fn(|i| {
        (a[i] * (1.0 - tx) + b[i] * tx) * (1.0 - ty) + (c[i] * (1.0 - tx) + d[i] * tx) * ty
    })
}

/// BE-1: the faces in `img` with their points: YuNet's box gives the first
/// crop, then twice a crop around the last points, turned so the eye
/// corners are level.
pub fn find(img: &Image) -> Result<Vec<Face>, String> {
    let mut faces = Vec::new();
    for f in detect(img)? {
        if f.w < MIN_FACE {
            continue;
        }
        let [r, l] = f.eyes;
        let mut angle = (l[1] - r[1]).atan2(l[0] - r[0]);
        let mut c = [f.x + f.w / 2.0, f.y + f.h / 2.0];
        let mut side = f.w.max(f.h) * 1.1;
        let mut placed = place(img, c, side, angle)?;
        for _ in 0..2 {
            let p = &placed.0;
            let (a, b) = (p[RIGHT_EYE_CORNER], p[LEFT_EYE_CORNER]);
            angle = (b[1] - a[1]).atan2(b[0] - a[0]);
            let (ca, sa) = (angle.cos(), angle.sin());
            // The points' extent along the eye line and across it.
            let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            for q in p {
                let (u, v) = (q[0] * ca + q[1] * sa, -q[0] * sa + q[1] * ca);
                lo = [lo[0].min(u), lo[1].min(v)];
                hi = [hi[0].max(u), hi[1].max(v)];
            }
            let (mu, mv) = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
            c = [mu * ca - mv * sa, mu * sa + mv * ca];
            side = (hi[0] - lo[0]).max(hi[1] - lo[1]) * 1.5;
            placed = place(img, c, side, angle)?;
        }
        if placed.1 < 0.5 {
            continue;
        }
        let face = Face { points: placed.0 };
        if face.width() >= MIN_FACE {
            faces.push(face);
        }
    }
    Ok(faces)
}

/// BE-3: [`find`], kept for the last few pictures (by their pixels), so a
/// slider's preview does not look for the faces again.
pub fn cached(img: &Image) -> Result<Vec<Face>, String> {
    use std::hash::Hasher;
    use std::sync::{Mutex, OnceLock};
    type Kept = Mutex<Vec<(u64, Vec<Face>)>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_usize(img.w);
    h.write_usize(img.h);
    h.write(img.px.as_flattened());
    let key = h.finish();
    let kept = KEPT.get_or_init(|| Mutex::new(Vec::new()));
    if let Some((_, f)) = kept
        .lock()
        .map_err(|_| "faces lock")?
        .iter()
        .find(|(k, _)| *k == key)
    {
        return Ok(f.clone());
    }
    let faces = find(img)?;
    let mut all = kept.lock().map_err(|_| "faces lock")?;
    all.push((key, faces.clone()));
    if all.len() > 4 {
        all.remove(0);
    }
    Ok(faces)
}

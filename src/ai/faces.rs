//! BE-1: faces and their 478 points, with MediaPipe's BlazeFace (finds
//! faces and their eyes, over the picture and over tiles of it so small
//! faces are found too) and MediaPipe's face landmark model (places the
//! points on a square crop around one face, its eyes level).

use ort::value::Tensor;

use super::{FACES, err, with_session};
use crate::core::Image;
use crate::ops::develop::face::{Face, LEFT_EYE_CORNER, RIGHT_EYE_CORNER};

const DETECTOR: &str = "face-detector-short.onnx";
const LANDMARKS: &str = "face-landmarks.onnx";
/// BlazeFace's input side.
const B: usize = 128;
/// The smallest tile looked at: a face of [`MIN_FACE`] fills a quarter of
/// it, as BlazeFace (made for faces near the camera) needs.
const MIN_TILE: usize = 160;
/// The landmark model's input side.
const L: usize = 256;
/// BE-1: faces narrower than this are left alone.
pub const MIN_FACE: f32 = 40.0;

/// A face BlazeFace found: its box and its eyes (in the picture).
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

/// How much of the smaller of two boxes the other covers.
fn covered(a: &Found, b: &Found) -> f32 {
    let ix = ((a.x + a.w).min(b.x + b.w) - a.x.max(b.x)).max(0.0);
    let iy = ((a.y + a.h).min(b.y + b.h) - a.y.max(b.y)).max(0.0);
    ix * iy / (a.w * a.h).min(b.w * b.h).max(1e-6)
}

/// BlazeFace's 896 anchors (MediaPipe's short-range face detector: 16 x 16
/// cells of 2 anchors, then 8 x 8 cells of 6), as centers 0..1.
fn anchors() -> Vec<[f32; 2]> {
    let mut a = Vec::with_capacity(896);
    for (stride, per) in [(8usize, 2usize), (16, 6)] {
        let n = B / stride;
        for y in 0..n {
            for x in 0..n {
                for _ in 0..per {
                    a.push([(x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32]);
                }
            }
        }
    }
    a
}

/// The squares BlazeFace looks at: the whole picture, then tiles of half
/// the side and so on down to [`MIN_TILE`], each overlapping its
/// neighbors by half.
fn tiles(w: usize, h: usize) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    let mut t = w.max(h);
    loop {
        let starts = |len: usize| -> Vec<usize> {
            if len <= t {
                return vec![0];
            }
            let mut v: Vec<usize> = (0..)
                .map(|k| k * t / 2)
                .take_while(|&s| s + t < len)
                .collect();
            v.push(len - t);
            v
        };
        for y in starts(h) {
            for x in starts(w) {
                out.push((x, y, t));
            }
        }
        if t / 2 < MIN_TILE {
            break;
        }
        t /= 2;
    }
    out
}

/// BlazeFace on one 128 x 128 square (RGB, -1..1): its boxes and scores.
fn run_detector(input: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), String> {
    with_session(&FACES, DETECTOR, |s| {
        let t = Tensor::from_array(([1usize, B, B, 3], input)).map_err(err)?;
        let out = s.run(ort::inputs!["input" => t]).map_err(err)?;
        let (_, r) = out["regressors"].try_extract_tensor::<f32>().map_err(err)?;
        let (_, c) = out["classificators"]
            .try_extract_tensor::<f32>()
            .map_err(err)?;
        Ok((r.to_vec(), c.to_vec()))
    })
}

/// BlazeFace's best score on the square of side `side` centered at `c`:
/// a face found on a small tile is confirmed where it is, at the size the
/// detector knows (a hand or a pattern seen as a face on a tile is not).
fn confirm(img: &Image, c: [f32; 2], side: f32) -> Result<f32, String> {
    let k = side / B as f32;
    let mut input = vec![-1f32; B * B * 3];
    for v in 0..B {
        for u in 0..B {
            let x = c[0] + (u as f32 + 0.5 - B as f32 / 2.0) * k;
            let y = c[1] + (v as f32 + 0.5 - B as f32 / 2.0) * k;
            let p = bilinear(img, x - 0.5, y - 0.5);
            let i = (v * B + u) * 3;
            for ch in 0..3 {
                input[i + ch] = p[ch] / 127.5 - 1.0;
            }
        }
    }
    let (_, scores) = run_detector(input)?;
    let best = scores.iter().copied().fold(f32::MIN, f32::max);
    Ok(1.0 / (1.0 + (-best.clamp(-100.0, 100.0)).exp()))
}

/// BlazeFace's faces in `img`, best first, overlapping ones dropped.
fn detect(img: &Image) -> Result<Vec<Found>, String> {
    let anchors = anchors();
    let mut found = Vec::new();
    for (x0, y0, t) in tiles(img.w, img.h) {
        // The tile shrunk to the model's side, at the top left of a black
        // square where it is cut by the picture's edge.
        let (cw, ch) = ((img.w - x0).min(t), (img.h - y0).min(t));
        let k = B as f32 / t as f32;
        let (nw, nh) = (
            ((cw as f32 * k).round() as usize).clamp(1, B),
            ((ch as f32 * k).round() as usize).clamp(1, B),
        );
        let crop = img.crop(crate::core::Rect {
            x: x0,
            y: y0,
            w: cw,
            h: ch,
        });
        let small = crate::ops::transform::resize(&crop, nw, nh);
        let mut input = vec![-1f32; B * B * 3];
        for y in 0..nh {
            for x in 0..nw {
                let p = small.get(x, y);
                let i = (y * B + x) * 3;
                for c in 0..3 {
                    input[i + c] = p[c] as f32 / 127.5 - 1.0;
                }
            }
        }
        let (boxes, scores) = run_detector(input)?;
        // From the model's square to the picture.
        let to_img = |u: f32, v: f32| [x0 as f32 + u * B as f32 / k, y0 as f32 + v * B as f32 / k];
        for (i, a) in anchors.iter().enumerate() {
            let score = 1.0 / (1.0 + (-scores[i].clamp(-100.0, 100.0)).exp());
            if score < 0.55 {
                continue;
            }
            let r = &boxes[16 * i..16 * i + 16];
            let (cx, cy) = (a[0] + r[0] / B as f32, a[1] + r[1] / B as f32);
            let (bw, bh) = (r[2] / B as f32, r[3] / B as f32);
            let [x, y] = to_img(cx - bw / 2.0, cy - bh / 2.0);
            let eye = |j: usize| {
                to_img(
                    a[0] + r[4 + 2 * j] / B as f32,
                    a[1] + r[5 + 2 * j] / B as f32,
                )
            };
            found.push(Found {
                score,
                x,
                y,
                w: bw * B as f32 / k,
                h: bh * B as f32 / k,
                eyes: [eye(0), eye(1)],
            });
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Found> = Vec::new();
    for f in found {
        // A face seen from two tiles, or part of it from a tile's edge,
        // counts once.
        if kept
            .iter()
            .all(|g| overlap(&f, g) < 0.3 && covered(&f, g) < 0.6)
        {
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

/// BE-1: the faces in `img` with their points: BlazeFace's box, grown by
/// half as MediaPipe does, gives the first crop, then twice a crop around
/// the last points, turned so the eye corners are level.
pub fn find(img: &Image) -> Result<Vec<Face>, String> {
    let mut faces = Vec::new();
    for f in detect(img)? {
        // BlazeFace's box is the face from brows to chin; the face's
        // width is checked again on its points.
        if f.w * 1.5 < MIN_FACE {
            continue;
        }
        let [r, l] = f.eyes;
        let mut angle = (l[1] - r[1]).atan2(l[0] - r[0]);
        let mut c = [f.x + f.w / 2.0, f.y + f.h / 2.0];
        let mut side = f.w.max(f.h) * 1.5;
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
        // The landmark model's presence and the detector, looking again
        // where the points are, must both be sure: real faces in the
        // sample photos score 0.998 and 0.72 or more, a hand and a patch
        // of leaves that a small tile took for a face 0.9 and 0.56 at most.
        if placed.1 < 0.95 || confirm(img, c, side * 1.4)? < 0.65 {
            continue;
        }
        let face = Face { points: placed.0 };
        // The same face found at two sizes of tile lands on the same
        // points: it counts once.
        let same = |g: &Face| {
            let (a, b) = (face.eye(false), g.eye(false));
            (a[0] - b[0]).hypot(a[1] - b[1]) < 0.3 * face.width().max(g.width())
        };
        if face.width() >= MIN_FACE && !faces.iter().any(same) {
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

/// #617: the area of every face in `img`, each face's outline grown a little
/// (the hairline and the jaw are in it), for covering them with Redact.
pub fn faces_mask(img: &Image) -> Result<crate::core::Mask, String> {
    let found = cached(img)?;
    if found.is_empty() {
        return Err(crate::i18n::en_args("No faces found.", &[]));
    }
    Ok(outlines_mask(img.w, img.h, &found))
}

/// The union of the faces' outlines, each grown by a tenth from its center.
fn outlines_mask(w: usize, h: usize, faces: &[Face]) -> crate::core::Mask {
    let mut m = crate::core::Mask::empty(w, h);
    for f in faces {
        let pts: Vec<[f32; 2]> = crate::ops::develop::face::OVAL
            .iter()
            .filter_map(|&i| f.points.get(i).copied())
            .collect();
        if pts.len() < 3 {
            continue;
        }
        let n = pts.len() as f32;
        let c = [
            pts.iter().map(|p| p[0]).sum::<f32>() / n,
            pts.iter().map(|p| p[1]).sum::<f32>() / n,
        ];
        let poly: Vec<(i32, i32)> = pts
            .iter()
            .map(|p| {
                (
                    (c[0] + (p[0] - c[0]) * 1.1).round() as i32,
                    (c[1] + (p[1] - c[1]) * 1.1).round() as i32,
                )
            })
            .collect();
        let one = crate::engine::workspace::polygon_mask(w, h, &poly);
        for (a, b) in m.data.iter_mut().zip(&one.data) {
            *a = (*a).max(*b);
        }
    }
    m
}

#[cfg(test)]
mod mask_tests {
    use super::*;

    /// #617: two faces' outlines make one selection, a little bigger than the
    /// outlines, and nothing else (no model needed: the points are given).
    #[test]
    fn the_faces_selection_is_their_outlines_grown() {
        let face = |cx: f32, cy: f32, r: f32| {
            let mut points = vec![[0.0, 0.0]; 478];
            for (k, &i) in crate::ops::develop::face::OVAL.iter().enumerate() {
                let a = k as f32 / 36.0 * std::f32::consts::TAU;
                points[i] = [cx + r * a.cos(), cy + r * a.sin()];
            }
            Face { points }
        };
        let m = outlines_mask(200, 100, &[face(50.0, 50.0, 20.0), face(150.0, 50.0, 10.0)]);
        let at = |x: usize, y: usize| m.data[y * 200 + x];
        assert_eq!((at(50, 50), at(150, 50)), (255, 255));
        assert!(at(50 + 21, 50) > 0, "grown past the outline (r 22)");
        assert_eq!(at(100, 50), 0, "between the faces");
        assert_eq!(at(150, 80), 0, "outside the small one");
        assert!(at(150 + 10, 50) > 0 && at(150 + 13, 50) == 0);
    }
}

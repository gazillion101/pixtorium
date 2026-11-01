//! OM-5: text in photos. PP-OCRv4 (Baidu PaddlePaddle, Apache-2.0): a
//! detector (DB: a probability map of where text is) finds each line as a
//! slanted rectangle, and a recognizer (CRNN with CTC) reads the line from
//! its crop. The detector alone makes Select › Text and Remove text; the
//! recognizer makes `read_text`.

use std::sync::{Mutex, OnceLock};

use ort::value::Tensor;

use super::{TEXT, err, with_session};
use crate::core::{Image, Mask};

const DET: &str = "ppocr-v4-det.onnx";
const REC: &str = "ppocr-v4-rec.onnx";

/// The longest side the detector looks at (a larger picture is shrunk).
const DET_SIDE: usize = 1920;
/// A pixel of the probability map is text above this.
const THRESHOLD: f32 = 0.3;
/// A line whose mean probability is lower is not text.
const MIN_SCORE: f32 = 0.5;
/// How far a line's rectangle is grown (DB's "unclip"): the map is a
/// shrunken core of each line.
const UNCLIP: f32 = 1.6;
/// The recognizer's input height; its width follows the line's shape.
const REC_H: usize = 48;
const REC_MAX_W: usize = 1600;

/// A line of text: its rectangle (top left, top right, bottom right,
/// bottom left of the text's own frame) in the picture, and how sure the
/// detector is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox {
    pub quad: [[f32; 2]; 4],
    pub score: f32,
}

/// A line read: its words, how sure the recognizer is, and where it is.
#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub score: f32,
    pub quad: [[f32; 2]; 4],
}

impl Line {
    /// The line's bounding box [x, y, width, height].
    pub fn bounds(&self) -> [i64; 4] {
        bounds(&self.quad)
    }
}

fn bounds(q: &[[f32; 2]; 4]) -> [i64; 4] {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in q {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    [
        x0.floor() as i64,
        y0.floor() as i64,
        (x1.ceil() - x0.floor()) as i64,
        (y1.ceil() - y0.floor()) as i64,
    ]
}

/// The convex hull of points (Andrew's monotone chain), counterclockwise
/// in a y-up frame.
fn hull(pts: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut p: Vec<[f32; 2]> = pts.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lo: Vec<[f32; 2]> = Vec::new();
    for &q in &p {
        while lo.len() >= 2 && cross(lo[lo.len() - 2], lo[lo.len() - 1], q) <= 0.0 {
            lo.pop();
        }
        lo.push(q);
    }
    let mut up: Vec<[f32; 2]> = Vec::new();
    for &q in p.iter().rev() {
        while up.len() >= 2 && cross(up[up.len() - 2], up[up.len() - 1], q) <= 0.0 {
            up.pop();
        }
        up.push(q);
    }
    lo.pop();
    up.pop();
    lo.extend(up);
    lo
}

/// The smallest rectangle around `pts`: its center, its two unit axes and
/// its two lengths along them (the first axis is a side of the hull).
fn min_area_rect(pts: &[[f32; 2]]) -> ([f32; 2], [[f32; 2]; 2], [f32; 2]) {
    let h = hull(pts);
    /// A candidate: its area, its two axes, and its extent along them.
    type Candidate = (f32, [f32; 2], [f32; 2], [f32; 2], [f32; 2]);
    let mut best: Option<Candidate> = None;
    for i in 0..h.len() {
        let (a, b) = (h[i], h[(i + 1) % h.len()]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        if l < 1e-6 {
            continue;
        }
        let (ux, uy) = (dx / l, dy / l);
        let (vx, vy) = (-uy, ux);
        let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in &h {
            let (u, v) = (p[0] * ux + p[1] * uy, p[0] * vx + p[1] * vy);
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        let area = (u1 - u0) * (v1 - v0);
        if best.is_none_or(|b| area < b.0) {
            best = Some((area, [ux, uy], [vx, vy], [u0, v0], [u1, v1]));
        }
    }
    let Some((_, u, v, lo, hi)) = best else {
        // One point or a line of them: a rectangle of the points' extent.
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in pts {
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
        return (
            [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
            [[1.0, 0.0], [0.0, 1.0]],
            [(x1 - x0).max(1.0), (y1 - y0).max(1.0)],
        );
    };
    let (cu, cv) = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
    (
        [cu * u[0] + cv * v[0], cu * u[1] + cv * v[1]],
        [u, v],
        [hi[0] - lo[0], hi[1] - lo[1]],
    )
}

/// The connected pieces (8-neighbors) of the pixels of `prob` above
/// `threshold`, each as its pixels.
fn components(prob: &[f32], w: usize, h: usize, threshold: f32) -> Vec<Vec<(u32, u32)>> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || prob[start] <= threshold {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut px = Vec::new();
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            px.push((x as u32, y as u32));
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if !seen[j] && prob[j] > threshold {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        out.push(px);
    }
    out
}

/// The lines in a probability map of `w` x `h`, as rectangles grown by
/// [`UNCLIP`] and scaled by (`sx`, `sy`) to the picture.
fn lines_in(prob: &[f32], w: usize, h: usize, sx: f32, sy: f32) -> Vec<TextBox> {
    let mut out = Vec::new();
    for px in components(prob, w, h, THRESHOLD) {
        if px.len() < 16 {
            continue;
        }
        let score = px
            .iter()
            .map(|&(x, y)| prob[y as usize * w + x as usize])
            .sum::<f32>()
            / px.len() as f32;
        if score < MIN_SCORE {
            continue;
        }
        let pts: Vec<[f32; 2]> = px.iter().map(|&(x, y)| [x as f32, y as f32]).collect();
        let (c, [u, v], [lu, lv]) = min_area_rect(&pts);
        if lu.min(lv) < 3.0 {
            continue;
        }
        // DB's unclip: grown by area * ratio / perimeter on every side.
        let d = lu * lv * UNCLIP / (2.0 * (lu + lv));
        let (hu, hv) = (lu / 2.0 + d, lv / 2.0 + d);
        let corner = |a: f32, b: f32| {
            [
                (c[0] + u[0] * a + v[0] * b) * sx,
                (c[1] + u[1] * a + v[1] * b) * sy,
            ]
        };
        out.push(TextBox {
            quad: [
                corner(-hu, -hv),
                corner(hu, -hv),
                corner(hu, hv),
                corner(-hu, hv),
            ],
            score,
        });
    }
    sorted(out)
}

/// The center and the long side of a rectangle's height, for ordering.
fn center_height(q: &[[f32; 2]; 4]) -> ([f32; 2], f32) {
    let c = [
        q.iter().map(|p| p[0]).sum::<f32>() / 4.0,
        q.iter().map(|p| p[1]).sum::<f32>() / 4.0,
    ];
    let d = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    (c, d(q[0], q[1]).min(d(q[0], q[3])))
}

/// Reading order: top to bottom in lines, each left to right.
fn sorted(mut boxes: Vec<TextBox>) -> Vec<TextBox> {
    boxes.sort_by(|a, b| center_height(&a.quad).0[1].total_cmp(&center_height(&b.quad).0[1]));
    let mut lines: Vec<(f32, Vec<TextBox>)> = Vec::new();
    for b in boxes {
        let (c, h) = center_height(&b.quad);
        match lines.last_mut() {
            Some((cy, row)) if (c[1] - *cy).abs() < 0.5 * h => row.push(b),
            _ => lines.push((c[1], vec![b])),
        }
    }
    lines
        .into_iter()
        .flat_map(|(_, mut row)| {
            row.sort_by(|a, b| center_height(&a.quad).0[0].total_cmp(&center_height(&b.quad).0[0]));
            row
        })
        .collect()
}

/// The lines in `img` (found once per picture: the last few are kept).
pub fn boxes(img: &Image) -> Result<Vec<TextBox>, String> {
    use std::hash::Hasher;
    type Kept = Mutex<Vec<(u64, Vec<TextBox>)>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_usize(img.w);
    h.write_usize(img.h);
    h.write(img.px.as_flattened());
    let key = h.finish();
    let kept = KEPT.get_or_init(|| Mutex::new(Vec::new()));
    if let Some((_, b)) = kept
        .lock()
        .map_err(|_| "text lock")?
        .iter()
        .find(|(k, _)| *k == key)
    {
        return Ok(b.clone());
    }
    let found = detect(img)?;
    let mut all = kept.lock().map_err(|_| "text lock")?;
    all.push((key, found.clone()));
    if all.len() > 4 {
        all.remove(0);
    }
    Ok(found)
}

fn detect(img: &Image) -> Result<Vec<TextBox>, String> {
    if img.w == 0 || img.h == 0 {
        return Ok(Vec::new());
    }
    let k = (DET_SIDE as f32 / img.w.max(img.h) as f32).min(1.0);
    let side = |v: usize| (((v as f32 * k / 32.0).round() as usize) * 32).max(32);
    let (nw, nh) = (side(img.w), side(img.h));
    let small = crate::ops::transform::resize(img, nw, nh);
    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const STD: [f32; 3] = [0.229, 0.224, 0.225];
    let mut input = vec![0f32; 3 * nw * nh];
    for (i, p) in small.px.iter().enumerate() {
        for c in 0..3 {
            input[c * nw * nh + i] = (p[c] as f32 / 255.0 - MEAN[c]) / STD[c];
        }
    }
    let prob = with_session(&TEXT, DET, |s| {
        let t = Tensor::from_array(([1usize, 3, nh, nw], input)).map_err(err)?;
        let out = s.run(ort::inputs!["x" => t]).map_err(err)?;
        let (_, d) = out[0].try_extract_tensor::<f32>().map_err(err)?;
        Ok(d.to_vec())
    })?;
    if prob.len() != nw * nh {
        return Err("the text model answered in an unexpected shape".into());
    }
    Ok(lines_in(
        &prob,
        nw,
        nh,
        img.w as f32 / nw as f32,
        img.h as f32 / nh as f32,
    ))
}

/// Where text is, as a selection: every line's rectangle.
pub fn text_mask(img: &Image) -> Result<Mask, String> {
    let found = boxes(img)?;
    if found.is_empty() {
        return Err(crate::i18n::en_args("No text found.", &[]));
    }
    let mut m = Mask::empty(img.w, img.h);
    for b in &found {
        let pts: Vec<(i32, i32)> = b
            .quad
            .iter()
            .map(|p| (p[0].round() as i32, p[1].round() as i32))
            .collect();
        let one = crate::engine::workspace::polygon_mask(img.w, img.h, &pts);
        for (a, b) in m.data.iter_mut().zip(&one.data) {
            *a = (*a).max(*b);
        }
    }
    Ok(m)
}

/// `img` at (x, y), bilinear, the edge repeated.
fn sample(img: &Image, x: f32, y: f32) -> [f32; 3] {
    let (x, y) = (
        x.clamp(0.0, img.w as f32 - 1.0),
        y.clamp(0.0, img.h as f32 - 1.0),
    );
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |x: usize, y: usize| img.get(x, y).map(|v| v as f32);
    let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    std::array::from_fn(|i| {
        (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy
    })
}

/// The text's own frame of a rectangle: its direction (along the long
/// side, to the right or, for upright text, downward), the direction
/// across it (down in the straightened line), and the two lengths.
fn frame(q: &[[f32; 2]; 4]) -> ([f32; 2], [f32; 2], f32, f32) {
    let (a, b) = (
        [q[1][0] - q[0][0], q[1][1] - q[0][1]],
        [q[3][0] - q[0][0], q[3][1] - q[0][1]],
    );
    let (la, lb) = (a[0].hypot(a[1]).max(1e-3), b[0].hypot(b[1]).max(1e-3));
    let (mut t, long, short) = if la >= lb {
        ([a[0] / la, a[1] / la], la, lb)
    } else {
        ([b[0] / lb, b[1] / lb], lb, la)
    };
    if t[0] < -1e-3 || (t[0].abs() <= 1e-3 && t[1] < 0.0) {
        t = [-t[0], -t[1]];
    }
    // Down in the straightened line: a quarter turn from the direction.
    (t, [-t[1], t[0]], long, short)
}

/// The crop of a line, straightened and scaled to the recognizer's height,
/// as planes (CHW) of (v / 255 - 0.5) / 0.5, and its width.
fn crop(img: &Image, q: &[[f32; 2]; 4]) -> (Vec<f32>, usize) {
    let (t, s, long, short) = frame(q);
    let c = [
        q.iter().map(|p| p[0]).sum::<f32>() / 4.0,
        q.iter().map(|p| p[1]).sum::<f32>() / 4.0,
    ];
    let w = ((REC_H as f32 * long / short.max(1.0)).round() as usize).clamp(8, REC_MAX_W);
    let mut out = vec![0f32; 3 * REC_H * w];
    for j in 0..REC_H {
        for i in 0..w {
            let (u, v) = (
                ((i as f32 + 0.5) / w as f32 - 0.5) * long,
                ((j as f32 + 0.5) / REC_H as f32 - 0.5) * short,
            );
            let p = sample(img, c[0] + t[0] * u + s[0] * v, c[1] + t[1] * u + s[1] * v);
            for ch in 0..3 {
                out[ch * REC_H * w + j * w + i] = p[ch] / 255.0 / 0.5 - 1.0;
            }
        }
    }
    (out, w)
}

/// CTC's greedy reading of `probs` (`steps` x `classes`): the best class
/// at each step, repeats merged, the blank (class 0) dropped; classes 1 to
/// `chars.len()` are `chars`, the one after is a space. The text and the
/// mean probability of its characters. The recognizer seldom says the
/// spaces, so one is put where the distance between two letters is a word's
/// (see [`with_spaces`]).
fn ctc(probs: &[f32], steps: usize, classes: usize, chars: &[String]) -> (String, f32) {
    let (mut emitted, mut sum, mut last) = (Vec::new(), 0f32, 0usize);
    for t in 0..steps {
        let row = &probs[t * classes..(t + 1) * classes];
        let (best, p) = row
            .iter()
            .copied()
            .enumerate()
            .fold((0, f32::MIN), |m, (i, v)| if v > m.1 { (i, v) } else { m });
        if best != 0 && best != last {
            let c = chars.get(best - 1).map_or(" ", String::as_str);
            emitted.push((t, c.to_string()));
            sum += p;
        }
        last = best;
    }
    let mean = if emitted.is_empty() {
        0.0
    } else {
        sum / emitted.len() as f32
    };
    (with_spaces(&emitted), mean)
}

/// The characters (each with the step it was read at) as text, with a
/// space between two letters whose distance is at least 1.5 times the
/// median distance of the line and at least 6 steps (a word's gap is 6 to 9
/// steps of the recognizer, a letter's 2 to 5). Lines of fewer than four
/// characters are left as read; spaces the recognizer said stay.
fn with_spaces(emitted: &[(usize, String)]) -> String {
    let gaps: Vec<usize> = emitted
        .windows(2)
        .filter(|w| w[0].1 != " " && w[1].1 != " ")
        .map(|w| w[1].0 - w[0].0)
        .collect();
    let limit = if emitted.len() < 4 || gaps.is_empty() {
        usize::MAX
    } else {
        let mut sorted = gaps.clone();
        sorted.sort_unstable();
        let median = sorted[sorted.len() / 2];
        (median * 3).div_ceil(2).max(6)
    };
    let mut text = String::new();
    for (i, (step, c)) in emitted.iter().enumerate() {
        if let Some((prev, p)) = i.checked_sub(1).map(|j| &emitted[j])
            && p != " "
            && c != " "
            && step - prev >= limit
        {
            text.push(' ');
        }
        text.push_str(c);
    }
    text
}

/// The recognizer's characters, from its own metadata.
fn characters(s: &ort::session::Session) -> Result<Vec<String>, String> {
    static CHARS: OnceLock<Vec<String>> = OnceLock::new();
    if let Some(c) = CHARS.get() {
        return Ok(c.clone());
    }
    let list = s
        .metadata()
        .map_err(err)?
        .custom("character")
        .ok_or("the text model has no character list")?;
    Ok(CHARS
        .get_or_init(|| list.split('\n').map(str::to_string).collect())
        .clone())
}

/// The lines in `img`, read, in reading order; a line whose reading is
/// empty is left out.
pub fn read(img: &Image) -> Result<Vec<Line>, String> {
    let mut lines = Vec::new();
    for b in boxes(img)? {
        let (input, w) = crop(img, &b.quad);
        let (text, score) = with_session(&TEXT, REC, |s| {
            let chars = characters(s)?;
            let t = Tensor::from_array(([1usize, 3, REC_H, w], input)).map_err(err)?;
            let out = s.run(ort::inputs!["x" => t]).map_err(err)?;
            let (shape, d) = out[0].try_extract_tensor::<f32>().map_err(err)?;
            let (steps, classes) = (shape[1] as usize, shape[2] as usize);
            Ok(ctc(d, steps, classes, &chars))
        })?;
        if !text.trim().is_empty() {
            lines.push(Line {
                text: text.trim().to_string(),
                score,
                quad: b.quad,
            });
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slanted rectangle's points give back the rectangle.
    #[test]
    fn the_smallest_rectangle_is_found_for_a_slanted_one() {
        // 60 x 10, turned 30 degrees, around (100, 50).
        let (c, s) = (30f32.to_radians().cos(), 30f32.to_radians().sin());
        let mut pts = Vec::new();
        for i in 0..=60 {
            for j in 0..=10 {
                let (u, v) = (i as f32 - 30.0, j as f32 - 5.0);
                pts.push([100.0 + u * c - v * s, 50.0 + u * s + v * c]);
            }
        }
        let (center, _, [a, b]) = min_area_rect(&pts);
        assert!(
            (center[0] - 100.0).hypot(center[1] - 50.0) < 0.5,
            "{center:?}"
        );
        let (long, short) = (a.max(b), a.min(b));
        assert!(
            (long - 60.0).abs() < 0.5 && (short - 10.0).abs() < 0.5,
            "{a} {b}"
        );
    }

    /// Pieces are told apart, diagonal neighbors joining.
    #[test]
    fn pieces_of_the_map_are_found() {
        let (w, h) = (12, 6);
        let mut p = vec![0f32; w * h];
        for x in 1..4 {
            p[2 * w + x] = 0.9;
        }
        p[3 * w + 4] = 0.9; // diagonal to the first piece's end
        for x in 8..11 {
            p[w + x] = 0.9;
        }
        let c = components(&p, w, h, THRESHOLD);
        assert_eq!(c.len(), 2);
        let mut sizes: Vec<usize> = c.iter().map(Vec::len).collect();
        sizes.sort();
        assert_eq!(sizes, vec![3, 4]);
    }

    /// A line is found where the map has one, grown on every side, and
    /// scaled to the picture; a faint patch is not a line.
    #[test]
    fn a_line_is_grown_and_scaled() {
        let (w, h) = (64, 32);
        let mut p = vec![0f32; w * h];
        for y in 12..16 {
            for x in 10..40 {
                p[y * w + x] = 0.95;
            }
        }
        for y in 25..28 {
            for x in 50..60 {
                p[y * w + x] = 0.4; // below the mean's minimum
            }
        }
        let b = lines_in(&p, w, h, 2.0, 2.0);
        assert_eq!(b.len(), 1);
        let [x, y, bw, bh] = bounds(&b[0].quad);
        // The core is 30 x 4 (map pixels); grown by 30 * 4 * 1.6 / 68 = 2.8.
        assert!((bw as f32 - 2.0 * (30.0 + 5.6)).abs() < 4.0, "{bw}");
        assert!((bh as f32 - 2.0 * (4.0 + 5.6)).abs() < 4.0, "{bh}");
        assert!(x < 20 && y < 24 + 2, "{x} {y}");
    }

    /// Lines come top to bottom, each left to right, whatever order they
    /// were found in.
    #[test]
    fn lines_are_in_reading_order() {
        let at = |x: f32, y: f32| TextBox {
            quad: [[x, y], [x + 40.0, y], [x + 40.0, y + 10.0], [x, y + 10.0]],
            score: 1.0,
        };
        let order: Vec<[f32; 2]> = sorted(vec![at(100.0, 52.0), at(10.0, 50.0), at(10.0, 10.0)])
            .iter()
            .map(|b| b.quad[0])
            .collect();
        assert_eq!(order, vec![[10.0, 10.0], [10.0, 50.0], [100.0, 52.0]]);
    }

    /// A line is straightened: horizontal text keeps its shape, upright
    /// text is laid down, text turned upside down is turned back.
    #[test]
    fn a_line_is_laid_along_its_direction() {
        let flat = [[0.0, 0.0], [100.0, 0.0], [100.0, 20.0], [0.0, 20.0]];
        let (t, s, long, short) = frame(&flat);
        assert_eq!((t, s), ([1.0, 0.0], [-0.0, 1.0]));
        assert_eq!((long, short), (100.0, 20.0));
        // The same rectangle, its corners listed from the other end.
        let back = [[100.0, 20.0], [0.0, 20.0], [0.0, 0.0], [100.0, 0.0]];
        assert_eq!(frame(&back).0, [1.0, 0.0]);
        // Upright: 20 wide, 100 tall.
        let tall = [[0.0, 0.0], [20.0, 0.0], [20.0, 100.0], [0.0, 100.0]];
        let (t, s, long, _) = frame(&tall);
        assert_eq!((t, long), ([0.0, 1.0], 100.0));
        assert_eq!(s, [-1.0, 0.0]);
    }

    /// The crop of a bright bar on a dark picture is a bright bar across
    /// the crop's middle, 48 high.
    #[test]
    fn a_crop_is_the_line_straightened() {
        let mut img = Image::new(200, 100, [0, 0, 0]);
        for y in 40..60 {
            for x in 50..150 {
                img.set(x, y, [255, 255, 255]);
            }
        }
        let q = [[50.0, 40.0], [150.0, 40.0], [150.0, 60.0], [50.0, 60.0]];
        let (c, w) = crop(&img, &q);
        assert_eq!(c.len(), 3 * REC_H * w);
        assert!((w as f32 - REC_H as f32 * 5.0).abs() < 2.0, "{w}");
        assert!(
            c[REC_H / 2 * w + w / 2] > 0.9 && c[2 * w] > 0.9,
            "bright inside"
        );
        let tilted = [[40.0, 30.0], [160.0, 30.0], [160.0, 70.0], [40.0, 70.0]];
        let (c, w) = crop(&img, &tilted);
        assert!(
            c[0] < -0.9 && c[REC_H / 2 * w + w / 2] > 0.9,
            "dark margin, bright core"
        );
    }

    /// CTC: repeats merge, the blank separates a doubled letter, the last
    /// class is a space.
    #[test]
    fn ctc_reads_letters_blanks_and_spaces() {
        let chars: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        let classes = 5; // blank, a, b, c, space
        let step = |k: usize| {
            let mut r = vec![0.01f32; classes];
            r[k] = 0.9;
            r
        };
        // a a blank a b b space c  ->  "aab c"
        let seq = [1, 1, 0, 1, 2, 2, 4, 3];
        let probs: Vec<f32> = seq.iter().flat_map(|&k| step(k)).collect();
        let (text, score) = ctc(&probs, seq.len(), classes, &chars);
        assert_eq!(text, "aab c");
        assert!((score - 0.9).abs() < 1e-5);
        assert_eq!(ctc(&step(0), 1, classes, &chars), (String::new(), 0.0));
    }

    /// A space goes where two letters are a word's distance apart, not
    /// between letters of a word, not in a short line, and not twice.
    #[test]
    fn spaces_go_where_the_words_gap_is() {
        let at = |s: &str, steps: &[usize]| -> Vec<(usize, String)> {
            s.chars()
                .map(|c| c.to_string())
                .zip(steps.iter().copied())
                .map(|(c, t)| (t, c))
                .collect()
        };
        // Four steps a letter, then eight between the words.
        let e = at("hellothere", &[0, 4, 8, 12, 16, 24, 28, 32, 36, 40]);
        assert_eq!(with_spaces(&e), "hello there");
        // Evenly spaced: no space.
        let e = at("helloworld", &[0, 4, 8, 12, 16, 20, 24, 28, 32, 36]);
        assert_eq!(with_spaces(&e), "helloworld");
        // The gap must be six steps at least, whatever the median.
        let e = at("abcdefgh", &[0, 2, 4, 6, 8, 13, 15, 17]);
        assert_eq!(with_spaces(&e), "abcdefgh");
        // Too short to judge.
        assert_eq!(with_spaces(&at("ab", &[0, 20])), "ab");
        // The recognizer's own space is kept, and none is put beside it.
        let mut e = at("abcd", &[0, 4, 8, 12]);
        e.push((20, " ".into()));
        e.extend(at("ef", &[28, 32]));
        assert_eq!(with_spaces(&e), "abcd ef");
    }
}

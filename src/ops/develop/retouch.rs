//! Retouching: spot healing (automatic source, seamless blend) and
//! red-eye removal.

use crate::core::{Image, Rect};

/// One spot: center and radius in pixels.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

fn inside(img: &Image, x: i64, y: i64) -> bool {
    x >= 0 && y >= 0 && (x as usize) < img.w && (y as usize) < img.h
}

fn px(img: &Image, x: i64, y: i64) -> [f32; 3] {
    let x = x.clamp(0, img.w as i64 - 1) as usize;
    let y = y.clamp(0, img.h as i64 - 1) as usize;
    img.get(x, y).map(|v| v as f32)
}

/// How well the ring around the spot matches the ring around a candidate
/// source at offset (dx, dy) (mean squared difference; lower is better).
/// Candidates whose disk would read other spots are penalized.
fn ring_cost(img: &Image, s: Spot, dx: i64, dy: i64, avoid: &[Spot]) -> f32 {
    let (r0, r1) = (s.r, s.r * 1.5 + 2.0);
    let (cx, cy) = (s.x.round() as i64, s.y.round() as i64);
    let ext = r1.ceil() as i64;
    if !inside(img, cx + dx - ext, cy + dy - ext) || !inside(img, cx + dx + ext, cy + dy + ext) {
        return f32::INFINITY;
    }
    for o in avoid {
        let d = ((s.x + dx as f32 - o.x).powi(2) + (s.y + dy as f32 - o.y).powi(2)).sqrt();
        if d < s.r + o.r {
            return f32::INFINITY;
        }
    }
    let (mut sum, mut n) = (0f32, 0f32);
    let step = ((r1 / 12.0).floor() as i64).max(1);
    for y in (-ext..=ext).step_by(step as usize) {
        for x in (-ext..=ext).step_by(step as usize) {
            let d = ((x * x + y * y) as f32).sqrt();
            if d < r0 || d > r1 {
                continue;
            }
            let (a, b) = (px(img, cx + x, cy + y), px(img, cx + dx + x, cy + dy + y));
            sum += (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
            n += 1.0;
        }
    }
    if n == 0.0 { f32::INFINITY } else { sum / n }
}

/// The best source offset for a spot: candidates on rings around it.
pub fn find_source(img: &Image, s: Spot, avoid: &[Spot]) -> Option<(i64, i64)> {
    let mut best: Option<((i64, i64), f32)> = None;
    for k in 0..4 {
        let dist = s.r * (2.2 + 1.2 * k as f32);
        for a in 0..24 {
            let t = a as f32 / 24.0 * std::f32::consts::TAU;
            let (dx, dy) = (
                (dist * t.cos()).round() as i64,
                (dist * t.sin()).round() as i64,
            );
            let c = ring_cost(img, s, dx, dy, avoid) * (1.0 + 0.05 * k as f32); // nearer is likelier alike
            if c.is_finite() && best.is_none_or(|b| c < b.1) {
                best = Some(((dx, dy), c));
            }
        }
    }
    best.map(|b| b.0)
}

/// Heals one spot from `(dx, dy)` away: the source's texture with its
/// color fitted to the surroundings (the difference along the edge is
/// spread smoothly inside, i.e. a seamless, Poisson-style blend).
pub fn heal_from(img: &mut Image, s: Spot, dx: i64, dy: i64) {
    let r = s.r.max(1.0);
    let ext = r.ceil() as i64 + 1;
    let (cx, cy) = (s.x.round() as i64, s.y.round() as i64);
    let n = (2 * ext + 1) as usize;
    let idx = |x: i64, y: i64| ((y + ext) as usize) * n + (x + ext) as usize;
    // Unknowns: the disk. Boundary: the pixels just outside.
    let (iw, ih) = (img.w as i64, img.h as i64);
    let in_disk = move |x: i64, y: i64| {
        let (gx, gy) = (cx + x, cy + y);
        ((x * x + y * y) as f32).sqrt() <= r && gx >= 0 && gy >= 0 && gx < iw && gy < ih
    };
    let mut diff = vec![[0f32; 3]; n * n];
    let mut known = vec![false; n * n];
    for y in -ext..=ext {
        for x in -ext..=ext {
            if !in_disk(x, y) {
                let (t, s2) = (px(img, cx + x, cy + y), px(img, cx + dx + x, cy + dy + y));
                diff[idx(x, y)] = [t[0] - s2[0], t[1] - s2[1], t[2] - s2[2]];
                known[idx(x, y)] = true;
            }
        }
    }
    // Start inside from the mean of the boundary, then relax (SOR).
    let mean = {
        let (mut m, mut k) = ([0f32; 3], 0f32);
        for i in 0..n * n {
            if known[i] {
                for c in 0..3 {
                    m[c] += diff[i][c];
                }
                k += 1.0;
            }
        }
        m.map(|v| v / k.max(1.0))
    };
    for i in 0..n * n {
        if !known[i] {
            diff[i] = mean;
        }
    }
    let iterations = (r as usize * 8).clamp(60, 1500);
    for _ in 0..iterations {
        let mut change = 0f32;
        for y in -ext + 1..ext {
            for x in -ext + 1..ext {
                let i = idx(x, y);
                if known[i] {
                    continue;
                }
                for c in 0..3 {
                    let avg = (diff[idx(x - 1, y)][c]
                        + diff[idx(x + 1, y)][c]
                        + diff[idx(x, y - 1)][c]
                        + diff[idx(x, y + 1)][c])
                        / 4.0;
                    let v = diff[i][c] + 1.9 * (avg - diff[i][c]);
                    change = change.max((v - diff[i][c]).abs());
                    diff[i][c] = v;
                }
            }
        }
        if change < 0.05 {
            break;
        }
    }
    for y in -ext..=ext {
        for x in -ext..=ext {
            if !in_disk(x, y) {
                continue;
            }
            let s2 = px(img, cx + dx + x, cy + dy + y);
            let d = diff[idx(x, y)];
            let v: [u8; 3] =
                std::array::from_fn(|c| (s2[c] + d[c]).round().clamp(0.0, 255.0) as u8);
            img.set((cx + x) as usize, (cy + y) as usize, v);
        }
    }
}

/// Heals every spot, each from the best nearby source. Returns how many
/// found a source.
pub fn heal(src: &Image, spots: &[Spot]) -> (Image, usize) {
    let mut out = src.clone();
    let mut healed = 0;
    for (k, s) in spots.iter().enumerate() {
        let others: Vec<Spot> = spots
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != k)
            .map(|(_, o)| *o)
            .collect();
        if let Some((dx, dy)) = find_source(&out, *s, &others) {
            heal_from(&mut out, *s, dx, dy);
            healed += 1;
        }
    }
    (out, healed)
}

/// Removes red eye in `roi`: round, strongly red blobs of pupil size lose
/// their red (the catchlight stays).
pub fn red_eye(src: &Image, roi: Rect) -> Image {
    let mut out = src.clone();
    if roi.is_empty() {
        return out;
    }
    let (w, h) = (roi.w, roi.h);
    // Redness: how much red exceeds the other two.
    let red: Vec<bool> = (0..w * h)
        .map(|i| {
            let p = src.get(roi.x + i % w, roi.y + i / w).map(|v| v as i32);
            let rest = (p[1] + p[2]) / 2;
            // UX-94: a pupil is far redder than any brown iris
            // ((120, 70, 40) differs by 65, a red pupil by 140 or more),
            // so the iris is not taken along.
            p[0] > 80 && p[0] - rest > 85 && p[0] as f32 > 1.8 * rest as f32
        })
        .collect();
    // Connected blobs (4-connected).
    let mut label = vec![0u32; w * h];
    let mut next = 0u32;
    let img_area = (src.w * src.h) as f32;
    for start in 0..w * h {
        if !red[start] || label[start] != 0 {
            continue;
        }
        next += 1;
        let mut stack = vec![start];
        let mut members = Vec::new();
        label[start] = next;
        while let Some(i) = stack.pop() {
            members.push(i);
            let (x, y) = (i % w, i / w);
            let mut push = |j: usize| {
                if red[j] && label[j] == 0 {
                    label[j] = next;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < w {
                push(i + 1);
            }
            if y > 0 {
                push(i - w);
            }
            if y + 1 < h {
                push(i + w);
            }
        }
        // Pupil-like: round enough and not too large.
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
        for &i in &members {
            x0 = x0.min(i % w);
            x1 = x1.max(i % w);
            y0 = y0.min(i / w);
            y1 = y1.max(i / w);
        }
        let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
        let fill = members.len() as f32 / (bw * bh);
        let round = bw / bh > 0.5 && bw / bh < 2.0 && fill > 0.45;
        // Pupil-sized: under 1 % of the picture, or (around eyes the user
        // selected) under half the selection.
        let limit = if roi.w * roi.h < src.w * src.h {
            (roi.w * roi.h) as f32 * 0.5
        } else {
            img_area * 0.01
        };
        let small = (members.len() as f32) < limit && members.len() >= 4;
        if !(round && small) {
            continue;
        }
        // Fix the blob and a 1-pixel rim (soft edge).
        let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
        let rad = bw.max(bh) / 2.0 + 1.5;
        for y in y0.saturating_sub(2)..(y1 + 3).min(h) {
            for x in x0.saturating_sub(2)..(x1 + 3).min(w) {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                let k = ((rad - d) / 1.5).clamp(0.0, 1.0);
                if k <= 0.0 {
                    continue;
                }
                let (gx, gy) = (roi.x + x, roi.y + y);
                let p = src.get(gx, gy).map(|v| v as f32);
                let rest = (p[1] + p[2]) / 2.0;
                if p[0] <= rest {
                    continue;
                }
                // Red becomes the darker of the other two: a dark pupil.
                let nr = p[0] + (rest.min(p[0]) * 0.9 - p[0]) * k;
                out.set(gx, gy, [nr.round() as u8, p[1] as u8, p[2] as u8]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let v = 120.0 + 30.0 * ((x as f32 / 7.0).sin() * (y as f32 / 9.0).cos());
                img.set(x, y, [v as u8, (v * 0.8) as u8, (v * 0.6) as u8]);
            }
        }
        img
    }

    #[test]
    fn a_blemish_disappears_into_its_surroundings() {
        let clean = texture(160, 120);
        let mut img = clean.clone();
        for y in 55..66 {
            for x in 75..86 {
                img.set(x, y, [20, 20, 20]); // a dark spot
            }
        }
        let (out, n) = heal(
            &img,
            &[Spot {
                x: 80.0,
                y: 60.0,
                r: 9.0,
            }],
        );
        assert_eq!(n, 1);
        let err = |a: &Image| {
            let mut e = 0f32;
            for y in 55..66 {
                for x in 75..86 {
                    e += (a.get(x, y)[0] as f32 - clean.get(x, y)[0] as f32).abs();
                }
            }
            e / 121.0
        };
        assert!(err(&img) > 50.0);
        assert!(err(&out) < 20.0, "mean error {}", err(&out));
        // Nothing outside the spot changes.
        assert_eq!(out.get(10, 10), img.get(10, 10));
    }

    #[test]
    fn healing_at_the_edge_does_not_panic() {
        let img = texture(30, 20);
        for s in [
            Spot {
                x: 0.0,
                y: 0.0,
                r: 5.0,
            },
            Spot {
                x: 29.0,
                y: 19.0,
                r: 40.0,
            },
            Spot {
                x: 15.0,
                y: 10.0,
                r: 0.5,
            },
        ] {
            let _ = heal(&img, &[s]);
        }
    }

    /// UX-94: the brown iris around a red pupil keeps its color.
    #[test]
    fn red_eye_spares_the_iris_around_the_pupil() {
        let mut img = Image::new(300, 240, [205, 160, 135]); // skin
        let disc = |img: &mut Image, r: f32, c: [u8; 3]| {
            for y in 0..240usize {
                for x in 0..300usize {
                    let d = ((x as f32 - 150.0).powi(2) + (y as f32 - 120.0).powi(2)).sqrt();
                    if d <= r {
                        img.set(x, y, c);
                    }
                }
            }
        };
        disc(&mut img, 24.0, [235, 235, 235]); // the white of the eye
        disc(&mut img, 16.0, [120, 70, 40]); // brown iris
        disc(&mut img, 7.0, [215, 25, 25]); // red pupil
        img.set(148, 118, [255, 255, 255]); // catchlight
        let out = red_eye(&img, img.rect());
        assert!(
            out.get(150, 122)[0] < 60,
            "pupil no longer red: {:?}",
            out.get(150, 122)
        );
        assert_eq!(out.get(148, 118), [255, 255, 255], "catchlight stays");
        for (x, y) in [(150, 108), (162, 120), (150, 133), (138, 120), (160, 110)] {
            assert_eq!(
                out.get(x, y),
                [120, 70, 40],
                "iris at ({x}, {y}) keeps its color"
            );
        }
        assert_eq!(out.get(150, 100), [235, 235, 235]);
    }

    #[test]
    fn red_eye_darkens_red_pupils_only() {
        let mut img = Image::new(300, 200, [200, 170, 150]); // skin
        for y in 10..18 {
            for x in 10..18 {
                img.set(x, y, [210, 40, 40]); // red pupil
            }
        }
        for y in 0..200 {
            for x in 200..300 {
                img.set(x, y, [220, 30, 30]); // a big red sweater, not an eye
            }
        }
        img.set(13, 13, [255, 255, 255]); // catchlight
        let out = red_eye(&img, img.rect());
        let p = out.get(14, 14);
        assert!(p[0] < 60, "pupil no longer red: {p:?}");
        assert_eq!(out.get(13, 13), [255, 255, 255]);
        assert_eq!(out.get(250, 15), [220, 30, 30], "large areas are not eyes");
        // Around a selected eye, the pupil may fill much of the selection.
        let tight = red_eye(
            &img,
            Rect {
                x: 8,
                y: 8,
                w: 12,
                h: 12,
            },
        );
        assert!(tight.get(14, 14)[0] < 60);
        assert_eq!(out.get(30, 5), [200, 170, 150]);
    }
}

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

/// How red a pixel is: its red above the larger of the other two.
fn redness(p: [u8; 3]) -> i32 {
    i32::from(p[0]) - i32::from(p[1].max(p[2]))
}

/// A red pupil: its pixels (index into the picture) and the redness of its
/// reddest pixel.
struct Pupil {
    pixels: Vec<usize>,
    peak: i32,
}

/// Grows the red area from `seed`: its neighbors at least `floor` red (and
/// not dark enough to be shadow), within `window` (x0, y0, x1, y1, inclusive
/// of x0, y0 and exclusive of x1, y1), never more than `cap` pixels.
fn grow(
    src: &Image,
    seed: (usize, usize),
    floor: i32,
    window: (usize, usize, usize, usize),
    cap: usize,
    seen: &mut [bool],
) -> Option<Vec<usize>> {
    let (x0, y0, x1, y1) = window;
    let mut stack = vec![seed];
    let mut out = Vec::new();
    seen[seed.1 * src.w + seed.0] = true;
    while let Some((x, y)) = stack.pop() {
        out.push(y * src.w + x);
        if out.len() > cap {
            return None;
        }
        for (dx, dy) in [
            (-1i64, -1i64),
            (0, -1),
            (1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ] {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            if nx < x0 as i64 || ny < y0 as i64 || nx >= x1 as i64 || ny >= y1 as i64 {
                continue;
            }
            let (nx, ny) = (nx as usize, ny as usize);
            let at = ny * src.w + nx;
            if seen[at] {
                continue;
            }
            let p = src.get(nx, ny);
            if redness(p) >= floor && p[0] >= 50 {
                seen[at] = true;
                stack.push((nx, ny));
            }
        }
    }
    Some(out)
}

/// UX-332: the red pupil nearest a click at (`cx`, `cy`), looked for within
/// `reach` pixels: the reddest pixel near it, then every connected pixel
/// that is at least about six tenths as red (the threshold follows the pupil, so
/// a dull red one is found as well as a vivid one). `None` where nothing is
/// red enough.
fn pupil_at(src: &Image, cx: f32, cy: f32, reach: f32) -> Option<Pupil> {
    let reach = reach.max(2.0);
    let x0 = (cx - reach).floor().max(0.0) as usize;
    let y0 = (cy - reach).floor().max(0.0) as usize;
    let x1 = ((cx + reach).ceil() as usize + 1).min(src.w);
    let y1 = ((cy + reach).ceil() as usize + 1).min(src.h);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    // The seed: reddest, preferring what is near the click.
    let mut best: Option<((usize, usize), f32)> = None;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = src.get(x, y);
            let r = redness(p);
            if r < 60 || p[0] < 90 {
                continue;
            }
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            let score = r as f32 - 40.0 * (d / reach).min(1.5);
            if best.is_none_or(|(_, b)| score > b) {
                best = Some(((x, y), score));
            }
        }
    }
    let (seed, _) = best?;
    let peak = redness(src.get(seed.0, seed.1));
    let floor = ((peak as f32 * 0.6).round() as i32).max(35);
    let mut seen = vec![false; src.w * src.h];
    let area = (x1 - x0) * (y1 - y0);
    let pixels = grow(src, seed, floor, (x0, y0, x1, y1), area * 9 / 10, &mut seen)?;
    (pixels.len() >= 3).then_some(Pupil { pixels, peak })
}

/// UX-332: replaces the red of `pupil` by a dark neutral, `darkness` from 0
/// to 1 (how dark). Pixels that are not red (the catchlight) keep what they
/// are, and the red falls away toward the edge so there is no rim.
fn fix_pupil(src: &Image, out: &mut Image, pupil: &Pupil, darkness: f32) {
    let floor = ((pupil.peak as f32 * 0.6).round() as i32).max(35) as f32;
    let mut touch = |x: usize, y: usize, scale: f32| {
        let p = src.get(x, y);
        let red = redness(p) as f32;
        let k = ((red - 0.5 * floor) / (0.5 * floor)).clamp(0.0, 1.0) * scale;
        if k <= 0.0 {
            return;
        }
        let dark = f32::from(p[1].min(p[2])) * (1.0 - 0.55 * darkness);
        let q = out.get(x, y);
        out.set(
            x,
            y,
            [0, 1, 2].map(|c| (f32::from(q[c]) + (dark - f32::from(q[c])) * k).round() as u8),
        );
    };
    let mut member = vec![false; src.w * src.h];
    for &i in &pupil.pixels {
        member[i] = true;
        touch(i % src.w, i / src.w, 1.0);
    }
    // One pixel around it, only where it is about as red.
    for &i in &pupil.pixels {
        let (x, y) = ((i % src.w) as i64, (i / src.w) as i64);
        for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= src.w as i64 || ny >= src.h as i64 {
                continue;
            }
            let at = ny as usize * src.w + nx as usize;
            if !member[at] {
                member[at] = true;
                let near = redness(src.get(nx as usize, ny as usize)) as f32;
                if near >= 0.8 * floor {
                    touch(nx as usize, ny as usize, 0.6);
                }
            }
        }
    }
}

/// UX-332: the pupils to fix without clicks: round red areas of pupil size,
/// each with less red around it than in it (a red object or a red letter
/// has as much around it, or is not round).
fn find_pupils(src: &Image, roi: Rect) -> Vec<Pupil> {
    let mut found = Vec::new();
    let mut seen = vec![false; src.w * src.h];
    let img_area = (src.w * src.h) as f32;
    let limit = if roi.w * roi.h < src.w * src.h {
        (roi.w * roi.h) as f32 * 0.5
    } else {
        img_area * 0.01
    };
    let window = (roi.x, roi.y, roi.x + roi.w, roi.y + roi.h);
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let p = src.get(x, y);
            if seen[y * src.w + x] || redness(p) < 60 || p[0] < 90 {
                continue;
            }
            let peak = redness(p);
            let floor = ((peak as f32 * 0.6).round() as i32).max(35);
            let Some(pixels) = grow(src, (x, y), floor, window, limit as usize + 1, &mut seen)
            else {
                continue;
            };
            if pixels.len() < 4 || pixels.len() as f32 >= limit {
                continue;
            }
            // Round enough, and filled.
            let (mut bx0, mut bx1, mut by0, mut by1) = (usize::MAX, 0, usize::MAX, 0);
            let (mut sx, mut sy) = (0.0f32, 0.0f32);
            for &i in &pixels {
                let (px, py) = (i % src.w, i / src.w);
                bx0 = bx0.min(px);
                bx1 = bx1.max(px);
                by0 = by0.min(py);
                by1 = by1.max(py);
                sx += px as f32;
                sy += py as f32;
            }
            let (bw, bh) = ((bx1 - bx0 + 1) as f32, (by1 - by0 + 1) as f32);
            let fill = pixels.len() as f32 / (bw * bh);
            if !(bw / bh > 0.5 && bw / bh < 2.0 && fill > 0.45) {
                continue;
            }
            // Less red around it than in it.
            let n = pixels.len() as f32;
            let (mx, my) = (sx / n, sy / n);
            let rad = (n / std::f32::consts::PI).sqrt();
            let inner = pixels
                .iter()
                .map(|&i| redness(src.get(i % src.w, i / src.w)) as f32)
                .sum::<f32>()
                / n;
            let (mut ring, mut count) = (0.0f32, 0.0f32);
            let (r0, r1) = (rad + 2.0, rad + 5.0);
            let reach = r1.ceil() as i64;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let d = ((dx * dx + dy * dy) as f32).sqrt();
                    if d < r0 || d > r1 {
                        continue;
                    }
                    let (px, py) = (mx.round() as i64 + dx, my.round() as i64 + dy);
                    if px < 0 || py < 0 || px >= src.w as i64 || py >= src.h as i64 {
                        continue;
                    }
                    ring += redness(src.get(px as usize, py as usize)).max(0) as f32;
                    count += 1.0;
                }
            }
            if count > 0.0 && ring / count > 0.45 * inner {
                continue;
            }
            found.push(Pupil { pixels, peak });
        }
    }
    found
}

/// Removes red eye. Given `spots` (a click is the search radius around it)
/// each red pupil near one is fixed (UX-332); with none, the round red
/// pupils in `roi` are looked for. `darkness` (0 to 1) says how dark the
/// pupil becomes (the catchlight stays).
pub fn red_eye(src: &Image, roi: Rect, spots: &[Spot], darkness: f32) -> Image {
    let mut out = src.clone();
    if roi.is_empty() {
        return out;
    }
    let darkness = darkness.clamp(0.0, 1.0);
    if spots.is_empty() {
        for pupil in find_pupils(src, roi) {
            fix_pupil(src, &mut out, &pupil, darkness);
        }
        return out;
    }
    for s in spots {
        if let Some(pupil) = pupil_at(src, s.x, s.y, s.r) {
            fix_pupil(src, &mut out, &pupil, darkness);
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
        let out = red_eye(&img, img.rect(), &[], 0.6);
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
        let out = red_eye(&img, img.rect(), &[], 0.6);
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
            &[],
            0.6,
        );
        assert!(tight.get(14, 14)[0] < 60);
        assert_eq!(out.get(30, 5), [200, 170, 150]);
    }
    /// An eye on skin: white, a brown iris, a pupil of the color given.
    fn eye(pupil: [u8; 3], r: f32) -> Image {
        let mut img = Image::new(300, 240, [205, 160, 135]);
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
        disc(&mut img, 24.0, [235, 235, 235]);
        disc(&mut img, 16.0, [120, 70, 40]);
        disc(&mut img, r, pupil);
        img.set(148, 118, [255, 255, 255]);
        img
    }

    /// UX-332: a click finds the pupil, vivid or dull, within the radius,
    /// and leaves the iris and the catchlight alone.
    #[test]
    fn a_click_fixes_the_pupil_it_is_near() {
        for pupil in [[215, 25, 25], [150, 60, 55]] {
            let img = eye(pupil, 7.0);
            // A click a few pixels off the pupil, with room to look.
            let spot = Spot {
                x: 156.0,
                y: 126.0,
                r: 14.0,
            };
            let out = red_eye(&img, img.rect(), &[spot], 0.6);
            let p = out.get(150, 122);
            assert!(
                p[0] < 70 && p[0].abs_diff(p[1]) < 20,
                "{pupil:?} became {p:?}"
            );
            assert_eq!(out.get(148, 118), [255, 255, 255], "catchlight stays");
            assert_eq!(out.get(162, 120), [120, 70, 40], "iris keeps its color");
            assert_eq!(out.get(150, 100), [235, 235, 235]);
        }
    }

    /// UX-332: a click where nothing is red, or too far from the pupil,
    /// changes nothing.
    #[test]
    fn a_click_away_from_a_pupil_changes_nothing() {
        let img = eye([215, 25, 25], 7.0);
        for (x, y, r) in [
            (40.0, 40.0, 20.0),
            (150.0, 160.0, 12.0),
            (150.0, 100.0, 6.0),
        ] {
            let out = red_eye(&img, img.rect(), &[Spot { x, y, r }], 0.6);
            assert_eq!(out.px, img.px, "click at ({x}, {y}) radius {r}");
        }
    }

    /// UX-332: how dark the pupil becomes follows the setting.
    #[test]
    fn the_pupil_darkness_is_a_setting() {
        let img = eye([200, 50, 50], 7.0);
        let spot = Spot {
            x: 150.0,
            y: 120.0,
            r: 12.0,
        };
        let pale = red_eye(&img, img.rect(), &[spot], 0.0).get(150, 122)[0];
        let dark = red_eye(&img, img.rect(), &[spot], 1.0).get(150, 122)[0];
        assert!(dark < pale, "{dark} against {pale}");
        assert!(pale <= 50 && dark >= 10, "{pale} {dark}");
    }

    /// UX-332: looking for pupils itself, it leaves alone what only looks
    /// red: a red date stamp's thin strokes, and orange specks on sand
    /// that is nearly as red as they are.
    #[test]
    fn looking_by_itself_it_leaves_red_things_alone() {
        let mut img = Image::new(240, 160, [190, 135, 90]); // sand
        // Orange specks, round, 4 pixels across.
        for k in 0..30usize {
            let (cx, cy) = (12 + (k * 37) % 210, 10 + (k * 53) % 110);
            for y in cy..cy + 4 {
                for x in cx..cx + 4 {
                    img.set(x, y, [225, 130, 80]);
                }
            }
        }
        // A red stamp: strokes two pixels wide.
        for y in 140..154 {
            for x in 20..22 {
                img.set(x, y, [235, 30, 30]);
            }
        }
        for x in 20..60 {
            img.set(x, 140, [235, 30, 30]);
            img.set(x, 141, [235, 30, 30]);
        }
        let out = red_eye(&img, img.rect(), &[], 0.6);
        assert_eq!(out.px, img.px, "nothing changed");
        // The same picture with a real red pupil on it: only that is fixed.
        let mut with_eye = img.clone();
        for y in 70..80 {
            for x in 100..110 {
                let d = ((x as f32 - 104.5).powi(2) + (y as f32 - 74.5).powi(2)).sqrt();
                if d <= 4.5 {
                    with_eye.set(x, y, [215, 25, 25]);
                }
            }
        }
        let out = red_eye(&with_eye, with_eye.rect(), &[], 0.6);
        assert!(out.get(104, 74)[0] < 70, "{:?}", out.get(104, 74));
        let changed = out
            .px
            .iter()
            .zip(&with_eye.px)
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed < 120, "{changed} pixels changed");
    }
}

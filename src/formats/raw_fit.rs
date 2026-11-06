//! Colors for a camera RAW file that carries no color matrix: the matrix is
//! fitted to the file's own full-size JPEG preview (what the camera made of
//! the same mosaic), held lightly toward a typical matrix of the maker. The
//! pattern of the mosaic is found from the picture where the file does not
//! say. Shared by the Canon, Nikon and Sony readers.

use super::raw::{M3, Raw, apply, inverse};

/// The level at which a white (the camera's neutral, which the matrix
/// maps to gray) clips in each color, so a clipped pixel stays neutral.
pub(super) fn clip_levels(m: M3) -> [f64; 3] {
    let Some(inv) = inverse(m) else {
        return [1.0; 3];
    };
    let n = apply(inv, [1.0, 1.0, 1.0]);
    let big = n.iter().cloned().fold(0.0, f64::max);
    if n.iter().all(|&v| v > 0.01) && big > 0.0 {
        n.map(|v| v / big)
    } else {
        [1.0; 3]
    }
}

fn srgb_to_linear(v: u8) -> f64 {
    let c = v as f64 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// With no preview to learn from: the typical matrix, a daylight white
/// balance, and an exposure that puts the picture's mean at middle gray.
pub(super) fn typical(raw: &Raw, prior: M3) -> M3 {
    let (y0, x0, y1, x1) = raw.crop;
    let p = &raw.plane;
    let (mut sum, mut n) = (0f64, 0f64);
    for y in (y0..y1).step_by(7) {
        for x in (x0..x1).step_by(5) {
            let i = (y & 1) * 2 + (x & 1);
            let v = (p.data[y * p.w + x] as f64 - raw.black[i]) / (raw.white - raw.black[i]);
            sum += v.max(0.0);
            n += 1.0;
        }
    }
    // The mean of the mosaic is about the mean of the colors before balance;
    // the balance raises red and blue (about 2 and 1.6 times green).
    let mean = (sum / n.max(1.0)).max(1e-4) * 1.5;
    let exposure = 0.18 / mean;
    let gains = [2.0, 1.0, 1.6].map(|g| g * exposure);
    let mut m = prior;
    for row in m.iter_mut() {
        for (c, v) in row.iter_mut().enumerate() {
            *v *= gains[c];
        }
    }
    m
}

/// The four ways red, green, green, blue can sit in a 2 x 2 cell of the
/// mosaic, by position (row * 2 + column) from the mosaic's own corner. The
/// cameras differ, and the file does not say.
pub(super) const PATTERNS: [[u8; 4]; 4] = [[0, 1, 1, 2], [1, 0, 2, 1], [1, 2, 0, 1], [2, 1, 1, 0]];

/// The classes of an X-Trans mosaic (`Raw::xtrans`): the three colors, the
/// fourth class green again, so the fit treats it as a cell of four.
pub(super) const XTRANS_CLASSES: [u8; 4] = [0, 1, 2, 1];

/// The picture and its preview reduced to blocks: the mean of each of the
/// four mosaic positions (black off, 0..1), the preview's linear color, and
/// whether the block has a clipped sample.
struct Blocks {
    classes: Vec<[f64; 4]>,
    want: Vec<[f64; 3]>,
    clipped: Vec<bool>,
}

fn blocks(raw: &Raw, prev: &image::RgbImage) -> Option<Blocks> {
    let (y0, x0, y1, x1) = raw.crop;
    let (aw, ah) = (x1 - x0, y1 - y0);
    // Blocks of whole cells, so every class is in each: 2 x 2, or on an
    // X-Trans sensor a multiple of 6.
    let k = match raw.xtrans {
        Some(_) => (aw / 400).max(6) / 6 * 6,
        None => ((aw / 400).max(2)) & !1,
    };
    let (bw, bh) = (aw / k, ah / k);
    if bw < 8 || bh < 8 || prev.width() < 8 || prev.height() < 8 {
        return None;
    }
    let p = &raw.plane;
    let mut classes = vec![[0f64; 4]; bw * bh];
    let mut clipped = vec![false; bw * bh];
    // A sample's class: its place in the 2 x 2 cell, or, on an X-Trans
    // sensor, its color (the second green class is given green's mean).
    let class = |sx: usize, sy: usize| match &raw.xtrans {
        Some(cell) => cell[sy % 6][sx % 6] as usize,
        None => (sy & 1) * 2 + (sx & 1),
    };
    for by in 0..bh {
        for bx in 0..bw {
            let (mut s, mut n) = ([0f64; 4], [0f64; 4]);
            for y in by * k..(by + 1) * k {
                for x in bx * k..(bx + 1) * k {
                    let (sx, sy) = (x + x0, y + y0);
                    let i = class(sx, sy);
                    let b = raw.black[(sy & 1) * 2 + (sx & 1)];
                    let v = (p.data[sy * p.w + sx] as f64 - b) / (raw.white - b);
                    s[i] += v.max(0.0);
                    n[i] += 1.0;
                    if v >= 0.98 {
                        clipped[by * bw + bx] = true;
                    }
                }
            }
            let mut c = [0f64; 4];
            for i in 0..4 {
                c[i] = if n[i] > 0.0 { s[i] / n[i] } else { 0.0 };
            }
            if raw.xtrans.is_some() {
                c[3] = c[1];
            }
            classes[by * bw + bx] = c;
        }
    }
    // The preview, in linear light, averaged over the same blocks.
    let lut: Vec<f64> = (0..=255u8).map(srgb_to_linear).collect();
    let (pw, ph) = (prev.width() as usize, prev.height() as usize);
    let mut want = vec![[0f64; 3]; bw * bh];
    for by in 0..bh {
        let (ya, yb) = (by * ph / bh, ((by + 1) * ph / bh).max(by * ph / bh + 1));
        for bx in 0..bw {
            let (xa, xb) = (bx * pw / bw, ((bx + 1) * pw / bw).max(bx * pw / bw + 1));
            let mut s = [0f64; 3];
            for y in ya..yb.min(ph) {
                for x in xa..xb.min(pw) {
                    let px = prev.get_pixel(x as u32, y as u32).0;
                    for c in 0..3 {
                        s[c] += lut[px[c] as usize];
                    }
                }
            }
            let n = ((yb.min(ph) - ya) * (xb.min(pw) - xa)).max(1) as f64;
            want[by * bw + bx] = [s[0] / n, s[1] / n, s[2] / n];
        }
    }
    Some(Blocks {
        classes,
        want,
        clipped,
    })
}

/// The camera's three colors of a block for a pattern.
fn colors(classes: &[f64; 4], pattern: &[u8; 4]) -> [f64; 3] {
    let (mut s, mut n) = ([0f64; 3], [0f64; 3]);
    for (i, &c) in pattern.iter().enumerate() {
        s[c as usize] += classes[i];
        n[c as usize] += 1.0;
    }
    [s[0] / n[0], s[1] / n[1], s[2] / n[2]]
}

/// What a pattern's colors add up to over the usable blocks.
struct Sums {
    ata: [[f64; 3]; 3],
    atb: [[f64; 3]; 3],
    sa: [f64; 3],
    sb: [f64; 3],
    sbb: f64,
}

fn sums(b: &Blocks, usable: &[usize], pattern: &[u8; 4]) -> Sums {
    let mut t = Sums {
        ata: [[0.0; 3]; 3],
        atb: [[0.0; 3]; 3],
        sa: [0.0; 3],
        sb: [0.0; 3],
        sbb: 0.0,
    };
    for &i in usable {
        let (a, w) = (colors(&b.classes[i], pattern), b.want[i]);
        for r in 0..3 {
            for c in 0..3 {
                t.ata[r][c] += a[r] * a[c];
                t.atb[r][c] += a[r] * w[c];
            }
            t.sa[r] += a[r];
            t.sb[r] += w[r];
            t.sbb += w[r] * w[r];
        }
    }
    t
}

/// The white balance alone: the three gains that, with the typical Canon
/// matrix after them, come closest to the preview, and what is left over.
fn gains_and_residual(t: &Sums, prior: M3) -> Option<([f64; 3], f64)> {
    let g = prior;
    let mut nm = [[0f64; 3]; 3];
    let mut rv = [0f64; 3];
    for c in 0..3 {
        for d in 0..3 {
            let gg: f64 = (0..3).map(|k| g[k][c] * g[k][d]).sum();
            nm[c][d] = t.ata[c][d] * gg;
        }
        rv[c] = (0..3).map(|k| g[k][c] * t.atb[c][k]).sum();
    }
    let w = apply(inverse(nm)?, rv);
    if !w.iter().all(|v| v.is_finite() && *v > 0.0) {
        return None;
    }
    let resid = t.sbb - (0..3).map(|c| rv[c] * w[c]).sum::<f64>();
    Some((w, resid))
}

/// The pattern of the mosaic and the matrix from its colors (0..1, the
/// black level off) to linear sRGB that turns it into what the camera's own
/// JPEG shows. The pattern is the one whose rigid fit (white balance only)
/// leaves the least; the matrix is least squares over the mid-tone blocks of
/// both pictures, held (lightly) toward the typical Canon matrix with that
/// white balance, so a picture with little color keeps the typical colors.
pub(super) fn fit_colors(
    raw: &Raw,
    preview: Option<&image::RgbImage>,
    prior: M3,
    known: Option<[u8; 4]>,
) -> ([u8; 4], M3) {
    let Some(b) = preview.and_then(|p| blocks(raw, p)) else {
        return (known.unwrap_or(PATTERNS[0]), typical(raw, prior));
    };
    // Blocks neither dark, bright nor clipped, in the picture and the preview;
    // not a preview channel at zero (a color outside sRGB is cut there, and
    // what the camera saw is not what the preview says).
    let usable: Vec<usize> = (0..b.classes.len())
        .filter(|&i| {
            let ma = b.classes[i].iter().cloned().fold(0.0, f64::max);
            let w = b.want[i];
            let (mb, mn) = (
                w.iter().cloned().fold(0.0, f64::max),
                w.iter().cloned().fold(1.0, f64::min),
            );
            !b.clipped[i] && (0.02..0.8).contains(&ma) && (0.02..0.95).contains(&mb) && mn >= 0.004
        })
        .collect();
    if usable.len() < 200 {
        return (known.unwrap_or(PATTERNS[0]), typical(raw, prior));
    }
    // Green is the brightest color of a mosaic, and it is on one diagonal of
    // the cell: that is read from the levels (the fit's free gains could
    // explain either away). Red against blue is left to the fit.
    let mut level = [0f64; 4];
    for &i in &usable {
        for (c, l) in level.iter_mut().enumerate() {
            *l += b.classes[i][c];
        }
    }
    let green_on_anti = level[1] + level[2] >= level[0] + level[3];
    let mut best: Option<(usize, f64)> = None;
    // An X-Trans mosaic has its one arrangement of classes.
    let candidates: Vec<[u8; 4]> = match known {
        Some(k) if k == XTRANS_CLASSES => vec![k],
        _ => PATTERNS.to_vec(),
    };
    for (k, pattern) in candidates.iter().enumerate() {
        // Patterns 0 and 3 have green on the anti-diagonal, 1 and 2 on the main.
        // (A pattern the file gives is not second-guessed.)
        if candidates.len() == 4
            && known.map_or((k == 0 || k == 3) != green_on_anti, |kn| kn != *pattern)
        {
            continue;
        }
        if let Some((_, resid)) = gains_and_residual(&sums(&b, &usable, pattern), prior)
            && best.is_none_or(|(_, r)| resid < r)
        {
            best = Some((k, resid));
        }
    }
    let Some((k, _)) = best else {
        return (known.unwrap_or(PATTERNS[0]), typical(raw, prior));
    };
    let pattern = candidates[k];
    let t = sums(&b, &usable, &pattern);
    let gray = [0, 1, 2].map(|c| {
        if t.sa[c] > 0.0 {
            t.sb[c] / t.sa[c]
        } else {
            1.0
        }
    });
    let gains = gains_and_residual(&t, prior).map_or(gray, |(w, _)| w);
    let g = prior;
    let mut prior = [[0f64; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            prior[r][c] = g[r][c] * gains[c];
        }
    }
    let lambda = 0.005 * (t.ata[0][0] + t.ata[1][1] + t.ata[2][2]) / 3.0;
    let mut reg = t.ata;
    for (c, row) in reg.iter_mut().enumerate() {
        row[c] += lambda;
    }
    let Some(inv) = inverse(reg) else {
        return (pattern, prior);
    };
    // Row r of the result maps the camera's colors to output r.
    let mut out = [[0f64; 3]; 3];
    for r in 0..3 {
        let rhs = [0, 1, 2].map(|c| t.atb[c][r] + lambda * prior[r][c]);
        out[r] = apply(inv, rhs);
    }
    if out.iter().flatten().any(|v| !v.is_finite()) {
        return (pattern, prior);
    }
    (pattern, out)
}

/// The level at which the sensor clips: where the active area's samples pile
/// up at one value (clipped samples do, far above their neighbors in the
/// histogram; the top of a smooth picture does not), else `top`, the format's
/// own maximum (nothing is clipped, so nothing needs the clipping rule).
pub(super) fn white_level(
    mosaic: &[u16],
    w: usize,
    area: (usize, usize, usize, usize),
    top: f64,
) -> f64 {
    let (y0, x0, y1, x1) = area;
    let mut peak = 0u16;
    for y in y0..y1 {
        for x in x0..x1 {
            peak = peak.max(mosaic[y * w + x]);
        }
    }
    let mut bins = [0u32; 9];
    for y in y0..y1 {
        for x in x0..x1 {
            let d = peak - mosaic[y * w + x];
            if d < 9 {
                bins[d as usize] += 1;
            }
        }
    }
    let below = bins[1..].iter().sum::<u32>() as f64 / 8.0;
    if bins[0] as f64 >= (4.0 * below).max(400.0) {
        peak as f64
    } else {
        top
    }
}

/// The part of a mosaic that is picture: some cameras store masked columns
/// and rows along the edges, which read the same along their length or all
/// the way across, where the picture changes from one pixel to the next two
/// over. `range` is the number of levels the samples have. At most 2 % of
/// each side is taken off. Rows, columns: (top, left, bottom, right).
pub(super) fn masked_margins(
    mosaic: &[u16],
    w: usize,
    h: usize,
    range: usize,
) -> (usize, usize, usize, usize) {
    if w < 64 || h < 64 {
        return (0, 0, h, w);
    }
    // Mean difference of a line from a line two over (the same colors); the
    // noise of the dark parts of a picture grows with the range.
    let flat = 1.5 * range as f64 / 4096.0;
    let diff = |a: &dyn Fn(usize) -> u16, b: &dyn Fn(usize) -> u16, n: usize| -> f64 {
        let s: f64 = (0..n)
            .step_by(5)
            .map(|i| (a(i) as f64 - b(i) as f64).abs())
            .sum();
        s / n.div_ceil(5) as f64
    };
    let col_flat = |x: usize| -> bool {
        let at = |x: usize| move |y: usize| mosaic[y * w + x];
        let mut best = diff(&at(x), &|y| mosaic[(y + 2).min(h - 1) * w + x], h);
        if x + 2 < w {
            best = best.min(diff(&at(x), &at(x + 2), h));
        }
        if x >= 2 {
            best = best.min(diff(&at(x), &at(x - 2), h));
        }
        best <= flat
    };
    let row_flat = |y: usize| -> bool {
        let at = |y: usize| move |x: usize| mosaic[y * w + x];
        let mut best = diff(&at(y), &|x| mosaic[y * w + (x + 2).min(w - 1)], w);
        if y + 2 < h {
            best = best.min(diff(&at(y), &at(y + 2), w));
        }
        if y >= 2 {
            best = best.min(diff(&at(y), &at(y - 2), w));
        }
        best <= flat
    };
    let (cw, ch) = (w / 50, h / 50);
    let mut x0 = 0;
    while x0 < cw && col_flat(x0) {
        x0 += 1;
    }
    let mut x1 = w;
    while w - x1 < cw && col_flat(x1 - 1) {
        x1 -= 1;
    }
    let mut y0 = 0;
    while y0 < ch && row_flat(y0) {
        y0 += 1;
    }
    let mut y1 = h;
    while h - y1 < ch && row_flat(y1 - 1) {
        y1 -= 1;
    }
    (y0, x0, y1, x1)
}

/// What the readers' tests share: a synthetic scene, a bit writer, and a
/// TIFF directory writer.
#[cfg(test)]
pub(super) mod testing {
    pub(crate) fn le16(v: u16) -> [u8; 2] {
        v.to_le_bytes()
    }
    pub(crate) fn le32(v: u32) -> [u8; 4] {
        v.to_le_bytes()
    }

    /// A scene of smooth, independent color waves (so every color the camera
    /// can see is present), as linear 0..1 camera colors.
    pub(crate) fn scene(x: usize, y: usize, w: usize, h: usize) -> [f64; 3] {
        let (fx, fy) = (x as f64 / w as f64, y as f64 / h as f64);
        let wave = |a: f64| 0.08 + 0.6 * (0.5 + 0.5 * a.sin());
        [
            wave(7.0 * fx + 2.0 * fy),
            wave(5.0 * fy - 3.0 * fx + 1.3),
            wave(9.0 * fx * fy + 4.0 * fy - 0.7),
        ]
    }

    pub(crate) fn encode_srgb(v: f64) -> u8 {
        let v = v.clamp(0.0, 1.0);
        let e = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (e * 255.0).round() as u8
    }

    /// Bits, most significant first.
    pub(crate) struct Bw {
        pub(crate) out: Vec<u8>,
        pub(crate) acc: u64,
        pub(crate) n: u32,
    }
    impl Bw {
        pub(crate) fn new() -> Bw {
            Bw {
                out: Vec::new(),
                acc: 0,
                n: 0,
            }
        }
        pub(crate) fn put(&mut self, v: u32, bits: u32) {
            for k in (0..bits).rev() {
                self.acc = self.acc << 1 | ((v >> k) & 1) as u64;
                self.n += 1;
                if self.n == 8 {
                    self.out.push(self.acc as u8);
                    self.acc = 0;
                    self.n = 0;
                }
            }
        }
        pub(crate) fn finish(mut self) -> Vec<u8> {
            while self.n != 0 {
                self.put(0, 1);
            }
            self.out
        }
    }

    /// Appends an IFD of (tag, type, count, value) entries with no next IFD;
    /// returns where it starts.
    pub(crate) fn ifd(out: &mut Vec<u8>, entries: &[(u16, u16, u32, u32)]) -> usize {
        let at = out.len();
        out.extend(le16(entries.len() as u16));
        for &(tag, typ, count, v) in entries {
            out.extend(le16(tag));
            out.extend(le16(typ));
            out.extend(le32(count));
            out.extend(le32(v));
        }
        out.extend(le32(0));
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of 12-bit samples with texture, noise as a dark part has it,
    /// masked columns at both sides and masked rows at the bottom.
    fn mosaic(w: usize, h: usize, left: usize, right: usize, bottom: usize) -> Vec<u16> {
        let mut seed = 5u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 28) as i32 - 8
        };
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                if x < left || x >= w - right || y >= h - bottom {
                    100
                } else {
                    (300.0
                        + 200.0 * ((x as f64 / 9.0).sin() * (y as f64 / 7.0).cos())
                        + noise() as f64) as u16
                }
            })
            .collect()
    }

    #[test]
    fn masked_edges_are_found_and_the_picture_is_kept() {
        let (w, h) = (400, 300);
        let m = mosaic(w, h, 2, 6, 3);
        assert_eq!(masked_margins(&m, w, h, 4096), (0, 2, h - 3, w - 6));
        // No masked edges: nothing is taken off.
        let m = mosaic(w, h, 0, 0, 0);
        assert_eq!(masked_margins(&m, w, h, 4096), (0, 0, h, w));
    }

    #[test]
    fn a_dark_flat_picture_is_not_mistaken_for_a_mask() {
        // 12-bit noise of a few levels around a dark floor, all over.
        let (w, h) = (400, 300);
        let mut seed = 9u32;
        let m: Vec<u16> = (0..w * h)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (100 + (seed >> 29) as i32 - 4) as u16
            })
            .collect();
        assert_eq!(masked_margins(&m, w, h, 4096), (0, 0, h, w));
    }

    #[test]
    fn the_white_is_where_clipped_samples_pile_up() {
        let (w, h) = (100, 100);
        let ramp: Vec<u16> = (0..w * h).map(|i| (i % 3000) as u16).collect();
        assert_eq!(white_level(&ramp, w, (0, 0, h, w), 4095.0), 4095.0);
        let mut clipped = ramp.clone();
        for v in clipped.iter_mut().take(2000) {
            *v = 3500;
        }
        assert_eq!(white_level(&clipped, w, (0, 0, h, w), 4095.0), 3500.0);
    }
}

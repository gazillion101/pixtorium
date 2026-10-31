//! The guided filter (He, Sun, Tang, ECCV 2010): edge-preserving smoothing
//! in O(N) for any radius, the building block of highlights/shadows and
//! clarity (base/detail decomposition without halos).

/// Runs `f` over the rows of `data`, in parallel where there are threads.
fn rows<T: Send>(data: &mut [T], w: usize, f: impl Fn(usize, &mut [T]) + Sync + Send) {
    if w == 0 {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        data.par_chunks_mut(w)
            .enumerate()
            .for_each(|(y, r)| f(y, r));
    }
    #[cfg(target_arch = "wasm32")]
    data.chunks_mut(w).enumerate().for_each(|(y, r)| f(y, r));
}

/// Horizontal box mean of each row (running sums, clipped at the ends).
fn box_rows(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut out = vec![0f32; w * h];
    rows(&mut out, w, |y, out| {
        let row = &src[y * w..(y + 1) * w];
        let mut acc = 0f64;
        let (mut lo, mut hi) = (0usize, 0usize); // window [lo, hi)
        for (x, o) in out.iter_mut().enumerate() {
            let (a, b) = (x.saturating_sub(r), (x + r + 1).min(w));
            while hi < b {
                acc += row[hi] as f64;
                hi += 1;
            }
            while lo < a {
                acc -= row[lo] as f64;
                lo += 1;
            }
            *o = (acc / (b - a) as f64) as f32;
        }
    });
    out
}

/// Vertical box mean of each column: blocks of rows are worked on in
/// parallel, each running its sums down the rows (a row of sums at a
/// time, so the memory is read in order); a block starts from the
/// rows around its first row, which is cheap while a block is much taller
/// than the radius.
fn box_cols(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut out = vec![0f32; w * h];
    let block = (4 * r).max(64);
    rows(&mut out, w * block, |k, chunk| {
        let y0 = k * block;
        let y1 = y0 + chunk.len() / w;
        let mut acc = vec![0f64; w];
        let (mut lo, mut hi) = (y0.saturating_sub(r), y0.saturating_sub(r)); // window [lo, hi)
        for y in y0..y1 {
            let (a, b) = (y.saturating_sub(r), (y + r + 1).min(h));
            while hi < b {
                for (s, v) in acc.iter_mut().zip(&src[hi * w..(hi + 1) * w]) {
                    *s += *v as f64;
                }
                hi += 1;
            }
            while lo < a {
                for (s, v) in acc.iter_mut().zip(&src[lo * w..(lo + 1) * w]) {
                    *s -= *v as f64;
                }
                lo += 1;
            }
            let n = (b - a) as f64;
            for (o, s) in chunk[(y - y0) * w..(y - y0 + 1) * w].iter_mut().zip(&acc) {
                *o = (*s / n) as f32;
            }
        }
    });
    out
}

/// Mean over a (2r+1)² box, clipped at the borders (so the edges are
/// averages of what is there).
pub fn box_mean(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    box_cols(&box_rows(src, w, h, r), w, h, r)
}

/// The guided filter of `p` guided by itself: smooths regions whose
/// variance is below `eps`, keeps edges above it. Large radii use the fast
/// guided filter (He and Sun 2015): the coefficients are found on a
/// subsampled image and upsampled, which looks the same and is many times
/// faster.
pub fn guided_self(p: &[f32], w: usize, h: usize, r: usize, eps: f32) -> Vec<f32> {
    let s = (r / 8).clamp(1, 8);
    if s == 1 || w < 4 * s || h < 4 * s {
        let (a, b) = coefficients(p, w, h, r, eps);
        let mut q = vec![0f32; p.len()];
        super::color::par_each(&mut q, |i, v| *v = a[i] * p[i] + b[i]);
        return q;
    }
    let (lw, lh) = (w.div_ceil(s), h.div_ceil(s));
    let low = downsample(p, w, h, s, lw, lh);
    let (a, b) = coefficients(&low, lw, lh, (r / s).max(1), eps);
    let mut q = vec![0f32; p.len()];
    rows(&mut q, w, |y, row| {
        // Bilinear lookup of the coefficients at full resolution.
        let fy = ((y as f32 + 0.5) / s as f32 - 0.5).clamp(0.0, (lh - 1) as f32);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(lh - 1);
        for (x, v) in row.iter_mut().enumerate() {
            let fx = ((x as f32 + 0.5) / s as f32 - 0.5).clamp(0.0, (lw - 1) as f32);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(lw - 1);
            let lerp = |m: &[f32]| {
                let top = m[y0 * lw + x0] * (1.0 - tx) + m[y0 * lw + x1] * tx;
                let bot = m[y1 * lw + x0] * (1.0 - tx) + m[y1 * lw + x1] * tx;
                top * (1.0 - ty) + bot * ty
            };
            *v = lerp(&a) * p[y * w + x] + lerp(&b);
        }
    });
    q
}

/// Box averages of s × s blocks.
fn downsample(p: &[f32], w: usize, h: usize, s: usize, lw: usize, lh: usize) -> Vec<f32> {
    let mut out = vec![0f32; lw * lh];
    rows(&mut out, lw, |y, row| {
        for (x, v) in row.iter_mut().enumerate() {
            let (mut acc, mut n) = (0f32, 0f32);
            for yy in y * s..((y + 1) * s).min(h) {
                for xx in x * s..((x + 1) * s).min(w) {
                    acc += p[yy * w + xx];
                    n += 1.0;
                }
            }
            *v = acc / n;
        }
    });
    let _ = lh;
    out
}

/// The guided filter's smoothed linear coefficients (q = a·p + b).
fn coefficients(p: &[f32], w: usize, h: usize, r: usize, eps: f32) -> (Vec<f32>, Vec<f32>) {
    use super::color::par_each;
    let mean = box_mean(p, w, h, r);
    let mut sq = vec![0f32; p.len()];
    par_each(&mut sq, |i, v| *v = p[i] * p[i]);
    let corr = box_mean(&sq, w, h, r);
    let mut a = vec![0f32; p.len()];
    par_each(&mut a, |i, v| {
        let var = (corr[i] - mean[i] * mean[i]).max(0.0);
        *v = var / (var + eps);
    });
    let mut b = vec![0f32; p.len()];
    par_each(&mut b, |i, v| *v = mean[i] - a[i] * mean[i]);
    (box_mean(&a, w, h, r), box_mean(&b, w, h, r))
}

/// The guided filter of `p` guided by one plane `guide` (He et al., §3):
/// `p` smoothed where the guide is flat, its edges where the guide's are.
pub fn guided_gray(guide: &[f32], p: &[f32], w: usize, h: usize, r: usize, eps: f32) -> Vec<f32> {
    use super::color::par_each;
    let n = p.len();
    let prod = |a: &[f32], b: &[f32]| -> Vec<f32> {
        let mut o = vec![0f32; n];
        par_each(&mut o, |i, v| *v = a[i] * b[i]);
        o
    };
    let mean_i = box_mean(guide, w, h, r);
    let mean_p = box_mean(p, w, h, r);
    let corr_ii = box_mean(&prod(guide, guide), w, h, r);
    let corr_ip = box_mean(&prod(guide, p), w, h, r);
    let mut a = vec![0f32; n];
    par_each(&mut a, |i, v| {
        let var = corr_ii[i] - mean_i[i] * mean_i[i];
        *v = (corr_ip[i] - mean_i[i] * mean_p[i]) / (var + eps);
    });
    let mut b = vec![0f32; n];
    par_each(&mut b, |i, v| *v = mean_p[i] - a[i] * mean_i[i]);
    let (ma, mb) = (box_mean(&a, w, h, r), box_mean(&b, w, h, r));
    let mut q = vec![0f32; n];
    par_each(&mut q, |i, v| *v = ma[i] * guide[i] + mb[i]);
    q
}

/// The guided filter of `p` guided by a color image (He et al., §3.5):
/// `p`'s edges follow the guide's color edges. `guide` is three planes
/// (0..1), `p` one.
pub fn guided_color(
    guide: [&[f32]; 3],
    p: &[f32],
    w: usize,
    h: usize,
    r: usize,
    eps: f32,
) -> Vec<f32> {
    use super::color::par_each;
    let n = p.len();
    let mean_p = box_mean(p, w, h, r);
    let mean_i: Vec<Vec<f32>> = guide.iter().map(|g| box_mean(g, w, h, r)).collect();
    // Covariances of guide and p, and of the guide's channels.
    let prod = |a: &[f32], b: &[f32]| -> Vec<f32> {
        let mut o = vec![0f32; n];
        par_each(&mut o, |i, v| *v = a[i] * b[i]);
        box_mean(&o, w, h, r)
    };
    let cov_ip: Vec<Vec<f32>> = (0..3).map(|c| prod(guide[c], p)).collect();
    let pairs = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)];
    let var: Vec<Vec<f32>> = pairs
        .iter()
        .map(|&(a, b)| prod(guide[a], guide[b]))
        .collect();
    let mut ab = vec![[0f32; 4]; n];
    par_each(&mut ab, |i, out| {
        let mi = [mean_i[0][i], mean_i[1][i], mean_i[2][i]];
        let cip: [f32; 3] = std::array::from_fn(|c| cov_ip[c][i] - mi[c] * mean_p[i]);
        // Σ + εU, symmetric 3 × 3.
        let s = |k: usize, a: usize, b: usize| var[k][i] - mi[a] * mi[b];
        let (s00, s01, s02, s11, s12, s22) = (
            s(0, 0, 0) + eps,
            s(1, 0, 1),
            s(2, 0, 2),
            s(3, 1, 1) + eps,
            s(4, 1, 2),
            s(5, 2, 2) + eps,
        );
        // Inverse by cofactors.
        let c00 = s11 * s22 - s12 * s12;
        let c01 = s02 * s12 - s01 * s22;
        let c02 = s01 * s12 - s02 * s11;
        let c11 = s00 * s22 - s02 * s02;
        let c12 = s01 * s02 - s00 * s12;
        let c22 = s00 * s11 - s01 * s01;
        let det = (s00 * c00 + s01 * c01 + s02 * c02).max(1e-12);
        let a = [
            (c00 * cip[0] + c01 * cip[1] + c02 * cip[2]) / det,
            (c01 * cip[0] + c11 * cip[1] + c12 * cip[2]) / det,
            (c02 * cip[0] + c12 * cip[1] + c22 * cip[2]) / det,
        ];
        let b = mean_p[i] - a[0] * mi[0] - a[1] * mi[1] - a[2] * mi[2];
        *out = [a[0], a[1], a[2], b];
    });
    let plane =
        |k: usize| -> Vec<f32> { box_mean(&ab.iter().map(|v| v[k]).collect::<Vec<_>>(), w, h, r) };
    let (ma, mb) = ([plane(0), plane(1), plane(2)], plane(3));
    let mut q = vec![0f32; n];
    par_each(&mut q, |i, v| {
        *v = ma[0][i] * guide[0][i] + ma[1][i] * guide[1][i] + ma[2][i] * guide[2][i] + mb[i]
    });
    q
}

/// Refines a mask's edges to follow the picture. A trimap: well inside
/// the mask is foreground, well outside is background, and within
/// `radius` of the edge each pixel's coverage comes from where its color
/// lies between the nearby foreground and background colors (hair and fur
/// come out as partial coverage); the guided filter then smooths that
/// along the picture's own edges. Elsewhere the mask stays as it was.
pub fn refine_mask(
    img: &crate::core::Image,
    mask: &crate::core::Mask,
    radius: usize,
) -> crate::core::Mask {
    use super::color::par_each;
    let (w, h) = (img.w, img.h);
    let r = radius.clamp(1, 64);
    let n = w * h;
    let planes: Vec<Vec<f32>> = (0..3)
        .map(|c| img.px.iter().map(|p| p[c] as f32 / 255.0).collect())
        .collect();
    let hard: Vec<f32> = mask
        .data
        .iter()
        .map(|&v| if v >= 128 { 1.0 } else { 0.0 })
        .collect();
    let near = box_mean(&hard, w, h, r);
    let fg: Vec<f32> = near
        .iter()
        .map(|&v| if v > 0.999 { 1.0 } else { 0.0 })
        .collect();
    let bg: Vec<f32> = near
        .iter()
        .map(|&v| if v < 0.001 { 1.0 } else { 0.0 })
        .collect();
    // Nearby foreground and background colors (wide windows, so the band
    // always reaches some of each).
    let wide = 3 * r;
    let local = |ind: &[f32]| -> Vec<[f32; 3]> {
        let share = box_mean(ind, w, h, wide);
        let sums: Vec<Vec<f32>> = (0..3)
            .map(|c| {
                box_mean(
                    &planes[c]
                        .iter()
                        .zip(ind)
                        .map(|(v, k)| v * k)
                        .collect::<Vec<_>>(),
                    w,
                    h,
                    wide,
                )
            })
            .collect();
        (0..n)
            .map(|i| {
                std::array::from_fn(|c| {
                    if share[i] > 1e-6 {
                        sums[c][i] / share[i]
                    } else {
                        f32::NAN
                    }
                })
            })
            .collect()
    };
    let (f, b) = (local(&fg), local(&bg));
    let mut alpha = vec![0f32; n];
    par_each(&mut alpha, |i, a| {
        *a = if fg[i] > 0.0 {
            1.0
        } else if bg[i] > 0.0 {
            0.0
        } else if f[i][0].is_nan() || b[i][0].is_nan() {
            hard[i]
        } else {
            // Project the color on the line from background to foreground.
            let c = [planes[0][i], planes[1][i], planes[2][i]];
            let d: [f32; 3] = std::array::from_fn(|k| f[i][k] - b[i][k]);
            let len = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            if len < 1e-4 {
                hard[i]
            } else {
                (((c[0] - b[i][0]) * d[0] + (c[1] - b[i][1]) * d[1] + (c[2] - b[i][2]) * d[2])
                    / len)
                    .clamp(0.0, 1.0)
            }
        };
    });
    let q = guided_color(
        [&planes[0], &planes[1], &planes[2]],
        &alpha,
        w,
        h,
        (r / 2).max(1),
        1e-4,
    );
    let mut out = mask.clone();
    for i in 0..n {
        if fg[i] == 0.0 && bg[i] == 0.0 {
            out.data[i] = (q[i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture taller than one block of rows, with radii on both sides of
    /// the block height: the blocks join without a seam.
    #[test]
    fn box_mean_over_many_row_blocks_matches_brute_force() {
        let (w, h) = (7, 410);
        let src: Vec<f32> = (0..w * h).map(|i| ((i * 131) % 251) as f32).collect();
        for r in [1usize, 5, 40, 90, 500] {
            let fast = box_mean(&src, w, h, r);
            for y in (0..h).step_by(7) {
                for x in 0..w {
                    let (mut s, mut n) = (0f64, 0f64);
                    for yy in y.saturating_sub(r)..(y + r + 1).min(h) {
                        for xx in x.saturating_sub(r)..(x + r + 1).min(w) {
                            s += src[yy * w + xx] as f64;
                            n += 1.0;
                        }
                    }
                    assert!(
                        (fast[y * w + x] as f64 - s / n).abs() < 1e-3,
                        "r {r} at {x},{y}"
                    );
                }
            }
        }
    }

    #[test]
    fn box_mean_of_a_constant_is_the_constant_and_matches_brute_force() {
        let (w, h, r) = (13, 9, 3);
        let src: Vec<f32> = (0..w * h).map(|i| ((i * 37) % 11) as f32).collect();
        let fast = box_mean(&src, w, h, r);
        for y in 0..h {
            for x in 0..w {
                let (mut s, mut n) = (0f32, 0f32);
                for yy in y.saturating_sub(r)..(y + r + 1).min(h) {
                    for xx in x.saturating_sub(r)..(x + r + 1).min(w) {
                        s += src[yy * w + xx];
                        n += 1.0;
                    }
                }
                assert!((fast[y * w + x] - s / n).abs() < 1e-4);
            }
        }
        assert!(
            box_mean(&[2.5; 20], 5, 4, 2)
                .iter()
                .all(|v| (v - 2.5).abs() < 1e-6)
        );
    }

    #[test]
    fn the_fast_filter_matches_the_exact_one_closely() {
        let (w, h) = (300, 200);
        let p: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                (x / 40.0).sin() + if x > 150.0 { 2.0 } else { 0.0 } + (y / 30.0).cos() * 0.3
            })
            .collect();
        let fast = guided_self(&p, w, h, 32, 0.25);
        let (a, b) = coefficients(&p, w, h, 32, 0.25);
        let exact: Vec<f32> = (0..p.len()).map(|i| a[i] * p[i] + b[i]).collect();
        let worst = fast
            .iter()
            .zip(&exact)
            .map(|(x, y)| (x - y).abs())
            .fold(0f32, f32::max);
        assert!(worst < 0.05, "worst difference {worst}");
    }

    #[test]
    fn a_rough_mask_snaps_to_the_color_edge() {
        use crate::core::{Image, Mask};
        // A red disc (radius 20) on green; the mask is a disc of radius 16:
        // 4 pixels short all round.
        let (w, h) = (80, 60);
        let mut img = Image::new(w, h, [40, 160, 60]);
        let mut rough = Mask::empty(w, h);
        let mut truth = Mask::empty(w, h);
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f32 - 40.0).powi(2) + (y as f32 - 30.0).powi(2)).sqrt();
                if d < 20.0 {
                    img.set(x, y, [200, 40, 50]);
                    truth.data[y * w + x] = 255;
                }
                if d < 16.0 {
                    rough.data[y * w + x] = 255;
                }
            }
        }
        let err = |m: &Mask| {
            m.data
                .iter()
                .zip(&truth.data)
                .filter(|(a, b)| (**a >= 128) != (**b >= 128))
                .count()
        };
        let refined = refine_mask(&img, &rough, 8);
        assert!(
            err(&refined) * 4 < err(&rough),
            "errors {} -> {}",
            err(&rough),
            err(&refined)
        );
        // Far from the edge nothing changes.
        assert_eq!((refined.data[0], refined.data[30 * w + 40]), (0, 255));
    }

    #[test]
    fn guided_filter_keeps_a_strong_edge_and_flattens_noise() {
        let (w, h) = (40, 10);
        let p: Vec<f32> = (0..w * h)
            .map(|i| {
                let x = i % w;
                let noise = if i % 2 == 0 { 0.01 } else { -0.01 };
                if x < 20 { 0.0 + noise } else { 1.0 + noise }
            })
            .collect();
        let q = guided_self(&p, w, h, 4, 0.01);
        // Edge kept.
        assert!(q[5 * w + 17] < 0.1 && q[5 * w + 22] > 0.9);
        // Noise gone.
        assert!((q[5 * w + 5] - q[5 * w + 6]).abs() < 0.005);
    }
}

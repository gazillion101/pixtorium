//! Effects › Artistic › Oil paint (UX-232) and Gouache
//! (UX-233): the picture repainted, respecting its edges.
//!
//! - The paint: an anisotropic Kuwahara filter (eight overlapping sectors
//!   of an ellipse laid along the picture's local direction, polynomial
//!   sector weights; each pixel takes the sectors' means weighted toward
//!   the flattest). A sector reaching across an edge varies and loses, so
//!   paint never runs over an edge, and the patches stretch along the
//!   shapes as brush strokes do.
//! - The bristles: noise smeared along the same direction (line integral
//!   convolution), so the streaks follow the shapes too.
//! - The impasto: the paint's surface (its lightness and the bristle
//!   streaks) lit from the upper left.

use crate::core::{Image, Rect};
use crate::ops::fx::texture_fill::craquelure::noise;

/// Oil paint's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// Brush radius in pixels; 0 takes it from the picture's size.
    pub size: u32,
    /// How strong the bristle streaks are, 0..=100.
    pub bristles: u32,
    /// How raised the paint looks, 0..=100.
    pub relief: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            size: 0,
            bristles: 50,
            relief: 50,
            seed: 1,
        }
    }
}

/// Rows `0..h` computed by `f`, in parallel off the web.
pub(crate) fn rows<T: Send>(h: usize, f: impl Fn(usize) -> Vec<T> + Sync + Send) -> Vec<T> {
    #[cfg(not(target_arch = "wasm32"))]
    let v: Vec<Vec<T>> = {
        use rayon::prelude::*;
        (0..h).into_par_iter().map(f).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let v: Vec<Vec<T>> = (0..h).map(f).collect();
    v.into_iter().flatten().collect()
}

/// `f` of every item, in the items' order, in parallel off the web.
pub(crate) fn each<T: Sync, U: Send>(items: &[T], f: impl Fn(&T) -> U + Sync + Send) -> Vec<U> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        items.par_iter().map(f).collect()
    }
    #[cfg(target_arch = "wasm32")]
    items.iter().map(f).collect()
}

/// The taps of [`blurred`]'s Gaussian of `sigma`: out to two and a half
/// sigma each way, adding up to one.
pub(crate) fn blur_taps(sigma: f32) -> Vec<f32> {
    let rad = (sigma * 2.5).ceil() as i64;
    let k: Vec<f32> = (-rad..=rad)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = k.iter().sum();
    k.iter().map(|x| x / sum).collect()
}

/// How many times smaller the copy is that [`wide_blurred`] blurs for
/// `sigma` (1: the picture itself).
pub(crate) fn reduction(sigma: f32, w: usize, h: usize) -> usize {
    ((sigma / 2.0) as usize).clamp(1, w.min(h).max(1))
}

/// `v` (w × h) blurred by a Gaussian of `sigma`, separably.
///
/// Each pixel is the sum of its taps in order, first to last. The taps are
/// taken a whole row at a time (tap by tap, every pixel of the row gaining
/// its term), which gives each pixel the same sum and lets the row be
/// worked several pixels at once.
pub(crate) fn blurred(v: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let k = blur_taps(sigma);
    let rad = (k.len() / 2) as i64;
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let r = rad as usize;
    let across = rows(h, |y| {
        // The row with its ends repeated, so no tap needs clamping.
        let row = &v[y * w..(y + 1) * w];
        let mut wide = Vec::with_capacity(w + 2 * r);
        wide.extend(std::iter::repeat_n(row[0], r));
        wide.extend_from_slice(row);
        wide.extend(std::iter::repeat_n(row[w - 1], r));
        let mut acc = vec![-0.0f32; w];
        for (i, &ki) in k.iter().enumerate() {
            for (a, &p) in acc.iter_mut().zip(&wide[i..i + w]) {
                *a += ki * p;
            }
        }
        acc
    });
    rows(h, |y| {
        let mut acc = vec![-0.0f32; w];
        for (i, &ki) in k.iter().enumerate() {
            let yy = (y as i64 + i as i64 - rad).clamp(0, h as i64 - 1) as usize;
            for (a, &p) in acc.iter_mut().zip(&across[yy * w..(yy + 1) * w]) {
                *a += ki * p;
            }
        }
        acc
    })
}

/// The blur as its definition: each pixel's taps summed one by one.
#[cfg(test)]
fn blurred_plainly(v: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let rad = (sigma * 2.5).ceil() as i64;
    let k: Vec<f32> = (-rad..=rad)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|x| x / sum).collect();
    let at = |i: i64, n: usize| i.clamp(0, n as i64 - 1) as usize;
    let across = rows(h, |y| {
        (0..w)
            .map(|x| {
                (-rad..=rad)
                    .map(|i| k[(i + rad) as usize] * v[y * w + at(x as i64 + i, w)])
                    .sum::<f32>()
            })
            .collect()
    });
    rows(h, |y| {
        (0..w)
            .map(|x| {
                (-rad..=rad)
                    .map(|i| k[(i + rad) as usize] * across[at(y as i64 + i, h) * w + x])
                    .sum::<f32>()
            })
            .collect()
    })
}

/// The structure tensor's parts (E, F, G) of an image, from Sobel
/// gradients summed over the channels.
pub(crate) type Tensor = (Vec<f32>, Vec<f32>, Vec<f32>);

pub(crate) fn tensor(c: &[[f32; 3]], w: usize, h: usize) -> Tensor {
    let at = |x: i64, y: i64| {
        c[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    let parts = rows(h, |y| {
        let y = y as i64;
        (0..w as i64)
            .map(|x| {
                let (mut ee, mut ff, mut gg) = (0.0, 0.0, 0.0);
                for ch in 0..3 {
                    let p = |dx: i64, dy: i64| at(x + dx, y + dy)[ch];
                    let gx = (p(1, -1) + 2.0 * p(1, 0) + p(1, 1)
                        - p(-1, -1)
                        - 2.0 * p(-1, 0)
                        - p(-1, 1))
                        / 4.0;
                    let gy = (p(-1, 1) + 2.0 * p(0, 1) + p(1, 1)
                        - p(-1, -1)
                        - 2.0 * p(0, -1)
                        - p(1, -1))
                        / 4.0;
                    ee += gx * gx;
                    ff += gx * gy;
                    gg += gy * gy;
                }
                [ee, ff, gg]
            })
            .collect()
    });
    (
        parts.iter().map(|q| q[0]).collect(),
        parts.iter().map(|q| q[1]).collect(),
        parts.iter().map(|q| q[2]).collect(),
    )
}

/// `v` blurred by `sigma`; a wide blur runs on a copy reduced by about
/// sigma / 2 and is scaled back up (bilinear), which looks the same.
pub(crate) fn wide_blurred(v: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let k = reduction(sigma, w, h);
    if k == 1 {
        return blurred(v, w, h, sigma);
    }
    let (sw, sh) = (w.div_ceil(k), h.div_ceil(k));
    // Each small row sums its k rows of the picture, in the same order.
    let small = rows(sh, |sy| {
        let mut sum = vec![0.0f32; sw];
        let mut n = vec![0.0f32; sw];
        for y in sy * k..((sy + 1) * k).min(h) {
            for x in 0..w {
                sum[x / k] += v[y * w + x];
                n[x / k] += 1.0;
            }
        }
        sum.iter().zip(&n).map(|(s, n)| s / n.max(1.0)).collect()
    });
    let small = blurred(&small, sw, sh, sigma / k as f32);
    let at = |x: usize, y: usize| small[y.min(sh - 1) * sw + x.min(sw - 1)];
    rows(h, |y| {
        let fy = ((y as f32 + 0.5) / k as f32 - 0.5).max(0.0);
        let (y0, ty) = (fy as usize, fy.fract());
        (0..w)
            .map(|x| {
                let fx = ((x as f32 + 0.5) / k as f32 - 0.5).max(0.0);
                let (x0, tx) = (fx as usize, fx.fract());
                let top = at(x0, y0) * (1.0 - tx) + at(x0 + 1, y0) * tx;
                let bottom = at(x0, y0 + 1) * (1.0 - tx) + at(x0 + 1, y0 + 1) * tx;
                top * (1.0 - ty) + bottom * ty
            })
            .collect()
    })
}

/// The local direction (unit tangent, along the edges) and how strongly
/// the picture has one there (anisotropy, 0..1), from the structure
/// tensor smoothed by `sigma`.
pub(crate) fn directions(
    parts: &Tensor,
    w: usize,
    h: usize,
    sigma: f32,
) -> (Vec<[f32; 2]>, Vec<f32>) {
    let [e, f, g] = three(|k| {
        let part = match k {
            0 => &parts.0,
            1 => &parts.1,
            _ => &parts.2,
        };
        wide_blurred(part, w, h, sigma)
    });
    let mut both = vec![([1.0f32, 0.0f32], 0.0f32); w * h];
    crate::ops::develop::color::par_each(&mut both, |i, slot| {
        let (t, a) = slot;
        let d = ((e[i] - g[i]) * (e[i] - g[i]) + 4.0 * f[i] * f[i]).sqrt();
        let (l1, l2) = ((e[i] + g[i] + d) / 2.0, (e[i] + g[i] - d) / 2.0);
        let (vx, vy) = (l1 - e[i], -f[i]);
        let len = (vx * vx + vy * vy).sqrt();
        *t = if len > 1e-9 {
            [vx / len, vy / len]
        } else {
            [0.0, 1.0]
        };
        *a = if l1 + l2 > 1e-9 {
            (l1 - l2) / (l1 + l2)
        } else {
            0.0
        };
    });
    both.into_iter().unzip()
}

/// `f(0)`, `f(1)` and `f(2)` (a picture's three planes), at the same time
/// where there are threads.
pub(crate) fn three<T: Send>(f: impl Fn(usize) -> T + Sync + Send) -> [T; 3] {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (a, (b, c)) = rayon::join(|| f(0), || rayon::join(|| f(1), || f(2)));
        [a, b, c]
    }
    #[cfg(target_arch = "wasm32")]
    [f(0), f(1), f(2)]
}

/// The anisotropic Kuwahara filter of `c` with radius `r`.
fn kuwahara(
    c: &[[f32; 3]],
    w: usize,
    h: usize,
    t: &[[f32; 2]],
    an: &[f32],
    r: f32,
) -> Vec<[f32; 3]> {
    // The same arithmetic, compiled for 256-bit vectors where the processor
    // has them (no fused multiply-add: the picture is the same).
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        return unsafe { kuwahara_avx2(c, w, h, t, an, r) };
    }
    kuwahara_generic(c, w, h, t, an, r)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn kuwahara_avx2(
    c: &[[f32; 3]],
    w: usize,
    h: usize,
    t: &[[f32; 2]],
    an: &[f32],
    r: f32,
) -> Vec<[f32; 3]> {
    kuwahara_generic(c, w, h, t, an, r)
}

#[inline(always)]
fn kuwahara_generic(
    c: &[[f32; 3]],
    w: usize,
    h: usize,
    t: &[[f32; 2]],
    an: &[f32],
    r: f32,
) -> Vec<[f32; 3]> {
    const N: usize = 8;
    let zeta = 0.33f32;
    let (sn, cs) = (std::f32::consts::PI / N as f32).sin_cos();
    let eta = (zeta + cs) / (sn * sn);
    // Every pixel of the ellipse: a sparse grid echoes the picture's
    // patterns or speckles its edges.
    let stride = 1i64;
    rows(h, |y| {
        (0..w)
            .map(|x| {
                let i = y * w + x;
                let aa = an[i];
                let (a, b) = (r * (1.0 + aa), r / (1.0 + aa));
                let [tc, ts] = t[i];
                let ex = (a * a * tc * tc + b * b * ts * ts).sqrt().ceil() as i64;
                let ey = (a * a * ts * ts + b * b * tc * tc).sqrt().ceil() as i64;
                // Per sector: the weighted sums of color, of lightness
                // squared (its flatness is judged on lightness alone), and
                // of the weights.
                // One array per channel, so the eight sectors update together.
                let mut m = [[0.0f32; N]; 4];
                let mut s = [0.0f32; N];
                let mut ws = [0.0f32; N];
                let mut dy = -ey;
                while dy <= ey {
                    let mut dx = -ex;
                    while dx <= ex {
                        let (fx, fy) = (dx as f32, dy as f32);
                        let u = (tc * fx + ts * fy) / a;
                        let v = (-ts * fx + tc * fy) / b;
                        let d2 = u * u + v * v;
                        if d2 <= 1.0 {
                            let sx = (x as i64 + dx).clamp(0, w as i64 - 1) as usize;
                            let sy = (y as i64 + dy).clamp(0, h as i64 - 1) as usize;
                            let col = c[sy * w + sx];
                            let l = 0.3 * col[0] + 0.59 * col[1] + 0.11 * col[2];
                            let mut wk = [0.0f32; N];
                            let sector = |px: f32, py: f32, out: &mut [f32], o: usize| {
                                let (xx, yy) = (zeta - eta * px * px, zeta - eta * py * py);
                                let sq = |z: f32| {
                                    let z = z.max(0.0);
                                    z * z
                                };
                                out[o] = sq(py + xx);
                                out[o + 2] = sq(-px + yy);
                                out[o + 4] = sq(-py + xx);
                                out[o + 6] = sq(px + yy);
                            };
                            sector(u, v, &mut wk, 0);
                            let h2 = std::f32::consts::FRAC_1_SQRT_2;
                            sector(h2 * (u - v), h2 * (u + v), &mut wk, 1);
                            let sum: f32 = wk.iter().sum();
                            if sum > 0.0 {
                                let g = (-3.125 * d2).exp() / sum;
                                let lq = l * l;
                                let q: [f32; N] = std::array::from_fn(|k| wk[k] * g);
                                for k in 0..N {
                                    ws[k] += q[k];
                                    m[0][k] += col[0] * q[k];
                                    m[1][k] += col[1] * q[k];
                                    m[2][k] += col[2] * q[k];
                                    m[3][k] += l * q[k];
                                    s[k] += lq * q[k];
                                }
                            }
                        }
                        dx += stride;
                    }
                    dy += stride;
                }
                let (mut out, mut total) = ([0.0f32; 3], 0.0f32);
                for k in 0..N {
                    if ws[k] <= 0.0 {
                        continue;
                    }
                    let mean: [f32; 4] = std::array::from_fn(|ch| m[ch][k] / ws[k]);
                    // Three channels' worth, as the per-channel sum was.
                    let var = 3.0 * (s[k] / ws[k] - mean[3] * mean[3]).abs();
                    let alpha = 1.0 / (1.0 + (255.0 * var).min(1e6).powi(4));
                    total += alpha;
                    for ch in 0..3 {
                        out[ch] += mean[ch] * alpha;
                    }
                }
                if total > 0.0 {
                    out.map(|v| v / total)
                } else {
                    c[i]
                }
            })
            .collect()
    })
}

/// `c` (w × h) shrunk `k` times, each pixel the mean of up to k × k.
fn shrunk(c: &[[f32; 3]], w: usize, h: usize, k: usize) -> (Vec<[f32; 3]>, usize, usize) {
    let (sw, sh) = (w.div_ceil(k), h.div_ceil(k));
    let mut out = vec![[0.0f32; 3]; sw * sh];
    let mut n = vec![0.0f32; sw * sh];
    for y in 0..h {
        for x in 0..w {
            let i = (y / k) * sw + x / k;
            for ch in 0..3 {
                out[i][ch] += c[y * w + x][ch];
            }
            n[i] += 1.0;
        }
    }
    for (o, n) in out.iter_mut().zip(&n) {
        *o = o.map(|v| v / n.max(1.0));
    }
    (out, sw, sh)
}

/// `small` (sw × sh) scaled `k` times up to w × h, each pixel taking its
/// small neighbours weighted by nearness and by how close their color is
/// to the pixel's own in `guide` (joint bilateral upsampling), so it lands
/// on its side of an edge.
fn guided(
    small: &[[f32; 3]],
    sw: usize,
    sh: usize,
    guide: &[[f32; 3]],
    w: usize,
    h: usize,
    k: usize,
) -> Vec<[f32; 3]> {
    let k = k as f32;
    rows(h, |y| {
        let fy = (y as f32 + 0.5) / k - 0.5;
        let cy = fy.round() as i64;
        (0..w)
            .map(|x| {
                let fx = (x as f32 + 0.5) / k - 0.5;
                let cx = fx.round() as i64;
                let g = guide[y * w + x];
                let (mut acc, mut total) = ([0.0f32; 3], 0.0f32);
                for j in -1..=1i64 {
                    for i in -1..=1i64 {
                        let (sx, sy) = (
                            (cx + i).clamp(0, sw as i64 - 1),
                            (cy + j).clamp(0, sh as i64 - 1),
                        );
                        let s = small[sy as usize * sw + sx as usize];
                        let (dx, dy) = (sx as f32 - fx, sy as f32 - fy);
                        let near = (-(dx * dx + dy * dy) / 1.28).exp();
                        let d =
                            (s[0] - g[0]).powi(2) + (s[1] - g[1]).powi(2) + (s[2] - g[2]).powi(2);
                        let q = near * (-d * 60.0).exp() + 1e-6 * near;
                        total += q;
                        for ch in 0..3 {
                            acc[ch] += s[ch] * q;
                        }
                    }
                }
                acc.map(|v| v / total)
            })
            .collect()
    })
}

/// `c` (sw × sh) scaled `k` times up to w × h, bilinear.
fn enlarged(c: &[[f32; 3]], sw: usize, sh: usize, w: usize, h: usize, k: usize) -> Vec<[f32; 3]> {
    let at = |x: usize, y: usize| c[y.min(sh - 1) * sw + x.min(sw - 1)];
    let k = k as f32;
    rows(h, |y| {
        let fy = ((y as f32 + 0.5) / k - 0.5).max(0.0);
        let (y0, ty) = (fy as usize, fy.fract());
        (0..w)
            .map(|x| {
                let fx = ((x as f32 + 0.5) / k - 0.5).max(0.0);
                let (x0, tx) = (fx as usize, fx.fract());
                std::array::from_fn(|ch| {
                    let top = at(x0, y0)[ch] * (1.0 - tx) + at(x0 + 1, y0)[ch] * tx;
                    let bottom = at(x0, y0 + 1)[ch] * (1.0 - tx) + at(x0 + 1, y0 + 1)[ch] * tx;
                    top * (1.0 - ty) + bottom * ty
                })
            })
            .collect()
    })
}

/// The paint. With a large brush the filter runs on a copy shrunk about
/// r / 3.5 times (the work falls with the square), is scaled back up, and a
/// small round pass at full size puts each pixel on its side of the edges
/// again, so they stay crisp.
fn painted(
    c: &[[f32; 3]],
    w: usize,
    h: usize,
    t: &[[f32; 2]],
    an: &[f32],
    r: f32,
) -> Vec<[f32; 3]> {
    let k = ((r / 3.5) as usize).clamp(1, 4);
    if k == 1 || w < 4 * k || h < 4 * k {
        return kuwahara(c, w, h, t, an, r);
    }
    let (small, sw, sh) = shrunk(c, w, h, k);
    let sr = r / k as f32;
    let (st, san) = directions(&tensor(&small, sw, sh), sw, sh, (sr * 0.5).max(1.5));
    let small = kuwahara(&small, sw, sh, &st, &san, sr);
    guided(&small, sw, sh, c, w, h, k)
}

/// Bristle streaks: noise smeared `len` pixels each way along the local
/// direction (line integral convolution). The noise has two grains:
/// bristles about `width` pixels apart, and strokes about `stroke` pixels
/// wide, so the streaks come in stroke-sized patches, not endless lines.
pub(crate) fn streaks(
    w: usize,
    h: usize,
    t: &[[f32; 2]],
    width: f32,
    stroke: f32,
    len: usize,
    seed: u32,
) -> Vec<f32> {
    let field: Vec<f32> = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            0.45 * noise(x / width, y / width, seed)
                + 0.9 * noise(x / stroke, y / stroke, seed ^ 0x5bd1)
        })
        .collect();
    rows(h, |y| {
        (0..w)
            .map(|x| {
                let mut sum = field[y * w + x];
                for dir in [1.0f32, -1.0] {
                    let (mut px, mut py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let mut last = [t[y * w + x][0] * dir, t[y * w + x][1] * dir];
                    for _ in 0..len {
                        px += last[0];
                        py += last[1];
                        if px < 0.0 || py < 0.0 || px >= w as f32 || py >= h as f32 {
                            break;
                        }
                        let i = py as usize * w + px as usize;
                        let mut d = t[i];
                        // The direction field has no sign: keep going on.
                        if d[0] * last[0] + d[1] * last[1] < 0.0 {
                            d = [-d[0], -d[1]];
                        }
                        last = d;
                        sum += field[i];
                    }
                }
                sum / (2 * len + 1) as f32
            })
            .collect()
    })
}

/// The paint (edge-respecting patches along the shapes) and the stroke
/// streaks along the broad direction, shared by Oil paint and Gouache.
pub(crate) fn brushed(
    c: &[[f32; 3]],
    w: usize,
    h: usize,
    r: f32,
    seed: u32,
) -> (Vec<[f32; 3]>, Vec<f32>) {
    let parts = tensor(c, w, h);
    let (t, an) = directions(&parts, w, h, (r * 0.5).max(1.5));
    let paint = painted(c, w, h, &t, &an, r);
    // The strokes follow the broad direction: in flat areas (skin, sky)
    // the fine one wanders and the streaks would wriggle.
    let (broad, _) = directions(&parts, w, h, (r * 2.5).max(3.0));
    // Streaks several pixels wide: at half size (a quarter of the work)
    // with a large brush, scaled back up.
    let lic = if r >= 6.0 && w >= 8 && h >= 8 {
        let (sw, sh) = (w.div_ceil(2), h.div_ceil(2));
        let half: Vec<[f32; 2]> = (0..sw * sh)
            .map(|i| broad[((i / sw) * 2).min(h - 1) * w + ((i % sw) * 2).min(w - 1)])
            .collect();
        let s = streaks(
            sw,
            sh,
            &half,
            (r / 6.0).max(0.8),
            r * 0.45,
            r as usize / 2 + 1,
            seed,
        );
        let s3: Vec<[f32; 3]> = s.iter().map(|&v| [v, 0.0, 0.0]).collect();
        enlarged(&s3, sw, sh, w, h, 2)
            .iter()
            .map(|q| q[0])
            .collect()
    } else {
        streaks(
            w,
            h,
            &broad,
            (r / 3.0).max(0.8),
            r * 0.9,
            r as usize + 2,
            seed,
        )
    };
    (paint, lic)
}

/// The area, its size, its pixels as 0..1 colors and the brush radius.
pub(crate) type Prepared = (Rect, usize, usize, Vec<[f32; 3]>, f32);

/// The area to paint, its pixels as 0..1 colors, and the brush radius
/// (`size`, or from the picture's size when 0).
pub(crate) fn prepared(src: &Image, roi: Rect, size: u32, per: f32) -> Option<Prepared> {
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() {
        return None;
    }
    let area = src.crop(roi);
    let (w, h) = (area.w, area.h);
    let r = if size > 0 {
        size as f32
    } else {
        (w.max(h) as f32 / per).clamp(2.0, 24.0)
    };
    let c = area
        .px
        .iter()
        .map(|q| q.map(|v| v as f32 / 255.0))
        .collect();
    Some((roi, w, h, c, r))
}

/// Paints `roi` of `src` in oil; pixels outside `roi` are unchanged.
pub fn oil_paint(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, r)) = prepared(src, roi, p.size, 120.0) else {
        return out;
    };
    let (paint, lic) = brushed(&c, w, h, r, p.seed);
    lit(&paint, &lic, w, h, p.bristles, p.relief, roi, &mut out);
    out
}

/// The paint's surface (its lightness and the bristle streaks `lic`) lit
/// from the upper left, written into `out` at `roi`. `bristles` and
/// `relief` are 0..=100.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lit(
    paint: &[[f32; 3]],
    lic: &[f32],
    w: usize,
    h: usize,
    bristles: u32,
    relief: u32,
    roi: Rect,
    out: &mut Image,
) {
    lit_with(paint, lic, None, 0.6, w, h, bristles, relief, roi, out);
}

/// [`lit`] with a surface of its own too: `thickness` (paint laid on, in
/// the same units as the lightness) is added to the height, and the
/// picture's lightness counts `lum` times.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lit_with(
    paint: &[[f32; 3]],
    lic: &[f32],
    thickness: Option<&[f32]>,
    lum: f32,
    w: usize,
    h: usize,
    bristles: u32,
    relief: u32,
    roi: Rect,
    out: &mut Image,
) {
    let bristles = bristles.min(100) as f32 / 100.0;
    let relief = relief.min(100) as f32 / 100.0;
    let height: Vec<f32> = (0..w * h)
        .map(|i| {
            let [r_, g_, b_] = paint[i];
            lum * (0.3 * r_ + 0.59 * g_ + 0.11 * b_)
                + bristles * 0.7 * lic[i]
                + thickness.map_or(0.0, |t| t[i])
        })
        .collect();
    let height = blurred(&height, w, h, 0.7);
    let hat = |x: i64, y: i64| {
        height[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i64, y as i64);
            // Lit from the upper left: slopes facing it are lighter.
            let slope = (hat(xi + 1, yi) - hat(xi - 1, yi)) + (hat(xi, yi + 1) - hat(xi, yi - 1));
            let shade = 1.0 + relief * 2.2 * slope + bristles * 0.06 * lic[y * w + x];
            let px = paint[y * w + x].map(|v| (v * shade * 255.0).round().clamp(0.0, 255.0) as u8);
            out.set(roi.x + x, roi.y + y, px);
        }
    }
}

/// Gouache's settings (UX-233).
#[derive(Clone, Debug, PartialEq)]
pub struct GouacheParams {
    /// Brush radius in pixels; 0 takes it from the picture's size.
    pub size: u32,
    /// How visible the strokes are, 0..=100.
    pub strokes: u32,
    /// How far the tones are gathered into flat areas, 0..=100.
    pub flatness: u32,
    pub seed: u32,
}

impl Default for GouacheParams {
    fn default() -> Self {
        GouacheParams {
            size: 0,
            strokes: 50,
            flatness: 50,
            seed: 1,
        }
    }
}

/// Paints `roi` of `src` in gouache: opaque, matte paint in flat areas
/// that keep to the picture's edges, a little chalky (gouache's white
/// body), strokes showing in the color (no relief, no gloss) and a faint
/// paper grain. Pixels outside `roi` are unchanged.
pub fn gouache(src: &Image, roi: Rect, p: &GouacheParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, r)) = prepared(src, roi, p.size, 140.0) else {
        return out;
    };
    let (paint, lic) = brushed(&c, w, h, r, p.seed);
    let strokes = p.strokes.min(100) as f32 / 100.0;
    let flat = p.flatness.min(100) as f32 / 100.0;
    let levels = 16.0 - 10.0 * flat;
    // Flat areas: the lightness gathered toward a few values (the color
    // kept). The gathering is softened over a few pixels, so the areas
    // meet as painted ones do, not in hard poster bands.
    let gain: Vec<f32> = paint
        .iter()
        .map(|col| {
            let l = (0.3 * col[0] + 0.59 * col[1] + 0.11 * col[2]).max(1e-3);
            let q = (l * levels).round() / levels;
            (l + (q - l) * (0.45 + 0.5 * flat)) / l
        })
        .collect();
    let gain = blurred(&gain, w, h, (r * 0.15).max(0.8));
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let col = paint[i];
            // Opaque body: a little white in every color, a little less
            // saturation; matte strokes in the color, a faint paper grain.
            let grain = noise(x as f32 / 1.7, y as f32 / 1.7, p.seed ^ 0x9a9e);
            let mean = (col[0] + col[1] + col[2]) / 3.0;
            let tone = 1.0 + strokes * 0.16 * lic[i] + 0.025 * grain;
            let px = col.map(|v| {
                let v = (mean + (v - mean) * 0.9) * gain[i];
                let v = v * 0.94 + 0.06;
                (v * tone * 255.0).round().clamp(0.0, 255.0) as u8
            });
            out.set(roi.x + x, roi.y + y, px);
        }
    }
    out
}

/// Soft paint's settings (UX-417).
#[derive(Clone, Debug, PartialEq)]
pub struct SoftParams {
    /// Brush radius in pixels; 0 takes it from the picture's size.
    pub size: u32,
    /// How smoothly the paint is blended inside a patch, 0..=100.
    pub smoothness: u32,
    /// How visible the strokes are, 0..=100.
    pub strokes: u32,
    /// How much haze: lifted darks, quieter colors, glowing lights, 0..=100.
    pub haze: u32,
    pub seed: u32,
}

impl Default for SoftParams {
    fn default() -> Self {
        SoftParams {
            size: 0,
            smoothness: 70,
            strokes: 35,
            haze: 40,
            seed: 1,
        }
    }
}

/// Paints `roi` of `src` as a soft digital painting (UX-417): the
/// edge-respecting paint in larger patches, blended smoothly inside them
/// while the picture's edges stay crisp, faint strokes along the shapes,
/// and a light haze. Pixels outside `roi` are unchanged.
pub fn soft_paint(src: &Image, roi: Rect, p: &SoftParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, r)) = prepared(src, roi, p.size, 75.0) else {
        return out;
    };
    let (paint, lic) = brushed(&c, w, h, r, p.seed);
    let smooth = p.smoothness.min(100) as f32 / 100.0;
    let strokes = p.strokes.min(100) as f32 / 100.0;
    let haze = p.haze.min(100) as f32 / 100.0;
    let luma = |q: [f32; 3]| 0.3 * q[0] + 0.59 * q[1] + 0.11 * q[2];
    // Blended inside the patches: the paint mixed with a broad copy of
    // itself wherever that copy is close to it (inside a patch), not where
    // it is far (across an edge of the picture).
    let sigma = (r * (0.6 + 1.2 * smooth)).max(1.0);
    let broad = three(|k| {
        let v: Vec<f32> = paint.iter().map(|q| q[k]).collect();
        blurred(&v, w, h, sigma)
    });
    let mut mixed = vec![[0.0f32; 3]; w * h];
    crate::ops::develop::color::par_each(&mut mixed, |i, slot| {
        let a = &paint[i];
        let b = [broad[0][i], broad[1][i], broad[2][i]];
        let apart = (luma(*a) - luma(b)).abs()
            + 0.5 * (0..3).map(|k| (a[k] - b[k]).abs()).sum::<f32>() / 3.0;
        let m = smooth * (1.0 - apart * 9.0).clamp(0.0, 1.0);
        *slot = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * m);
    });
    // The lights softly glowing through the haze.
    let mut lights = vec![0.0f32; w * h];
    crate::ops::develop::color::par_each(&mut lights, |i, l| *l = (luma(mixed[i]) - 0.6).max(0.0));
    let glow = blurred(&lights, w, h, (r * 2.0).max(2.0));
    let mut done = vec![[0u8; 3]; w * h];
    crate::ops::develop::color::par_each(&mut done, |i, slot| {
        let col = mixed[i];
        let mean = (col[0] + col[1] + col[2]) / 3.0;
        let tone = 1.0 + strokes * 0.2 * lic[i];
        *slot = col.map(|v| {
            let v = (mean + (v - mean) * (1.0 - 0.2 * haze)) * tone;
            let v = v * (1.0 - 0.14 * haze) + 0.1 * haze + 0.5 * haze * glow[i];
            (v * 255.0).round().clamp(0.0, 255.0) as u8
        });
    });
    for y in 0..h {
        for x in 0..w {
            out.set(roi.x + x, roi.y + y, done[y * w + x]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dark disc on a light ground, with fine noise.
    fn disc() -> Image {
        let mut img = Image::new(120, 120, [0, 0, 0]);
        for y in 0..120 {
            for x in 0..120 {
                let n = ((x * 7 + y * 13) % 11) as u8 * 3;
                let inside = (x as f32 - 60.0).hypot(y as f32 - 60.0) < 35.0;
                let v = if inside { 40 + n } else { 200 + n };
                img.set(x, y, [v, v, v]);
            }
        }
        img
    }

    /// The paint does not run over an edge: well inside and well outside
    /// the disc keep their tone, and the edge stays sharp.
    #[test]
    fn oil_paint_respects_edges() {
        let img = disc();
        let out = oil_paint(
            &img,
            img.rect(),
            &Params {
                size: 6,
                relief: 0,
                bristles: 0,
                ..Default::default()
            },
        );
        let at = |x, y| out.get(x, y)[0] as i32;
        assert!(at(60, 60) < 90, "inside {}", at(60, 60));
        assert!(at(10, 10) > 170, "outside {}", at(10, 10));
        // Across the edge (radius 35 at x = 25), within three pixels.
        assert!(
            at(28, 60) - at(22, 60) < -80,
            "{} {}",
            at(22, 60),
            at(28, 60)
        );
    }

    /// The fine noise is painted over (flattened into patches).
    #[test]
    fn oil_paint_flattens_detail() {
        let img = disc();
        let out = oil_paint(
            &img,
            img.rect(),
            &Params {
                size: 6,
                relief: 0,
                bristles: 0,
                ..Default::default()
            },
        );
        let spread = |o: &Image| {
            let v: Vec<i32> = (50..70).map(|x| o.get(x, 60)[0] as i32).collect();
            v.iter().max().unwrap() - v.iter().min().unwrap()
        };
        assert!(
            spread(&out) < spread(&img),
            "{} vs {}",
            spread(&out),
            spread(&img)
        );
    }

    /// A large brush paints on a shrunk copy; the edge is still kept.
    #[test]
    fn a_large_brush_still_respects_edges() {
        let img = disc();
        let out = oil_paint(
            &img,
            img.rect(),
            &Params {
                size: 16,
                relief: 0,
                bristles: 0,
                ..Default::default()
            },
        );
        let at = |x, y| out.get(x, y)[0] as i32;
        assert!(
            at(60, 60) < 90 && at(10, 10) > 170,
            "{} {}",
            at(60, 60),
            at(10, 10)
        );
        assert!(
            at(29, 60) - at(21, 60) < -80,
            "{} {}",
            at(21, 60),
            at(29, 60)
        );
    }

    /// Gouache keeps the edges and is matte: no relief, flat areas.
    #[test]
    fn gouache_respects_edges_and_flattens() {
        let img = disc();
        let out = gouache(
            &img,
            img.rect(),
            &GouacheParams {
                size: 6,
                strokes: 0,
                ..Default::default()
            },
        );
        let at = |x, y| out.get(x, y)[0] as i32;
        assert!(
            at(60, 60) < 100 && at(10, 10) > 170,
            "{} {}",
            at(60, 60),
            at(10, 10)
        );
        assert!(
            at(28, 60) - at(22, 60) < -70,
            "{} {}",
            at(22, 60),
            at(28, 60)
        );
        let spread = |o: &Image| {
            let v: Vec<i32> = (50..70).map(|x| o.get(x, 60)[0] as i32).collect();
            v.iter().max().unwrap() - v.iter().min().unwrap()
        };
        assert!(
            spread(&out) < spread(&img),
            "{} vs {}",
            spread(&out),
            spread(&img)
        );
        let one = Image::new(1, 1, [10, 20, 30]);
        assert_eq!(gouache(&one, one.rect(), &GouacheParams::default()).w, 1);
    }

    #[test]
    fn oil_paint_handles_tiny_pictures_and_outside_rects() {
        let one = Image::new(1, 1, [10, 20, 30]);
        assert_eq!(oil_paint(&one, one.rect(), &Params::default()).w, 1);
        let img = disc();
        let out = oil_paint(
            &img,
            Rect {
                x: 500,
                y: 500,
                w: 10,
                h: 10,
            },
            &Params::default(),
        );
        assert_eq!(out, img);
    }

    /// Soft paint (UX-417): the disc's edge stays crisp, the fine noise is
    /// blended away inside, the darks are lifted by the haze, and the same
    /// seed paints the same.
    #[test]
    fn soft_paint_blends_inside_and_keeps_edges() {
        let img = disc();
        let p = SoftParams {
            size: 6,
            ..Default::default()
        };
        let out = soft_paint(&img, img.rect(), &p);
        let at = |x, y| out.get(x, y)[0] as i32;
        assert!(at(60, 60) > 40, "the dark lifted: {}", at(60, 60));
        assert!(at(60, 60) < 110, "still dark: {}", at(60, 60));
        assert!(
            at(28, 60) - at(22, 60) < -70,
            "the edge: {} {}",
            at(22, 60),
            at(28, 60)
        );
        let spread = |o: &Image| {
            let v: Vec<i32> = (50..70)
                .flat_map(|y| (50..70).map(move |x| (x, y)))
                .map(|(x, y)| o.get(x, y)[0] as i32)
                .collect();
            v.iter().max().unwrap() - v.iter().min().unwrap()
        };
        assert!(
            spread(&out) <= spread(&img) / 3,
            "{} vs {}",
            spread(&out),
            spread(&img)
        );
        assert_eq!(out, soft_paint(&img, img.rect(), &p));
        let tiny = Image::new(1, 1, [9, 9, 9]);
        assert_eq!(soft_paint(&tiny, tiny.rect(), &p).w, 1);
    }

    /// More smoothness, a smoother patch.
    #[test]
    fn smoothness_blends_more() {
        let mut img = Image::new(120, 90, [0, 0, 0]);
        for y in 0..90 {
            for x in 0..120 {
                let v = 90 + ((x * 31 + y * 17) % 23) as u8 * 3 + (x / 15) as u8 * 8;
                img.set(x, y, [v, v / 2, 200 - v / 2]);
            }
        }
        let rough = |s| {
            let p = SoftParams {
                size: 5,
                smoothness: s,
                strokes: 0,
                haze: 0,
                ..Default::default()
            };
            let o = soft_paint(&img, img.rect(), &p);
            (20..70)
                .flat_map(|y| (20..100).map(move |x| (x, y)))
                .map(|(x, y)| (o.get(x + 1, y)[0] as i32 - o.get(x, y)[0] as i32).abs())
                .sum::<i32>()
        };
        assert!(rough(100) < rough(0), "{} vs {}", rough(100), rough(0));
    }

    /// The blur worked a row at a time gives each pixel exactly the sum of
    /// its taps in order, at every size and width of blur.
    #[test]
    fn the_blur_is_its_plain_sum_bit_for_bit() {
        for (w, h, sigma) in [(1, 1, 3.0), (7, 3, 0.5), (40, 31, 2.3), (33, 50, 20.0)] {
            let v: Vec<f32> = (0..w * h)
                .map(|i| ((i * 2654435761usize) % 1000) as f32 / 999.0)
                .collect();
            let (a, b) = (blurred(&v, w, h, sigma), blurred_plainly(&v, w, h, sigma));
            assert_eq!(a.len(), b.len());
            for (i, (x, y)) in a.iter().zip(&b).enumerate() {
                assert_eq!(x.to_bits(), y.to_bits(), "{w}x{h} sigma {sigma} at {i}");
            }
        }
    }
}

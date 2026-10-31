//! Beauty and Reshape face (docs/requirements/beauty.md): portrait retouches
//! confined to the regions of each face, drawn from its 478 points (the
//! face finder's, `crate::ai::faces`).

use crate::core::{Image, Rect};
use crate::ops::develop::color::{linear_to_srgb, oklab, oklab_to_linear, srgb_to_linear};
use crate::ops::develop::guided::{box_mean, guided_self};

/// A face's points, in the picture (MediaPipe's face mesh: 468 points and
/// 10 of the irises).
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub points: Vec<[f32; 2]>,
}

/// The outer corner of the face's right eye (on the picture's left) and of
/// its left eye.
pub const RIGHT_EYE_CORNER: usize = 33;
pub const LEFT_EYE_CORNER: usize = 263;
/// The face's outline, around.
pub const OVAL: [usize; 36] = [
    10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152,
    148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109,
];
pub const RIGHT_EYE: [usize; 16] = [
    33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246,
];
pub const LEFT_EYE: [usize; 16] = [
    263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466,
];
pub const RIGHT_BROW: [usize; 10] = [70, 63, 105, 66, 107, 55, 65, 52, 53, 46];
pub const LEFT_BROW: [usize; 10] = [300, 293, 334, 296, 336, 285, 295, 282, 283, 276];
/// The lips' outer outline.
pub const LIPS: [usize; 20] = [
    61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185,
];
/// The lips' inner outline: the open mouth.
pub const MOUTH: [usize; 20] = [
    78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191,
];
pub const CHIN: usize = 152;
pub const FOREHEAD: usize = 10;
/// The sides of the nose (its wings) and the corners of the mouth.
pub const NOSE_SIDES: [usize; 2] = [129, 358];
pub const MOUTH_CORNERS: [usize; 2] = [61, 291];
/// The outline's points on the cheeks and jaw, each side (Face width).
pub const CHEEKS: [[usize; 6]; 2] = [[234, 93, 132, 58, 172, 136], [454, 323, 361, 288, 397, 365]];

type P = [f32; 2];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn len(a: P) -> f32 {
    a[0].hypot(a[1])
}
fn mean(pts: impl Iterator<Item = P>) -> P {
    let (mut s, mut n) = ([0.0, 0.0], 0.0);
    for p in pts {
        s = [s[0] + p[0], s[1] + p[1]];
        n += 1.0;
    }
    [s[0] / n, s[1] / n]
}

impl Face {
    pub fn at(&self, i: usize) -> P {
        self.points[i]
    }
    fn ring(&self, idx: &[usize]) -> Vec<P> {
        idx.iter().map(|&i| self.points[i]).collect()
    }
    /// The center of an eye's outline.
    pub fn eye(&self, left: bool) -> P {
        mean(
            self.ring(if left { &LEFT_EYE } else { &RIGHT_EYE })
                .into_iter(),
        )
    }
    /// From one side of the face to the other, at the cheeks.
    pub fn width(&self) -> f32 {
        len(sub(self.at(454), self.at(234)))
    }
    /// The distance between the eyes' centers: the scale of the face's
    /// features.
    pub fn span(&self) -> f32 {
        len(sub(self.eye(true), self.eye(false))).max(1.0)
    }
    /// Along the eye line (toward the face's left eye) and across it
    /// (toward the chin).
    fn axes(&self) -> (P, P) {
        let d = sub(self.eye(true), self.eye(false));
        let u = [d[0] / len(d).max(1e-6), d[1] / len(d).max(1e-6)];
        let mut n = [-u[1], u[0]];
        let mid = mean([self.eye(true), self.eye(false)].into_iter());
        if dot(n, sub(self.at(CHIN), mid)) < 0.0 {
            n = [-n[0], -n[1]];
        }
        (u, n)
    }
    /// The outline's box.
    fn bounds(&self) -> (P, P) {
        let mut lo = [f32::MAX; 2];
        let mut hi = [f32::MIN; 2];
        for p in self.ring(&OVAL) {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
        (lo, hi)
    }
}

/// The part of the picture a face's retouch reads and writes: its outline's
/// box grown by `grow` of the face's width, within `roi`.
fn area_of(face: &Face, grow: f32, img: &Image, roi: Rect) -> Option<Rect> {
    let (lo, hi) = face.bounds();
    let g = face.width() * grow;
    let x0 = ((lo[0] - g).floor().max(roi.x as f32) as usize).min(roi.x + roi.w);
    let y0 = ((lo[1] - g).floor().max(roi.y as f32) as usize).min(roi.y + roi.h);
    let x1 = ((hi[0] + g).ceil().max(0.0) as usize)
        .min(roi.x + roi.w)
        .min(img.w);
    let y1 = ((hi[1] + g).ceil().max(0.0) as usize)
        .min(roi.y + roi.h)
        .min(img.h);
    (x1 > x0 && y1 > y0).then(|| Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

/// 1 inside the polygon `pts` (a pixel by its center), 0 outside, over `a`.
fn polygon(pts: &[P], a: Rect) -> Vec<f32> {
    let mut out = vec![0f32; a.w * a.h];
    for row in 0..a.h {
        let y = (a.y + row) as f32 + 0.5;
        let mut xs: Vec<f32> = Vec::new();
        for i in 0..pts.len() {
            let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
            if (p[1] <= y) != (q[1] <= y) {
                xs.push(p[0] + (y - p[1]) / (q[1] - p[1]) * (q[0] - p[0]));
            }
        }
        xs.sort_by(f32::total_cmp);
        for pair in xs.chunks(2) {
            if let [l, r] = pair {
                let from = (l - 0.5 - a.x as f32).ceil().max(0.0) as usize;
                let to = ((r - 0.5 - a.x as f32).floor() + 1.0).clamp(0.0, a.w as f32) as usize;
                for v in &mut out[row * a.w + from.min(a.w)..row * a.w + to.max(from.min(a.w))] {
                    *v = 1.0;
                }
            }
        }
    }
    out
}

/// `pts` moved away from their center by `k` (1.2 = a fifth larger).
fn grown(pts: &[P], k: f32) -> Vec<P> {
    let c = mean(pts.iter().copied());
    pts.iter()
        .map(|p| [c[0] + (p[0] - c[0]) * k, c[1] + (p[1] - c[1]) * k])
        .collect()
}

/// A Gaussian blur of `sigma` pixels, near enough: three box means.
fn blur(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    // Three boxes of radius r have a variance of r (r + 1).
    let r = (((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).round() as usize;
    if r == 0 {
        return src.to_vec();
    }
    let a = box_mean(src, w, h, r);
    let b = box_mean(&a, w, h, r);
    box_mean(&b, w, h, r)
}

/// The mean of `src` over the pixels where `m` is, weighted by it, around
/// each pixel (`sigma`): what is outside the mask does not bleed in.
fn masked_blur(src: &[f32], m: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let num: Vec<f32> = src.iter().zip(m).map(|(v, k)| v * k).collect();
    let (a, b) = (blur(&num, w, h, sigma), blur(m, w, h, sigma));
    a.iter()
        .zip(&b)
        .zip(src)
        .map(|((n, d), s)| if *d > 1e-4 { n / d } else { *s })
        .collect()
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lab_of(p: [f32; 3]) -> [f32; 3] {
    oklab(p.map(|v| srgb_to_linear(v.clamp(0.0, 1.0))))
}

fn rgb_of(lab: [f32; 3]) -> [f32; 3] {
    oklab_to_linear(lab).map(|v| linear_to_srgb(v.clamp(0.0, 1.0)))
}

/// BE-4: the parts of Beauty, each 0 to 1, already scaled by Strength.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beauty {
    pub skin: f32,
    pub tone: f32,
    pub eyes: f32,
    pub teeth: f32,
}

/// BE-2: what a face operation says when there is no face to work on.
pub fn no_face() -> String {
    crate::i18n::en_args(
        "No face found (faces narrower than 40 pixels are not retouched).",
        &[],
    )
}

/// The planes of `img` over `a`, 0 to 1.
fn planes(img: &Image, a: Rect) -> [Vec<f32>; 3] {
    let mut out = [
        vec![0f32; a.w * a.h],
        vec![0f32; a.w * a.h],
        vec![0f32; a.w * a.h],
    ];
    for y in 0..a.h {
        for x in 0..a.w {
            let p = img.get(a.x + x, a.y + y);
            for c in 0..3 {
                out[c][y * a.w + x] = p[c] as f32 / 255.0;
            }
        }
    }
    out
}

/// `img`'s skin over `a` smoothed and evened (BE-4), blended by its mask.
fn skin(img: &mut Image, face: &Face, a: Rect, b: &Beauty) {
    let (w, h) = (a.w, a.h);
    let s = face.span();
    let oval = polygon(&face.ring(&OVAL), a);
    let mut parts = vec![0f32; w * h];
    for ring in [
        grown(&face.ring(&RIGHT_EYE), 1.35),
        grown(&face.ring(&LEFT_EYE), 1.35),
        grown(&face.ring(&RIGHT_BROW), 1.2),
        grown(&face.ring(&LEFT_BROW), 1.2),
        grown(&face.ring(&LIPS), 1.1),
    ] {
        for (p, q) in parts.iter_mut().zip(polygon(&ring, a)) {
            *p = p.max(q);
        }
    }
    let base: Vec<f32> = oval
        .iter()
        .zip(&parts)
        .map(|(o, p)| o * (1.0 - p))
        .collect();
    let rgb = planes(img, a);
    let lab: Vec<[f32; 3]> = (0..w * h)
        .map(|i| lab_of([rgb[0][i], rgb[1][i], rgb[2][i]]))
        .collect();
    // The face's own skin: the mean of the skin, then again without what is
    // far from it (hair, shadow, a beard).
    let mut skin = [0f32; 3];
    for pass in 0..2 {
        let (mut sum, mut n) = ([0f32; 3], 0f32);
        for i in 0..w * h {
            if base[i] < 0.5 {
                continue;
            }
            let l = lab[i];
            if pass == 1
                && ((l[0] - skin[0]).abs() > 0.15 || (l[1] - skin[1]).hypot(l[2] - skin[2]) > 0.05)
            {
                continue;
            }
            for c in 0..3 {
                sum[c] += l[c];
            }
            n += 1.0;
        }
        if n < 1.0 {
            return;
        }
        skin = sum.map(|v| v / n);
    }
    // Only what is colored like the skin: hair over the forehead, glasses,
    // nostrils and shadows stay.
    let hard: Vec<f32> = (0..w * h)
        .map(|i| {
            let l = lab[i];
            let d = ((l[1] - skin[1]) / 0.04).hypot((l[2] - skin[2]) / 0.045)
                + ((l[0] - skin[0]) / 0.2).abs();
            base[i] * (1.0 - smooth(1.2, 2.2, d))
        })
        .collect();
    let feather = blur(&hard, w, h, s * 0.02);
    // Faded to nothing at the outline, so what is beyond it (hair, the
    // background) never takes the skin's color.
    let inside = blur(&oval, w, h, s * 0.02);
    // The broad tones: smoothed where the skin's changes are small (its
    // bumps and spots), not across the nose's or the jaw's edges.
    let low: Vec<Vec<f32>> = rgb
        .iter()
        .map(|p| guided_self(p, w, h, (s * 0.08).round().max(1.0) as usize, 0.0015))
        .collect();
    let fine: Vec<Vec<f32>> = rgb
        .iter()
        .map(|p| masked_blur(p, &hard, w, h, (s * 0.015).max(1.5)))
        .collect();
    // Spots: darker or redder than all around them at a spot's distance (a
    // crease is not: it is as dark further along), filled from the skin
    // around them.
    let ring = (s * 0.06).max(4.0);
    let lum: Vec<f32> = (0..w * h)
        .map(|i| 0.3 * fine[0][i] + 0.59 * fine[1][i] + 0.11 * fine[2][i])
        .collect();
    let redness: Vec<f32> = (0..w * h)
        .map(|i| fine[0][i] - (fine[1][i] + fine[2][i]) / 2.0)
        .collect();
    let around_of = |x: usize, y: usize, plane: &[f32], darkest: bool| {
        let mut best = if darkest { f32::MAX } else { f32::MIN };
        for k in 0..12 {
            let t = k as f32 * std::f32::consts::TAU / 12.0;
            let qx = (x as f32 + ring * t.cos())
                .round()
                .clamp(0.0, (w - 1) as f32) as usize;
            let qy = (y as f32 + ring * t.sin())
                .round()
                .clamp(0.0, (h - 1) as f32) as usize;
            let v = plane[qy * w + qx];
            best = if darkest { best.min(v) } else { best.max(v) };
        }
        best
    };
    let mut spot = vec![0f32; w * h];
    if b.skin > 0.0 {
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if hard[i] <= 0.0 {
                    continue;
                }
                let dark = around_of(x, y, &lum, true) - lum[i];
                let red = redness[i] - around_of(x, y, &redness, false);
                spot[i] = smooth(0.015, 0.05, dark).max(smooth(0.02, 0.06, red));
            }
        }
        spot = blur(&spot, w, h, ring / 3.0)
            .into_iter()
            .map(|v| (2.0 * v).min(1.0))
            .collect();
    }
    let clear: Vec<f32> = hard.iter().zip(&spot).map(|(m, p)| m * (1.0 - p)).collect();
    let around: Vec<Vec<f32>> = if b.skin > 0.0 {
        rgb.iter()
            .map(|p| masked_blur(p, &clear, w, h, ring))
            .collect()
    } else {
        Vec::new()
    };
    let big: Vec<Vec<f32>> = if b.tone > 0.0 {
        rgb.iter()
            .map(|p| masked_blur(p, &hard, w, h, s * 0.35))
            .collect()
    } else {
        Vec::new()
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let m = feather[i] * smooth(0.5, 0.95, inside[i]);
            if m <= 0.0 {
                continue;
            }
            let px = [rgb[0][i], rgb[1][i], rgb[2][i]];
            let lo = [low[0][i], low[1][i], low[2][i]];
            let fi = [fine[0][i], fine[1][i], fine[2][i]];
            // The skin's bumps and spots, between its texture and its
            // broad tones; a spot is darker or redder than around it.
            let mid = [fi[0] - lo[0], fi[1] - lo[1], fi[2] - lo[2]];
            let k_fine = 0.8 * b.skin;
            let mut v: [f32; 3] = std::array::from_fn(|c| {
                lo[c] + mid[c] * (1.0 - b.skin) + (px[c] - fi[c]) * (1.0 - k_fine)
            });
            let gone = spot[i] * (2.0 * b.skin).min(1.0);
            if gone > 0.0 {
                for c in 0..3 {
                    let filled = around[c][i] + (px[c] - fi[c]) * (1.0 - k_fine);
                    v[c] += (filled - v[c]) * gone;
                }
            }
            if b.tone > 0.0 {
                let (l0, l1) = (lab_of(lo), lab_of([big[0][i], big[1][i], big[2][i]]));
                let even = [
                    l0[0] + (l1[0] - l0[0]) * 0.3 * b.tone,
                    l0[1] + (l1[1] - l0[1]) * b.tone,
                    l0[2] + (l1[2] - l0[2]) * b.tone,
                ];
                let (r0, r1) = (rgb_of(l0), rgb_of(even));
                for c in 0..3 {
                    v[c] += r1[c] - r0[c];
                }
            }
            let out: [u8; 3] = std::array::from_fn(|c| {
                ((px[c] + (v[c] - px[c]) * m).clamp(0.0, 1.0) * 255.0).round() as u8
            });
            img.set(a.x + x, a.y + y, out);
        }
    }
}

/// `retouch` of `img` over the box of `ring` (grown by `k`), blended by the
/// ring's feathered mask.
fn in_ring(
    img: &mut Image,
    roi: Rect,
    ring: &[P],
    k: f32,
    feather: f32,
    retouch: impl Fn(&Image, Rect) -> Image,
) {
    let pts = grown(ring, k);
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in &pts {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    let g = 3.0 * feather;
    let x0 = ((lo[0] - g).floor().max(roi.x as f32) as usize).min(roi.x + roi.w);
    let y0 = ((lo[1] - g).floor().max(roi.y as f32) as usize).min(roi.y + roi.h);
    let x1 = ((hi[0] + g).ceil().max(0.0) as usize)
        .min(roi.x + roi.w)
        .min(img.w);
    let y1 = ((hi[1] + g).ceil().max(0.0) as usize)
        .min(roi.y + roi.h)
        .min(img.h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let a = Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    };
    let mask = blur(&polygon(&pts, a), a.w, a.h, feather);
    let done = retouch(img, a);
    for y in 0..a.h {
        for x in 0..a.w {
            let m = mask[y * a.w + x];
            if m <= 0.0 {
                continue;
            }
            let (p, q) = (img.get(a.x + x, a.y + y), done.get(a.x + x, a.y + y));
            img.set(
                a.x + x,
                a.y + y,
                std::array::from_fn(|c| {
                    (p[c] as f32 + (q[c] as f32 - p[c] as f32) * m).round() as u8
                }),
            );
        }
    }
}

/// BE-4: Beauty on `faces` within `roi`.
pub fn beauty(src: &Image, roi: Rect, faces: &[Face], b: &Beauty) -> Result<Image, String> {
    let mut out = src.clone();
    let mut any = false;
    for face in faces {
        let Some(a) = area_of(face, 0.1, src, roi) else {
            continue;
        };
        any = true;
        if b.skin > 0.0 || b.tone > 0.0 {
            skin(&mut out, face, a, b);
        }
        let f = face.span() * 0.012;
        if b.eyes > 0.0 {
            let (up, detail) = ((b.eyes * 100.0) as i32, (b.eyes * 60.0) as i32);
            for ring in [face.ring(&RIGHT_EYE), face.ring(&LEFT_EYE)] {
                in_ring(&mut out, roi, &ring, 1.1, f, |img, r| {
                    crate::ops::fx::enhance_b::teeth_eyes::brighten_eyes(img, r, up, detail)
                });
            }
        }
        if b.teeth > 0.0 {
            let (white, up) = ((b.teeth * 100.0) as i32, (b.teeth * 50.0) as i32);
            in_ring(&mut out, roi, &face.ring(&MOUTH), 1.0, f, |img, r| {
                crate::ops::fx::enhance_b::teeth_eyes::whiten_teeth(img, r, white, up)
            });
        }
    }
    if !any {
        return Err(no_face());
    }
    Ok(out)
}

/// BE-6: Reshape face's sliders, each −1 to 1 (−50 to 50 on the panel).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reshape {
    pub width: f32,
    pub chin: f32,
    pub eyes: f32,
    pub nose: f32,
    pub mouth: f32,
}

/// A move of the picture around `c` by `v`, falling to nothing at `r`.
struct Shift {
    c: P,
    v: P,
    r: f32,
}

/// A feature grown by `k` about `c`, all of it within `r`, falling to
/// nothing at `2 r`.
struct Scale {
    c: P,
    k: f32,
    r: f32,
}

fn falloff(t: f32) -> f32 {
    if t >= 1.0 {
        0.0
    } else {
        let q = 1.0 - t * t;
        q * q
    }
}

/// Where the picture at `p` comes from: each group of shifts moves by the
/// average of its moves (weighted by nearness), as far as the nearest one
/// reaches, so neighbors that move alike do not add up; each eye scales.
fn source(p: P, groups: &[Vec<Shift>], scales: &[Scale]) -> P {
    let mut d = [0f32; 2];
    for g in groups {
        let (mut sum, mut wsum, mut wmax) = ([0f32; 2], 0f32, 0f32);
        for s in g {
            let w = falloff(len(sub(p, s.c)) / s.r);
            sum = [sum[0] + s.v[0] * w, sum[1] + s.v[1] * w];
            wsum += w;
            wmax = wmax.max(w);
        }
        if wsum > 0.0 {
            d = [d[0] + sum[0] / wsum * wmax, d[1] + sum[1] / wsum * wmax];
        }
    }
    let mut q = [p[0] - d[0], p[1] - d[1]];
    for s in scales {
        let e = sub(q, s.c);
        let t = len(e) / s.r;
        let w = if t <= 1.0 {
            1.0
        } else {
            smooth(0.0, 1.0, 2.0 - t)
        };
        if w > 0.0 {
            let f = 1.0 / (1.0 + s.k * w);
            q = [s.c[0] + e[0] * f, s.c[1] + e[1] * f];
        }
    }
    q
}

/// BE-6: Reshape face on `faces` within `roi`.
pub fn reshape(src: &Image, roi: Rect, faces: &[Face], r: &Reshape) -> Result<Image, String> {
    let mut out = src.clone();
    let mut any = false;
    for face in faces {
        let Some(a) = area_of(face, 0.5, src, roi) else {
            continue;
        };
        any = true;
        if *r == Reshape::default() {
            continue;
        }
        let (u, n) = face.axes();
        let w = face.width();
        let height = len(sub(face.at(CHIN), face.at(FOREHEAD)));
        let mid = mean([face.at(CHIN), face.at(FOREHEAD)].into_iter());
        let along = |v: P, k: f32| [v[0] * k, v[1] * k];
        let mut groups: Vec<Vec<Shift>> = Vec::new();
        if r.width != 0.0 {
            let mut g = Vec::new();
            for side in CHEEKS {
                for i in side {
                    let c = face.at(i);
                    let out_dir = if dot(sub(c, mid), u) >= 0.0 {
                        u
                    } else {
                        [-u[0], -u[1]]
                    };
                    g.push(Shift {
                        c,
                        v: along(out_dir, r.width * 0.04 * w),
                        r: 0.3 * w,
                    });
                }
            }
            groups.push(g);
        }
        if r.chin != 0.0 {
            groups.push(vec![Shift {
                c: face.at(CHIN),
                v: along(n, r.chin * 0.06 * height),
                r: 0.35 * w,
            }]);
        }
        for (amount, pair, k, reach) in [
            (r.nose, NOSE_SIDES, 0.2, 0.8),
            (r.mouth, MOUTH_CORNERS, 0.15, 0.6),
        ] {
            if amount == 0.0 {
                continue;
            }
            let (p, q) = (face.at(pair[0]), face.at(pair[1]));
            let half = len(sub(q, p)) / 2.0;
            let c = mean([p, q].into_iter());
            groups.push(
                [p, q]
                    .into_iter()
                    .map(|e| {
                        let o = if dot(sub(e, c), u) >= 0.0 {
                            u
                        } else {
                            [-u[0], -u[1]]
                        };
                        Shift {
                            c: e,
                            v: along(o, amount * k * half),
                            r: reach * 2.0 * half,
                        }
                    })
                    .collect(),
            );
        }
        let scales: Vec<Scale> = if r.eyes != 0.0 {
            [false, true]
                .into_iter()
                .map(|left| {
                    let ring = face.ring(if left { &LEFT_EYE } else { &RIGHT_EYE });
                    let c = face.eye(left);
                    let reach = ring.iter().map(|p| len(sub(*p, c))).fold(0.0, f32::max);
                    Scale {
                        c,
                        k: r.eyes * 0.25,
                        r: reach * 1.15,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let before = out.clone();
        for y in a.y..a.y + a.h {
            for x in a.x..a.x + a.w {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let q = source(p, &groups, &scales);
                if (q[0] - p[0]).abs() < 1e-3 && (q[1] - p[1]).abs() < 1e-3 {
                    continue;
                }
                let v = sample(&before, q[0] - 0.5, q[1] - 0.5);
                out.set(x, y, v);
            }
        }
    }
    if !any {
        return Err(no_face());
    }
    Ok(out)
}

/// `img` at (x, y), bilinear, the edge repeated.
fn sample(img: &Image, x: f32, y: f32) -> [u8; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let at = |dx: isize, dy: isize| img.get_clamped(x0 as isize + dx, y0 as isize + dy);
    let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
    std::array::from_fn(|i| {
        let top = a[i] as f32 * (1.0 - tx) + b[i] as f32 * tx;
        let bottom = c[i] as f32 * (1.0 - tx) + d[i] as f32 * tx;
        (top * (1.0 - ty) + bottom * ty).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: P = [200.0, 240.0];
    const RX: f32 = 80.0;
    const RY: f32 = 105.0;

    /// Points on an ellipse at `c`, `n` of them, from angle `start` around.
    fn ring(c: P, rx: f32, ry: f32, n: usize, start: f32) -> Vec<P> {
        (0..n)
            .map(|k| {
                let t = start + k as f32 * std::f32::consts::TAU / n as f32;
                [c[0] + rx * t.cos(), c[1] + ry * t.sin()]
            })
            .collect()
    }

    fn eye_at(left: bool) -> P {
        [C[0] + if left { 28.0 } else { -28.0 }, C[1] - 20.0]
    }

    /// A drawn face's points: its outline, eyes, brows, lips and nose
    /// where the face below has them.
    fn face() -> Face {
        let mut points = vec![C; 478];
        let mut put = |idx: &[usize], pts: Vec<P>| {
            for (&i, p) in idx.iter().zip(pts) {
                points[i] = p;
            }
        };
        put(&OVAL, ring(C, RX, RY, 36, -std::f32::consts::FRAC_PI_2));
        put(
            &RIGHT_EYE,
            ring(eye_at(false), 14.0, 6.0, 16, std::f32::consts::PI),
        );
        put(&LEFT_EYE, ring(eye_at(true), 14.0, 6.0, 16, 0.0));
        put(
            &RIGHT_BROW,
            ring([C[0] - 28.0, C[1] - 38.0], 16.0, 3.0, 10, 0.0),
        );
        put(
            &LEFT_BROW,
            ring([C[0] + 28.0, C[1] - 38.0], 16.0, 3.0, 10, 0.0),
        );
        put(
            &LIPS,
            ring([C[0], C[1] + 50.0], 24.0, 9.0, 20, std::f32::consts::PI),
        );
        put(
            &MOUTH,
            ring([C[0], C[1] + 50.0], 18.0, 2.0, 20, std::f32::consts::PI),
        );
        put(
            &NOSE_SIDES,
            vec![[C[0] - 12.0, C[1] + 20.0], [C[0] + 12.0, C[1] + 20.0]],
        );
        Face { points }
    }

    const SKIN: [u8; 3] = [224, 172, 140];
    /// Spots on the cheeks.
    const SPOTS: [P; 3] = [[155.0, 260.0], [245.0, 270.0], [170.0, 300.0]];

    fn inside(p: P, c: P, rx: f32, ry: f32) -> bool {
        let (dx, dy) = ((p[0] - c[0]) / rx, (p[1] - c[1]) / ry);
        dx * dx + dy * dy <= 1.0
    }

    /// Fine skin texture: −6 to 6, from the pixel's place.
    fn grain(x: usize, y: usize) -> i32 {
        (((x * 73856093) ^ (y * 19349663)) % 13) as i32 - 6
    }

    /// The face itself: skin with texture and spots, white eyes with dark
    /// irises, brows, red lips, on a gray-blue textured background.
    fn picture() -> Image {
        let (w, h) = (640, 480);
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let g = grain(x, y);
                let mut v = [(90 + g) as u8, (100 + g) as u8, (120 + g) as u8];
                if inside(p, C, RX, RY) {
                    v = SKIN.map(|c| (c as i32 + g) as u8);
                    if SPOTS.iter().any(|s| inside(p, *s, 3.0, 3.0)) {
                        v = [200, 140, 115];
                    }
                }
                for left in [false, true] {
                    if inside(p, eye_at(left), 14.0, 6.0) {
                        v = if inside(p, eye_at(left), 5.0, 5.0) {
                            [40, 60, 50]
                        } else {
                            [235, 232, 228]
                        };
                    }
                    let b = [eye_at(left)[0], C[1] - 38.0];
                    if inside(p, b, 16.0, 3.0) {
                        v = [70, 50, 40];
                    }
                }
                if inside(p, [C[0], C[1] + 50.0], 24.0, 9.0) {
                    v = [170, 50, 60];
                }
                img.set(x, y, v);
            }
        }
        img
    }

    fn all(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    /// The spread of green over a patch of cheek without spots.
    fn texture(img: &Image) -> f32 {
        let vals: Vec<f32> = (232..250)
            .flat_map(|y| (193..207).map(move |x| (x, y)))
            .map(|(x, y)| img.get(x, y)[1] as f32)
            .collect();
        let m = vals.iter().sum::<f32>() / vals.len() as f32;
        (vals.iter().map(|v| (v - m).powi(2)).sum::<f32>() / vals.len() as f32).sqrt()
    }

    /// BE-4: at full Smooth skin the spots go and the texture's spread
    /// halves at least but a fifth of it stays; the background and the
    /// eyes stay.
    #[test]
    fn smooth_skin_takes_spots_out_and_keeps_some_texture() {
        let img = picture();
        let b = Beauty {
            skin: 1.0,
            ..Default::default()
        };
        let out = beauty(&img, all(&img), &[face()], &b).unwrap();
        let (t0, t1) = (texture(&img), texture(&out));
        assert!(t1 <= t0 * 0.5, "texture {t0} -> {t1}");
        assert!(t1 >= t0 * 0.2, "texture {t0} -> {t1}: too smooth");
        for s in SPOTS {
            let p = out.get(s[0] as usize, s[1] as usize);
            assert!(
                (p[0] as i32 - SKIN[0] as i32).abs() < 20
                    && (p[1] as i32 - SKIN[1] as i32).abs() < 20,
                "spot at {s:?} is {p:?}"
            );
        }
        for (x, y) in [(10, 10), (600, 400), (110, 240), (300, 240)] {
            assert_eq!(out.get(x, y), img.get(x, y), "background at {x},{y}");
        }
        for left in [false, true] {
            let e = eye_at(left);
            for (x, y) in [(e[0] - 9.0, e[1]), (e[0], e[1])] {
                let (a, b) = (
                    img.get(x as usize, y as usize),
                    out.get(x as usize, y as usize),
                );
                assert!(
                    (0..3).all(|c| (a[c] as i32 - b[c] as i32).abs() <= 1),
                    "eye at {x},{y}: {a:?} -> {b:?}"
                );
            }
        }
    }

    /// BE-4: nothing asked changes nothing.
    #[test]
    fn nothing_asked_changes_nothing() {
        let img = picture();
        assert_eq!(
            beauty(&img, all(&img), &[face()], &Beauty::default()).unwrap(),
            img
        );
        assert_eq!(
            reshape(&img, all(&img), &[face()], &Reshape::default()).unwrap(),
            img
        );
    }

    /// BE-2: no face is said, with no change.
    #[test]
    fn no_face_is_said() {
        let img = picture();
        let b = Beauty {
            skin: 1.0,
            ..Default::default()
        };
        assert_eq!(beauty(&img, all(&img), &[], &b), Err(no_face()));
        // A selection away from the face has none either.
        let away = Rect {
            x: 500,
            y: 0,
            w: 140,
            h: 100,
        };
        assert_eq!(beauty(&img, away, &[face()], &b), Err(no_face()));
        let r = Reshape {
            eyes: 1.0,
            ..Default::default()
        };
        assert_eq!(reshape(&img, all(&img), &[], &r), Err(no_face()));
    }

    /// BE-5: only the part of the face inside the selection changes.
    #[test]
    fn beauty_stays_in_the_selection() {
        let img = picture();
        let left = Rect {
            x: 0,
            y: 0,
            w: 200,
            h: 480,
        };
        let b = Beauty {
            skin: 1.0,
            tone: 1.0,
            ..Default::default()
        };
        let out = beauty(&img, left, &[face()], &b).unwrap();
        for y in 0..img.h {
            for x in 200..img.w {
                assert_eq!(out.get(x, y), img.get(x, y), "{x},{y}");
            }
        }
        assert_ne!(out.get(155, 260), img.get(155, 260), "the spot on the left");
    }

    /// BE-4: Even tone draws a blotch of redness toward the skin around it.
    #[test]
    fn even_tone_takes_blotches_out() {
        let mut img = picture();
        let blotch = [150.0, 285.0];
        for y in 0..img.h {
            for x in 0..img.w {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                if inside(p, blotch, 14.0, 14.0) {
                    let v = img.get(x, y);
                    img.set(
                        x,
                        y,
                        [
                            v[0].saturating_add(10),
                            v[1].saturating_sub(25),
                            v[2].saturating_sub(15),
                        ],
                    );
                }
            }
        }
        let b = Beauty {
            tone: 1.0,
            ..Default::default()
        };
        let out = beauty(&img, all(&img), &[face()], &b).unwrap();
        let red = |i: &Image| {
            let p = i.get(blotch[0] as usize, blotch[1] as usize);
            p[0] as i32 - p[1] as i32
        };
        let skin_red = SKIN[0] as i32 - SKIN[1] as i32;
        assert!(
            (red(&out) - skin_red).abs() * 2 <= (red(&img) - skin_red).abs(),
            "redness {} -> {} (skin {skin_red})",
            red(&img),
            red(&out)
        );
    }

    /// BE-6: at Eye size 50 an eye is a quarter larger about its center,
    /// within a pixel; far from the face nothing moves.
    #[test]
    fn eye_size_scales_the_eye() {
        let img = picture();
        let r = Reshape {
            eyes: 1.0,
            ..Default::default()
        };
        let out = reshape(&img, all(&img), &[face()], &r).unwrap();
        // The eye's white ends 14 pixels out from its center; now 17.5.
        let e = eye_at(true);
        let y = e[1] as usize;
        let white_to = |i: &Image| {
            (0..40)
                .take_while(|d| {
                    i.get(e[0] as usize + d, y)[0] > 150 && i.get(e[0] as usize + d, y)[2] > 150
                        || *d < 6
                })
                .last()
                .unwrap() as f32
        };
        let (a, b) = (white_to(&img), white_to(&out));
        assert!((a - 13.0).abs() <= 1.0, "before {a}");
        assert!(
            (b - (a + 1.0) * 1.25 + 1.0).abs() <= 1.0,
            "eye's edge {a} -> {b}"
        );
        for y in 0..img.h {
            for x in 520..img.w {
                assert_eq!(out.get(x, y), img.get(x, y), "{x},{y}");
            }
        }
    }

    /// BE-6: a narrower face moves the cheeks in by about 4 % of the face's
    /// width each side.
    #[test]
    fn face_width_moves_the_cheeks() {
        let img = picture();
        let r = Reshape {
            width: -1.0,
            ..Default::default()
        };
        let out = reshape(&img, all(&img), &[face()], &r).unwrap();
        let y = (C[1] + 20.0) as usize;
        let edge = |i: &Image| (0..i.w).find(|&x| i.get(x, y)[0] > 200).unwrap() as f32;
        let moved = edge(&out) - edge(&img);
        let want = 0.04 * face().width();
        assert!(
            (moved - want).abs() <= want * 0.4 + 1.0,
            "cheek moved {moved}, want about {want}"
        );
    }
}

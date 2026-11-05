//! Filters › Light & atmosphere (UX-355): Lens flare, Sun rays, Light leaks
//! and Fog. The first three lay light over the picture by a screen blend
//! (they only add light, and cannot go past white); Fog mixes a haze in.
//!
//! - Lens flare: a bright glow at a point, with rays, and ghosts of the
//!   light's image along the line through the middle of the picture.
//! - Sun rays: the picture's bright areas smeared away from a point, as
//!   light streams through a gap: each pixel gathers what lies between it
//!   and the point.
//! - Light leaks: warm or colored light that has got into the film from a
//!   side, in blotches that a seed draws.
//! - Fog: a haze thickest at the bottom, the middle, the top or all over,
//!   in banks that a seed draws.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::{prepared, rows};

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A repeatable value 0..1 for the point `(x, y)` of a lattice under `seed`.
fn hash2(seed: u32, x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA6B)
        ^ seed.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth noise 0..1.
fn noise(seed: u32, x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (x - xi, y - yi);
    let (tx, ty) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (xi, yi) = (xi as i32, yi as i32);
    let a = hash2(seed, xi, yi) * (1.0 - tx) + hash2(seed, xi + 1, yi) * tx;
    let b = hash2(seed, xi, yi + 1) * (1.0 - tx) + hash2(seed, xi + 1, yi + 1) * tx;
    a * (1.0 - ty) + b * ty
}

/// Noise of four scales, 0..1.
pub(crate) fn fbm(seed: u32, x: f32, y: f32) -> f32 {
    let (mut sum, mut amp, mut norm, mut f) = (0.0, 1.0, 0.0, 1.0);
    for o in 0..4 {
        sum += amp * noise(seed.wrapping_add(o * 977), x * f, y * f);
        norm += amp;
        amp *= 0.5;
        f *= 2.0;
    }
    sum / norm
}

/// `base` with `add` laid over it by a screen blend.
fn screen(base: [f32; 3], add: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|k| 1.0 - (1.0 - base[k]) * (1.0 - add[k].clamp(0.0, 1.0)))
}

/// Writes the pixels (colors 0..1) of an area back into `out`.
fn put(out: &mut Image, roi: Rect, w: usize, pixels: &[[f32; 3]]) {
    for (i, p) in pixels.iter().enumerate() {
        out.set(
            roi.x + i % w,
            roi.y + i / w,
            p.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8),
        );
    }
}

/// The look of a lens flare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlareKind {
    /// Round ghosts and soft rays.
    Round,
    /// Six-sided ghosts (the aperture's blades) and six rays.
    Hexagon,
    /// An oval, with a long horizontal streak.
    Anamorphic,
}

/// Lens flare's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct FlareParams {
    pub kind: FlareKind,
    /// The light's place, percent of the area's width and height.
    pub x: u32,
    pub y: u32,
    /// How bright, percent.
    pub brightness: u32,
    /// How big, percent of the shorter side.
    pub size: u32,
}

impl Default for FlareParams {
    fn default() -> Self {
        FlareParams {
            kind: FlareKind::Hexagon,
            x: 72,
            y: 22,
            brightness: 100,
            size: 30,
        }
    }
}

/// The colors of the ghosts, in turn.
const GHOSTS: [[f32; 3]; 5] = [
    [1.0, 0.6, 0.3],
    [0.4, 0.8, 1.0],
    [0.9, 0.4, 0.9],
    [0.5, 1.0, 0.6],
    [1.0, 0.8, 0.4],
];

/// How far from the point `(dx, dy)` is, for a ghost of `kind` (a hexagon
/// has the same reach in six directions), in units of its radius.
fn ghost_distance(kind: FlareKind, dx: f32, dy: f32, aspect: f32) -> f32 {
    match kind {
        FlareKind::Hexagon => {
            let (ax, ay) = (dx.abs(), dy.abs());
            // A regular hexagon with a flat top: the larger of the two
            // measures across its sides.
            (ay * 1.1547).max(ax + ay * 0.5773)
        }
        FlareKind::Round => (dx * dx + dy * dy).sqrt(),
        FlareKind::Anamorphic => ((dx / aspect).powi(2) + dy * dy).sqrt(),
    }
}

/// Lays a lens flare over `roi` of `src`; pixels outside are unchanged.
pub fn lens_flare(src: &Image, roi: Rect, p: &FlareParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let side = w.min(h) as f32;
    let r0 = (p.size.clamp(1, 100) as f32 / 100.0 * side * 0.5).max(2.0);
    let bright = p.brightness.clamp(1, 300) as f32 / 100.0;
    let (sx, sy) = (
        p.x.min(100) as f32 / 100.0 * w as f32,
        p.y.min(100) as f32 / 100.0 * h as f32,
    );
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let (ax, ay) = (cx - sx, cy - sy);
    // The ghosts' places along the axis, their sizes and strengths.
    let ghosts: [(f32, f32, f32); 5] = [
        (0.45, 0.22, 0.30),
        (0.9, 0.12, 0.35),
        (1.25, 0.35, 0.20),
        (1.6, 0.16, 0.30),
        (2.0, 0.5, 0.18),
    ];
    let aspect = if p.kind == FlareKind::Anamorphic {
        2.5
    } else {
        1.0
    };
    let pixels = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let (dx, dy) = (px - sx, py - sy);
                let r = (dx * dx + dy * dy).sqrt();
                let mut light = [0.0f32; 3];
                // The glow: a hot core and a wide, warm halo.
                let core = (-(r / (0.12 * r0)).powi(2)).exp() + 0.45 * (-(r / (0.7 * r0))).exp();
                for k in 0..3 {
                    light[k] += core * [1.0, 0.92, 0.8][k];
                }
                // Rays.
                let ray = match p.kind {
                    FlareKind::Hexagon => {
                        let theta = dy.atan2(dx);
                        (3.0 * theta).cos().abs().powf(60.0) * (-(r / (2.2 * r0))).exp() * 0.9
                    }
                    FlareKind::Round => {
                        let theta = dy.atan2(dx);
                        (2.0 * theta).cos().abs().powf(120.0) * (-(r / (1.2 * r0))).exp() * 0.5
                    }
                    FlareKind::Anamorphic => {
                        (-(dy.abs() / (0.03 * r0))).exp() * (-(dx.abs() / (5.0 * r0))).exp() * 0.9
                    }
                };
                light[0] += ray * 0.9;
                light[1] += ray * 0.95;
                light[2] += ray;
                // Ghosts: discs with a bright rim along the axis.
                for (i, &(t, rad, strength)) in ghosts.iter().enumerate() {
                    let (gx, gy) = (sx + ax * t, sy + ay * t);
                    let rho = ghost_distance(p.kind, px - gx, py - gy, aspect)
                        / (rad * r0 * 2.0).max(1.0);
                    if rho < 1.2 {
                        let body = smoothstep(1.1, 0.9, rho) * 0.5;
                        let rim = (-((rho - 0.95) / 0.07).powi(2)).exp() * 0.9;
                        let v = (body + rim) * strength;
                        for k in 0..3 {
                            light[k] += v * GHOSTS[i % GHOSTS.len()][k];
                        }
                    }
                }
                screen(c[y * w + x], light.map(|v| v * bright))
            })
            .collect()
    });
    put(&mut out, roi, w, &pixels);
    out
}

/// Sun rays' settings.
#[derive(Clone, Debug, PartialEq)]
pub struct RayParams {
    /// The light's place, percent of the area's width and height.
    pub x: u32,
    pub y: u32,
    /// How far the rays reach toward the point, percent of the way.
    pub length: u32,
    /// How strong, percent.
    pub strength: u32,
    /// Only what is brighter than this, percent, makes rays.
    pub threshold: u32,
    /// The rays' warmth, -100 (cool) to 100 (warm).
    pub warmth: i32,
}

impl Default for RayParams {
    fn default() -> Self {
        RayParams {
            x: 70,
            y: 15,
            length: 75,
            strength: 110,
            threshold: 45,
            warmth: 35,
        }
    }
}

/// Lays sun rays over `roi` of `src`; pixels outside are unchanged.
pub fn sun_rays(src: &Image, roi: Rect, p: &RayParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let (sx, sy) = (
        p.x.min(100) as f32 / 100.0 * w as f32,
        p.y.min(100) as f32 / 100.0 * h as f32,
    );
    let reach = p.length.clamp(1, 100) as f32 / 100.0;
    let strength = p.strength.clamp(1, 300) as f32 / 100.0;
    let th = p.threshold.min(99) as f32 / 100.0;
    let warm = p.warmth.clamp(-100, 100) as f32 / 100.0;
    let tint = [1.0 + 0.25 * warm, 1.0, 1.0 - 0.25 * warm];
    // The brightness above the threshold, 0..1, with its color.
    let bright: Vec<[f32; 3]> = c
        .iter()
        .map(|q| {
            let l = 0.3 * q[0] + 0.59 * q[1] + 0.11 * q[2];
            let f = ((l - th) / (1.0 - th)).clamp(0.0, 1.0);
            q.map(|v| v * f)
        })
        .collect();
    let at = |x: f32, y: f32| {
        bright[(y.clamp(0.0, h as f32 - 1.0) as usize) * w + x.clamp(0.0, w as f32 - 1.0) as usize]
    };
    let diagonal = ((w * w + h * h) as f32).sqrt();
    let pixels = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let (vx, vy) = (sx - px, sy - py);
                let dist = (vx * vx + vy * vy).sqrt();
                let n = ((dist * reach / 1.5) as usize).clamp(6, 96);
                let mut sum = [0.0f32; 3];
                for k in 0..n {
                    let t = reach * k as f32 / n as f32;
                    let q = at(px + vx * t, py + vy * t);
                    let fade = 1.0 - k as f32 / n as f32;
                    for j in 0..3 {
                        sum[j] += q[j] * fade;
                    }
                }
                // Stronger near the light.
                let near = 1.0 - 0.5 * (dist / diagonal).min(1.0);
                let add = [0, 1, 2].map(|j| sum[j] / n as f32 * 5.0 * strength * near * tint[j]);
                screen(c[y * w + x], add)
            })
            .collect()
    });
    put(&mut out, roi, w, &pixels);
    out
}

/// The colors of a light leak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeakStyle {
    Warm,
    Sunset,
    Cool,
    Rainbow,
}

/// Where light gets in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeakSide {
    Left,
    Right,
    Top,
    Bottom,
    Around,
}

/// Light leaks' settings.
#[derive(Clone, Debug, PartialEq)]
pub struct LeakParams {
    pub style: LeakStyle,
    pub side: LeakSide,
    /// How strong, percent.
    pub strength: u32,
    /// How far into the picture, percent of the shorter side.
    pub size: u32,
    pub seed: u32,
}

impl Default for LeakParams {
    fn default() -> Self {
        LeakParams {
            style: LeakStyle::Warm,
            side: LeakSide::Left,
            strength: 110,
            size: 55,
            seed: 1,
        }
    }
}

/// The color of a leak at `t` (0..1) in its `style`.
fn leak_color(style: LeakStyle, t: f32) -> [f32; 3] {
    let stops: &[[f32; 3]] = match style {
        LeakStyle::Warm => &[[1.0, 0.35, 0.05], [1.0, 0.65, 0.15], [1.0, 0.9, 0.5]],
        LeakStyle::Sunset => &[[0.9, 0.1, 0.5], [1.0, 0.4, 0.15], [1.0, 0.85, 0.3]],
        LeakStyle::Cool => &[[0.1, 0.8, 0.9], [0.2, 0.4, 1.0], [0.6, 0.3, 0.95]],
        LeakStyle::Rainbow => &[[1.0, 0.2, 0.2], [0.3, 1.0, 0.4], [0.3, 0.4, 1.0]],
    };
    let f = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
    let i = (f as usize).min(stops.len() - 2);
    let u = f - i as f32;
    [0, 1, 2].map(|k| stops[i][k] * (1.0 - u) + stops[i + 1][k] * u)
}

/// Lays light leaks over `roi` of `src`; pixels outside are unchanged.
pub fn light_leaks(src: &Image, roi: Rect, p: &LeakParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let side = w.min(h) as f32;
    let reach = (p.size.clamp(1, 100) as f32 / 100.0 * side).max(2.0);
    let strength = p.strength.clamp(1, 200) as f32 / 100.0;
    let pixels = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                // How far from the side the light comes in, and where along it.
                let (depth, along) = match p.side {
                    LeakSide::Left => (px, py),
                    LeakSide::Right => (w as f32 - px, py),
                    LeakSide::Top => (py, px),
                    LeakSide::Bottom => (h as f32 - py, px),
                    LeakSide::Around => (px.min(w as f32 - px).min(py).min(h as f32 - py), px + py),
                };
                // Blotches along the side, each reaching its own depth.
                let m = fbm(p.seed, along / (0.45 * side), depth / (0.9 * side));
                let local = reach * (0.35 + 1.3 * m);
                let profile = (-(depth / local).powf(1.4) * 2.2).exp();
                let t = fbm(
                    p.seed ^ 0x5bd1,
                    along / (0.7 * side) + 3.0,
                    depth / (1.1 * side),
                );
                let col = leak_color(p.style, t);
                screen(c[y * w + x], col.map(|v| v * profile * strength))
            })
            .collect()
    });
    put(&mut out, roi, w, &pixels);
    out
}

/// Where fog lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FogPlace {
    Bottom,
    Middle,
    Top,
    Everywhere,
}

/// The color of a fog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FogColor {
    White,
    Cool,
    Warm,
    Gray,
}

/// Fog's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct FogParams {
    pub place: FogPlace,
    pub color: FogColor,
    /// How thick, percent.
    pub density: u32,
    /// How far from its place the fog reaches, percent of the height.
    pub reach: u32,
    /// How much the fog lies in banks, percent.
    pub banks: u32,
    pub seed: u32,
}

impl Default for FogParams {
    fn default() -> Self {
        FogParams {
            place: FogPlace::Bottom,
            color: FogColor::White,
            density: 75,
            reach: 60,
            banks: 55,
            seed: 1,
        }
    }
}

/// Lays fog over `roi` of `src`; pixels outside are unchanged.
pub fn fog(src: &Image, roi: Rect, p: &FogParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let density = p.density.clamp(1, 100) as f32 / 100.0;
    let reach = p.reach.clamp(1, 100) as f32 / 100.0;
    let banks = p.banks.min(100) as f32 / 100.0;
    let side = w.min(h) as f32;
    let color = match p.color {
        FogColor::White => [0.92, 0.94, 0.96],
        FogColor::Cool => [0.72, 0.8, 0.92],
        FogColor::Warm => [0.96, 0.88, 0.76],
        FogColor::Gray => [0.6, 0.62, 0.64],
    };
    let pixels = rows(h, |y| {
        (0..w)
            .map(|x| {
                let v = (y as f32 + 0.5) / h as f32;
                // How close to its place this row is: 1 there, 0 at `reach`.
                let near = match p.place {
                    FogPlace::Bottom => 1.0 - smoothstep(0.0, reach, 1.0 - v),
                    FogPlace::Top => 1.0 - smoothstep(0.0, reach, v),
                    FogPlace::Middle => 1.0 - smoothstep(0.0, reach * 0.5, (v - 0.5).abs()),
                    FogPlace::Everywhere => 1.0,
                };
                let n = fbm(p.seed, x as f32 / (0.6 * side), y as f32 / (0.35 * side));
                // Banks: the fog thins and thickens by the noise.
                let alpha = density * near * (1.0 - banks + banks * 2.0 * n).clamp(0.0, 1.5);
                let q = c[y * w + x];
                [0, 1, 2].map(|k| q[k] + (color[k] - q[k]) * alpha.clamp(0.0, 1.0))
            })
            .collect()
    });
    put(&mut out, roi, w, &pixels);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(w: usize, h: usize, v: u8) -> Image {
        Image::new(w, h, [v, v, v])
    }

    fn sum(img: &Image) -> u64 {
        img.px
            .iter()
            .map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64)
            .sum()
    }

    /// Light never takes light away: every pixel is as bright or brighter.
    fn never_darker(before: &Image, after: &Image) -> bool {
        before
            .px
            .iter()
            .zip(&after.px)
            .all(|(a, b)| (0..3).all(|k| b[k] >= a[k]))
    }

    /// The flare is brightest at its light, and every kind only adds light.
    #[test]
    fn lens_flare_shines_at_its_light() {
        let img = gray(160, 120, 20);
        for kind in [FlareKind::Round, FlareKind::Hexagon, FlareKind::Anamorphic] {
            let p = FlareParams {
                kind,
                x: 25,
                y: 30,
                ..Default::default()
            };
            let out = lens_flare(&img, img.rect(), &p);
            assert!(never_darker(&img, &out), "{kind:?}");
            let (lx, ly) = (40, 36);
            assert!(
                out.get(lx, ly)[0] > 240,
                "{kind:?}: the core is white: {:?}",
                out.get(lx, ly)
            );
            assert!(
                out.get(lx, ly)[0] > out.get(150, 100)[0] + 100,
                "{kind:?}: far corner is dark"
            );
        }
    }

    /// A flare has ghosts on the other side of the middle.
    #[test]
    fn lens_flare_has_ghosts_across_the_picture() {
        let img = gray(200, 200, 0);
        let p = FlareParams {
            x: 20,
            y: 20,
            kind: FlareKind::Round,
            brightness: 200,
            ..Default::default()
        };
        let out = lens_flare(&img, img.rect(), &p);
        // Along the diagonal, past the middle, some pixels are lit again.
        let lit = (110..190).filter(|&d| out.get(d, d)[0] > 15).count();
        assert!(lit > 5, "ghosts past the middle: {lit}");
    }

    /// Flare stays in its area.
    #[test]
    fn lens_flare_stays_in_its_area() {
        let img = gray(100, 100, 50);
        let roi = Rect {
            x: 20,
            y: 20,
            w: 50,
            h: 50,
        };
        let out = lens_flare(&img, roi, &FlareParams::default());
        assert_eq!(out.get(5, 5), img.get(5, 5));
        assert_eq!(out.get(90, 90), img.get(90, 90));
        assert_ne!(sum(&out), sum(&img));
    }

    /// Bright areas streak away from the light, and only they do.
    #[test]
    fn sun_rays_stream_from_bright_areas_away_from_the_light() {
        // A bright block to the left of the light, on dark.
        let mut img = gray(200, 100, 10);
        for y in 40..60 {
            for x in 100..120 {
                img.set(x, y, [255, 255, 255]);
            }
        }
        let p = RayParams {
            x: 100,
            y: 50,
            length: 80,
            strength: 100,
            threshold: 50,
            warmth: 0,
        };
        // The light at the middle of the picture, the block just right of it:
        // the rays reach to the right of the block.
        let p = RayParams { x: 50, y: 50, ..p };
        let out = sun_rays(&img, img.rect(), &p);
        assert!(never_darker(&img, &out));
        assert!(
            out.get(150, 50)[0] > img.get(150, 50)[0] + 8,
            "rays beyond the block: {:?}",
            out.get(150, 50)
        );
        assert!(
            out.get(150, 5)[0] <= img.get(150, 5)[0] + 2,
            "none far off the line: {:?}",
            out.get(150, 5)
        );
        // Nothing bright enough: nothing happens.
        let dim = gray(100, 100, 100);
        let none = sun_rays(
            &dim,
            dim.rect(),
            &RayParams {
                threshold: 90,
                ..Default::default()
            },
        );
        assert_eq!(none, dim);
    }

    /// Warmth tints the rays.
    #[test]
    fn warm_rays_are_redder_than_cool_ones() {
        let mut img = gray(120, 80, 0);
        for y in 30..50 {
            for x in 40..60 {
                img.set(x, y, [255, 255, 255]);
            }
        }
        let at = |warmth: i32| {
            let o = sun_rays(
                &img,
                img.rect(),
                &RayParams {
                    x: 20,
                    y: 40,
                    length: 90,
                    strength: 150,
                    threshold: 40,
                    warmth,
                },
            );
            let p = o.get(90, 40);
            p[0] as i32 - p[2] as i32
        };
        assert!(at(100) > at(-100) + 10, "{} vs {}", at(100), at(-100));
    }

    /// Light leaks come in from their side, by the seed, and add light.
    #[test]
    fn light_leaks_come_in_from_their_side() {
        let img = gray(160, 100, 60);
        let left = light_leaks(&img, img.rect(), &LeakParams::default());
        assert!(never_darker(&img, &left));
        let mean = |i: &Image, x0: usize, x1: usize| -> f32 {
            let mut s = 0.0;
            for y in 0..i.h {
                for x in x0..x1 {
                    s += i.get(x, y)[0] as f32;
                }
            }
            s / (i.h * (x1 - x0)) as f32
        };
        assert!(
            mean(&left, 0, 20) > mean(&left, 140, 160) + 15.0,
            "{} vs {}",
            mean(&left, 0, 20),
            mean(&left, 140, 160)
        );
        let right = light_leaks(
            &img,
            img.rect(),
            &LeakParams {
                side: LeakSide::Right,
                ..Default::default()
            },
        );
        assert!(mean(&right, 140, 160) > mean(&right, 0, 20) + 15.0);
        // The seed draws the blotches; the same seed the same ones.
        let again = light_leaks(&img, img.rect(), &LeakParams::default());
        assert_eq!(left, again);
        let other = light_leaks(
            &img,
            img.rect(),
            &LeakParams {
                seed: 9,
                ..Default::default()
            },
        );
        assert_ne!(left, other);
    }

    /// Fog lies where it is asked to and thickens with density.
    #[test]
    fn fog_lies_at_its_place() {
        let img = gray(120, 120, 30);
        let mean_row = |i: &Image, y: usize| -> f32 {
            (0..i.w).map(|x| i.get(x, y)[0] as f32).sum::<f32>() / i.w as f32
        };
        let bottom = fog(
            &img,
            img.rect(),
            &FogParams {
                banks: 0,
                ..Default::default()
            },
        );
        assert!(
            mean_row(&bottom, 115) > mean_row(&bottom, 5) + 40.0,
            "{} vs {}",
            mean_row(&bottom, 115),
            mean_row(&bottom, 5)
        );
        let top = fog(
            &img,
            img.rect(),
            &FogParams {
                place: FogPlace::Top,
                banks: 0,
                ..Default::default()
            },
        );
        assert!(mean_row(&top, 5) > mean_row(&top, 115) + 40.0);
        let thin = fog(
            &img,
            img.rect(),
            &FogParams {
                density: 20,
                banks: 0,
                ..Default::default()
            },
        );
        assert!(mean_row(&bottom, 115) > mean_row(&thin, 115));
        let everywhere = fog(
            &img,
            img.rect(),
            &FogParams {
                place: FogPlace::Everywhere,
                banks: 0,
                ..Default::default()
            },
        );
        assert!((mean_row(&everywhere, 5) - mean_row(&everywhere, 115)).abs() < 2.0);
    }

    /// Banks of fog vary by the seed; no banks, no variation along a row.
    #[test]
    fn fog_banks_follow_the_seed() {
        let img = gray(120, 60, 30);
        let flatp = FogParams {
            place: FogPlace::Everywhere,
            banks: 0,
            ..Default::default()
        };
        let flat = fog(&img, img.rect(), &flatp);
        assert_eq!(flat.get(5, 30), flat.get(100, 30));
        let banked = fog(
            &img,
            img.rect(),
            &FogParams {
                place: FogPlace::Everywhere,
                banks: 100,
                ..Default::default()
            },
        );
        let row: Vec<u8> = (0..120).map(|x| banked.get(x, 30)[0]).collect();
        assert!(
            row.iter().max().unwrap() - row.iter().min().unwrap() > 10,
            "banks vary"
        );
        let other = fog(
            &img,
            img.rect(),
            &FogParams {
                place: FogPlace::Everywhere,
                banks: 100,
                seed: 5,
                ..Default::default()
            },
        );
        assert_ne!(banked, other);
    }

    /// Fog on a fog-colored picture changes nothing it could be seen by.
    #[test]
    fn fog_leaves_its_own_color_alone() {
        let img = Image::new(40, 40, [235, 240, 245]);
        let out = fog(
            &img,
            img.rect(),
            &FogParams {
                place: FogPlace::Everywhere,
                ..Default::default()
            },
        );
        assert!(
            (out.get(20, 20)[0] as i32 - 235).abs() <= 3,
            "{:?}",
            out.get(20, 20)
        );
    }
}

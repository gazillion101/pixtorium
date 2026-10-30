//! UX-320: Edit › Fill › Nature: natural surfaces made from nothing, seen
//! from above, in their own colors: Mountains (a relief map), Water
//! (waves, ripples, or the floor of a pool), Grass and Forest (a canopy).
//!
//! Every surface is a pure function of its settings, its seed and the
//! picture's size: features are sized from the picture's short side, so a
//! phone photo and a scan get the same look.

use crate::core::{Image, Rect};
use crate::ops::develop::color::{par_each, par_fill};
use crate::ops::fx::texture_fill::craquelure::noise;

/// The colors a relief is painted in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Palette {
    Natural,
    Desert,
    /// The tints of a printed relief map.
    Map,
}

/// Mountains' settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mountains {
    /// How large the ranges are, 1..=100.
    pub size: u32,
    /// How broken the ridges are, 0..=100.
    pub roughness: u32,
    /// How much of the land is above the snow line, 0..=100 (0: none).
    pub snow: u32,
    /// How much of the land is under water, 0..=100 (0: none).
    pub sea: u32,
    /// How strong the hill shading is, 0..=100.
    pub relief: u32,
    pub palette: Palette,
    pub seed: u32,
}

impl Default for Mountains {
    fn default() -> Self {
        Mountains {
            size: 40,
            roughness: 50,
            snow: 25,
            sea: 0,
            relief: 50,
            palette: Palette::Natural,
            seed: 1,
        }
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

/// A color along stops `(position, color)`, positions rising.
fn ramp(stops: &[(f32, [f32; 3])], t: f32) -> [f32; 3] {
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if t <= b {
            return mix(ca, cb, (t - a) / (b - a).max(1e-6));
        }
    }
    stops[stops.len() - 1].1
}

/// Ridged noise: sharp crests where the noise crosses zero, each octave
/// stronger where the coarser ones already rose (so ridges branch from
/// ridges, as mountain ranges do). 0..1.
fn ridged(x: f32, y: f32, octaves: u32, gain: f32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut f, mut weight, mut norm) = (0f32, 1f32, 1f32, 1f32, 0f32);
    for o in 0..octaves {
        let n = noise(x * f, y * f, seed.wrapping_add(o * 131));
        let r = (1.0 - (n * 1.4).abs()).max(0.0);
        let r = r * r * weight;
        sum += r * amp;
        norm += amp;
        weight = (r * 2.0).clamp(0.0, 1.0);
        amp *= gain;
        f *= 2.0;
    }
    sum / norm.max(1e-6)
}

/// The value below which `share` (0..1) of `v` lies.
fn percentile(v: &[f32], share: f32) -> f32 {
    let mut s: Vec<f32> = v
        .iter()
        .step_by((v.len() / 40_000).max(1))
        .copied()
        .collect();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f32 * share.clamp(0.0, 1.0)).round() as usize]
}

/// Fills `roi` with mountains seen from above, as a shaded relief map.
pub fn mountains(src: &Image, roi: Rect, p: &Mountains) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w == 0 || roi.h == 0 {
        return out;
    }
    let (w, h) = (roi.w, roi.h);
    let short = src.w.min(src.h).max(1) as f32;
    // The ranges' size in pixels, and as many octaves as show.
    let scale = short * (0.04 + 0.6 * p.size.clamp(1, 100) as f32 / 100.0);
    let octaves = ((scale / 1.5).log2().ceil() as u32).clamp(3, 10);
    let rough = p.roughness.min(100) as f32 / 100.0;
    let gain = 0.3 + 0.24 * rough;
    let s = p.seed;
    let mut height = vec![0f32; w * h];
    par_each(&mut height, |i, v| {
        let (x, y) = ((roi.x + i % w) as f32, (roi.y + i / w) as f32);
        let (u, t) = (x / scale, y / scale);
        // Bent coordinates, so ranges curve rather than run straight.
        let bend = 0.35 + 0.3 * rough;
        let wu = u + bend * noise(u * 0.6, t * 0.6, s ^ 0x51);
        let wt = t + bend * noise(u * 0.6 + 7.3, t * 0.6, s ^ 0x52);
        // The mountains' masses: smooth, rounded, peaked at their tops.
        let mass = 0.5
            + 0.55 * noise(wu, wt, s ^ 0x53)
            + 0.28 * noise(wu * 2.1, wt * 2.1, s ^ 0x54)
            + 0.12 * noise(wu * 4.3, wt * 4.3, s ^ 0x55);
        let mass = mass.clamp(0.0, 1.2).powf(1.6);
        // Ridges and gullies on them, sharper the higher the ground.
        let detail = ridged(
            wu * 2.0,
            wt * 2.0,
            octaves.saturating_sub(1).max(2),
            gain,
            s,
        );
        *v = mass * (0.62 + (0.3 + 0.6 * rough) * detail * (0.35 + mass));
    });
    // Heights from 0 to 1 over this picture, so Sea and Snow are shares of
    // the land.
    // (the full range: clipping would leave flat patches at the lowest and
    // highest ground).
    let (lo, hi) = height
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    par_each(&mut height, |_, v| {
        *v = ((*v - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0)
    });
    let sea = p.sea.min(100) as f32 / 100.0;
    let sea_level = if sea > 0.0 {
        percentile(&height, sea)
    } else {
        -1.0
    };
    let snow = p.snow.min(100) as f32 / 100.0;
    let snow_line = if snow > 0.0 {
        percentile(&height, 1.0 - snow)
    } else {
        2.0
    };
    let relief = p.relief.min(100) as f32 / 100.0;
    // Light from the upper left, well above the horizon.
    let light = {
        let (lx, ly, lz) = (-0.6f32, -0.6f32, 0.53f32);
        let n = (lx * lx + ly * ly + lz * lz).sqrt();
        (lx / n, ly / n, lz / n)
    };
    let (land, water, sand, rock, ice): (
        Vec<(f32, [f32; 3])>,
        [[f32; 3]; 2],
        [f32; 3],
        [f32; 3],
        [f32; 3],
    ) = match p.palette {
        Palette::Natural => (
            vec![
                (0.0, [72.0, 108.0, 50.0]),
                (0.35, [108.0, 120.0, 62.0]),
                (0.62, [128.0, 104.0, 74.0]),
                (0.85, [132.0, 126.0, 120.0]),
            ],
            [[84.0, 178.0, 186.0], [16.0, 48.0, 98.0]],
            [204.0, 192.0, 146.0],
            [118.0, 112.0, 106.0],
            [246.0, 248.0, 252.0],
        ),
        Palette::Desert => (
            vec![
                (0.0, [214.0, 178.0, 120.0]),
                (0.4, [198.0, 140.0, 86.0]),
                (0.7, [160.0, 98.0, 66.0]),
                (0.9, [128.0, 84.0, 66.0]),
            ],
            [[90.0, 170.0, 170.0], [24.0, 70.0, 100.0]],
            [226.0, 206.0, 160.0],
            [140.0, 92.0, 70.0],
            [244.0, 240.0, 236.0],
        ),
        Palette::Map => (
            vec![
                (0.0, [112.0, 168.0, 96.0]),
                (0.3, [196.0, 210.0, 130.0]),
                (0.55, [226.0, 200.0, 130.0]),
                (0.8, [196.0, 146.0, 96.0]),
                (1.0, [160.0, 112.0, 84.0]),
            ],
            [[170.0, 214.0, 236.0], [96.0, 156.0, 212.0]],
            [226.0, 220.0, 170.0],
            [170.0, 128.0, 100.0],
            [250.0, 250.0, 250.0],
        ),
    };
    let at = |x: isize, y: isize| {
        height[(y.clamp(0, h as isize - 1) as usize) * w + x.clamp(0, w as isize - 1) as usize]
    };
    par_fill(&mut out, roi, |x, y| {
        let (xi, yi) = (x as isize, y as isize);
        let v = at(xi, yi);
        // The slope, in heights per range: about 1 on a mountainside.
        let gx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5 * scale * 0.5;
        let gy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5 * scale * 0.5;
        let slope = (gx * gx + gy * gy).sqrt();
        let color = if v < sea_level {
            // Under water: lighter in the shallows.
            let depth = ((sea_level - v) / sea_level.max(1e-3) * 3.0).clamp(0.0, 1.0);
            mix(water[0], water[1], depth.sqrt())
        } else {
            let t =
                ((v - sea_level.max(0.0)) / (1.0 - sea_level.max(0.0)).max(1e-3)).clamp(0.0, 1.0);
            let mut c = ramp(&land, t);
            // Bare rock where it is steep.
            c = mix(c, rock, smooth(0.7, 1.6, slope) * 0.8);
            // A beach just above the water.
            if sea_level > 0.0 {
                c = mix(sand, c, smooth(0.0, 0.025, v - sea_level));
            }
            // Snow above the line, ragged at its edge, and none on the
            // steepest faces, where the rock shows.
            let (fx, fy) = ((roi.x + x) as f32, (roi.y + y) as f32);
            let ragged = 0.05 * noise(fx / (scale * 0.08), fy / (scale * 0.08), s ^ 0x5e);
            let lying =
                smooth(snow_line, snow_line + 0.05, v + ragged) * (1.0 - smooth(0.7, 1.5, slope));
            c = mix(c, ice, lying);
            // Hill shading: lit from the upper left; flat ground as it is.
            let n = {
                let l = (gx * gx + gy * gy + 1.0).sqrt();
                (-gx / l, -gy / l, 1.0 / l)
            };
            let lit = (n.0 * light.0 + n.1 * light.1 + n.2 * light.2) / light.2;
            let f = 1.0 + (lit.clamp(0.35, 1.6) - 1.0) * relief;
            c.map(|k| k * f)
        };
        Some(color.map(|k| k.round().clamp(0.0, 255.0) as u8))
    });
    out
}

/// How water looks from above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WaterLook {
    /// Open water under the wind, with glints of the sun.
    Waves,
    /// Rings spreading from drops on a calm pond.
    Ripples,
    /// The floor of a pool, under bright wavy lines of sunlight.
    Pool,
}

/// Water's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    pub look: WaterLook,
    /// How large the waves are, 1..=100.
    pub size: u32,
    /// How rough the water is, 0..=100.
    pub roughness: u32,
    /// Where the wind blows from, degrees (waves).
    pub wind: i32,
    /// The water's own color, seen where it is deep.
    pub color: [u8; 3],
    /// How much of the sky it reflects, 0..=100.
    pub sky: u32,
    /// How much the sun glints on it, 0..=100.
    pub glints: u32,
    pub seed: u32,
}

impl Default for Water {
    fn default() -> Self {
        Water {
            look: WaterLook::Waves,
            size: 35,
            roughness: 50,
            wind: 30,
            color: [22, 84, 128],
            sky: 50,
            glints: 50,
            seed: 1,
        }
    }
}

/// Fills `roi` with water seen from above.
pub fn water(src: &Image, roi: Rect, p: &Water) -> Image {
    use crate::ops::fx::texture_fill::craquelure::{hash, unit};
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w == 0 || roi.h == 0 {
        return out;
    }
    let (w, h) = (roi.w, roi.h);
    let short = src.w.min(src.h).max(1) as f32;
    let scale = short * (0.03 + 0.5 * p.size.clamp(1, 100) as f32 / 100.0);
    let rough = p.roughness.min(100) as f32 / 100.0;
    let s = p.seed;
    let tau = std::f32::consts::TAU;
    // Waves: trains of waves across the wind and near its direction, long
    // and short, each in its own phase; gentle, as water is.
    let wind = (p.wind as f32).to_radians();
    let trains: Vec<(f32, f32, f32, f32)> = (0..24u32)
        .map(|k| {
            let r = |n: u32| unit(hash(k as i64, n as i64, s ^ 0x3a7));
            let a = wind + (r(1) - 0.5) * (0.5 + 1.0 * rough);
            let length = scale * (0.3 + r(2) * r(2));
            let amp = length * (0.004 + 0.006 * rough);
            (
                a.cos() / length * tau,
                a.sin() / length * tau,
                amp,
                r(3) * tau,
            )
        })
        .collect();
    // Ripples: a few drops, each ringing out from its place on calm water.
    let count = ((w * h) as f32 / (scale * scale * 14.0))
        .ceil()
        .clamp(2.0, 40.0) as u32;
    let drops: Vec<(f32, f32, f32, f32)> = (0..count)
        .map(|k| {
            let r = |n: u32| unit(hash(k as i64, n as i64, s ^ 0x5d1));
            (
                roi.x as f32 + r(1) * w as f32,
                roi.y as f32 + r(2) * h as f32,
                scale * (0.4 + 0.8 * r(3)),
                r(4) * tau,
            )
        })
        .collect();
    let mut height = vec![0f32; w * h];
    par_each(&mut height, |i, v| {
        let (x, y) = ((roi.x + i % w) as f32, (roi.y + i / w) as f32);
        *v = match p.look {
            WaterLook::Waves | WaterLook::Pool => {
                let mut z = 0.0;
                for &(kx, ky, amp, phase) in &trains {
                    z += amp * (kx * x + ky * y + phase).sin();
                }
                // Chop on the open water's waves.
                if p.look == WaterLook::Waves {
                    let n = noise(x / (scale * 0.09), y / (scale * 0.09), s ^ 0x3c);
                    z += scale * 0.002 * (0.3 + rough) * n;
                }
                z
            }
            WaterLook::Ripples => {
                let k = tau / (scale * 0.1);
                let mut z = 0.0;
                for &(cx, cy, reach, phase) in &drops {
                    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
                    if d < reach * 2.5 {
                        let fade = (-d / reach).exp() * (1.0 - d / (reach * 2.5));
                        z += scale * 0.0025 * (k * d - phase).sin() * fade;
                    }
                }
                let n = noise(x / (scale * 1.5), y / (scale * 1.5), s ^ 0x3d);
                z + scale * 0.004 * (0.3 + rough) * n
            }
        };
    });
    let at = |x: isize, y: isize| {
        height[(y.clamp(0, h as isize - 1) as usize) * w + x.clamp(0, w as isize - 1) as usize]
    };
    let deep = p.color.map(|c| c as f32);
    let shallow = deep.map(|c| (c * 1.6 + 40.0).min(255.0));
    let sky = p.sky.min(100) as f32 / 100.0;
    let glints = p.glints.min(100) as f32 / 100.0;
    let sky_color = [196.0f32, 222.0, 244.0];
    let sun = {
        let (x, y, z) = (-0.35f32, -0.45f32, 0.82f32);
        let n = (x * x + y * y + z * z).sqrt();
        (x / n, y / n, z / n)
    };
    par_fill(&mut out, roi, |x, y| {
        let (xi, yi) = (x as isize, y as isize);
        let gx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5;
        let gy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5;
        let l = (gx * gx + gy * gy + 1.0).sqrt();
        let n = (-gx / l, -gy / l, 1.0 / l);
        // Seen from straight above: the view reflected about the surface.
        let r = (2.0 * n.2 * n.0, 2.0 * n.2 * n.1, 2.0 * n.2 * n.2 - 1.0);
        let (fx, fy) = ((roi.x + x) as f32, (roi.y + y) as f32);
        let color = match p.look {
            WaterLook::Pool => {
                // The floor, seen through the bent surface, under bright
                // lines where the surface focuses the sunlight.
                let (bx, by) = (fx + gx * scale * 2.0, fy + gy * scale * 2.0);
                let line = |o: f32, k: u32| {
                    let a = noise(bx / (scale * 1.4) + o, by / (scale * 1.4), s ^ k);
                    let b = 0.4 * noise(bx / (scale * 0.7) + o, by / (scale * 0.7), s ^ (k + 1));
                    (1.0 - ((a + b) * 2.2).abs()).max(0.0).powi(4)
                };
                let caustic = (line(0.0, 0x71) * 0.8 + line(3.7, 0x73) * 0.6).min(1.2);
                let floor = mix(deep, [150.0, 220.0, 228.0], 0.7);
                let lit = 0.85 + 0.15 * (n.0 * sun.0 + n.1 * sun.1 + n.2 * sun.2);
                std::array::from_fn(|k| {
                    floor[k] * lit * (0.82 + 0.1 * caustic) + caustic * 110.0 * [1.0, 1.0, 0.92][k]
                })
            }
            _ => {
                // The water's own color, lighter on slopes facing the sun;
                // some of the sky, more where the surface tilts; the sun's
                // glints.
                let facing = n.0 * sun.0 + n.1 * sun.1 + n.2 * sun.2;
                let body = mix(
                    deep.map(|k| k * 0.85),
                    shallow,
                    ((facing - sun.2) * 2.5 + 0.35).clamp(0.0, 1.0),
                );
                let tilt = (1.0 - n.2).clamp(0.0, 1.0);
                let fresnel = (0.05 + 3.0 * tilt).min(0.5) * sky;
                // The sky itself is lighter in some places than others.
                let clouds = 0.5 + 0.5 * noise(fx / (scale * 3.0), fy / (scale * 3.0), s ^ 0x3e);
                let mut c = mix(body, sky_color.map(|k| k * (0.85 + 0.15 * clouds)), fresnel);
                let glint = (r.0 * sun.0 + r.1 * sun.1 + r.2 * sun.2).max(0.0).powi(600);
                c = c.map(|k| k + 255.0 * glints * glint * 1.5);
                c
            }
        };
        Some(color.map(|k| k.round().clamp(0.0, 255.0) as u8))
    });
    out
}

/// Grass's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grass {
    /// How long the blades are, 1..=100.
    pub length: u32,
    /// How thick the grass is, 0..=100.
    pub density: u32,
    /// Where the wind lays the blades, degrees (0: to the right).
    pub wind: i32,
    /// How much the blades lean with it, 0..=100.
    pub lean: u32,
    /// From fresh green (0) to dry straw (100).
    pub dryness: u32,
    /// How many flowers are among it, 0..=100 (0: a lawn).
    pub flowers: u32,
    pub seed: u32,
}

impl Default for Grass {
    fn default() -> Self {
        Grass {
            length: 30,
            density: 60,
            wind: -60,
            lean: 40,
            dryness: 15,
            flowers: 0,
            seed: 1,
        }
    }
}

/// Paints a tapering, soft-edged line from `a` to `b` (widths `wa`, `wb`)
/// in `color` (`ca` at `a`, `cb` at `b`) over `img` (floats, `w` wide).
#[allow(clippy::too_many_arguments)]
fn stroke(
    img: &mut [[f32; 3]],
    (w, h): (usize, usize),
    (ax, ay): (f32, f32),
    (bx, by): (f32, f32),
    (wa, wb): (f32, f32),
    (ca, cb): ([f32; 3], [f32; 3]),
) {
    let reach = wa.max(wb) * 0.5 + 1.0;
    let (x0, x1) = (
        (ax.min(bx) - reach).floor().max(0.0) as usize,
        ((ax.max(bx) + reach).ceil().max(0.0) as usize).min(w),
    );
    let (y0, y1) = (
        (ay.min(by) - reach).floor().max(0.0) as usize,
        ((ay.max(by) + reach).ceil().max(0.0) as usize).min(h),
    );
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    for py in y0..y1 {
        for px in x0..x1 {
            let (fx, fy) = (px as f32 + 0.5 - ax, py as f32 + 0.5 - ay);
            let t = ((fx * dx + fy * dy) / len2).clamp(0.0, 1.0);
            let d = ((fx - t * dx).powi(2) + (fy - t * dy).powi(2)).sqrt();
            let r = (wa + (wb - wa) * t) * 0.5;
            let cover = (r + 0.5 - d).clamp(0.0, 1.0);
            if cover > 0.0 {
                let c = mix(ca, cb, t);
                let o = &mut img[py * w + px];
                *o = mix(*o, c, cover);
            }
        }
    }
}

/// Fills `roi` with grass seen from above: blades laid by the wind, each
/// darker at its base and lighter at its tip, over shadowed ground.
pub fn grass(src: &Image, roi: Rect, p: &Grass) -> Image {
    use crate::ops::fx::texture_fill::craquelure::{hash, unit};
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w == 0 || roi.h == 0 {
        return out;
    }
    let (w, h) = (roi.w, roi.h);
    let short = src.w.min(src.h).max(1) as f32;
    let length = (short * (0.008 + 0.12 * p.length.clamp(1, 100) as f32 / 100.0)).max(3.0);
    let width = (length * 0.09).max(1.0);
    let dry = p.dryness.min(100) as f32 / 100.0;
    let lean = p.lean.min(100) as f32 / 100.0;
    let wind = (p.wind as f32).to_radians();
    let s = p.seed;
    // Colors: fresh green to dry straw, at the base and at the tip.
    let base_green = mix([38.0, 78.0, 28.0], [120.0, 104.0, 52.0], dry);
    let tip_green = mix([120.0, 176.0, 62.0], [214.0, 192.0, 120.0], dry);
    // The ground between the blades, in their shadow.
    let mut img = vec![mix([22.0, 40.0, 16.0], [70.0, 58.0, 32.0], dry); w * h];
    // Enough blades to cover the ground a few times over.
    let blade_area = length * width * 0.7;
    let density = 0.6 + 3.4 * p.density.min(100) as f32 / 100.0;
    let n = (((w * h) as f32 / blade_area) * density) as usize;
    let n = n.min(4_000_000);
    for k in 0..n {
        let r = |m: u32| unit(hash(k as i64, m as i64, s ^ 0x96a));
        let (bx, by) = (
            r(1) * (w as f32 + length) - length * 0.5,
            r(2) * (h as f32 + length) - length * 0.5,
        );
        // Seen from above a blade shows how far it lies over: longer the
        // more it leans, toward the wind, each its own way.
        let a = wind + (r(3) - 0.5) * (2.6 - 1.8 * lean);
        let l = length * (0.45 + 0.55 * r(4)) * (0.35 + 0.65 * lean);
        let curl = (r(5) - 0.5) * 0.9;
        let shade = 0.75 + 0.45 * r(6);
        let hue = (r(7) - 0.5) * 0.25;
        let cb = base_green.map(|v| v * shade);
        let ct = [
            tip_green[0] * shade * (1.0 + hue),
            tip_green[1] * shade,
            tip_green[2] * shade * (1.0 - hue),
        ];
        // Three segments, bending as they go.
        let mut pt = (bx, by);
        let mut ang = a;
        for seg in 0..3 {
            let t0 = seg as f32 / 3.0;
            let t1 = (seg + 1) as f32 / 3.0;
            ang += curl / 3.0;
            let next = (pt.0 + ang.cos() * l / 3.0, pt.1 + ang.sin() * l / 3.0);
            stroke(
                &mut img,
                (w, h),
                pt,
                next,
                (width * (1.0 - 0.85 * t0), width * (1.0 - 0.85 * t1)),
                (mix(cb, ct, t0), mix(cb, ct, t1)),
            );
            pt = next;
        }
    }
    // Flowers on top: small round heads in a few colors.
    let flowers = p.flowers.min(100) as f32 / 100.0;
    if flowers > 0.0 {
        let petals = [
            [250.0, 250.0, 244.0],
            [250.0, 214.0, 60.0],
            [180.0, 120.0, 220.0],
            [236.0, 120.0, 160.0],
        ];
        let head = (length * 0.12).max(1.5);
        let m = (((w * h) as f32 / (length * length)) * 1.5 * flowers) as usize;
        for k in 0..m.min(200_000) {
            let r = |q: u32| unit(hash(k as i64, q as i64, s ^ 0xf10));
            let (x, y) = (r(1) * w as f32, r(2) * h as f32);
            let c = petals[(r(3) * petals.len() as f32) as usize % petals.len()];
            let size = head * (0.7 + 0.6 * r(4));
            stroke(
                &mut img,
                (w, h),
                (x, y),
                (x + 0.01, y),
                (size * 2.0, size * 2.0),
                (c, c),
            );
            let centre = [240.0, 196.0, 60.0];
            stroke(
                &mut img,
                (w, h),
                (x, y),
                (x + 0.01, y),
                (size * 0.8, size * 0.8),
                (centre, centre),
            );
        }
    }
    par_fill(&mut out, roi, |x, y| {
        Some(img[y * w + x].map(|k| k.round().clamp(0.0, 255.0) as u8))
    });
    out
}

/// The season a forest is seen in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Season {
    Summer,
    Autumn,
    /// Bare broadleaf trees and snow on the ground.
    Winter,
}

/// Forest's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Forest {
    /// How large the crowns are, 1..=100.
    pub size: u32,
    /// How closed the canopy is, 0..=100.
    pub density: u32,
    /// The share of conifers, 0..=100.
    pub conifers: u32,
    pub season: Season,
    pub seed: u32,
}

impl Default for Forest {
    fn default() -> Self {
        Forest {
            size: 35,
            density: 70,
            conifers: 30,
            season: Season::Summer,
            seed: 1,
        }
    }
}

/// One tree seen from above.
#[derive(Clone, Copy)]
struct Crown {
    x: f32,
    y: f32,
    r: f32,
    /// How tall it stands, so taller crowns cover shorter ones.
    top: f32,
    conifer: bool,
    color: [f32; 3],
    seed: u32,
}

/// Fills `roi` with a forest seen from above: crowns lit from the upper
/// left, taller ones over shorter ones and shading them.
pub fn forest(src: &Image, roi: Rect, p: &Forest) -> Image {
    use crate::ops::fx::texture_fill::craquelure::{hash, unit};
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w == 0 || roi.h == 0 {
        return out;
    }
    let (w, h) = (roi.w, roi.h);
    let short = src.w.min(src.h).max(1) as f32;
    let size = (short * (0.01 + 0.12 * p.size.clamp(1, 100) as f32 / 100.0)).max(3.0);
    let density = p.density.min(100) as f32 / 100.0;
    let conifers = p.conifers.min(100) as f32 / 100.0;
    let s = p.seed;
    // Crowns on a jittered grid, closer together the denser the forest.
    let step = size * (1.6 - 0.75 * density);
    let (gw, gh) = (
        ((w as f32) / step).ceil() as i64 + 2,
        ((h as f32) / step).ceil() as i64 + 2,
    );
    let mut crowns = Vec::new();
    for j in -1..gh {
        for i in -1..gw {
            let r = |m: u32| unit(hash(i, j, s ^ m));
            // A clearing here and there in an open forest.
            if r(0x11) > 0.35 + 0.65 * density + 0.1 {
                continue;
            }
            let conifer = r(0x12) < conifers;
            let radius = size
                * if conifer {
                    0.4 + 0.35 * r(0x13)
                } else {
                    0.55 + 0.6 * r(0x13)
                };
            let shade = 0.82 + 0.36 * r(0x14);
            let color = match (p.season, conifer) {
                (_, true) => [34.0, 74.0 + 20.0 * r(0x15), 46.0].map(|v| v * shade),
                (Season::Summer, false) => [
                    64.0 + 40.0 * r(0x15),
                    112.0 + 36.0 * r(0x16),
                    40.0 + 18.0 * r(0x17),
                ]
                .map(|v| v * shade),
                (Season::Autumn, false) => {
                    let tones = [
                        [206.0, 92.0, 32.0],
                        [226.0, 168.0, 46.0],
                        [160.0, 52.0, 36.0],
                        [176.0, 140.0, 54.0],
                        [102.0, 124.0, 50.0],
                    ];
                    tones[(r(0x15) * tones.len() as f32) as usize % tones.len()].map(|v| v * shade)
                }
                (Season::Winter, false) => [104.0, 92.0, 82.0].map(|v| v * shade),
            };
            crowns.push(Crown {
                x: roi.x as f32 + (i as f32 + 0.15 + 0.7 * r(0x18)) * step,
                y: roi.y as f32 + (j as f32 + 0.15 + 0.7 * r(0x19)) * step,
                r: radius,
                top: radius * (0.6 + 1.0 * r(0x1a)) + if conifer { size * 0.3 } else { 0.0 },
                conifer,
                color,
                seed: hash(i, j, s ^ 0x1b),
            });
        }
    }
    // Crowns in square buckets, to find those over a point quickly.
    let cell = size * 1.4;
    let (bw, bh) = (
        ((w as f32 + 2.0 * cell) / cell).ceil() as i64 + 1,
        ((h as f32 + 2.0 * cell) / cell).ceil() as i64 + 1,
    );
    let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); (bw * bh) as usize];
    let bucket_of = |x: f32, y: f32| {
        (
            (((x - roi.x as f32 + cell) / cell) as i64).clamp(0, bw - 1),
            (((y - roi.y as f32 + cell) / cell) as i64).clamp(0, bh - 1),
        )
    };
    for (k, c) in crowns.iter().enumerate() {
        let (i, j) = bucket_of(c.x, c.y);
        buckets[(j * bw + i) as usize].push(k as u32);
    }
    // The crown seen at a point, if any: the tallest there, its height and
    // where on it the point is.
    let seen = |x: f32, y: f32| -> Option<(usize, f32, f32, f32)> {
        let (ci, cj) = bucket_of(x, y);
        let mut best: Option<(usize, f32, f32, f32)> = None;
        for j in (cj - 1).max(0)..=(cj + 1).min(bh - 1) {
            for i in (ci - 1).max(0)..=(ci + 1).min(bw - 1) {
                for &k in &buckets[(j * bw + i) as usize] {
                    let c = &crowns[k as usize];
                    let (dx, dy) = (x - c.x, y - c.y);
                    let d = (dx * dx + dy * dy).sqrt();
                    if d > c.r * 1.3 {
                        continue;
                    }
                    // A ragged edge: lumpy leaves, or a conifer's branch tips.
                    let a = dy.atan2(dx);
                    let edge = if c.conifer {
                        1.0 + 0.16 * (a * 9.0 + (c.seed % 7) as f32).sin().abs() - 0.08
                    } else {
                        1.0 + 0.14
                            * noise(a.cos() * 2.2 + (c.seed % 97) as f32, a.sin() * 2.2, c.seed)
                    };
                    let rr = c.r * edge;
                    if d >= rr {
                        continue;
                    }
                    let q = d / rr;
                    let z = c.top * (1.0 - q * q).sqrt();
                    if best.is_none_or(|b| z > b.1) {
                        best = Some((k as usize, z, dx / rr, dy / rr));
                    }
                }
            }
        }
        best
    };
    let ground = match p.season {
        Season::Winter => [228.0f32, 232.0, 238.0],
        Season::Autumn => [58.0, 44.0, 26.0],
        Season::Summer => [26.0, 36.0, 18.0],
    };
    // Light from the upper left.
    let light = {
        let (x, y, z) = (-0.55f32, -0.55f32, 0.63f32);
        let n = (x * x + y * y + z * z).sqrt();
        (x / n, y / n, z / n)
    };
    par_fill(&mut out, roi, |x, y| {
        let (fx, fy) = ((roi.x + x) as f32 + 0.5, (roi.y + y) as f32 + 0.5);
        let here = seen(fx, fy);
        let z = here.map_or(0.0, |h| h.1);
        // In the shadow of something taller toward the light?
        let reach = size * 0.45;
        let shadowed = (1..=3).any(|k| {
            let t = reach * k as f32 / 3.0;
            seen(fx + light.0 * t * 1.4, fy + light.1 * t * 1.4).is_some_and(|b| b.1 > z + t * 0.55)
        });
        let shadow = if shadowed { 0.55 } else { 1.0 };
        let color = match here {
            None => ground.map(|v| v * (0.6 + 0.4 * shadow)),
            Some((k, _, ux, uy)) => {
                let c = &crowns[k];
                let uz = (1.0 - ux * ux - uy * uy).max(0.0).sqrt();
                let lit = (ux * light.0 + uy * light.1 + uz * light.2).max(0.0);
                // Leaves in clumps, or branches radiating from the top.
                let texture = if c.conifer {
                    let a = uy.atan2(ux);
                    let q = (ux * ux + uy * uy).sqrt();
                    0.8 + 0.35 * noise(a * 4.0, q * 3.0, c.seed)
                } else {
                    let n1 = noise(fx / (c.r * 0.35), fy / (c.r * 0.35), c.seed);
                    let n2 = noise(fx / (c.r * 0.18), fy / (c.r * 0.18), c.seed ^ 0x5);
                    0.9 + 0.6 * n1 + 0.25 * n2
                };
                // Darker toward its rim, where it meets its neighbors.
                let rim = 0.3 + 0.7 * uz.powf(0.6);
                let mut col = c
                    .color
                    .map(|v| v * (0.45 + 0.8 * lit) * texture * shadow * rim);
                if p.season == Season::Winter {
                    if c.conifer {
                        // Snow lying on the branches facing the sky.
                        let speck = noise(fx / 2.2, fy / 2.2, c.seed ^ 0x77);
                        if speck > 0.25 && lit > 0.6 {
                            col = mix(col, [236.0, 240.0, 246.0], 0.7);
                        }
                    } else {
                        // A bare tree: twigs radiating from the trunk, the
                        // snow below showing between them.
                        let a = uy.atan2(ux);
                        let q = (ux * ux + uy * uy).sqrt();
                        let twigs = noise(a * 6.0 + q * 2.0, q * 4.0, c.seed)
                            + 0.5 * noise(fx / 3.0, fy / 3.0, c.seed ^ 0x9);
                        let open = smooth(-0.1, 0.35, twigs) * (0.35 + 0.65 * q);
                        col = mix(col, ground.map(|v| v * (0.75 + 0.25 * shadow)), open);
                    }
                }
                col
            }
        };
        Some(color.map(|v| v.round().clamp(0.0, 255.0) as u8))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas() -> Image {
        Image::new(240, 160, [128, 128, 128])
    }

    fn share(img: &Image, f: impl Fn([u8; 3]) -> bool) -> f32 {
        img.px.iter().filter(|&&q| f(q)).count() as f32 / img.px.len() as f32
    }

    /// The same settings give the same mountains; another seed others.
    #[test]
    fn mountains_follow_their_seed() {
        let img = canvas();
        let a = mountains(&img, img.rect(), &Mountains::default());
        assert_eq!(a, mountains(&img, img.rect(), &Mountains::default()));
        let b = mountains(
            &img,
            img.rect(),
            &Mountains {
                seed: 7,
                ..Default::default()
            },
        );
        assert_ne!(a, b);
        assert_ne!(a, img);
    }

    /// Snow covers about the share asked for; none when it is 0.
    #[test]
    fn snow_covers_its_share() {
        let img = canvas();
        let white = |q: [u8; 3]| q.iter().all(|&v| v > 200);
        let none = mountains(
            &img,
            img.rect(),
            &Mountains {
                snow: 0,
                relief: 0,
                ..Default::default()
            },
        );
        assert!(share(&none, white) < 0.01);
        let lots = mountains(
            &img,
            img.rect(),
            &Mountains {
                snow: 40,
                relief: 0,
                ..Default::default()
            },
        );
        let s = share(&lots, white);
        assert!((0.15..0.45).contains(&s), "{s}");
    }

    /// Sea covers about the share asked for, in blue.
    #[test]
    fn the_sea_covers_its_share() {
        let img = canvas();
        let blue = |q: [u8; 3]| q[2] as i32 > q[0] as i32 + 30;
        let dry = mountains(&img, img.rect(), &Mountains::default());
        assert!(share(&dry, blue) < 0.02, "{}", share(&dry, blue));
        let wet = mountains(
            &img,
            img.rect(),
            &Mountains {
                sea: 50,
                snow: 0,
                ..Default::default()
            },
        );
        let s = share(&wet, blue);
        assert!((0.38..0.6).contains(&s), "{s}");
    }

    /// Each palette paints differently.
    #[test]
    fn palettes_differ() {
        let img = canvas();
        let run = |palette| {
            mountains(
                &img,
                img.rect(),
                &Mountains {
                    palette,
                    ..Default::default()
                },
            )
        };
        let (n, d, m) = (
            run(Palette::Natural),
            run(Palette::Desert),
            run(Palette::Map),
        );
        assert!(n != d && d != m && n != m);
        // The desert is warmer than the natural green land.
        let warm = |img: &Image| {
            img.px
                .iter()
                .map(|q| q[0] as f32 - q[2] as f32)
                .sum::<f32>()
                / img.px.len() as f32
        };
        assert!(warm(&d) > warm(&n));
    }

    /// Relief shading lights slopes facing the upper left: with relief the
    /// picture has more contrast than without.
    #[test]
    fn relief_shades_the_slopes() {
        let img = canvas();
        let spread = |relief| {
            let m = mountains(
                &img,
                img.rect(),
                &Mountains {
                    relief,
                    snow: 0,
                    ..Default::default()
                },
            );
            let l: Vec<f32> =
                m.px.iter()
                    .map(|q| q.iter().map(|&v| v as f32).sum())
                    .collect();
            let mean = l.iter().sum::<f32>() / l.len() as f32;
            l.iter().map(|v| (v - mean).abs()).sum::<f32>() / l.len() as f32
        };
        assert!(spread(100) > spread(0) * 1.2);
    }

    /// Only the area is filled; tiny pictures are fine.
    #[test]
    fn only_the_area_is_filled() {
        let img = canvas();
        let roi = Rect {
            x: 30,
            y: 20,
            w: 100,
            h: 60,
        };
        let out = mountains(&img, roi, &Mountains::default());
        for y in 0..img.h {
            for x in 0..img.w {
                if !roi.contains(x, y) {
                    assert_eq!(out.get(x, y), img.get(x, y));
                }
            }
        }
        for (w, h) in [(1, 1), (2, 3), (7, 1)] {
            let img = Image::new(w, h, [0; 3]);
            let _ = mountains(&img, img.rect(), &Mountains::default());
        }
    }

    /// Water follows its seed, fills only its area, and each look differs.
    #[test]
    fn water_follows_its_settings() {
        let img = canvas();
        let a = water(&img, img.rect(), &Water::default());
        assert_eq!(a, water(&img, img.rect(), &Water::default()));
        assert_ne!(
            a,
            water(
                &img,
                img.rect(),
                &Water {
                    seed: 4,
                    ..Default::default()
                }
            )
        );
        let looks = [WaterLook::Waves, WaterLook::Ripples, WaterLook::Pool].map(|look| {
            water(
                &img,
                img.rect(),
                &Water {
                    look,
                    ..Default::default()
                },
            )
        });
        assert!(looks[0] != looks[1] && looks[1] != looks[2] && looks[0] != looks[2]);
        // Blue water, mostly.
        let blue = |q: [u8; 3]| q[2] as i32 > q[0] as i32 + 20;
        for l in &looks {
            assert!(share(l, blue) > 0.6, "{}", share(l, blue));
        }
        let roi = Rect {
            x: 10,
            y: 10,
            w: 50,
            h: 40,
        };
        let part = water(&img, roi, &Water::default());
        for y in 0..img.h {
            for x in 0..img.w {
                if !roi.contains(x, y) {
                    assert_eq!(part.get(x, y), img.get(x, y));
                }
            }
        }
        for (w, h) in [(1, 1), (3, 2)] {
            let img = Image::new(w, h, [0; 3]);
            let _ = water(&img, img.rect(), &Water::default());
        }
    }

    /// Glints are bright spots that go with Glints at 0.
    #[test]
    fn glints_sparkle() {
        let img = canvas();
        let bright = |q: [u8; 3]| q.iter().all(|&v| v > 235);
        let none = water(
            &img,
            img.rect(),
            &Water {
                glints: 0,
                ..Default::default()
            },
        );
        let lots = water(
            &img,
            img.rect(),
            &Water {
                glints: 100,
                ..Default::default()
            },
        );
        assert!(share(&lots, bright) > share(&none, bright));
    }

    /// Grass is green, straw when dry, follows its seed, fills only its
    /// area; flowers add other colors.
    #[test]
    fn grass_follows_its_settings() {
        let img = canvas();
        let a = grass(&img, img.rect(), &Grass::default());
        assert_eq!(a, grass(&img, img.rect(), &Grass::default()));
        assert_ne!(
            a,
            grass(
                &img,
                img.rect(),
                &Grass {
                    seed: 3,
                    ..Default::default()
                }
            )
        );
        let green = |q: [u8; 3]| q[1] as i32 > q[0] as i32 + 15 && q[1] as i32 > q[2] as i32 + 15;
        assert!(share(&a, green) > 0.7, "{}", share(&a, green));
        let straw = grass(
            &img,
            img.rect(),
            &Grass {
                dryness: 100,
                ..Default::default()
            },
        );
        assert!(share(&straw, green) < 0.2, "{}", share(&straw, green));
        let meadow = grass(
            &img,
            img.rect(),
            &Grass {
                flowers: 100,
                ..Default::default()
            },
        );
        let purple = |q: [u8; 3]| q[2] as i32 > q[1] as i32 + 40;
        assert!(share(&meadow, purple) > share(&a, purple));
        let roi = Rect {
            x: 20,
            y: 30,
            w: 60,
            h: 40,
        };
        let part = grass(&img, roi, &Grass::default());
        for y in 0..img.h {
            for x in 0..img.w {
                if !roi.contains(x, y) {
                    assert_eq!(part.get(x, y), img.get(x, y));
                }
            }
        }
        for (w, h) in [(1, 1), (2, 5)] {
            let img = Image::new(w, h, [0; 3]);
            let _ = grass(&img, img.rect(), &Grass::default());
        }
    }

    /// A forest is green in summer, warmer in autumn and shows snow in
    /// winter; it follows its seed and fills only its area.
    #[test]
    fn forest_follows_its_settings() {
        let img = canvas();
        let summer = forest(&img, img.rect(), &Forest::default());
        assert_eq!(summer, forest(&img, img.rect(), &Forest::default()));
        assert_ne!(
            summer,
            forest(
                &img,
                img.rect(),
                &Forest {
                    seed: 9,
                    ..Default::default()
                }
            )
        );
        let warm = |img: &Image| {
            img.px
                .iter()
                .map(|q| q[0] as f32 - q[1] as f32)
                .sum::<f32>()
                / img.px.len() as f32
        };
        let autumn = forest(
            &img,
            img.rect(),
            &Forest {
                season: Season::Autumn,
                conifers: 0,
                ..Default::default()
            },
        );
        assert!(warm(&autumn) > warm(&summer) + 10.0);
        let winter = forest(
            &img,
            img.rect(),
            &Forest {
                season: Season::Winter,
                ..Default::default()
            },
        );
        let white = |q: [u8; 3]| q.iter().all(|&v| v > 190);
        assert!(share(&winter, white) > 0.05, "{}", share(&winter, white));
        assert!(share(&summer, white) < 0.01);
        let roi = Rect {
            x: 40,
            y: 20,
            w: 90,
            h: 70,
        };
        let part = forest(&img, roi, &Forest::default());
        for y in 0..img.h {
            for x in 0..img.w {
                if !roi.contains(x, y) {
                    assert_eq!(part.get(x, y), img.get(x, y));
                }
            }
        }
        for (w, h) in [(1, 1), (4, 2)] {
            let img = Image::new(w, h, [0; 3]);
            let _ = forest(&img, img.rect(), &Forest::default());
        }
    }

    #[test]
    #[ignore]
    fn render_samples() {
        let Ok(dir) = std::env::var("NATURE_OUT") else {
            return;
        };
        let img = Image::new(1200, 800, [0; 3]);
        for (name, p) in [
            ("mountains", Mountains::default()),
            (
                "islands",
                Mountains {
                    sea: 45,
                    snow: 10,
                    ..Default::default()
                },
            ),
            (
                "desert",
                Mountains {
                    palette: Palette::Desert,
                    snow: 0,
                    ..Default::default()
                },
            ),
            (
                "map",
                Mountains {
                    palette: Palette::Map,
                    sea: 25,
                    ..Default::default()
                },
            ),
        ] {
            let out = mountains(&img, img.rect(), &p);
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
        for (name, f) in [
            ("forest", Forest::default()),
            (
                "autumn",
                Forest {
                    season: Season::Autumn,
                    ..Default::default()
                },
            ),
            (
                "winter",
                Forest {
                    season: Season::Winter,
                    density: 55,
                    ..Default::default()
                },
            ),
        ] {
            let out = forest(&img, img.rect(), &f);
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
        for (name, g) in [
            ("grass", Grass::default()),
            (
                "meadow",
                Grass {
                    flowers: 50,
                    length: 45,
                    ..Default::default()
                },
            ),
            (
                "straw",
                Grass {
                    dryness: 85,
                    lean: 80,
                    ..Default::default()
                },
            ),
        ] {
            let out = grass(&img, img.rect(), &g);
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
        for (name, look) in [
            ("waves", WaterLook::Waves),
            ("ripples", WaterLook::Ripples),
            ("pool", WaterLook::Pool),
        ] {
            let out = water(
                &img,
                img.rect(),
                &Water {
                    look,
                    ..Default::default()
                },
            );
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
    }
}

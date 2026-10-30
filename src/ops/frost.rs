//! UX-271: Effects › Distort › Frosted window: the picture seen through a
//! window with frost on it.
//!
//! Frost grows from the edges and corners and thins toward the middle;
//! strokes of a finger wipe it clear, with frost heaped along their edges.
//! Where frost is thick the picture is displaced a little and blurred,
//! whitened and tinted cold, with feathery crystals growing inward that
//! catch the light from the upper left; where it is thin the picture is
//! sharp.

use crate::core::{Image, Rect};
use crate::ops::develop::color::par_each;
use crate::ops::fx::texture_fill::craquelure::{fbm, hash, noise, unit};
use crate::ops::rain::{blur_field, sample};

/// Frosted window's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// How much frost, 0..=100.
    pub frost: u32,
    /// How far the middle is clear of frost, 0..=100.
    pub clear: u32,
    /// How many strokes of a finger have wiped the glass, 0..=100.
    pub wipes: u32,
    /// The crystals' width in pixels; 0 takes it from the picture.
    pub size: u32,
    /// How cold and blue the frost is, 0..=100.
    pub chill: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            frost: 64,
            clear: 30,
            wipes: 30,
            size: 0,
            chill: 60,
            seed: 1,
        }
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Strokes of a finger: 1 where the glass is wiped clear, soft at the
/// edge. `n` strokes, each a wavy path of overlapping discs.
fn wiped(w: usize, h: usize, n: usize, seed: u32) -> Vec<f32> {
    let mut mask = vec![0.0f32; w * h];
    let m = w.min(h) as f32;
    for i in 0..n {
        let hh = hash(i as i64, 4, seed ^ 0xf1de);
        let (mut x, mut y) = (unit(hh) * w as f32, unit(hh.rotate_left(9)) * h as f32);
        // Mostly downward, as a hand drags.
        let mut a = 1.57 + (unit(hh.rotate_left(17)) - 0.5) * 1.8;
        let r = m * (0.02 + 0.025 * unit(hh.rotate_left(5)));
        let len = m * (0.25 + 0.5 * unit(hh.rotate_left(23)));
        let steps = (len / (r * 0.4)).max(2.0) as usize;
        for k in 0..steps {
            a += 0.07 * noise(k as f32 * 0.15, i as f32 * 3.1, seed ^ 0x77);
            x += a.cos() * r * 0.4;
            y += a.sin() * r * 0.4;
            // The stroke narrows a little at its end.
            let rr = r * (1.0 - 0.35 * k as f32 / steps as f32);
            let (x0, x1) = (
                (x - rr).floor().max(0.0) as usize,
                ((x + rr).ceil() as usize).min(w),
            );
            let (y0, y1) = (
                (y - rr).floor().max(0.0) as usize,
                ((y + rr).ceil() as usize).min(h),
            );
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let d2 = (xx as f32 - x).powi(2) + (yy as f32 - y).powi(2);
                    if d2 >= rr * rr {
                        continue;
                    }
                    let d = d2.sqrt() / rr;
                    let v = 1.0 - smooth(0.55, 1.0, d);
                    let c = &mut mask[yy * w + xx];
                    *c = c.max(v);
                }
            }
        }
    }
    mask
}

/// A small, fast random source: the same seed, the same ice.
struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Self {
        Rng(seed.wrapping_mul(2_654_435_761) | 1)
    }
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }
}

/// What makes one crystal unlike the next.
#[derive(Clone, Copy)]
struct Style {
    /// How far its branches spread from the stem, in radians.
    spread: f32,
    /// Branch spacing, in widths of the crystal.
    gap: f32,
    /// A branch's length as a share of its frond's.
    ratio: f32,
    /// The chance of a branch at each node, per side.
    fill: f32,
    /// 0 for branches on both sides, else the one side that has them.
    side: f32,
    /// How much its fronds curl.
    curl: f32,
    /// How many levels of branches it has.
    depth: u32,
}

/// One growing frond: a stem or a branch of one.
struct Tip {
    style: Style,
    x: f32,
    y: f32,
    angle: f32,
    /// The direction of what it grows from, which it curves toward.
    parent: f32,
    len: f32,
    width: f32,
    depth: u32,
    id: u16,
}

/// Ice as ferns, 0..1: stems start at the border and grow inward where
/// there is frost (`thick` > 0), put out branches that sweep forward, which
/// put out their own, down to twigs; every frond is fullest in the middle
/// of its length. A tip that runs into the ice of another stem stops, so
/// the fronds fill the glass without crossing, with clear glass between.
///
/// `zoom` (1 or more) is how many times wider the crystals are than the
/// picture's own size gives: a bigger crystal is a bigger fern, its stems
/// longer in step, not a fatter short one.
fn ferns(
    w: usize,
    h: usize,
    thick: &[f32],
    size: f32,
    zoom: f32,
    amount: f32,
    seed: u32,
) -> Vec<f32> {
    let mut ice = vec![0.0f32; w * h];
    let mut owner = vec![0u16; w * h];
    let mut rng = Rng::new(seed ^ 0xfe12);
    let m = w.min(h) as f32;
    let seg = (size * 0.55).max(1.0);
    let (wf, hf) = (w as f32, h as f32);
    let mut stack: Vec<Tip> = Vec::new();
    let mut id = 0u16;
    // Where crystals start: scattered over the frosted glass and beyond its
    // edge (so nothing starts at the border: crystals simply come in from
    // outside), most where it is thickest. Each is a star of a few arms, in
    // a direction of its own.
    let out = 0.12 * m;
    let wanted = (((w * h) as f32 * amount / (size * size * 120.0)) as usize).max(4);
    let at = |x: f32, y: f32| {
        thick[(y.clamp(0.0, hf - 1.0) as usize) * w + x.clamp(0.0, wf - 1.0) as usize]
    };
    let mut starts: Vec<(f32, f32, f32)> = Vec::new();
    let mut tries = 0;
    while starts.len() < wanted && tries < wanted * 40 {
        tries += 1;
        let (x, y) = (
            rng.next() * (wf + 2.0 * out) - out,
            rng.next() * (hf + 2.0 * out) - out,
        );
        let k = at(x, y);
        if rng.next() < k.powf(1.5) {
            starts.push((x, y, k));
        }
    }
    let mut budget = 14_000_000usize;
    for (x, y, k) in starts {
        id = id.wrapping_add(1).max(1);
        let arms = 3 + (rng.next() * 6.0) as usize;
        let turn = rng.next() * std::f32::consts::TAU;
        let regular = rng.next() < 0.6;
        let spread = 0.3 + 0.6 * rng.next().powi(2);
        let style = Style {
            spread,
            gap: 0.8 + 1.0 * rng.next(),
            ratio: 0.3 + 0.25 * rng.next(),
            fill: 0.6 + 0.35 * rng.next(),
            side: if rng.next() < 0.15 {
                if rng.next() < 0.5 { 1.0 } else { -1.0 }
            } else {
                0.0
            },
            curl: (rng.next() - 0.5) * 0.06,
            depth: 2 + (rng.next() * 2.0) as u32,
        };
        // Smaller crystals where the frost is thin; mostly small, a few big.
        let big = 0.5 + 1.6 * rng.next().powi(3);
        let reach = (m * (0.025 + 0.07 * rng.next()) * (0.6 + amount) * (0.5 + 0.5 * k) * big)
            * zoom.powf(0.9);
        let reach = reach.min(0.8 * m);
        for arm in 0..arms {
            let heading = if regular {
                turn + arm as f32 * std::f32::consts::TAU / arms as f32 + (rng.next() - 0.5) * 0.3
            } else {
                turn + rng.next() * std::f32::consts::TAU
            };
            stack.push(Tip {
                style,
                x,
                y,
                angle: heading,
                parent: heading,
                len: reach * (0.5 + 1.0 * rng.next()),
                width: size * 0.9,
                depth: 0,
                id,
            });
        }
        while let Some(t) = stack.pop() {
            let (mut x, mut y, mut a) = (t.x, t.y, t.angle);
            let st = t.style;
            let gap = size * zoom.sqrt() * st.gap * (1.0 - 0.1 * t.depth as f32);
            // Each frond bends its own way, slowly.
            let bend = (rng.next() - 0.5) * 0.02 + st.curl * if t.depth == 0 { 1.0 } else { 0.5 };
            let (mut run, mut since) = (0.0f32, 0.0f32);
            while run < t.len && budget > 0 {
                budget -= 1;
                a += (rng.next() - 0.5) * 0.1 + bend;
                if t.depth > 0 {
                    a += (t.parent - a) * 0.05;
                }
                let (nx, ny) = (x + a.cos() * seg, y + a.sin() * seg);
                // Ice only where there is frost, and not far from the glass.
                if nx < -out || ny < -out || nx >= wf + out || ny >= hf + out || at(nx, ny) < 0.03 {
                    break;
                }
                let frac = run / t.len;
                let (w0, w1) = (
                    t.width * (1.0 - 0.65 * frac),
                    t.width * (1.0 - 0.65 * (frac + seg / t.len)),
                );
                stamp(
                    &mut ice,
                    &mut owner,
                    (w, h),
                    (x, y),
                    (nx, ny),
                    (w0, w1),
                    t.id,
                );
                x = nx;
                y = ny;
                run += seg;
                since += seg;
                let i = (y.clamp(0.0, hf - 1.0) as usize) * w + x.clamp(0.0, wf - 1.0) as usize;
                if t.depth > 0 && run > 2.0 * seg && owner[i] != 0 && owner[i] != t.id {
                    break;
                }
                if t.depth < st.depth && since >= gap && t.len - run > 2.5 * seg {
                    since = 0.0;
                    // Fullest in the middle of the frond's length.
                    let fullness = 0.4 + 0.6 * (std::f32::consts::PI * run / t.len).sin().powf(0.5);
                    for side in [1.0f32, -1.0] {
                        let blen = t.len * st.ratio * fullness * (0.8 + 0.4 * rng.next());
                        if (st.side == 0.0 || st.side == side)
                            && rng.next() < st.fill
                            && blen > 2.2 * seg
                        {
                            stack.push(Tip {
                                style: st,
                                x,
                                y,
                                angle: a + side * (st.spread + 0.25 * (rng.next() - 0.5)),
                                parent: a,
                                len: blen.min(t.len - run),
                                width: t.width * 0.5,
                                depth: t.depth + 1,
                                id: t.id,
                            });
                        }
                    }
                }
            }
        }
    }
    ice
}

/// Draws a tapering line from `a` to `b` (widths `wd` at each end) into
/// `ice`, soft at the edge, and claims its pixels for `id`.
fn stamp(
    ice: &mut [f32],
    owner: &mut [u16],
    (w, h): (usize, usize),
    (x0, y0): (f32, f32),
    (x1, y1): (f32, f32),
    (wa, wb): (f32, f32),
    id: u16,
) {
    let reach = wa.max(wb) * 0.5 + 1.5;
    let (lo_x, hi_x) = (x0.min(x1) - reach, x0.max(x1) + reach);
    let (lo_y, hi_y) = (y0.min(y1) - reach, y0.max(y1) + reach);
    let (dx, dy) = (x1 - x0, y1 - y0);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    for py in (lo_y.floor().max(0.0) as usize)..(hi_y.ceil().max(0.0) as usize).min(h) {
        for px in (lo_x.floor().max(0.0) as usize)..(hi_x.ceil().max(0.0) as usize).min(w) {
            let (fx, fy) = (px as f32 + 0.5 - x0, py as f32 + 0.5 - y0);
            let t = ((fx * dx + fy * dy) / len2).clamp(0.0, 1.0);
            let d = ((fx - t * dx).powi(2) + (fy - t * dy).powi(2)).sqrt();
            let r = ((wa + (wb - wa) * t) * 0.5).max(0.55);
            let cover = (r + 0.5 - d).clamp(0.0, 1.0);
            if cover > 0.0 {
                let i = py * w + px;
                ice[i] = ice[i].max(cover);
                if cover > 0.5 && owner[i] == 0 {
                    owner[i] = id;
                }
            }
        }
    }
}

/// Frosted window over `roi` of `src`; pixels outside it are unchanged.
pub fn frost(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w < 2 || roi.h < 2 || p.frost == 0 {
        return out;
    }
    let area = src.crop(roi);
    let (w, h) = (area.w, area.h);
    let m = w.min(h) as f32;
    let scale = (w.max(h) as f32 / 1200.0).max(0.25);
    let size = if p.size > 0 {
        p.size as f32
    } else {
        5.0 * scale
    };
    let amount = p.frost.min(100) as f32 / 100.0;
    let clear = p.clear.min(100) as f32 / 100.0;
    let chill = p.chill.min(100) as f32 / 100.0;
    let s = p.seed;
    let wipe = wiped(
        w,
        h,
        (p.wipes.min(100) as f32 / 100.0 * 6.0).round() as usize,
        s,
    );
    let wipe_soft = crate::ops::filters::gaussian_blur(
        &{
            let mut im = Image::new(w, h, [0, 0, 0]);
            for i in 0..w * h {
                let v = (wipe[i] * 255.0) as u8;
                im.set(i % w, i / w, [v, v, v]);
            }
            im
        },
        Rect { x: 0, y: 0, w, h },
        (m * 0.012).max(1.0),
    );
    // How thick the frost is, and the crystals' height.
    let mut thick = vec![0.0f32; w * h];
    let mut crystal = vec![0.0f32; w * h];
    par_each(&mut thick, |i, slot| {
        let (x, y) = (i % w, i / w);
        {
            let (fx, fy) = (x as f32, y as f32);
            // 0 at the border, 1 at the middle (wobbling).
            let d = (fx.min(w as f32 - 1.0 - fx).min(fy).min(h as f32 - 1.0 - fy)) / (0.5 * m);
            let d =
                (d + 0.22 * fbm(fx / (m * 0.35), fy / (m * 0.35), 3, s ^ 0xed9e)).clamp(0.0, 1.0);
            let edge = 1.0 - smooth(0.0, 0.85, d);
            // Thick at the border; clearer toward the middle the more Clear.
            let base = 1.0 - (clear * 2.2).min(1.0) * (1.0 - edge);
            let patchy = 1.0 + 0.35 * fbm(fx / (m * 0.2), fy / (m * 0.2), 3, s ^ 0x9a7c);
            let wp = wipe_soft.get(x, y)[0] as f32 / 255.0;
            // Frost heaped along a wiped edge.
            let heap = 4.0 * wp * (1.0 - wp);
            let raw = amount * base * patchy * (1.0 - wp);
            let t = (smooth(0.08, 0.7, raw) + 0.35 * amount * heap).clamp(0.0, 1.0);
            *slot = t;
        }
    });
    // The crystals: ferns of ice grown inward from the border where there is
    // frost, over a fine grain.
    // A bigger crystal is a bigger fern (longer stems, wider spacing), but
    // its lines grow only a little thicker and the glass bends no more than
    // its finest detail asks.
    let zoom = (size / (5.0 * scale)).max(1.0);
    let size = if zoom > 1.0 {
        5.0 * scale * zoom.powf(0.45)
    } else {
        size
    };
    let ice = ferns(w, h, &thick, size, zoom, amount, s);
    par_each(&mut crystal, |i, slot| {
        let (x, y) = (i % w, i / w);
        {
            if thick[i] > 0.0 {
                // Mealy frost between the ferns: a mottled film with holes,
                // more of it where the frost is thick.
                let (fx, fy) = (x as f32, y as f32);
                let n = fbm(fx / (size * 3.0), fy / (size * 3.0), 3, s ^ 0x6a1)
                    + 0.4 * noise(fx / (size * 0.7), fy / (size * 0.7), s ^ 0x1a2);
                let mealy = smooth(0.1, 0.5, n) * thick[i].powf(1.5);
                *slot = ice[i].max(0.6 * mealy).clamp(0.0, 1.0);
            }
        }
    });
    let fuzz = blur_field(&ice, w, h, ((size * 1.3) as usize).max(1));
    // Behind the frost: the picture bent a little by the crystals, then
    // blurred more where the frost is thicker.
    let jitter = 2.4 * size;
    let bent = {
        let mut im = area.clone();
        par_each(&mut im.px, |i, slot| {
            let (x, y) = (i % w, i / w);
            {
                let t = thick[i];
                let local = (fuzz[i] * 2.5).min(1.0);
                if t > 0.0 {
                    let (fx, fy) = (x as f32, y as f32);
                    let dx = noise(fx / (size * 0.9), fy / (size * 0.9), s ^ 0xa1);
                    let dy = noise(fx / (size * 0.9), fy / (size * 0.9), s ^ 0xb2);
                    let q = sample(
                        &area,
                        fx + dx * jitter * t * local,
                        fy + dy * jitter * t * local,
                    );
                    *slot = q.map(|v| v.round().clamp(0.0, 255.0) as u8);
                }
            }
        });
        im
    };
    let full = Rect { x: 0, y: 0, w, h };
    let soft1 = crate::ops::filters::gaussian_blur(&bent, full, 1.6 * scale + 0.6 * size * 0.3);
    let soft2 = crate::ops::filters::gaussian_blur(&bent, full, 5.5 * scale + 1.2 * size);
    let cold = [196.0f32, 224.0, 255.0];
    let white = [244.0f32, 244.0, 244.0];
    let blue = [130.0f32, 175.0, 235.0];
    let tint: [f32; 3] = std::array::from_fn(|k| white[k] + (cold[k] - white[k]) * chill);
    let at = |x: i64, y: i64| {
        crystal[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    let mut shaded = vec![[0u8; 3]; w * h];
    par_each(&mut shaded, |i, slot| {
        let (x, y) = (i % w, i / w);
        {
            let t = thick[i];
            let (xi, yi) = (x as i64, y as i64);
            let color: [f32; 3] = if t <= 0.0 {
                area.get(x, y).map(|v| v as f32)
            } else {
                let (a, b, c) = (bent.get(x, y), soft1.get(x, y), soft2.get(x, y));
                // Sharp between the fronds, a little soft where the frost is
                // thick.
                // Clear glass between the ice: the picture is blurred and
                // bent only where the ice is dense.
                let local = (fuzz[i] * 2.5).min(1.0);
                let f1 = (t * 1.4).min(1.0) * local;
                let f2 = 0.25 * t * t * local;
                let through: [f32; 3] = std::array::from_fn(|k| {
                    let v = (a[k] as f32 * (1.0 - f1) + b[k] as f32 * f1) * (1.0 - f2)
                        + c[k] as f32 * f2;
                    // Between the fronds the glass is darker and colder, so the
                    // ice stands out against it.
                    let d = 0.25 * t * (0.5 + 0.5 * chill);
                    v * (1.0 - d) + [70.0, 100.0, 140.0][k] * d
                });
                // Crystals catch the light from the upper left.
                let cr = crystal[i];
                let shade = (at(xi - 1, yi - 1) - at(xi + 1, yi + 1)) * 2.4;
                let white_amt =
                    (t * (0.8 * cr + 0.05 * fuzz[i]) + 0.16 * shade * t).clamp(0.0, 0.96);
                std::array::from_fn(|k| {
                    // Ice is blue in its body and white where it catches the
                    // light.
                    let body = tint[k] * (1.0 - 0.9 * chill) + blue[k] * 0.9 * chill;
                    let lit =
                        body * (1.0 - 0.6 * cr) + tint[k] * 0.6 * cr + 28.0 * shade.max(0.0) * t;
                    through[k] * (1.0 - white_amt) + lit * white_amt
                })
            };
            *slot = color.map(|v| v.round().clamp(0.0, 255.0) as u8);
        }
    });
    for (i, c) in shaded.into_iter().enumerate() {
        out.set(roi.x + i % w, roi.y + i / w, c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with a sharp vertical edge in the middle of a wide pane.
    fn halves() -> Image {
        let mut img = Image::new(240, 160, [230, 230, 230]);
        for y in 0..160 {
            for x in 0..120 {
                img.set(x, y, [30, 40, 60]);
            }
        }
        img
    }

    /// The ice is ferns: it covers part of the frosted glass, not all of it
    /// or none, is thicker near the border where the stems start, has
    /// detail at every scale (a fine-grained pattern, not blobs) and is the
    /// same for the same seed.
    #[test]
    fn ice_is_ferns_with_gaps_that_start_at_the_border() {
        let (w, h) = (400usize, 300usize);
        // Frost thick at the border, gone 60 pixels in.
        let mut thick = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let d = x.min(w - 1 - x).min(y).min(h - 1 - y) as f32;
                thick[y * w + x] = (1.0 - d / 60.0).clamp(0.0, 1.0);
            }
        }
        let ice = ferns(w, h, &thick, 3.0, 1.0, 0.8, 5);
        assert_eq!(ice, ferns(w, h, &thick, 3.0, 1.0, 0.8, 5));
        assert_ne!(ice, ferns(w, h, &thick, 3.0, 1.0, 0.8, 6));
        let covered = ice.iter().filter(|&&v| v > 0.5).count() as f32 / (w * h) as f32;
        assert!(
            (0.04..0.6).contains(&covered),
            "ferns cover {covered} of the glass"
        );
        let band = |lo: usize, hi: usize| {
            let mut n = 0;
            for y in 0..h {
                for x in 0..w {
                    let d = x.min(w - 1 - x).min(y).min(h - 1 - y);
                    if (lo..hi).contains(&d) && ice[y * w + x] > 0.5 {
                        n += 1;
                    }
                }
            }
            n as f32 / ((hi - lo) as f32)
        };
        assert!(
            band(0, 40) > band(100, 140),
            "the ice grows in from the border"
        );
        // Branches within branches: neighbors along a row alternate between
        // ice and glass often (many edges), as a fine pattern does.
        let edges = (0..h)
            .flat_map(|y| (1..w).map(move |x| (x, y)))
            .filter(|&(x, y)| (ice[y * w + x] > 0.5) != (ice[y * w + x - 1] > 0.5))
            .count();
        assert!(edges > w * h / 40, "only {edges} edges: the ice is blobs");
    }

    /// No ice grows where there is no frost.
    /// A large Size makes large ferns, not a few short fat blobs: the glass
    /// is still covered by ice about as well as with small crystals.
    #[test]
    fn large_crystals_still_cover_the_glass() {
        let (w, h) = (600, 400);
        let thick = vec![1.0f32; w * h];
        let cover = |size: f32| {
            let zoom = (size / 5.0).max(1.0);
            let size = if zoom > 1.0 {
                5.0 * zoom.powf(0.45)
            } else {
                size
            };
            let ice = ferns(w, h, &thick, size, zoom, 0.64, 3);
            ice.iter().filter(|&&v| v > 0.5).count() as f32 / (w * h) as f32
        };
        let small = cover(5.0);
        for size in [20.0, 40.0, 80.0] {
            let c = cover(size);
            assert!(c > 0.35 * small, "size {size}: {c} against {small}");
        }
    }

    #[test]
    fn no_ice_where_there_is_no_frost() {
        let (w, h) = (200usize, 150usize);
        let ice = ferns(w, h, &vec![0.0; w * h], 3.0, 1.0, 1.0, 1);
        assert!(ice.iter().all(|&v| v == 0.0));
    }

    /// No frost leaves the picture as it was; the same seed gives the same
    /// frost; a tiny picture is left alone.
    #[test]
    fn frost_changes_the_picture_reproducibly() {
        let img = halves();
        let none = frost(
            &img,
            img.rect(),
            &Params {
                frost: 0,
                ..Default::default()
            },
        );
        assert_eq!(none, img);
        let a = frost(&img, img.rect(), &Params::default());
        assert_ne!(a, img);
        assert_eq!(a, frost(&img, img.rect(), &Params::default()));
        let b = frost(
            &img,
            img.rect(),
            &Params {
                seed: 7,
                ..Default::default()
            },
        );
        assert_ne!(a, b);
        let tiny = Image::new(1, 1, [5, 5, 5]);
        assert_eq!(frost(&tiny, tiny.rect(), &Params::default()), tiny);
    }

    /// Frost grows from the edges: the border changes much more than the
    /// middle, and Clear widens the clear middle.
    #[test]
    fn the_middle_is_clearer_than_the_border() {
        let img = Image::new(240, 160, [40, 60, 90]);
        let change = |out: &Image, x0: usize, x1: usize, y0: usize, y1: usize| {
            let mut d = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    for k in 0..3 {
                        d += (out.get(x, y)[k] as i64 - img.get(x, y)[k] as i64).unsigned_abs();
                    }
                }
            }
            d as f64 / ((x1 - x0) * (y1 - y0)) as f64
        };
        let p = Params {
            wipes: 0,
            clear: 60,
            ..Default::default()
        };
        let out = frost(&img, img.rect(), &p);
        let (border, middle) = (change(&out, 0, 20, 0, 160), change(&out, 100, 140, 60, 100));
        assert!(border > 4.0 * middle.max(1.0), "{border} vs {middle}");
        // With Clear at 0 the middle is frosted too.
        let all = frost(&img, img.rect(), &Params { clear: 0, ..p });
        assert!(change(&all, 100, 140, 60, 100) > 3.0 * middle.max(1.0));
    }

    /// Any settings, picture size and selection: no panic, the size is kept,
    /// nothing outside the selection changes, and the same call gives the
    /// same pixels (Frosted window and Rain, UX-270, UX-271).
    #[test]
    fn random_settings_and_selections_behave() {
        let mut rng = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: u64| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng % n
        };
        for _ in 0..40 {
            let (w, h) = (1 + next(90) as usize, 1 + next(70) as usize);
            let mut img = Image::new(w, h, [0, 0, 0]);
            for y in 0..h {
                for x in 0..w {
                    img.set(
                        x,
                        y,
                        [(x * 3 % 256) as u8, (y * 5 % 256) as u8, next(256) as u8],
                    );
                }
            }
            let roi = Rect {
                x: next(w as u64 + 5) as usize,
                y: next(h as u64 + 5) as usize,
                w: next(100) as usize,
                h: next(100) as usize,
            };
            let f = Params {
                frost: next(101) as u32,
                clear: next(101) as u32,
                wipes: next(101) as u32,
                size: next(81) as u32,
                chill: next(101) as u32,
                seed: next(1000) as u32,
            };
            let r = crate::ops::rain::Params {
                drops: next(101) as u32,
                size: next(81) as u32,
                trickles: next(101) as u32,
                mist: next(101) as u32,
                streams: next(101) as u32,
                flood: next(101) as u32,
                warp: next(101) as u32,
                seed: next(1000) as u32,
            };
            let outs = [frost(&img, roi, &f), crate::ops::rain::rain(&img, roi, &r)];
            let again = [frost(&img, roi, &f), crate::ops::rain::rain(&img, roi, &r)];
            let inside = |x: usize, y: usize| {
                x >= roi.x && y >= roi.y && x < roi.x + roi.w && y < roi.y + roi.h
            };
            for (o, a) in outs.iter().zip(&again) {
                assert_eq!((o.w, o.h), (w, h));
                assert_eq!(o, a, "not repeatable: {w}x{h} {roi:?}");
                for y in 0..h {
                    for x in 0..w {
                        if !inside(x, y) {
                            assert_eq!(o.get(x, y), img.get(x, y), "{x},{y} outside {roi:?}");
                        }
                    }
                }
            }
        }
    }

    /// Chill tints the frost blue.
    #[test]
    fn chill_makes_the_frost_bluer() {
        let img = Image::new(240, 160, [128, 128, 128]);
        let blue = |chill| {
            let o = frost(
                &img,
                img.rect(),
                &Params {
                    chill,
                    clear: 0,
                    wipes: 0,
                    ..Default::default()
                },
            );
            let (mut r, mut b) = (0i64, 0i64);
            for y in 0..160 {
                for x in 0..240 {
                    r += o.get(x, y)[0] as i64;
                    b += o.get(x, y)[2] as i64;
                }
            }
            b - r
        };
        assert!(blue(100) > blue(0));
    }

    /// Writes the effect on the sample photo into `$FROST_OUT` to look at
    /// (`cargo test render_samples -- --ignored`).
    #[test]
    #[ignore]
    fn render_samples() {
        let Ok(dir) = std::env::var("FROST_OUT") else {
            return;
        };
        let img = crate::formats::load_bytes(
            include_bytes!("../../assets/sample.jpg"),
            Some(crate::formats::Format::Jpeg),
        )
        .unwrap();
        for (name, p) in [
            ("default", Params::default()),
            (
                "heavy",
                Params {
                    frost: 95,
                    clear: 15,
                    wipes: 50,
                    ..Default::default()
                },
            ),
        ] {
            let out = frost(&img, img.rect(), &p);
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
    }
}

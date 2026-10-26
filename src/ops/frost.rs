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
use crate::ops::fx::texture_fill::craquelure::{fbm, hash, noise, unit};
use crate::ops::rain::sample;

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
            frost: 60,
            clear: 35,
            wipes: 30,
            size: 0,
            chill: 40,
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
                    let d = ((xx as f32 - x).powi(2) + (yy as f32 - y).powi(2)).sqrt() / rr;
                    let v = 1.0 - smooth(0.55, 1.0, d);
                    let c = &mut mask[yy * w + xx];
                    *c = c.max(v);
                }
            }
        }
    }
    mask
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
    let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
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
            thick[i] = t;
            if t <= 0.0 {
                continue;
            }
            // Crystals grow inward along the lines to the middle, with
            // barbs at an angle, like a fern: coordinates are the distance
            // from the middle and the arc across (so the pattern turns
            // smoothly), a cross-fade hides the seam of the angle.
            let (vx, vy) = (fx - cx, fy - cy);
            let r = (vx * vx + vy * vy).sqrt();
            let th = vy.atan2(vx);
            let feather = |q: f32, da: f32| {
                let (sa, ca) = da.sin_cos();
                let u = r * ca + q * sa;
                let v = -r * sa + q * ca;
                let n = noise(u / (size * 6.0), v / (size * 1.5), s ^ 0xc57)
                    + 0.35 * noise(u / (size * 2.5), v / (size * 0.7), s ^ 0x2d3);
                let ridge = 1.0 - (n * 2.0).abs().min(1.0);
                ridge * ridge
            };
            let arc = 0.5 * m;
            // One barb direction in a patch, the other in the next.
            let both = |q: f32| {
                let pick = smooth(
                    -0.1,
                    0.1,
                    noise(r / (size * 45.0), q / (size * 30.0), s ^ 0x55e),
                );
                feather(q, 0.55) * pick + feather(q, -0.55) * (1.0 - pick)
            };
            let seam = smooth(2.8, std::f32::consts::PI, th.abs());
            let q = th * arc;
            let other = (th - std::f32::consts::TAU * th.signum()) * arc;
            let c = if seam <= 0.0 {
                both(q)
            } else if seam >= 1.0 {
                both(other)
            } else {
                both(q) * (1.0 - seam) + both(other) * seam
            };
            let c = c * 0.9 + 0.22 * (0.5 + noise(fx / (size * 0.5), fy / (size * 0.5), s ^ 0x1a2));
            crystal[i] = c.clamp(0.0, 1.0);
        }
    }
    // Behind the frost: the picture bent a little by the crystals, then
    // blurred more where the frost is thicker.
    let jitter = 2.4 * size;
    let bent = {
        let mut im = area.clone();
        for y in 0..h {
            for x in 0..w {
                let t = thick[y * w + x];
                if t > 0.0 {
                    let (fx, fy) = (x as f32, y as f32);
                    let dx = noise(fx / (size * 0.9), fy / (size * 0.9), s ^ 0xa1);
                    let dy = noise(fx / (size * 0.9), fy / (size * 0.9), s ^ 0xb2);
                    let q = sample(&area, fx + dx * jitter * t, fy + dy * jitter * t);
                    im.set(x, y, q.map(|v| v.round().clamp(0.0, 255.0) as u8));
                }
            }
        }
        im
    };
    let full = Rect { x: 0, y: 0, w, h };
    let soft1 = crate::ops::filters::gaussian_blur(&bent, full, 1.6 * scale + 0.6 * size * 0.3);
    let soft2 = crate::ops::filters::gaussian_blur(&bent, full, 5.5 * scale + 1.2 * size);
    let cold = [196.0f32, 224.0, 255.0];
    let white = [244.0f32, 244.0, 244.0];
    let tint: [f32; 3] = std::array::from_fn(|k| white[k] + (cold[k] - white[k]) * chill);
    let at = |x: i64, y: i64| {
        crystal[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let t = thick[i];
            let (xi, yi) = (x as i64, y as i64);
            let color: [f32; 3] = if t <= 0.0 {
                area.get(x, y).map(|v| v as f32)
            } else {
                let (a, b, c) = (bent.get(x, y), soft1.get(x, y), soft2.get(x, y));
                let (lo, hi) = if t < 0.5 { (a, b) } else { (b, c) };
                let f = if t < 0.5 { t * 2.0 } else { (t - 0.5) * 2.0 };
                let through: [f32; 3] = std::array::from_fn(|k| {
                    let v = lo[k] as f32 * (1.0 - f) + hi[k] as f32 * f;
                    // The picture itself goes cold behind the frost.
                    v * (1.0 - 0.12 * chill * t) + 255.0 * 0.12 * chill * t * [0.78, 0.9, 1.0][k]
                });
                // Crystals catch the light from the upper left.
                let cr = crystal[i];
                let shade = (at(xi - 1, yi - 1) - at(xi + 1, yi + 1)) * 1.6;
                let white_amt = (t * (0.38 + 0.45 * cr) + 0.12 * shade * t).clamp(0.0, 0.95);
                std::array::from_fn(|k| {
                    let lit = tint[k] + 28.0 * shade.max(0.0) * t;
                    through[k] * (1.0 - white_amt) + lit * white_amt
                })
            };
            out.set(
                roi.x + x,
                roi.y + y,
                color.map(|v| v.round().clamp(0.0, 255.0) as u8),
            );
        }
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

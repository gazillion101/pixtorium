//! UX-239: Effects › Explosions and collapses › Splash: the picture
//! bursting outward from its middle.
//!
//! Each pixel is smeared along its ray from the area's middle (a radial
//! motion blur, longer the farther out and the stronger Size, the reach),
//! and blown outward: it shows the picture from nearer the middle. Streaks
//! make the burst uneven around the circle: fractal noise over the angle
//! gives rays of different reach, some long and sharp. Droplets are
//! spatters of color flung past the burst along the rays: small elongated
//! blobs, each the color of the picture where its ray starts, fewer and
//! smaller the farther they fly.

use crate::core::{Image, Rect};
use crate::ops::develop::color::par_each;
use crate::ops::fx::texture_fill::craquelure::{fbm, hash, unit};

/// Splash's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// How far the burst reaches, % of the area, 1..=200.
    pub size: u32,
    /// How uneven the rays are, 0..=100.
    pub streaks: u32,
    /// How many droplets are flung out, 0..=100.
    pub droplets: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            size: 60,
            streaks: 60,
            droplets: 40,
            seed: 1,
        }
    }
}

fn sample(img: &Image, x: f32, y: f32) -> [f32; 3] {
    let x = x.clamp(0.0, (img.w - 1) as f32);
    let y = y.clamp(0.0, (img.h - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let p = |x, y| img.get(x, y).map(|v| v as f32);
    let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
    std::array::from_fn(|k| {
        (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy
    })
}

/// A splash over `roi` of `src`; pixels outside it are unchanged.
pub fn splash(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w < 3 || roi.h < 3 {
        return out;
    }
    let area = src.crop(roi);
    let (w, h) = (area.w as f32, area.h as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let half = (w * w + h * h).sqrt() / 2.0;
    let reach = p.size.clamp(1, 200) as f32 / 100.0;
    let streaks = p.streaks.min(100) as f32 / 100.0;
    let s = p.seed;
    // A ray's reach, 0.15..1, uneven around the circle (sharp rays).
    let ray = |a: f32| {
        let n = fbm(a.cos() * 3.0 + 7.0, a.sin() * 3.0 + 7.0, 4, s);
        let ridged = 1.0 - (n.abs() * 1.6).min(1.0);
        (1.0 - streaks) * 0.85 + streaks * (0.15 + 0.85 * ridged.powf(2.0))
    };
    let mut painted = vec![[0.0f32; 3]; area.w * area.h];
    let aw = area.w;
    par_each(&mut painted, |i, slot| {
        let (x, y) = (i % aw, i / aw);
        {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = (dx * dx + dy * dy).sqrt().max(1e-3);
            let (ux, uy) = (dx / d, dy / d);
            let k = reach * ray(dy.atan2(dx));
            // Blown outward: from nearer the middle, more toward the edge.
            let t = d / half;
            let from = d * (1.0 - 0.3 * k * t.min(1.0));
            // Smeared along the ray behind it, more toward the edge.
            let len = 0.22 * k * d * t.min(1.0).sqrt();
            let n = ((len / 2.5) as usize).clamp(1, 24);
            let mut acc = [0.0f32; 3];
            for i in 0..n {
                let r = from - len * i as f32 / n as f32;
                let c = sample(&area, cx + ux * r.max(0.0), cy + uy * r.max(0.0));
                for j in 0..3 {
                    acc[j] += c[j];
                }
            }
            *slot = acc.map(|v| v / n as f32);
        }
    });
    // Droplets flung along the rays: liquid, teardrop-shaped (the tail
    // toward the middle), each shaded as a little dome lit from the upper
    // left.
    let count = (p.droplets.min(100) as f32 * 14.0 * reach.max(0.3)) as usize;
    let size = w.min(h) / 260.0;
    for i in 0..count {
        let hh = hash(i as i64, 7, s ^ 0x5a1);
        let a = unit(hh) * std::f32::consts::TAU;
        let r0 = half * reach * ray(a) * (0.3 + 0.8 * unit(hh.rotate_left(9)));
        let (ux, uy) = (a.cos(), a.sin());
        let (x, y) = (cx + ux * r0, cy + uy * r0);
        let far = (r0 / half).min(1.5);
        let r = size * (0.5 + 2.0 * unit(hh.rotate_left(18)).powi(2)) * (1.3 - 0.6 * far);
        let color = sample(&area, cx + ux * r0 * 0.4, cy + uy * r0 * 0.4);
        // Head round, tail behind it toward the middle.
        let (head, tail) = (r, r * (2.0 + 3.0 * unit(hh.rotate_left(27))));
        let ext = tail.ceil() as i64 + 2;
        for py in (y as i64 - ext).max(0)..=(y as i64 + ext).min(area.h as i64 - 1) {
            for px in (x as i64 - ext).max(0)..=(x as i64 + ext).min(area.w as i64 - 1) {
                let (vx, vy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                let (along, across) = (vx * ux + vy * uy, -vx * uy + vy * ux);
                // Round in front of the center; narrowing behind it.
                let width = if along >= 0.0 {
                    head
                } else {
                    head * (1.0 + along / tail).max(0.0)
                };
                if width <= 0.0 {
                    continue;
                }
                let lx = if along >= 0.0 { along / head } else { 0.0 };
                let q = lx * lx + (across / width).powi(2);
                if q < 1.0 {
                    let alpha = ((1.0 - q) * 4.0).min(1.0);
                    // The dome's slope: lighter toward the upper left, a
                    // highlight, darker at the rim.
                    let (nx, ny) = (vx / (head * 1.2), vy / (head * 1.2));
                    let lit = 1.0 - 0.35 * (nx + ny).clamp(-1.0, 1.0) * 0.5 - 0.25 * q;
                    let spec =
                        (1.0 - ((nx + 0.4).powi(2) + (ny + 0.4).powi(2)) * 6.0).max(0.0) * 140.0;
                    let o = &mut painted[py as usize * area.w + px as usize];
                    for j in 0..3 {
                        let v = (color[j] * lit + spec).min(255.0);
                        o[j] = o[j] * (1.0 - alpha) + v * alpha;
                    }
                }
            }
        }
    }
    for y in 0..area.h {
        for x in 0..area.w {
            let c = painted[y * area.w + x];
            out.set(
                roi.x + x,
                roi.y + y,
                c.map(|v| v.round().clamp(0.0, 255.0) as u8),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bright spot in the middle of a dark picture.
    fn spot() -> Image {
        let mut img = Image::new(200, 160, [20, 20, 30]);
        for y in 0..160 {
            for x in 0..200 {
                if (x as f32 - 100.0).hypot(y as f32 - 80.0) < 25.0 {
                    img.set(x, y, [250, 200, 60]);
                }
            }
        }
        img
    }

    /// The middle's color is blown outward: more bright pixels than before,
    /// farther out; the same seed gives the same splash.
    #[test]
    fn the_middle_bursts_outward_reproducibly() {
        let img = spot();
        let out = splash(&img, img.rect(), &Params::default());
        let bright = |o: &Image| o.px.iter().filter(|p| p[0] > 120).count();
        assert!(
            bright(&out) > bright(&img),
            "{} vs {}",
            bright(&out),
            bright(&img)
        );
        assert_eq!(out, splash(&img, img.rect(), &Params::default()));
        let tiny = Image::new(2, 2, [9, 9, 9]);
        assert_eq!(splash(&tiny, tiny.rect(), &Params::default()), tiny);
    }
}

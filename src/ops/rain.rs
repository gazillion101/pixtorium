//! UX-238: Effects › Distort › Rain: the picture seen through a window
//! with rain on it.
//!
//! The water on the glass is a height field: drops are domes (many small
//! beads, fewer large drops, their outlines a little irregular, the large
//! ones a little taller than wide), and some large drops have trickled
//! down, leaving a wavy trail of cleared glass with small beads along it.
//! Where there is no water the picture is seen through misted glass
//! (blurred and a little hazy); along a trail the glass is clear. Where
//! there is water, each pixel shows the sharp picture bent by the water's
//! slope (so a drop is a small lens: magnified, turned over), darkened
//! toward the drop's rim where the water is steep, with a highlight from
//! the upper left.

use crate::core::{Image, Rect};
use crate::ops::fx::texture_fill::craquelure::{hash, noise, unit};

/// Rain's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// How many drops, 0..=100.
    pub drops: u32,
    /// The large drops' radius in pixels; 0 takes it from the picture.
    pub size: u32,
    /// How many large drops have trickled down, 0..=100.
    pub trickles: u32,
    /// How misted the glass is between the drops, 0..=100.
    pub mist: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            drops: 50,
            size: 0,
            trickles: 40,
            mist: 50,
            seed: 1,
        }
    }
}

/// The water: its height in pixels, and how clear the glass is (1 along a
/// trickle's trail).
struct Water {
    w: usize,
    h: usize,
    height: Vec<f32>,
    /// The radius of the drop the height belongs to (how far it bends).
    radius: Vec<f32>,
    clear: Vec<f32>,
}

impl Water {
    /// A drop at (cx, cy) of radius `r`, `tall` times as tall as wide.
    fn drop(&mut self, cx: f32, cy: f32, r: f32, tall: f32, seed: u32) {
        let (rx, ry) = (r * 1.15, r * tall * 1.15);
        let (x0, x1) = (
            (cx - rx).floor().max(0.0) as usize,
            ((cx + rx).ceil() as usize).min(self.w),
        );
        let (y0, y1) = (
            (cy - ry).floor().max(0.0) as usize,
            ((cy + ry).ceil() as usize).min(self.h),
        );
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (
                    (x as f32 + 0.5 - cx) / r,
                    (y as f32 + 0.5 - cy) / (r * tall),
                );
                // An outline a little irregular, as water's is.
                let wobble = 1.0 + 0.12 * noise(dx * 1.7 + cx * 0.01, dy * 1.7 + cy * 0.01, seed);
                let d2 = (dx * dx + dy * dy) / (wobble * wobble);
                if d2 < 1.0 {
                    let z = 0.6 * r * (1.0 - d2).powf(0.55);
                    let i = y * self.w + x;
                    if z > self.height[i] {
                        self.height[i] = z;
                        self.radius[i] = r;
                    }
                }
            }
        }
    }

    /// A trickle's trail from (cx, cy) up `len` pixels: cleared glass, a
    /// little wavy, `width` wide, with beads left along it.
    fn trail(&mut self, cx: f32, cy: f32, len: f32, width: f32, seed: u32) {
        let top = (cy - len).max(0.0) as usize;
        let bottom = (cy as usize).min(self.h.saturating_sub(1));
        let wave = width * 2.5;
        let mut beads = Vec::new();
        for y in top..=bottom {
            let t = (cy - y as f32) / len.max(1.0);
            let x = cx + wave * noise(y as f32 / (width * 9.0), cx * 0.013, seed);
            // Narrower toward its top, where the drop started.
            let half = width * (1.0 - 0.5 * t).max(0.3);
            let (x0, x1) = (
                (x - half - 1.0).max(0.0) as usize,
                ((x + half + 1.0) as usize).min(self.w),
            );
            for xx in x0..x1 {
                let d = ((xx as f32 + 0.5 - x).abs() / half.max(0.5)).min(1.0);
                let i = y * self.w + xx;
                self.clear[i] = self.clear[i].max(1.0 - d * d);
                // A thin film of water along the trail.
                let film = 0.12 * half * (1.0 - d * d);
                if film > self.height[i] {
                    self.height[i] = film;
                    self.radius[i] = half;
                }
            }
            if unit(hash(y as i64, cx as i64, seed ^ 0xbead)) < 0.35 / width.max(1.0) {
                beads.push((
                    x,
                    y as f32,
                    half * (0.35 + 0.35 * unit(hash(cx as i64, y as i64, seed))),
                ));
            }
        }
        for (x, y, r) in beads {
            self.drop(x, y, r.max(0.8), 1.0, seed ^ 0x51);
        }
    }
}

/// The picture at (x, y), bilinear, edges repeated.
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

/// Rain on the glass over `roi` of `src`; pixels outside it are unchanged.
pub fn rain(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w < 2 || roi.h < 2 {
        return out;
    }
    let area = src.crop(roi);
    let (w, h) = (area.w, area.h);
    let scale = (w.max(h) as f32 / 1200.0).max(0.25);
    let big = if p.size > 0 {
        p.size as f32
    } else {
        13.0 * scale
    };
    let density = p.drops.min(100) as f32 / 100.0;
    let mist = p.mist.min(100) as f32 / 100.0;
    let trickles = p.trickles.min(100) as f32 / 100.0;
    let mut water = Water {
        w,
        h,
        height: vec![0.0; w * h],
        radius: vec![0.0; w * h],
        clear: vec![0.0; w * h],
    };
    let s = p.seed;
    let px = (w * h) as f32;
    // Fine beads of mist first, then the drops (larger over smaller).
    let n_beads = (px / (60.0 * scale * scale) * density * mist.max(0.15)) as usize;
    for i in 0..n_beads {
        let hh = hash(i as i64, 1, s ^ 0x6d1);
        let (x, y) = (unit(hh) * w as f32, unit(hh.rotate_left(11)) * h as f32);
        let r = scale * (0.7 + 1.4 * unit(hh.rotate_left(22)));
        water.drop(x, y, r, 1.0, s);
    }
    let n_drops = (px / (big * big * 12.0) * density) as usize;
    let mut drops: Vec<(f32, f32, f32)> = (0..n_drops)
        .map(|i| {
            let hh = hash(i as i64, 2, s ^ 0xd70);
            let u = unit(hh.rotate_left(22));
            // Many small, a few large.
            (
                unit(hh) * w as f32,
                unit(hh.rotate_left(11)) * h as f32,
                big * (0.25 + 1.0 * u * u),
            )
        })
        .collect();
    drops.sort_by(|a, b| a.2.total_cmp(&b.2));
    for (i, &(x, y, r)) in drops.iter().enumerate() {
        let hh = hash(i as i64, 3, s ^ 0x7c1);
        if r > big * 0.55 && unit(hh) < trickles * 0.6 {
            let len = h as f32 * (0.08 + 0.4 * unit(hh.rotate_left(9)));
            water.trail(x, y, len, r * 0.45, s ^ i as u32);
            // The drop that ran, a little stretched below.
            water.drop(x, y + r * 0.15, r, 1.18, s);
        } else {
            water.drop(x, y, r, 1.0 + 0.15 * unit(hh.rotate_left(17)), s);
        }
    }
    // Behind the glass: blurred and a little hazy where misted.
    let fogged = if mist > 0.0 {
        crate::ops::filters::gaussian_blur(&area, area.rect(), (0.5 + 7.0 * mist) * scale)
    } else {
        area.clone()
    };
    let haze = 0.07 * mist;
    let at = |x: i64, y: i64| {
        water.height[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    let light = {
        let l = [-0.45f32, -0.6, 0.66];
        let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        l.map(|v| v / n)
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let c = water.clear[i];
            let behind: [f32; 3] = std::array::from_fn(|k| {
                let f = fogged.get(x, y)[k] as f32;
                let f = f * (1.0 - haze) + 225.0 * haze;
                f * (1.0 - c) + area.get(x, y)[k] as f32 * c
            });
            let z = water.height[i];
            let color = if z <= 0.0 {
                behind
            } else {
                let (xi, yi) = (x as i64, y as i64);
                let gx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5;
                let gy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5;
                // Bent through the water: a drop is a small lens showing
                // the sharp picture behind it turned over (the offset
                // grows with the drop's size and its slope).
                let bend = -2.6 * water.radius[i];
                let seen = sample(&area, x as f32 + gx * bend, y as f32 + gy * bend);
                let slope = (gx * gx + gy * gy).sqrt();
                let n = {
                    let v = [-gx, -gy, 1.0];
                    let l = (v[0] * v[0] + v[1] * v[1] + 1.0).sqrt();
                    v.map(|a| a / l)
                };
                let diffuse = 0.9 + 0.2 * (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]);
                // Toward the eye: the light's reflection off the water.
                let rz =
                    2.0 * (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]) * n[2] - light[2];
                let spec = rz.max(0.0).powi(40) * 230.0;
                let rim = 1.0 - 0.3 * (slope * 1.2).min(1.0).powi(2);
                // A soft edge over the first fraction of a pixel of water.
                let a = (z / (0.6 * scale.max(0.5))).min(1.0);
                std::array::from_fn(|k| {
                    let d = (seen[k] * diffuse * rim + spec).min(255.0);
                    behind[k] * (1.0 - a) + d * a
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

    /// A picture with a sharp vertical edge (dark left, light right).
    fn halves() -> Image {
        let mut img = Image::new(200, 150, [230, 230, 230]);
        for y in 0..150 {
            for x in 0..100 {
                img.set(x, y, [30, 40, 60]);
            }
        }
        img
    }

    /// Mist softens the edge between the drops; with no drops and no mist
    /// the picture is unchanged.
    #[test]
    fn mist_softens_and_nothing_changes_nothing() {
        let img = halves();
        let none = rain(
            &img,
            img.rect(),
            &Params {
                drops: 0,
                mist: 0,
                ..Default::default()
            },
        );
        assert_eq!(none, img);
        let misted = rain(
            &img,
            img.rect(),
            &Params {
                drops: 0,
                mist: 100,
                ..Default::default()
            },
        );
        let step = |o: &Image| o.get(101, 75)[0] as i32 - o.get(98, 75)[0] as i32;
        assert!(
            step(&misted) < step(&img),
            "{} vs {}",
            step(&misted),
            step(&img)
        );
    }

    /// Drops change the picture where they sit, and the same seed gives
    /// the same rain.
    #[test]
    fn drops_bend_the_picture_reproducibly() {
        let img = halves();
        let p = Params {
            drops: 80,
            mist: 0,
            trickles: 50,
            size: 10,
            ..Default::default()
        };
        let a = rain(&img, img.rect(), &p);
        assert_ne!(a, img);
        assert_eq!(a, rain(&img, img.rect(), &p));
        let tiny = Image::new(1, 1, [5, 5, 5]);
        assert_eq!(rain(&tiny, tiny.rect(), &p), tiny);
    }
}

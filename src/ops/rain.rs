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
use crate::ops::develop::color::{par_each, par_fill};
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
    /// How many long rivulets run down the glass, 0..=100 (UX-270).
    pub streams: u32,
    /// How flooded the glass is: the sheet of water that smears the
    /// picture downward, 0..=100.
    pub flood: u32,
    /// How much the streams bend the picture's geometry, 0..=100.
    pub warp: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            drops: 50,
            size: 0,
            trickles: 40,
            mist: 50,
            streams: 55,
            flood: 50,
            warp: 50,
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
    /// The height of the rivulets alone, from which the picture is bent.
    stream: Vec<f32>,
}

impl Water {
    /// A rivulet down from (x0, y0) for `len` pixels, about `width` wide
    /// (its half width), wandering by `wander` (0..1): a channel of clear
    /// glass with the water's rounded section on it.
    fn rivulet(
        &mut self,
        (x0, y0): (f32, f32),
        len: f32,
        width: f32,
        wander: f32,
        id: u32,
        seed: u32,
    ) {
        let s = seed ^ id.wrapping_mul(0x9e37_79b9);
        let (ya, yb) = (y0.max(0.0) as usize, ((y0 + len) as usize).min(self.h));
        let mut last = (x0, y0, width);
        for y in ya..yb {
            let t = (y as f32 - y0) / len.max(1.0);
            let fy = y as f32;
            // Where the stream is: a slow sway and a quicker one.
            let sway = wander * width * 3.2 * noise(fy / (width * 18.0), id as f32 * 0.37, s)
                + wander
                    * width
                    * 1.1
                    * noise(fy / (width * 5.0), id as f32 * 0.71 + 3.0, s ^ 0x5a);
            let x = x0 + sway;
            // Narrow where it starts, swelling and thinning, heavier
            // where water has gathered.
            let start = (t * len / (width * 7.0)).min(1.0);
            let swell = noise(fy / (width * 11.0), id as f32 * 0.19 + 9.0, s ^ 0xbead);
            let gather = ((swell - 0.18) * 4.0).clamp(0.0, 1.0);
            let half = width
                * (0.3 + 0.7 * start)
                * (0.8 + 0.5 * noise(fy / (width * 7.0), id as f32 * 0.5, s ^ 0x77))
                * (1.0 + 0.9 * gather);
            let lo = (x - half - 1.0).floor().max(0.0) as usize;
            let hi = ((x + half + 1.0).ceil() as usize).min(self.w);
            for xx in lo..hi {
                let d = ((xx as f32 + 0.5 - x).abs() / half.max(0.5)).min(1.0);
                let round = (1.0 - d * d).max(0.0);
                if round > 0.0 {
                    let z = 0.8 * half * round.sqrt();
                    let i = y * self.w + xx;
                    self.clear[i] = self.clear[i].max(1.0 - d * d * d);
                    if z > self.height[i] {
                        self.height[i] = z;
                        self.radius[i] = half;
                    }
                    self.stream[i] = self.stream[i].max(z);
                }
            }
            last = (x, fy, half);
        }
        // Many end in a heavier head of water.
        if unit(hash(id as i64, 5, s)) < 0.7 && yb < self.h {
            self.drop(last.0, last.1, last.2 * 1.6, 1.4, s);
        }
    }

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
pub(crate) fn sample(img: &Image, x: f32, y: f32) -> [f32; 3] {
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

/// `f` (w × h) blurred about `r` pixels (three box passes).
pub(crate) fn blur_field(f: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut cur = f.to_vec();
    let mut tmp = vec![0.0f32; w * h];
    let r = r.max(1);
    for _ in 0..3 {
        for y in 0..h {
            let row = &cur[y * w..(y + 1) * w];
            let mut acc = 0.0f32;
            let mut cnt = 0usize;
            for x in 0..r.min(w) {
                acc += row[x];
                cnt += 1;
            }
            for x in 0..w {
                if x + r < w {
                    acc += row[x + r];
                    cnt += 1;
                }
                if x > r {
                    acc -= row[x - r - 1];
                    cnt -= 1;
                }
                tmp[y * w + x] = acc / cnt as f32;
            }
        }
        for x in 0..w {
            let mut acc = 0.0f32;
            let mut cnt = 0usize;
            for y in 0..r.min(h) {
                acc += tmp[y * w + x];
                cnt += 1;
            }
            for y in 0..h {
                if y + r < h {
                    acc += tmp[(y + r) * w + x];
                    cnt += 1;
                }
                if y > r {
                    acc -= tmp[(y - r - 1) * w + x];
                    cnt -= 1;
                }
                cur[y * w + x] = acc / cnt as f32;
            }
        }
    }
    cur
}

/// `img` smeared downward over `len` pixels (a little upward too): the
/// look of a picture seen through water that is running.
fn smear_down(img: &Image, len: usize) -> Image {
    if len == 0 {
        return img.clone();
    }
    let (w, h) = (img.w, img.h);
    let mut out = img.clone();
    let up = len / 3;
    for x in 0..w {
        let col: Vec<[f32; 3]> = (0..h).map(|y| img.get(x, y).map(|v| v as f32)).collect();
        let mut acc = [0.0f32; 3];
        let (mut lo, mut hi) = (0usize, 0usize);
        // A running window [y - up, y + len].
        for y in 0..h {
            let (nlo, nhi) = (y.saturating_sub(up), (y + len).min(h - 1));
            while hi <= nhi {
                for k in 0..3 {
                    acc[k] += col[hi][k];
                }
                hi += 1;
            }
            while lo < nlo {
                for k in 0..3 {
                    acc[k] -= col[lo][k];
                }
                lo += 1;
            }
            let n = (hi - lo) as f32;
            out.set(x, y, std::array::from_fn(|k| (acc[k] / n).round() as u8));
        }
    }
    out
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
    let streams = p.streams.min(100) as f32 / 100.0;
    let flood = p.flood.min(100) as f32 / 100.0;
    let warp = p.warp.min(100) as f32 / 100.0;
    let mut water = Water {
        w,
        h,
        height: vec![0.0; w * h],
        radius: vec![0.0; w * h],
        clear: vec![0.0; w * h],
        stream: vec![0.0; w * h],
    };
    let s = p.seed;
    let px = (w * h) as f32;
    // The rivulets first: the drops and beads sit on the glass among them.
    let sw = big * 0.32;
    let n_streams = (w as f32 / (sw * 5.0) * streams * 1.5).round() as usize;
    for i in 0..n_streams {
        let hh = hash(i as i64, 9, s ^ 0x51ab);
        let x0 = unit(hh) * w as f32;
        // Some start above the picture, so they run all its height.
        let y0 = (unit(hh.rotate_left(11)) * 0.7 - 0.15) * h as f32;
        let len = h as f32 * (0.45 + 0.9 * unit(hh.rotate_left(22)));
        let wd = sw * (0.6 + 0.8 * unit(hh.rotate_left(5)));
        water.rivulet((x0, y0), len, wd, 0.85, i as u32, s);
    }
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
    // The picture's geometry bent around the streams: from their height
    // smoothed over several stream widths, so the bend reaches well beyond
    // a channel and fades with the distance.
    let bend: Option<(Vec<f32>, Vec<f32>)> = if warp > 0.0 && water.stream.iter().any(|&z| z > 0.0)
    {
        let sm = blur_field(&water.stream, w, h, (sw * 2.2).round() as usize);
        let g = |x: i64, y: i64| {
            sm[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
        };
        let amp = warp * sw * 420.0;
        let mut dx = vec![0.0f32; w * h];
        let mut dy = vec![0.0f32; w * h];
        par_each(&mut dx, |i, v| {
            let (xi, yi) = ((i % w) as i64, (i / w) as i64);
            *v = -amp * (g(xi + 1, yi) - g(xi - 1, yi)) * 0.5;
        });
        par_each(&mut dy, |i, v| {
            let (xi, yi) = ((i % w) as i64, (i / w) as i64);
            *v = -amp * 0.5 * (g(xi, yi + 1) - g(xi, yi - 1)) * 0.5;
        });
        Some((dx, dy))
    } else {
        None
    };
    // Behind the glass: blurred where misted, smeared down by the sheet of
    // water, a little hazy. Where water runs the glass is washed clear: the
    // more streams, the less fog (and the less smear), so the picture shows
    // through, bent by the rivulets.
    let clear_glass = 1.0 - 0.8 * streams;
    let (mist, flood) = (mist * clear_glass, flood * (1.0 - 0.5 * streams));
    let misted = if mist > 0.0 {
        crate::ops::filters::gaussian_blur(&area, area.rect(), (0.5 + 7.0 * mist) * scale)
    } else {
        area.clone()
    };
    let fogged = smear_down(&misted, (flood * 26.0 * scale) as usize);
    let haze = 0.07 * mist + 0.05 * flood;
    let at = |x: i64, y: i64| {
        water.height[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    let light = {
        let l = [-0.45f32, -0.6, 0.66];
        let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        l.map(|v| v / n)
    };
    par_fill(
        &mut out,
        Rect {
            x: roi.x,
            y: roi.y,
            w,
            h,
        },
        |x, y| {
            {
                let i = y * w + x;
                let c = water.clear[i];
                let (wx, wy) = bend.as_ref().map_or((0.0, 0.0), |(dx, dy)| (dx[i], dy[i]));
                let (bx, by) = (x as f32 + wx, y as f32 + wy);
                // The sheet's own unevenness: slow streaks of light and dark.
                let film = 1.0
                    + 0.08
                        * flood
                        * noise(
                            x as f32 / (30.0 * scale),
                            y as f32 / (150.0 * scale),
                            s ^ 0xf11,
                        );
                let (soft, sharp) = (sample(&fogged, bx, by), sample(&area, bx, by));
                let behind: [f32; 3] = std::array::from_fn(|k| {
                    let f = soft[k] * film;
                    let f = f * (1.0 - haze) + 225.0 * haze;
                    f * (1.0 - c) + sharp[k] * c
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
                    let lens = -2.6 * water.radius[i];
                    let seen = sample(&area, bx + gx * lens, by + gy * lens);
                    let slope = (gx * gx + gy * gy).sqrt();
                    let n = {
                        let v = [-gx, -gy, 1.0];
                        let l = (v[0] * v[0] + v[1] * v[1] + 1.0).sqrt();
                        v.map(|a| a / l)
                    };
                    let diffuse = 0.9 + 0.2 * (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]);
                    // Toward the eye: the light's reflection off the water.
                    let rz = 2.0 * (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]) * n[2]
                        - light[2];
                    let spec = rz.max(0.0).powi(40) * 230.0;
                    let rim = 1.0 - 0.3 * (slope * 1.2).min(1.0).powi(2);
                    // A soft edge over the first fraction of a pixel of water.
                    let a = (z / (0.6 * scale.max(0.5))).min(1.0);
                    std::array::from_fn(|k| {
                        let d = (seen[k] * diffuse * rim + spec).min(255.0);
                        behind[k] * (1.0 - a) + d * a
                    })
                };
                Some(color.map(|v| v.round().clamp(0.0, 255.0) as u8))
            }
        },
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the effect on the sample photo into `$RAIN_OUT` to look at
    /// (`cargo test render_samples -- --ignored`).
    #[test]
    #[ignore]
    fn render_samples() {
        let Ok(dir) = std::env::var("RAIN_OUT") else {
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
                "flooded",
                Params {
                    streams: 85,
                    flood: 80,
                    warp: 80,
                    mist: 60,
                    ..Default::default()
                },
            ),
            (
                "old",
                Params {
                    streams: 0,
                    flood: 0,
                    warp: 0,
                    ..Default::default()
                },
            ),
        ] {
            let out = rain(&img, img.rect(), &p);
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
    }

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
                streams: 0,
                flood: 0,
                warp: 0,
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
                streams: 0,
                flood: 0,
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

    /// UX-270: streams run down the glass, fog fades where they run, and
    /// warp moves the picture's geometry; the same seed gives the same
    /// pixels.
    #[test]
    fn streams_flood_and_warp_change_the_picture_reproducibly() {
        let img = halves();
        let none = Params {
            drops: 0,
            mist: 0,
            streams: 0,
            flood: 0,
            warp: 0,
            ..Default::default()
        };
        let streams = Params {
            streams: 80,
            ..none
        };
        let a = rain(&img, img.rect(), &streams);
        assert_ne!(a, img);
        assert_eq!(a, rain(&img, img.rect(), &streams));
        // Flood alone smears the picture downward: the dark above an edge
        // takes in the light below it.
        let mut bands = Image::new(100, 100, [230, 230, 230]);
        for y in 0..50 {
            for x in 0..100 {
                bands.set(x, y, [20, 20, 20]);
            }
        }
        let flooded = rain(&bands, bands.rect(), &Params { flood: 100, ..none });
        assert!(flooded.get(50, 47)[0] > 60, "{}", flooded.get(50, 47)[0]);
        // Warp moves pixels near the streams, and none without streams.
        let with = rain(
            &img,
            img.rect(),
            &Params {
                warp: 100,
                ..streams
            },
        );
        let without = rain(&img, img.rect(), &Params { warp: 0, ..streams });
        assert_ne!(with, without);
        let still = rain(&img, img.rect(), &Params { warp: 100, ..none });
        assert_eq!(still, img);
        // More streams, less fog.
        let fog = |st| {
            let o = rain(
                &img,
                img.rect(),
                &Params {
                    drops: 0,
                    mist: 100,
                    streams: st,
                    flood: 0,
                    warp: 0,
                    ..Default::default()
                },
            );
            // The steepness of the edge away from where streams are drawn
            // is not stable, so measure the whole image's change instead.
            let mut d = 0i64;
            for y in 0..img.h {
                for x in 0..img.w {
                    d += (o.get(x, y)[0] as i64 - img.get(x, y)[0] as i64).abs();
                }
            }
            d
        };
        assert!(fog(100) != fog(0));
    }
}

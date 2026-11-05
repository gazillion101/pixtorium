//! Replace sky (UX-360): the open sky of a photo (found as Select sky finds
//! it) is replaced by another picture or by a sky drawn here, with its
//! brightness matched to the old sky's, the scene tinted a little by the new
//! sky's color, and a soft horizon.

use crate::core::{Image, Mask, Rect};
use crate::ops::light_effects::fbm;
use crate::ops::oil_paint::blurred;

/// The skies that are drawn here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Sunset,
    Dusk,
    Overcast,
    Dramatic,
}

pub struct Params {
    /// `None`: a drawn sky of `style`.
    pub style: Sky,
    /// Another picture to use as the sky: scaled to cover the picture,
    /// aligned at the top.
    pub picture: Option<Image>,
    /// Clouds in a drawn sky, 0..100.
    pub clouds: u32,
    pub seed: u32,
    /// The new sky's brightness moved toward the old one's, 0..100.
    pub brightness_match: u32,
    /// The scene tinted toward the new sky's color, 0..100.
    pub tint: u32,
    /// The horizon's softness, 0..100.
    pub softness: u32,
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A drawn sky of the picture's size; its gradient runs from the top to
/// `horizon` (a row).
fn drawn(w: usize, h: usize, horizon: f32, style: Sky, clouds: u32, seed: u32) -> Vec<[f32; 3]> {
    // Top, middle and horizon colors, and the color of the clouds.
    let (top, mid, low, cloud) = match style {
        Sky::Clear => (
            [0.13, 0.38, 0.80],
            [0.30, 0.56, 0.90],
            [0.68, 0.84, 0.97],
            [1.0, 1.0, 1.0],
        ),
        Sky::Sunset => (
            [0.17, 0.20, 0.46],
            [0.84, 0.42, 0.36],
            [1.0, 0.78, 0.46],
            [1.0, 0.72, 0.58],
        ),
        Sky::Dusk => (
            [0.05, 0.07, 0.22],
            [0.28, 0.22, 0.45],
            [0.58, 0.42, 0.55],
            [0.55, 0.45, 0.62],
        ),
        Sky::Overcast => (
            [0.52, 0.56, 0.60],
            [0.66, 0.69, 0.72],
            [0.80, 0.82, 0.84],
            [0.86, 0.87, 0.88],
        ),
        Sky::Dramatic => (
            [0.10, 0.14, 0.26],
            [0.35, 0.38, 0.52],
            [0.93, 0.68, 0.44],
            [0.30, 0.31, 0.38],
        ),
    };
    let cover = clouds.min(100) as f32 / 100.0;
    let (tight, soft) = match style {
        Sky::Overcast => (0.15, 0.6),
        Sky::Dramatic => (0.3, 0.45),
        _ => (0.5, 0.3),
    };
    let scale = w.max(h) as f32 / 4.0;
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let t = (y as f32 / horizon.max(1.0)).clamp(0.0, 1.0);
        let base = if t < 0.5 {
            lerp3(top, mid, t * 2.0)
        } else {
            lerp3(mid, low, (t - 0.5) * 2.0)
        };
        for x in 0..w {
            // Clouds stretch sideways and thin toward the zenith.
            let n = fbm(seed, x as f32 / scale * 1.3, y as f32 / scale * 2.6);
            let thin = 0.6 + 0.4 * t;
            let c = smoothstep(
                1.0 - cover * thin * tight - 0.5 * (1.0 - cover),
                1.0 - cover * thin * tight + soft,
                n,
            ) * cover;
            let c = if style == Sky::Overcast {
                cover.max(0.5) * (0.5 + 0.5 * n)
            } else {
                c
            };
            out.push(lerp3(base, cloud, (c * 0.9).clamp(0.0, 1.0)));
        }
    }
    out
}

/// `pic` scaled to cover `w` x `h`, aligned at the top, as floats 0..1.
fn covering(pic: &Image, w: usize, h: usize) -> Vec<[f32; 3]> {
    let s = (w as f32 / pic.w as f32).max(h as f32 / pic.h as f32);
    let (sw, sh) = (
        ((pic.w as f32 * s).ceil() as usize).max(w),
        ((pic.h as f32 * s).ceil() as usize).max(h),
    );
    let big = if (sw, sh) == (pic.w, pic.h) {
        pic.clone()
    } else {
        crate::ops::transform::resize(pic, sw, sh)
    };
    let ox = (sw - w) / 2;
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| big.get(ox + x, y).map(|v| v as f32 / 255.0))
        .collect()
}

fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// The sky of `src` replaced inside `roi`; why there is none to replace.
pub fn replace_sky(src: &Image, roi: Rect, p: &Params) -> Result<Image, String> {
    let sky: Mask = crate::ops::develop::sky::sky_mask(src)?;
    let (w, h) = (src.w, src.h);
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    // The coverage, softened, and only inside the area.
    let mut cover: Vec<f32> = sky.data.iter().map(|v| *v as f32 / 255.0).collect();
    let sigma = p.softness.min(100) as f32 / 100.0 * (w.min(h) as f32 / 40.0);
    if sigma >= 0.6 {
        cover = blurred(&cover, w, h, sigma);
    }
    // Where the sky ends (the lowest row that is mostly sky).
    let horizon = (0..h)
        .rev()
        .find(|&y| (0..w).filter(|&x| sky.data[y * w + x] > 128).count() * 4 > w)
        .unwrap_or(h / 2) as f32;
    let new = match &p.picture {
        Some(pic) => covering(pic, w, h),
        None => drawn(w, h, horizon, p.style, p.clouds, p.seed),
    };
    // The old sky's brightness, and the new one's, over the sky.
    let (mut old_sum, mut new_sum, mut n) = (0.0f32, 0.0f32, 0.0f32);
    let mut new_avg = [0.0f32; 3];
    for i in 0..w * h {
        if cover[i] > 0.5 {
            old_sum += luma(src.px[i].map(|v| v as f32 / 255.0));
            new_sum += luma(new[i]);
            for c in 0..3 {
                new_avg[c] += new[i][c];
            }
            n += 1.0;
        }
    }
    let n = n.max(1.0);
    let (old_mean, new_mean) = (old_sum / n, new_sum / n);
    let gain = 1.0
        + ((old_mean / new_mean.max(0.02)) - 1.0) * (p.brightness_match.min(100) as f32 / 100.0);
    let gain = gain.clamp(0.4, 2.5);
    let new_avg = new_avg.map(|v| v / n);
    let tint = p.tint.min(100) as f32 / 100.0;
    let mut out = src.clone();
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let i = y * w + x;
            let old = src.px[i].map(|v| v as f32 / 255.0);
            let m = cover[i].clamp(0.0, 1.0);
            // The scene takes a little of the new sky's cast, mostly where it
            // is lit from above: the share falls with the row.
            let cast: [f32; 3] = std::array::from_fn(|c| {
                (new_avg[c] - luma(new_avg)) * tint * 0.5 * (1.0 - y as f32 / h as f32)
            });
            let ground: [f32; 3] =
                std::array::from_fn(|c| (old[c] + cast[c] * (1.0 - m)).clamp(0.0, 1.0));
            let sky_px: [f32; 3] = std::array::from_fn(|c| (new[i][c] * gain).clamp(0.0, 1.0));
            let px: [u8; 3] = std::array::from_fn(|c| {
                ((ground[c] * (1.0 - m) + sky_px[c] * m).clamp(0.0, 1.0) * 255.0).round() as u8
            });
            out.set(x, y, px);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blue sky over a dark green ground with a gentle horizon line.
    fn landscape(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let horizon = h * 6 / 10;
                let v = if y < horizon {
                    let t = y as f32 / horizon as f32;
                    [
                        (70.0 + 90.0 * t) as u8,
                        (130.0 + 80.0 * t) as u8,
                        (220.0 + 25.0 * t) as u8,
                    ]
                } else {
                    let g = 60 + ((x * 7 + y * 13) % 30) as u8;
                    [30, g, 25]
                };
                img.set(x, y, v);
            }
        }
        img
    }

    fn params(style: Sky) -> Params {
        Params {
            style,
            picture: None,
            clouds: 40,
            seed: 3,
            brightness_match: 50,
            tint: 0,
            softness: 20,
        }
    }

    fn whole(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    /// The sky is replaced and the ground is not (with no tint).
    #[test]
    fn the_sky_changes_and_the_ground_stays() {
        let img = landscape(160, 100);
        let out = replace_sky(&img, whole(&img), &params(Sky::Sunset)).unwrap();
        // The top of the picture is no longer the blue it was: sunset is
        // warmer there than the old sky.
        let (a, b) = (img.get(80, 5), out.get(80, 5));
        assert_ne!(a, b);
        assert!(
            b[0] as i32 + 20 > b[2] as i32 || b[2] < a[2],
            "{a:?} -> {b:?}"
        );
        // Well below the horizon: unchanged.
        assert_eq!(out.get(80, 95), img.get(80, 95));
        assert_eq!(out.get(10, 90), img.get(10, 90));
    }

    /// Every drawn sky is different from the others, and the same seed gives
    /// the same sky.
    #[test]
    fn the_skies_are_different_and_repeatable() {
        let img = landscape(120, 80);
        let r = whole(&img);
        let mut seen = Vec::new();
        for s in [
            Sky::Clear,
            Sky::Sunset,
            Sky::Dusk,
            Sky::Overcast,
            Sky::Dramatic,
        ] {
            let a = replace_sky(&img, r, &params(s)).unwrap();
            assert_eq!(
                a,
                replace_sky(&img, r, &params(s)).unwrap(),
                "{s:?} repeats"
            );
            assert!(!seen.contains(&a), "{s:?} is its own sky");
            seen.push(a);
        }
        let mut other = params(Sky::Clear);
        other.seed = 99;
        assert_ne!(
            replace_sky(&img, r, &other).unwrap(),
            seen[0],
            "the seed draws other clouds"
        );
    }

    /// Another picture can be the sky; it covers the sky whatever its size.
    #[test]
    fn another_picture_can_be_the_sky() {
        let img = landscape(120, 80);
        let mut p = params(Sky::Clear);
        p.picture = Some(Image::new(30, 50, [250, 20, 20]));
        p.brightness_match = 0;
        p.softness = 0;
        let out = replace_sky(&img, whole(&img), &p).unwrap();
        let px = out.get(60, 4);
        assert!(px[0] > 200 && px[2] < 80, "{px:?}");
    }

    /// Brightness matching moves the new sky toward the old one's brightness.
    #[test]
    fn brightness_match_follows_the_old_sky() {
        let img = landscape(120, 80);
        let mut p = params(Sky::Clear);
        p.picture = Some(Image::new(20, 20, [250, 250, 250]));
        p.softness = 0;
        p.brightness_match = 0;
        let bright = replace_sky(&img, whole(&img), &p).unwrap().get(60, 4);
        p.brightness_match = 100;
        let matched = replace_sky(&img, whole(&img), &p).unwrap().get(60, 4);
        assert!(matched[0] < bright[0], "{bright:?} -> {matched:?}");
    }

    /// The tint colors the ground a little, and the area limits the change.
    #[test]
    fn tint_and_area() {
        let img = landscape(120, 80);
        let mut p = params(Sky::Sunset);
        let plain = replace_sky(&img, whole(&img), &p).unwrap();
        p.tint = 100;
        let tinted = replace_sky(&img, whole(&img), &p).unwrap();
        assert_ne!(plain.get(60, 55), tinted.get(60, 55));
        let part = Rect {
            x: 0,
            y: 0,
            w: 60,
            h: 80,
        };
        let half = replace_sky(&img, part, &params(Sky::Sunset)).unwrap();
        assert_eq!(half.get(100, 4), img.get(100, 4), "outside the area");
        assert_ne!(half.get(20, 4), img.get(20, 4), "inside it");
    }

    /// A picture with no sky is refused in words, not guessed.
    #[test]
    fn no_sky_is_an_error() {
        let ground = Image::new(80, 60, [30, 90, 30]);
        let e = replace_sky(&ground, whole(&ground), &params(Sky::Clear)).unwrap_err();
        assert!(e.contains("sky"), "{e}");
    }
    /// Replace sky runs through the catalog as the panel and agents use it:
    /// a picture can be the sky (optional), a picture with no sky says so.
    #[test]
    fn it_runs_through_the_catalog() {
        use crate::engine::catalog::{self, Images};
        use serde_json::{Map, Value, json};
        let op = catalog::find("replace_sky").unwrap();
        let params = |v: Value| -> Map<String, Value> { v.as_object().unwrap().clone() };
        let img = landscape(120, 80);
        let mut images = Images::new();
        images.insert("red".into(), Image::new(20, 20, [250, 20, 20]));
        let plain =
            catalog::run(op, &params(json!({"style": "sunset"})), &img, None, &images).unwrap();
        assert_ne!(plain, img);
        let with = catalog::run(
            op,
            &params(json!({"picture": "red", "softness": 0, "brightness": 0})),
            &img,
            None,
            &images,
        )
        .unwrap();
        assert!(with.get(60, 4)[0] > 200);
        let e =
            catalog::run(op, &params(json!({"picture": "nope"})), &img, None, &images).unwrap_err();
        assert!(e.contains("no open image"), "{e}");
        let ground = Image::new(80, 60, [30, 90, 30]);
        assert!(
            catalog::run(op, &params(json!({})), &ground, None, &images)
                .unwrap_err()
                .contains("sky")
        );
        assert_eq!(catalog::schema(op)["required"], json!([]));
    }
}

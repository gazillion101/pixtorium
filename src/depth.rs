//! 16 bits per channel (L-110): a pixel layer is an 8-bit picture plus a
//! byte of fraction for every sample, so a sample is `px + lo / 256` levels,
//! kept to 1 part in 65,535 (a 16-bit file's sample splits into the two and
//! joins back to within 1). The 8-bit picture is the sample cut down to its
//! level, so everything that reads 8-bit pixels (the screen, the filters,
//! the tests) works on it unchanged, and a picture that was 8-bit has
//! fractions of 0; the fraction rides along and the operations that know it
//! keep it.

use crate::core::{Image, Rgb};

/// A 16-bit sample.
pub type Rgb16 = [u16; 3];

/// What a pixel layer holds per channel (L-110, L-120; spec/Layers.agda
/// `Bits`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bits {
    B8,
    B16,
    /// Half-float light (Image › Mode › 32 Bits/Channel, as Photoshop names
    /// it).
    B32,
}

impl Bits {
    /// The number a person reads: 8, 16 or 32.
    pub fn count(self) -> u8 {
        match self {
            Bits::B8 => 8,
            Bits::B16 => 16,
            Bits::B32 => 32,
        }
    }
}

/// The fraction byte of a sample that is exactly its level.
pub const EXACT: u8 = 0;

/// A 16-bit sample as its 8-bit level and its fraction.
pub fn split(v: u16) -> (u8, u8) {
    let x = v as f32 / 257.0;
    let px = x.floor();
    let guess = ((x - px) * 256.0).round() as i32;
    // One fraction value fewer than the 257 values within a level: pick the
    // one that joins back nearest.
    let lo = (guess - 1..=guess + 1)
        .filter(|g| (0..=255).contains(g))
        .map(|g| g as u8)
        .min_by_key(|&g| {
            (
                (join(px as u8, g) as i32 - v as i32).abs(),
                (g as i32 - guess).abs(),
            )
        })
        .unwrap_or(EXACT);
    (px as u8, lo)
}

/// A level and its fraction as a 16-bit sample.
pub fn join(px: u8, lo: u8) -> u16 {
    (level(px, lo) * 257.0).round().clamp(0.0, 65535.0) as u16
}

/// The sample in levels (0..=255, with the fraction).
#[inline]
pub fn level(px: u8, lo: u8) -> f32 {
    px as f32 + lo as f32 * (1.0 / 256.0)
}

/// A sample given in levels as its level and fraction.
#[inline]
pub fn from_level(x: f32) -> (u8, u8) {
    let x = x.clamp(0.0, 255.0);
    let px = x.floor();
    let lo = ((x - px) * 256.0).round().min(255.0) as u8;
    // The top has no room above it.
    (px as u8, if px >= 255.0 { EXACT } else { lo })
}

/// The fractions of a layer's pixels. `stamp` says which 8-bit picture they
/// belong to: when something changes the picture without them (an 8-bit
/// tool), they no longer match it and are ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deep {
    pub lo: Vec<Rgb>,
    stamp: u64,
}

/// A fast fingerprint of a picture's samples.
pub fn stamp(img: &Image) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ (img.w as u64) << 32 ^ img.h as u64;
    let bytes: &[u8] = img.px.as_flattened();
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        let v = u64::from_le_bytes(c.try_into().expect("8 bytes"));
        h = (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h ^= h >> 29;
    }
    for &b in chunks.remainder() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

impl Deep {
    /// The fractions `lo` of `img`.
    pub fn new(img: &Image, lo: Vec<Rgb>) -> Deep {
        debug_assert_eq!(lo.len(), img.px.len());
        Deep {
            lo,
            stamp: stamp(img),
        }
    }

    /// 16-bit samples that are exactly the picture's levels (an 8-bit layer
    /// made 16-bit, L-111).
    pub fn exact(img: &Image) -> Deep {
        Deep::new(img, vec![[EXACT; 3]; img.px.len()])
    }

    /// Do the fractions belong to `img`?
    pub fn matches(&self, img: &Image) -> bool {
        self.lo.len() == img.px.len() && self.stamp == stamp(img)
    }

    /// Memory held.
    pub fn bytes(&self) -> usize {
        self.lo.len() * 3
    }

    /// The picture and fractions of 16-bit samples.
    pub fn from_u16(w: usize, h: usize, v: &[Rgb16]) -> (Image, Deep) {
        let mut img = Image::new(w, h, [0; 3]);
        let mut lo = vec![[EXACT; 3]; v.len()];
        for ((p, l), s) in img.px.iter_mut().zip(&mut lo).zip(v) {
            for c in 0..3 {
                (p[c], l[c]) = split(s[c]);
            }
        }
        let deep = Deep::new(&img, lo);
        (img, deep)
    }

    /// The 16-bit samples of `img` with these fractions.
    pub fn to_u16(&self, img: &Image) -> Vec<Rgb16> {
        img.px
            .iter()
            .zip(&self.lo)
            .map(|(p, l)| [0, 1, 2].map(|c| join(p[c], l[c])))
            .collect()
    }

    /// After an 8-bit edit turned `old` into `new`: the fractions of the
    /// pixels it left alone stay, the others are exact levels.
    pub fn after_edit(&self, old: &Image, new: &Image) -> Option<Deep> {
        if !self.matches(old) || (old.w, old.h) != (new.w, new.h) {
            return None;
        }
        let lo = old
            .px
            .iter()
            .zip(&new.px)
            .zip(&self.lo)
            .map(|((o, n), l)| {
                let mut out = *l;
                for c in 0..3 {
                    if o[c] != n[c] {
                        out[c] = EXACT;
                    }
                }
                out
            })
            .collect();
        Some(Deep::new(new, lo))
    }

    /// An operation's result on the picture (`at`) and on the picture one
    /// level up (`near`, see [`neighbor`]), taken together: each sample is
    /// the point between the two results as far along as its fraction. Per
    /// channel operations from a table (levels, curves, brightness) come out
    /// exact this way; the rest keep what they leave alone; and an operation
    /// that sets itself by the picture's histogram (auto levels) gives the
    /// same two results, so it gives its 8-bit result.
    pub fn merge(&self, at: &Image, near: &Image) -> (Image, Deep) {
        let mut out = at.clone();
        let mut lo = vec![[EXACT; 3]; at.px.len()];
        for (((o, l), n), f) in out.px.iter_mut().zip(&mut lo).zip(&near.px).zip(&self.lo) {
            for c in 0..3 {
                let x = o[c] as f32 + f[c] as f32 * (1.0 / 256.0) * (n[c] as f32 - o[c] as f32);
                (o[c], l[c]) = from_level(x);
            }
        }
        let deep = Deep::new(&out, lo);
        (out, deep)
    }
}

/// The picture with every sample one level up (255 stays): an operation run
/// on it and on the picture brackets what the operation does between the
/// levels (see [`Deep::merge`]).
pub fn neighbor(img: &Image) -> Image {
    let mut out = img.clone();
    for p in &mut out.px {
        for c in p.iter_mut() {
            *c = c.saturating_add(1);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Light: floating-point layers (L-120)
// ---------------------------------------------------------------------------

/// A sample of light: half floats, linear, 1.0 the white of an ordinary
/// picture.
pub type RgbLight = [half::f16; 3];

/// Linear light to the sRGB curve, carried on above white the way the curve
/// goes on (so a highlight of 4.0 encodes above 1.0).
#[inline]
pub fn encode(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// The sRGB curve to linear light, above white too.
#[inline]
pub fn decode(e: f32) -> f32 {
    if e <= 0.04045 {
        e / 12.92
    } else {
        ((e + 0.055) / 1.055).powf(2.4)
    }
}

/// A float layer's light; `stamp` says which 8-bit picture it goes with
/// (as for [`Deep`]): an 8-bit tool that changed the picture without it
/// leaves it behind.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub px: Vec<RgbLight>,
    stamp: u64,
}

/// The 8-bit level of a sample of light (encoded, cut at white).
#[inline]
fn level_of(v: half::f16) -> u8 {
    (encode(v.to_f32().max(0.0)).min(1.0) * 255.0 + 0.5) as u8
}

impl Light {
    /// Light from samples, and the 8-bit picture that goes with it.
    pub fn from_samples(w: usize, h: usize, px: Vec<RgbLight>) -> (Image, Light) {
        let img = Image {
            w,
            h,
            px: px.iter().map(|p| p.map(level_of)).collect(),
        };
        let light = Light {
            stamp: stamp(&img),
            px,
        };
        (img, light)
    }

    /// Light that goes with `img` (moved with it, say).
    pub fn for_image(img: &Image, px: Vec<RgbLight>) -> Light {
        Light {
            px,
            stamp: stamp(img),
        }
    }

    /// The light of an 8-bit picture, exactly its levels (L-121).
    pub fn exact(img: &Image) -> Light {
        let table: [half::f16; 256] =
            std::array::from_fn(|i| half::f16::from_f32(decode(i as f32 / 255.0)));
        Light {
            px: img
                .px
                .iter()
                .map(|p| p.map(|v| table[v as usize]))
                .collect(),
            stamp: stamp(img),
        }
    }

    /// The light of a 16-bit layer (L-121).
    pub fn from_deep(img: &Image, deep: &Deep) -> Light {
        Light {
            px: deep
                .to_u16(img)
                .iter()
                .map(|p| p.map(|v| half::f16::from_f32(decode(v as f32 / 65535.0))))
                .collect(),
            stamp: stamp(img),
        }
    }

    /// As 16-bit samples, cut at white (L-121: 16 bits from light).
    pub fn to_u16(&self) -> Vec<Rgb16> {
        self.px
            .iter()
            .map(|p| p.map(|v| (encode(v.to_f32().max(0.0)).min(1.0) * 65535.0 + 0.5) as u16))
            .collect()
    }

    /// Does the light belong to `img`?
    pub fn matches(&self, img: &Image) -> bool {
        self.px.len() == img.px.len() && self.stamp == stamp(img)
    }

    /// Memory held.
    pub fn bytes(&self) -> usize {
        self.px.len() * 6
    }

    /// How much of the picture is brighter than white (0..1): what cutting
    /// it at white would lose.
    pub fn above_white(&self) -> f32 {
        if self.px.is_empty() {
            return 0.0;
        }
        let n = self
            .px
            .iter()
            .filter(|p| p.iter().any(|v| v.to_f32() > 1.0 + 1e-3))
            .count();
        n as f32 / self.px.len() as f32
    }

    /// After an 8-bit edit turned `old` into `new`: the pixels it left alone
    /// keep their light, the others are the new colors (at most white).
    pub fn after_edit(&self, old: &Image, new: &Image) -> Option<Light> {
        if !self.matches(old) || (old.w, old.h) != (new.w, new.h) {
            return None;
        }
        let table: [half::f16; 256] =
            std::array::from_fn(|i| half::f16::from_f32(decode(i as f32 / 255.0)));
        let px = old
            .px
            .iter()
            .zip(&new.px)
            .zip(&self.px)
            .map(|((o, n), l)| {
                let mut out = *l;
                for c in 0..3 {
                    if o[c] != n[c] {
                        out[c] = table[n[c] as usize];
                    }
                }
                out
            })
            .collect();
        Some(Light {
            px,
            stamp: stamp(new),
        })
    }

    /// The light changed by `f` (each sample in linear light), and the
    /// 8-bit picture that goes with it.
    pub fn map(
        &self,
        w: usize,
        h: usize,
        f: impl Fn([f32; 3]) -> [f32; 3] + Sync,
    ) -> (Image, Light) {
        let px: Vec<RgbLight> = self
            .px
            .iter()
            .map(|p| f(p.map(|v| v.to_f32())).map(half::f16::from_f32))
            .collect();
        Light::from_samples(w, h, px)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_bit_samples_are_exact() {
        for v in 0..=255u8 {
            assert_eq!(split(v as u16 * 257), (v, EXACT));
            assert_eq!(join(v, EXACT), v as u16 * 257);
        }
    }

    #[test]
    fn every_16_bit_sample_joins_back_to_within_one() {
        let mut off = 0;
        for v in 0..=65535u16 {
            let (p, l) = split(v);
            let back = join(p, l);
            assert!(
                (back as i32 - v as i32).abs() <= 1,
                "{v} -> {p},{l} -> {back}"
            );
            off += (back != v) as usize;
            // The level is the sample cut down to 8 bits.
            assert_eq!(p as u32, v as u32 / 257, "{v}");
        }
        // 256 fractions for 257 values within a level: one in 257 is off.
        assert!(off <= 65536 / 256, "{off} samples are off by one");
    }

    #[test]
    fn a_level_and_a_fraction_survive_the_float_trip() {
        for px in [0u8, 1, 127, 254, 255] {
            for lo in [0u8, 1, 128, 255] {
                if px == 255 && lo > 0 {
                    continue;
                }
                assert_eq!(from_level(level(px, lo)), (px, lo));
            }
        }
    }

    #[test]
    fn the_neighbor_is_one_level_up() {
        let img = Image::new(2, 1, [0, 254, 255]);
        assert_eq!(neighbor(&img).px, vec![[1, 255, 255]; 2]);
    }

    #[test]
    fn merging_the_identity_keeps_the_samples() {
        let v: Vec<Rgb16> = (0..4096u32)
            .map(|i| [(i * 16) as u16, (i * 7) as u16, 65535 - i as u16])
            .collect();
        let (img, d) = Deep::from_u16(64, 64, &v);
        let (out, deep) = d.merge(&img, &neighbor(&img));
        assert_eq!(out, img);
        assert_eq!(deep.to_u16(&out), d.to_u16(&img));
    }

    #[test]
    fn a_stretch_is_smooth_where_8_bits_would_band() {
        // A gradient of every 16-bit step across 40 levels, stretched 4
        // times (a strong levels move): 8 bits steps by 4 levels.
        let v: Vec<Rgb16> = (0..4096u32).map(|i| [(i * 4) as u16 + 20000; 3]).collect();
        let (img, d) = Deep::from_u16(4096, 1, &v);
        let stretch = |im: &Image| {
            let mut o = im.clone();
            for p in &mut o.px {
                for c in p.iter_mut() {
                    *c = ((*c as i32 - 78) * 4).clamp(0, 255) as u8;
                }
            }
            o
        };
        let (out, deep) = d.merge(&stretch(&img), &stretch(&neighbor(&img)));
        let samples = deep.to_u16(&out);
        let mut distinct: Vec<u16> = samples.iter().map(|s| s[0]).collect();
        distinct.dedup();
        let mut eight: Vec<u8> = stretch(&img).px.iter().map(|p| p[0]).collect();
        eight.dedup();
        assert!(
            distinct.len() > 8 * eight.len(),
            "{} vs {}",
            distinct.len(),
            eight.len()
        );
    }

    #[test]
    fn an_8_bit_edit_keeps_the_fractions_it_left_alone() {
        let (img, d) = Deep::from_u16(2, 1, &[[1000; 3], [30000; 3]]);
        let mut new = img.clone();
        new.px[1] = [9, 9, 9];
        let after = d.after_edit(&img, &new).unwrap();
        assert_eq!(after.lo[0], d.lo[0]);
        assert_eq!(after.lo[1], [EXACT; 3]);
        assert!(after.matches(&new) && !after.matches(&img));
    }

    #[test]
    fn fractions_that_no_longer_match_are_noticed() {
        let (mut img, d) = Deep::from_u16(2, 1, &[[1000; 3], [30000; 3]]);
        assert!(d.matches(&img));
        img.px[0][1] ^= 1;
        assert!(!d.matches(&img));
        assert!(d.after_edit(&img, &img).is_none());
    }

    /// L-120: an 8-bit picture made light is exact, and comes back.
    #[test]
    fn eight_bit_light_is_exact() {
        let img = Image {
            w: 256,
            h: 1,
            px: (0..=255u8).map(|v| [v, 255 - v, v / 2]).collect(),
        };
        let light = Light::exact(&img);
        let (back, l2) = Light::from_samples(256, 1, light.px.clone());
        assert_eq!(back, img);
        assert!(l2.matches(&back) && light.matches(&img));
        assert_eq!(light.above_white(), 0.0);
    }

    /// Light above white is kept, shown at white, and counted.
    #[test]
    fn light_above_white_is_kept() {
        let px = vec![[half::f16::from_f32(4.0); 3], [half::f16::from_f32(0.5); 3]];
        let (img, light) = Light::from_samples(2, 1, px);
        assert_eq!(img.px[0], [255; 3]);
        assert!((light.px[0][0].to_f32() - 4.0).abs() < 1e-3);
        assert_eq!(light.above_white(), 0.5);
        // Doubling the light: the highlight goes to 8, still shown at white.
        let (img2, l2) = light.map(2, 1, |p| p.map(|v| v * 2.0));
        assert!((l2.px[0][0].to_f32() - 8.0).abs() < 1e-2);
        assert_eq!(img2.px[0], [255; 3]);
        assert!(img2.px[1][0] > img.px[1][0]);
    }

    /// An 8-bit edit keeps the light it left alone.
    #[test]
    fn an_8_bit_edit_keeps_the_light_it_left_alone() {
        let px = vec![[half::f16::from_f32(3.0); 3], [half::f16::from_f32(0.2); 3]];
        let (img, light) = Light::from_samples(2, 1, px);
        let mut new = img.clone();
        new.px[1] = [10, 10, 10];
        let after = light.after_edit(&img, &new).unwrap();
        assert!((after.px[0][0].to_f32() - 3.0).abs() < 1e-3);
        assert!(after.px[1][0].to_f32() < 0.01);
        assert!(after.matches(&new));
    }

    /// 16 bits made light and back are within a step.
    #[test]
    fn sixteen_bits_survive_the_light() {
        let v: Vec<Rgb16> = (0..4096u32)
            .map(|i| [(i * 16) as u16, 65535 - i as u16, 32768])
            .collect();
        let (img, deep) = Deep::from_u16(64, 64, &v);
        let light = Light::from_deep(&img, &deep);
        let back = light.to_u16();
        for (a, b) in v.iter().zip(&back) {
            for c in 0..3 {
                // A half float keeps about 11 bits of mantissa.
                assert!((a[c] as i32 - b[c] as i32).abs() <= 40, "{a:?} {b:?}");
            }
        }
    }
}

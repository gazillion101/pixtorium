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
}

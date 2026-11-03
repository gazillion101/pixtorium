//! OpenEXR pictures (F-25): scene light as half-float RGB with coverage.
//! A file opens as a float layer (layers.md L-120): its light as stored, the
//! picture cut at white as the 8-bit layer; saving writes the light.

use super::{Error, Result, checked_area};
use crate::core::Mask;
use crate::depth::RgbLight;

/// An OpenEXR file starts with this number.
pub fn is_exr(b: &[u8]) -> bool {
    b.starts_with(&[0x76, 0x2f, 0x31, 0x01])
}

/// A decoded file: straight light and coverage.
pub struct Decoded {
    pub w: usize,
    pub h: usize,
    pub light: Vec<RgbLight>,
    /// `None` when the file has no alpha channel.
    pub alpha: Option<Vec<u8>>,
}

fn corrupt(what: &str) -> Error {
    Error::Corrupt(format!("OpenEXR picture: {what}"))
}

/// Reads the first RGB(A) layer of `bytes`. Never panics.
pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_inner(bytes)))
        .unwrap_or_else(|_| Err(corrupt("the file is damaged")))
}

fn decode_inner(bytes: &[u8]) -> Result<Decoded> {
    let fmt = image::ImageFormat::OpenExr;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(65_535);
    limits.max_image_height = Some(65_535);
    reader.limits(limits);
    let (w, h) = reader.into_dimensions()?;
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || checked_area(w, h).is_none() {
        return Err(Error::Unsupported(format!("{w}x{h} image is too large")));
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt);
    let mut limits = image::Limits::default();
    // 16 bytes a pixel as the reader holds it, and the copy made here.
    limits.max_alloc = Some(1 << 31);
    reader.limits(limits);
    let rgba = reader.decode()?.into_rgba32f();
    let has_alpha = file_has_alpha(bytes);
    let mut alpha = has_alpha.then(|| Vec::with_capacity(w * h));
    let mut light = Vec::with_capacity(w * h);
    for p in rgba.pixels() {
        let a = if has_alpha {
            clean(p[3]).clamp(0.0, 1.0)
        } else {
            1.0
        };
        // The file holds color multiplied by coverage.
        let k = if a > 0.0 && a < 1.0 { 1.0 / a } else { 1.0 };
        light.push([0, 1, 2].map(|c| {
            let v = if a == 0.0 { 0.0 } else { clean(p[c]) * k };
            half::f16::from_f32(v.clamp(0.0, 65_504.0))
        }));
        if let Some(al) = &mut alpha {
            al.push((a * 255.0 + 0.5) as u8);
        }
    }
    Ok(Decoded { w, h, light, alpha })
}

/// A sample without NaN and infinities (those become 0 and the largest
/// number).
fn clean(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-65_504.0, 65_504.0)
    }
}

/// Whether the file's first layer has an `A` channel.
fn file_has_alpha(bytes: &[u8]) -> bool {
    image::codecs::openexr::OpenExrDecoder::new(std::io::Cursor::new(bytes))
        .map(|d| image::ImageDecoder::original_color_type(&d) == image::ExtendedColorType::Rgba32F)
        .unwrap_or(false)
}

/// The picture as a flat 8-bit picture (the light cut at white, sRGB
/// coded), with its coverage when it has some.
pub fn decode_flat(bytes: &[u8]) -> Result<image::DynamicImage> {
    let d = decode(bytes)?;
    let (img, _) = crate::depth::Light::from_samples(d.w, d.h, d.light);
    let (w, h) = (d.w as u32, d.h as u32);
    let corrupt = || corrupt("the size");
    Ok(match d.alpha {
        Some(a) => {
            let mut raw = Vec::with_capacity(img.px.len() * 4);
            for (p, a) in img.px.iter().zip(a) {
                raw.extend_from_slice(&[p[0], p[1], p[2], a]);
            }
            image::DynamicImage::ImageRgba8(
                image::RgbaImage::from_raw(w, h, raw).ok_or_else(corrupt)?,
            )
        }
        None => {
            let raw: Vec<u8> = img.px.iter().flatten().copied().collect();
            image::DynamicImage::ImageRgb8(
                image::RgbImage::from_raw(w, h, raw).ok_or_else(corrupt)?,
            )
        }
    })
}

/// The file's picture as a one-layer stack with its light.
pub fn open_stack(bytes: &[u8]) -> Result<crate::engine::layers::Stack> {
    let d = decode(bytes)?;
    let (img, light) = crate::depth::Light::from_samples(d.w, d.h, d.light);
    let mut s = crate::engine::layers::Stack::new(img);
    if let Some(a) = d.alpha
        && let Some(al) = s.active_alpha_mut()
    {
        al.data = a;
    }
    s.layers[0].light = Some(light);
    Ok(s)
}

/// Writes light `light` (straight color, half floats) with coverage `alpha`
/// (written only when `with_alpha`), compressed without loss.
pub fn encode(
    light: &[RgbLight],
    alpha: &Mask,
    size: (usize, usize),
    with_alpha: bool,
) -> Result<Vec<u8>> {
    use exr::prelude::{Image, SpecificChannels, Vec2, WritableImage};
    let (w, h) = size;
    if light.len() != w * h || alpha.data.len() != w * h {
        return Err(Error::Unsupported(
            "OpenEXR: a picture of the wrong size".into(),
        ));
    }
    let mut out = std::io::Cursor::new(Vec::new());
    let at = |p: Vec2<usize>| p.1 * w + p.0;
    let bad = |e: exr::error::Error| Error::Unsupported(format!("OpenEXR: {e}"));
    if with_alpha {
        // The file holds color multiplied by coverage.
        let px = |p: Vec2<usize>| {
            let i = at(p);
            let a = f32::from(alpha.data[i]) / 255.0;
            let [r, g, b] = light[i].map(|v| half::f16::from_f32(v.to_f32() * a));
            (r, g, b, half::f16::from_f32(a))
        };
        Image::from_channels((w, h), SpecificChannels::rgba(px))
            .write()
            .to_buffered(&mut out)
            .map_err(bad)?;
    } else {
        let px = |p: Vec2<usize>| {
            let [r, g, b] = light[at(p)];
            (r, g, b)
        };
        Image::from_channels((w, h), SpecificChannels::rgb(px))
            .write()
            .to_buffered(&mut out)
            .map_err(bad)?;
    }
    Ok(out.into_inner())
}

/// An 8-bit picture (sRGB coded) as light, with coverage when given.
pub fn encode_flat(img: &crate::core::Image, alpha: Option<&Mask>) -> Result<Vec<u8>> {
    let light: Vec<RgbLight> = img
        .px
        .iter()
        .map(|p| p.map(|v| half::f16::from_f32(crate::depth::decode(f32::from(v) / 255.0))))
        .collect();
    let full = Mask::full(img.w, img.h);
    encode(
        &light,
        alpha.unwrap_or(&full),
        (img.w, img.h),
        alpha.is_some(),
    )
}

/// The visible result of `stack` as an OpenEXR file: its light (or the
/// picture as light), with coverage when it has some.
pub fn encode_stack(stack: &crate::engine::layers::Stack) -> Result<Vec<u8>> {
    let (light, alpha) = stack.composite_light(false);
    let with_alpha = alpha.data.iter().any(|&a| a < 255);
    encode(&light, &alpha, (stack.w, stack.h), with_alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Vec<RgbLight> {
        (0..w * h)
            .map(|i| {
                let v = i as f32 / (w * h) as f32 * 8.0;
                [v, v * 0.5, 0.25].map(half::f16::from_f32)
            })
            .collect()
    }

    /// F-25: light above white survives a round trip exactly (half floats),
    /// and the file is told by its magic number.
    #[test]
    fn light_round_trips_through_a_file() {
        let (w, h) = (16, 12);
        let light = ramp(w, h);
        let bytes = encode(&light, &Mask::full(w, h), (w, h), false).unwrap();
        assert!(is_exr(&bytes));
        let d = decode(&bytes).unwrap();
        assert_eq!((d.w, d.h), (w, h));
        assert!(d.alpha.is_none());
        assert_eq!(d.light, light);
        assert!(d.light.iter().any(|p| p[0].to_f32() > 7.0));
    }

    /// F-25: coverage is kept, color is stored multiplied by it and comes
    /// back straight.
    #[test]
    fn coverage_round_trips() {
        let (w, h) = (8, 4);
        let light: Vec<RgbLight> = vec![[2.0, 1.0, 0.5].map(half::f16::from_f32); w * h];
        let mut alpha = Mask::full(w, h);
        for x in 0..w / 2 {
            alpha.data[x] = 0;
            alpha.data[w + x] = 128;
        }
        let bytes = encode(&light, &alpha, (w, h), true).unwrap();
        let d = decode(&bytes).unwrap();
        let a = d.alpha.unwrap();
        assert_eq!((a[0], a[w], a[w * 2]), (0, 128, 255));
        // Fully covered: as written; half covered: straight again (within
        // half precision); not covered: black.
        assert_eq!(d.light[w * 2][0].to_f32(), 2.0);
        assert!(
            (d.light[w][0].to_f32() - 2.0).abs() < 0.02,
            "{:?}",
            d.light[w]
        );
        assert_eq!(d.light[0], [half::f16::ZERO; 3]);
    }

    /// F-25: a flat read is the light cut at white, sRGB coded.
    #[test]
    fn a_flat_read_is_cut_at_white() {
        let light = vec![[4.0, 0.2140, 0.0].map(half::f16::from_f32); 4];
        let bytes = encode(&light, &Mask::full(2, 2), (2, 2), false).unwrap();
        let img = decode_flat(&bytes).unwrap().to_rgb8();
        let p = img.get_pixel(0, 0);
        assert_eq!(p.0[0], 255);
        assert!((i32::from(p.0[1]) - 127).abs() <= 1, "{p:?}");
        assert_eq!(p.0[2], 0);
    }

    /// F-25: a flat 8-bit picture is written as the light it shows and reads
    /// back the same.
    #[test]
    fn a_flat_picture_round_trips() {
        let img = crate::core::Image::new(5, 3, [200, 100, 7]);
        let bytes = encode_flat(&img, None).unwrap();
        let back = decode_flat(&bytes).unwrap().to_rgb8();
        assert_eq!(back.get_pixel(4, 2).0, [200, 100, 7]);
    }

    /// F-25: damaged and cut-short files are errors, never panics.
    #[test]
    fn damaged_files_are_errors() {
        let (w, h) = (16, 12);
        let bytes = encode(&ramp(w, h), &Mask::full(w, h), (w, h), false).unwrap();
        for cut in (0..bytes.len()).step_by(3) {
            let _ = decode(&bytes[..cut]);
        }
        for at in 0..bytes.len() {
            for v in [0x00, 0xFF, 0x55] {
                let mut b = bytes.clone();
                b[at] = v;
                if let Ok(d) = decode(&b) {
                    assert_eq!(d.light.len(), d.w * d.h);
                }
            }
        }
        assert!(decode(b"").is_err());
    }
}

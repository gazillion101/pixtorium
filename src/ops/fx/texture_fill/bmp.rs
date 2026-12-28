//! Minimal reader for texture files (plain Windows BMPs: uncompressed
//! 1/4/8-bit paletted or 24-bit) and the four built-in textures.
//!
//! The built-in textures canvas, cracks, mosaic and padding are the files
//! `canvas.bmp`, `cracks.bmp`, `mosaic.bmp` and `padding.bmp` in this
//! module's `assets/`, compiled in; `scripts/make_textures.py` draws them.
//! Any other BMP can be used with [`crate::ops::fx::texture_fill::texture::Texture::Custom`]
//! after loading them with [`load_bmp`] / [`load_bmp_file`].

use crate::core::{Image, MAX_PIXELS, checked_area};

fn u16le(b: &[u8], o: usize) -> Option<u32> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?) as u32)
}
fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Decode an uncompressed BMP (with or without the 14-byte file header).
/// Returns a top-down RGB image, or `None` for anything unsupported.
pub fn load_bmp(bytes: &[u8]) -> Option<Image> {
    let (base, off_bits) = if bytes.get(0..2) == Some(b"BM") {
        (14usize, Some(u32le(bytes, 10)? as usize))
    } else {
        (0usize, None)
    };
    let hs = u32le(bytes, base)? as usize;
    if hs < 40 {
        return None;
    }
    let w = u32le(bytes, base + 4)? as i32;
    let h = u32le(bytes, base + 8)? as i32;
    let bpp = u16le(bytes, base + 14)?;
    let comp = u32le(bytes, base + 16)?;
    let clr = u32le(bytes, base + 32)? as usize;
    if comp != 0 || w <= 0 || h == 0 {
        return None;
    }
    let (w, top_down) = (w as usize, h < 0);
    let h = h.unsigned_abs() as usize;
    let area = checked_area(w, h)?;
    if area > MAX_PIXELS {
        return None;
    }
    let ncol = match bpp {
        1 | 4 | 8 => {
            if clr > 0 {
                clr.min(256)
            } else {
                1 << bpp
            }
        }
        24 => 0,
        _ => return None,
    };
    let pal_at = base + hs;
    let mut pal = Vec::with_capacity(ncol);
    for i in 0..ncol {
        let p = bytes.get(pal_at + 4 * i..pal_at + 4 * i + 3)?;
        pal.push([p[2], p[1], p[0]]);
    }
    let data = off_bits.unwrap_or(pal_at + 4 * ncol);
    let stride = (w * bpp as usize).div_ceil(32) * 4;
    let mut img = Image::new(w, h, [0; 3]);
    for row in 0..h {
        let src = bytes.get(data + stride * row..data + stride * (row + 1))?;
        let y = if top_down { row } else { h - 1 - row };
        for x in 0..w {
            let px = match bpp {
                24 => [src[3 * x + 2], src[3 * x + 1], src[3 * x]],
                8 => *pal.get(src[x] as usize)?,
                4 => *pal.get(((src[x / 2] >> (4 - 4 * (x % 2))) & 15) as usize)?,
                _ => *pal.get(((src[x / 8] >> (7 - x % 8)) & 1) as usize)?,
            };
            img.set(x, y, px);
        }
    }
    Some(img)
}

/// Read and decode a BMP file.
pub fn load_bmp_file(path: &std::path::Path) -> Option<Image> {
    load_bmp(&std::fs::read(path).ok()?)
}

/// The four built-in textures ("CANVAS", "CRACKS", "MOSAIC", "PADDING").
pub fn builtin(name: BuiltinTexture) -> Image {
    let bytes: &[u8] = match name {
        BuiltinTexture::Canvas => include_bytes!("assets/canvas.bmp"),
        BuiltinTexture::Cracks => include_bytes!("assets/cracks.bmp"),
        BuiltinTexture::Mosaic => include_bytes!("assets/mosaic.bmp"),
        BuiltinTexture::Padding => include_bytes!("assets/padding.bmp"),
    };
    load_bmp(bytes).expect("built-in texture decodes")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinTexture {
    Canvas,
    Cracks,
    Mosaic,
    Padding,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_decode() {
        let c = builtin(BuiltinTexture::Canvas);
        assert_eq!((c.w, c.h), (20, 20));
        // Gray, and using the whole range.
        let v: Vec<u8> = (0..20)
            .flat_map(|y| (0..20).map(move |x| (x, y)))
            .map(|(x, y)| {
                let p = c.get(x, y);
                assert_eq!((p[0], p[1]), (p[1], p[2]));
                p[0]
            })
            .collect();
        assert_eq!(v.iter().min(), Some(&0));
        assert_eq!(v.iter().max(), Some(&255));
        assert_eq!(
            (
                builtin(BuiltinTexture::Cracks).w,
                builtin(BuiltinTexture::Cracks).h
            ),
            (27, 33)
        );
        assert_eq!(builtin(BuiltinTexture::Mosaic).w, 8);
        let p = builtin(BuiltinTexture::Padding);
        assert_eq!((p.w, p.h), (50, 37));
    }

    #[test]
    fn rejects_garbage() {
        assert!(load_bmp(b"BM").is_none());
        assert!(load_bmp(&[0u8; 100]).is_none());
    }
}

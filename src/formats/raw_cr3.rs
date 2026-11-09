//! Canon CR3 (F-6g, F-6h): an ISO file whose sensor data `raw_crx` reads. A
//! file whose sensor data it refuses still has the camera's own JPEG of the
//! shot (the full-size one on the newer bodies, a smaller preview and a
//! thumbnail on every one), so the picture opens from that, at 8 bits as the
//! camera processed it, and the open says so.

use super::{Error, Result};
use crate::core::Image;

/// A CR3: an ISO file of the brand `crx `.
pub fn is_cr3(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && &bytes[8..12] == b"crx "
}

/// The size a JPEG stream starting at `at` says it has, when its header is in
/// order up to the frame.
fn jpeg_size(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let mut i = at + 2;
    loop {
        if *bytes.get(i)? != 0xFF {
            return None;
        }
        let marker = *bytes.get(i + 1)?;
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let h = u16::from_be_bytes([*bytes.get(i + 5)?, *bytes.get(i + 6)?]) as usize;
            let w = u16::from_be_bytes([*bytes.get(i + 7)?, *bytes.get(i + 8)?]) as usize;
            return (w > 0 && h > 0).then_some((w, h));
        }
        // A start of scan before any frame, or a marker with no length.
        if marker == 0xDA || marker == 0xD9 || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            return None;
        }
        let len = u16::from_be_bytes([*bytes.get(i + 2)?, *bytes.get(i + 3)?]) as usize;
        i += 2 + len;
    }
}

/// The biggest JPEG in the file: where it starts and its size.
fn biggest_jpeg(bytes: &[u8]) -> Option<(usize, (usize, usize))> {
    let mut best: Option<(usize, (usize, usize))> = None;
    let mut from = 0;
    while let Some(k) = bytes[from..]
        .windows(3)
        .position(|w| w == [0xFF, 0xD8, 0xFF])
    {
        let at = from + k;
        if let Some(size) = jpeg_size(bytes, at)
            && best.is_none_or(|(_, b)| size.0 * size.1 > b.0 * b.1)
        {
            best = Some((at, size));
        }
        from = at + 3;
    }
    best
}

/// The bytes of the camera's biggest JPEG, from its start to the end of the
/// file (a decoder stops at the end of the picture).
pub fn biggest_jpeg_bytes(bytes: &[u8]) -> Option<&[u8]> {
    biggest_jpeg(bytes).map(|(at, _)| &bytes[at..])
}

/// The size of the camera's own JPEG in a CR3, when it has one.
pub fn embedded_size(bytes: &[u8]) -> Option<(usize, usize)> {
    biggest_jpeg(bytes).map(|(_, s)| s)
}

/// The picture of a CR3: the developed sensor data (F-6h), else the camera's
/// own JPEG (F-6g); `None` for a file that is not a CR3 or has neither.
pub fn decode_cr3(bytes: &[u8]) -> Option<Result<Image>> {
    if !is_cr3(bytes) {
        return None;
    }
    if let Ok(raw) = super::raw_crx::read_cr3(bytes) {
        return Some(Ok(super::raw::develop(&raw)));
    }
    embedded_size(bytes)?;
    Some(decode_jpeg(bytes))
}

/// The picture from the camera's own JPEG.
fn decode_jpeg(bytes: &[u8]) -> Result<Image> {
    let (at, _) = biggest_jpeg(bytes)
        .ok_or_else(|| Error::Unsupported("this Canon CR3 file has no JPEG in it".into()))?;
    super::load_bytes(&bytes[at..], Some(super::Format::Jpeg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::{Export, Format};

    fn jpeg(w: usize, h: usize, rgb: [u8; 3]) -> Vec<u8> {
        let mut e = Export::PRESETS[0].1;
        e.format = Format::Jpeg;
        e.long_side = 0;
        crate::formats::export(
            &crate::engine::layers::Stack::new(Image::new(w, h, rgb)),
            &e,
        )
        .unwrap()
    }

    /// F-6g: a CR3 opens from its biggest JPEG (not the thumbnail, not noise
    /// that looks like a marker), and one with no JPEG is refused.
    #[test]
    fn a_cr3_opens_from_its_biggest_jpeg() {
        let mut f = vec![0, 0, 0, 0x18];
        f.extend_from_slice(b"ftypcrx \0\0\0\0crx isom");
        f.extend_from_slice(&jpeg(16, 12, [10, 10, 10]));
        f.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0x00, 1, 2, 3]);
        f.extend_from_slice(&jpeg(64, 48, [200, 40, 40]));
        f.extend_from_slice(&[0; 40]);
        assert!(is_cr3(&f));
        assert_eq!(embedded_size(&f), Some((64, 48)));
        let img = decode_cr3(&f).unwrap().unwrap();
        assert_eq!((img.w, img.h), (64, 48));
        let p = img.get(30, 20);
        assert!(p[0] > 150 && p[1] < 90, "{p:?}");
        let mut bare = vec![0, 0, 0, 0x18];
        bare.extend_from_slice(b"ftypcrx \0\0\0\0crx isom");
        assert!(decode_cr3(&bare).is_none());
    }

    /// A real file (set PIXTORIUM_CR3 to one): its full-size JPEG opens.
    #[test]
    #[ignore = "needs a real CR3: PIXTORIUM_CR3=file"]
    fn a_real_cr3_opens() {
        let path = std::env::var("PIXTORIUM_CR3").expect("PIXTORIUM_CR3");
        let bytes = std::fs::read(path).unwrap();
        let img = decode_cr3(&bytes).unwrap().unwrap();
        assert!(img.w >= 1620, "{} x {}", img.w, img.h);
    }
}

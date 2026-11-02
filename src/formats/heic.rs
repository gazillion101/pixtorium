//! HEIC / HEIF pictures, what iPhones and many other phones take (F-14).
//!
//! The container and the HEVC picture inside are read by zune-heic, a
//! pure-Rust decoder (no C library; MIT, Apache-2.0 or Zlib), which handles
//! the tiled grids phones write, rotation and mirroring, a crop, a
//! transparency plane and a grayscale picture. The embedded color profile
//! (a phone's Display P3) is converted to sRGB like other formats' are.
//!
//! HEVC is covered by patent pools; the code here is free, but shipping a
//! release that decodes it is a licensing decision for the owner.

use super::{Error, Result, checked_area, icc};
use image::DynamicImage;
use zune_heic::HeifDecoder;
use zune_heic::zune_core::bytestream::ZCursor;
use zune_heic::zune_core::colorspace::ColorSpace;
use zune_heic::zune_core::options::DecoderOptions;

/// The brands of a file that holds HEVC pictures.
const BRANDS: &[&[u8; 4]] = &[
    b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"hevm", b"hevs",
];

/// Is this an ISO file whose brands say it holds HEIC pictures (the major
/// brand, or any compatible one: a phone writes `heic` first, other tools
/// `mif1` with `heic` among the compatible brands)? AVIF has its own brands.
pub fn is_heic(b: &[u8]) -> bool {
    if b.len() < 16 || &b[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let end = size.clamp(16, 4096).min(b.len());
    // Major brand at 8, minor version at 12, compatible brands from 16.
    let mut brands = vec![&b[8..12]];
    brands.extend(b[16..end].chunks_exact(4));
    brands.iter().any(|x| BRANDS.iter().any(|y| &y[..] == *x))
}

/// A HEIC picture with more than 8 bits per color.
const DEEP: &str = "HEIC pictures with more than 8 bits per color (the HDR modes of some cameras) can't be opened yet. Export a JPEG or TIFF from the camera's own software, or turn its HDR HEIF mode off, then open that.";

/// Opens a HEIC picture, with its transparency if it has any. The decoder
/// still has unfinished corners (it stops with a panic on, for example, a
/// picture coded with inter prediction, which a still never is, or on some
/// damaged data): that is caught here and said as an error, never a crash.
/// (In the browser a panic cannot be caught and stops the page's program.)
pub fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_inner(bytes))).unwrap_or_else(
        |_| {
            Err(Error::Corrupt(
                "HEIC picture: the file is damaged or uses a coding the decoder cannot read".into(),
            ))
        },
    )
}

/// The picture's embedded color profile, from its headers alone.
pub fn profile(bytes: &[u8]) -> Option<Vec<u8>> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut dec = HeifDecoder::new(ZCursor::new(bytes));
        dec.decode_headers().ok()?;
        dec.icc_data().map(|p| p.to_vec())
    }))
    .ok()
    .flatten()
}

/// The URN of Apple's HDR gain map, an auxiliary image of the photo.
const APPLE_GAIN_MAP: &str = "urn:com:apple:photo:2020:aux:hdrgainmap";

/// The gain map of an HDR photo and what its values mean (F-20): Apple's
/// auxiliary image with the headroom of the EXIF maker note, or the second
/// input of an ISO 21496-1 `tmap` item with its metadata. `None` when the
/// file has none, it cannot be read (damaged, more than 8 bits, several
/// channels) or the headroom is missing: the picture then opens as SDR.
/// Never panics (a decoder panic is caught here).
pub fn gain_map(bytes: &[u8]) -> Option<(crate::core::Image, super::gainmap::Recipe)> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gain_map_inner(bytes)))
        .ok()
        .flatten()
}

fn gain_map_inner(bytes: &[u8]) -> Option<(crate::core::Image, super::gainmap::Recipe)> {
    use super::gainmap::{Recipe, apple_headroom, iso_recipe};
    let options = DecoderOptions::default()
        .set_max_width(32_768)
        .set_max_height(32_768);
    let mut dec = HeifDecoder::new_with_options(ZCursor::new(bytes), options);
    dec.decode_headers().ok()?;
    let (plane, recipe) = if let Ok(Some(p)) = dec.aux_plane(&[APPLE_GAIN_MAP]) {
        let headroom = dec.exif_data().and_then(|e| apple_headroom(e))?;
        (p, Recipe::Apple { headroom })
    } else {
        let (payload, inputs) = dec.derived_item(b"tmap")?;
        let recipe = iso_recipe(&payload)?;
        // The base image, then the gain map.
        let [_, gain] = inputs[..] else {
            return None;
        };
        (dec.item_plane(gain).ok().flatten()?, recipe)
    };
    if plane.width == 0 || plane.height == 0 || checked_area(plane.width, plane.height).is_none() {
        return None;
    }
    let px: Vec<[u8; 3]> = plane.luma.iter().map(|&v| [v, v, v]).collect();
    (px.len() == plane.width * plane.height).then_some((
        crate::core::Image {
            w: plane.width,
            h: plane.height,
            px,
        },
        recipe,
    ))
}

fn decode_inner(bytes: &[u8]) -> Result<DynamicImage> {
    let bad = |what: &str, e: &dyn std::fmt::Debug| {
        Error::Corrupt(format!("HEIC picture: {what} ({e:?})"))
    };
    let options = DecoderOptions::default()
        .set_max_width(32_768)
        .set_max_height(32_768);
    let mut dec = HeifDecoder::new_with_options(ZCursor::new(bytes), options);
    dec.decode_headers().map_err(|e| bad("the headers", &e))?;
    let (w, h) = match (dec.width(), dec.height()) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (w, h),
        _ => return Err(Error::Corrupt("HEIC picture: no size".into())),
    };
    if checked_area(w, h).is_none() {
        return Err(Error::Unsupported(format!("{w}x{h} image is too large")));
    }
    let pixels = dec.decode().map_err(|e| {
        // Some cameras (HDR modes) write 10-bit pictures; the decoder reads
        // 8-bit ones. Say that, not "damaged".
        if format!("{e:?}").contains("bit_depth") {
            Error::NotYet(DEEP)
        } else {
            bad("the picture", &e)
        }
    })?;
    let space = dec.colorspace().unwrap_or(ColorSpace::RGB);
    let short = || Error::Corrupt("HEIC picture: the pixels are fewer than its size".into());
    let img = match space {
        ColorSpace::RGB => DynamicImage::ImageRgb8(
            image::RgbImage::from_raw(w as u32, h as u32, pixels).ok_or_else(short)?,
        ),
        ColorSpace::RGBA => DynamicImage::ImageRgba8(
            image::RgbaImage::from_raw(w as u32, h as u32, pixels).ok_or_else(short)?,
        ),
        ColorSpace::Luma => DynamicImage::ImageLuma8(
            image::GrayImage::from_raw(w as u32, h as u32, pixels).ok_or_else(short)?,
        ),
        ColorSpace::LumaA => DynamicImage::ImageLumaA8(
            image::GrayAlphaImage::from_raw(w as u32, h as u32, pixels).ok_or_else(short)?,
        ),
        other => {
            return Err(Error::Unsupported(format!(
                "a HEIC picture in the {other:?} color layout"
            )));
        }
    };
    // A phone's Display P3 (or other) profile is converted to sRGB unless
    // the picture keeps it (F-4).
    let to_srgb = dec
        .icc_data()
        .filter(|_| icc::converts())
        .and_then(|p| icc::ToSrgb::from_profile(p));
    Ok(match to_srgb {
        Some(t) => t.apply(img),
        None => img,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCKS: &[u8] = include_bytes!("../../tests/data/blocks.heic");
    const ALPHA: &[u8] = include_bytes!("../../tests/data/alpha.heic");
    /// The same colors as BLOCKS, tagged as Display P3 (what an iPhone writes).
    const P3: &[u8] = include_bytes!("../../tests/data/blocks-p3.heic");

    fn near(a: [u8; 3], b: [u8; 3], tol: u8) -> bool {
        a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= tol)
    }

    /// F-14: a HEIC file is recognized by its brands, and AVIF, JPEG and
    /// short or odd data are not.
    #[test]
    fn heic_is_recognized_by_its_brands() {
        assert!(is_heic(BLOCKS) && is_heic(ALPHA));
        // The major brand mif1 with heic among the compatible ones.
        let mut b = b"\0\0\0\x18ftypmif1\0\0\0\0mif1heic".to_vec();
        assert!(is_heic(&b));
        b[20..24].copy_from_slice(b"avif");
        assert!(!is_heic(&b), "AVIF is not HEIC");
        assert!(!is_heic(
            b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0"
        ));
        assert!(!is_heic(b"ftyp"));
        assert!(!is_heic(&[]));
        // A size field that lies is bounded by the data.
        assert!(!is_heic(b"\xFF\xFF\xFF\xFFftypqt  \0\0\0\0qt  qt  qt  "));
    }

    /// The picture comes out at its size with its colors (the HEVC coding
    /// is lossy, so within a few levels).
    #[test]
    fn a_heic_picture_opens_with_its_colors() {
        let img = decode(BLOCKS).unwrap().to_rgb8();
        assert_eq!((img.width(), img.height()), (64, 48));
        let px = |x, y| {
            let p = img.get_pixel(x, y);
            [p[0], p[1], p[2]]
        };
        assert!(near(px(16, 12), [220, 30, 30], 12), "{:?}", px(16, 12));
        assert!(near(px(48, 12), [30, 200, 30], 12), "{:?}", px(48, 12));
        assert!(near(px(16, 36), [30, 30, 220], 12), "{:?}", px(16, 36));
        assert!(near(px(48, 36), [128, 128, 128], 12), "{:?}", px(48, 36));
    }

    /// F-4 through HEIC: a Display P3 profile in the file is converted to
    /// sRGB, the way the program converts it for other formats: the picture
    /// comes out as the profile's own conversion of the stored colors (more
    /// saturated numbers than the same colors untagged), grays stay gray.
    #[test]
    fn a_display_p3_heic_is_converted_to_srgb() {
        let mut dec = HeifDecoder::new(ZCursor::new(P3));
        dec.decode_headers().unwrap();
        let profile = dec
            .icc_data()
            .expect("the file carries its profile")
            .clone();
        let to_srgb = icc::ToSrgb::from_profile(&profile).expect("a matrix profile");
        let tagged = decode(P3).unwrap().to_rgb8();
        let plain = decode(BLOCKS).unwrap().to_rgb8();
        let px = |i: &image::RgbImage, x, y| {
            let p = i.get_pixel(x, y);
            [p[0], p[1], p[2]]
        };
        // The red block: the profile's conversion of the stored value (the
        // untagged decode of the same file is the stored value, within the
        // coding's loss), and clearly not that value itself.
        let stored = px(&plain, 16, 12);
        let want = to_srgb.pixel(stored);
        assert!(
            near(px(&tagged, 16, 12), want, 14),
            "{:?} vs {:?}",
            px(&tagged, 16, 12),
            want
        );
        assert!(
            !near(px(&tagged, 16, 12), stored, 6),
            "converted, not left as stored"
        );
        // Gray stays gray.
        assert!(
            near(px(&tagged, 48, 36), [128, 128, 128], 14),
            "{:?}",
            px(&tagged, 48, 36)
        );
    }

    /// A 10-bit HEIC (some cameras' HDR mode) says what it is, not "damaged"
    /// (macOS's own decoder reads it, so there it opens).
    #[test]
    fn a_ten_bit_heic_says_it_cannot_be_opened_yet() {
        let r = decode(include_bytes!("../../tests/data/deep.heic"));
        if cfg!(target_os = "macos") {
            assert!(r.is_ok(), "the system's decoder reads 10-bit files");
            return;
        }
        let e = r.map(|_| ()).unwrap_err();
        let e = e.to_string();
        assert!(
            e.starts_with("HEIC pictures with more than 8 bits per color"),
            "{e}"
        );
        assert!(e.contains(crate::formats::NOT_YET), "{e}");
    }

    /// A picture with transparency keeps it.
    #[test]
    fn a_heic_picture_keeps_its_transparency() {
        let img = decode(ALPHA).unwrap();
        assert!(img.color().has_alpha());
        let a = img.to_rgba8();
        assert_eq!((a.width(), a.height()), (40, 30));
        assert!(a.get_pixel(5, 15)[3] > 240, "opaque on the left");
        assert!(a.get_pixel(35, 15)[3] < 16, "clear on the right");
        assert!(near(
            [
                a.get_pixel(5, 15)[0],
                a.get_pixel(5, 15)[1],
                a.get_pixel(5, 15)[2]
            ],
            [20, 200, 40],
            14
        ));
    }

    /// Through the program's own loaders (what Open and drops use), with the
    /// transparency as a mask.
    #[test]
    fn the_loaders_open_heic() {
        let img = crate::formats::load_bytes(BLOCKS, None).unwrap();
        assert_eq!((img.w, img.h), (64, 48));
        let (img, mask) = crate::formats::load_bytes_rgba(ALPHA, None).unwrap();
        assert_eq!((img.w, img.h), (40, 30));
        let m = mask.expect("a transparency mask");
        assert!(m.data[15 * 40 + 5] > 240 && m.data[15 * 40 + 35] < 16);
    }

    /// A damaged picture that once hung the decoder for good (a worker
    /// thread panicked and the others waited for it forever): it must come
    /// back as an error, quickly. Run on a thread so a regression fails the
    /// test instead of hanging the suite.
    #[test]
    fn a_picture_that_panics_a_decoder_thread_is_an_error_not_a_hang() {
        let mut b = ALPHA.to_vec();
        for (at, old, new) in [(857, 125, 117), (862, 239, 255), (721, 12, 255)] {
            assert_eq!(b[at], old, "the fixture changed");
            b[at] = new;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(decode(&b).is_err());
        });
        let r = rx
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("the decoder hung on a damaged picture");
        assert!(r, "a damaged picture is an error");
    }

    /// Every cut of a file and thousands of damaged ones are errors or
    /// pictures, never a panic or a hang.
    #[test]
    fn damaged_heic_files_never_panic() {
        for f in [BLOCKS, ALPHA] {
            for n in 0..f.len() {
                let _ = std::panic::catch_unwind(|| decode(&f[..n]))
                    .expect("a cut file must not panic");
            }
        }
        let mut state = 0x9E3779B97F4A7C15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for f in [BLOCKS, ALPHA] {
            for _ in 0..1500 {
                let mut b = f.to_vec();
                for _ in 0..1 + next() % 4 {
                    let at = (next() as usize) % b.len();
                    b[at] = match next() % 3 {
                        0 => b[at] ^ (1 << (next() % 8)),
                        1 => 0xFF,
                        _ => (next() & 0xFF) as u8,
                    };
                }
                let r = std::panic::catch_unwind(|| decode(&b));
                assert!(r.is_ok(), "a damaged file panicked the decoder");
            }
        }
    }
}

#[cfg(test)]
mod gain_map_tests {
    use super::*;
    use crate::formats::gainmap::{Recipe, apple_headroom};

    /// Built by `scripts/make_hdr_heic.py` from the pictures of `blocks.heic`
    /// (64x48) and a 32x24 gain map that is 0 on its left half and 255 on its
    /// right: Apple's auxiliary image with the maker note's headroom, and an
    /// ISO 21496-1 `tmap` item.
    const APPLE: &[u8] = include_bytes!("../../tests/data/hdr-apple.heic");
    const TMAP: &[u8] = include_bytes!("../../tests/data/hdr-tmap.heic");
    const BLOCKS: &[u8] = include_bytes!("../../tests/data/blocks.heic");
    const ALPHA: &[u8] = include_bytes!("../../tests/data/alpha.heic");

    /// F-22: Apple's gain map is the auxiliary image of its URN, read at its
    /// own size, and the headroom is the maker note's.
    #[test]
    fn apple_gain_map_is_read_from_the_auxiliary_image() {
        let (map, recipe) = gain_map(APPLE).expect("a gain map");
        assert_eq!((map.w, map.h), (32, 24));
        assert_eq!(map.px[0], [0, 0, 0], "left half");
        assert_eq!(map.px[31], [255, 255, 255], "right half");
        let mut dec = HeifDecoder::new(ZCursor::new(APPLE));
        dec.decode_headers().unwrap();
        let want = apple_headroom(dec.exif_data().unwrap()).unwrap();
        assert!((want - 4.883).abs() < 0.01, "{want}");
        assert_eq!(recipe, Recipe::Apple { headroom: want });
        // The base opens as before.
        assert_eq!(decode(APPLE).unwrap().to_rgb8().dimensions(), (64, 48));
    }

    /// F-22: an ISO 21496-1 `tmap` item gives the gain map (its second
    /// input) and the metadata.
    #[test]
    fn iso_gain_map_is_read_from_the_tone_map_item() {
        let (map, recipe) = gain_map(TMAP).expect("a gain map");
        assert_eq!((map.w, map.h), (32, 24));
        assert_eq!(map.px[31], [255, 255, 255]);
        let Recipe::Adobe {
            min,
            max,
            gamma,
            offset_sdr,
            offset_hdr,
        } = recipe
        else {
            panic!("{recipe:?}");
        };
        assert_eq!((min[0], max[0], gamma[0]), (0.0, 2.0, 1.0));
        assert_eq!((offset_sdr[0], offset_hdr[0]), (1.0 / 64.0, 1.0 / 64.0));
    }

    /// F-22: a HEIC without a gain map has none; an alpha plane is not one.
    #[test]
    fn a_heic_without_a_gain_map_has_none() {
        assert!(gain_map(BLOCKS).is_none());
        assert!(gain_map(ALPHA).is_none());
        assert!(gain_map(b"").is_none());
    }

    /// F-22: an Apple gain map without the maker note's headroom is not
    /// used (the HDR amount is unknown), and nothing panics.
    #[test]
    fn apple_gain_map_without_headroom_is_not_used() {
        let mut b = APPLE.to_vec();
        let at = b.windows(10).position(|w| w == b"Apple iOS\0").unwrap();
        b[at] = b'X';
        assert!(gain_map(&b).is_none());
    }

    /// F-22: damaged gain maps (cut short, bytes changed) and files cut
    /// anywhere never panic; the gain map is either read or absent.
    #[test]
    fn damaged_gain_maps_never_panic() {
        for file in [APPLE, TMAP] {
            // The gain map's picture is in the mdat after the base's 277 bytes.
            let mdat = file.windows(4).position(|w| w == b"mdat").unwrap() + 4;
            let gm = mdat + 277;
            for cut in (0..file.len()).step_by(7) {
                let _ = gain_map(&file[..cut]);
            }
            for at in gm..gm + 60 {
                for v in [0x00, 0xFF, 0x55] {
                    let mut b = file.to_vec();
                    b[at] = v;
                    if let Some((m, _)) = gain_map(&b) {
                        assert_eq!(m.px.len(), m.w * m.h);
                    }
                }
            }
        }
    }
}

//! F-19, F-20, F-21: HDR photos with a gain map. A phone's HDR photo is an
//! ordinary picture (the "SDR base") plus a gain map, a second small
//! picture that tells an HDR screen how much brighter to show each part.
//! A gain-map JPEG opens as a float layer holding its HDR light (F-20); a
//! file whose gain map is not read says so, and a saved file never claims a
//! gain map it does not have; a picture with light is saved as an Ultra HDR
//! JPEG (F-21).
//!
//! Recognized: Ultra HDR and Adobe gain-map JPEGs (`hdrgm` XMP), Apple's
//! (`HDRGainMap` XMP, `urn:com:apple:photo:2020:aux:hdrgainmap`), ISO
//! 21496-1 in JPEG (`urn:iso:std:iso:ts:21496:-1` APP2), each with the gain
//! map as a second picture after the first (MPF); and HEIC or AVIF files
//! whose gain map is a `tmap` item (ISO 21496-1) or an Apple auxiliary
//! gain-map image. A HEIC with either opens with its light too (F-22); an
//! AVIF does not open yet.

/// Where `needle` is in `hay`, if it is.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Whether `bytes` is a photo with an HDR gain map, and if so the kind of
/// file, for a note ("JPEG", "HEIC", "AVIF").
pub fn detect(bytes: &[u8]) -> Option<&'static str> {
    const MARKS: [&[u8]; 4] = [
        b"hdrgm:",
        b"HDRGainMap",
        b"urn:com:apple:photo:2020:aux:hdrgainmap",
        b"urn:iso:std:iso:ts:21496:-1",
    ];
    let marked = || MARKS.iter().any(|m| find(bytes, m).is_some());
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        // A second picture inside (the gain map), and a description of it.
        let second = find(&bytes[3..], &[0xFF, 0xD8, 0xFF]).is_some();
        return (second && marked()).then_some("JPEG");
    }
    if bytes.len() > 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        let kind = if brand == b"avif" || brand == b"avis" {
            "AVIF"
        } else {
            "HEIC"
        };
        // The item that maps the base to HDR, or an auxiliary gain map.
        let tone_map_item = find(bytes, b"infe").is_some() && find(bytes, b"tmap").is_some();
        return (tone_map_item || marked()).then_some(kind);
    }
    None
}

/// The XMP packet without anything that describes a gain map: the `hdrgm`
/// properties, the container directory that lists the gain map as a second
/// picture, and Apple's gain-map properties. What else it says is kept.
pub fn strip_xmp(xmp: &[u8]) -> Vec<u8> {
    let mut s = String::from_utf8_lossy(xmp).into_owned();
    // Elements, with their content.
    for prefix in [
        "hdrgm:",
        "HDRGainMap:",
        "GContainer:Directory",
        "Container:Directory",
    ] {
        loop {
            let Some(a) = s.find(&format!("<{prefix}")) else {
                break;
            };
            // The element's own name, up to a space, '>' or '/'.
            let name_end = s[a + 1..]
                .find([' ', '>', '/', '\n', '\t', '\r'])
                .map_or(s.len(), |k| a + 1 + k);
            let name = s[a + 1..name_end].to_string();
            let open_end = match s[a..].find('>') {
                Some(k) => a + k + 1,
                None => break,
            };
            let end = if s[..open_end].ends_with("/>") {
                open_end
            } else {
                let close = format!("</{name}>");
                match s[open_end..].find(&close) {
                    Some(k) => open_end + k + close.len(),
                    None => break,
                }
            };
            s.replace_range(a..end, "");
        }
    }
    // Attributes: hdrgm:Version="1.0" and the like, and the namespaces.
    for prefix in [
        " hdrgm:",
        " xmlns:hdrgm=",
        " HDRGainMap:",
        " xmlns:HDRGainMap=",
    ] {
        while let Some(a) = s.find(prefix) {
            let Some(q) = s[a..].find(['"', '\'']).map(|k| a + k) else {
                break;
            };
            let quote = s.as_bytes()[q] as char;
            let Some(e) = s[q + 1..].find(quote).map(|k| q + 1 + k) else {
                break;
            };
            s.replace_range(a..e + 1, "");
        }
    }
    // Apple names the gain map's own kind in the base's packet sometimes.
    s = s.replace(
        "<apdi:AuxiliaryImageType>urn:com:apple:photo:2020:aux:hdrgainmap</apdi:AuxiliaryImageType>",
        "",
    );
    s.into_bytes()
}

// ---------------------------------------------------------------------------
// Reading the gain map (F-20, #519)
// ---------------------------------------------------------------------------

/// How a gain map turns the base into HDR (Ultra HDR / Adobe `hdrgm`, per
/// channel; values as the format gives them, log2 where it says so), or
/// Apple's headroom.
#[derive(Clone, Debug, PartialEq)]
pub enum Recipe {
    Adobe {
        min: [f32; 3],
        max: [f32; 3],
        gamma: [f32; 3],
        offset_sdr: [f32; 3],
        offset_hdr: [f32; 3],
    },
    /// Apple: HDR = SDR × (1 + (headroom − 1) × gain), the gain map's
    /// values raised to 2.2 (what Apple's own decoder does).
    Apple { headroom: f32 },
}

/// The second picture in a JPEG: what follows the end of the first one
/// (its segments walked, then its scan, which holds no FF D9 but at its
/// end).
pub fn second_jpeg(bytes: &[u8]) -> Option<&[u8]> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    // Segments up to the first scan.
    loop {
        if bytes.get(i)? != &0xFF {
            return None;
        }
        let m = *bytes.get(i + 1)?;
        if m == 0xD8 || (0xD0..=0xD7).contains(&m) || m == 0x01 {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([*bytes.get(i + 2)?, *bytes.get(i + 3)?]) as usize;
        i += 2 + len;
        if m == 0xDA {
            break;
        }
    }
    // The scan (and any further scans and segments) up to the end mark.
    while i + 1 < bytes.len() {
        if bytes[i] == 0xFF && bytes[i + 1] == 0xD9 {
            let rest = &bytes[i + 2..];
            let at = find(rest, &[0xFF, 0xD8, 0xFF])?;
            return Some(&rest[at..]);
        }
        i += 1;
    }
    None
}

/// A property of the XMP packet as a number, or three for the channels: an
/// attribute (`hdrgm:Gamma="1"`), an element (`<hdrgm:Gamma>1</...>`), or a
/// sequence of three in one.
fn xmp_values(xmp: &str, name: &str) -> Option<[f32; 3]> {
    let attr = format!("{name}=\"");
    if let Some(a) = xmp.find(&attr) {
        let rest = &xmp[a + attr.len()..];
        let v: f32 = rest[..rest.find('"')?].trim().parse().ok()?;
        return Some([v; 3]);
    }
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let a = xmp.find(&open)? + open.len();
    let body = &xmp[a..a + xmp[a..].find(&close)?];
    let nums: Vec<f32> = body
        .split(['<', '>'])
        .filter_map(|t| t.trim().parse::<f32>().ok())
        .collect();
    match nums.as_slice() {
        [v] => Some([*v; 3]),
        [r, g, b, ..] => Some([*r, *g, *b]),
        _ => None,
    }
}

/// The gain map's recipe from its XMP packet (or the primary's).
pub fn recipe(xmp: &str) -> Option<Recipe> {
    if xmp.contains("hdrgm:") {
        let get = |n: &str, d: f32| xmp_values(xmp, &format!("hdrgm:{n}")).unwrap_or([d; 3]);
        let max = xmp_values(xmp, "hdrgm:GainMapMax")?;
        // A base that is HDR is not what Pixtorium opens yet.
        if xmp.contains("BaseRenditionIsHDR=\"True\"") {
            return None;
        }
        let r = Recipe::Adobe {
            min: get("GainMapMin", 0.0),
            max,
            gamma: get("Gamma", 1.0),
            offset_sdr: get("OffsetSDR", 1.0 / 64.0),
            offset_hdr: get("OffsetHDR", 1.0 / 64.0),
        };
        let ok = match &r {
            Recipe::Adobe {
                min, max, gamma, ..
            } => (0..3).all(|c| max[c] >= min[c] && gamma[c] > 0.0 && max[c].is_finite()),
            Recipe::Apple { .. } => true,
        };
        return ok.then_some(r);
    }
    if let Some([h, ..]) = xmp_values(xmp, "HDRGainMap:HDRGainMapHeadroom") {
        return (h.is_finite() && h >= 1.0).then_some(Recipe::Apple { headroom: h });
    }
    None
}

/// Apple's headroom from the maker note in a photo's EXIF block (keys 33
/// and 48), by Apple's published rule, or `None` when the note or its keys
/// are missing.
pub fn apple_headroom(exif: &[u8]) -> Option<f32> {
    let at = find(exif, b"Apple iOS\0")?;
    let mn = &exif[at..];
    let big = match mn.get(12..14)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_at = |i: usize| -> Option<u16> {
        let b = [*mn.get(i)?, *mn.get(i + 1)?];
        Some(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let u32_at = |i: usize| -> Option<u32> {
        let b = [
            *mn.get(i)?,
            *mn.get(i + 1)?,
            *mn.get(i + 2)?,
            *mn.get(i + 3)?,
        ];
        Some(if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    };
    // The entries follow the header; values beyond 4 bytes are at offsets
    // from the note's start.
    let value = |tag: u16| -> Option<f32> {
        let n = u16_at(14)? as usize;
        (0..n.min(512)).find_map(|k| {
            let e = 16 + 12 * k;
            (u16_at(e)? == tag).then_some(())?;
            match u16_at(e + 2)? {
                // Rational, unsigned or signed.
                5 | 10 => {
                    let off = u32_at(e + 8)? as usize;
                    let (a, b) = (u32_at(off)?, u32_at(off + 4)?);
                    let signed = u16_at(e + 2)? == 10;
                    let (a, b) = if signed {
                        (a as i32 as f64, b as i32 as f64)
                    } else {
                        (a as f64, b as f64)
                    };
                    (b != 0.0).then(|| (a / b) as f32)
                }
                // A float.
                11 => Some(f32::from_bits(u32_at(e + 8)?)),
                _ => None,
            }
        })
    };
    // Photos from older iOS versions have no key 48: it counts as 0.
    let (m33, m48) = (value(33)?, value(48).unwrap_or(0.0));
    if !m33.is_finite() || !m48.is_finite() {
        return None;
    }
    let stops = match (m33 < 1.0, m48 <= 0.01) {
        (true, true) => -20.0 * m48 + 1.8,
        (true, false) => -0.101 * m48 + 1.601,
        (false, true) => -70.0 * m48 + 3.0,
        (false, false) => -0.303 * m48 + 2.303,
    };
    Some(stops.max(0.0).exp2())
}

/// The gain map among the pictures after the first: the one its own XMP
/// marks as one (`hdrgm`, Apple's gain-map type), else the second picture.
fn gain_map_jpeg(bytes: &[u8]) -> Option<&[u8]> {
    let first = second_jpeg(bytes)?;
    let mut at = first;
    for _ in 0..8 {
        let head = &at[..at.len().min(64 * 1024)];
        if find(head, b"hdrgm:").is_some() || find(head, b"hdrgainmap").is_some() {
            return Some(at);
        }
        match second_jpeg(at) {
            Some(next) => at = next,
            None => break,
        }
    }
    Some(first)
}

/// F-20: the HDR light of a gain-map JPEG whose base is `base` (its 8-bit
/// picture as opened), or `None` when the gain map cannot be read (then the
/// base is opened alone, as before). The full HDR rendition: the gain map
/// applied in full.
pub fn read_light(bytes: &[u8], base: &crate::core::Image) -> Option<Vec<crate::depth::RgbLight>> {
    if super::heic::is_heic(bytes) {
        return read_light_heic(bytes, base);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if super::avif::is_avif(bytes) {
        return read_light_with(super::avif::gain_map(bytes)?, base);
    }
    let gm = gain_map_jpeg(bytes)?;
    let primary = super::metadata::read(bytes);
    let xmp = super::metadata::read(gm).xmp.or(primary.xmp.clone());
    let xmp = xmp
        .map(|x| String::from_utf8_lossy(&x).into_owned())
        .unwrap_or_default();
    let apple_note = primary.exif.as_deref().and_then(apple_headroom);
    let recipe = match recipe(&xmp) {
        // Apple: the maker note's headroom is the one Apple's decoder uses
        // (the XMP's may differ, or be missing).
        Some(Recipe::Apple { headroom }) => Recipe::Apple {
            headroom: apple_note.unwrap_or(headroom),
        },
        Some(r) => r,
        None => {
            let apple = xmp.contains("HDRGainMap") || find(gm, b"hdrgainmap").is_some();
            Recipe::Apple {
                headroom: apple.then_some(apple_note).flatten()?,
            }
        }
    };
    let map = super::load_bytes(gm, Some(super::Format::Jpeg)).ok()?;
    light_from_map(base, &map, &recipe)
}

/// F-20 for HEIC: the HDR light of an iPhone's photo (the gain map is an
/// auxiliary image, Apple's headroom is in the EXIF maker note) or of a
/// photo whose gain map is an ISO 21496-1 `tmap` item, or `None` when
/// there is none or it cannot be read (then the base opens alone).
fn read_light_heic(bytes: &[u8], base: &crate::core::Image) -> Option<Vec<crate::depth::RgbLight>> {
    read_light_with(super::heic::gain_map(bytes)?, base)
}

/// The HDR light from a gain map read from a HEIC or AVIF file.
fn read_light_with(
    (map, recipe): (crate::core::Image, Recipe),
    base: &crate::core::Image,
) -> Option<Vec<crate::depth::RgbLight>> {
    // A gain map that is not the base's shape (another orientation or
    // aspect) cannot be laid over it.
    let (mw, mh, bw, bh) = (map.w as u64, map.h as u64, base.w as u64, base.h as u64);
    if mw == 0 || mh == 0 || bw == 0 || bh == 0 {
        return None;
    }
    let (lhs, rhs) = (mw * bh, mh * bw);
    // Within 5 percent: the map is a rounded-down, scaled copy.
    if lhs.abs_diff(rhs) * 20 > lhs.max(rhs) {
        return None;
    }
    light_from_map(base, &map, &recipe)
}

/// The recipe of an ISO 21496-1 gain map from its metadata as a HEIF `tmap`
/// item holds it: a version byte, then the metadata (minimum and writer
/// versions, flags, the base and alternate HDR headroom, then per channel
/// the gain's minimum and maximum, gamma and the two offsets, each a
/// fraction). `None` when it is not version 0, is cut short, has a zero
/// denominator, has several channels (the map is read as one), or maps an
/// HDR base to SDR (this reads SDR bases).
pub fn iso_recipe(payload: &[u8]) -> Option<Recipe> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Option<&[u8]> {
        let r = payload.get(at..at.checked_add(n)?)?;
        at += n;
        Some(r)
    };
    let u32_of = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    if take(1)?[0] != 0 {
        return None;
    }
    // Minimum version 0 (what this reads), then the writer's.
    if take(2)? != [0, 0] {
        return None;
    }
    take(2)?;
    let flags = take(1)?[0];
    let channels = if flags & 0x80 != 0 { 3 } else { 1 };
    let mut frac = |signed: bool| -> Option<f32> {
        let n = take(4)?;
        let d = u32_of(take(4)?);
        let n = if signed {
            i32::from_be_bytes([n[0], n[1], n[2], n[3]]) as f64
        } else {
            u32_of(n) as f64
        };
        (d != 0).then(|| (n / d as f64) as f32)
    };
    let (base_hr, alt_hr) = (frac(false)?, frac(false)?);
    if channels != 1 || base_hr >= alt_hr {
        return None;
    }
    let (min, max) = (frac(true)?, frac(true)?);
    let gamma = frac(false)?;
    let (off_sdr, off_hdr) = (frac(true)?, frac(true)?);
    let all_finite = [min, max, gamma, off_sdr, off_hdr, base_hr, alt_hr]
        .iter()
        .all(|v| v.is_finite());
    (all_finite && gamma > 0.0 && max >= min).then_some(Recipe::Adobe {
        min: [min; 3],
        max: [max; 3],
        gamma: [gamma; 3],
        offset_sdr: [off_sdr; 3],
        offset_hdr: [off_hdr; 3],
    })
}

/// The HDR light of `base` (its 8-bit picture as opened) from a gain map
/// `map` stretched over it and the `recipe` that says what the map's values
/// mean: the one piece of math every gain-map format shares (JPEG, HEIC).
/// `None` when the map is empty.
fn light_from_map(
    base: &crate::core::Image,
    map: &crate::core::Image,
    recipe: &Recipe,
) -> Option<Vec<crate::depth::RgbLight>> {
    if map.w == 0 || map.h == 0 {
        return None;
    }
    let (w, h) = (base.w, base.h);
    let decode = crate::depth::decode;
    // The gain at a pixel of the base, the map stretched over it (bilinear).
    let gain_at = |x: usize, y: usize| -> [f32; 3] {
        let fx = ((x as f32 + 0.5) * map.w as f32 / w as f32 - 0.5).clamp(0.0, (map.w - 1) as f32);
        let fy = ((y as f32 + 0.5) * map.h as f32 / h as f32 - 0.5).clamp(0.0, (map.h - 1) as f32);
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(map.w - 1), (y0 + 1).min(map.h - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let at = |x: usize, y: usize| map.px[y * map.w + x];
        std::array::from_fn(|c| {
            let top = at(x0, y0)[c] as f32 * (1.0 - tx) + at(x1, y0)[c] as f32 * tx;
            let bot = at(x0, y1)[c] as f32 * (1.0 - tx) + at(x1, y1)[c] as f32 * tx;
            (top * (1.0 - ty) + bot * ty) / 255.0
        })
    };
    let mut out = vec![[half::f16::ZERO; 3]; w * h];
    crate::ops::develop::color::par_each(&mut out, |i, o| {
        let (x, y) = (i % w, i / w);
        let g = gain_at(x, y);
        let sdr = base.px[i].map(|v| decode(v as f32 / 255.0));
        *o = std::array::from_fn(|c| {
            let v = match recipe {
                Recipe::Adobe {
                    min,
                    max,
                    gamma,
                    offset_sdr,
                    offset_hdr,
                } => {
                    let r = g[c].clamp(0.0, 1.0).powf(1.0 / gamma[c]);
                    let boost = min[c] * (1.0 - r) + max[c] * r;
                    (sdr[c] + offset_sdr[c]) * boost.exp2() - offset_hdr[c]
                }
                Recipe::Apple { headroom } => sdr[c] * (1.0 + (headroom - 1.0) * g[c].powf(2.2)),
            };
            half::f16::from_f32(v.max(0.0))
        });
    });
    Some(out)
}

// ---------------------------------------------------------------------------
// Writing an Ultra HDR JPEG (F-21, #521)
// ---------------------------------------------------------------------------

/// A JPEG segment: marker, then its length and body.
fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, marker];
    out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// Where the application segments at a JPEG's start end (after SOI and
/// every APPn), to put more of them.
fn after_app_segments(jpeg: &[u8]) -> usize {
    let mut i = 2;
    while i + 4 <= jpeg.len() && jpeg[i] == 0xFF && (0xE0..=0xEF).contains(&jpeg[i + 1]) {
        let len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        i += 2 + len;
    }
    i
}

fn insert(jpeg: &mut Vec<u8>, at: usize, part: &[u8]) {
    jpeg.splice(at..at, part.iter().copied());
}

/// The offset both renditions get before their ratio is taken (1/64).
pub const GAIN_OFFSET: f32 = 1.0 / 64.0;

/// A gain map as F-21 and F-26 write it: a single channel a quarter of the
/// picture's size each way, and the range of log2 gain its 0 to 255 stand for.
pub struct GainMap {
    pub map: image::GrayImage,
    pub min: f32,
    pub max: f32,
}

/// The gain map that brings the picture as shown (`sdr`, cut at white) to
/// `light`, or `None` when nothing is brighter than the picture as shown.
pub fn gain_map_of(sdr: &crate::core::Image, light: &[crate::depth::RgbLight]) -> Option<GainMap> {
    let (w, h) = (sdr.w, sdr.h);
    if light.len() != w * h || w == 0 || h == 0 {
        return None;
    }
    const OFF: f32 = GAIN_OFFSET;
    let lum = |p: [f32; 3]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let decode = crate::depth::decode;
    // log2 of each pixel's gain.
    let mut lg = vec![0f32; w * h];
    crate::ops::develop::color::par_each(&mut lg, |i, g| {
        let s = lum(sdr.px[i].map(|v| decode(v as f32 / 255.0)));
        let hdr = lum(light[i].map(|v| v.to_f32().max(0.0)));
        *g = ((hdr + OFF) / (s + OFF)).log2();
    });
    let min = lg.iter().copied().fold(0f32, f32::min).max(-4.0);
    let max = lg.iter().copied().fold(0f32, f32::max).min(16.0);
    if max < 0.02 {
        return None;
    }
    // The map: blocks of 4 x 4 averaged (in log2).
    let (gw, gh) = (w.div_ceil(4), h.div_ceil(4));
    let mut map = image::GrayImage::new(gw as u32, gh as u32);
    for gy in 0..gh {
        for gx in 0..gw {
            let (mut sum, mut n) = (0f32, 0f32);
            for y in gy * 4..(gy * 4 + 4).min(h) {
                for x in gx * 4..(gx * 4 + 4).min(w) {
                    sum += lg[y * w + x];
                    n += 1.0;
                }
            }
            let r = ((sum / n - min) / (max - min)).clamp(0.0, 1.0);
            map.put_pixel(gx as u32, gy as u32, image::Luma([(r * 255.0 + 0.5) as u8]));
        }
    }
    Some(GainMap { map, min, max })
}

/// F-21: an Ultra HDR JPEG of a picture with light: the picture as shown
/// (`sdr`, cut at white) and a gain map that brings back `light` on an HDR
/// screen (single channel, a quarter of the size each way, as the format
/// advises). `exif` and `profile` go into the first picture. `None` when
/// nothing is brighter than the picture as shown (an ordinary JPEG does).
/// #639: the ISO 21496-1 namespace of the APP2 segments an Ultra HDR JPEG
/// carries so that Apple's Photos (iOS 18, macOS 15) and other readers of the
/// ISO format see the gain map, besides the `hdrgm` XMP Google's readers use.
const ISO_NS: &[u8] = b"urn:iso:std:iso:ts:21496:-1\0";

/// Whether the Ultra HDR JPEG writer adds the ISO 21496-1 segments. Off: with
/// them Apple's Photos shows the picture, but flooded with light (tested on an
/// iPhone, #639), which is worse than the plain picture it shows without them;
/// the cause (how Photos reads these numbers) is not found yet.
pub const WRITE_ISO_SEGMENTS: bool = false;

/// The ISO 21496-1 metadata of a gain map of one channel, as the gain map's
/// own APP2 segment holds it (minimum and writer versions 0, flags, the
/// headrooms in log2 stops, the gain's range, gamma 1, offsets 1/64).
pub fn iso_metadata(min: f32, max: f32) -> Vec<u8> {
    const D: u32 = 1_000_000;
    let u = |v: f32| {
        let mut b = ((v.max(0.0) * D as f32).round() as u32)
            .to_be_bytes()
            .to_vec();
        b.extend_from_slice(&D.to_be_bytes());
        b
    };
    let s = |v: f32| {
        let mut b = ((v * D as f32).round() as i32).to_be_bytes().to_vec();
        b.extend_from_slice(&D.to_be_bytes());
        b
    };
    let off = (GAIN_OFFSET * 64.0).round() as u32;
    let frac = |n: u32, d: u32| {
        let mut x = n.to_be_bytes().to_vec();
        x.extend_from_slice(&d.to_be_bytes());
        x
    };
    // Versions 0 and 0, flags: one channel, the gain map is in the base's
    // color space.
    let mut b = vec![0, 0, 0, 0, 0x40];
    b.extend(u(0.0));
    b.extend(u(max));
    b.extend(s(min));
    b.extend(s(max));
    b.extend(u(1.0));
    b.extend(frac(off, 64));
    b.extend(frac(off, 64));
    b
}

pub fn encode_ultra_hdr(
    sdr: &crate::core::Image,
    light: &[crate::depth::RgbLight],
    quality: u8,
    exif: Option<&[u8]>,
    profile: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let GainMap { map, min, max } = gain_map_of(sdr, light)?;
    const OFF: f32 = GAIN_OFFSET;
    let mut gm = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut gm, 90);
    map.write_with_encoder(enc).ok()?;
    let gm_xmp = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:hdrgm=\"http://ns.adobe.com/hdr-gain-map/1.0/\" hdrgm:Version=\"1.0\" hdrgm:GainMapMin=\"{min}\" hdrgm:GainMapMax=\"{max}\" hdrgm:Gamma=\"1\" hdrgm:OffsetSDR=\"{OFF}\" hdrgm:OffsetHDR=\"{OFF}\" hdrgm:HDRCapacityMin=\"0\" hdrgm:HDRCapacityMax=\"{max}\" hdrgm:BaseRenditionIsHDR=\"False\"/></rdf:RDF></x:xmpmeta>"
    );
    let mut body = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
    body.extend_from_slice(gm_xmp.as_bytes());
    let at = after_app_segments(&gm);
    insert(&mut gm, at, &segment(0xE1, &body));
    // The same description in ISO 21496-1, for the readers of that format.
    if WRITE_ISO_SEGMENTS {
        let mut iso = ISO_NS.to_vec();
        iso.extend(iso_metadata(min, max));
        let at = after_app_segments(&gm);
        insert(&mut gm, at, &segment(0xE2, &iso));
    }
    // The first picture, with its details, its profile, the description of
    // the gain map that follows it, and the MPF index of both.
    let mut primary = super::encode_jpeg(sdr, quality).ok()?;
    let mut head = Vec::new();
    if let Some(e) = exif {
        let mut b = b"Exif\0\0".to_vec();
        b.extend_from_slice(e);
        if b.len() + 2 <= 0xFFFF {
            head.extend(segment(0xE1, &b));
        }
    }
    let xmp = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:Container=\"http://ns.google.com/photos/1.0/container/\" xmlns:Item=\"http://ns.google.com/photos/1.0/container/item/\" xmlns:hdrgm=\"http://ns.adobe.com/hdr-gain-map/1.0/\" hdrgm:Version=\"1.0\"><Container:Directory><rdf:Seq><rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Semantic=\"Primary\" Item:Mime=\"image/jpeg\"/></rdf:li><rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Semantic=\"GainMap\" Item:Mime=\"image/jpeg\" Item:Length=\"{}\"/></rdf:li></rdf:Seq></Container:Directory></rdf:Description></rdf:RDF></x:xmpmeta>",
        gm.len()
    );
    let mut b = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
    b.extend_from_slice(xmp.as_bytes());
    head.extend(segment(0xE1, &b));
    if let Some(p) = profile {
        // One ICC segment when it fits (profiles are a few hundred bytes).
        if p.len() + 14 + 2 <= 0xFFFF {
            let mut b = b"ICC_PROFILE\0".to_vec();
            b.extend_from_slice(&[1, 1]);
            b.extend_from_slice(p);
            head.extend(segment(0xE2, &b));
        }
    }
    // The ISO 21496-1 version of the description (the first picture holds
    // only the versions, the gain map's segment the numbers).
    if WRITE_ISO_SEGMENTS {
        let mut iso = ISO_NS.to_vec();
        iso.extend_from_slice(&[0, 0, 0, 0]);
        head.extend(segment(0xE2, &iso));
    }
    // MPF: a TIFF structure; offsets from its header.
    let mpf_at = head.len();
    let mut mpf = b"MPF\0".to_vec();
    let tiff_start = mpf.len();
    mpf.extend_from_slice(b"MM\0*\0\0\0\x08");
    mpf.extend_from_slice(&3u16.to_be_bytes());
    // Version, number of images, the entries (after the IFD).
    let entries_off: u32 = 8 + 2 + 3 * 12 + 4;
    mpf.extend_from_slice(&[0xB0, 0x00, 0x00, 0x07, 0, 0, 0, 4]);
    mpf.extend_from_slice(b"0100");
    mpf.extend_from_slice(&[0xB0, 0x01, 0x00, 0x04, 0, 0, 0, 1]);
    mpf.extend_from_slice(&2u32.to_be_bytes());
    mpf.extend_from_slice(&[0xB0, 0x02, 0x00, 0x07, 0, 0, 0, 32]);
    mpf.extend_from_slice(&entries_off.to_be_bytes());
    mpf.extend_from_slice(&0u32.to_be_bytes());
    let entries_at = mpf.len();
    mpf.extend_from_slice(&[0u8; 32]);
    head.extend(segment(0xE2, &mpf));
    let at = after_app_segments(&primary);
    insert(&mut primary, at, &head);
    // The entries, now that the sizes are known: the first picture (a
    // baseline primary, at 0) and the gain map right after it.
    let tiff_abs = at + mpf_at + 4 + tiff_start;
    let first_len = primary.len() as u32;
    let gm_off = first_len - tiff_abs as u32;
    let mut e = Vec::new();
    e.extend_from_slice(&0x0003_0000u32.to_be_bytes());
    e.extend_from_slice(&first_len.to_be_bytes());
    e.extend_from_slice(&0u32.to_be_bytes());
    e.extend_from_slice(&[0, 0, 0, 0]);
    e.extend_from_slice(&0u32.to_be_bytes());
    e.extend_from_slice(&(gm.len() as u32).to_be_bytes());
    e.extend_from_slice(&gm_off.to_be_bytes());
    e.extend_from_slice(&[0, 0, 0, 0]);
    let abs = at + mpf_at + 4 + entries_at;
    primary[abs..abs + 32].copy_from_slice(&e);
    primary.extend_from_slice(&gm);
    Some(primary)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JPEG of `xmp` with a second JPEG after it, as a gain-map photo is.
    fn ultra_hdr(xmp: &str, second: bool) -> Vec<u8> {
        let img = crate::core::Image::new(8, 8, [120, 130, 140]);
        let mut a = crate::formats::encode(&img, crate::formats::Format::Jpeg).unwrap();
        let mut seg = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
        seg.extend_from_slice(xmp.as_bytes());
        let n = (seg.len() + 2) as u16;
        let mut app1 = vec![0xFF, 0xE1];
        app1.extend_from_slice(&n.to_be_bytes());
        app1.extend_from_slice(&seg);
        a.splice(2..2, app1);
        if second {
            let b = crate::formats::encode(
                &crate::core::Image::new(4, 4, [9, 9, 9]),
                crate::formats::Format::Jpeg,
            )
            .unwrap();
            a.extend_from_slice(&b);
        }
        a
    }

    const ULTRA: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:hdrgm="http://ns.adobe.com/hdr-gain-map/1.0/" xmlns:Container="http://ns.google.com/photos/1.0/container/" xmlns:dc="http://purl.org/dc/elements/1.1/" hdrgm:Version="1.0"><dc:subject>holiday</dc:subject><Container:Directory><rdf:Seq><rdf:li>primary</rdf:li><rdf:li>gainmap</rdf:li></rdf:Seq></Container:Directory></rdf:Description></rdf:RDF></x:xmpmeta>"#;

    /// An Ultra HDR JPEG is recognized; a plain one and one that only
    /// mentions a gain map without having one are not.
    #[test]
    fn ultra_hdr_jpegs_are_recognized() {
        assert_eq!(detect(&ultra_hdr(ULTRA, true)), Some("JPEG"));
        assert_eq!(detect(&ultra_hdr(ULTRA, false)), None);
        assert_eq!(detect(&ultra_hdr("<x:xmpmeta/>", true)), None);
        let plain = crate::formats::encode(
            &crate::core::Image::new(8, 8, [1, 2, 3]),
            crate::formats::Format::Jpeg,
        )
        .unwrap();
        assert_eq!(detect(&plain), None);
        assert_eq!(detect(b"not a picture"), None);
    }

    /// The gain map's description goes; the rest of the packet stays.
    #[test]
    fn the_gain_map_description_is_stripped() {
        let out = String::from_utf8(strip_xmp(ULTRA.as_bytes())).unwrap();
        assert!(!out.contains("hdrgm"), "{out}");
        assert!(!out.contains("Container:Directory"), "{out}");
        assert!(out.contains("<dc:subject>holiday</dc:subject>"), "{out}");
        assert!(
            out.starts_with("<x:xmpmeta") && out.ends_with("</x:xmpmeta>"),
            "{out}"
        );
        let apple = r#"<rdf:Description xmlns:HDRGainMap="http://ns.apple.com/HDRGainMap/1.0/"><HDRGainMap:HDRGainMapVersion>131072</HDRGainMap:HDRGainMapVersion><HDRGainMap:HDRGainMapHeadroom>4.5</HDRGainMap:HDRGainMapHeadroom><apdi:AuxiliaryImageType>urn:com:apple:photo:2020:aux:hdrgainmap</apdi:AuxiliaryImageType><xmp:Rating>5</xmp:Rating></rdf:Description>"#;
        let out = String::from_utf8(strip_xmp(apple.as_bytes())).unwrap();
        assert!(
            !out.contains("HDRGainMap") && !out.contains("hdrgainmap"),
            "{out}"
        );
        assert!(out.contains("<xmp:Rating>5</xmp:Rating>"), "{out}");
        // A packet without a gain map is kept as it is.
        let plain = b"<x:xmpmeta><dc:title>x</dc:title></x:xmpmeta>";
        assert_eq!(strip_xmp(plain), plain.to_vec());
    }

    /// Real files (kept outside the repository, as the RAW samples are):
    /// Apple's gain-map JPEGs and an ISO 21496-1 HEIC from Google's
    /// libultrahdr test data; a plain JPEG from the same place is not one.
    #[test]
    fn real_gain_map_photos_are_recognized() {
        let dir = std::path::Path::new(env!("HOME")).join("work/hdr-samples");
        let read = |name: &str| std::fs::read(dir.join(name)).ok();
        let Some(apple) = read("apple_gainmap_new.jpg") else {
            eprintln!("no samples in {}: skipped", dir.display());
            return;
        };
        assert_eq!(detect(&apple), Some("JPEG"));
        if let Some(old) = read("apple_gainmap_old.jpg") {
            assert_eq!(detect(&old), Some("JPEG"));
        }
        if let Some(heic) = read("gainmap_hevc_16x16.heic") {
            assert_eq!(detect(&heic), Some("HEIC"));
        }
        if let Some(plain) = read("jpeg_image.jpg") {
            assert_eq!(detect(&plain), None);
        }
    }

    /// An Ultra HDR photo opens with a note, and saved again as JPEG it has
    /// no gain map and no XMP that claims one; its other details stay.
    #[test]
    fn saving_an_hdr_photo_drops_its_gain_map_description() {
        let file = ultra_hdr(ULTRA, true);
        let (stack, notes) = crate::formats::open_layers_noted(&file, None).unwrap();
        assert!(
            notes
                .iter()
                .any(|n| n.contains("HDR photo") && n.contains("without the HDR part")),
            "{notes:?}"
        );
        let saved = crate::formats::encode_stack(&stack, crate::formats::Format::Jpeg).unwrap();
        assert_eq!(detect(&saved), None);
        let xmp = String::from_utf8(crate::formats::metadata::read(&saved).xmp.unwrap()).unwrap();
        assert!(
            !xmp.contains("hdrgm") && !xmp.contains("Directory"),
            "{xmp}"
        );
        assert!(xmp.contains("holiday"), "{xmp}");
        // A plain photo opens without a word about HDR.
        let plain = crate::formats::encode(
            &crate::core::Image::new(8, 8, [1, 2, 3]),
            crate::formats::Format::Jpeg,
        )
        .unwrap();
        let (_, notes) = crate::formats::open_layers_noted(&plain, None).unwrap();
        assert!(notes.iter().all(|n| !n.contains("HDR")), "{notes:?}");
    }

    /// F-20: Apple's gain-map JPEGs open with light up to their headroom,
    /// brighter than white somewhere, the base where the map says none.
    #[test]
    fn apple_gain_maps_are_read() {
        let dir = std::path::Path::new(env!("HOME")).join("work/hdr-samples");
        let Ok(bytes) = std::fs::read(dir.join("apple_gainmap_new.jpg")) else {
            eprintln!("no samples: skipped");
            return;
        };
        let (stack, notes) = crate::formats::open_layers_noted(&bytes, None).unwrap();
        let light = stack.layers[0].light().expect("light");
        // The most a pixel is brightened: headroom 8 (the maker note's, not
        // the XMP's 4.53) where the map is at its top.
        let crate::engine::layers::Content::Pixels { img, .. } = &stack.layers[0].content else {
            panic!("pixels")
        };
        let gain = light
            .px
            .iter()
            .zip(&img.px)
            .filter(|(_, p)| p[1] > 40)
            .map(|(l, p)| l[1].to_f32() / crate::depth::decode(p[1] as f32 / 255.0))
            .fold(0f32, f32::max);
        // The map's top value gives the most: 1 + 7 × (top/255)^2.2 (with
        // the XMP's headroom it would be 1 + 3.53 × that, far less).
        let map = crate::formats::load_bytes(gain_map_jpeg(&bytes).unwrap(), None).unwrap();
        let top = map.px.iter().map(|p| p[1]).max().unwrap() as f32 / 255.0;
        let want = 1.0 + 7.0 * top.powf(2.2);
        assert!(
            gain <= want + 0.02 && gain > want * 0.95,
            "{gain} vs {want}"
        );
        assert!(notes.iter().any(|n| n.contains("HDR light")), "{notes:?}");
        // The older file has no headroom in its XMP: the maker note's.
        let old = std::fs::read(dir.join("apple_gainmap_old.jpg")).unwrap();
        let (stack, _) = crate::formats::open_layers_noted(&old, None).unwrap();
        assert!(stack.layers[0].light().is_some(), "old Apple file read");
        let exif = crate::formats::metadata::read(&old).exif.unwrap();
        assert_eq!(apple_headroom(&exif), Some(8.0));
    }

    /// `tests/data/ultra_hdr.jpg` (the web smoke test's HDR picture, UX-324):
    /// grays at 0.5 on the left, light 4 times white on the right.
    fn ultra_hdr_fixture() -> Vec<u8> {
        use crate::depth::Light;
        let (w, h) = (256, 192);
        let px: Vec<crate::depth::RgbLight> = (0..w * h)
            .map(|i| [half::f16::from_f32(if i % w < w / 2 { 0.5 } else { 4.0 }); 3])
            .collect();
        let (img, light) = Light::from_samples(w, h, px);
        let mut st = crate::engine::layers::Stack::new(img);
        st.layers[0].light = Some(light);
        crate::formats::encode_stack(&st, crate::formats::Format::Jpeg).unwrap()
    }

    /// Writes the fixture again: `cargo test write_ultra_hdr_fixture -- --ignored`.
    #[test]
    #[ignore]
    fn write_ultra_hdr_fixture() {
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/ultra_hdr.jpg"),
            ultra_hdr_fixture(),
        )
        .unwrap();
    }

    #[test]
    fn the_ultra_hdr_fixture_holds_light_above_white() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/ultra_hdr.jpg"
        ))
        .unwrap();
        let (stack, _) = crate::formats::open_layers_noted(&bytes, None).unwrap();
        let l = stack.layers[0].light().expect("light");
        let at = |x: usize| l.px[96 * 256 + x][1].to_f32();
        assert!((at(40) - 0.5).abs() < 0.05, "left {}", at(40));
        assert!((at(200) / 4.0 - 1.0).abs() < 0.2, "right {}", at(200));
    }

    /// F-21: a picture with light saved as JPEG is an Ultra HDR JPEG that
    /// opens again with its light (within the map's precision); one with
    /// nothing above white is an ordinary JPEG.
    #[test]
    fn ultra_hdr_round_trip() {
        use crate::depth::Light;
        let (w, h) = (64, 48);
        let px: Vec<crate::depth::RgbLight> = (0..w * h)
            .map(|i| {
                let x = (i % w) as f32 / w as f32;
                let v = 0.05 + x * 3.95;
                [
                    half::f16::from_f32(v),
                    half::f16::from_f32(v * 0.8),
                    half::f16::from_f32(v * 0.6),
                ]
            })
            .collect();
        let (img, light) = Light::from_samples(w, h, px);
        let mut st = crate::engine::layers::Stack::new(img);
        st.layers[0].light = Some(light.clone());
        let jpeg = crate::formats::encode_stack(&st, crate::formats::Format::Jpeg).unwrap();
        assert_eq!(detect(&jpeg), Some("JPEG"));
        assert!(second_jpeg(&jpeg).is_some());
        let (back, _) = crate::formats::open_layers_noted(&jpeg, None).unwrap();
        let l2 = back.layers[0].light().expect("light back");
        for x in [5usize, 20, 40, 60] {
            let i = 24 * w + x;
            let (a, b) = (light.px[i][1].to_f32(), l2.px[i][1].to_f32());
            assert!((b / a - 1.0).abs() < 0.2, "x {x}: {a} vs {b}");
        }
        // Nothing above white: an ordinary JPEG.
        let mut plain = crate::engine::layers::Stack::new(crate::core::Image::new(8, 8, [100; 3]));
        plain.set_bits(crate::depth::Bits::B32);
        let jpeg = crate::formats::encode_stack(&plain, crate::formats::Format::Jpeg).unwrap();
        assert_eq!(detect(&jpeg), None);
    }

    /// F-20: Apple's rule from the maker note's keys 33 and 48, and its
    /// gain: a map value of 128 with headroom 8 is 1 + 7 × (128/255)^2.2,
    /// about 2.54 times the base, as Apple's decoder gives.
    #[test]
    fn apple_headroom_follows_apple_rule() {
        // A note with key 33 = 1.5 and 48 = 0.0 (rationals, big-endian).
        let mut mn = b"Apple iOS\0\0\x01MM".to_vec();
        mn.extend_from_slice(&2u16.to_be_bytes());
        let data = 16 + 2 * 12 + 4;
        for (k, (tag, num)) in [(33u16, 3i32), (48, 0)].iter().enumerate() {
            mn.extend_from_slice(&tag.to_be_bytes());
            mn.extend_from_slice(&10u16.to_be_bytes());
            mn.extend_from_slice(&1u32.to_be_bytes());
            mn.extend_from_slice(&((data + 8 * k) as u32).to_be_bytes());
            let _ = num;
        }
        mn.extend_from_slice(&[0; 4]);
        for num in [3i32, 0] {
            mn.extend_from_slice(&num.to_be_bytes());
            mn.extend_from_slice(&2i32.to_be_bytes());
        }
        let mut exif = b"MM\0*junk".to_vec();
        exif.extend_from_slice(&mn);
        assert_eq!(apple_headroom(&exif), Some(8.0));
        // 33 below 1 and 48 = 0.2: -0.101 x 0.2 + 1.601 stops.
        let mut low = exif.clone();
        let base = low.len() - 16;
        low[base..base + 8].copy_from_slice(&[0, 0, 0, 1, 0, 0, 0, 2]);
        low[base + 8..base + 16].copy_from_slice(&[0, 0, 0, 1, 0, 0, 0, 5]);
        let h = apple_headroom(&low).unwrap();
        assert!((h - (1.601f32 - 0.0202).exp2()).abs() < 1e-4, "{h}");
        assert_eq!(apple_headroom(b"no note here"), None);
        // An older photo's note has key 33 only (here 0.5): 48 counts as 0.
        let mut old = b"Apple iOS\0\0\x01MM".to_vec();
        old.extend_from_slice(&1u16.to_be_bytes());
        old.extend_from_slice(&33u16.to_be_bytes());
        old.extend_from_slice(&10u16.to_be_bytes());
        old.extend_from_slice(&1u32.to_be_bytes());
        old.extend_from_slice(&(16 + 12 + 4u32).to_be_bytes());
        old.extend_from_slice(&[0; 4]);
        old.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 2]);
        let mut exif_old = b"MM\0*junk".to_vec();
        exif_old.extend_from_slice(&old);
        let h = apple_headroom(&exif_old).unwrap();
        assert!((h - 1.8f32.exp2()).abs() < 1e-4, "{h}");
        let g = 1.0 + 7.0 * (128.0f32 / 255.0).powf(2.2);
        assert!((g - 2.537).abs() < 0.01, "{g}");
    }

    // F-22: HDR HEIC photos.

    const HDR_APPLE: &[u8] = include_bytes!("../../tests/data/hdr-apple.heic");
    const HDR_TMAP: &[u8] = include_bytes!("../../tests/data/hdr-tmap.heic");

    /// The `tmap` metadata of `tests/data/hdr-tmap.heic`: version 0, flags 0,
    /// base headroom 0, alternate 2 (log2), gain 0 to 2, gamma 1, offsets 1/64.
    fn tmap_metadata() -> Vec<u8> {
        let u = |n: u32, d: u32| [n.to_be_bytes(), d.to_be_bytes()].concat();
        let s = |n: i32, d: u32| [n.to_be_bytes(), d.to_be_bytes()].concat();
        [
            vec![0, 0, 0, 0, 0, 0],
            u(0, 1),
            u(2, 1),
            s(0, 1),
            s(2, 1),
            u(1, 1),
            s(1, 64),
            s(1, 64),
        ]
        .concat()
    }

    #[test]
    fn iso_metadata_becomes_a_recipe() {
        let m = tmap_metadata();
        assert_eq!(
            iso_recipe(&m),
            Some(Recipe::Adobe {
                min: [0.0; 3],
                max: [2.0; 3],
                gamma: [1.0; 3],
                offset_sdr: [1.0 / 64.0; 3],
                offset_hdr: [1.0 / 64.0; 3],
            })
        );
        // Cut short anywhere: nothing, no panic.
        for n in 0..m.len() {
            assert_eq!(iso_recipe(&m[..n]), None, "cut at {n}");
        }
        // Another version, several channels, a zero denominator, an HDR base,
        // a gamma of zero, a maximum below the minimum.
        let mut v = m.clone();
        v[0] = 1;
        assert_eq!(iso_recipe(&v), None);
        let mut v = m.clone();
        v[2] = 1;
        assert_eq!(iso_recipe(&v), None, "minimum version 1");
        let mut v = m.clone();
        v[5] = 0x80;
        assert_eq!(iso_recipe(&v), None, "several channels");
        let mut v = m.clone();
        v[13] = 0;
        assert_eq!(iso_recipe(&v), None, "zero denominator");
        let mut v = m.clone();
        v[9] = 3;
        assert_eq!(iso_recipe(&v), None, "base brighter than the alternate");
        let mut v = m.clone();
        v[41] = 0;
        assert_eq!(iso_recipe(&v), None, "gamma 0");
        let mut v = m.clone();
        v[25] = 9;
        assert_eq!(iso_recipe(&v), None, "min above max");
    }

    /// An iPhone-style HEIC opens as a float layer with its light: the right
    /// half (gain map 255) is the base's light times the headroom, the left
    /// (gain map 0) the base's own, and the note says so.
    /// A real iPhone 13 Pro photo (MIT-licensed test sample, see
    /// tests/data/hdr-iphone13pro.LICENSE.txt) opens in 32-bit mode with
    /// highlights brighter than white, and says so.
    #[test]
    fn a_real_iphone_photo_opens_with_its_hdr_light() {
        let bytes = include_bytes!("../../tests/data/hdr-iphone13pro.heic");
        let (stack, notes) = crate::formats::open_layers_noted(bytes, None).unwrap();
        assert!(stack.has_light(), "32-bit mode");
        let l = stack.layers[0].light().expect("light");
        let max =
            l.px.iter()
                .flat_map(|p| p.iter())
                .map(|v| v.to_f32())
                .fold(0.0f32, f32::max);
        assert!(max > 1.2, "highlights above white: {max}");
        assert!(
            l.px.iter()
                .all(|p| p.iter().all(|v| v.to_f32().is_finite()))
        );
        assert!(
            notes
                .iter()
                .any(|n| n.contains("opened it with its HDR light")),
            "{notes:?}"
        );
    }

    #[test]
    fn an_apple_heic_opens_with_its_hdr_light() {
        let (stack, notes) = crate::formats::open_layers_noted(HDR_APPLE, None).unwrap();
        assert!(stack.has_light(), "32-bit mode");
        let l = stack.layers[0].light().expect("light");
        let crate::engine::layers::Content::Pixels { img, .. } = &stack.layers[0].content else {
            panic!("a pixel layer");
        };
        assert_eq!((img.w, img.h), (64, 48));
        let headroom = 4.883;
        let at = |x: usize, y: usize| l.px[y * 64 + x].map(|v| v.to_f32());
        let lin =
            |x: usize, y: usize| img.px[y * 64 + x].map(|v| crate::depth::decode(v as f32 / 255.0));
        // Green block, right half: the green channel (200) goes above 1.
        let (g, base) = (at(48, 12), lin(48, 12));
        assert!(g[1] > 1.5, "{g:?}");
        for c in 0..3 {
            assert!(
                (g[c] / (base[c] * headroom) - 1.0).abs() < 0.02 || base[c] < 0.01,
                "{g:?} {base:?}"
            );
        }
        // Red block, left half: as the base.
        let (r, base) = (at(16, 12), lin(16, 12));
        for c in 0..3 {
            assert!((r[c] - base[c]).abs() < 0.01, "{r:?} {base:?}");
        }
        assert!(r[0] < 1.0);
        assert!(
            notes
                .iter()
                .any(|n| n.contains("opened it with its HDR light")),
            "{notes:?}"
        );
    }

    /// An ISO 21496-1 HEIC: (SDR + 1/64) x 4 - 1/64 on the right.
    #[test]
    fn a_tone_mapped_heic_opens_with_its_hdr_light() {
        let (stack, _) = crate::formats::open_layers_noted(HDR_TMAP, None).unwrap();
        let l = stack.layers[0].light().expect("light");
        let crate::engine::layers::Content::Pixels { img, .. } = &stack.layers[0].content else {
            panic!("a pixel layer");
        };
        let base = img.px[12 * 64 + 48].map(|v| crate::depth::decode(v as f32 / 255.0));
        let got = l.px[12 * 64 + 48].map(|v| v.to_f32());
        for c in 0..3 {
            let want = (base[c] + 1.0 / 64.0) * 4.0 - 1.0 / 64.0;
            assert!((got[c] / want - 1.0).abs() < 0.02, "{got:?} {want}");
        }
        assert!(got[1] > 1.5);
    }

    /// A HEIC without a gain map, and one whose gain map cannot be used,
    /// open as before: no light, no error.
    #[test]
    fn a_heic_without_a_usable_gain_map_opens_as_sdr() {
        let plain = include_bytes!("../../tests/data/blocks.heic");
        let (stack, notes) = crate::formats::open_layers_noted(plain, None).unwrap();
        assert!(!stack.has_light());
        assert!(notes.iter().all(|n| !n.contains("HDR photo")), "{notes:?}");
        // No headroom (the maker note's name changed).
        let mut b = HDR_APPLE.to_vec();
        let at = b.windows(10).position(|w| w == b"Apple iOS\0").unwrap();
        b[at] = b'X';
        let (stack, notes) = crate::formats::open_layers_noted(&b, None).unwrap();
        assert!(!stack.has_light());
        assert!(
            notes.iter().any(|n| n.contains("without the HDR part")),
            "{notes:?}"
        );
        // A damaged gain map picture.
        for file in [HDR_APPLE, HDR_TMAP] {
            let mdat = file.windows(4).position(|w| w == b"mdat").unwrap() + 4;
            let mut b = file.to_vec();
            for v in &mut b[mdat + 277 + 8..mdat + 277 + 40] {
                *v = 0xFF;
            }
            let (stack, _) = crate::formats::open_layers_noted(&b, None).unwrap();
            assert_eq!(stack.layers.len(), 1);
        }
        // A gain map of another shape than the picture is not laid over it.
        let mut b = HDR_APPLE.to_vec();
        let at = b
            .windows(8)
            .position(|w| w == [0, 0, 0, 32, 0, 0, 0, 24])
            .unwrap();
        b[at + 7] = 60;
        let (stack, _) = crate::formats::open_layers_noted(&b, None).unwrap();
        assert!(!stack.has_light());
    }
    /// F-24: a `tmap` AVIF opens as a float layer with its light: the right
    /// half (gain map 255) is the Ultra HDR rendition at the full boost of 2
    /// stops, the left (gain map 0) the base's own, and the note says so.
    #[test]
    fn a_tone_map_avif_opens_with_its_hdr_light() {
        let bytes = include_bytes!("../../tests/data/hdr-tmap.avif");
        let (stack, notes) = crate::formats::open_layers_noted(bytes, None).unwrap();
        assert!(stack.has_light(), "32-bit mode");
        let l = stack.layers[0].light().expect("light");
        let crate::engine::layers::Content::Pixels { img, .. } = &stack.layers[0].content else {
            panic!("a pixel layer");
        };
        assert_eq!((img.w, img.h), (64, 48));
        let at = |x: usize, y: usize| l.px[y * 64 + x].map(|v| v.to_f32());
        let lin =
            |x: usize, y: usize| img.px[y * 64 + x].map(|v| crate::depth::decode(v as f32 / 255.0));
        // Green block, right half: (base + 1/64) * 4 - 1/64.
        let (g, base) = (at(48, 12), lin(48, 12));
        for c in 0..3 {
            let want = (base[c] + 1.0 / 64.0) * 4.0 - 1.0 / 64.0;
            assert!((g[c] - want).abs() < 0.03 * want.max(0.1), "{g:?} {base:?}");
        }
        assert!(g[1] > 1.5);
        // Red block, left half: as the base.
        let (r, base) = (at(16, 12), lin(16, 12));
        for c in 0..3 {
            assert!((r[c] - base[c]).abs() < 0.02, "{r:?} {base:?}");
        }
        assert!(
            notes.iter().any(|n| n
                .starts_with("This AVIF is an HDR photo: Pixtorium opened it with its HDR light")),
            "{notes:?}"
        );
    }

    /// #639: an Ultra HDR JPEG carries the ISO 21496-1 segments, the version
    /// in the first picture and the metadata in the gain map, besides the
    /// `hdrgm` XMP, and reads back to the same light.
    #[test]
    fn an_ultra_hdr_jpeg_carries_the_iso_segments() {
        let sdr = crate::core::Image::new(32, 24, [120, 120, 120]);
        let light: Vec<crate::depth::RgbLight> = (0..32 * 24)
            .map(|i| {
                let v = if (i % 32) < 16 { 0.2 } else { 1.8 };
                [half::f16::from_f32(v); 3]
            })
            .collect();
        let bytes = encode_ultra_hdr(&sdr, &light, 90, None, None).expect("a gain map");
        let ns = ISO_NS;
        let at: Vec<usize> = bytes
            .windows(ns.len())
            .enumerate()
            .filter(|(_, w)| *w == ns)
            .map(|(i, _)| i)
            .collect();
        if !WRITE_ISO_SEGMENTS {
            assert!(
                at.is_empty(),
                "not written while Apple's reading is unknown"
            );
            return;
        }
        assert_eq!(at.len(), 2, "one in each picture");
        // The first picture's holds only the versions; the gain map's the metadata.
        assert_eq!(
            &bytes[at[0] + ns.len()..at[0] + ns.len() + 4],
            &[0, 0, 0, 0]
        );
        let meta = &bytes[at[1] + ns.len()..];
        let (min, max) = (0.0f32, 1.0f32);
        let want = iso_metadata(min, max);
        assert_eq!(meta[..5], want[..5], "versions and flags");
        // The recipe an ISO reader makes of it (with the HEIF version byte).
        let mut with_version = vec![0u8];
        with_version.extend_from_slice(&meta[..want.len()]);
        assert!(iso_recipe(&with_version).is_some());
        assert!(detect(&bytes).is_some());
    }
}

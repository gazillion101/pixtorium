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
//! gain-map image.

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
    /// Apple: HDR = SDR × (1 + (headroom − 1) × gain), the gain map decoded
    /// with the sRGB curve.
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

/// F-20: the HDR light of a gain-map JPEG whose base is `base` (its 8-bit
/// picture as opened), or `None` when the gain map cannot be read (then the
/// base is opened alone, as before). The full HDR rendition: the gain map
/// applied in full.
pub fn read_light(bytes: &[u8], base: &crate::core::Image) -> Option<Vec<crate::depth::RgbLight>> {
    let gm = second_jpeg(bytes)?;
    let xmp = super::metadata::read(gm)
        .xmp
        .or_else(|| super::metadata::read(bytes).xmp)?;
    let recipe = recipe(&String::from_utf8_lossy(&xmp))?;
    let map = super::load_bytes(gm, Some(super::Format::Jpeg)).ok()?;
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
            let v = match &recipe {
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
                Recipe::Apple { headroom } => sdr[c] * (1.0 + (headroom - 1.0) * decode(g[c])),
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

/// F-21: an Ultra HDR JPEG of a picture with light: the picture as shown
/// (`sdr`, cut at white) and a gain map that brings back `light` on an HDR
/// screen (single channel, a quarter of the size each way, as the format
/// advises). `exif` and `profile` go into the first picture. `None` when
/// nothing is brighter than the picture as shown (an ordinary JPEG does).
pub fn encode_ultra_hdr(
    sdr: &crate::core::Image,
    light: &[crate::depth::RgbLight],
    quality: u8,
    exif: Option<&[u8]>,
    profile: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let (w, h) = (sdr.w, sdr.h);
    if light.len() != w * h || w == 0 || h == 0 {
        return None;
    }
    const OFF: f32 = 1.0 / 64.0;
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
        let top = light.px.iter().map(|p| p[1].to_f32()).fold(0f32, f32::max);
        assert!(top > 1.2 && top < 4.6, "{top}");
        assert!(notes.iter().any(|n| n.contains("HDR light")), "{notes:?}");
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
}

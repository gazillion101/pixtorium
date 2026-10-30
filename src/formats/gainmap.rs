//! F-19: HDR photos with a gain map. A phone's HDR photo is an ordinary
//! picture (the "SDR base") plus a gain map, a second small picture that
//! tells an HDR screen how much brighter to show each part. Pixtorium opens
//! and edits the base; it does not read the gain map yet, so it says so,
//! and a saved file must not go on claiming a gain map it no longer has.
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
}

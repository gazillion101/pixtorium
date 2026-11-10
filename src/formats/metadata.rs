//! F-13: a photo's details, the EXIF block and the XMP packet, read
//! from the file a picture came from and written into the file it is
//! saved as (JPEG, PNG, WebP). The orientation is written as 1, since the
//! pixels are upright (F-1); the color profile is not carried over, since
//! the pixels are sRGB after F-4.

use super::Format;

/// What a file carries besides its pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    /// The EXIF block: a TIFF structure (JPEG's `Exif\0\0` prefix removed).
    pub exif: Option<Vec<u8>>,
    /// The XMP packet, XML bytes.
    pub xmp: Option<Vec<u8>>,
}

impl Metadata {
    pub fn is_empty(&self) -> bool {
        self.exif.is_none() && self.xmp.is_none()
    }
}

/// Whether a file in `format` carries the details.
pub fn keeps(format: Format) -> bool {
    matches!(
        format,
        Format::Jpeg | Format::Png | Format::WebP | Format::Avif
    )
}

/// The note for a save that drops them.
pub fn dropped_note(format: Format) -> String {
    crate::i18n::en_args(
        "Photo details (camera, copyright) are not kept in a {format} file.",
        &[("format", &format.description())],
    )
}

const XMP_NS: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp";

/// The details of a JPEG, PNG or WebP; empty for anything else, or a
/// damaged file.
pub fn read(bytes: &[u8]) -> Metadata {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        read_jpeg(bytes)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        read_png(bytes)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        read_webp(bytes)
    } else {
        Metadata::default()
    }
}

/// `bytes`, a freshly encoded file in `format`, with the details added
/// where the format keeps them (the orientation written as 1).
pub fn write(bytes: Vec<u8>, format: Format, m: &Metadata) -> Vec<u8> {
    if m.is_empty() || !keeps(format) {
        return bytes;
    }
    let size = super::dimensions(&bytes, Some(format));
    let m = Metadata {
        exif: m.exif.as_deref().map(|e| saved(e, size)),
        // F-19: no gain map is written, so none is described.
        xmp: m
            .xmp
            .as_deref()
            .map(|x| super::gainmap::strip_xmp(&without_thumbnails(x))),
    };
    match format {
        Format::Jpeg => write_jpeg(bytes, &m),
        Format::Png => write_png(bytes, &m),
        Format::WebP => write_webp(bytes, &m),
        _ => bytes,
    }
}

/// The EXIF block as the saved picture needs it: upright, with no thumbnail
/// of what the picture was (a crop or a retouch would show through it) and
/// with the picture's real size in its dimension tags.
/// [`saved`] for a picture of this size (F-21's Ultra HDR writer).
pub fn saved_exif(exif: &[u8], size: (usize, usize)) -> Vec<u8> {
    saved(exif, Some(size))
}

fn saved(exif: &[u8], size: Option<(usize, usize)>) -> Vec<u8> {
    let mut out = upright(exif);
    drop_thumbnail(&mut out);
    if let Some((w, h)) = size {
        set_dimensions(&mut out, w as u32, h as u32);
    }
    out
}

/// The XMP packet without the thumbnails an editor stored in it (a base64
/// JPEG of the picture as it was, `xmp:Thumbnails`), for the reason the EXIF
/// thumbnail goes (F-13). Anything else in the packet is kept.
fn without_thumbnails(xmp: &[u8]) -> Vec<u8> {
    const OPEN: &[u8] = b"<xmp:Thumbnails";
    const CLOSE: &[u8] = b"</xmp:Thumbnails>";
    let find = |hay: &[u8], needle: &[u8], from: usize| {
        hay.get(from..)?
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|p| p + from)
    };
    let mut out = xmp.to_vec();
    while let Some(a) = find(&out, OPEN, 0) {
        let Some(b) = find(&out, CLOSE, a) else { break };
        out.drain(a..b + CLOSE.len());
    }
    out
}

/// #636: whether the details say where the picture was taken (an EXIF GPS
/// directory, or `exif:GPS` values in the XMP).
pub fn has_location(m: &Metadata) -> bool {
    let exif = m.exif.as_deref().is_some_and(|e| {
        let Some(t) = Tiff::of(e) else { return false };
        t.r32(e, 4)
            .and_then(|o| t.entries(e, o as usize))
            .is_some_and(|(list, _)| list.iter().any(|x| x.1 == 0x8825))
    });
    exif || m
        .xmp
        .as_deref()
        .is_some_and(|x| x.windows(8).any(|w| w == b"exif:GPS"))
}

/// #636: the details without the place: the GPS directory is taken out of
/// the EXIF block, with its values (nothing of the coordinates stays in the
/// bytes), and the `exif:GPS` values out of the XMP packet. The rest is kept.
pub fn without_location(m: &Metadata) -> Metadata {
    Metadata {
        exif: m.exif.as_deref().map(exif_without_location),
        xmp: m.xmp.as_deref().map(xmp_without_location),
    }
}

fn exif_without_location(exif: &[u8]) -> Vec<u8> {
    let mut b = exif.to_vec();
    let Some(t) = Tiff::of(&b) else { return b };
    let Some(ifd0) = t.r32(&b, 4).map(|v| v as usize) else {
        return b;
    };
    let Some((list, next)) = t.entries(&b, ifd0) else {
        return b;
    };
    let Some(at) = list.iter().position(|x| x.1 == 0x8825) else {
        return b;
    };
    // The GPS directory and what its entries point to are zeroed.
    if let Some(gps) = t.r32(&b, list[at].0 + 8).map(|v| v as usize)
        && let Some((entries, gnext)) = t.entries(&b, gps)
    {
        for (e, _, ty, count) in &entries {
            let unit = match ty {
                1 | 2 | 6 | 7 => 1usize,
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                5 | 10 | 12 => 8,
                _ => 0,
            };
            let size = unit.saturating_mul(*count as usize);
            if size > 4
                && let Some(off) = t.r32(&b, e + 8).map(|v| v as usize)
                && let Some(r) = b.get_mut(off..off.saturating_add(size))
            {
                r.fill(0);
            }
        }
        if let Some(r) = b.get_mut(gps..gnext + 4) {
            r.fill(0);
        }
    }
    // The entry leaves IFD0: the later ones move up, the next-directory
    // offset follows them, the vacated bytes are zero.
    let n = list.len();
    let end = next + 4;
    let next_ifd = t.r32(&b, next).unwrap_or(0);
    for i in at..n - 1 {
        let from = list[i + 1].0;
        let chunk: Vec<u8> = b[from..from + 12].to_vec();
        b[list[i].0..list[i].0 + 12].copy_from_slice(&chunk);
    }
    t.w16(&mut b, ifd0, (n - 1) as u16);
    let new_next = next - 12;
    t.w32(&mut b, new_next, next_ifd);
    if let Some(r) = b.get_mut(new_next + 4..end) {
        r.fill(0);
    }
    b
}

/// The XMP packet without its `exif:GPS` values, as attributes
/// (` exif:GPSLatitude="…"`) or as elements (`<exif:GPSLatitude>…</…>`).
fn xmp_without_location(xmp: &[u8]) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(xmp) else {
        return xmp.to_vec();
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(p) = rest.find("exif:GPS") {
        // An element: `<exif:GPSx ...>...</exif:GPSx>` or a self-closing one.
        if rest[..p].ends_with('<') {
            let start = p - 1;
            let name_end = rest[p..]
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .map_or(rest.len(), |i| p + i);
            let name = &rest[p..name_end];
            let close = format!("</{name}>");
            out.push_str(&rest[..start]);
            let after = &rest[name_end..];
            let tag_end = after.find('>').map_or(after.len(), |i| i + 1);
            if after[..tag_end].ends_with("/>") {
                rest = &after[tag_end..];
            } else if let Some(c) = after.find(&close) {
                rest = &after[c + close.len()..];
            } else {
                rest = &after[tag_end..];
            }
            continue;
        }
        // An attribute: ` exif:GPSx="…"` (leading space too).
        let start = rest[..p].trim_end_matches(' ').len();
        let val_start = rest[p..].find('"').map(|i| p + i + 1);
        if let Some(v) = val_start
            && let Some(len) = rest[v..].find('"')
        {
            out.push_str(&rest[..start]);
            rest = &rest[v + len + 1..];
            continue;
        }
        out.push_str(&rest[..p + 8]);
        rest = &rest[p + 8..];
    }
    out.push_str(rest);
    out.into_bytes()
}

/// One directory entry: where it is, its tag, its type and its count.
type Entry = (usize, u16, u16, u32);

/// The TIFF structure's byte order and readers.
struct Tiff {
    le: bool,
}

impl Tiff {
    fn of(b: &[u8]) -> Option<Tiff> {
        match b.get(..2) {
            Some(b"II") => Some(Tiff { le: true }),
            Some(b"MM") => Some(Tiff { le: false }),
            _ => None,
        }
    }

    fn r16(&self, b: &[u8], o: usize) -> Option<u16> {
        let v: [u8; 2] = b.get(o..o + 2)?.try_into().ok()?;
        Some(if self.le {
            u16::from_le_bytes(v)
        } else {
            u16::from_be_bytes(v)
        })
    }

    fn r32(&self, b: &[u8], o: usize) -> Option<u32> {
        let v: [u8; 4] = b.get(o..o + 4)?.try_into().ok()?;
        Some(if self.le {
            u32::from_le_bytes(v)
        } else {
            u32::from_be_bytes(v)
        })
    }

    fn w16(&self, b: &mut [u8], o: usize, v: u16) {
        let v = if self.le {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        if let Some(d) = b.get_mut(o..o + 2) {
            d.copy_from_slice(&v);
        }
    }

    fn w32(&self, b: &mut [u8], o: usize, v: u32) {
        let v = if self.le {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        if let Some(d) = b.get_mut(o..o + 4) {
            d.copy_from_slice(&v);
        }
    }

    /// The entries of the directory at `ifd`: (offset of the entry, tag,
    /// type, count), and where its next-directory offset is.
    fn entries(&self, b: &[u8], ifd: usize) -> Option<(Vec<Entry>, usize)> {
        let n = self.r16(b, ifd)? as usize;
        let list = (0..n.min(512))
            .filter_map(|i| {
                let e = ifd + 2 + i * 12;
                Some((e, self.r16(b, e)?, self.r16(b, e + 2)?, self.r32(b, e + 4)?))
            })
            .collect();
        Some((list, ifd + 2 + n * 12))
    }
}

/// Removes the thumbnail (the second image directory and its data, a JPEG
/// or an uncompressed strip): it is a small copy of the picture as it was
/// shot, and a crop or a retouch would still show in it (F-13).
fn drop_thumbnail(exif: &mut [u8]) {
    let Some(t) = Tiff::of(exif) else { return };
    let Some(ifd0) = t.r32(exif, 4).map(|v| v as usize) else {
        return;
    };
    let Some((_, next)) = t.entries(exif, ifd0) else {
        return;
    };
    let Some(ifd1) = t.r32(exif, next).map(|v| v as usize).filter(|&v| v != 0) else {
        return;
    };
    let Some((entries, _)) = t.entries(exif, ifd1) else {
        return;
    };
    // The numbers an entry holds (SHORT or LONG), in the entry or where it points.
    let numbers = |tag: u16| -> Vec<usize> {
        let Some(&(e, _, ty, count)) = entries.iter().find(|e| e.1 == tag) else {
            return Vec::new();
        };
        let size = if ty == 3 { 2 } else { 4 };
        let base = if count as usize * size <= 4 {
            e + 8
        } else {
            t.r32(exif, e + 8).map_or(usize::MAX, |v| v as usize)
        };
        (0..count.min(64) as usize)
            .filter_map(|i| match ty {
                3 => t.r16(exif, base + i * 2).map(|v| v as usize),
                4 => t.r32(exif, base + i * 4).map(|v| v as usize),
                _ => None,
            })
            .collect()
    };
    let mut wipe: Vec<(usize, usize)> = Vec::new();
    // A JPEG thumbnail: where it starts and how long it is.
    if let (Some(&o), Some(&n)) = (numbers(0x0201).first(), numbers(0x0202).first()) {
        wipe.push((o, n));
    }
    // An uncompressed one: its strips.
    wipe.extend(numbers(0x0111).into_iter().zip(numbers(0x0117)));
    for (o, n) in wipe {
        if let Some(d) = exif.get_mut(o..o.saturating_add(n)) {
            d.fill(0);
        }
    }
    // Nothing points at it any more.
    t.w32(exif, next, 0);
}

/// Sets the dimension tags the EXIF block has (IFD0 width and height, and
/// the Exif directory's pixel dimensions) to the saved picture's size.
fn set_dimensions(exif: &mut [u8], w: u32, h: u32) {
    let Some(t) = Tiff::of(exif) else { return };
    let Some(ifd0) = t.r32(exif, 4).map(|v| v as usize) else {
        return;
    };
    let Some((entries, _)) = t.entries(exif, ifd0) else {
        return;
    };
    let mut sets: Vec<(usize, u16, u32)> = Vec::new();
    for &(e, tag, ty, count) in &entries {
        if count == 1 && matches!(tag, 0x0100 | 0x0101) {
            sets.push((e, ty, if tag == 0x0100 { w } else { h }));
        }
        if tag == 0x8769
            && let Some(sub) = t.r32(exif, e + 8).map(|v| v as usize)
            && let Some((sub_entries, _)) = t.entries(exif, sub)
        {
            for (se, stag, sty, scount) in sub_entries {
                if scount == 1 && matches!(stag, 0xA002 | 0xA003) {
                    sets.push((se, sty, if stag == 0xA002 { w } else { h }));
                }
            }
        }
    }
    for (e, ty, v) in sets {
        match ty {
            3 => t.w16(exif, e + 8, v.min(u16::MAX as u32) as u16),
            4 => t.w32(exif, e + 8, v),
            _ => {}
        }
    }
}

/// The EXIF block with its orientation tag (IFD0, 0x0112) set to 1.
fn upright(exif: &[u8]) -> Vec<u8> {
    let mut out = exif.to_vec();
    let le = match exif.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return out,
    };
    let rd16 = |o: usize| -> Option<u16> {
        let b: [u8; 2] = exif.get(o..o + 2)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let rd32 = |o: usize| -> Option<u32> {
        let b: [u8; 4] = exif.get(o..o + 4)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let (Some(ifd), Some(n)) = (
        rd32(4).map(|v| v as usize),
        rd32(4).and_then(|v| rd16(v as usize)),
    ) else {
        return out;
    };
    for i in 0..n as usize {
        let e = ifd + 2 + i * 12;
        if rd16(e) == Some(0x0112) && rd16(e + 2) == Some(3) && rd32(e + 4) == Some(1) {
            let one = if le {
                1u16.to_le_bytes()
            } else {
                1u16.to_be_bytes()
            };
            if e + 10 <= out.len() {
                out[e + 8..e + 10].copy_from_slice(&one);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// JPEG: APP1 segments
// ---------------------------------------------------------------------------

/// The segments after SOI up to the scan: (marker, payload range).
fn jpeg_segments(bytes: &[u8]) -> Vec<(u8, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let mut i = 2;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            break;
        }
        let m = bytes[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            break;
        }
        out.push((m, i + 4..i + 2 + len));
        i += 2 + len;
    }
    out
}

fn read_jpeg(bytes: &[u8]) -> Metadata {
    let mut m = Metadata::default();
    for (marker, r) in jpeg_segments(bytes) {
        if marker != 0xE1 {
            continue;
        }
        let p = &bytes[r];
        if m.exif.is_none() && p.starts_with(b"Exif\0\0") {
            m.exif = Some(p[6..].to_vec());
        } else if m.xmp.is_none() && p.starts_with(XMP_NS) {
            m.xmp = Some(p[XMP_NS.len()..].to_vec());
        }
    }
    m
}

fn app1(out: &mut Vec<u8>, head: &[u8], body: &[u8]) {
    let n = head.len() + body.len() + 2;
    if n > 0xFFFF {
        return; // too big for one segment; left out
    }
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&(n as u16).to_be_bytes());
    out.extend_from_slice(head);
    out.extend_from_slice(body);
}

fn write_jpeg(bytes: Vec<u8>, m: &Metadata) -> Vec<u8> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return bytes;
    }
    // After SOI, and after a JFIF APP0 (which the standard wants first).
    let at = match jpeg_segments(&bytes).first() {
        Some((0xE0, r)) => r.end,
        _ => 2,
    };
    let mut segs = Vec::new();
    if let Some(e) = &m.exif {
        app1(&mut segs, b"Exif\0\0", e);
    }
    if let Some(x) = &m.xmp {
        app1(&mut segs, XMP_NS, x);
    }
    let mut out = Vec::with_capacity(bytes.len() + segs.len());
    out.extend_from_slice(&bytes[..at]);
    out.extend_from_slice(&segs);
    out.extend_from_slice(&bytes[at..]);
    out
}

// ---------------------------------------------------------------------------
// PNG: eXIf and iTXt chunks
// ---------------------------------------------------------------------------

/// The chunks: (type, data range).
fn png_chunks(bytes: &[u8]) -> Vec<([u8; 4], std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let mut i = 8;
    while i + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize;
        let kind: [u8; 4] = bytes[i + 4..i + 8].try_into().unwrap();
        let Some(end) = (i + 8).checked_add(len) else {
            break;
        };
        if end + 4 > bytes.len() {
            break;
        }
        out.push((kind, i + 8..end));
        if &kind == b"IEND" {
            break;
        }
        i = end + 4;
    }
    out
}

fn read_png(bytes: &[u8]) -> Metadata {
    let mut m = Metadata::default();
    for (kind, r) in png_chunks(bytes) {
        let d = &bytes[r];
        match &kind {
            b"eXIf" if m.exif.is_none() => m.exif = Some(d.to_vec()),
            b"iTXt" if m.xmp.is_none() => {
                // keyword \0 flag method language \0 translated \0 text
                let Some(k) = d.iter().position(|&b| b == 0) else {
                    continue;
                };
                if &d[..k] != XMP_KEYWORD || d.len() < k + 3 {
                    continue;
                }
                let (flag, rest) = (d[k + 1], &d[k + 3..]);
                let Some(l) = rest.iter().position(|&b| b == 0) else {
                    continue;
                };
                let rest = &rest[l + 1..];
                let Some(t) = rest.iter().position(|&b| b == 0) else {
                    continue;
                };
                if flag == 0 {
                    m.xmp = Some(rest[t + 1..].to_vec());
                }
            }
            _ => {}
        }
    }
    m
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn write_png(bytes: Vec<u8>, m: &Metadata) -> Vec<u8> {
    // Right after IHDR.
    let Some((kind, r)) = png_chunks(&bytes).first().cloned() else {
        return bytes;
    };
    if &kind != b"IHDR" {
        return bytes;
    }
    let at = r.end + 4;
    let mut chunks = Vec::new();
    if let Some(e) = &m.exif {
        png_chunk(&mut chunks, b"eXIf", e);
    }
    if let Some(x) = &m.xmp {
        let mut d = XMP_KEYWORD.to_vec();
        d.extend_from_slice(&[0, 0, 0, 0, 0]); // \0, uncompressed, method, lang \0, translated \0
        d.extend_from_slice(x);
        png_chunk(&mut chunks, b"iTXt", &d);
    }
    let mut out = Vec::with_capacity(bytes.len() + chunks.len());
    out.extend_from_slice(&bytes[..at]);
    out.extend_from_slice(&chunks);
    out.extend_from_slice(&bytes[at..]);
    out
}

// ---------------------------------------------------------------------------
// WebP: EXIF and XMP chunks in the extended (VP8X) container
// ---------------------------------------------------------------------------

/// The chunks: (fourcc, data range), without padding.
fn webp_chunks(bytes: &[u8]) -> Vec<([u8; 4], std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let id: [u8; 4] = bytes[i..i + 4].try_into().unwrap();
        let n =
            u32::from_le_bytes([bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]]) as usize;
        let Some(end) = (i + 8).checked_add(n) else {
            break;
        };
        if end > bytes.len() {
            break;
        }
        out.push((id, i + 8..end));
        i = end + (n & 1);
    }
    out
}

fn read_webp(bytes: &[u8]) -> Metadata {
    let mut m = Metadata::default();
    for (id, r) in webp_chunks(bytes) {
        let d = &bytes[r];
        match &id {
            b"EXIF" if m.exif.is_none() => {
                // Some writers keep JPEG's prefix in the chunk.
                let d = d.strip_prefix(b"Exif\0\0").unwrap_or(d);
                m.exif = Some(d.to_vec());
            }
            b"XMP " if m.xmp.is_none() => m.xmp = Some(d.to_vec()),
            _ => {}
        }
    }
    m
}

/// The canvas size and whether there is transparency, from the first
/// chunk: a VP8X header, a lossless VP8L header or a lossy VP8 key frame.
fn webp_canvas(bytes: &[u8], id: &[u8; 4], d: &[u8]) -> Option<(u32, u32, bool)> {
    let _ = bytes;
    match id {
        b"VP8X" if d.len() >= 10 => {
            let w = u32::from_le_bytes([d[4], d[5], d[6], 0]) + 1;
            let h = u32::from_le_bytes([d[7], d[8], d[9], 0]) + 1;
            Some((w, h, d[0] & 0x10 != 0))
        }
        b"VP8L" if d.len() >= 5 && d[0] == 0x2f => {
            let v = u32::from_le_bytes([d[1], d[2], d[3], d[4]]);
            Some((
                (v & 0x3fff) + 1,
                ((v >> 14) & 0x3fff) + 1,
                (v >> 28) & 1 == 1,
            ))
        }
        b"VP8 " if d.len() >= 10 && d[3..6] == [0x9d, 0x01, 0x2a] => {
            let w = u16::from_le_bytes([d[6], d[7]]) & 0x3fff;
            let h = u16::from_le_bytes([d[8], d[9]]) & 0x3fff;
            Some((w as u32, h as u32, false))
        }
        _ => None,
    }
}

fn webp_chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

fn write_webp(bytes: Vec<u8>, m: &Metadata) -> Vec<u8> {
    let chunks = webp_chunks(&bytes);
    let Some((first, r)) = chunks.first() else {
        return bytes;
    };
    let Some((w, h, alpha)) = webp_canvas(&bytes, first, &bytes[r.clone()]) else {
        return bytes;
    };
    let mut flags = if first == b"VP8X" { bytes[r.start] } else { 0 };
    if alpha {
        flags |= 0x10;
    }
    if m.exif.is_some() {
        flags |= 0x08;
    }
    if m.xmp.is_some() {
        flags |= 0x04;
    }
    let mut body = Vec::with_capacity(bytes.len() + 64);
    body.extend_from_slice(b"WEBP");
    let mut vp8x = vec![flags, 0, 0, 0];
    vp8x.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
    vp8x.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
    webp_chunk(&mut body, b"VP8X", &vp8x);
    for (id, r) in &chunks {
        if matches!(id, b"VP8X" | b"EXIF" | b"XMP ") {
            continue;
        }
        webp_chunk(&mut body, id, &bytes[r.clone()]);
    }
    if let Some(e) = &m.exif {
        webp_chunk(&mut body, b"EXIF", e);
    }
    if let Some(x) = &m.xmp {
        webp_chunk(&mut body, b"XMP ", x);
    }
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// A camera-like EXIF block with a GPS directory, for tests elsewhere.
#[cfg(test)]
pub fn tests_exif_with_gps() -> Vec<u8> {
    tests::exif_with_gps(true)
}

#[cfg(test)]
mod tests {
    use super::super::{Format, encode, encode_rgba, encode_webp, load_bytes, load_bytes_rgba};
    use super::*;
    use crate::core::{Image, Mask};

    /// An EXIF block: little-endian TIFF with Orientation and Artist.
    fn exif(le: bool, orientation: u16) -> Vec<u8> {
        let artist = b"Test Owner\0";
        let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let mut t = if le { b"II".to_vec() } else { b"MM".to_vec() };
        t.extend_from_slice(&w16(42));
        t.extend_from_slice(&w32(8));
        t.extend_from_slice(&w16(2));
        // Orientation, SHORT, 1
        t.extend_from_slice(&w16(0x0112));
        t.extend_from_slice(&w16(3));
        t.extend_from_slice(&w32(1));
        t.extend_from_slice(&w16(orientation));
        t.extend_from_slice(&[0, 0]);
        // Artist, ASCII, at offset 8 + 2 + 24 + 4 = 38
        t.extend_from_slice(&w16(0x013B));
        t.extend_from_slice(&w16(2));
        t.extend_from_slice(&w32(artist.len() as u32));
        t.extend_from_slice(&w32(38));
        t.extend_from_slice(&w32(0));
        t.extend_from_slice(artist);
        t
    }

    /// An EXIF block shaped like a camera's: IFD0 (Artist, the Exif
    /// directory), the Exif directory (PixelXDimension 6000, PixelYDimension
    /// 4000) and a second directory with a JPEG thumbnail of 64 bytes of
    /// 0xAB (the picture as it was shot).
    fn exif_with_thumbnail(le: bool) -> Vec<u8> {
        let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let artist = b"Test Owner\0";
        let ifd0_len = 2 + 2 * 12 + 4;
        let off_artist = 8 + ifd0_len;
        let off_exif = off_artist + artist.len();
        let exif_len = 2 + 2 * 12 + 4;
        let off_ifd1 = off_exif + exif_len;
        let ifd1_len = 2 + 3 * 12 + 4;
        let off_thumb = off_ifd1 + ifd1_len;
        let mut t = if le { b"II".to_vec() } else { b"MM".to_vec() };
        t.extend_from_slice(&w16(42));
        t.extend_from_slice(&w32(8));
        // IFD0: Artist, ExifIFD pointer.
        t.extend_from_slice(&w16(2));
        for (tag, ty, count, val) in [
            (0x013B, 2, artist.len() as u32, off_artist as u32),
            (0x8769, 4, 1, off_exif as u32),
        ] {
            t.extend_from_slice(&w16(tag));
            t.extend_from_slice(&w16(ty));
            t.extend_from_slice(&w32(count));
            t.extend_from_slice(&w32(val));
        }
        t.extend_from_slice(&w32(off_ifd1 as u32));
        t.extend_from_slice(artist);
        // The Exif directory: the dimensions of the picture as shot.
        t.extend_from_slice(&w16(2));
        for (tag, val) in [(0xA002u16, 6000u32), (0xA003, 4000)] {
            t.extend_from_slice(&w16(tag));
            t.extend_from_slice(&w16(4));
            t.extend_from_slice(&w32(1));
            t.extend_from_slice(&w32(val));
        }
        t.extend_from_slice(&w32(0));
        // IFD1: compression 6 (JPEG), where the thumbnail is, how long.
        t.extend_from_slice(&w16(3));
        t.extend_from_slice(&w16(0x0103));
        t.extend_from_slice(&w16(3));
        t.extend_from_slice(&w32(1));
        t.extend_from_slice(&w16(6));
        t.extend_from_slice(&[0, 0]);
        t.extend_from_slice(&w16(0x0201));
        t.extend_from_slice(&w16(4));
        t.extend_from_slice(&w32(1));
        t.extend_from_slice(&w32(off_thumb as u32));
        t.extend_from_slice(&w16(0x0202));
        t.extend_from_slice(&w16(4));
        t.extend_from_slice(&w32(1));
        t.extend_from_slice(&w32(64));
        t.extend_from_slice(&w32(0));
        t.extend_from_slice(&[0xAB; 64]);
        t
    }

    fn picture() -> (Image, Mask) {
        let mut img = Image::new(12, 7, [20, 120, 220]);
        img.set(3, 3, [255, 0, 0]);
        let mut mask = Mask::full(12, 7);
        mask.data[5] = 30;
        (img, mask)
    }

    /// F-13: the details go into a JPEG, PNG and WebP (lossless, lossy,
    /// with transparency) and come back, with the orientation reset; the
    /// pixels are unharmed.
    #[test]
    fn details_round_trip_through_jpeg_png_and_webp() {
        let (img, mask) = picture();
        let m = Metadata {
            exif: Some(exif(true, 6)),
            xmp: Some(b"<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF/></x:xmpmeta>".to_vec()),
        };
        let want = Metadata {
            exif: Some(exif(true, 1)),
            xmp: m.xmp.clone(),
        };
        let files: Vec<(Format, Vec<u8>, bool)> = vec![
            (Format::Jpeg, encode(&img, Format::Jpeg).unwrap(), false),
            (Format::Png, encode(&img, Format::Png).unwrap(), false),
            (
                Format::Png,
                encode_rgba(&img, &mask, Format::Png).unwrap(),
                true,
            ),
            (Format::WebP, encode(&img, Format::WebP).unwrap(), false),
            (
                Format::WebP,
                encode_rgba(&img, &mask, Format::WebP).unwrap(),
                true,
            ),
            (Format::WebP, encode_webp(&img, None, 80).unwrap(), false),
            (
                Format::WebP,
                encode_webp(&img, Some(&mask), 80).unwrap(),
                true,
            ),
        ];
        for (i, (f, bytes, transparent)) in files.into_iter().enumerate() {
            let plain = load_bytes_rgba(&bytes, None).unwrap();
            let with = write(bytes.clone(), f, &m);
            assert!(with.len() > bytes.len(), "{i}: {f:?} grew");
            assert_eq!(read(&with), want, "{i}: {f:?} reads back");
            let (c, a) = load_bytes_rgba(&with, None).unwrap();
            assert_eq!(c.px, plain.0.px, "{i}: {f:?} pixels");
            assert_eq!(a.is_some(), transparent, "{i}: {f:?} transparency");
            assert_eq!(a, plain.1, "{i}: {f:?} mask");
            // Writing again does not double anything.
            assert_eq!(read(&write(with.clone(), f, &m)), want);
        }
        // A JPEG keeps its JFIF segment first.
        let jpeg = write(encode(&img, Format::Jpeg).unwrap(), Format::Jpeg, &m);
        let segs = jpeg_segments(&jpeg);
        if segs.iter().any(|(k, _)| *k == 0xE0) {
            assert_eq!(segs[0].0, 0xE0);
        }
        assert!(segs.iter().any(|(k, _)| *k == 0xE1));
        assert_eq!(
            read(&encode(&img, Format::Jpeg).unwrap()),
            Metadata::default()
        );
    }

    #[test]
    fn orientation_is_reset_in_both_byte_orders() {
        assert_eq!(upright(&exif(true, 8)), exif(true, 1));
        assert_eq!(upright(&exif(false, 3)), exif(false, 1));
        assert_eq!(upright(b"II*\0\x08\0\0\0"), b"II*\0\x08\0\0\0");
        assert_eq!(upright(b"xx"), b"xx");
    }

    #[test]
    fn other_formats_keep_nothing_and_damage_does_not_panic() {
        let (img, _) = picture();
        let m = Metadata {
            exif: Some(exif(true, 1)),
            xmp: None,
        };
        for f in [
            Format::Tiff,
            Format::Bmp,
            Format::Gif,
            Format::Targa,
            Format::Pcx,
        ] {
            let bytes = encode(&img, f).unwrap();
            assert_eq!(write(bytes.clone(), f, &m), bytes, "{f:?}");
            assert!(!keeps(f));
            assert_eq!(read(&bytes), Metadata::default(), "{f:?}");
        }
        assert_eq!(write(vec![1, 2, 3], Format::Png, &m), vec![1, 2, 3]);
        let jpeg = write(encode(&img, Format::Jpeg).unwrap(), Format::Jpeg, &m);
        let png = write(encode(&img, Format::Png).unwrap(), Format::Png, &m);
        let webp = write(encode(&img, Format::WebP).unwrap(), Format::WebP, &m);
        for file in [jpeg, png, webp] {
            for cut in [
                0,
                1,
                2,
                3,
                5,
                8,
                11,
                12,
                13,
                20,
                29,
                30,
                31,
                file.len() / 2,
                file.len() - 1,
            ] {
                let _ = read(&file[..cut.min(file.len())]);
                let _ = write(file[..cut.min(file.len())].to_vec(), Format::WebP, &m);
                let _ = write(file[..cut.min(file.len())].to_vec(), Format::Png, &m);
                let _ = write(file[..cut.min(file.len())].to_vec(), Format::Jpeg, &m);
            }
        }
        assert!(
            load_bytes(
                &write(encode(&img, Format::Png).unwrap(), Format::Png, &m),
                None
            )
            .is_ok()
        );
    }

    /// QA: a few thousand deterministic mutations (flipped bytes, cuts,
    /// duplicated and shifted runs) of files that carry details never make
    /// the reader or the writer panic or hang, and what the writer makes
    /// from a mutated file is still read without a panic.
    #[test]
    fn mutated_files_never_panic() {
        let (img, mask) = picture();
        let m = Metadata {
            exif: Some(exif(true, 6)),
            xmp: Some(b"<x:xmpmeta/>".to_vec()),
        };
        let seeds: Vec<(Format, Vec<u8>)> = vec![
            (
                Format::Jpeg,
                write(encode(&img, Format::Jpeg).unwrap(), Format::Jpeg, &m),
            ),
            (
                Format::Png,
                write(encode(&img, Format::Png).unwrap(), Format::Png, &m),
            ),
            (
                Format::WebP,
                write(encode(&img, Format::WebP).unwrap(), Format::WebP, &m),
            ),
            (
                Format::WebP,
                write(
                    encode_rgba(&img, &mask, Format::WebP).unwrap(),
                    Format::WebP,
                    &m,
                ),
            ),
            (
                Format::WebP,
                write(encode_webp(&img, None, 70).unwrap(), Format::WebP, &m),
            ),
        ];
        let mut state = 0x2545F4914F6CDD1Du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for (format, bytes) in &seeds {
            for _ in 0..1500 {
                let mut b = bytes.clone();
                for _ in 0..1 + next() % 4 {
                    let at = (next() as usize) % b.len();
                    match next() % 5 {
                        0 => b[at] ^= 1 << (next() % 8),
                        1 => b[at] = (next() & 0xFF) as u8,
                        2 => b.truncate(at.max(1)),
                        3 => {
                            let end = (at + 1 + (next() as usize) % 16).min(b.len());
                            let run = b[at..end].to_vec();
                            b.splice(at..at, run);
                        }
                        _ => {
                            let n = (next() as usize) % 8;
                            b.drain(at..(at + n).min(b.len()));
                        }
                    }
                    if b.is_empty() {
                        b.push(0);
                    }
                }
                let got = read(&b);
                let _ = write(b.clone(), *format, &got);
                let _ = write(b.clone(), Format::Jpeg, &m);
                let _ = write(b.clone(), Format::Png, &m);
                let _ = write(b, Format::WebP, &m);
            }
        }
    }

    /// F-13 (#507): a saved file's EXIF keeps its details but not the
    /// thumbnail of the picture as it was shot (a crop or a retouch would
    /// show in it), and its dimension tags are the saved picture's.
    #[test]
    fn the_exif_thumbnail_is_dropped_and_the_dimensions_are_the_saved_ones() {
        let (img, _) = picture();
        for le in [true, false] {
            let m = Metadata {
                exif: Some(exif_with_thumbnail(le)),
                xmp: None,
            };
            assert!(
                m.exif
                    .as_ref()
                    .unwrap()
                    .windows(64)
                    .any(|w| w == [0xAB; 64])
            );
            for (format, bytes) in [
                (Format::Jpeg, encode(&img, Format::Jpeg).unwrap()),
                (Format::Png, encode(&img, Format::Png).unwrap()),
            ] {
                let out = write(bytes, format, &m);
                let got = read(&out).exif.expect("the details are kept");
                assert!(
                    !got.windows(16).any(|w| w == [0xAB; 16]),
                    "{format:?} le={le}: the thumbnail's bytes are gone"
                );
                assert!(
                    got.windows(10).any(|w| w == b"Test Owner"),
                    "the artist stays"
                );
                // The dimension tags say 12 x 7 (the picture), not 6000 x 4000.
                let t = Tiff::of(&got).unwrap();
                let ifd0 = t.r32(&got, 4).unwrap() as usize;
                let (entries, next) = t.entries(&got, ifd0).unwrap();
                assert_eq!(t.r32(&got, next), Some(0), "no second directory");
                let sub = entries.iter().find(|e| e.1 == 0x8769).unwrap();
                let sub_at = t.r32(&got, sub.0 + 8).unwrap() as usize;
                let (sub_entries, _) = t.entries(&got, sub_at).unwrap();
                let val = |tag: u16| {
                    let e = sub_entries.iter().find(|e| e.1 == tag).unwrap();
                    t.r32(&got, e.0 + 8)
                };
                assert_eq!(
                    (val(0xA002), val(0xA003)),
                    (Some(12), Some(7)),
                    "{format:?} le={le}"
                );
            }
        }
        // The thumbnails an editor stored in the XMP packet go too; the rest stays.
        let xmp = b"<x:xmpmeta><rdf:Description><dc:subject>holiday</dc:subject><xmp:Thumbnails><rdf:Alt><rdf:li><xmpGImg:image>/9j/4AAQSkZJRgABAQ</xmpGImg:image></rdf:li></rdf:Alt></xmp:Thumbnails><xmp:Rating>4</xmp:Rating></rdf:Description></x:xmpmeta>".to_vec();
        let out = write(
            encode(&img, Format::Jpeg).unwrap(),
            Format::Jpeg,
            &Metadata {
                exif: None,
                xmp: Some(xmp),
            },
        );
        let got = String::from_utf8(read(&out).xmp.unwrap()).unwrap();
        assert!(
            !got.contains("Thumbnails") && !got.contains("xmpGImg") && !got.contains("/9j/"),
            "{got}"
        );
        assert!(
            got.contains("holiday") && got.contains("<xmp:Rating>4</xmp:Rating>"),
            "{got}"
        );
        // An EXIF block with no thumbnail, or damaged, is left alone.
        let plain = exif(true, 6);
        let (img, _) = picture();
        let out = write(
            encode(&img, Format::Jpeg).unwrap(),
            Format::Jpeg,
            &Metadata {
                exif: Some(plain),
                xmp: None,
            },
        );
        assert!(read(&out).exif.is_some());
        let junk = Metadata {
            exif: Some(vec![b'I', b'I', 42, 0, 255, 255, 255, 255]),
            xmp: None,
        };
        let _ = write(encode(&img, Format::Jpeg).unwrap(), Format::Jpeg, &junk);
    }

    /// An EXIF block with a GPS directory: IFD0 (Artist, GPS pointer), the GPS
    /// directory (latitude ref, latitude as three rationals out of line).
    pub(super) fn exif_with_gps(le: bool) -> Vec<u8> {
        let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let artist = b"Test Owner\0";
        let off_artist = 8 + 2 + 2 * 12 + 4;
        let off_gps = off_artist + artist.len();
        let off_lat = off_gps + 2 + 2 * 12 + 4;
        let mut t = if le { b"II".to_vec() } else { b"MM".to_vec() };
        t.extend_from_slice(&w16(42));
        t.extend_from_slice(&w32(8));
        t.extend_from_slice(&w16(2));
        for (tag, ty, count, val) in [
            (0x013B, 2, artist.len() as u32, off_artist as u32),
            (0x8825, 4, 1, off_gps as u32),
        ] {
            t.extend_from_slice(&w16(tag));
            t.extend_from_slice(&w16(ty));
            t.extend_from_slice(&w32(count));
            t.extend_from_slice(&w32(val));
        }
        t.extend_from_slice(&w32(0));
        t.extend_from_slice(artist);
        t.extend_from_slice(&w16(2));
        t.extend_from_slice(&w16(1));
        t.extend_from_slice(&w16(2));
        t.extend_from_slice(&w32(2));
        t.extend_from_slice(b"N\0\0\0");
        t.extend_from_slice(&w16(2));
        t.extend_from_slice(&w16(5));
        t.extend_from_slice(&w32(3));
        t.extend_from_slice(&w32(off_lat as u32));
        t.extend_from_slice(&w32(0));
        for v in [48u32, 1, 51, 1, 1234, 100] {
            t.extend_from_slice(&w32(v));
        }
        t
    }

    /// #636: the place is taken out of the EXIF block and the XMP packet, with
    /// the coordinates' bytes; the rest is kept and still reads.
    #[test]
    fn the_location_is_taken_out_and_the_rest_kept() {
        for le in [true, false] {
            let m = Metadata {
                exif: Some(exif_with_gps(le)),
                xmp: Some(b"<x:xmpmeta><rdf:Description exif:GPSLatitude=\"48,51N\" dc:creator=\"A\"><exif:GPSLongitude>2,21E</exif:GPSLongitude><exif:GPSAltitude/><dc:title>t</dc:title></rdf:Description></x:xmpmeta>".to_vec()),
            };
            assert!(has_location(&m));
            let n = without_location(&m);
            assert!(!has_location(&n), "{le}");
            let e = n.exif.as_deref().unwrap();
            let t = Tiff::of(e).unwrap();
            let (list, _) = t.entries(e, t.r32(e, 4).unwrap() as usize).unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].1, 0x013B, "the artist stays");
            let off = t.r32(e, list[0].0 + 8).unwrap() as usize;
            assert_eq!(&e[off..off + 10], b"Test Owner");
            // No rational of the latitude is left anywhere in the block.
            let lat: Vec<u8> = [48u32, 1, 51, 1]
                .iter()
                .flat_map(|v| if le { v.to_le_bytes() } else { v.to_be_bytes() })
                .collect();
            assert!(!e.windows(lat.len()).any(|w| w == lat.as_slice()), "{le}");
            let x = String::from_utf8(n.xmp.unwrap()).unwrap();
            assert!(!x.contains("GPS"), "{x}");
            assert!(
                x.contains("dc:creator=\"A\"") && x.contains("<dc:title>t</dc:title>"),
                "{x}"
            );
        }
        // Nothing to take out: the same bytes.
        let plain = Metadata {
            exif: Some(exif(true, 1)),
            xmp: None,
        };
        assert!(!has_location(&plain));
        assert_eq!(without_location(&plain), plain);
    }

    /// #636: Export keeps the place through JPEG, PNG and WebP, and with
    /// strip_location leaves it out while the camera and copyright stay; with
    /// strip_metadata nothing stays.
    #[test]
    fn export_keeps_or_drops_the_location_in_each_format() {
        use crate::engine::layers::Stack;
        let mut stack = Stack::new(Image::new(24, 16, [90, 120, 150]));
        stack.metadata = Metadata {
            exif: Some(exif_with_gps(true)),
            xmp: None,
        };
        for f in [Format::Jpeg, Format::Png, Format::WebP] {
            let mut e = super::super::Export::PRESETS[0].1;
            e.format = f;
            e.strip_metadata = false;
            e.strip_location = false;
            let kept = read(&super::super::export(&stack, &e).unwrap());
            assert!(has_location(&kept), "{f:?} keeps the place");
            e.strip_location = true;
            let cut = read(&super::super::export(&stack, &e).unwrap());
            assert!(
                !has_location(&cut) && cut.exif.is_some(),
                "{f:?} drops only the place"
            );
            e.strip_metadata = true;
            let none = read(&super::super::export(&stack, &e).unwrap());
            assert!(none.is_empty(), "{f:?} drops everything");
        }
    }
}

//! Embedded color profiles (docs/requirements/formats.md, F-4): a picture
//! tagged Adobe RGB, Display P3 or another matrix/curve RGB profile keeps
//! its numbers and its profile when it is opened as a picture; it is
//! converted to sRGB for the screen, and where a picture is read only to be
//! used (placed, compared, shown to a model) it is converted when read.
//! Profiles built from lookup tables (some scanners, CMYK) are left as they
//! are.

use image::DynamicImage;
use std::cell::Cell;

thread_local! {
    /// Reading a picture to open it: its profile is kept, not applied.
    static KEEP: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` (a read of a picture) keeping the picture's own profile instead
/// of converting its pixels to sRGB.
pub fn keeping<T>(f: impl FnOnce() -> T) -> T {
    let before = KEEP.with(|k| k.replace(true));
    let out = f();
    KEEP.with(|k| k.set(before));
    out
}

/// Whether a read converts a picture to sRGB (not inside [`keeping`]).
pub fn converts() -> bool {
    !KEEP.with(|k| k.get())
}

/// Whether `profile` is an RGB matrix/curve profile that is not sRGB, so a
/// picture tagged with it is kept in it.
pub fn is_wide(profile: &[u8]) -> bool {
    ToSrgb::from_profile(profile).is_some()
}

/// The profile's name as it gives it (its `desc` tag), or `None`.
pub fn name(p: &[u8]) -> Option<String> {
    let t = tag(p, b"desc")?;
    match t.get(..4)? {
        // An ASCII count and text.
        b"desc" => {
            let n = be32(t, 8)? as usize;
            let text = t.get(12..12 + n.saturating_sub(1))?;
            Some(String::from_utf8_lossy(text).trim().to_string())
        }
        // Several languages: the first, UTF-16.
        b"mluc" => {
            let len = be32(t, 20)? as usize;
            let off = be32(t, 24)? as usize;
            let raw = t.get(off..off + len)?;
            let units: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            Some(String::from_utf16_lossy(&units).trim().to_string())
        }
        _ => None,
    }
    .filter(|n| !n.is_empty())
}

/// XYZ (D50) to linear sRGB, Bradford-adapted.
const XYZ_D50_TO_SRGB: [[f64; 3]; 3] = [
    [3.1338561, -1.6168667, -0.4906146],
    [-0.9787684, 1.9161415, 0.0334540],
    [0.0719453, -0.2289914, 1.4052427],
];

/// A conversion from a profile's RGB to sRGB.
pub struct ToSrgb {
    /// Per channel: the stored 8-bit value to linear light.
    linear: [[f32; 256]; 3],
    /// Linear light of the profile's channels to linear sRGB.
    m: [[f32; 3]; 3],
    /// sRGB's curve, linear light 0..1 in [`ENCODE_STEPS`] steps to 0..255.
    encode: Vec<u8>,
}

/// Table size of the encoding curve: one step is under half a level even
/// where the curve is steepest.
const ENCODE_STEPS: usize = 8192;

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// An s15Fixed16 number.
fn fixed(b: &[u8], at: usize) -> Option<f64> {
    Some(be32(b, at)? as i32 as f64 / 65536.0)
}

/// The bytes of the tag `sig`.
fn tag<'a>(p: &'a [u8], sig: &[u8; 4]) -> Option<&'a [u8]> {
    let n = be32(p, 128)? as usize;
    for i in 0..n.min(100) {
        let e = 132 + i * 12;
        if p.get(e..e + 4)? == sig {
            let off = be32(p, e + 4)? as usize;
            let len = be32(p, e + 8)? as usize;
            return p.get(off..off.checked_add(len)?);
        }
    }
    None
}

fn xyz(t: &[u8]) -> Option<[f64; 3]> {
    if t.get(0..4)? != b"XYZ " {
        return None;
    }
    Some([fixed(t, 8)?, fixed(t, 12)?, fixed(t, 16)?])
}

/// A tone curve as the 256 linear values of the stored levels.
fn curve(t: &[u8]) -> Option<[f32; 256]> {
    let mut out = [0f32; 256];
    match t.get(0..4)? {
        b"curv" => {
            let n = be32(t, 8)? as usize;
            for (i, o) in out.iter_mut().enumerate() {
                let x = i as f64 / 255.0;
                *o = match n {
                    0 => x,
                    1 => x.powf(be16(t, 12)? as f64 / 256.0),
                    _ => {
                        let pos = x * (n - 1) as f64;
                        let k = (pos.floor() as usize).min(n - 2);
                        let a = be16(t, 12 + 2 * k)? as f64 / 65535.0;
                        let b = be16(t, 12 + 2 * (k + 1))? as f64 / 65535.0;
                        a + (b - a) * (pos - k as f64)
                    }
                } as f32;
            }
        }
        b"para" => {
            let kind = be16(t, 8)?;
            let n = [1, 3, 4, 5, 7].get(kind as usize).copied()?;
            let p: Vec<f64> = (0..n)
                .map(|i| fixed(t, 12 + 4 * i))
                .collect::<Option<_>>()?;
            let (g, a, b, c, d, e, f) = (
                p[0],
                *p.get(1).unwrap_or(&1.0),
                *p.get(2).unwrap_or(&0.0),
                *p.get(3).unwrap_or(&0.0),
                *p.get(4).unwrap_or(&0.0),
                *p.get(5).unwrap_or(&0.0),
                *p.get(6).unwrap_or(&0.0),
            );
            for (i, o) in out.iter_mut().enumerate() {
                let x = i as f64 / 255.0;
                let y = match kind {
                    0 => x.powf(g),
                    1 => {
                        if x >= -b / a {
                            (a * x + b).powf(g)
                        } else {
                            0.0
                        }
                    }
                    2 => {
                        if x >= -b / a {
                            (a * x + b).powf(g) + c
                        } else {
                            c
                        }
                    }
                    3 => {
                        if x >= d {
                            (a * x + b).powf(g)
                        } else {
                            c * x
                        }
                    }
                    _ => {
                        if x >= d {
                            (a * x + b).powf(g) + e
                        } else {
                            c * x + f
                        }
                    }
                };
                *o = y.clamp(0.0, 1.0) as f32;
            }
        }
        _ => return None,
    }
    Some(out)
}

fn srgb_encode(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn k_on_all(k: [f32; 256]) -> [[f32; 256]; 3] {
    [k, k, k]
}

impl ToSrgb {
    /// The conversion for an RGB matrix/curve profile or a gray curve
    /// profile (a gray level is the same on all three channels), or None
    /// when the profile is neither, or already is sRGB (nothing to do).
    pub fn from_profile(p: &[u8]) -> Option<ToSrgb> {
        if p.get(36..40)? != b"acsp" {
            return None;
        }
        let (linear, m) = match p.get(16..20)? {
            b"RGB " => {
                let r = xyz(tag(p, b"rXYZ")?)?;
                let g = xyz(tag(p, b"gXYZ")?)?;
                let b = xyz(tag(p, b"bXYZ")?)?;
                let linear = [
                    curve(tag(p, b"rTRC")?)?,
                    curve(tag(p, b"gTRC")?)?,
                    curve(tag(p, b"bTRC")?)?,
                ];
                // Column j of the profile's matrix is its j-th primary.
                let cols = [r, g, b];
                let mut m = [[0f32; 3]; 3];
                for (i, row) in XYZ_D50_TO_SRGB.iter().enumerate() {
                    for (j, col) in cols.iter().enumerate() {
                        let v: f64 = (0..3).map(|k| row[k] * col[k]).sum();
                        m[i][j] = v as f32;
                    }
                }
                (linear, m)
            }
            b"GRAY" => {
                let k = curve(tag(p, b"kTRC")?)?;
                (
                    k_on_all(k),
                    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                )
            }
            _ => return None,
        };
        let encode = (0..=ENCODE_STEPS)
            .map(|i| (srgb_encode(i as f64 / ENCODE_STEPS as f64) * 255.0).round() as u8)
            .collect();
        let t = ToSrgb { linear, m, encode };
        // Already sRGB, or close enough that no level would change by more
        // than one: leave the pixels alone.
        let mut worst = 0u8;
        for v in (0..256).step_by(5) {
            let out = t.pixel([v as u8, (255 - v) as u8, (v / 2) as u8]);
            for (a, b) in out.iter().zip([v as u8, (255 - v) as u8, (v / 2) as u8]) {
                worst = worst.max(a.abs_diff(b));
            }
        }
        (worst > 1).then_some(t)
    }

    /// Linear light of the profile's channels to linear sRGB, unclipped
    /// (above 1 brighter than white, below 0 outside sRGB's colors).
    pub fn linear_to_srgb(&self, l: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| self.m[i][0] * l[0] + self.m[i][1] * l[1] + self.m[i][2] * l[2])
    }

    pub fn pixel(&self, rgb: [u8; 3]) -> [u8; 3] {
        let l = [
            self.linear[0][rgb[0] as usize],
            self.linear[1][rgb[1] as usize],
            self.linear[2][rgb[2] as usize],
        ];
        std::array::from_fn(|i| {
            let v = self.m[i][0] * l[0] + self.m[i][1] * l[1] + self.m[i][2] * l[2];
            self.encode[(v.clamp(0.0, 1.0) * ENCODE_STEPS as f32 + 0.5) as usize]
        })
    }

    /// A 16-bit sample's stored value to linear light, between the table's
    /// entries.
    fn linear16(&self, c: usize, v: u16) -> f32 {
        let x = v as f32 * (255.0 / 65535.0);
        let k = (x as usize).min(254);
        let t = x - k as f32;
        self.linear[c][k] + (self.linear[c][k + 1] - self.linear[c][k]) * t
    }

    /// A 16-bit sample converted to sRGB.
    pub fn pixel16(&self, rgb: [u16; 3]) -> [u16; 3] {
        let l = [0, 1, 2].map(|c| self.linear16(c, rgb[c]));
        std::array::from_fn(|i| {
            let v = self.m[i][0] * l[0] + self.m[i][1] * l[1] + self.m[i][2] * l[2];
            (srgb_encode(v as f64) * 65535.0).round() as u16
        })
    }

    /// The picture in sRGB (transparency kept).
    pub fn apply(&self, img: DynamicImage) -> DynamicImage {
        let mut rgba = img.to_rgba8();
        // A small cache: neighboring pixels are often equal.
        let mut last: Option<([u8; 3], [u8; 3])> = None;
        for p in rgba.pixels_mut() {
            let c = [p[0], p[1], p[2]];
            let out = match last {
                Some((from, to)) if from == c => to,
                _ => {
                    let to = self.pixel(c);
                    last = Some((c, to));
                    to
                }
            };
            p[0] = out[0];
            p[1] = out[1];
            p[2] = out[2];
        }
        if img.color().has_alpha() {
            DynamicImage::ImageRgba8(rgba)
        } else {
            DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(rgba).to_rgb8())
        }
    }
}

/// The conversion to sRGB for a picture's profile, made once per profile
/// and kept (the screen needs it for every texture).
pub fn to_screen(profile: &std::sync::Arc<Vec<u8>>) -> Option<std::sync::Arc<ToSrgb>> {
    use std::sync::{Arc, Mutex};
    type Cache = Vec<(Arc<Vec<u8>>, Option<Arc<ToSrgb>>)>;
    static CACHE: Mutex<Cache> = Mutex::new(Vec::new());
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, t)) = c
        .iter()
        .find(|(p, _)| Arc::ptr_eq(p, profile) || **p == **profile)
    {
        return t.clone();
    }
    let t = ToSrgb::from_profile(profile).map(Arc::new);
    if c.len() > 8 {
        c.remove(0);
    }
    c.push((profile.clone(), t.clone()));
    t
}

impl ToSrgb {
    /// RGB bytes (three a pixel) converted to sRGB in place.
    pub fn rgb_bytes(&self, raw: &mut [u8]) {
        let each = |chunk: &mut [u8]| {
            for p in chunk.chunks_exact_mut(3) {
                let o = self.pixel([p[0], p[1], p[2]]);
                p.copy_from_slice(&o);
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            use rayon::prelude::*;
            raw.par_chunks_mut(3 * 4096).for_each(each);
        }
        #[cfg(target_arch = "wasm32")]
        each(raw);
    }

    /// A picture converted to sRGB.
    pub fn image(&self, img: &crate::core::Image) -> crate::core::Image {
        let mut raw: Vec<u8> = img.px.iter().flatten().copied().collect();
        self.rgb_bytes(&mut raw);
        crate::core::Image {
            w: img.w,
            h: img.h,
            px: raw.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
        }
    }
}

/// A conversion from sRGB to a profile's RGB (the other way from
/// [`ToSrgb`]): for pictures from outside (pasted, placed, generated) going
/// into a picture in that space.
pub struct FromSrgb {
    /// sRGB's 8-bit values to linear light.
    linear: [f32; 256],
    /// Linear sRGB to the profile's linear light.
    m: [[f32; 3]; 3],
    /// Per channel: the profile's curve inverted, linear light in
    /// [`ENCODE_STEPS`] steps to the stored 8-bit value.
    encode: [Vec<u8>; 3],
}

impl FromSrgb {
    pub fn from_profile(p: &[u8]) -> Option<FromSrgb> {
        let to = ToSrgb::from_profile(p)?;
        // The inverse of the 3 x 3 matrix.
        let a = to.m;
        let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
            - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
        if det.abs() < 1e-9 {
            return None;
        }
        let c = |i: usize, j: usize| {
            let (r0, r1) = ((i + 1) % 3, (i + 2) % 3);
            let (c0, c1) = ((j + 1) % 3, (j + 2) % 3);
            a[r0][c0] * a[r1][c1] - a[r0][c1] * a[r1][c0]
        };
        let m: [[f32; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| c(j, i) / det));
        let linear = std::array::from_fn(|i| {
            let v = i as f64 / 255.0;
            (if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }) as f32
        });
        // Each channel's curve rises; invert it by searching its table.
        let encode = std::array::from_fn(|ch| {
            let curve = &to.linear[ch];
            (0..=ENCODE_STEPS)
                .map(|k| {
                    let x = k as f32 / ENCODE_STEPS as f32;
                    let i = curve.partition_point(|&v| v < x).min(255);
                    if i > 0 && (x - curve[i - 1]).abs() < (curve[i] - x).abs() {
                        (i - 1) as u8
                    } else {
                        i as u8
                    }
                })
                .collect()
        });
        Some(FromSrgb { linear, m, encode })
    }

    pub fn pixel(&self, rgb: [u8; 3]) -> [u8; 3] {
        let l = rgb.map(|v| self.linear[v as usize]);
        std::array::from_fn(|i| {
            let v = self.m[i][0] * l[0] + self.m[i][1] * l[1] + self.m[i][2] * l[2];
            self.encode[i][(v.clamp(0.0, 1.0) * ENCODE_STEPS as f32 + 0.5) as usize]
        })
    }

    /// A picture from sRGB into the profile's space.
    pub fn image(&self, img: &crate::core::Image) -> crate::core::Image {
        crate::core::Image {
            w: img.w,
            h: img.h,
            px: img.px.iter().map(|&p| self.pixel(p)).collect(),
        }
    }
}

/// F-35: the colors the monitor shows. Pixtorium's numbers are sRGB; for a
/// wide-gamut monitor the system does not manage, the picture on screen is
/// converted to the monitor's own space (a view setting: the picture, its
/// saved files and its exports are not touched).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Monitor {
    /// An sRGB monitor, or one the system manages: no conversion.
    #[default]
    Srgb,
    DisplayP3,
    AdobeRgb,
    /// A profile file the person chose: its path.
    File(String),
}

impl Monitor {
    /// The profile bytes of a monitor space (none for sRGB).
    fn profile(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(match self {
            Monitor::Srgb => None,
            Monitor::DisplayP3 => Some(builtin::profile(builtin::P3, 0.0)),
            Monitor::AdobeRgb => Some(builtin::profile(builtin::ADOBE_RGB, 2.19921875)),
            Monitor::File(path) => Some(std::fs::read(path).map_err(|e| format!("{path}: {e}"))?),
        })
    }
}

static MONITOR: std::sync::RwLock<Option<std::sync::Arc<FromSrgb>>> = std::sync::RwLock::new(None);

/// Sets the monitor space the picture on screen is converted to. A file that
/// is not a matrix/curve RGB profile (or is sRGB itself) is refused in words
/// and the setting stays as it was.
pub fn set_monitor(m: &Monitor) -> Result<(), String> {
    let conv = match m.profile()? {
        None => None,
        Some(p) => Some(std::sync::Arc::new(FromSrgb::from_profile(&p).ok_or_else(
            || "this is not an RGB matrix profile of a space other than sRGB".to_string(),
        )?)),
    };
    *MONITOR.write().unwrap_or_else(|e| e.into_inner()) = conv;
    Ok(())
}

/// The conversion for the monitor, when one is set.
pub fn monitor() -> Option<std::sync::Arc<FromSrgb>> {
    MONITOR.read().unwrap_or_else(|e| e.into_inner()).clone()
}

impl FromSrgb {
    /// RGB bytes (three a pixel) from sRGB into the profile's space, in
    /// place.
    pub fn rgb_bytes(&self, raw: &mut [u8]) {
        let each = |chunk: &mut [u8]| {
            for p in chunk.chunks_exact_mut(3) {
                let o = self.pixel([p[0], p[1], p[2]]);
                p.copy_from_slice(&o);
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            use rayon::prelude::*;
            raw.par_chunks_mut(3 * 4096).for_each(each);
        }
        #[cfg(target_arch = "wasm32")]
        each(raw);
    }
}

/// A picture in sRGB (from outside) as numbers in a picture with
/// `profile` (`None`: sRGB, nothing to do).
pub fn into_space(
    img: crate::core::Image,
    profile: Option<&std::sync::Arc<Vec<u8>>>,
) -> crate::core::Image {
    match profile.and_then(|p| FromSrgb::from_profile(p)) {
        Some(f) => f.image(&img),
        None => img,
    }
}

/// A picture in `profile`'s space as sRGB, for outside (`None`: sRGB).
pub fn out_of_space(
    img: crate::core::Image,
    profile: Option<&std::sync::Arc<Vec<u8>>>,
) -> crate::core::Image {
    match profile.and_then(to_screen) {
        Some(t) => t.image(&img),
        None => img,
    }
}

/// Whether a saved file of `format` can carry a profile (F-4); in any
/// other, a picture in another space is converted to sRGB first.
pub fn embeds(format: super::Format) -> bool {
    use super::Format;
    matches!(
        format,
        Format::Jpeg | Format::Png | Format::WebP | Format::Tiff
    )
}

/// `bytes`, a file of `format` just encoded, with `profile` embedded.
pub fn embed(bytes: Vec<u8>, format: super::Format, profile: &[u8]) -> Vec<u8> {
    use super::Format;
    match format {
        Format::Jpeg => embed_jpeg(bytes, profile),
        Format::Png => embed_png(bytes, profile),
        Format::WebP => embed_webp(bytes, profile),
        Format::Tiff => embed_tiff(bytes, profile).unwrap_or_else(|b| b),
        _ => bytes,
    }
}

/// JPEG: APP2 "ICC_PROFILE" segments (the profile in pieces numbered from
/// 1), right after the start (and a JFIF APP0, which comes first).
fn embed_jpeg(bytes: Vec<u8>, profile: &[u8]) -> Vec<u8> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return bytes;
    }
    let at = if bytes.get(2..4) == Some(&[0xFF, 0xE0]) {
        4 + be16(&bytes, 4).map_or(0, |n| n as usize)
    } else {
        2
    };
    const PIECE: usize = 65_519;
    let pieces: Vec<&[u8]> = profile.chunks(PIECE).collect();
    let mut segs = Vec::new();
    for (k, piece) in pieces.iter().enumerate() {
        let n = 2 + 12 + 2 + piece.len();
        segs.extend_from_slice(&[0xFF, 0xE2]);
        segs.extend_from_slice(&(n as u16).to_be_bytes());
        segs.extend_from_slice(b"ICC_PROFILE\0");
        segs.push(k as u8 + 1);
        segs.push(pieces.len() as u8);
        segs.extend_from_slice(piece);
    }
    let mut out = Vec::with_capacity(bytes.len() + segs.len());
    out.extend_from_slice(&bytes[..at]);
    out.extend_from_slice(&segs);
    out.extend_from_slice(&bytes[at..]);
    out
}

/// PNG: an iCCP chunk (the profile compressed) right after IHDR.
fn embed_png(bytes: Vec<u8>, profile: &[u8]) -> Vec<u8> {
    use std::io::Write;
    if bytes.len() < 33 || &bytes[12..16] != b"IHDR" {
        return bytes;
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    if z.write_all(profile).is_err() {
        return bytes;
    }
    let Ok(packed) = z.finish() else {
        return bytes;
    };
    let mut data = b"ICC Profile\0\0".to_vec();
    data.extend_from_slice(&packed);
    let mut chunk = (data.len() as u32).to_be_bytes().to_vec();
    let start = chunk.len();
    chunk.extend_from_slice(b"iCCP");
    chunk.extend_from_slice(&data);
    let mut crc = flate2::Crc::new();
    crc.update(&chunk[start..]);
    chunk.extend_from_slice(&crc.sum().to_be_bytes());
    // IHDR: length, type, 13 bytes, CRC.
    let at = 8 + 4 + 4 + 13 + 4;
    let mut out = Vec::with_capacity(bytes.len() + chunk.len());
    out.extend_from_slice(&bytes[..at]);
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&bytes[at..]);
    out
}

/// WebP: an ICCP chunk right after a VP8X header that says there is one
/// (a simple file is given the header).
fn embed_webp(bytes: Vec<u8>, profile: &[u8]) -> Vec<u8> {
    if bytes.len() < 30 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return bytes;
    }
    let chunk = |id: &[u8], data: &[u8], out: &mut Vec<u8>| {
        out.extend_from_slice(id);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
    };
    let mut body = b"WEBP".to_vec();
    let first = &bytes[12..16];
    let rest_at = if first == b"VP8X" {
        let mut vp8x = bytes[20..30].to_vec();
        vp8x[0] |= 0x20;
        chunk(b"VP8X", &vp8x, &mut body);
        30
    } else {
        // The size, from the image's own header.
        let Some((w, h)) = super::dimensions(&bytes, Some(super::Format::WebP)) else {
            return bytes;
        };
        let mut vp8x = vec![0x20, 0, 0, 0];
        vp8x.extend_from_slice(&((w - 1) as u32).to_le_bytes()[..3]);
        vp8x.extend_from_slice(&((h - 1) as u32).to_le_bytes()[..3]);
        if first == b"VP8L" && bytes.get(24).is_some_and(|b| b & 0x10 != 0) {
            vp8x[0] |= 0x10;
        }
        chunk(b"VP8X", &vp8x, &mut body);
        12
    };
    chunk(b"ICCP", profile, &mut body);
    body.extend_from_slice(&bytes[rest_at..]);
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// TIFF: the first directory copied to the end with an ICC profile entry
/// (tag 34675), the profile beside it; nothing else moves.
fn embed_tiff(bytes: Vec<u8>, profile: &[u8]) -> Result<Vec<u8>, Vec<u8>> {
    let le = match bytes.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Err(bytes),
    };
    let u16_at = |b: &[u8], at: usize| -> Option<u16> {
        let s: [u8; 2] = b.get(at..at + 2)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(s)
        } else {
            u16::from_be_bytes(s)
        })
    };
    let u32_at = |b: &[u8], at: usize| -> Option<u32> {
        let s: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(s)
        } else {
            u32::from_be_bytes(s)
        })
    };
    let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let Some(ifd) = u32_at(&bytes, 4).map(|v| v as usize) else {
        return Err(bytes);
    };
    let Some(n) = u16_at(&bytes, ifd).map(|v| v as usize) else {
        return Err(bytes);
    };
    let Some(next) = u32_at(&bytes, ifd + 2 + n * 12) else {
        return Err(bytes);
    };
    let mut entries: Vec<[u8; 12]> = (0..n)
        .filter_map(|i| {
            bytes
                .get(ifd + 2 + i * 12..ifd + 14 + i * 12)?
                .try_into()
                .ok()
        })
        .collect();
    let tag_of = |e: &[u8; 12]| u16_at(e, 0).unwrap_or(0);
    entries.retain(|e| tag_of(e) != 34675);
    let mut out = bytes;
    // Word-aligned: the profile, then the directory.
    if out.len() % 2 == 1 {
        out.push(0);
    }
    let at = out.len() as u32;
    out.extend_from_slice(profile);
    if out.len() % 2 == 1 {
        out.push(0);
    }
    let mut e = [0u8; 12];
    e[0..2].copy_from_slice(&w16(34675));
    e[2..4].copy_from_slice(&w16(7));
    e[4..8].copy_from_slice(&w32(profile.len() as u32));
    e[8..12].copy_from_slice(&w32(at));
    entries.push(e);
    entries.sort_by_key(tag_of);
    let new_ifd = out.len() as u32;
    out.extend_from_slice(&w16(entries.len() as u16));
    for e in &entries {
        out.extend_from_slice(e);
    }
    out.extend_from_slice(&w32(next));
    out[4..8].copy_from_slice(&w32(new_ifd));
    Ok(out)
}

/// F-3: how many pages (IFDs) a TIFF has; 0 for anything that is not one.
/// Follows the chain of directories (capped, so a looping file ends).
pub fn tiff_pages(bytes: &[u8]) -> usize {
    let le = match bytes.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return 0,
    };
    let u16_at = |o: usize| -> Option<usize> {
        let b: [u8; 2] = bytes.get(o..o + 2)?.try_into().ok()?;
        Some(
            (if le {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            }) as usize,
        )
    };
    let u32_at = |o: usize| -> Option<usize> {
        let b: [u8; 4] = bytes.get(o..o + 4)?.try_into().ok()?;
        Some(
            (if le {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }) as usize,
        )
    };
    if u16_at(2) != Some(42) {
        return 0;
    }
    let (mut at, mut pages) = (u32_at(4).unwrap_or(0), 0);
    while at != 0 && pages < 10_000 {
        let Some(n) = u16_at(at) else { break };
        pages += 1;
        at = u32_at(at + 2 + n * 12).unwrap_or(0);
    }
    pages
}

/// F-4: a TIFF's embedded profile (tag 34675) read from the file itself. The
/// TIFF reader behind `image` hands it over only when the tag is typed BYTE,
/// but Photoshop, Lightroom and libtiff write it as UNDEFINED, so those
/// files kept their colors unconverted.
pub fn tiff_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    let le = match bytes.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<usize> {
        let b: [u8; 2] = bytes.get(o..o + 2)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        } as usize)
    };
    let u32_at = |o: usize| -> Option<usize> {
        let b: [u8; 4] = bytes.get(o..o + 4)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        } as usize)
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd = u32_at(4)?;
    for i in 0..u16_at(ifd)? {
        let e = ifd + 2 + i * 12;
        if u16_at(e)? == 34675 {
            // BYTE or UNDEFINED, stored away from the entry.
            let (kind, count, at) = (u16_at(e + 2)?, u32_at(e + 4)?, u32_at(e + 8)?);
            if !matches!(kind, 1 | 7) || count <= 4 {
                return None;
            }
            return Some(bytes.get(at..at.checked_add(count)?)?.to_vec());
        }
    }
    None
}

/// The matrix/curve profiles built in: Display P3 and Adobe RGB for the
/// monitor (F-35), and the tests' stand-ins for pictures' own profiles.
pub(crate) mod builtin {
    pub(crate) fn put32(v: &mut Vec<u8>, x: u32) {
        v.extend_from_slice(&x.to_be_bytes());
    }

    fn fix(x: f64) -> u32 {
        (x * 65536.0).round() as i32 as u32
    }

    /// A matrix/curve RGB profile with `prim` (D50 XYZ of R, G, B) and a
    /// simple gamma curve (gamma 0: the sRGB curve, as a parametric one).
    pub fn profile(prim: [[f64; 3]; 3], gamma: f64) -> Vec<u8> {
        let mut tags: Vec<([u8; 4], Vec<u8>)> = Vec::new();
        for (sig, p) in [b"rXYZ", b"gXYZ", b"bXYZ"].into_iter().zip(prim) {
            let mut t = b"XYZ \0\0\0\0".to_vec();
            for c in p {
                put32(&mut t, fix(c));
            }
            tags.push((*sig, t));
        }
        for sig in [b"rTRC", b"gTRC", b"bTRC"] {
            let t = if gamma == 0.0 {
                let mut t = b"para\0\0\0\0\0\x03\0\0".to_vec();
                for x in [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045] {
                    put32(&mut t, fix(x));
                }
                t
            } else {
                let mut t = b"curv\0\0\0\0".to_vec();
                put32(&mut t, 1);
                t.extend_from_slice(&((gamma * 256.0).round() as u16).to_be_bytes());
                t.extend_from_slice(&[0, 0]);
                t
            };
            tags.push((*sig, t));
        }
        let mut p = vec![0u8; 128];
        p[16..20].copy_from_slice(b"RGB ");
        p[20..24].copy_from_slice(b"XYZ ");
        p[36..40].copy_from_slice(b"acsp");
        put32(&mut p, tags.len() as u32);
        let mut off = 128 + 4 + 12 * tags.len();
        for (sig, t) in &tags {
            p.extend_from_slice(sig);
            put32(&mut p, off as u32);
            put32(&mut p, t.len() as u32);
            off += t.len();
        }
        for (_, t) in &tags {
            p.extend_from_slice(t);
        }
        p
    }

    pub const ADOBE_RGB: [[f64; 3]; 3] = [
        [0.60974, 0.31111, 0.01947],
        [0.20528, 0.62567, 0.06087],
        [0.14919, 0.06322, 0.74457],
    ];
    /// sRGB's own primaries, D50-adapted.
    #[cfg(test)]
    pub const SRGB: [[f64; 3]; 3] = [
        [0.43607, 0.22249, 0.01392],
        [0.38515, 0.71687, 0.09708],
        [0.14307, 0.06061, 0.71410],
    ];

    /// Display P3 (D50-adapted primaries, sRGB curve): grays stay gray, the
    /// primaries stay saturated, a pastel moves the way a color-managed
    /// viewer shows it (P3 is wider, so its colors map to more saturated
    /// sRGB ones).
    pub const P3: [[f64; 3]; 3] = [
        [0.51512, 0.24120, -0.00105],
        [0.29198, 0.69225, 0.04189],
        [0.15710, 0.06657, 0.78407],
    ];
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) use super::builtin::{ADOBE_RGB, P3, SRGB, profile, put32};

    /// F-4: Adobe RGB's saturated colors come out as a color-managed
    /// viewer shows them (the issue's table).
    #[test]
    fn adobe_rgb_converts_to_srgb() {
        let t = ToSrgb::from_profile(&profile(ADOBE_RGB, 2.19921875)).expect("not sRGB");
        let near = |got: [u8; 3], want: [u8; 3]| {
            for c in 0..3 {
                assert!(got[c].abs_diff(want[c]) <= 3, "{got:?} vs {want:?}");
            }
        };
        near(t.pixel([40, 200, 60]), [0, 201, 37]);
        near(t.pixel([230, 120, 30]), [255, 121, 4]);
        near(t.pixel([128, 128, 128]), [129, 129, 129]);
    }

    /// An sRGB profile is left alone, and so is anything that is not an
    /// RGB matrix profile.
    #[test]
    fn srgb_and_unknown_profiles_are_left_alone() {
        assert!(ToSrgb::from_profile(&profile(SRGB, 0.0)).is_none());
        assert!(ToSrgb::from_profile(b"not a profile").is_none());
        let mut gray = profile(SRGB, 0.0);
        gray[16..20].copy_from_slice(b"GRAY");
        // (No kTRC tag: not a gray curve profile.)
        assert!(ToSrgb::from_profile(&gray).is_none());
    }

    /// F-34: a gray profile with a curve (here gamma 1.8) converts a level
    /// to sRGB by its curve, the same on all three channels.
    #[test]
    fn a_gray_curve_profile_converts_levels() {
        let mut p = vec![0u8; 128];
        p[16..20].copy_from_slice(b"GRAY");
        p[20..24].copy_from_slice(b"XYZ ");
        p[36..40].copy_from_slice(b"acsp");
        let mut t = b"curv\0\0\0\0".to_vec();
        put32(&mut t, 1);
        t.extend_from_slice(&((1.8f64 * 256.0).round() as u16).to_be_bytes());
        t.extend_from_slice(&[0, 0]);
        put32(&mut p, 1);
        p.extend_from_slice(b"kTRC");
        put32(&mut p, 128 + 4 + 12);
        put32(&mut p, t.len() as u32);
        p.extend(t);
        let c = ToSrgb::from_profile(&p).expect("a gray curve profile");
        let g = c.pixel([128, 128, 128]);
        // Gamma 1.8 of 0.502 is 0.287 in linear light: sRGB-encoded, 0.57.
        assert!(
            g[0].abs_diff(145) <= 2 && g[0] == g[1] && g[1] == g[2],
            "{g:?}"
        );
        assert_eq!(c.pixel([0, 0, 0]), [0, 0, 0]);
        assert_eq!(c.pixel([255, 255, 255]), [255, 255, 255]);
    }

    /// L-110: the conversion is done at 16 bits: a ramp of 16-bit steps
    /// stays smooth, and agrees with the 8-bit conversion.
    #[test]
    fn a_profile_is_applied_at_16_bits() {
        let t = ToSrgb::from_profile(&profile(ADOBE_RGB, 2.19921875)).expect("not sRGB");
        let mut distinct = std::collections::BTreeSet::new();
        for v in 20_000..20_600u16 {
            distinct.insert(t.pixel16([v, 30_000, 40_000])[0]);
        }
        // 600 input steps stay distinct; 8 bits would give a handful.
        assert!(distinct.len() > 400, "{}", distinct.len());
        for c in [
            [20_000u16, 30_000, 40_000],
            [257, 257 * 200, 65535],
            [0, 0, 0],
        ] {
            let eight = t.pixel(c.map(|v| (v as u32 * 255 / 65535) as u8));
            let wide = t.pixel16(c).map(|v| v / 257);
            for k in 0..3 {
                assert!(
                    (eight[k] as i32 - wide[k] as i32).abs() <= 2,
                    "{c:?} {eight:?} {wide:?}"
                );
            }
        }
    }

    #[test]
    fn transparency_is_kept() {
        let t = ToSrgb::from_profile(&profile(ADOBE_RGB, 2.19921875)).unwrap();
        let mut img = image::RgbaImage::new(2, 1);
        img.put_pixel(0, 0, image::Rgba([40, 200, 60, 17]));
        let out = t.apply(DynamicImage::ImageRgba8(img)).to_rgba8();
        assert_eq!(out.get_pixel(0, 0)[3], 17);
        assert!(out.get_pixel(0, 0)[0] < 5);
    }

    /// F-4: a JPEG tagged Adobe RGB opens converted; an untagged one
    /// opens as stored.
    #[test]
    fn a_tagged_jpeg_opens_in_srgb() {
        let encode = |icc: Option<Vec<u8>>| {
            let img = image::RgbImage::from_pixel(8, 8, image::Rgb([40, 200, 60]));
            let mut out = Vec::new();
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 100);
            if let Some(p) = icc {
                image::ImageEncoder::set_icc_profile(&mut enc, p).unwrap();
            }
            img.write_with_encoder(enc).unwrap();
            out
        };
        let tagged = encode(Some(profile(ADOBE_RGB, 2.19921875)));
        let got = crate::formats::load_bytes(&tagged, Some(crate::formats::Format::Jpeg))
            .unwrap()
            .get(4, 4);
        assert!(
            got[0] < 12 && got[1].abs_diff(201) < 8 && got[2].abs_diff(37) < 10,
            "{got:?}"
        );
        let plain = encode(None);
        let got = crate::formats::load_bytes(&plain, Some(crate::formats::Format::Jpeg))
            .unwrap()
            .get(4, 4);
        assert!(
            got[0].abs_diff(40) < 8 && got[1].abs_diff(200) < 8,
            "{got:?}"
        );
    }

    /// F-4: a PNG with an embedded profile opens converted too.
    #[test]
    fn a_tagged_png_opens_in_srgb() {
        let img = image::RgbImage::from_pixel(8, 8, image::Rgb([40, 200, 60]));
        let mut out = Vec::new();
        let mut enc = image::codecs::png::PngEncoder::new(&mut out);
        image::ImageEncoder::set_icc_profile(&mut enc, profile(ADOBE_RGB, 2.19921875)).unwrap();
        img.write_with_encoder(enc).unwrap();
        let got = crate::formats::load_bytes(&out, Some(crate::formats::Format::Png))
            .unwrap()
            .get(4, 4);
        assert!(
            got[0] < 5 && got[1].abs_diff(201) < 4 && got[2].abs_diff(37) < 4,
            "{got:?}"
        );
    }

    /// A Display P3 profile, for other modules' tests.
    pub(crate) fn display_p3() -> Vec<u8> {
        profile(P3, 0.0)
    }

    #[test]
    fn display_p3_converts_to_srgb() {
        let t = ToSrgb::from_profile(&profile(P3, 0.0)).expect("not sRGB");
        for v in [0u8, 64, 128, 200, 255] {
            let g = t.pixel([v, v, v]);
            assert!(g.iter().all(|c| c.abs_diff(v) <= 1), "gray {v}: {g:?}");
        }
        // P3 red and green are outside sRGB: clipped to its primaries.
        assert_eq!(t.pixel([255, 0, 0]), [255, 0, 0]);
        assert_eq!(t.pixel([0, 255, 0]), [0, 255, 0]);
        // A mid color: the P3 value looks more saturated in sRGB numbers.
        let c = t.pixel([200, 100, 50]);
        assert!(c[0] > 200 && c[1] < 100 && c[2] < 50, "{c:?}");
    }

    /// F-35: the monitor's space. sRGB red on a Display P3 monitor is a
    /// less saturated P3 number; grays stay gray; Adobe RGB likewise; a file
    /// that is not a profile is refused and nothing changes.
    #[test]
    fn the_monitor_space_converts_for_the_screen() {
        let p3 = FromSrgb::from_profile(&builtin::profile(builtin::P3, 0.0)).unwrap();
        let red = p3.pixel([255, 0, 0]);
        assert!(
            red[0] > 230 && red[0] < 240 && red[1] > 45 && red[1] < 60,
            "{red:?}"
        );
        for v in [0u8, 64, 128, 255] {
            let g = p3.pixel([v, v, v]);
            assert!(g.iter().all(|c| c.abs_diff(v) <= 1), "{v}: {g:?}");
        }
        let adobe =
            FromSrgb::from_profile(&builtin::profile(builtin::ADOBE_RGB, 2.19921875)).unwrap();
        let green = adobe.pixel([0, 255, 0]);
        assert!(green[0] > 100 && green[1] > 240, "{green:?}");
        // The bytes of a picture in place, as the screen does.
        let mut raw = [255u8, 0, 0, 0, 255, 0];
        p3.rgb_bytes(&mut raw);
        assert_eq!(&raw[..3], &red);
        // The setting: refused for a bad file, kept as it was.
        let _guard = MONITOR_TEST.lock().unwrap_or_else(|e| e.into_inner());
        set_monitor(&Monitor::DisplayP3).unwrap();
        assert!(monitor().is_some());
        let e = set_monitor(&Monitor::File("/no/such/profile.icc".into())).unwrap_err();
        assert!(e.contains("profile.icc"), "{e}");
        assert!(monitor().is_some(), "the setting stays as it was");
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("x.icc");
        std::fs::write(&bad, b"not a profile").unwrap();
        assert!(set_monitor(&Monitor::File(bad.display().to_string())).is_err());
        // A real profile file works, and sRGB turns it off.
        let good = dir.path().join("p3.icc");
        std::fs::write(&good, builtin::profile(builtin::P3, 0.0)).unwrap();
        set_monitor(&Monitor::File(good.display().to_string())).unwrap();
        set_monitor(&Monitor::Srgb).unwrap();
        assert!(monitor().is_none());
    }

    static MONITOR_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A damaged or hostile profile never panics: it is used or ignored.
    #[test]
    fn damaged_profiles_never_panic() {
        let good = profile(ADOBE_RGB, 2.19921875);
        let mut r = crate::core::LcgRand::new(11);
        for round in 0..3000 {
            let mut p = good.clone();
            // A few random bytes changed, sometimes cut short.
            for _ in 0..1 + round % 6 {
                let at = r.rand() as usize % p.len();
                p[at] = r.rand() as u8;
            }
            if round % 5 == 0 {
                p.truncate(r.rand() as usize % good.len());
            }
            if let Some(t) = ToSrgb::from_profile(&p) {
                let _ = t.pixel([12, 200, 99]);
            }
        }
    }

    /// F-4: a TIFF whose profile tag is UNDEFINED (as Photoshop writes it)
    /// is read and converted like a BYTE one.
    #[test]
    fn a_tiff_profile_typed_undefined_is_found() {
        use image::ImageEncoder;
        let prof = profile(ADOBE_RGB, 2.19921875);
        let mut out = Vec::new();
        let mut enc = image::codecs::tiff::TiffEncoder::new(std::io::Cursor::new(&mut out));
        image::ImageEncoder::set_icc_profile(&mut enc, prof.clone()).unwrap();
        enc.write_image(&[200u8, 60, 60], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        assert_eq!(tiff_profile(&out).as_deref(), Some(prof.as_slice()), "BYTE");
        // Make the tag UNDEFINED (7), as other writers do.
        let le = &out[..2] == b"II";
        let rd16 = |o: usize| {
            let b = [out[o], out[o + 1]];
            (if le {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            }) as usize
        };
        let ifd = {
            let b = [out[4], out[5], out[6], out[7]];
            (if le {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }) as usize
        };
        let entry = (0..rd16(ifd))
            .map(|i| ifd + 2 + i * 12)
            .find(|&e| rd16(e) == 34675)
            .expect("the profile tag");
        let seven = if le {
            7u16.to_le_bytes()
        } else {
            7u16.to_be_bytes()
        };
        out[entry + 2..entry + 4].copy_from_slice(&seven);
        assert_eq!(
            tiff_profile(&out).as_deref(),
            Some(prof.as_slice()),
            "UNDEFINED"
        );
        // And opening it converts the color (Adobe RGB red-ish is more saturated in sRGB).
        let img = crate::formats::load_bytes(&out, Some(crate::formats::Format::Tiff)).unwrap();
        let p = img.get(0, 0);
        assert_ne!(p, [200, 60, 60], "converted: {p:?}");
        // Damaged files never panic.
        for n in 0..out.len() {
            let _ = tiff_profile(&out[..n]);
        }
    }

    /// A JPEG of one color tagged with `p` (or untagged).
    fn tagged_jpeg(color: [u8; 3], p: Option<Vec<u8>>) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(16, 16, image::Rgb(color));
        let mut out = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 100);
        if let Some(p) = p {
            image::ImageEncoder::set_icc_profile(&mut enc, p).unwrap();
        }
        img.write_with_encoder(enc).unwrap();
        out
    }

    fn near(a: [u8; 3], b: [u8; 3], tol: u8) -> bool {
        a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= tol)
    }

    /// F-4: opened as a picture, a wide-gamut photo keeps its numbers and
    /// its profile (its name read from the profile); read only to be used,
    /// it is converted to sRGB as before.
    #[test]
    fn a_wide_gamut_photo_keeps_its_numbers_and_profile() {
        use crate::formats::{Format, load_bytes, open_layers_noted};
        let p = profile(ADOBE_RGB, 2.19921875);
        let file = tagged_jpeg([40, 200, 60], Some(p.clone()));
        let (stack, _) = open_layers_noted(&file, Some(Format::Jpeg)).unwrap();
        assert_eq!(stack.profile.as_deref(), Some(&p));
        assert!(near(stack.flattened().get(8, 8), [40, 200, 60], 3));
        assert!(near(
            load_bytes(&file, Some(Format::Jpeg)).unwrap().get(8, 8),
            [0, 201, 37],
            10
        ));
        // An untagged photo, and one in sRGB, are sRGB.
        let (plain, _) = open_layers_noted(&tagged_jpeg([40, 200, 60], None), None).unwrap();
        assert!(plain.profile.is_none());
        let (srgb, _) =
            open_layers_noted(&tagged_jpeg([40, 200, 60], Some(profile(SRGB, 0.0))), None).unwrap();
        assert!(srgb.profile.is_none());
    }

    /// F-4: saved as JPEG, PNG, WebP or TIFF the picture keeps its numbers
    /// and its profile; as BMP (no profile) it is converted to sRGB;
    /// OpenRaster keeps the profile beside the layers.
    #[test]
    fn saving_keeps_the_profile_where_the_format_can() {
        use crate::formats::{Format, encode_stack, open_layers_noted, ora};
        let p = profile(ADOBE_RGB, 2.19921875);
        let (stack, _) =
            open_layers_noted(&tagged_jpeg([40, 200, 60], Some(p.clone())), None).unwrap();
        for f in [Format::Jpeg, Format::Png, Format::WebP, Format::Tiff] {
            let bytes = encode_stack(&stack, f).unwrap();
            let (back, _) = open_layers_noted(&bytes, Some(f)).unwrap();
            assert_eq!(back.profile.as_deref(), Some(&p), "{f:?}");
            assert!(near(back.flattened().get(8, 8), [40, 200, 60], 4), "{f:?}");
        }
        let bmp = encode_stack(&stack, Format::Bmp).unwrap();
        let (back, _) = open_layers_noted(&bmp, Some(Format::Bmp)).unwrap();
        assert!(back.profile.is_none());
        assert!(
            near(back.flattened().get(8, 8), [0, 201, 37], 10),
            "{:?}",
            back.flattened().get(8, 8)
        );
        let (back, _) = ora::decode_noted(&ora::encode(&stack).unwrap()).unwrap();
        assert_eq!(back.profile.as_deref(), Some(&p));
        assert!(near(back.flattened().get(8, 8), [40, 200, 60], 4));
    }

    /// F-4: a picture converted to sRGB at 8 and 16 bits, and back: from
    /// sRGB into the profile and out again comes back within a level or two.
    #[test]
    fn converting_between_spaces() {
        use std::sync::Arc;
        let p = Arc::new(profile(ADOBE_RGB, 2.19921875));
        let mut stack =
            crate::engine::layers::Stack::new(crate::core::Image::new(4, 4, [40, 200, 60]));
        stack.profile = Some(p.clone());
        let srgb = stack.in_srgb();
        assert!(srgb.profile.is_none());
        assert!(near(srgb.flattened().get(1, 1), [0, 201, 37], 4));
        stack.set_deep(true);
        let deep = stack.in_srgb();
        assert!(deep.is_deep());
        assert!(near(deep.flattened().get(1, 1), [0, 201, 37], 4));
        // Out to sRGB and back in.
        let f = FromSrgb::from_profile(&p).unwrap();
        let t = ToSrgb::from_profile(&p).unwrap();
        for c in [
            [0u8, 201, 37],
            [128, 128, 128],
            [200, 40, 90],
            [10, 10, 250],
        ] {
            let back = t.pixel(f.pixel(c));
            assert!(near(back, c, 2), "{c:?} -> {back:?}");
        }
        assert_eq!(name(&p), None);
    }
}

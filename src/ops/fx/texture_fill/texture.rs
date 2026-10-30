//! Image ▸ Texture: Canvas, Cracks, Mosaic, Padding, Noise, Eroded
//! surface, Custom.  All seven share one per-row pipeline, selected by a
//! tool index.
//!
//! The image is modulated, not replaced: for every pixel a signed relief
//! value `d` is computed and each channel becomes
//! `clamp(c + (max(R,G,B) * d >> 8))` — bright pixels get more relief,
//! black stays black.
//!
//! * Bitmap textures (Canvas, Cracks, Mosaic, Padding, Custom): `d` is the
//!   brightness (`max(R,G,B)`) of a tiled texture minus the texture's mean
//!   brightness.  The texture is sampled bilinearly (1/16 pixel) at the
//!   pixel position displaced by two smooth random fields
//!   ([`SmoothGen`]: amplitude *Depth* in 1/16 pixel, lattice *Grain*), so
//!   the repetition of the small tile is broken up.  Tiles are anchored at
//!   the image's bottom-left corner.
//! * Noise: `d = trunc(n / 8)`, n from [`RandomGen`] (amplitude Depth*8).
//! * Eroded surface: `d = trunc(n / 8) * Depth / 100`, n from
//!   [`ErosionGen`] (amplitude 400, grains from the *Scale* degree).

use crate::core::{Image, LcgRand, Rect, Rgb};

use crate::ops::fx::texture_fill::bmp::{BuiltinTexture, builtin};
use crate::ops::fx::texture_fill::strand::{ErosionGen, RandomGen, SmoothGen};
use crate::ops::fx::texture_fill::util::{bu, clamp_u8, max3, roi_bu, roi_x};

/// Parameters of the bitmap textures.  Canvas, Cracks, Mosaic and Padding
/// have no dialog: they always run with fixed values (see the `*_default`
/// constructors).  Custom lets the user set grain 1..=64 each and depth
/// 1..=100.
#[derive(Clone, Debug, PartialEq)]
pub struct BitmapTextureParams {
    /// Displacement amplitude in 1/16 pixel.
    pub depth: i32,
    /// Displacement lattice size in pixels.
    pub grain_x: i32,
    pub grain_y: i32,
    /// State of the C runtime style `rand()` before the run (default 1).
    pub seed: u32,
}

impl BitmapTextureParams {
    /// Canvas: depth 32, grain 32×32.
    pub fn canvas_default() -> Self {
        Self {
            depth: 32,
            grain_x: 32,
            grain_y: 32,
            seed: 1,
        }
    }
    /// Cracks: depth 64, grain 32×32.
    pub fn cracks_default() -> Self {
        Self {
            depth: 64,
            grain_x: 32,
            grain_y: 32,
            seed: 1,
        }
    }
    /// Mosaic: depth 50, grain 20×20.
    pub fn mosaic_default() -> Self {
        Self {
            depth: 50,
            grain_x: 20,
            grain_y: 20,
            seed: 1,
        }
    }
    /// Padding: depth 16, grain 16×16.
    pub fn padding_default() -> Self {
        Self {
            depth: 16,
            grain_x: 16,
            grain_y: 16,
            seed: 1,
        }
    }
    /// Custom: depth 20, grain 32×32 (ranges 1..=64).
    pub fn custom_default() -> Self {
        Self {
            depth: 20,
            grain_x: 32,
            grain_y: 32,
            seed: 1,
        }
    }
}

impl Default for BitmapTextureParams {
    fn default() -> Self {
        Self::canvas_default()
    }
}

/// Texture ▸ Noise.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseTextureParams {
    /// "Depth" 1..=100, default 20.
    pub depth: i32,
    /// "Grain size" 1..=16 each, default 8×8.
    pub grain_x: i32,
    pub grain_y: i32,
    pub seed: u32,
}

impl Default for NoiseTextureParams {
    fn default() -> Self {
        Self {
            depth: 20,
            grain_x: 8,
            grain_y: 8,
            seed: 1,
        }
    }
}

/// Texture ▸ Eroded surface.
#[derive(Clone, Debug, PartialEq)]
pub struct ErodedTextureParams {
    /// "Scale" 1..=14 (`MAX_EROSION_DEGREE`), default 7.
    pub scale: i32,
    /// "Depth" 1..=100, default 20.
    pub depth: i32,
    pub seed: u32,
    /// Grain sizes (horizontal, vertical) in place of `scale`'s degree: they
    /// grow evenly with the size, which the degrees' table does not.
    pub grains: Option<(i32, i32)>,
    /// Stretch of the finished texture, 1.0 or more: the field is made at its
    /// own grain and enlarged (a coarser grain of the field itself folds
    /// into fine noise).
    pub zoom: f32,
}

impl Default for ErodedTextureParams {
    fn default() -> Self {
        Self {
            scale: 7,
            depth: 20,
            seed: 1,
            grains: None,
            zoom: 1.0,
        }
    }
}

/// Floor of v/16 as used for sampling: for v <= 0 it returns
/// `trunc(v/16) - 1`, i.e. one less than the floor at 0, -16, -32 ...;
/// the fraction `v - 16q` is then 16 there, which gives the same bilinear
/// result.
#[inline]
fn q16(v: i32) -> i32 {
    if v > 0 {
        v >> 4
    } else {
        ((v + if v < 0 { 15 } else { 0 }) >> 4) - 1
    }
}

/// Mean of `max(R,G,B)` over the texture, integer division.
pub fn texture_mean(tex: &Image) -> i32 {
    if tex.px.is_empty() {
        return 0;
    }
    let s: u64 = tex.px.iter().map(|&p| max3(p) as u64).sum();
    (s / tex.px.len() as u64) as i32
}

/// Bilinear brightness of the tiled texture at (x + sx/16, yb + sy/16),
/// bottom-up coordinates.  `max` of the three interpolated channels.
fn sample(tex: &Image, x: i64, yb: i64, sx: i32, sy: i32) -> i32 {
    let (qx, qy) = (q16(sx), q16(sy));
    let (fx, fy) = ((sx - 16 * qx) as u32, (sy - 16 * qy) as u32);
    let (tw, th) = (tex.w as i64, tex.h as i64);
    // A true modulo, also for non-positive coordinates.
    let tx0 = (x + qx as i64).rem_euclid(tw) as usize;
    let tx1 = (x + qx as i64 + 1).rem_euclid(tw) as usize;
    let ty0 = (yb + qy as i64).rem_euclid(th) as usize;
    let ty1 = (yb + qy as i64 + 1).rem_euclid(th) as usize;
    let g = |tx: usize, ty: usize| -> Rgb { tex.get(tx, bu(tex.h, ty)) };
    let (p00, p10, p01, p11) = (g(tx0, ty0), g(tx1, ty0), g(tx0, ty1), g(tx1, ty1));
    let w00 = (16 - fx) * (16 - fy);
    let w10 = fx * (16 - fy);
    let w01 = (16 - fx) * fy;
    let w11 = fx * fy;
    let mut best = 0u32;
    for c in 0..3 {
        let v =
            (p00[c] as u32 * w00 + p10[c] as u32 * w10 + p01[c] as u32 * w01 + p11[c] as u32 * w11)
                >> 8;
        best = best.max(v);
    }
    best as i32
}

#[inline]
fn modulate(c: Rgb, d: i32) -> Rgb {
    let delta = (max3(c) as i32 * d) >> 8;
    [
        clamp_u8(c[0] as i32 + delta),
        clamp_u8(c[1] as i32 + delta),
        clamp_u8(c[2] as i32 + delta),
    ]
}

/// Generic bitmap texture (tool indices 0..3 and 6).
pub fn bitmap_texture(src: &Image, roi: Rect, tex: &Image, p: &BitmapTextureParams) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    let (yb0, h) = roi_bu(src, roi);
    if w == 0 || h == 0 || tex.w == 0 || tex.h == 0 {
        return out;
    }
    let mean = texture_mean(tex);
    let mut rng = LcgRand::new(p.seed);
    let depth = p.depth.clamp(0, 1000);
    let mut field = SmoothGen::new(&mut rng, w + 10, depth, p.grain_x.max(1), p.grain_y.max(1));
    for r in 0..h {
        let yb = yb0 + r;
        let y = bu(src.h, yb);
        let (sx, sy) = field.next_row(&mut rng, r);
        for i in 0..w {
            let x = x0 + i;
            let d = sample(tex, x as i64, yb as i64, sx[i] as i32, sy[i] as i32) - mean;
            out.set(x, y, modulate(src.get(x, y), d));
        }
    }
    out
}

/// Texture ▸ Canvas (built-in CANVAS = `CANVAS.TXR`, 20×20, mean 140).
pub fn canvas(src: &Image, roi: Rect, p: &BitmapTextureParams) -> Image {
    bitmap_texture(src, roi, &builtin(BuiltinTexture::Canvas), p)
}

/// Texture ▸ Cracks (built-in CRACKS = `CRACKS.TXR`, 27×33, mean 135).
/// Use [`BitmapTextureParams::cracks_default`].
pub fn cracks(src: &Image, roi: Rect, p: &BitmapTextureParams) -> Image {
    bitmap_texture(src, roi, &builtin(BuiltinTexture::Cracks), p)
}

/// Texture ▸ Mosaic (built-in MOSAIC = `MOSAIC.TXR`, 8×8, mean 105).
/// Use [`BitmapTextureParams::mosaic_default`].
pub fn mosaic(src: &Image, roi: Rect, p: &BitmapTextureParams) -> Image {
    bitmap_texture(src, roi, &builtin(BuiltinTexture::Mosaic), p)
}

/// Texture ▸ Padding (built-in PADDING = `PADDING.TXR`, 50×37, mean 104).
/// Use [`BitmapTextureParams::padding_default`].
pub fn padding(src: &Image, roi: Rect, p: &BitmapTextureParams) -> Image {
    bitmap_texture(src, roi, &builtin(BuiltinTexture::Padding), p)
}

/// Texture ▸ Custom: any image file as the texture, interpolated in RGB
/// (for gray-ramp paletted .TXR files this equals interpolating the
/// palette indices).  Use [`BitmapTextureParams::custom_default`].
pub fn custom(src: &Image, roi: Rect, texture: &Image, p: &BitmapTextureParams) -> Image {
    bitmap_texture(src, roi, texture, p)
}

/// Texture ▸ Noise: `RandomGen::new(w+10, Depth*8, gx, gy)`, one
/// `next_row` per image row (no warm-up rows, unlike the
/// color fills), pixel i uses sample i, `d = trunc(n/8)`.
pub fn noise(src: &Image, roi: Rect, p: &NoiseTextureParams) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    let (yb0, h) = roi_bu(src, roi);
    if w == 0 || h == 0 {
        return out;
    }
    let mut rng = LcgRand::new(p.seed);
    let depth = p.depth.clamp(1, 100);
    let mut field = RandomGen::new(
        w + 10,
        depth * 8,
        p.grain_x.clamp(1, 16),
        p.grain_y.clamp(1, 16),
    );
    for r in 0..h {
        let y = bu(src.h, yb0 + r);
        let row = field.next_row(&mut rng, w + 10);
        for i in 0..w {
            let d = row[i] as i32 / 8;
            let x = x0 + i;
            out.set(x, y, modulate(src.get(x, y), d));
        }
    }
    out
}

/// Texture ▸ Eroded surface: `ErosionGen::new(w+10, 400, Scale)`, one
/// `next_row` per image row, `d = trunc(n/8) * Depth / 100`.
pub fn eroded(src: &Image, roi: Rect, p: &ErodedTextureParams) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    let (yb0, h) = roi_bu(src, roi);
    if w == 0 || h == 0 {
        return out;
    }
    let mut rng = LcgRand::new(p.seed);
    let depth = p.depth.clamp(1, 100);
    let mut field = match p.grains {
        Some((gx, gy)) => ErosionGen::with_grains(w + 10, 400, (gx.max(1), gy.max(1))),
        None => ErosionGen::new(
            w + 10,
            400,
            p.scale
                .clamp(1, crate::ops::fx::texture_fill::strand::MAX_EROSION_DEGREE),
        ),
    };
    let z = p.zoom.max(1.0);
    if z <= 1.0 {
        for r in 0..h {
            let y = bu(src.h, yb0 + r);
            let row = field.next_row(&mut rng, w + 10);
            for i in 0..w {
                let d = (row[i] as i32 / 8) * depth / 100;
                let x = x0 + i;
                out.set(x, y, modulate(src.get(x, y), d));
            }
        }
        return out;
    }
    // Enlarged: a field of 1/z the size, read with bilinear interpolation.
    let fw = (w as f32 / z).ceil() as usize + 2;
    let fh = (h as f32 / z).ceil() as usize + 2;
    let rows: Vec<Vec<i16>> = (0..fh)
        .map(|_| field.next_row(&mut rng, fw + 10)[..fw].to_vec())
        .collect();
    for r in 0..h {
        let y = bu(src.h, yb0 + r);
        let fy = r as f32 / z;
        let (j, ty) = (fy as usize, fy.fract());
        for i in 0..w {
            let fx = i as f32 / z;
            let (k, tx) = (fx as usize, fx.fract());
            let at = |jj: usize, kk: usize| rows[jj][kk] as f32;
            let top = at(j, k) * (1.0 - tx) + at(j, k + 1) * tx;
            let bottom = at(j + 1, k) * (1.0 - tx) + at(j + 1, k + 1) * tx;
            let v = (top * (1.0 - ty) + bottom * ty) as i32;
            let d = (v / 8) * depth / 100;
            let x = x0 + i;
            out.set(x, y, modulate(src.get(x, y), d));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                im.set(
                    x,
                    y,
                    [(x * 255 / w.max(1)) as u8, (y * 255 / h.max(1)) as u8, 128],
                );
            }
        }
        im
    }

    #[test]
    fn floor_quirk() {
        assert_eq!(q16(17), 1);
        assert_eq!(q16(16), 1);
        assert_eq!(q16(1), 0);
        assert_eq!(q16(0), -1); // frac 16
        assert_eq!(q16(-1), -1);
        assert_eq!(q16(-16), -2);
        assert_eq!(q16(-17), -2);
    }

    #[test]
    fn means_of_builtins() {
        assert_eq!(texture_mean(&builtin(BuiltinTexture::Canvas)), 140);
        assert_eq!(texture_mean(&builtin(BuiltinTexture::Cracks)), 135);
        assert_eq!(texture_mean(&builtin(BuiltinTexture::Mosaic)), 105);
        assert_eq!(texture_mean(&builtin(BuiltinTexture::Padding)), 104);
    }

    #[test]
    fn zero_displacement_samples_texel() {
        let tex = builtin(BuiltinTexture::Canvas);
        // shift 0 -> q = -1, frac 16: full weight on (x, yb)
        let v = sample(&tex, 3, 5, 0, 0);
        assert_eq!(v, max3(tex.get(3, bu(tex.h, 5))) as i32);
        // positive shift 16 -> one texel right/up
        let v = sample(&tex, 3, 5, 16, 16);
        assert_eq!(v, max3(tex.get(4, bu(tex.h, 6))) as i32);
    }

    #[test]
    fn modulation_known_values() {
        assert_eq!(modulate([200, 100, 0], 64), [250, 150, 50]);
        assert_eq!(modulate([0, 0, 0], 100), [0, 0, 0]);
        // floor shift for negatives: 200*-1>>8 = -1
        assert_eq!(modulate([200, 10, 0], -1), [199, 9, 0]);
    }

    #[test]
    fn deterministic_roi_and_tiny_sizes() {
        let src = gradient(23, 17);
        let roi = Rect {
            x: 3,
            y: 4,
            w: 12,
            h: 9,
        };
        type Run = Box<dyn Fn(&Image, Rect) -> Image>;
        let runs: Vec<Run> = vec![
            Box::new(|s, r| canvas(s, r, &BitmapTextureParams::canvas_default())),
            Box::new(|s, r| cracks(s, r, &BitmapTextureParams::cracks_default())),
            Box::new(|s, r| mosaic(s, r, &BitmapTextureParams::mosaic_default())),
            Box::new(|s, r| padding(s, r, &BitmapTextureParams::padding_default())),
            Box::new(|s, r| {
                custom(
                    s,
                    r,
                    &gradient(5, 3),
                    &BitmapTextureParams::custom_default(),
                )
            }),
            Box::new(|s, r| noise(s, r, &NoiseTextureParams::default())),
            Box::new(|s, r| eroded(s, r, &ErodedTextureParams::default())),
        ];
        for f in &runs {
            let a = f(&src, roi);
            assert_eq!(a, f(&src, roi));
            for y in 0..src.h {
                for x in 0..src.w {
                    if !roi.contains(x, y) {
                        assert_eq!(a.get(x, y), src.get(x, y));
                    }
                }
            }
            assert_ne!(a, src, "effect changed nothing");
            for (w, h) in [(1, 1), (1, 7), (7, 1)] {
                let s = gradient(w, h);
                let _ = f(&s, s.rect());
                let _ = f(
                    &s,
                    Rect {
                        x: w - 1,
                        y: h - 1,
                        w: 5,
                        h: 5,
                    },
                );
            }
            let big = Rect {
                x: 20,
                y: 10,
                w: 100,
                h: 100,
            };
            let _ = f(&src, big);
        }
    }

    #[test]
    fn extreme_params_do_not_panic() {
        let src = gradient(9, 9);
        let p = BitmapTextureParams {
            depth: i32::MAX,
            grain_x: i32::MAX,
            grain_y: -5,
            seed: 7,
        };
        let _ = canvas(&src, src.rect(), &p);
        let p = NoiseTextureParams {
            depth: 1000,
            grain_x: 0,
            grain_y: 99,
            seed: 0,
        };
        let _ = noise(&src, src.rect(), &p);
        let p = ErodedTextureParams {
            scale: 99,
            depth: -4,
            seed: 3,
            ..Default::default()
        };
        let _ = eroded(&src, src.rect(), &p);
    }

    /// A larger slate is coarser: the relief changes more slowly from pixel to
    /// pixel (a coarser grain of the erosion field itself only folds into
    /// fine noise).
    #[test]
    fn a_larger_slate_is_coarser() {
        let src = Image::new(160, 120, [128; 3]);
        let roughness = |zoom: f32| {
            let out = eroded(
                &src,
                src.rect(),
                &ErodedTextureParams {
                    zoom,
                    ..Default::default()
                },
            );
            let mut diff = 0u64;
            for y in 0..out.h {
                for x in 1..out.w {
                    diff += (out.get(x, y)[0] as i64 - out.get(x - 1, y)[0] as i64).unsigned_abs();
                }
            }
            diff
        };
        let (a, b, c) = (roughness(1.0), roughness(2.0), roughness(4.0));
        assert!(a > b && b > c, "{a} {b} {c}");
    }
}

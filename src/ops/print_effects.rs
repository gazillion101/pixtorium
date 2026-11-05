//! Effects › Retro & glitch › Halftone and Dither (UX-358).
//!
//! - Halftone: the picture as the dots (or lines) of a printing screen: the
//!   darker a spot, the bigger the dot. One black screen, or four inks
//!   (cyan, magenta, yellow, black) each on its own angle, as in print.
//! - Dither: the picture in few colors, the missing tones made by patterns
//!   of the colors that are there: error diffusion (Floyd-Steinberg,
//!   Atkinson) or an ordered pattern, in a palette (black and white, grays,
//!   the 8 colors of the screen's corners, a Game Boy's greens, CGA's) and,
//!   if wanted, in big pixels.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::{prepared, rows, wide_blurred};

fn put(out: &mut Image, roi: Rect, w: usize, pixels: &[[f32; 3]]) {
    for (i, p) in pixels.iter().enumerate() {
        out.set(
            roi.x + i % w,
            roi.y + i / w,
            p.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8),
        );
    }
}

/// The inks of a halftone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HalftoneMode {
    /// Black on white.
    Mono,
    /// Cyan, magenta, yellow and black, each on its own angle.
    Cmyk,
}

/// The mark of a halftone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HalftoneShape {
    Round,
    /// Lines that thicken, as in an engraving.
    Line,
}

/// Halftone's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct HalftoneParams {
    pub mode: HalftoneMode,
    pub shape: HalftoneShape,
    /// The screen's pitch: the distance between dots, pixels.
    pub size: u32,
    /// The screen's angle, degrees.
    pub angle: i32,
}

impl Default for HalftoneParams {
    fn default() -> Self {
        HalftoneParams {
            mode: HalftoneMode::Cmyk,
            shape: HalftoneShape::Round,
            size: 10,
            angle: 15,
        }
    }
}

/// How much of the pixel `(x, y)` a screen of `pitch` at `angle` covers
/// with ink where the darkness is read from `dark` (a plane, 0..1).
#[allow(clippy::too_many_arguments)]
fn screen(
    dark: &[f32],
    w: usize,
    h: usize,
    x: f32,
    y: f32,
    pitch: f32,
    angle: f32,
    shape: HalftoneShape,
) -> f32 {
    let (s, c) = angle.sin_cos();
    let (u, v) = (x * c + y * s, -x * s + y * c);
    let (iu, iv) = ((u / pitch).floor(), (v / pitch).floor());
    let (cu, cv) = ((iu + 0.5) * pitch, (iv + 0.5) * pitch);
    // The cell's center back in the picture, where the darkness is read.
    let (sx, sy) = (cu * c - cv * s, cu * s + cv * c);
    let d = {
        let (px, py) = (
            (sx - 0.5).clamp(0.0, w as f32 - 1.0),
            (sy - 0.5).clamp(0.0, h as f32 - 1.0),
        );
        dark[py as usize * w + px as usize].clamp(0.0, 1.0)
    };
    match shape {
        HalftoneShape::Round => {
            // Dots that grow with the darkness, until they touch.
            let r = pitch * 0.5 * d.sqrt() * 1.13;
            let dist = ((u - cu).powi(2) + (v - cv).powi(2)).sqrt();
            // A dot too small to see fades out, not to a pixel.
            (r - dist + 0.5).clamp(0.0, 1.0) * (r * 2.0).min(1.0)
        }
        HalftoneShape::Line => {
            let half = pitch * 0.5 * d;
            ((half - (v - cv).abs()) + 0.5).clamp(0.0, 1.0) * (half * 2.0).min(1.0)
        }
    }
}

/// Makes a halftone of `roi` of `src`; pixels outside are unchanged.
pub fn halftone(src: &Image, roi: Rect, p: &HalftoneParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let pitch = p.size.clamp(2, 120) as f32;
    let angle = (p.angle as f32).to_radians();
    // The picture, a little smoothed, so a dot reads its spot and not a pixel.
    let smooth = |plane: Vec<f32>| wide_blurred(&plane, w, h, (pitch * 0.35).max(0.8));
    let pixels = match p.mode {
        HalftoneMode::Mono => {
            let dark = smooth(
                c.iter()
                    .map(|q| 1.0 - (0.3 * q[0] + 0.59 * q[1] + 0.11 * q[2]))
                    .collect(),
            );
            rows(h, |y| {
                (0..w)
                    .map(|x| {
                        let ink = screen(
                            &dark,
                            w,
                            h,
                            x as f32 + 0.5,
                            y as f32 + 0.5,
                            pitch,
                            angle,
                            p.shape,
                        );
                        let v = 1.0 - ink;
                        [v, v, v]
                    })
                    .collect()
            })
        }
        HalftoneMode::Cmyk => {
            // The four inks of every pixel.
            let mut cyan = Vec::with_capacity(w * h);
            let mut magenta = Vec::with_capacity(w * h);
            let mut yellow = Vec::with_capacity(w * h);
            let mut black = Vec::with_capacity(w * h);
            for q in &c {
                let k = 1.0 - q[0].max(q[1]).max(q[2]);
                let inv = if k < 0.999 { 1.0 / (1.0 - k) } else { 0.0 };
                cyan.push((1.0 - q[0] - k) * inv);
                magenta.push((1.0 - q[1] - k) * inv);
                yellow.push((1.0 - q[2] - k) * inv);
                black.push(k);
            }
            let (cyan, magenta, yellow, black) =
                (smooth(cyan), smooth(magenta), smooth(yellow), smooth(black));
            rows(h, |y| {
                (0..w)
                    .map(|x| {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        let ink = |plane: &[f32], deg: f32| {
                            screen(
                                plane,
                                w,
                                h,
                                px,
                                py,
                                pitch,
                                angle + deg.to_radians(),
                                p.shape,
                            )
                        };
                        let (cc, mm, yy, kk) = (
                            ink(&cyan, 15.0),
                            ink(&magenta, 75.0),
                            ink(&yellow, 0.0),
                            ink(&black, 45.0),
                        );
                        // Inks on white paper take away their complements.
                        [
                            (1.0 - cc) * (1.0 - kk),
                            (1.0 - mm) * (1.0 - kk),
                            (1.0 - yy) * (1.0 - kk),
                        ]
                    })
                    .collect()
            })
        }
    };
    put(&mut out, roi, w, &pixels);
    out
}

/// How a dither places its patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DitherMethod {
    /// Floyd-Steinberg error diffusion.
    Floyd,
    /// Atkinson's: lighter and harder, as on early Macs.
    Atkinson,
    /// An 8 by 8 ordered pattern.
    Ordered,
}

/// The colors a dither may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Palette {
    BlackWhite,
    Gray4,
    Gray16,
    /// The eight corners of the RGB cube.
    Rgb8,
    /// A Game Boy's four greens.
    GameBoy,
    /// CGA's black, cyan, magenta and white.
    Cga,
}

impl Palette {
    pub fn colors(self) -> Vec<[f32; 3]> {
        let hex = |h: u32| {
            [
                (h >> 16) as f32 / 255.0,
                ((h >> 8) & 255) as f32 / 255.0,
                (h & 255) as f32 / 255.0,
            ]
        };
        match self {
            Palette::BlackWhite => vec![[0.0; 3], [1.0; 3]],
            Palette::Gray4 => (0..4).map(|i| [i as f32 / 3.0; 3]).collect(),
            Palette::Gray16 => (0..16).map(|i| [i as f32 / 15.0; 3]).collect(),
            Palette::Rgb8 => (0..8)
                .map(|i| [(i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32])
                .collect(),
            Palette::GameBoy => vec![hex(0x0f380f), hex(0x306230), hex(0x8bac0f), hex(0x9bbc0f)],
            Palette::Cga => vec![[0.0; 3], hex(0x55ffff), hex(0xff55ff), [1.0; 3]],
        }
    }
}

/// Dither's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct DitherParams {
    pub palette: Palette,
    pub method: DitherMethod,
    /// The size of a dither pixel, pixels (1: the picture's own).
    pub pixel: u32,
}

impl Default for DitherParams {
    fn default() -> Self {
        DitherParams {
            palette: Palette::BlackWhite,
            method: DitherMethod::Floyd,
            pixel: 2,
        }
    }
}

fn nearest(palette: &[[f32; 3]], c: [f32; 3]) -> [f32; 3] {
    palette
        .iter()
        .copied()
        .min_by(|a, b| {
            let d = |p: &[f32; 3]| {
                (p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2) + (p[2] - c[2]).powi(2)
            };
            d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(c)
}

/// The 8 by 8 Bayer matrix's value at `(x, y)`, 0..1.
fn bayer(x: usize, y: usize) -> f32 {
    // Built by interleaving the bits of x and x ^ y.
    let (x, y) = (x % 8, y % 8);
    let (a, b) = (x ^ y, y);
    let mut v = 0usize;
    for bit in 0..3 {
        v |= ((b >> bit) & 1) << (2 * bit + 1);
        v |= ((a >> bit) & 1) << (2 * bit);
    }
    (v as f32 + 0.5) / 64.0
}

/// Dithers `roi` of `src`; pixels outside are unchanged.
pub fn dither(src: &Image, roi: Rect, p: &DitherParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let k = p.pixel.clamp(1, 32) as usize;
    let (sw, sh) = (w.div_ceil(k), h.div_ceil(k));
    // The picture reduced to the dither's pixels.
    let mut small = vec![[0.0f32; 3]; sw * sh];
    let mut count = vec![0.0f32; sw * sh];
    for y in 0..h {
        for x in 0..w {
            let i = (y / k) * sw + x / k;
            for j in 0..3 {
                small[i][j] += c[y * w + x][j];
            }
            count[i] += 1.0;
        }
    }
    for (s, n) in small.iter_mut().zip(&count) {
        *s = s.map(|v| v / n);
    }
    let palette = p.palette.colors();
    // The spread an ordered pattern needs: one step between tones.
    let step = 1.0 / (palette.len() as f32 - 1.0).max(1.0);
    let mut done = small.clone();
    match p.method {
        DitherMethod::Ordered => {
            for y in 0..sh {
                for x in 0..sw {
                    let t = (bayer(x, y) - 0.5) * step.max(0.5);
                    let q = small[y * sw + x].map(|v| v + t);
                    done[y * sw + x] = nearest(&palette, q);
                }
            }
        }
        DitherMethod::Floyd | DitherMethod::Atkinson => {
            let mut work = small.clone();
            let spread: &[(i32, i32, f32)] = if p.method == DitherMethod::Floyd {
                &[
                    (1, 0, 7.0 / 16.0),
                    (-1, 1, 3.0 / 16.0),
                    (0, 1, 5.0 / 16.0),
                    (1, 1, 1.0 / 16.0),
                ]
            } else {
                &[
                    (1, 0, 0.125),
                    (2, 0, 0.125),
                    (-1, 1, 0.125),
                    (0, 1, 0.125),
                    (1, 1, 0.125),
                    (0, 2, 0.125),
                ]
            };
            for y in 0..sh {
                for x in 0..sw {
                    let old = work[y * sw + x];
                    let new = nearest(&palette, old);
                    done[y * sw + x] = new;
                    let err = [old[0] - new[0], old[1] - new[1], old[2] - new[2]];
                    for &(dx, dy, wt) in spread {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if nx >= 0 && ny >= 0 && (nx as usize) < sw && (ny as usize) < sh {
                            let t = &mut work[ny as usize * sw + nx as usize];
                            for j in 0..3 {
                                t[j] += err[j] * wt;
                            }
                        }
                    }
                }
            }
        }
    }
    let pixels: Vec<[f32; 3]> = (0..w * h)
        .map(|i| done[(i / w / k) * sw + (i % w) / k])
        .collect();
    put(&mut out, roi, w, &pixels);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mean(img: &Image) -> f32 {
        img.px.iter().map(|p| p[0] as f32).sum::<f32>() / img.px.len() as f32
    }

    /// White stays white paper; the darker the picture, the more ink.
    #[test]
    fn halftone_inks_follow_the_darkness() {
        let w = |v: u8| Image::new(80, 80, [v, v, v]);
        let p = HalftoneParams {
            mode: HalftoneMode::Mono,
            ..Default::default()
        };
        assert_eq!(mean(&halftone(&w(255), w(255).rect(), &p)), 255.0);
        let (mid, dark) = (
            mean(&halftone(&w(128), w(128).rect(), &p)),
            mean(&halftone(&w(40), w(40).rect(), &p)),
        );
        assert!(dark < mid && mid < 255.0, "{dark} < {mid}");
        // A dot's area follows the darkness: a mid gray covers about half.
        assert!((mid - 128.0).abs() < 40.0, "{mid}");
        // The dots are dots: both black and white pixels.
        let img = halftone(&w(128), w(128).rect(), &p);
        assert!(img.px.iter().any(|q| q[0] < 30) && img.px.iter().any(|q| q[0] > 225));
    }

    /// Four inks give color: red is magenta and yellow ink, so green and
    /// blue are covered and red is not.
    #[test]
    fn halftone_cmyk_keeps_the_hue() {
        let img = Image::new(80, 80, [230, 30, 30]);
        let out = halftone(&img, img.rect(), &HalftoneParams::default());
        let m = |k: usize| out.px.iter().map(|p| p[k] as f32).sum::<f32>() / out.px.len() as f32;
        assert!(
            m(0) > m(1) + 40.0 && m(0) > m(2) + 40.0,
            "{} {} {}",
            m(0),
            m(1),
            m(2)
        );
    }

    /// Lines thicken with the darkness, and the size sets the pitch.
    #[test]
    fn halftone_lines_and_pitch() {
        let img = Image::new(60, 60, [100, 100, 100]);
        let p = HalftoneParams {
            mode: HalftoneMode::Mono,
            shape: HalftoneShape::Line,
            size: 12,
            angle: 0,
        };
        let out = halftone(&img, img.rect(), &p);
        // Along a column the ink repeats every 12 pixels.
        let col: Vec<u8> = (0..60).map(|y| out.get(5, y)[0]).collect();
        assert_eq!(col[3], col[15]);
        assert_eq!(col[8], col[20]);
        assert!(col.iter().any(|&v| v < 60) && col.iter().any(|&v| v > 200));
    }

    /// A dither uses only the palette's colors.
    #[test]
    fn dither_uses_only_the_palette() {
        let mut img = Image::new(64, 32, [0, 0, 0]);
        for y in 0..32 {
            for x in 0..64 {
                let v = (x * 4) as u8;
                img.set(x, y, [v, (y * 8) as u8, 255 - v]);
            }
        }
        for palette in [
            Palette::BlackWhite,
            Palette::Gray4,
            Palette::Rgb8,
            Palette::GameBoy,
            Palette::Cga,
        ] {
            for method in [
                DitherMethod::Floyd,
                DitherMethod::Atkinson,
                DitherMethod::Ordered,
            ] {
                let out = dither(
                    &img,
                    img.rect(),
                    &DitherParams {
                        palette,
                        method,
                        pixel: 1,
                    },
                );
                let colors = palette.colors();
                let ok = out.px.iter().all(|p| {
                    let q = p.map(|v| v as f32 / 255.0);
                    colors
                        .iter()
                        .any(|c| (0..3).all(|k| (c[k] - q[k]).abs() < 0.006))
                });
                assert!(ok, "{palette:?} {method:?}");
            }
        }
    }

    /// Black and white keeps the tones: a gradient's brightness holds.
    #[test]
    fn dither_keeps_the_average_tone() {
        let mut img = Image::new(100, 40, [0, 0, 0]);
        for y in 0..40 {
            for x in 0..100 {
                let v = (x * 255 / 99) as u8;
                img.set(x, y, [v, v, v]);
            }
        }
        for method in [
            DitherMethod::Floyd,
            DitherMethod::Atkinson,
            DitherMethod::Ordered,
        ] {
            let out = dither(
                &img,
                img.rect(),
                &DitherParams {
                    method,
                    pixel: 1,
                    ..Default::default()
                },
            );
            assert!(
                (mean(&out) - mean(&img)).abs() < 14.0,
                "{method:?}: {} vs {}",
                mean(&out),
                mean(&img)
            );
        }
    }

    /// Big pixels are blocks.
    #[test]
    fn dither_pixels_are_blocks() {
        let img = Image::new(40, 40, [90, 120, 150]);
        let out = dither(
            &img,
            img.rect(),
            &DitherParams {
                pixel: 4,
                ..Default::default()
            },
        );
        for by in 0..10 {
            for bx in 0..10 {
                let first = out.get(bx * 4, by * 4);
                for dy in 0..4 {
                    for dx in 0..4 {
                        assert_eq!(out.get(bx * 4 + dx, by * 4 + dy), first);
                    }
                }
            }
        }
    }

    /// The area is respected.
    #[test]
    fn halftone_and_dither_stay_in_their_area() {
        let img = Image::new(60, 60, [100, 150, 200]);
        let roi = Rect {
            x: 20,
            y: 20,
            w: 20,
            h: 20,
        };
        assert_eq!(
            halftone(&img, roi, &HalftoneParams::default()).get(5, 5),
            img.get(5, 5)
        );
        assert_eq!(
            dither(&img, roi, &DitherParams::default()).get(55, 55),
            img.get(55, 55)
        );
    }
}

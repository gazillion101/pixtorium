//! UX-208: Image › Frames, frames and mats: a
//! textured frame and a mat around the picture, the canvas grown for them,
//! on a layer of their own with a hole over the picture.
//!
//! Frames draws its frame with [`crate::ops::frame_materials`] (UX-247);
//! the tiled frame below is kept for the worked example.
//!
//! The frame is Small, Medium or Large (1/32, 1/16, 1/8 of
//! the picture's long side), the mat None to Large (0, 1/32, 1/16, 1/8).
//! Each side of the frame has its own turned copy of the texture, shaded
//! across the member by the shape's profile (Flat, Notched, Round) so it
//! looks lit from the light's side; the copy is stretched across the
//! member and repeated along it in whole copies that exactly fill the side;
//! the corners hold a whole copy, split along the diagonal. The mat is a
//! grey relief texture times the mat color, tiled, with a 4-pixel beveled
//! cut edge, lighter on the sides facing the light.
//!
//! The formulas run from the bottom row up; the result is turned the right
//! way up at the end. A picture narrower than the frame is wide still gets
//! a frame (nothing divides by zero), and the row above and the column
//! right of the picture are mat, so all four bevels are four pixels and
//! touch the picture.

use crate::core::{Image, Mask, Rgb};

include!("frames_tables.rs");

/// A texture in bottom-up order: row 0 is the bottom.
pub struct Tex {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Rgb>,
}

impl Tex {
    fn at(&self, r: usize, c: usize) -> Rgb {
        self.px[r.min(self.h - 1) * self.w + c.min(self.w - 1)]
    }

    /// A picture (top row first), turned to bottom-up order.
    pub fn from_image(img: &Image) -> Tex {
        let mut px = Vec::with_capacity(img.w * img.h);
        for r in 0..img.h {
            let y = img.h - 1 - r;
            px.extend_from_slice(&img.px[y * img.w..(y + 1) * img.w]);
        }
        Tex {
            w: img.w,
            h: img.h,
            px,
        }
    }
}

/// A built-in texture by name.
fn load(bytes: &[u8]) -> Option<Tex> {
    crate::formats::load_bytes(bytes, None)
        .ok()
        .map(|i| Tex::from_image(&i))
}

pub fn frame_texture(name: &str) -> Option<Tex> {
    FRAMES.iter().find(|f| f.0 == name).and_then(|f| load(f.2))
}

pub fn mat_texture(name: &str) -> Option<Tex> {
    MATS.iter().find(|m| m.0 == name).and_then(|m| load(m.1))
}

/// Light from: 0 top left, 1 top right, 2 bottom right, 3 bottom left,
/// 4 the center.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub shape: u8,
    pub light: u8,
    pub mat_color: Rgb,
}

/// The frame's and the mat's widths for a w x h picture.
pub fn widths(w: usize, h: usize, frame_size: Option<u8>, mat_size: u8) -> (usize, usize) {
    let m = w.max(h);
    let f = match frame_size {
        Some(0) => m / 32,
        Some(1) => m / 16,
        Some(2) => m / 8,
        _ => 0,
    };
    let mat = match mat_size {
        1 => m / 32,
        2 => m / 16,
        3 => m / 8,
        _ => 0,
    };
    (f, mat)
}

/// The brightness added at position `p` across a member, of `n`.
pub(crate) fn profile(n: i64, p: i64, shape: u8) -> i32 {
    (match shape {
        1 => {
            if p < (n + 3) / 6 {
                -40
            } else if p < (n + 2) / 4 {
                -80
            } else if p < (n + 1) / 3 {
                80
            } else if p < (2 * n + 1) / 3 {
                ((p - (n + 1) / 2) * 480) / n
            } else if p <= (3 * n + 2) / 4 {
                -80
            } else if p <= (5 * n + 3) / 6 {
                80
            } else {
                40
            }
        }
        2 => ((p - n / 2) * 160) / n,
        _ => {
            if p < n / 6 {
                -80
            } else if p <= 5 * n / 6 {
                0
            } else {
                80
            }
        }
    }) as i32
}

/// Side `s`'s copy of the (square) texture, turned and shaded.
fn side(t: &Tex, s: usize, look: &Look) -> Tex {
    let n = t.w.min(t.h);
    let l = look.light;
    let mut px = Vec::with_capacity(n * n);
    for r in 0..n {
        for c in 0..n {
            let v = match s {
                0 => t.at(r, c),
                1 => t.at(c, r),
                2 => t.at(n - 1 - r, c),
                _ => t.at(n - 1 - c, r),
            };
            let p = match (s, l) {
                (0, 0 | 1 | 4) | (2, 0 | 1) => r,
                (0, _) | (2, _) => n - 1 - r,
                (1, 0 | 3 | 4) | (3, 0 | 3) => n - 1 - c,
                _ => c,
            };
            let d = profile(n as i64, p as i64, look.shape);
            px.push(v.map(|x| (x as i32 + d).clamp(0, 255) as u8));
        }
    }
    Tex { w: n, h: n, px }
}

/// Copies of length L (and L + 1 from A on) that exactly fill a straight
/// part of length `s` after the corner `f`.
fn tiles(s: usize, f: usize) -> (usize, usize) {
    let q = s / f;
    if q == 0 {
        return (s.max(1), f + s);
    }
    let r = s % f;
    let l = f + r / q;
    let r2 = s - l * q;
    (l, f + s - r2 * (l + 1))
}

/// The frame layer for a w x h picture: the grown canvas (w + 2(F + M)
/// each way), the frame and the mat, transparent over the picture.
/// `frame` and `mat` are in bottom-up order.
pub fn render(
    w: usize,
    h: usize,
    f: usize,
    m: usize,
    frame: Option<&Tex>,
    mat: Option<&Tex>,
    look: &Look,
) -> (Image, Mask) {
    let im = f + m;
    let (ww, hh) = (w + 2 * im, h + 2 * im);
    let sides: Vec<Tex> = match frame {
        Some(t) if f > 0 => (0..4).map(|s| side(t, s, look)).collect(),
        _ => Vec::new(),
    };
    let tinted: Option<Tex> = mat.filter(|_| m > 0).map(|t| Tex {
        w: t.w,
        h: t.h,
        px: t
            .px
            .iter()
            .map(|p| {
                let v = (p[0].max(1)) as u32;
                look.mat_color
                    .map(|c| ((v * c as u32 + 127) / 255).min(255) as u8)
            })
            .collect(),
    });
    let (l1, a1) = if f > 0 { tiles(ww - 2 * f, f) } else { (1, 0) };
    let (l2, b2) = if f > 0 { tiles(hh - 2 * f, f) } else { (1, 0) };
    let n = sides.first().map_or(1, |t| t.w);
    let corner = |s: usize, x: usize, y: usize| -> Option<Rgb> {
        let t = sides.get(s)?;
        let xx = if x < f { x } else { x + f - ww };
        let yy = if y < f { y } else { y + f - hh };
        Some(t.at(n * yy / f, n * xx / f))
    };
    let straight = |s: usize, x: usize, y: usize| -> Option<Rgb> {
        let t = sides.get(s)?;
        if s == 0 || s == 2 {
            let (base, len) = if x < a1 { (f, l1) } else { (a1, l1 + 1) };
            let tx = ((x - base) % len) * n / len;
            let yy = if y < f { y } else { y + f - hh };
            Some(t.at(n * yy / f, tx))
        } else {
            let xx = if x < f { x } else { x + f - ww };
            let ty = if y < b2 {
                ((y - f) % l2) * n / l2
            } else {
                ((y - b2) % (l2 + 1)) * n / (l2 + 1)
            };
            Some(t.at(ty, n * xx / f))
        }
    };
    let l = look.light;
    let matpx = |x: usize, y: usize| -> Option<Rgb> {
        let t = tinted.as_ref()?;
        let p = t.at(y % t.h, x % t.w);
        let (xi, yi, wi, hi, imi) = (x as i64, y as i64, ww as i64, hh as i64, im as i64);
        let d = if imi - 5 < yi && yi < imi && yi <= xi && xi <= wi - yi {
            Some(imi - yi - if matches!(l, 2 | 3) { 5 } else { 0 })
        } else if imi - 5 < xi && xi < imi && xi < yi && yi < hi - xi {
            Some(imi - xi - if matches!(l, 0 | 3) { 5 } else { 0 })
        } else if wi - imi <= xi && xi < wi - imi + 4 && wi - xi < yi && yi < hi - wi + xi {
            Some(xi - (wi - imi) + 1 - if matches!(l, 1 | 2) { 5 } else { 0 })
        } else if hi - imi <= yi && yi < hi - imi + 4 && hi - yi <= xi && xi <= wi - hi + yi {
            Some(yi - (hi - imi) + 1 - if matches!(l, 0 | 1) { 5 } else { 0 })
        } else {
            None
        };
        Some(match d {
            Some(d) => p.map(|c| (c as i64 + 32 * d).clamp(0, 255) as u8),
            None => p,
        })
    };
    let mut img = Image::new(ww, hh, [0, 0, 0]);
    let mut alpha = Mask::empty(ww, hh);
    for y in 0..hh {
        for x in 0..ww {
            let v = if y < f {
                if x < y {
                    corner(3, x, y)
                } else if x < f {
                    corner(0, x, y)
                } else if x >= ww - f {
                    if x < ww - y {
                        corner(0, x, y)
                    } else {
                        corner(1, x, y)
                    }
                } else {
                    straight(0, x, y)
                }
            } else if y < f + m || (hh - f - m <= y && y < hh - f) {
                if x < f {
                    straight(3, x, y)
                } else if x >= ww - f {
                    straight(1, x, y)
                } else {
                    matpx(x, y)
                }
            } else if y >= hh - f {
                if x < hh - y {
                    corner(3, x, y)
                } else if x < f {
                    corner(2, x, y)
                } else if x >= ww - f {
                    if x + hh < ww + y {
                        corner(2, x, y)
                    } else {
                        corner(1, x, y)
                    }
                } else {
                    straight(2, x, y)
                }
            } else if x < f {
                straight(3, x, y)
            } else if x < f + m {
                matpx(x, y)
            } else if x >= ww - f - m {
                if x >= ww - f {
                    straight(1, x, y)
                } else {
                    matpx(x, y)
                }
            } else {
                None
            };
            if let Some(p) = v {
                // Bottom-up to top-down.
                let row = hh - 1 - y;
                img.set(x, row, p);
                alpha.set(x, row, 255);
            }
        }
    }
    (img, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Worked example 1 (12 x 12 frame texture, 4 x 4 mat, a 60 x 40
    /// picture, Large frame, Medium mat, Flat, light from the top left), at
    /// the points away from the picture's edge. (x, y) from the bottom,
    /// colors (B, G, R).
    #[test]
    fn the_worked_example_matches() {
        let t = Tex {
            w: 12,
            h: 12,
            px: (0..144)
                .map(|i| {
                    let (r, c) = ((i / 12) as u8, (i % 12) as u8);
                    [60 + 3 * r + 2 * c, 100 + 5 * c, 10 * r + 5]
                })
                .collect(),
        };
        let mat = Tex {
            w: 4,
            h: 4,
            px: (0..16)
                .map(|i| {
                    let v = 64 + 16 * (i / 4) as u8 + 8 * (i % 4) as u8;
                    [v, v, v]
                })
                .collect(),
        };
        let (f, m) = widths(60, 40, Some(2), 2);
        assert_eq!((f, m), (7, 3));
        let look = Look {
            shape: 0,
            light: 0,
            mat_color: [200, 150, 100],
        };
        let (img, alpha) = render(60, 40, f, m, Some(&t), Some(&mat), &look);
        assert_eq!((img.w, img.h), (80, 60));
        let at = |x: usize, y: usize| {
            let p = img.get(x, 59 - y);
            [p[2], p[1], p[0]]
        };
        for ((x, y), bgr) in [
            ((0, 0), [0, 20, 0]),
            ((3, 1), [0, 45, 0]),
            ((1, 3), [105, 125, 100]),
            ((6, 6), [105, 150, 110]),
            ((7, 0), [0, 20, 0]),
            ((12, 6), [105, 140, 106]),
            ((40, 2), [35, 140, 85]),
            ((79, 0), [0, 70, 0]),
            ((79, 6), [25, 70, 30]),
            ((73, 2), [35, 100, 69]),
            ((0, 30), [195, 185, 175]),
            ((6, 30), [0, 25, 0]),
            ((79, 30), [25, 25, 12]),
            ((73, 30), [85, 185, 142]),
            ((7, 7), [149, 176, 203]),
            ((8, 9), [0, 0, 0]),
            ((30, 9), [70, 88, 107]),
            ((9, 30), [0, 0, 0]),
            ((30, 59), [15, 115, 69]),
            ((0, 59), [195, 230, 193]),
            ((79, 59), [25, 70, 30]),
        ] {
            assert_eq!(at(x, y), bgr, "({x}, {y})");
        }
        assert_eq!(alpha.get(13, 59 - 13), 0, "the picture shows through");
        assert_eq!(alpha.get(0, 0), 255);
        // The row above and the column right of the picture are mat.
        assert_eq!(alpha.get(70, 59 - 30), 255);
        assert_eq!(alpha.get(30, 59 - 50), 255);
    }

    #[test]
    fn profiles_match_the_reference() {
        let p = |s| (0..12).map(|i| profile(12, i, s)).collect::<Vec<_>>();
        assert_eq!(p(0), [-80, -80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 80]);
        assert_eq!(p(1), [-40, -40, -80, 80, -80, -40, 0, 40, -80, -80, 80, 40]);
        assert_eq!(p(2), [-80, -66, -53, -40, -26, -13, 0, 13, 26, 40, 53, 66]);
    }

    /// A picture much longer than wide does not divide by zero.
    #[test]
    fn a_thin_picture_gets_a_frame() {
        let t = frame_texture("bark_1").unwrap();
        let look = Look {
            shape: 1,
            light: 4,
            mat_color: [255, 255, 255],
        };
        let (f, m) = widths(10, 200, Some(2), 0);
        let (img, _) = render(10, 200, f, m, Some(&t), None, &look);
        assert_eq!((img.w, img.h), (10 + 2 * f, 200 + 2 * f));
    }

    #[test]
    fn every_built_in_texture_decodes() {
        for (name, _, _) in FRAMES {
            let t = frame_texture(name).unwrap();
            assert!(t.w >= 256 && t.w == t.h, "{name}");
        }
        for (name, _) in MATS {
            assert_eq!(mat_texture(name).unwrap().w, 96, "{name}");
        }
    }
}

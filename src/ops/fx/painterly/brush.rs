//! Brush engine shared by Automatic brush, Oil paint, Manual painting and
//! Advanced Painter.
//!
//! All four use the same shape functions, the same seven 32x32 brush
//! bitmaps, the same dab routine and the same "oil" relief pass; they differ in how they place dabs and pick colors. See
//! `specs/painterly.md`, section "Brush engine".
//!
//! A brush is an `S`x`S` byte mask (`S` = brush size). It is built by calling
//! a *shape function* `f(i, j)` for every mask cell; `f` returns
//! "outsideness" (0 = fully painted, 255 = untouched) and the mask stores
//! `255 - f`. The brush direction is given as a fixed-point unit vector
//! `(c, s) = (cos, sin) * 128`.

use crate::core::{Image, Rect, Rgb};

use crate::ops::fx::painterly::brush_bitmaps as bm;

/// Largest brush mask side accepted (for the interactive tools the size is
/// the brush footprint).
pub const MAX_BRUSH_SIZE: usize = 2048;

/// The "Shape" picker.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum BrushShape {
    /// 25000 "Elliptic" (the default everywhere).
    #[default]
    Elliptic,
    /// 25001 "Double Elliptic": union of the ellipse and the same ellipse
    /// turned by 90 degrees.
    DoubleElliptic,
    /// 25002 "Rectangular".
    Rectangular,
    /// 25003 "Thick" (bitmap THICK).
    Thick,
    /// 25004 "Finger" (bitmap FINGER).
    Finger,
    /// 25005 "Radiant" (bitmap RADIANT).
    Radiant,
    /// 25006 "Five strokes" (bitmap FIVE).
    FiveStrokes,
    /// 25007 "Random strokes" (bitmap RANDOM).
    RandomStrokes,
    /// 25008 "Wave" (bitmap WAVE).
    Wave,
    /// 25009 "Star" (bitmap STAR).
    Star,
    /// 25010 "From file...": any image; bright pixels paint.
    Custom(Image),
}

impl BrushShape {
    fn bitmap(&self) -> Option<&'static [u8; 1024]> {
        Some(match self {
            BrushShape::Thick => &bm::THICK,
            BrushShape::Finger => &bm::FINGER,
            BrushShape::Radiant => &bm::RADIANT,
            BrushShape::FiveStrokes => &bm::FIVE,
            BrushShape::RandomStrokes => &bm::RANDOM,
            BrushShape::Wave => &bm::WAVE,
            BrushShape::Star => &bm::STAR,
            _ => return None,
        })
    }
}

/// `(trunc(cos(a)*128), trunc(sin(a)*128))` with `a = deg * 3.1415 / 180`
/// (multiplied by the constant 0.01745277777777778 = 3.1415/180 and
/// truncated toward zero).
pub fn direction_from_angle(deg: i32) -> (i32, i32) {
    /// The degree-to-radian factor, 3.1415/180 (not PI/180).
    const DEG: f64 = 0.017_452_777_777_777_78;
    let a = deg as f64 * DEG;
    ((a.cos() * 128.0) as i32, (a.sin() * 128.0) as i32)
}

/// Rotated cell coordinates shared by every shape: `h = S/2`, `dx = i-h`,
/// `dy = j-h`, `u = (c*dx + s*dy) >> 7`, `v = (s*dx - c*dy) >> 7`
/// (arithmetic shifts, i.e. floor division by 128).
#[inline]
fn rotate(i: i64, j: i64, size: i64, c: i64, s: i64) -> (i64, i64) {
    let h = size / 2;
    let (dx, dy) = (i - h, j - h);
    ((c * dx + s * dy) >> 7, (s * dx - c * dy) >> 7)
}

/// Elliptic shape. `aspect` is the minor/major
/// axis ratio in percent, `edge` the soft border width in tenths of the size.
fn elliptic(i: i64, j: i64, size: i64, aspect: i64, c: i64, s: i64, edge: i64) -> u8 {
    let (u, v) = rotate(i, j, size, c, s);
    let q = 100 * v / aspect;
    let d = size * size / 4 - u * u - q * q;
    if d < 0 {
        return 255;
    }
    if edge == 0 {
        return 0;
    }
    let e = edge * size / 10;
    let e2 = e * e;
    if e2 < d || e2 == 0 {
        return 0;
    }
    (255 - 255 * d / e2) as u8
}

/// Rectangular shape: a square inset by `11*S/50` on every
/// side; `aspect` scales the inset across the stroke (`u` axis). The soft
/// edge is linear in the distance to the nearest side.
fn rectangular(i: i64, j: i64, size: i64, aspect: i64, c: i64, s: i64, edge: i64) -> u8 {
    let h = size / 2;
    let (u, v) = rotate(i, j, size, c, s);
    let (uu, vv) = (u + h, v + h);
    let m = 11 * size / 50;
    let am = aspect * m / 100;
    let du = (size - uu - am).min(uu - am);
    if du < 0 {
        return 255;
    }
    let dv = (vv - m).min(size - m - vv);
    if dv < 0 {
        return 255;
    }
    if edge == 0 {
        return 0;
    }
    let d = dv.min(du);
    let e = edge * size / 10;
    if e < d || e == 0 {
        return 0;
    }
    (255 - 255 * d / e) as u8
}

/// Built-in bitmap shape: the 32x32 picture is stretched
/// over the brush square and rotated; the bitmaps are 24-bit so the value is
/// `255 - (b+g+r)/3` (white paints). Rows are BMP rows (bottom-up).
fn bitmap_shape(i: i64, j: i64, size: i64, c: i64, s: i64, bmp: &[u8; 1024]) -> u8 {
    let h = size / 2;
    let (u, v) = rotate(i, j, size, c, s);
    let n = bm::BITMAP_SIZE as i64;
    let bx = (u + h) * n / size;
    let by = (v + h) * n / size;
    if !(0..n).contains(&bx) || !(0..n).contains(&by) {
        return 255;
    }
    255 - bmp[(by * n + bx) as usize]
}

/// "From file" shape: the picture is scaled so that its
/// longer side spans the brush and centered along the shorter one; the value
/// is `255 - luminance` (bright pixels paint).
///
/// The loaded picture is top-down, unlike the bottom-up built-in bitmaps,
/// so its rows are flipped: file brushes appear the way they look in the
/// file, not upside down.
fn custom_shape(i: i64, j: i64, size: i64, c: i64, s: i64, img: &Image) -> u8 {
    let (fw, fh) = (img.w as i64, img.h as i64);
    if fw == 0 || fh == 0 || img.px.len() < img.w * img.h {
        return 255;
    }
    let h = size / 2;
    let (u, v) = rotate(i, j, size, c, s);
    let m = fw.max(fh);
    let mut bx = (u + h) * m / size;
    let mut by = (v + h) * m / size;
    if m == fw {
        by += (fh - m) / 2;
    } else {
        bx += (fw - m) / 2;
    }
    if !(0..fw).contains(&bx) || !(0..fh).contains(&by) {
        return 255;
    }
    let p = img.get(bx as usize, (fh - 1 - by) as usize);
    255 - ((p[0] as u32 + p[1] as u32 + p[2] as u32) / 3) as u8
}

/// The shape function `f(i, j)`: 0 = paint fully, 255 = leave untouched.
#[allow(clippy::too_many_arguments)]
pub fn shape_value(
    shape: &BrushShape,
    i: i64,
    j: i64,
    size: i64,
    aspect: i64,
    c: i64,
    s: i64,
    edge: i64,
) -> u8 {
    match shape {
        BrushShape::Elliptic => elliptic(i, j, size, aspect, c, s, edge),
        // Min of the ellipse at (c, s) and at (-s, c).
        BrushShape::DoubleElliptic => {
            elliptic(i, j, size, aspect, c, s, edge).min(elliptic(i, j, size, aspect, -s, c, edge))
        }
        BrushShape::Rectangular => rectangular(i, j, size, aspect, c, s, edge),
        BrushShape::Custom(img) => custom_shape(i, j, size, c, s, img),
        other => match other.bitmap() {
            Some(b) => bitmap_shape(i, j, size, c, s, b),
            None => 255,
        },
    }
}

/// A square brush mask (`size`x`size`, row-major, 255 = full paint).
#[derive(Clone, Debug, PartialEq)]
pub struct BrushMask {
    pub size: usize,
    pub data: Vec<u8>,
}

impl BrushMask {
    /// Builds the mask: `mask[j*S + i] = 255 - f(i, j)`.
    ///
    /// `aspect` is clamped to at least 1 (the UI allows 5..100; 0 would
    /// divide by zero) and `edge` to 0..=100; `size` to 1..=[`MAX_BRUSH_SIZE`].
    pub fn new(shape: &BrushShape, size: usize, aspect: i32, edge: i32, c: i32, s: i32) -> Self {
        let size = size.clamp(1, MAX_BRUSH_SIZE);
        let aspect = (aspect as i64).max(1);
        let edge = (edge as i64).clamp(0, 100);
        let mut data = vec![0u8; size * size];
        for j in 0..size {
            for i in 0..size {
                let f = shape_value(
                    shape,
                    i as i64,
                    j as i64,
                    size as i64,
                    aspect,
                    c as i64,
                    s as i64,
                    edge,
                );
                data[j * size + i] = 255 - f;
            }
        }
        BrushMask { size, data }
    }

    /// Mask value at cell `(i, j)`; 0 outside.
    #[inline]
    pub fn at(&self, i: isize, j: isize) -> u8 {
        let n = self.size as isize;
        if i < 0 || j < 0 || i >= n || j >= n {
            0
        } else {
            self.data[j as usize * self.size + i as usize]
        }
    }
}

/// Half-open pixel span `[x0, x1) x [y0, y1)` of a canvas that a dab may
/// touch.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub x0: isize,
    pub y0: isize,
    pub x1: isize,
    pub y1: isize,
}

impl Area {
    pub fn of_rect(r: Rect) -> Self {
        Area {
            x0: r.x as isize,
            y0: r.y as isize,
            x1: (r.x + r.w) as isize,
            y1: (r.y + r.h) as isize,
        }
    }
}

/// One dab (the same for all four effects).
///
/// The dab covers columns `clamp(cx - S/2) .. clamp(cx + S/2)` (exclusive,
/// clamped to `area`) and likewise rows; mask cell for pixel `(x, y)` is
/// `(x - cx + S/2, y - cy + S/2)`. For an odd size the last mask
/// row and column are never used (`S/2` is rounded down on both sides).
///
/// For a mask value `m`: 0 leaves the pixel, otherwise
/// `out = (color*m + old*(255-m)) / 255` (truncating; `m = 255` gives the
/// color exactly). `modulate(x, y, m)` may change `m` per pixel (Advanced
/// Painter's texture).
pub fn dab(
    canvas: &mut Image,
    area: Area,
    cx: isize,
    cy: isize,
    mask: &BrushMask,
    color: Rgb,
    mut modulate: impl FnMut(isize, isize, u32) -> u32,
) {
    let h = (mask.size / 2) as isize;
    let x0 = (cx - h).clamp(area.x0, area.x1).max(0);
    let x1 = (cx + h).clamp(area.x0, area.x1).min(canvas.w as isize);
    let y0 = (cy - h).clamp(area.y0, area.y1).max(0);
    let y1 = (cy + h).clamp(area.y0, area.y1).min(canvas.h as isize);
    for y in y0..y1 {
        for x in x0..x1 {
            let m = mask.at(x - cx + h, y - cy + h) as u32;
            if m == 0 {
                continue;
            }
            let m = modulate(x, y, m).min(255);
            let old = canvas.get(x as usize, y as usize);
            let mut out = old;
            for k in 0..3 {
                out[k] = ((color[k] as u32 * m + old[k] as u32 * (255 - m)) / 255) as u8;
            }
            canvas.set(x as usize, y as usize, out);
        }
    }
}

/// The "oil" relief pass (shared by Oil paint, Manual painting and Advanced
/// Painter), processing the pixels of
/// `rect` of `img` for which `keep(x, y)` (rect-local coordinates) holds.
///
/// It keeps a ring of three rows; for rect row `y` the ring holds image rows
/// `first(y)` and `last(y)` (see below) and for every pixel
/// `A = img[last(y)][x]`, `B = img[first(y)][x-1]` (columns clamped to the
/// image). If `A == B` the pixel is left alone, else it becomes
/// `clamp(2A - B, 0, 255)` per channel. All reads see the image as it was
/// before the pass (the ring holds copies of rows not yet written).
///
/// Rows: the ring is primed with rows `top-1, top, top+1` (clamped) and one
/// more row is loaded per output row before processing it, so with
/// `L(0..) = top-1, top, top+1, top+1, top+2, ...` (each clamped to the
/// image) `first(y) = L(y+1)` and `last(y) = L(y+3)`; i.e. for `y >= 2`
/// `first = top+y-1`, `last = top+y+1`, but row 1 uses `first = top+1`
/// (one row too many is primed). The third priming row is clamped to the
/// image too (one-row images read no row out of range).
pub fn relief_pass(img: &mut Image, rect: Rect, mut keep: impl FnMut(usize, usize) -> bool) {
    if rect.is_empty() || img.w == 0 || img.h == 0 {
        return;
    }
    let src = img.clone();
    let hmax = img.h as isize - 1;
    let wmax = img.w as isize - 1;
    let top = rect.y as isize;
    let row_l = |j: isize| -> usize {
        let r = match j {
            0 => top - 1,
            1 => top,
            2 => top + 1,
            _ => top + j - 2,
        };
        r.clamp(0, hmax) as usize
    };
    for y in 0..rect.h {
        let oy = rect.y + y;
        if oy >= img.h {
            break;
        }
        let first = row_l(y as isize + 1);
        let last = row_l(y as isize + 3);
        for x in 0..rect.w {
            let ox = rect.x + x;
            if ox >= img.w || !keep(x, y) {
                continue;
            }
            let xa = (ox as isize).clamp(0, wmax) as usize;
            let xb = (ox as isize - 1).clamp(0, wmax) as usize;
            let a = src.get(xa, last);
            let b = src.get(xb, first);
            if a == b {
                continue;
            }
            let mut out = [0u8; 3];
            for k in 0..3 {
                out[k] = (2 * a[k] as i32 - b[k] as i32).clamp(0, 255) as u8;
            }
            img.set(ox, oy, out);
        }
    }
}

/// Integer square root: `trunc(sqrt(n))` in floating point.
#[inline]
pub fn isqrt(n: i64) -> i64 {
    (n as f64).sqrt() as i64
}

/// Intersection of two rectangles (empty when they do not overlap).
pub fn intersect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x.saturating_add(a.w)).min(b.x.saturating_add(b.w));
    let y1 = (a.y.saturating_add(a.h)).min(b.y.saturating_add(b.h));
    if x1 <= x0 || y1 <= y0 {
        Rect {
            x: x0,
            y: y0,
            w: 0,
            h: 0,
        }
    } else {
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fnv(bytes: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in bytes {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        h
    }

    /// Golden masks: FNV-1a hashes of reference masks of the elliptic,
    /// double elliptic, rectangular and bitmap shapes,
    /// (shape, size, aspect, edge, angle, hash).
    #[test]
    fn masks_match_the_golden_results() {
        let cases = [
            (BrushShape::Elliptic, 20, 30, 3, 45, 0xdf4823684b23f693),
            (BrushShape::Elliptic, 17, 100, 0, 0, 0x2423c96a67c58d56),
            (BrushShape::Elliptic, 33, 5, 10, 170, 0x24fb03c7f2d72360),
            (BrushShape::Elliptic, 9, 64, 7, 123, 0x42f4c0f14c9555cd),
            (BrushShape::Elliptic, 1, 30, 3, 45, 0xaf64724c8602eb6e),
            (BrushShape::Elliptic, 128, 30, 3, 45, 0x3cb508178615e797),
            (
                BrushShape::DoubleElliptic,
                20,
                30,
                3,
                45,
                0x353bf0d230e36e18,
            ),
            (
                BrushShape::DoubleElliptic,
                17,
                100,
                0,
                0,
                0x2423c96a67c58d56,
            ),
            (
                BrushShape::DoubleElliptic,
                33,
                5,
                10,
                170,
                0x9c69bdd83dd5bcd9,
            ),
            (
                BrushShape::DoubleElliptic,
                9,
                64,
                7,
                123,
                0x89bdc4f42e06051a,
            ),
            (BrushShape::DoubleElliptic, 1, 30, 3, 45, 0xaf64724c8602eb6e),
            (
                BrushShape::DoubleElliptic,
                128,
                30,
                3,
                45,
                0x3e68dd2718d7bbfe,
            ),
            (BrushShape::Rectangular, 20, 30, 3, 45, 0xdacc470a0ccdf8d0),
            (BrushShape::Rectangular, 17, 100, 0, 0, 0xdf1921b659cbeaff),
            (BrushShape::Rectangular, 33, 5, 10, 170, 0x202794c087a0cc8b),
            (BrushShape::Rectangular, 9, 64, 7, 123, 0x2e184ce8004952e9),
            (BrushShape::Rectangular, 1, 30, 3, 45, 0xaf64724c8602eb6e),
            (BrushShape::Rectangular, 128, 30, 3, 45, 0x1ff46c192cb28f53),
            (BrushShape::Star, 20, 30, 3, 45, 0xb799b61ed66667af),
            (BrushShape::Star, 17, 100, 0, 0, 0x9d36bb64ed18f6c2),
            (BrushShape::Star, 33, 5, 10, 170, 0xa4875ffecfe737b4),
            (BrushShape::Star, 9, 64, 7, 123, 0x8e7b9a1d804611d5),
            (BrushShape::Star, 1, 30, 3, 45, 0xaf63bd4c8601b7df),
            (BrushShape::Star, 128, 30, 3, 45, 0x3d937387a87b60b3),
            (BrushShape::Thick, 20, 30, 3, 45, 0x10fdc06712ba4112),
            (BrushShape::Thick, 17, 100, 0, 0, 0x14e63d1b6bde981e),
            (BrushShape::Thick, 33, 5, 10, 170, 0x24357c5a581005ce),
            (BrushShape::Thick, 9, 64, 7, 123, 0x1d7741ad6d3c1288),
            (BrushShape::Thick, 1, 30, 3, 45, 0xaf63bd4c8601b7df),
            (BrushShape::Thick, 128, 30, 3, 45, 0x0608784da3ff5fe4),
        ];
        for (shape, size, aspect, edge, angle, hash) in cases {
            let (c, s) = direction_from_angle(angle);
            let m = BrushMask::new(&shape, size, aspect, edge, c, s);
            assert_eq!(
                fnv(&m.data),
                hash,
                "{shape:?} {size} {aspect} {edge} {angle}"
            );
        }
    }

    #[test]
    fn default_direction_is_45_degrees() {
        // Manual painting starts (c, s) from 0.785375 rad: both truncate to 90.
        assert_eq!(direction_from_angle(45), (90, 90));
        assert_eq!(direction_from_angle(0), (128, 0));
        assert_eq!(direction_from_angle(90), (0, 127));
    }

    #[test]
    fn elliptic_known_values() {
        // S=20, aspect 100 (circle), edge 0: inside -> 0, outside -> 255.
        assert_eq!(elliptic(10, 10, 20, 100, 128, 0, 0), 0);
        assert_eq!(elliptic(0, 0, 20, 100, 128, 0, 0), 255);
        // Edge 3: e = 6, e2 = 36; at the center d = 100 > 36 -> 0.
        assert_eq!(elliptic(10, 10, 20, 100, 128, 0, 3), 0);
        // Cell (10, 1): dy = -9, u = 0, v = 9, q = 9, d = 100 - 81 = 19
        // -> 255 - 255*19/36 = 255 - 134 = 121.
        assert_eq!(elliptic(10, 1, 20, 100, 128, 0, 3), 121);
    }

    #[test]
    fn rectangular_known_values() {
        // S=20: m = 4, aspect 100 -> am = 4. Center: du = min(6, 6) = 6,
        // dv = 6 -> edge 0 gives 0; corner (0,0) is outside.
        assert_eq!(rectangular(10, 10, 20, 100, 128, 0, 0), 0);
        assert_eq!(rectangular(0, 0, 20, 100, 128, 0, 0), 255);
        // Edge 5: e = 10 >= d = 6 -> 255 - 255*6/10 = 102.
        assert_eq!(rectangular(10, 10, 20, 100, 128, 0, 5), 102);
    }

    #[test]
    fn masks_have_expected_coverage() {
        for shape in [
            BrushShape::Elliptic,
            BrushShape::DoubleElliptic,
            BrushShape::Rectangular,
            BrushShape::Thick,
            BrushShape::Finger,
            BrushShape::Radiant,
            BrushShape::FiveStrokes,
            BrushShape::RandomStrokes,
            BrushShape::Wave,
            BrushShape::Star,
        ] {
            let m = BrushMask::new(&shape, 20, 30, 3, 90, 90);
            let painted = m.data.iter().filter(|&&v| v > 0).count();
            assert!(painted > 0, "{shape:?} paints nothing");
            assert!(painted < 400, "{shape:?} paints everything");
        }
    }

    #[test]
    fn custom_shape_white_square_paints_everything() {
        let img = Image::new(4, 4, [255, 255, 255]);
        let m = BrushMask::new(&BrushShape::Custom(img), 8, 30, 0, 128, 0);
        // Row j = 0 has v = 4 -> by = 8*4/8 = 4, just outside the picture.
        assert!(m.data[..8].iter().all(|&v| v == 0));
        assert!(m.data[8..].iter().all(|&v| v == 255));
    }

    #[test]
    fn mask_sizes_are_clamped() {
        let m = BrushMask::new(&BrushShape::Elliptic, 0, 0, -5, 0, 0);
        assert_eq!(m.size, 1);
    }

    #[test]
    fn relief_pass_on_flat_image_is_identity() {
        let mut img = Image::new(5, 4, [10, 20, 30]);
        let before = img.clone();
        let r = img.rect();
        relief_pass(&mut img, r, |_, _| true);
        assert_eq!(img, before);
    }

    #[test]
    fn relief_pass_known_value() {
        // 3x3 black image with one gray pixel at (1, 2): for output (1, 1)
        // A = img[2][1] = 100, B = img[1][0] = 0 (row 1 primes first = 1) -> 200.
        let mut img = Image::new(3, 3, [0, 0, 0]);
        img.set(1, 2, [100, 100, 100]);
        let r = img.rect();
        relief_pass(&mut img, r, |_, _| true);
        assert_eq!(img.get(1, 1), [200, 200, 200]);
    }

    #[test]
    fn relief_pass_one_row_does_not_panic() {
        let mut img = Image::new(3, 1, [0, 0, 0]);
        img.set(1, 0, [200, 100, 50]);
        let r = img.rect();
        relief_pass(&mut img, r, |_, _| true);
    }
}

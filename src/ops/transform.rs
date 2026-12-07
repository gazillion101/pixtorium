//! Edit → Transformation: Size, Clip, Move, Flip, Rotate, Rubber and
//! Deformations.
//!
//! # Conventions
//!
//! * **Coordinates are 1/16 pixel fixed point.** Every geometric operation is
//!   an *inverse* mapping `dst (x·16, y·16) → src (sx, sy)`, evaluated by a
//!   shared warp engine (in place, or into a fragment).
//! * **Bilinear weights use a 1/15 step**: with `fx = sx & 15`, the weights
//!   are `(15-fx)` and `fx`, the four products are divided by 225
//!   (truncating). So a fraction of 15/16 already gives full weight to the
//!   next pixel. Neighbors outside the source take the background color.
//! * **The maths runs bottom-up**: row 0 is the bottom of the picture, and
//!   positive rotation angles are counter-clockwise. All maths here runs in
//!   that bottom-up space ("WA" coordinates), which fixes rounding, phase
//!   origins and the CW/CCW sense; our `Image` is top-down, so the functions
//!   flip on entry and exit.
//! * Integer arithmetic: `/` truncates toward zero, `>>` on fixed point is
//!   arithmetic (floor), float-to-integer conversion truncates. Intermediate
//!   products that could overflow 32 bits (selections larger than
//!   ~500–700 px) are computed in 64 bits (see the spec).
//!
//! # Whole image vs. selected area
//!
//! The in-place functions (`flip_*`, `deform`, `rubber`) correspond to the
//! "whole image" / painting / rectangle path: the ROI is warped in place and
//! the caller commits through the selection mask. For other area types the
//! operation *extracts a fragment* (pixels whose source falls outside the
//! selection become transparent), lets the user move/resize its rectangle,
//! and pastes it back with [`place_fragment`]; the `*_fragment` functions
//! produce that fragment.

use crate::core::{Image, Mask, Rect, Rgb};

// ---------------------------------------------------------------------------
// Fixed-point helpers
// ---------------------------------------------------------------------------

/// Float to integer: truncation toward zero.
#[inline]
fn ftol(v: f64) -> i64 {
    v.trunc() as i64
}

/// Bottom-up ("WA") copy of a top-down image.
fn to_wa(img: &Image) -> Image {
    let mut out = Image::new(img.w, img.h, [0; 3]);
    for y in 0..img.h {
        out.row_mut(img.h - 1 - y).copy_from_slice(img.row(y));
    }
    out
}

/// Inverse of [`to_wa`] (the flip is its own inverse).
fn from_wa(img: &Image) -> Image {
    to_wa(img)
}

fn mask_to_wa(m: &Mask) -> Mask {
    let mut out = Mask::empty(m.w, m.h);
    for y in 0..m.h {
        let (a, b) = (y * m.w, (m.h - 1 - y) * m.w);
        out.data[b..b + m.w].copy_from_slice(&m.data[a..a + m.w]);
    }
    out
}

/// Integer rectangle in WA (bottom-up) coordinates (x0, y0, w, h).
#[derive(Clone, Copy, Debug)]
struct WaRect {
    x0: i64,
    y0: i64,
    w: i64,
    h: i64,
}

fn rect_to_wa(r: Rect, img_h: usize) -> WaRect {
    WaRect {
        x0: r.x as i64,
        y0: img_h as i64 - (r.y + r.h) as i64,
        w: r.w as i64,
        h: r.h as i64,
    }
}

/// Clamp a rectangle to the image; returns `None` if empty.
pub fn clamp_rect(r: Rect, w: usize, h: usize) -> Option<Rect> {
    let x1 = (r.x + r.w).min(w);
    let y1 = (r.y + r.h).min(h);
    if r.x >= x1 || r.y >= y1 {
        return None;
    }
    Some(Rect {
        x: r.x,
        y: r.y,
        w: x1 - r.x,
        h: y1 - r.y,
    })
}

/// An inverse mapping in 1/16-pixel WA coordinates.
trait Map {
    fn map(&self, x16: i64, y16: i64) -> (i64, i64);
}

impl<F: Fn(i64, i64) -> (i64, i64)> Map for F {
    fn map(&self, x16: i64, y16: i64) -> (i64, i64) {
        self(x16, y16)
    }
}

/// 4-tap bilinear fetch with 1/15 weights. `get` returns `None` for pixels outside the source.
#[inline]
fn bilinear15(sx: i64, sy: i64, get: impl Fn(i64, i64) -> Option<Rgb>, bg: Rgb) -> Rgb {
    let (ix, iy) = (sx >> 4, sy >> 4);
    let (fx, fy) = ((sx & 15) as u32, (sy & 15) as u32);
    let p00 = get(ix, iy).unwrap_or(bg);
    let p10 = get(ix + 1, iy).unwrap_or(bg);
    let p11 = get(ix + 1, iy + 1).unwrap_or(bg);
    let p01 = get(ix, iy + 1).unwrap_or(bg);
    let w00 = (15 - fx) * (15 - fy);
    let w10 = fx * (15 - fy);
    let w01 = (15 - fx) * fy;
    let w11 = fx * fy;
    let mut out = [0u8; 3];
    for c in 0..3 {
        let s =
            w00 * p00[c] as u32 + w10 * p10[c] as u32 + w01 * p01[c] as u32 + w11 * p11[c] as u32;
        out[c] = (s / 225) as u8;
    }
    out
}

/// In-place warp engine: for every pixel of the
/// rectangle (clipped to the image) the inverse mapping is evaluated at
/// `(x·16, y·16)` and the source is sampled bilinearly; neighbors outside the
/// image take `bg`. Pixels outside the rectangle are copied unchanged.
fn warp_inplace(src: &Image, r: WaRect, bg: Rgb, m: &dyn Map) -> Image {
    let mut out = src.clone();
    let get = |x: i64, y: i64| {
        if x >= 0 && y >= 0 && (x as usize) < src.w && (y as usize) < src.h {
            Some(src.get(x as usize, y as usize))
        } else {
            None
        }
    };
    let x_end = (r.x0 + r.w).min(src.w as i64);
    let y_end = (r.y0 + r.h).min(src.h as i64);
    for y in r.y0.max(0)..y_end {
        for x in r.x0.max(0)..x_end {
            let (sx, sy) = m.map(x << 4, y << 4);
            out.set(x as usize, y as usize, bilinear15(sx, sy, get, bg));
        }
    }
    out
}

/// A transformed fragment waiting to be placed; transparency is a separate
/// 0/255 mask.
/// `x`, `y` are the fragment's top-left in (top-down) image coordinates and
/// may be negative (e.g. a rotated fragment larger than the image).
#[derive(Clone, Debug)]
pub struct Fragment {
    pub x: i64,
    pub y: i64,
    pub img: Image,
    pub alpha: Mask,
}

/// Fragment extraction (bilinear) — used by Rotate, Rubber and
/// Deformations in area mode. For each pixel of the rectangle (not clipped)
/// the source position rounded to nearest (`(s+8)>>4`) must lie inside the
/// image and the selection, otherwise the pixel is transparent; inside, the
/// value is the 1/15 bilinear sample. (Out-of-image neighbors are clamped
/// to the edge.)
fn extract_bilinear(src: &Image, sel: &Mask, r: WaRect, m: &dyn Map) -> (Image, Mask) {
    let (w, h) = (r.w.max(0) as usize, r.h.max(0) as usize);
    let mut img = Image::new(w, h, [0; 3]);
    let mut alpha = Mask::empty(w, h);
    let clampget = |x: i64, y: i64| {
        let x = x.clamp(0, src.w as i64 - 1) as usize;
        let y = y.clamp(0, src.h as i64 - 1) as usize;
        Some(src.get(x, y))
    };
    for j in 0..h {
        let y = r.y0 + j as i64;
        for i in 0..w {
            let x = r.x0 + i as i64;
            let (sx, sy) = m.map(x << 4, y << 4);
            let (rx, ry) = ((sx + 8) >> 4, (sy + 8) >> 4);
            if rx < 0 || ry < 0 || rx >= src.w as i64 || ry >= src.h as i64 {
                continue;
            }
            if sel.get(rx as usize, ry as usize) == 0 {
                continue;
            }
            img.set(i, j, bilinear15(sx, sy, clampget, [0; 3]));
            alpha.set(i, j, 255);
        }
    }
    (img, alpha)
}

/// Fragment extraction (nearest) — Flip and Move in area
/// mode: nearest (floor) source pixel, clamped to the image, transparent if
/// outside the selection. The loop is clipped to the image.
fn extract_nearest(src: &Image, sel: &Mask, r: WaRect, m: &dyn Map) -> (Image, Mask) {
    let (w, h) = (r.w.max(0) as usize, r.h.max(0) as usize);
    let mut img = Image::new(w, h, [0; 3]);
    let mut alpha = Mask::empty(w, h);
    let x_end = (r.x0 + r.w).min(src.w as i64);
    let y_end = (r.y0 + r.h).min(src.h as i64);
    for y in r.y0.max(0)..y_end {
        for x in r.x0.max(0)..x_end {
            let (sx, sy) = m.map(x << 4, y << 4);
            let px = (sx >> 4).clamp(0, src.w as i64 - 1) as usize;
            let py = (sy >> 4).clamp(0, src.h as i64 - 1) as usize;
            if sel.get(px, py) == 0 {
                continue;
            }
            let (i, j) = ((x - r.x0) as usize, (y - r.y0) as usize);
            img.set(i, j, src.get(px, py));
            alpha.set(i, j, 255);
        }
    }
    (img, alpha)
}

/// Convert a WA fragment (rows bottom-up, rect in WA) to a top-down [`Fragment`].
fn wa_fragment(img: Image, alpha: Mask, r: WaRect, img_h: usize) -> Fragment {
    Fragment {
        x: r.x0,
        y: img_h as i64 - (r.y0 + r.h),
        img: from_wa(&img),
        alpha: mask_to_wa(&alpha),
    }
}

// ---------------------------------------------------------------------------
// Size (ID 102)
// ---------------------------------------------------------------------------

/// Edit → Transformation → Size: resample the whole image to `w × h`.
///
/// Bilinear with 4-bit fractions and **top-left aligned** sample positions,
/// no box filtering when shrinking:
/// `sy = r·sh/dh`, `fy = ((r·sh)<<4)/dh & 15` (same for x),
/// `out = ((16-fx)(16-fy)·p00 + fx(16-fy)·p10 + (16-fx)fy·p01 + fx·fy·p11) >> 8`.
/// The right/bottom neighbor past the edge replicates the last pixel.
/// Rows are processed in the bottom-up storage order (matters only for the
/// alignment of the vertical sampling grid).
pub fn resize(src: &Image, w: usize, h: usize) -> Image {
    if w == 0 || h == 0 || src.w == 0 || src.h == 0 {
        return Image::new(w, h, [0; 3]);
    }
    // G-2: shrinking averages every source pixel an output pixel
    // covers, so fine detail turns into its mean color instead of
    // aliasing (sampling four pixels would act like nearest neighbor at
    // small sizes).
    if w <= src.w && h <= src.h && (w < src.w || h < src.h) {
        return shrink_area(src, w, h);
    }
    let s = to_wa(src);
    let (sw, sh, dw, dh) = (s.w as i64, s.h as i64, w as i64, h as i64);
    let mut out = Image::new(w, h, [0; 3]);
    for r in 0..dh {
        let sy = (sh * r / dh).min(sh - 1);
        let fy = ((((sh * r) << 4) / dh) & 15) as u32;
        let ra = s.row(sy as usize);
        let rb = s.row((sy + 1).min(sh - 1) as usize);
        for c in 0..dw {
            let sx = (c * sw / dw).min(sw - 1) as usize;
            let fx = ((((c * sw) << 4) / dw) & 15) as u32;
            let sx1 = (sx + 1).min(s.w - 1);
            let w00 = (16 - fx) * (16 - fy);
            let w10 = fx * (16 - fy);
            let w01 = (16 - fx) * fy;
            let w11 = fx * fy;
            let mut px = [0u8; 3];
            for k in 0..3 {
                let v = w00 * ra[sx][k] as u32
                    + w10 * ra[sx1][k] as u32
                    + w01 * rb[sx][k] as u32
                    + w11 * rb[sx1][k] as u32;
                px[k] = (v >> 8) as u8;
            }
            out.set(c as usize, r as usize, px);
        }
    }
    from_wa(&out)
}

/// For each of `n` output cells over `len` source cells: the source cells
/// it covers and how much of each (the weights sum to 1).
fn area_weights(len: usize, n: usize) -> Vec<Vec<(usize, f32)>> {
    let k = len as f64 / n as f64;
    (0..n)
        .map(|i| {
            let (a, b) = (i as f64 * k, (i + 1) as f64 * k);
            let mut v = Vec::new();
            let mut j = a.floor() as usize;
            while (j as f64) < b && j < len {
                let lo = a.max(j as f64);
                let hi = b.min((j + 1) as f64);
                if hi > lo {
                    v.push((j, ((hi - lo) / k) as f32));
                }
                j += 1;
            }
            v
        })
        .collect()
}

/// G-2: an area-averaging shrink (each output pixel is the mean of the
/// source area it covers), separable.
fn shrink_area(src: &Image, w: usize, h: usize) -> Image {
    let (wx, wy) = (area_weights(src.w, w), area_weights(src.h, h));
    // Columns first: src.h rows of w pixels.
    let mut mid = vec![[0f32; 3]; w * src.h];
    for y in 0..src.h {
        for (x, taps) in wx.iter().enumerate() {
            let mut acc = [0f32; 3];
            for &(sx, wt) in taps {
                let p = src.get(sx, y);
                for c in 0..3 {
                    acc[c] += wt * p[c] as f32;
                }
            }
            mid[y * w + x] = acc;
        }
    }
    let mut out = Image::new(w, h, [0; 3]);
    for (y, taps) in wy.iter().enumerate() {
        for x in 0..w {
            let mut acc = [0f32; 3];
            for &(sy, wt) in taps {
                let p = mid[sy * w + x];
                for c in 0..3 {
                    acc[c] += wt * p[c];
                }
            }
            out.set(x, y, acc.map(|v| (v + 0.5).clamp(0.0, 255.0) as u8));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Clip (ID 108)
// ---------------------------------------------------------------------------

/// Edit → Transformation → Clip: the image
/// becomes the selected rectangle, clamped to the image. Returns `None` if the
/// rectangle does not intersect the image.
pub fn clip(src: &Image, r: Rect) -> Option<Image> {
    clamp_rect(r, src.w, src.h).map(|r| src.crop(r))
}

// ---------------------------------------------------------------------------
// Flip (IDs 136 / 140)
// ---------------------------------------------------------------------------

fn flip_map(r: WaRect, vertical: bool) -> impl Fn(i64, i64) -> (i64, i64) {
    // Mirror mapping (vertical / horizontal):
    // s = ((2·x0 + w − 1) << 4) − x
    let cx = (2 * r.x0 + r.w - 1) << 4;
    let cy = (2 * r.y0 + r.h - 1) << 4;
    move |x, y| if vertical { (x, cy - y) } else { (cx - x, y) }
}

/// Flip Horizontal (ID 136): mirror the ROI left↔right in
/// place. The mapping is integral, so the bilinear engine reproduces pixels
/// exactly.
pub fn flip_horizontal(src: &Image, roi: Rect) -> Image {
    flip_impl(src, roi, false)
}

/// Flip Vertical (ID 140): mirror the ROI top↔bottom in place.
pub fn flip_vertical(src: &Image, roi: Rect) -> Image {
    flip_impl(src, roi, true)
}

fn flip_impl(src: &Image, roi: Rect, vertical: bool) -> Image {
    let Some(roi) = clamp_rect(roi, src.w, src.h) else {
        return src.clone();
    };
    let wa = to_wa(src);
    let r = rect_to_wa(roi, src.h);
    from_wa(&warp_inplace(&wa, r, [0; 3], &flip_map(r, vertical)))
}

/// Area-mode flip: nearest extraction of the mirrored
/// selection, to be placed with [`place_fragment`] (initially at its own rect).
pub fn flip_fragment(src: &Image, sel: &Mask, roi: Rect, vertical: bool) -> Fragment {
    let wa = to_wa(src);
    let r = rect_to_wa(roi, src.h);
    let (img, alpha) = extract_nearest(&wa, &mask_to_wa(sel), r, &flip_map(r, vertical));
    wa_fragment(img, alpha, r, src.h)
}

// ---------------------------------------------------------------------------
// Move (ID 167)
// ---------------------------------------------------------------------------

/// Edit → Transformation → Move, area mode: copy the selected
/// pixels (identity mapping, nearest extraction) into a fragment; the user then
/// drags/resizes its rectangle and [`place_fragment`] pastes it. The source
/// pixels are *not* erased (it works as a clone). Not available for
/// the whole image.
pub fn move_fragment(src: &Image, sel: &Mask, roi: Rect) -> Fragment {
    let wa = to_wa(src);
    let r = rect_to_wa(roi, src.h);
    let (img, alpha) = extract_nearest(&wa, &mask_to_wa(sel), r, &|x, y| (x, y));
    wa_fragment(img, alpha, r, src.h)
}

/// Move in painting mode (through the in-place warp engine): every
/// painted pixel takes the pixel `(dx, dy)` away from it, i.e. a clone brush
/// with offset `reference − brush`. `dx`, `dy` are in top-down pixels.
pub fn clone_offset(src: &Image, roi: Rect, dx: i64, dy: i64, bg: Rgb) -> Image {
    let Some(roi) = clamp_rect(roi, src.w, src.h) else {
        return src.clone();
    };
    let wa = to_wa(src);
    let r = rect_to_wa(roi, src.h);
    // WA y axis is flipped: a top-down offset dy is −dy in WA.
    let (ox, oy) = (dx << 4, (-dy) << 4);
    from_wa(&warp_inplace(&wa, r, bg, &move |x, y| (x - ox, y - oy)))
}

// ---------------------------------------------------------------------------
// Placement of a fragment (double-click to accept)
// ---------------------------------------------------------------------------

/// Paste a fragment scaled into the rectangle `(x, y, w, h)` (top-down image
/// coordinates, may extend past the image).
///
/// * Sampling is the Size resampler (4-bit bilinear, top-left aligned,
///   edge-replicated): fragment pixel `(c·fw/w, r·fh/h)`.
/// * A new selection mask is built from the bilinear *opacity* of the four
///   fragment neighbors (transparent = 0, opaque = 255, weights /256):
///   opacity ≥ 128 → selected. (The Edge "smooth" options do not blur this
///   mask.)
/// * Colors: transparent neighbors are replaced by the destination pixel
///   underneath before interpolating; if all four are transparent the
///   destination pixel is kept.
///
/// Returns the composited image (new pixels where the new mask is set) and
/// the new mask.
pub fn place_fragment(
    dst: &Image,
    frag: &Fragment,
    x: i64,
    y: i64,
    w: usize,
    h: usize,
) -> (Image, Mask) {
    let under = to_wa(dst);
    let fimg = to_wa(&frag.img);
    let falpha = mask_to_wa(&frag.alpha);
    let (fw, fh) = (fimg.w as i64, fimg.h as i64);
    let mut out = under.clone();
    let mut mask = Mask::empty(dst.w, dst.h);
    if fw == 0 || fh == 0 || w == 0 || h == 0 {
        return (dst.clone(), mask);
    }
    let (iw, ih) = (dst.w as i64, dst.h as i64);
    // Target rect in WA (L, T, R, B exclusive).
    let l = x;
    let rr = x + w as i64;
    let t = ih - (y + h as i64);
    let b = ih - y;
    let (cx0, cy0, cx1, cy1) = (l.max(0), t.max(0), rr.min(iw), b.min(ih));
    if cx0 >= cx1 || cy0 >= cy1 {
        return (dst.clone(), mask);
    }
    let rw = (rr - l).max(1);
    let rh = (b - t).max(1);
    let sxa = (cx0 - l) * fw / rw;
    let sxb = (cx1 - l) * fw / rw;
    let sya = (cy0 - t) * fh / rh;
    let syb = (cy1 - t) * fh / rh;
    let (spw, sph) = (sxb - sxa, syb - sya);
    let (dw, dh) = (cx1 - cx0, cy1 - cy0);
    let fget = |i: i64, j: i64| -> (Rgb, bool) {
        // Row buffers hold `spw` pixels starting at sxa plus one duplicated
        // pixel; the second row is not reloaded past `syb` (edge replicate).
        let i = (sxa + i.min(spw - 1).max(0)).clamp(0, fw - 1) as usize;
        let j = j.clamp(sya, (syb - 1).max(sya)).clamp(0, fh - 1) as usize;
        (fimg.get(i, j), falpha.get(i, j) != 0)
    };
    for yy in cy0..cy1 {
        let r = yy - cy0;
        let srow = r * sph / dh + sya;
        let fy = ((((r * sph) << 4) / dh) & 15) as u32;
        for xx in cx0..cx1 {
            let c = xx - cx0;
            let sx = c * spw / dw;
            let fx = ((((c * spw) << 4) / dw) & 15) as u32;
            let (a0, oa0) = fget(sx, srow);
            let (a1, oa1) = fget(sx + 1, srow);
            let (b0, ob0) = fget(sx, srow + 1);
            let (b1, ob1) = fget(sx + 1, srow + 1);
            let w00 = (16 - fx) * (16 - fy);
            let w10 = fx * (16 - fy);
            let w01 = (16 - fx) * fy;
            let w11 = fx * fy;
            let op = |o: bool| if o { 255u32 } else { 0 };
            let opacity = (op(oa0) * w00 + op(oa1) * w10 + op(ob0) * w01 + op(ob1) * w11) >> 8;
            let upx = under.get(xx as usize, yy as usize);
            let pick = |p: Rgb, o: bool| if o { p } else { upx };
            let (a0, a1, b0, b1) = (pick(a0, oa0), pick(a1, oa1), pick(b0, ob0), pick(b1, ob1));
            let mut px = [0u8; 3];
            for k in 0..3 {
                let v = w00 * a0[k] as u32
                    + w10 * a1[k] as u32
                    + w01 * b0[k] as u32
                    + w11 * b1[k] as u32;
                px[k] = (v >> 8) as u8;
            }
            if opacity >= 0x80 {
                out.set(xx as usize, yy as usize, px);
                mask.set(xx as usize, (ih - 1 - yy) as usize, 255);
            }
        }
    }
    (from_wa(&out), mask)
}

// ---------------------------------------------------------------------------
// Rotate (ID 137)
// ---------------------------------------------------------------------------

/// π/180 with π ≈ 3.1415.
const DEG2RAD: f64 = 0.01745277777777778;

/// `(C, S) = (trunc(cos·4096.5), trunc(sin·4096.5))`.
fn rot_coeffs(degrees: f64) -> (i64, i64) {
    let a = DEG2RAD * degrees;
    (ftol(a.cos() * 4096.5), ftol(a.sin() * 4096.5))
}

/// Rotation mapping: with `u = x − (W'−1)·8`, `v = y − (H'−1)·8`
/// (1/16 px, relative to the destination center),
/// `sx = (u·C + v·S)/4096 + (W−1)·8`, `sy = (v·C − u·S)/4096 + (H−1)·8`.
/// `dc` / `sc` are the doubled destination and source centers.
fn rot_map(
    c: i64,
    s: i64,
    dcx: i64,
    dcy: i64,
    scx: i64,
    scy: i64,
) -> impl Fn(i64, i64) -> (i64, i64) {
    move |x, y| {
        let u = x + ((1 - dcx) << 3);
        let v = y + ((1 - dcy) << 3);
        let sx = (u * c + v * s) / 4096 + ((scx - 1) << 3);
        let sy = (v * c - u * s) / 4096 + ((scy - 1) << 3);
        (sx, sy)
    }
}

/// Edit → Transformation → Rotate on the whole image: counter-clockwise by
/// `degrees` (Rotate dialog, default 90), bilinear (1/15 weights), uncovered
/// area and out-of-image neighbors filled with `bg` (the current background
/// color).
///
/// Output size: for exact multiples of 90° the size is kept (×180) or
/// swapped (×90); otherwise `W' = (|C·W| + |S·H|)/4096`,
/// `H' = (|C·H| + |S·W|)/4096`, the bounding box of the rotated image.
/// Returns `None` for a non-finite angle or an output over
/// [`crate::core::MAX_PIXELS`].
///
/// The absolute values (as in the area-mode rotation) keep every angle
/// from cropping the canvas, and only exact multiples of 90° count as such
/// (90.5° is not 90°).
pub fn rotate(src: &Image, degrees: f64, bg: Rgb) -> Option<Image> {
    if !degrees.is_finite() {
        return None;
    }
    let degrees = degrees % 360.0;
    let (c, s) = rot_coeffs(degrees);
    let (w, h) = (src.w as i64, src.h as i64);
    let (nw, nh) = if degrees.fract() == 0.0 && (degrees as i64) % 90 == 0 {
        if (degrees as i64) % 180 == 0 {
            (w, h)
        } else {
            (h, w)
        }
    } else {
        (
            ((c * w).abs() + (s * h).abs()) / 4096,
            ((c * h).abs() + (s * w).abs()) / 4096,
        )
    };
    if nw <= 0 || nh <= 0 || crate::core::checked_area(nw as usize, nh as usize).is_none() {
        return None;
    }
    let wa = to_wa(src);
    let canvas = Image::new(nw as usize, nh as usize, bg);
    // The warp engine (src → new image) over the whole new canvas.
    let m = rot_map(c, s, nw, nh, w, h);
    let mut out = canvas;
    let get = |x: i64, y: i64| {
        if x >= 0 && y >= 0 && x < w && y < h {
            Some(wa.get(x as usize, y as usize))
        } else {
            None
        }
    };
    // G-1: bicubic, at the 1/16 pixel position the mapping gives
    // (multiples of 90 degrees land on pixels and stay exact).
    let px = |x: i64, y: i64| get(x, y).unwrap_or(bg);
    // A row at a time, the rows side by side; a position on a pixel is
    // that pixel, with no weighing.
    let row = |y: i64| -> Vec<Rgb> {
        (0..nw)
            .map(|x| {
                let (sx, sy) = m(x << 4, y << 4);
                if sx & 15 == 0 && sy & 15 == 0 {
                    px(sx >> 4, sy >> 4)
                } else {
                    crate::ops::develop::geometry::bicubic(sx as f32 / 16.0, sy as f32 / 16.0, px)
                }
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<Rgb>> = (0..nh).into_par_iter().map(row).collect();
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<Rgb>> = (0..nh).map(row).collect();
    for (y, px) in rows.into_iter().enumerate() {
        out.row_mut(y).copy_from_slice(&px);
    }
    Some(from_wa(&out))
}

/// Rotate in area mode: the fragment's new size is
/// `W' = (|C·w| + |S·h|)/4096`, `H' = (|C·h| + |S·w|)/4096` (or kept/swapped
/// for multiples of 90°), centered on the selection's center
/// (`x0' = (2·x0 + w − W')/2`, truncating). Pixels whose source lies outside
/// the selection are transparent. Place it with [`place_fragment`].
pub fn rotate_fragment(src: &Image, sel: &Mask, roi: Rect, degrees: f64) -> Fragment {
    let (c, s) = rot_coeffs(degrees);
    let r = rect_to_wa(roi, src.h);
    let ia = ftol(degrees);
    let (nw, nh) = if ia % 90 == 0 {
        if ia % 180 == 0 {
            (r.w, r.h)
        } else {
            (r.h, r.w)
        }
    } else {
        (
            ((c * r.w).abs() + (s * r.h).abs()) / 4096,
            ((c * r.h).abs() + (s * r.w).abs()) / 4096,
        )
    };
    let nr = WaRect {
        x0: (2 * r.x0 - nw + r.w) / 2,
        y0: (2 * r.y0 - nh + r.h) / 2,
        w: nw,
        h: nh,
    };
    // Doubled source center = doubled destination center = 2·x0 + w (both
    // centers coincide).
    let (dcx, dcy) = (2 * r.x0 + r.w, 2 * r.y0 + r.h);
    let wa = to_wa(src);
    let (img, alpha) = extract_bilinear(
        &wa,
        &mask_to_wa(sel),
        nr,
        &rot_map(c, s, dcx, dcy, dcx, dcy),
    );
    wa_fragment(img, alpha, nr, src.h)
}

// ---------------------------------------------------------------------------
// Rubber (ID 228)
// ---------------------------------------------------------------------------

/// Rubber's influence tables.
struct Rubber {
    r: WaRect,
    /// X[i], i in 0..w: horizontal influence 0..4096 (X[0] = 0).
    xt: Vec<i64>,
    /// Y[j], j in 0..=h.
    yt: Vec<i64>,
    /// Ellipse chord tables (area type 2): E_row[j] = width of the ellipse at
    /// row j (scaled by w), E_col[i] = height at column i (scaled by h).
    e_row: Vec<i64>,
    e_col: Vec<i64>,
    dx: i64,
    dy: i64,
}

impl Rubber {
    /// `p16`: reference point (the *dragged-to* point, ·16),
    /// `d16`: displacement `from − to` (·16), all in WA coordinates.
    fn new(r: WaRect, p16: (i64, i64), d16: (i64, i64), elliptic: bool) -> Self {
        let (w, h) = (r.w, r.h);
        let px = (p16.0 - (r.x0 << 4)) >> 4;
        let py = (p16.1 - (r.y0 << 4)) >> 4;
        // influence(i): d_b² / (d_p² + d_b²), d_b = distance to the boundary on
        // the reference side, d_p = distance to the reference.
        let infl = |i: i64, p: i64, n: i64| -> i64 {
            let db = if p >= i { i } else { i - n };
            let dp = p - i;
            ((db * db) << 12) / (dp * dp + db * db)
        };
        let chord = |t: i64, n: i64, scale: i64| -> i64 {
            let v = (t * t) as f64 / (n * n) as f64 * -4.0 + 1.0;
            ftol(v.max(0.0).sqrt() * scale as f64)
        };
        let mut xt = vec![0i64; (w + 16) as usize];
        let mut e_col = vec![0i64; (w + 16) as usize];
        for i in 1..w {
            xt[i as usize] = infl(i, px, w);
            if elliptic {
                e_col[i as usize] = chord(i - w / 2, w, h);
            }
        }
        let mut yt = vec![0i64; (h + 16) as usize];
        let mut e_row = vec![0i64; (h + 16) as usize];
        for j in 1..=h {
            yt[j as usize] = infl(j, py, h);
            if elliptic {
                e_row[j as usize] = chord(j - h / 2, h, w);
            }
        }
        Rubber {
            r,
            xt,
            yt,
            e_row,
            e_col,
            dx: d16.0,
            dy: d16.1,
        }
    }

    fn inside(&self, x: i64, y: i64) -> bool {
        let r = self.r;
        !(r.x0 << 4 > x || (r.x0 + r.w) << 4 <= x || r.y0 << 4 > y || (r.y0 + r.h) << 4 <= y)
    }

    /// Rectangular rubber:
    /// `sx = x + (X[i]·dx/4096)·Y[j]/4096`, `sy = y + (Y[j]·dy/4096)·X[i]/4096`.
    fn map_rect(&self, x: i64, y: i64) -> (i64, i64) {
        if !self.inside(x, y) {
            return (x, y);
        }
        let i = ((x >> 4) - self.r.x0) as usize;
        let j = ((y >> 4) - self.r.y0) as usize;
        let sx = x + (self.xt[i] * self.dx / 4096) * self.yt[j] / 4096;
        let sy = y + (self.yt[j] * self.dy / 4096) * self.xt[i] / 4096;
        (sx, sy)
    }

    /// Elliptic rubber: the position is first stretched from
    /// the ellipse chord to the full width/height, and the displacement is
    /// further scaled by the chord ratios.
    fn map_ellipse(&self, x: i64, y: i64) -> (i64, i64) {
        if !self.inside(x, y) {
            return (x, y);
        }
        let (w, h) = (self.r.w, self.r.h);
        let ix = (x >> 4) - self.r.x0;
        let iy = (y >> 4) - self.r.y0;
        let er = self.e_row[iy as usize];
        let ec = self.e_col[ix as usize];
        let ie = if er != 0 {
            ((x >> 4) - (w - er) / 2 - self.r.x0) * w / er
        } else {
            0
        };
        let je = if ec != 0 {
            ((y >> 4) - (h - ec) / 2 - self.r.y0) * h / ec
        } else {
            0
        };
        if ie < 0 || ie >= w || je < 0 || je >= h {
            return (x, y);
        }
        let (xe, ye) = (self.xt[ie as usize], self.yt[je as usize]);
        let sx = x + ((xe * self.dx / 4096) * ye / 4096) * er / h * ec / w;
        let sy = y + ((ye * self.dy / 4096) * xe / 4096) * er / h * ec / w;
        (sx, sy)
    }
}

fn rubber_setup(
    src: &Image,
    roi: Rect,
    from: (i64, i64),
    to: (i64, i64),
    elliptic: bool,
) -> (WaRect, Rubber) {
    let r = rect_to_wa(roi, src.h);
    let hh = src.h as i64;
    // WA y = H − 1 − y.
    let (fx, fy) = (from.0, hh - 1 - from.1);
    let (tx, ty) = (to.0, hh - 1 - to.1);
    let rb = Rubber::new(
        r,
        (tx << 4, ty << 4),
        ((fx - tx) << 4, (fy - ty) << 4),
        elliptic,
    );
    (r, rb)
}

/// Edit → Transformation → Rubber, in place (whole image,
/// rectangle area, painting): the point `from` is dragged to `to`; the ROI
/// boundary stays fixed. Inverse mapping `src = dst + X(i)·Y(j)·(from − to)`
/// with the separable influence
/// `X(i) = i² / ((P−i)² + i²)` left of the reference column `P = to.x − x0`
/// and `(w−i)² / ((P−i)² + (w−i)²)` right of it (×4096, integer), likewise
/// `Y(j)`. `elliptic = true` selects the ellipse-area variant.
/// Coordinates are integer pixels (top-down); `bg` only matters
/// for neighbors outside the image.
pub fn rubber(
    src: &Image,
    roi: Rect,
    from: (i64, i64),
    to: (i64, i64),
    elliptic: bool,
    bg: Rgb,
) -> Image {
    let Some(roi) = clamp_rect(roi, src.w, src.h) else {
        return src.clone();
    };
    let (r, rb) = rubber_setup(src, roi, from, to, elliptic);
    let wa = to_wa(src);
    let out = if elliptic {
        warp_inplace(&wa, r, bg, &|x, y| rb.map_ellipse(x, y))
    } else {
        warp_inplace(&wa, r, bg, &|x, y| rb.map_rect(x, y))
    };
    from_wa(&out)
}

/// Rubber in area mode (polygon, freehand, magic wand, ellipse…): extracts a
/// fragment (bilinear extraction) to be placed with [`place_fragment`].
pub fn rubber_fragment(
    src: &Image,
    sel: &Mask,
    roi: Rect,
    from: (i64, i64),
    to: (i64, i64),
    elliptic: bool,
) -> Fragment {
    let (r, rb) = rubber_setup(src, roi, from, to, elliptic);
    let wa = to_wa(src);
    let (img, alpha) = if elliptic {
        extract_bilinear(&wa, &mask_to_wa(sel), r, &|x, y| rb.map_ellipse(x, y))
    } else {
        extract_bilinear(&wa, &mask_to_wa(sel), r, &|x, y| rb.map_rect(x, y))
    };
    wa_fragment(img, alpha, r, src.h)
}

// ---------------------------------------------------------------------------
// Deformations (ID 141)
// ---------------------------------------------------------------------------

/// "Type of mirror" list entries, in the dialog's order (unsorted; index 0
/// is the default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MirrorKind {
    /// "Elliptic convex mirror". Default.
    EllipticConvex,
    /// "Elliptic concave mirror".
    EllipticConcave,
    /// "Cylindric concave mirror, vertical".
    CylindricConcaveVertical,
    /// "Cylindric convex mirror, vertical".
    CylindricConvexVertical,
    /// "Cylindric concave mirror, horizontal".
    CylindricConcaveHorizontal,
    /// "Cylindric convex mirror, horizontal".
    CylindricConvexHorizontal,
    /// "Horizontal wave".
    HorizontalWave,
    /// "Vertical wave".
    VerticalWave,
    /// "Circular wave".
    CircularWave,
    /// "Whirlpool, clockwise".
    WhirlpoolClockwise,
    /// "Whirlpool, counterclockwise".
    WhirlpoolCounterclockwise,
}

impl MirrorKind {
    pub const ALL: [MirrorKind; 11] = [
        MirrorKind::EllipticConvex,
        MirrorKind::EllipticConcave,
        MirrorKind::CylindricConcaveVertical,
        MirrorKind::CylindricConvexVertical,
        MirrorKind::CylindricConcaveHorizontal,
        MirrorKind::CylindricConvexHorizontal,
        MirrorKind::HorizontalWave,
        MirrorKind::VerticalWave,
        MirrorKind::CircularWave,
        MirrorKind::WhirlpoolClockwise,
        MirrorKind::WhirlpoolCounterclockwise,
    ];

    /// The list entry's text.
    pub fn name(self) -> &'static str {
        match self {
            MirrorKind::EllipticConvex => crate::i18n::n_("Elliptic convex mirror"),
            MirrorKind::EllipticConcave => crate::i18n::n_("Elliptic concave mirror"),
            MirrorKind::CylindricConcaveVertical => {
                crate::i18n::n_("Cylindric concave mirror, vertical")
            }
            MirrorKind::CylindricConvexVertical => {
                crate::i18n::n_("Cylindric convex mirror, vertical")
            }
            MirrorKind::CylindricConcaveHorizontal => {
                crate::i18n::n_("Cylindric concave mirror, horizontal")
            }
            MirrorKind::CylindricConvexHorizontal => {
                crate::i18n::n_("Cylindric convex mirror, horizontal")
            }
            MirrorKind::HorizontalWave => crate::i18n::n_("Horizontal wave"),
            MirrorKind::VerticalWave => crate::i18n::n_("Vertical wave"),
            MirrorKind::CircularWave => crate::i18n::n_("Circular wave"),
            MirrorKind::WhirlpoolClockwise => crate::i18n::n_("Whirlpool, clockwise"),
            MirrorKind::WhirlpoolCounterclockwise => crate::i18n::n_("Whirlpool, counterclockwise"),
        }
    }

    /// The "Size" scrollbar is enabled only for the three waves.
    pub fn uses_size(self) -> bool {
        matches!(
            self,
            MirrorKind::HorizontalWave | MirrorKind::VerticalWave | MirrorKind::CircularWave
        )
    }
}

/// Slider ranges of the Deformations dialog: both 0..=50, default 0.
pub const DEFORM_PARAM_MAX: u32 = 50;

/// State set up for a rectangle, plus the dialog parameters.
struct Deform {
    kind: MirrorKind,
    x0: i64,
    y0: i64,
    w: i64,
    h: i64,
    /// Center ·16: x0·16 + w·8, y0·16 + h·8.
    cx: i64,
    cy: i64,
    /// Half extents ·16: (w−1)·8, (h−1)·8.
    a: i64,
    b: i64,
    /// R2 = 64·(w² + h²).
    r2: i64,
    /// sqrt table T[k] = trunc(sqrt(R2·k/1024)), k = 0..=1024.
    sqrt_t: Vec<i64>,
    /// sin table S[k] = trunc(sin(k·3.1415/2048)·4096), k = 0..=1024.
    sin_t: Vec<i64>,
    /// K = 75·D/(p+2), D = trunc(sqrt(R2)).
    k: i64,
    /// `pa` = distortion + 1, `pc` = size + 1.
    pa: i64,
    pc: i64,
    /// Apply the "stay inside the rectangle" checks, done only for whole
    /// image / painting (area types 0 and 7).
    check: bool,
}

impl Deform {
    // The tables use π ≈ 3.1415 on purpose.
    #[allow(clippy::approx_constant)]
    fn new(kind: MirrorKind, r: WaRect, distortion: u32, size: u32, check: bool) -> Self {
        let (w, h) = (r.w, r.h);
        let r2 = (h * h + w * w) << 6;
        let d = ftol((r2 as f64).sqrt());
        let sqrt_t = (0..=1024i64)
            .map(|k| ftol(((r2 as f64) * k as f64 * 0.0009765625).sqrt()))
            .collect();
        let sin_t = (0..=1024i64)
            .map(|k| ftol((k as f64 * 3.1415 * 0.00048828125).sin() * 4096.0))
            .collect();
        let pa = distortion.min(DEFORM_PARAM_MAX) as i64 + 1;
        let pc = size.min(DEFORM_PARAM_MAX) as i64 + 1;
        Deform {
            kind,
            x0: r.x0,
            y0: r.y0,
            w,
            h,
            cx: (r.x0 << 4) + w * 8,
            cy: (r.y0 << 4) + h * 8,
            a: (w - 1) * 8,
            b: (h - 1) * 8,
            r2,
            sqrt_t,
            sin_t,
            k: (75 * d) / (pa + 1),
            pa,
            pc,
            check,
        }
    }

    /// Radius lookup: idx = min(((a²+b²) & ~15)·64 / (R2>>4), 1023).
    fn radius(&self, a: i64, b: i64) -> i64 {
        let s = (a * a + b * b) as u64;
        let div = (self.r2 >> 4).max(1) as u64;
        let idx = (((s & !0xf) << 6) / div).min(0x3ff);
        self.sqrt_t[idx as usize]
    }

    /// Sine of a 16-bit phase where 25736 = 2π, result ·4096.
    fn sin16(&self, ph: i64) -> i64 {
        let q = ph / 0x6488;
        let r = ph % 0x6488;
        let idx = |v: i64| ((v << 11) / 0x3244) as usize;
        if (0..0x1922).contains(&r) {
            self.sin_t[idx(r)]
        } else if (0x1922..0x3244).contains(&r) {
            self.sin_t[idx(0x3244 - r)]
        } else if (0x3244..0x4b66).contains(&r) {
            -self.sin_t[idx(r - 0x3244)]
        } else if (0x4b66..0x6488).contains(&r) {
            -self.sin_t[idx(0x6488 - r)]
        } else {
            q // negative remainder: the quotient, on purpose
        }
    }

    /// Cosine: cos = sin16(ph + π/2) with 16-bit wrap of the addition.
    fn cos16(&self, ph: i64) -> i64 {
        self.sin16(((ph + 0x1922) as i16) as i64)
    }

    /// Back from the circle space to the ellipse: `(s' − cx)·B/A + cy`.
    fn unsquash(&self, sy: i64) -> i64 {
        (sy - self.cx) * self.b / self.a.max(1) + self.cy
    }

    fn in_x(&self, v: i64) -> bool {
        v >= self.x0 << 4 && v < (self.x0 + self.w) << 4
    }

    fn map(&self, x: i64, y: i64) -> (i64, i64) {
        let (a, b, k, cx, cy) = (self.a, self.b, self.k, self.cx, self.cy);
        match self.kind {
            MirrorKind::EllipticConcave | MirrorKind::EllipticConvex => {
                let v = (y - cy) * a / b.max(1);
                let u = x - cx;
                let r = self.radius(u, v);
                if r > a {
                    return (x, y);
                }
                let (sx, sy) = if self.kind == MirrorKind::EllipticConcave {
                    // Concave: m(r) = (K − r)/(K − A)
                    (u * (k - r) / (k - a) + cx, v * (k - r) / (k - a) + cx)
                } else {
                    // Convex: m(r) = (K/2 + r)/(K/2 + A), u/2 truncated first
                    let den = k / 2 + a;
                    (
                        ((u / 2) * k + r * u) / den + cx,
                        ((v / 2) * k + r * v) / den + cx,
                    )
                };
                let check = self.kind == MirrorKind::EllipticConvex || self.check;
                if check && !(self.in_x(sx) && self.in_x(sy)) {
                    return (x, y);
                }
                (sx, self.unsquash(sy))
            }
            MirrorKind::CylindricConcaveVertical => {
                let u = x - cx;
                let sx = u * (k - u.abs()) / (k - a) + cx;
                if self.check && !(sx > self.x0 << 4 && sx < (self.x0 + self.w) << 4) {
                    return (x, y);
                }
                (sx, y)
            }
            MirrorKind::CylindricConvexVertical => {
                let u = x - cx;
                ((u.abs() * u + (u / 2) * k) / (k / 2 + a) + cx, y)
            }
            MirrorKind::CylindricConcaveHorizontal => {
                let v = y - cy;
                let sy = v * (k - v.abs()) / (k - b) + cy;
                if !(sy > self.y0 << 4 && sy < (self.y0 + self.h) << 4) {
                    return (x, y);
                }
                (x, sy)
            }
            MirrorKind::CylindricConvexHorizontal => {
                let v = y - cy;
                (x, (v.abs() * v + (v / 2) * k) / (k / 2 + b) + cy)
            }
            MirrorKind::HorizontalWave | MirrorKind::VerticalWave => {
                // UX-215: as Photoshop's Wave: the horizontal wave shifts
                // each row sideways by a sine of its height, the vertical
                // one each column by a sine of its place across (a shift by
                // a sine of the pixel's own x would fold the picture into
                // jagged copies once the amplitude grows). Amplitude and
                // number of waves come from Distortion and Size.
                let horiz = self.kind == MirrorKind::HorizontalWave;
                // Along the shift: n, o, p; across it (where the phase is
                // read): m, q, r.
                let (n, o, p, m, q, r) = if horiz {
                    (self.w, self.x0, x, self.h, self.y0, y)
                } else {
                    (self.h, self.y0, y, self.w, self.x0, x)
                };
                // amplitude (1/16 px) = ((n·(dist+1)/(size+1))/50)·8
                let amp = (((n * self.pa) / self.pc) / 50) << 3;
                let u = r - (q << 4);
                let phase = (((u >> 4) * 0x6488) / (m - 1).max(1) * self.pc) % 0x6488;
                let s = self.sin16(phase as i16 as i64);
                let t = p - (o << 4) + (s * amp) / 4096;
                // Beyond the edge: reflected back into the area.
                let span = ((n - 1) << 4).max(1);
                let k = t.rem_euclid(2 * span);
                let sp = (if k > span { 2 * span - k } else { k }) + (o << 4);
                if horiz { (sp, y) } else { (x, sp) }
            }
            MirrorKind::CircularWave => {
                let v = (y - cy) * a / b.max(1);
                let u = x - cx;
                let r = self.radius(u, v);
                if r == 0 || r > a {
                    return (x, y);
                }
                let amp = (((a * self.pa) / self.pc) / 50) >> 1;
                let amp16 = amp as i16 as i64;
                let phase = ((((r >> 4) * 0x6488) / (self.w - 1).max(1)) * self.pc) % 0x6488;
                let s = self.sin16(phase as i16 as i64);
                let d = s * amp16 / 4096;
                let sx = d * u / r + cx + u;
                let sy = d * v / r + cx + v;
                if !(self.in_x(sx) && self.in_x(sy)) {
                    return (x, y);
                }
                (sx, self.unsquash(sy))
            }
            MirrorKind::WhirlpoolClockwise | MirrorKind::WhirlpoolCounterclockwise => {
                let v = (y - cy) * a / b.max(1);
                let u = x - cx;
                let r = self.radius(u, v);
                if r == 0 || r > a {
                    return (x, y);
                }
                // twist = 257·(A−r)²/A²·(dist+1) in 25736-per-turn units
                let q = (((r - a) * 257) / a * (r - a)) / a;
                let ang = ((q as i16 as i64) * self.pa) as i16 as i64;
                let (c, s) = (self.cos16(ang), self.sin16(ang));
                let (sx, sy) = if self.kind == MirrorKind::WhirlpoolClockwise {
                    (
                        c * u / 4096 - s * v / 4096 + cx,
                        c * v / 4096 + s * u / 4096 + cx,
                    )
                } else {
                    (
                        c * u / 4096 + s * v / 4096 + cx,
                        c * v / 4096 - s * u / 4096 + cx,
                    )
                };
                if !(self.in_x(sx) && self.in_x(sy)) {
                    return (x, y);
                }
                (sx, self.unsquash(sy))
            }
        }
    }
}

/// Edit → Transformation → Deformations, in place over the ROI (whole
/// image / painting path, through the warp engine, black background).
/// `distortion` and `size` are the Deformations dialog slider positions,
/// 0..=50, default 0 ("Distortion (percents)" and "Size").
///
/// Distortion enters as `K = 75·D/(distortion+2)` for the mirrors and
/// whirlpools (D = half-diagonal of the ROI in 1/16 px) or as amplitude
/// `(distortion+1)` % of the wavelength for the waves; Size gives the number
/// of wave periods `size+1` across the ROI. ROIs narrower than 2 px are
/// returned unchanged (the mapping divides by w−1 / h−1).
pub fn deform(src: &Image, roi: Rect, kind: MirrorKind, distortion: u32, size: u32) -> Image {
    let Some(roi) = clamp_rect(roi, src.w, src.h) else {
        return src.clone();
    };
    if roi.w < 2 || roi.h < 2 {
        return src.clone();
    }
    let r = rect_to_wa(roi, src.h);
    let d = Deform::new(kind, r, distortion, size, true);
    let wa = to_wa(src);
    from_wa(&warp_inplace(&wa, r, [0; 3], &|x, y| d.map(x, y)))
}

/// Deformations in area mode: fragment extraction (bilinear) over the
/// ROI; place it with [`place_fragment`].
pub fn deform_fragment(
    src: &Image,
    sel: &Mask,
    roi: Rect,
    kind: MirrorKind,
    distortion: u32,
    size: u32,
) -> Fragment {
    let r = rect_to_wa(roi, src.h);
    if roi.w < 2 || roi.h < 2 {
        let (img, alpha) = extract_nearest(&to_wa(src), &mask_to_wa(sel), r, &|x, y| (x, y));
        return wa_fragment(img, alpha, r, src.h);
    }
    let d = Deform::new(kind, r, distortion, size, false);
    let wa = to_wa(src);
    let (img, alpha) = extract_bilinear(&wa, &mask_to_wa(sel), r, &|x, y| d.map(x, y));
    wa_fragment(img, alpha, r, src.h)
}

// ---------------------------------------------------------------------------
// A layer's transform (move-tool.md M-7 to M-14, layers.md L-61)
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

/// A layer scaled, turned and moved about a point: `sx`, `sy` scale it,
/// `degrees` turn it (counter-clockwise, as Rotate), then it moves by
/// `(dx, dy)` image pixels. Coordinates are the image's (top-down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub sx: f64,
    pub sy: f64,
    pub degrees: f64,
    pub dx: f64,
    pub dy: f64,
}

/// spec/Layers.agda `Shape` (L-61): what a transform does to the shape of
/// the content, which decides whether a text layer stays text (M-10) and
/// what the image-pixels lock allows (M-13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A move only.
    Moved,
    /// A proportional scale, with or without a move.
    Scaled,
    /// A turn, a free scale or a flip.
    Turned,
}

impl Shape {
    /// The oracle's word for it (spec/Oracle.agda).
    pub fn name(self) -> &'static str {
        match self {
            Shape::Moved => "moved",
            Shape::Scaled => "scaled",
            Shape::Turned => "turned",
        }
    }
}

impl Default for Affine {
    fn default() -> Self {
        Affine::IDENTITY
    }
}

impl Affine {
    pub const IDENTITY: Affine = Affine {
        sx: 1.0,
        sy: 1.0,
        degrees: 0.0,
        dx: 0.0,
        dy: 0.0,
    };

    /// A move alone.
    pub fn moved(dx: f64, dy: f64) -> Affine {
        Affine {
            dx,
            dy,
            ..Affine::IDENTITY
        }
    }

    /// The turn in (-180, 180].
    fn turn(&self) -> f64 {
        let d = self.degrees.rem_euclid(360.0);
        if d > 180.0 { d - 360.0 } else { d }
    }

    /// Is every part a number that transforms something?
    pub fn is_valid(&self) -> bool {
        [self.sx, self.sy, self.degrees, self.dx, self.dy]
            .iter()
            .all(|v| v.is_finite())
            && self.sx != 0.0
            && self.sy != 0.0
    }

    /// Changes nothing (L-61: the identity does nothing).
    pub fn is_identity(&self) -> bool {
        self.sx == 1.0 && self.sy == 1.0 && self.turn() == 0.0 && self.dx == 0.0 && self.dy == 0.0
    }

    pub fn shape(&self) -> Shape {
        if self.turn() != 0.0 || self.sx <= 0.0 || self.sy <= 0.0 {
            Shape::Turned
        } else if self.sx == 1.0 && self.sy == 1.0 {
            Shape::Moved
        } else if self.sx == self.sy {
            Shape::Scaled
        } else {
            Shape::Turned
        }
    }

    /// A move by whole pixels (which needs no resampling, L-60).
    pub fn is_whole_move(&self) -> bool {
        self.shape() == Shape::Moved && self.dx.fract() == 0.0 && self.dy.fract() == 0.0
    }

    fn rot(&self) -> (f64, f64) {
        let r = self.turn().to_radians();
        (r.cos(), r.sin())
    }

    /// Where the point `p` lands, about `c`.
    pub fn apply(&self, c: (f64, f64), p: (f64, f64)) -> (f64, f64) {
        let (x, y) = ((p.0 - c.0) * self.sx, (p.1 - c.1) * self.sy);
        let (cs, sn) = self.rot();
        // Counter-clockwise on a top-down picture.
        (
            x * cs + y * sn + c.0 + self.dx,
            -x * sn + y * cs + c.1 + self.dy,
        )
    }

    /// The point that lands on `q`, about `c` (the inverse of `apply`).
    pub fn unapply(&self, c: (f64, f64), q: (f64, f64)) -> (f64, f64) {
        let (x, y) = (q.0 - c.0 - self.dx, q.1 - c.1 - self.dy);
        let (cs, sn) = self.rot();
        let (u, v) = (x * cs - y * sn, x * sn + y * cs);
        (u / self.sx + c.0, v / self.sy + c.1)
    }

    /// The corners of `r` (pixel edges) where they land.
    pub fn corners(&self, c: (f64, f64), r: Rect) -> [(f64, f64); 4] {
        let (x0, y0) = (r.x as f64, r.y as f64);
        let (x1, y1) = ((r.x + r.w) as f64, (r.y + r.h) as f64);
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|p| self.apply(c, p))
    }
}

/// The center of `r` (where its pixel edges meet).
pub fn center_of(r: Rect) -> (f64, f64) {
    (r.x as f64 + r.w as f64 / 2.0, r.y as f64 + r.h as f64 / 2.0)
}

/// The inverse map of `t` about `c`, in 1/16 pixel fixed point as the warp
/// engine takes it (top-down here, not WA). Pixels are sampled at their
/// centers, so a shape's edges land where its pixel edges go.
fn affine_map(t: &Affine, c: (f64, f64)) -> impl Fn(i64, i64) -> (i64, i64) {
    let t = *t;
    move |x16, y16| {
        let q = (x16 as f64 / 16.0 + 0.5, y16 as f64 / 16.0 + 0.5);
        let (sx, sy) = t.unapply(c, q);
        (
            ((sx - 0.5) * 16.0).round() as i64,
            ((sy - 0.5) * 16.0).round() as i64,
        )
    }
}

/// The 1/15 bilinear weights and the top-left neighbor of a 1/16 source
/// position (as `bilinear15`), for a sampler that weighs coverage too.
#[inline]
fn taps15(sx: i64, sy: i64) -> ((i64, i64), [u32; 4]) {
    let (fx, fy) = ((sx & 15) as u32, (sy & 15) as u32);
    (
        (sx >> 4, sy >> 4),
        [
            (15 - fx) * (15 - fy),
            fx * (15 - fy),
            (15 - fx) * fy,
            fx * fy,
        ],
    )
}

/// A row of destination pixels of a layer: the colors weighed by their
/// coverage, so transparent neighbors lend no color to the edge; where
/// nothing lands the pixel is white and clear.
fn warp_layer_row(
    img: &Image,
    alpha: &Mask,
    y: usize,
    x0: usize,
    x1: usize,
    m: &dyn Map,
) -> (Vec<Rgb>, Vec<u8>) {
    let (w, h) = (img.w as i64, img.h as i64);
    let mut px = vec![[255u8; 3]; x1 - x0];
    let mut cov = vec![0u8; x1 - x0];
    for x in x0..x1 {
        let (sx, sy) = m.map((x as i64) << 4, (y as i64) << 4);
        let ((ix, iy), wts) = taps15(sx, sy);
        let mut sum = [0u32; 3];
        let mut a_sum = 0u32;
        for (k, (ox, oy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
            let (nx, ny) = (ix + ox, iy + oy);
            if nx < 0 || ny < 0 || nx >= w || ny >= h {
                continue;
            }
            let i = (ny * w + nx) as usize;
            let a = alpha.data[i] as u32 * wts[k];
            if a == 0 {
                continue;
            }
            a_sum += a;
            let c = img.px[i];
            for ch in 0..3 {
                sum[ch] += c[ch] as u32 * a;
            }
        }
        if a_sum > 0 {
            px[x - x0] = [
                (sum[0] / a_sum) as u8,
                (sum[1] / a_sum) as u8,
                (sum[2] / a_sum) as u8,
            ];
            cov[x - x0] = (a_sum / 225) as u8;
        }
    }
    (px, cov)
}

/// A pixel layer under `t` about `c`, resampled bilinearly once: its
/// picture and its coverage. What is transformed off the image is gone,
/// what is uncovered is clear (M-12).
pub fn affine_layer(img: &Image, alpha: &Mask, t: &Affine, c: (f64, f64)) -> (Image, Mask) {
    let (w, h) = (img.w, img.h);
    let mut out = Image::new(w, h, [255, 255, 255]);
    let mut cov = Mask::empty(w, h);
    let src = alpha.bounds();
    if src.is_empty() || w == 0 || h == 0 {
        return (out, cov);
    }
    // Only where the content can land.
    let corners = t.corners(c, src);
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (x, y) in corners {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let clampw = |v: f64, n: usize| v.clamp(0.0, n as f64) as usize;
    let (x0, x1) = (clampw((x0 - 2.0).floor(), w), clampw((x1 + 2.0).ceil(), w));
    let (y0, y1) = (clampw((y0 - 2.0).floor(), h), clampw((y1 + 2.0).ceil(), h));
    if x0 >= x1 || y0 >= y1 {
        return (out, cov);
    }
    let m = affine_map(t, c);
    let row = |y: usize| warp_layer_row(img, alpha, y, x0, x1, &m);
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<(Vec<Rgb>, Vec<u8>)> = (y0..y1).into_par_iter().map(row).collect();
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<(Vec<Rgb>, Vec<u8>)> = (y0..y1).map(row).collect();
    for (y, (px, a)) in (y0..y1).zip(rows) {
        out.row_mut(y)[x0..x1].copy_from_slice(&px);
        cov.data[y * w + x0..y * w + x1].copy_from_slice(&a);
    }
    (out, cov)
}

/// A mask (a layer mask, a selection) under `t` about `c`, resampled
/// bilinearly; `bg` is what lies outside it (255: a layer mask shows what
/// is uncovered; 0: a selection does not reach there).
pub fn affine_mask(mask: &Mask, t: &Affine, c: (f64, f64), bg: u8) -> Mask {
    let (w, h) = (mask.w, mask.h);
    let m = affine_map(t, c);
    let (wi, hi) = (w as i64, h as i64);
    let row = |y: usize| -> Vec<u8> {
        (0..w)
            .map(|x| {
                let (sx, sy) = m.map((x as i64) << 4, (y as i64) << 4);
                let ((ix, iy), wts) = taps15(sx, sy);
                let mut sum = 0u32;
                for (k, (ox, oy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                    let (nx, ny) = (ix + ox, iy + oy);
                    let v = if nx < 0 || ny < 0 || nx >= wi || ny >= hi {
                        bg
                    } else {
                        mask.data[(ny * wi + nx) as usize]
                    };
                    sum += v as u32 * wts[k];
                }
                (sum / 225) as u8
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<u8>> = (0..h).into_par_iter().map(row).collect();
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<u8>> = (0..h).map(row).collect();
    Mask {
        w,
        h,
        data: rows.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                img.set(
                    x,
                    y,
                    [
                        (x * 7 % 256) as u8,
                        (y * 11 % 256) as u8,
                        ((x * 3 + y * 5) % 256) as u8,
                    ],
                );
            }
        }
        img
    }

    #[test]
    fn resize_identity_and_upscale() {
        let img = ramp(13, 9);
        assert_eq!(resize(&img, 13, 9), img);
        let up = resize(&img, 26, 18);
        assert_eq!((up.w, up.h), (26, 18));
        // Even columns of a 2× upscale sample source columns exactly (fx = 0).
        assert_eq!(up.get(4, 17)[0], img.get(2, 8)[0]);
    }

    #[test]
    fn clip_clamps() {
        let img = ramp(10, 10);
        let c = clip(
            &img,
            Rect {
                x: 8,
                y: 7,
                w: 5,
                h: 5,
            },
        )
        .unwrap();
        assert_eq!((c.w, c.h), (2, 3));
        assert_eq!(c.get(0, 0), img.get(8, 7));
        assert!(
            clip(
                &img,
                Rect {
                    x: 20,
                    y: 0,
                    w: 2,
                    h: 2
                }
            )
            .is_none()
        );
    }

    #[test]
    fn flips_are_exact_involutions() {
        let img = ramp(11, 7);
        let roi = Rect {
            x: 2,
            y: 1,
            w: 6,
            h: 5,
        };
        let f = flip_horizontal(&img, roi);
        assert_eq!(f.get(2, 1), img.get(7, 1));
        assert_eq!(f.get(0, 0), img.get(0, 0));
        assert_eq!(flip_horizontal(&f, roi), img);
        let v = flip_vertical(&img, roi);
        assert_eq!(v.get(3, 1), img.get(3, 5));
        assert_eq!(flip_vertical(&v, roi), img);
    }

    #[test]
    fn rotate_zero_is_identity() {
        let img = ramp(9, 6);
        assert_eq!(rotate(&img, 0.0, [1, 2, 3]).unwrap(), img);
    }

    #[test]
    fn rotate_90_is_counterclockwise_and_exact() {
        let img = ramp(5, 3);
        let r = rotate(&img, 90.0, [0; 3]).unwrap();
        assert_eq!((r.w, r.h), (3, 5));
        // CCW: dst(x, y) = src(W-1-y, x)
        for y in 0..5 {
            for x in 0..3 {
                assert_eq!(r.get(x, y), img.get(4 - y, x), "at {x},{y}");
            }
        }
    }

    #[test]
    fn rotate_size_formula_and_bg() {
        let img = Image::new(40, 20, [200, 200, 200]);
        let r = rotate(&img, 30.0, [0, 0, 255]).unwrap();
        let (c, s) = rot_coeffs(30.0);
        assert_eq!(r.w as i64, (c * 40 + s * 20) / 4096);
        assert_eq!(r.h as i64, (c * 20 + s * 40) / 4096);
        assert_eq!(r.get(0, 0), [0, 0, 255]);
        assert_eq!(r.get(r.w / 2, r.h / 2), [200, 200, 200]);
        // 150° and -30° rotate to the same bounding box as 30°.
        for a in [150.0, -30.0, 210.0] {
            let r2 = rotate(&img, a, [0; 3]).unwrap();
            assert_eq!((r2.w, r2.h), (r.w, r.h), "{a}");
        }
        assert!(rotate(&img, f64::NAN, [0; 3]).is_none());
    }

    /// G-1: every pixel is the bicubic sample at the place the turn maps it
    /// from, whether the rows are worked side by side or the place lands
    /// on a pixel.
    #[test]
    fn rotate_is_the_bicubic_sample_at_every_pixel() {
        let img = ramp(37, 23);
        let wa = to_wa(&img);
        let bg = [9, 8, 7];
        for degrees in [17.0, 90.0, 180.0, 233.5] {
            let r = to_wa(&rotate(&img, degrees, bg).unwrap());
            let (c, s) = rot_coeffs(degrees);
            let m = rot_map(c, s, r.w as i64, r.h as i64, 37, 23);
            let px = |x: i64, y: i64| {
                if x >= 0 && y >= 0 && x < 37 && y < 23 {
                    wa.get(x as usize, y as usize)
                } else {
                    bg
                }
            };
            for y in 0..r.h {
                for x in 0..r.w {
                    let (sx, sy) = m((x as i64) << 4, (y as i64) << 4);
                    let want = crate::ops::develop::geometry::bicubic(
                        sx as f32 / 16.0,
                        sy as f32 / 16.0,
                        px,
                    );
                    assert_eq!(r.get(x, y), want, "{degrees} at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn rotate_fragment_is_centered() {
        let img = ramp(30, 30);
        let sel = Mask::full(30, 30);
        let f = rotate_fragment(
            &img,
            &sel,
            Rect {
                x: 10,
                y: 10,
                w: 10,
                h: 6,
            },
            90.0,
        );
        assert_eq!((f.img.w, f.img.h), (6, 10));
        assert_eq!((f.x, f.y), (12, 8));
    }

    #[test]
    fn rubber_no_drag_is_identity_and_boundary_fixed() {
        let img = ramp(20, 16);
        let roi = Rect {
            x: 2,
            y: 3,
            w: 14,
            h: 10,
        };
        assert_eq!(rubber(&img, roi, (8, 8), (8, 8), false, [0; 3]), img);
        let out = rubber(&img, roi, (6, 7), (10, 9), false, [0; 3]);
        // Outside the ROI and on its left/top edge (influence 0) nothing moves.
        assert_eq!(out.get(0, 0), img.get(0, 0));
        assert_eq!(out.get(2, 5), img.get(2, 5));
        // The dragged-to point now shows the dragged-from pixel.
        assert_eq!(out.get(10, 9), img.get(6, 7));
    }

    #[test]
    fn rubber_influence_table() {
        let r = WaRect {
            x0: 0,
            y0: 0,
            w: 10,
            h: 10,
        };
        let rb = Rubber::new(r, (4 << 4, 4 << 4), (0, 0), false);
        assert_eq!(rb.xt[0], 0);
        assert_eq!(rb.xt[4], 4096);
        assert_eq!(rb.xt[2], (4 << 12) / (4 + 4));
        assert_eq!(rb.xt[7], (9 << 12) / (9 + 9));
    }

    #[test]
    fn sine_table_and_lookup() {
        let d = Deform::new(
            MirrorKind::HorizontalWave,
            WaRect {
                x0: 0,
                y0: 0,
                w: 16,
                h: 16,
            },
            0,
            0,
            true,
        );
        assert_eq!(d.sin16(0), 0);
        assert_eq!(d.sin16(0x1922), 4095); // sin(1024·3.1415/2048)·4096 truncated
        assert_eq!(d.sin16(0x3244 + 0x1922), -4095);
        assert_eq!(d.cos16(0), 4095);
        assert_eq!(d.sin16(-5), 0);
    }

    #[test]
    fn deform_keeps_outside_and_center() {
        let img = ramp(32, 24);
        let roi = Rect {
            x: 4,
            y: 2,
            w: 20,
            h: 18,
        };
        for kind in MirrorKind::ALL {
            let out = deform(&img, roi, kind, 30, 3);
            assert_eq!(out.get(0, 0), img.get(0, 0), "{kind:?}");
            assert_eq!(out.get(31, 23), img.get(31, 23), "{kind:?}");
        }
        // Mirrors with a radial law leave the ROI corner pixels (r > A) alone.
        let out = deform(&img, roi, MirrorKind::EllipticConvex, 50, 0);
        assert_eq!(out.get(4, 2), img.get(4, 2));
        assert_ne!(out, img);
    }

    #[test]
    fn deform_parameters() {
        let r = WaRect {
            x0: 0,
            y0: 0,
            w: 100,
            h: 100,
        };
        let d = Deform::new(MirrorKind::EllipticConvex, r, 0, 0, true);
        let dd = ftol(((100i64 * 100 + 100 * 100) as f64 * 64.0).sqrt());
        assert_eq!(d.k, 75 * dd / 2);
        assert_eq!((d.a, d.cx), (99 * 8, 100 * 8));
        assert_eq!(d.radius(0, 0), 0);
        let rr = d.radius(400, 300);
        assert!((rr - 500).abs() <= 8, "{rr}");
    }

    #[test]
    fn place_fragment_same_rect_is_copy() {
        let img = ramp(12, 12);
        let mut sel = Mask::empty(12, 12);
        for y in 3..8 {
            for x in 2..9 {
                sel.set(x, y, 255);
            }
        }
        let frag = move_fragment(
            &img,
            &sel,
            Rect {
                x: 2,
                y: 3,
                w: 7,
                h: 5,
            },
        );
        let dst = Image::new(12, 12, [9, 9, 9]);
        let (out, m) = place_fragment(&dst, &frag, 4, 5, 7, 5);
        assert_eq!(out.get(4, 5), img.get(2, 3));
        assert_eq!(out.get(10, 9), img.get(8, 7));
        assert_eq!(out.get(3, 5), [9, 9, 9]);
        assert_eq!(m.get(4, 5), 255);
        assert_eq!(m.get(11, 11), 0);
    }

    #[test]
    fn clone_offset_shifts() {
        let img = ramp(10, 10);
        let out = clone_offset(
            &img,
            Rect {
                x: 5,
                y: 5,
                w: 3,
                h: 3,
            },
            2,
            1,
            [0; 3],
        );
        assert_eq!(out.get(5, 5), img.get(3, 4));
    }

    /// G-2: shrinking a fine pattern averages it instead of aliasing.
    #[test]
    fn shrinking_averages_instead_of_aliasing() {
        let mut img = Image::new(300, 210, [0, 0, 0]);
        for y in 0..210 {
            for x in 0..300 {
                if (x + y) % 2 == 0 {
                    img.set(x, y, [255, 255, 255]);
                }
            }
        }
        let range = |i: &Image| {
            i.px.iter()
                .fold((255u8, 0u8), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])))
        };
        // Half: every new pixel covers two white and two black.
        let half = resize(&img, 150, 105);
        assert_eq!(range(&half), (128, 128), "an even gray");
        // A third: 3 x 3 blocks of 4 or 5 white pixels (113 or 142).
        let third = resize(&img, 100, 70);
        assert_eq!((third.w, third.h), (100, 70));
        let (lo, hi) = range(&third);
        assert!(lo >= 113 && hi <= 142, "speckle from {lo} to {hi}");
        // An odd ratio, and a single row.
        let odd = resize(&img, 73, 41);
        assert!(
            odd.px.iter().all(|p| (100..=155).contains(&p[0])),
            "odd ratio"
        );
        let flat = Image::new(9, 1, [10, 20, 30]);
        assert_eq!(resize(&flat, 2, 1).px, vec![[10, 20, 30]; 2]);
    }
}

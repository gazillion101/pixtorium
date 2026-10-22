//! Interactive brush tools: Effects → "Manual painting" and Effects →
//! "Advanced Painter".
//!
//! While the user drags, the tool is called once per mouse position with a
//! fragment that is the brush footprint at that position. It paints one dab
//! centered on the
//! fragment's bounding rectangle, sized `max(width, height)` of it, oriented
//! along the mouse movement since the previous call. The very first call of a
//! stroke only records the position.
//!
//! The dab is exposed as a stateful painter ([`ManualPainter`],
//! [`AdvancedPainter`]) plus convenience functions that replay a list of
//! mouse positions over a copy of the image. The footprint is taken as a
//! `brush_size` square centered on each point, clipped to the ROI.

use crate::core::{Image, LcgRand, Rect, Rgb};

use crate::ops::fx::painterly::brush::{self, Area, BrushMask, BrushShape};
use crate::ops::fx::painterly::graphic_pen::{hsv_to_rgb, rgb_to_hsv};

/// Footprint of a dab at `p`: a `size` square centered on `p`, clipped to
/// `clip`.
pub fn footprint(p: (isize, isize), size: usize, clip: Rect) -> Rect {
    let size = size.clamp(1, brush::MAX_BRUSH_SIZE) as isize;
    let x = p.0 - size / 2;
    let y = p.1 - size / 2;
    let (x0, y0) = (x.max(0) as usize, y.max(0) as usize);
    let x1 = (x + size).max(0) as usize;
    let y1 = (y + size).max(0) as usize;
    let r = Rect {
        x: x0,
        y: y0,
        w: x1.saturating_sub(x0),
        h: y1.saturating_sub(y0),
    };
    brush::intersect(r, clip)
}

/// Center of a fragment: `left + W/2`, `top + H/2`.
fn center(r: Rect) -> (i64, i64) {
    ((r.x + r.w / 2) as i64, (r.y + r.h / 2) as i64)
}

/// Rows/columns of the fragment that the relief pass may touch.
///
/// The test is `H/2 - S/2 <= y < H/2 + S/2` (likewise for x) in signed
/// arithmetic, so a fragment that is not square (`S = max(W, H)` exceeds
/// one side, e.g. at the image border) is still processed. Within that
/// window only pixels whose brush-mask cell (centered on the fragment) is
/// non-zero are processed.
///
/// `original` selects the unsigned test, which skips the whole pass when
/// `H/2 - S/2` or `W/2 - S/2` would wrap (used by the golden tests).
fn relief_keep(mask: &BrushMask, frag: Rect, original: bool) -> impl Fn(usize, usize) -> bool + '_ {
    let s2 = (mask.size / 2) as isize;
    let (w2, h2) = ((frag.w / 2) as isize, (frag.h / 2) as isize);
    move |x, y| {
        if original && (h2 < s2 || w2 < s2) {
            return false;
        }
        let (x, y) = (x as isize, y as isize);
        if y < h2 - s2 || y >= h2 + s2 || x < w2 - s2 || x >= w2 + s2 {
            return false;
        }
        mask.at(x - w2 + s2, y - h2 + s2) != 0
    }
}

// ---------------------------------------------------------------------------
// Manual painting
// ---------------------------------------------------------------------------

/// Parameters of Manual painting.
#[derive(Clone, Debug, PartialEq)]
pub struct ManualPaintingParams {
    /// "Aspect": 5..=100, default 30.
    pub aspect: i32,
    /// "Edge": 0..=10, default 3.
    pub edge: i32,
    /// "Shape"; starts as Elliptic.
    pub shape: BrushShape,
    /// "Oil paint" check box: run the relief pass inside each dab.
    /// Default off.
    pub oil: bool,
    /// Brush footprint side used by [`manual_painting`]. Default 20.
    pub brush_size: usize,
    /// Mouse positions of the stroke, in image coordinates.
    pub stroke: Vec<(isize, isize)>,
}

impl Default for ManualPaintingParams {
    fn default() -> Self {
        ManualPaintingParams {
            aspect: 30,
            edge: 3,
            shape: BrushShape::Elliptic,
            oil: false,
            brush_size: 20,
            stroke: Vec::new(),
        }
    }
}

/// Stroke state of Manual painting.
#[derive(Clone, Debug)]
pub struct ManualPainter {
    params: ManualPaintingParams,
    prev: Option<(i64, i64)>,
    c: i32,
    s: i32,
    original_window: bool,
}

impl ManualPainter {
    /// New stroke. The direction starts at 45 degrees:
    /// `c = s = trunc(cos(0.785375) * 128) = 90`.
    pub fn new(params: &ManualPaintingParams) -> Self {
        ManualPainter {
            params: params.clone(),
            prev: None,
            c: 90,
            s: 90,
            original_window: false,
        }
    }

    /// One dab call with fragment `frag` (clipped to the
    /// image). The first call of a stroke only remembers the center.
    ///
    /// Otherwise: `(dx, dy)` = center - previous center,
    /// `n = trunc(sqrt(dx^2 + dy^2))`; if `n != 0` the brush direction becomes
    /// `c = dx*128/n`, `s = dy*128/n` (else the previous one stays). The mask
    /// is rebuilt with size `max(W, H)`, the color is the image pixel under
    /// the center, and one dab is painted inside the fragment; with "Oil
    /// paint" the relief pass follows inside the dab.
    pub fn dab(&mut self, img: &mut Image, frag: Rect) {
        let frag = brush::intersect(frag, img.rect());
        if frag.is_empty() || img.px.len() < img.w * img.h {
            return;
        }
        let (cx, cy) = center(frag);
        let Some((px, py)) = self.prev.replace((cx, cy)) else {
            return;
        };
        let (dx, dy) = (cx - px, cy - py);
        let n = brush::isqrt(dx * dx + dy * dy);
        if n != 0 {
            self.c = ((dx << 7) / n) as i32;
            self.s = ((dy << 7) / n) as i32;
        }
        let p = &self.params;
        let size = frag.w.max(frag.h);
        let mask = BrushMask::new(&p.shape, size, p.aspect, p.edge, self.c, self.s);
        let color = img.get(cx as usize, cy as usize);
        let mut canvas = img.crop(frag);
        let area = Area::of_rect(canvas.rect());
        let (lx, ly) = ((frag.w / 2) as isize, (frag.h / 2) as isize);
        brush::dab(&mut canvas, area, lx, ly, &mask, color, |_, _, m| m);
        if p.oil {
            let r = canvas.rect();
            brush::relief_pass(
                &mut canvas,
                r,
                relief_keep(&mask, frag, self.original_window),
            );
        }
        for y in 0..frag.h {
            img.row_mut(frag.y + y)[frag.x..frag.x + frag.w].copy_from_slice(canvas.row(y));
        }
    }
}

/// Manual painting: replays `params.stroke` (one dab per point, footprint
/// `params.brush_size` clipped to `roi`).
pub fn manual_painting(src: &Image, roi: Rect, params: &ManualPaintingParams) -> Image {
    let mut out = src.clone();
    let roi = brush::intersect(roi, src.rect());
    if roi.is_empty() {
        return out;
    }
    let mut painter = ManualPainter::new(params);
    for &pt in &params.stroke {
        let frag = footprint(pt, params.brush_size, roi);
        painter.dab(&mut out, frag);
    }
    out
}

// ---------------------------------------------------------------------------
// Advanced Painter
// ---------------------------------------------------------------------------

/// The "Texture" picker of Advanced Painter and the file each entry loads
/// from the program directory.
pub const PAINTER_TEXTURES: [(&str, &str); 14] = [
    ("Bricks", "brick.txr"),
    ("Cracks", "CRACKS.txr"),
    ("Padding", "PADDING.txr"),
    ("Mosaic", "MOSAIC.txr"),
    ("Canvase", "CANVAS.txr"),
    ("3D", "BV.txr"),
    ("Crackles", "CRACKLE.txr"),
    ("Lattice", "LATTICE.txr"),
    ("Marble", "MARBLE.txr"),
    ("Paper", "PAPER1.txr"),
    ("Paper 1", "PRCHMNT.txr"),
    ("Stones", "STONE.txr"),
    ("Stucco", "STUCCO2.txr"),
    ("Wood", "WOOD.txr"),
];

/// Parameters of Advanced Painter.
#[derive(Clone, Debug, PartialEq)]
pub struct AdvancedPainterParams {
    /// "Step": minimum mouse travel in pixels
    /// between dabs, 1..=128, default 3.
    pub step: u32,
    /// "Aspect": 5..=100, default 30.
    pub aspect: i32,
    /// "Edge": 0..=10, default 3.
    pub edge: i32,
    /// "Angle": 0..=180 degrees, default 45.
    pub angle: i32,
    /// "Auto": orient the brush along the mouse movement. Default
    /// off.
    pub auto_angle: bool,
    /// "Shape"; starts as Elliptic.
    pub shape: BrushShape,
    /// "Color": default pure red.
    pub color: Rgb,
    /// "Variance: Hue": 0..=100, default 10.
    pub hue_variance: i32,
    /// "Variance: Value": 0..=100, default 10.
    pub value_variance: i32,
    /// "Variance: Saturation": 0..=100, default 10.
    pub saturation_variance: i32,
    /// "Texture": the texture picture (see [`PAINTER_TEXTURES`]),
    /// `None` = "None" (the default).
    pub texture: Option<Image>,
    /// "Texture: Depth": 0..=100, default 80.
    pub texture_depth: i32,
    /// "Texture: Size": 1..=100, default 50
    /// (50 = 1:1, larger enlarges, smaller shrinks in steps of 5).
    pub texture_size: i32,
    /// Relief ("oil") pass inside each dab. Not offered in the UI. Default
    /// off.
    pub oil: bool,
    /// Seed of the linear congruential `rand()` used by the color variance
    /// (default 1).
    pub seed: u32,
    /// Brush footprint side used by [`advanced_painter`]. Default 20.
    pub brush_size: usize,
    /// Mouse positions of the stroke, in image coordinates.
    pub stroke: Vec<(isize, isize)>,
}

impl Default for AdvancedPainterParams {
    fn default() -> Self {
        AdvancedPainterParams {
            step: 3,
            aspect: 30,
            edge: 3,
            angle: 45,
            auto_angle: false,
            shape: BrushShape::Elliptic,
            color: [255, 0, 0],
            hue_variance: 10,
            value_variance: 10,
            saturation_variance: 10,
            texture: None,
            texture_depth: 80,
            texture_size: 50,
            oil: false,
            seed: 1,
            brush_size: 20,
            stroke: Vec::new(),
        }
    }
}

/// Stroke state of Advanced Painter.
#[derive(Clone, Debug)]
pub struct AdvancedPainter {
    params: AdvancedPainterParams,
    prev: Option<(i64, i64)>,
    c: i32,
    s: i32,
    rng: LcgRand,
    original_window: bool,
}

impl AdvancedPainter {
    pub fn new(params: &AdvancedPainterParams) -> Self {
        let (c, s) = brush::direction_from_angle(params.angle);
        AdvancedPainter {
            params: params.clone(),
            prev: None,
            c,
            s,
            rng: LcgRand::new(params.seed),
            original_window: false,
        }
    }

    /// One dab call with fragment `frag`.
    ///
    /// The first call only records the center. Later calls measure
    /// `n = trunc(sqrt(dx^2+dy^2))` from the last painted center and do
    /// nothing (not even update the center) while `n < step`. Otherwise the
    /// center is recorded; with "Auto" and `n != 0` the direction becomes
    /// `(dx*128/n, dy*128/n)`; the mask is rebuilt (size `max(W, H)`) and one
    /// dab of the jittered color is painted, its opacity modulated by the
    /// texture.
    pub fn dab(&mut self, img: &mut Image, frag: Rect) {
        let frag = brush::intersect(frag, img.rect());
        if frag.is_empty() || img.px.len() < img.w * img.h {
            return;
        }
        let (cx, cy) = center(frag);
        let Some((px, py)) = self.prev else {
            self.prev = Some((cx, cy));
            return;
        };
        let (dx, dy) = (cx - px, cy - py);
        let n = brush::isqrt(dx * dx + dy * dy);
        if (self.params.step as i64) > n {
            return;
        }
        self.prev = Some((cx, cy));
        if self.params.auto_angle && n != 0 {
            self.c = ((dx << 7) / n) as i32;
            self.s = ((dy << 7) / n) as i32;
        }
        let color = self.jittered_color();
        let p = &self.params;
        let size = frag.w.max(frag.h);
        let mask = BrushMask::new(&p.shape, size, p.aspect, p.edge, self.c, self.s);
        let depth = p.texture_depth.clamp(-1000, 1000) as i64;
        let texture = p
            .texture
            .as_ref()
            .filter(|t| t.w > 0 && t.h > 0 && t.px.len() >= t.w * t.h);
        let tsize = p.texture_size;
        brush::dab(
            img,
            Area::of_rect(frag),
            cx as isize,
            cy as isize,
            &mask,
            color,
            |x, y, m| match texture {
                Some(t) if depth != 0 => {
                    let tv = texture_value(t, tsize, x as i64, y as i64);
                    // m' = ((255 - t*depth/100) * m) >> 8; note that even
                    // t = 0 gives at most 254.
                    let f = 255 - tv * depth / 100;
                    ((f * m as i64) >> 8).clamp(0, 255) as u32
                }
                _ => m,
            },
        );
        if p.oil {
            brush::relief_pass(img, frag, relief_keep(&mask, frag, self.original_window));
        }
    }

    /// The dab color: if any variance is non-zero the
    /// color goes through the integer HSV (H 0..0x600, S,V 0..255) and
    /// `H += (0x300 - rand()%0x600)*hue/100`, `V += (0x80 - rand()%256)*
    /// value/100`, `S += (0x80 - rand()%256)*sat/100` (in this rand order;
    /// S and V clamped to 0..255).
    ///
    /// H wraps modulo 0x600, from above as well as from below.
    fn jittered_color(&mut self) -> Rgb {
        let p = &self.params;
        let (hv, vv, sv) = (
            p.hue_variance.clamp(-1000, 1000),
            p.value_variance.clamp(-1000, 1000),
            p.saturation_variance.clamp(-1000, 1000),
        );
        if hv == 0 && vv == 0 && sv == 0 {
            return p.color;
        }
        let [r, g, b] = p.color;
        let (mut h, mut s, mut v) = rgb_to_hsv(r, g, b);
        h += (0x300 - self.rng.rand() % 0x600) * hv / 100;
        h = h.rem_euclid(0x600);
        v = (v + (0x80 - self.rng.rand() % 256) * vv / 100).clamp(0, 255);
        s = (s + (0x80 - self.rng.rand() % 256) * sv / 100).clamp(0, 255);
        hsv_to_rgb(h, s, v)
    }
}

/// Texture value at image pixel `(x, y)`.
///
/// Scale from "Size" `z`: `z > 50` divides the coordinates by
/// `(z-50)/5 + 1`, `z < 50` multiplies them by `(50-z)/5 + 1`. Coordinates
/// wrap: `v > 0 → v % n`, `v <= 0 → n - 1 - (|v| % n)` (so 0 maps to
/// `n-1`). The value is `max(R, G, B)` of the
/// texture pixel (the texture files are gray 8-bit BMPs).
pub fn texture_value(tex: &Image, size: i32, x: i64, y: i64) -> i64 {
    let z = size.clamp(-10_000, 10_000) as i64;
    let (tx, ty) = if z < 50 {
        let mul = (50 - z) / 5 + 1;
        (x * mul, y * mul)
    } else {
        let div = (z - 50) / 5 + 1;
        (x / div, y / div)
    };
    let wrap = |v: i64, n: i64| if v > 0 { v % n } else { n - 1 - (v.abs() % n) };
    let px = tex.get(
        wrap(tx, tex.w as i64) as usize,
        wrap(ty, tex.h as i64) as usize,
    );
    px[0].max(px[1]).max(px[2]) as i64
}

/// Advanced Painter: replays `params.stroke` (one call per point, footprint
/// `params.brush_size` clipped to `roi`).
pub fn advanced_painter(src: &Image, roi: Rect, params: &AdvancedPainterParams) -> Image {
    let mut out = src.clone();
    let roi = brush::intersect(roi, src.rect());
    if roi.is_empty() {
        return out;
    }
    let mut painter = AdvancedPainter::new(params);
    for &pt in &params.stroke {
        let frag = footprint(pt, params.brush_size, roi);
        painter.dab(&mut out, frag);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                img.set(
                    x,
                    y,
                    [(x * 255 / w.max(1)) as u8, (y * 255 / h.max(1)) as u8, 60],
                );
            }
        }
        img
    }

    fn diagonal(n: isize) -> Vec<(isize, isize)> {
        (0..n).map(|i| (i * 2, i)).collect()
    }

    fn golden_src(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                img.set(
                    x,
                    y,
                    [
                        (((x * 37 + y * 11) ^ (x * y)) & 255) as u8,
                        ((x * 255 / w) & 255) as u8,
                        (((x / 4 + y / 3) % 2) * 200 + 20) as u8,
                    ],
                );
            }
        }
        img
    }

    fn fnv(img: &Image) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for p in &img.px {
            for &b in p {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    const STROKE1: [(isize, isize); 9] = [
        (5, 5),
        (9, 7),
        (14, 9),
        (20, 12),
        (21, 12),
        (27, 16),
        (30, 22),
        (26, 27),
        (18, 28),
    ];
    const STROKE2: [(isize, isize); 9] = [
        (0, 0),
        (3, 1),
        (8, 2),
        (13, 8),
        (13, 9),
        (19, 9),
        (25, 15),
        (39, 29),
        (35, 20),
    ];

    /// Golden results of Manual painting called once per stroke point (the
    /// fragment = a `size` square clipped to the image): (size, aspect,
    /// edge, oil, stroke, FNV-1a of the whole image).
    #[test]
    fn manual_matches_the_golden_results() {
        let cases = [
            (12, 30, 3, false, &STROKE1, 0x26386d096bc9b40e_u64),
            (12, 30, 3, true, &STROKE1, 0x23249d4445af3e0f),
            (9, 60, 0, true, &STROKE2, 0xf8b522be6d2d7563),
            (16, 100, 10, true, &STROKE2, 0x3c5c7baeb4b54d91),
        ];
        for (size, aspect, edge, oil, stroke, hash) in cases {
            let mut img = golden_src(40, 30);
            let p = ManualPaintingParams {
                aspect,
                edge,
                oil,
                brush_size: size,
                stroke: stroke.to_vec(),
                ..Default::default()
            };
            let mut painter = ManualPainter::new(&p);
            painter.original_window = true;
            let roi = img.rect();
            for &pt in stroke.iter() {
                painter.dab(&mut img, footprint(pt, size, roi));
            }
            assert_eq!(fnv(&img), hash, "size {size} oil {oil}");
        }
    }

    /// Same for Advanced Painter (texture: a 5x3 RGB picture, true
    /// color).
    #[test]
    fn painter_matches_the_golden_results() {
        let mut tex = Image::new(5, 3, [0, 0, 0]);
        for i in 0..15 {
            tex.px[i] = [
                ((i * 53) & 255) as u8,
                ((i * 29) & 255) as u8,
                ((i * 71) & 255) as u8,
            ];
        }
        type Case<'a> = (
            usize,
            u32,
            i32,
            i32,
            i32,
            bool,
            Rgb,
            [i32; 3],
            bool,
            i32,
            i32,
            bool,
            &'a [(isize, isize); 9],
            u64,
        );
        let cases: [Case; 4] = [
            (
                12,
                3,
                30,
                3,
                45,
                false,
                [255, 0, 0],
                [10, 10, 10],
                false,
                80,
                50,
                false,
                &STROKE1,
                0x8171dad323f44c61,
            ),
            (
                12,
                3,
                30,
                3,
                45,
                true,
                [20, 180, 60],
                [30, 0, 50],
                true,
                80,
                50,
                false,
                &STROKE1,
                0x1bda541c7aa51b85,
            ),
            (
                10,
                4,
                70,
                0,
                120,
                true,
                [250, 250, 0],
                [100, 100, 100],
                true,
                40,
                44,
                true,
                &STROKE2,
                0x5890a85b0c4e4b57,
            ),
            (
                14,
                2,
                30,
                5,
                10,
                false,
                [0, 0, 255],
                [0, 0, 0],
                true,
                100,
                61,
                true,
                &STROKE2,
                0xc187c6a4e750d036,
            ),
        ];
        for (
            size,
            step,
            aspect,
            edge,
            angle,
            auto,
            color,
            var,
            textured,
            depth,
            tsize,
            oil,
            stroke,
            hash,
        ) in cases
        {
            let mut img = golden_src(40, 30);
            let p = AdvancedPainterParams {
                step,
                aspect,
                edge,
                angle,
                auto_angle: auto,
                color,
                hue_variance: var[0],
                value_variance: var[1],
                saturation_variance: var[2],
                texture: textured.then(|| tex.clone()),
                texture_depth: depth,
                texture_size: tsize,
                oil,
                brush_size: size,
                ..Default::default()
            };
            let mut painter = AdvancedPainter::new(&p);
            painter.original_window = true;
            let roi = img.rect();
            for &pt in stroke.iter() {
                painter.dab(&mut img, footprint(pt, size, roi));
            }
            assert_eq!(fnv(&img), hash, "size {size} angle {angle} oil {oil}");
        }
    }

    #[test]
    fn deterministic_and_roi() {
        let img = gradient(40, 30);
        let roi = Rect {
            x: 5,
            y: 5,
            w: 20,
            h: 15,
        };
        let mp = ManualPaintingParams {
            stroke: diagonal(20),
            oil: true,
            ..Default::default()
        };
        let a = manual_painting(&img, roi, &mp);
        assert_eq!(a, manual_painting(&img, roi, &mp));
        assert_ne!(a, img);
        let ap = AdvancedPainterParams {
            stroke: diagonal(20),
            texture: Some(gradient(7, 5)),
            oil: true,
            auto_angle: true,
            ..Default::default()
        };
        let b = advanced_painter(&img, roi, &ap);
        assert_eq!(b, advanced_painter(&img, roi, &ap));
        assert_ne!(b, img);
        for out in [&a, &b] {
            for y in 0..img.h {
                for x in 0..img.w {
                    if !roi.contains(x, y) {
                        assert_eq!(out.get(x, y), img.get(x, y));
                    }
                }
            }
        }
    }

    #[test]
    fn first_point_paints_nothing() {
        let img = gradient(20, 20);
        let mp = ManualPaintingParams {
            stroke: vec![(10, 10)],
            ..Default::default()
        };
        assert_eq!(manual_painting(&img, img.rect(), &mp), img);
        let ap = AdvancedPainterParams {
            stroke: vec![(10, 10)],
            ..Default::default()
        };
        assert_eq!(advanced_painter(&img, img.rect(), &ap), img);
    }

    #[test]
    fn painter_step_threshold() {
        let img = Image::new(30, 30, [0, 0, 0]);
        // Moves of 2 px with step 3: never paints.
        let ap = AdvancedPainterParams {
            stroke: vec![(10, 10), (12, 10), (14, 10)],
            ..Default::default()
        };
        // (12,10) is 2 px away -> skipped and not recorded; (14,10) is 4 px
        // from (10,10) -> painted.
        let out = advanced_painter(&img, img.rect(), &ap);
        assert_ne!(out, img);
        let ap = AdvancedPainterParams {
            stroke: vec![(10, 10), (12, 10)],
            ..ap
        };
        assert_eq!(advanced_painter(&img, img.rect(), &ap), img);
    }

    #[test]
    fn painter_without_variance_paints_exact_color() {
        let img = Image::new(30, 30, [0, 0, 0]);
        let ap = AdvancedPainterParams {
            stroke: vec![(10, 10), (15, 10)],
            hue_variance: 0,
            value_variance: 0,
            saturation_variance: 0,
            color: [10, 200, 30],
            ..Default::default()
        };
        let out = advanced_painter(&img, img.rect(), &ap);
        // The dab center (15, 10) is fully inside the ellipse.
        assert_eq!(out.get(15, 10), [10, 200, 30]);
    }

    #[test]
    fn manual_smears_center_color() {
        let mut img = Image::new(30, 30, [0, 0, 0]);
        img.set(15, 10, [250, 250, 250]);
        let mp = ManualPaintingParams {
            stroke: vec![(10, 10), (15, 10)],
            ..Default::default()
        };
        let out = manual_painting(&img, img.rect(), &mp);
        // Direction (5, 0) -> c = 128, s = 0: the ellipse lies along x.
        assert_eq!(out.get(14, 10), [250, 250, 250]);
        assert_eq!(out.get(15, 10), [250, 250, 250]);
    }

    #[test]
    fn tiny_images_do_not_panic() {
        for (w, h) in [(1, 1), (1, 7), (7, 1)] {
            let img = gradient(w, h);
            let stroke = vec![(0, 0), (5, 3), (-4, 9), (0, 0), (100, -100)];
            let mp = ManualPaintingParams {
                stroke: stroke.clone(),
                oil: true,
                ..Default::default()
            };
            let _ = manual_painting(&img, img.rect(), &mp);
            let ap = AdvancedPainterParams {
                stroke,
                oil: true,
                auto_angle: true,
                texture: Some(Image::new(1, 1, [9, 9, 9])),
                step: 0,
                brush_size: 0,
                ..Default::default()
            };
            let _ = advanced_painter(&img, img.rect(), &ap);
        }
    }

    #[test]
    fn extreme_parameters_do_not_panic() {
        let img = gradient(16, 16);
        let ap = AdvancedPainterParams {
            stroke: diagonal(8),
            step: 0,
            aspect: i32::MIN,
            edge: i32::MAX,
            hue_variance: i32::MAX,
            value_variance: i32::MIN,
            saturation_variance: i32::MAX,
            texture: Some(gradient(3, 3)),
            texture_depth: i32::MAX,
            texture_size: i32::MIN,
            brush_size: usize::MAX,
            ..Default::default()
        };
        let _ = advanced_painter(&img, img.rect(), &ap);
        let mp = ManualPaintingParams {
            stroke: diagonal(8),
            aspect: 0,
            edge: -7,
            brush_size: usize::MAX,
            ..Default::default()
        };
        let _ = manual_painting(&img, img.rect(), &mp);
    }

    #[test]
    fn texture_wrap_known_values() {
        let mut t = Image::new(4, 1, [0, 0, 0]);
        for x in 0..4 {
            t.set(x, 0, [x as u8 * 10, 0, 0]);
        }
        // Size 50 = 1:1; x = 0 maps to n-1, x = 5 -> 1, x = -1 -> 2.
        assert_eq!(texture_value(&t, 50, 0, 1), 30);
        assert_eq!(texture_value(&t, 50, 5, 1), 10);
        assert_eq!(texture_value(&t, 50, -1, 1), 20);
        // Size 45: multiply by 2 -> x = 1 samples 2.
        assert_eq!(texture_value(&t, 45, 1, 1), 20);
    }

    #[test]
    fn color_variance_uses_the_lcg() {
        // With seed 1, rand() = 41, 18467, 6334: H shifts by
        // (0x300 - 41)*10/100 = 72, V by (0x80 - 18467%256)*10/100 = (128-35)/10 = 9,
        // S by (0x80 - 6334%256)*10/100 = (128-190)/10 = -6. Pure red has
        // S = (255 << 8)/255 = 256 in the integer HSV scale.
        let mut p = AdvancedPainter::new(&AdvancedPainterParams::default());
        let c = p.jittered_color();
        let (h, s, v) = rgb_to_hsv(255, 0, 0);
        assert_eq!((h, s, v), (0, 256, 255));
        assert_eq!(c, hsv_to_rgb(72, 250, 255));
    }
}

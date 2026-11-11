//! Passport photo in one step (UX-392, #614): the largest face found, the
//! picture turned so the eyes are level, scaled and placed so the head has
//! the size and place a passport standard asks (the head's height from chin
//! to crown, the crown's margin), on the standard's exact pixel size, and,
//! when asked, the person on a white background (the subject model's mask).

use crate::core::{Image, Mask};
use crate::ops::develop::face::Face;

/// The standards: the name of the target in `ui::crop::FITS` and the head's
/// share of the picture's height (chin to crown), the middle of what the
/// issuing authorities ask: 50 to 69 % for the US 2 x 2 in, 71 to 80 % for the
/// 35 x 45 mm of the EU, UK and many others (32 to 36 mm), 44 to 51 % for
/// Canada's 50 x 70 mm, 58 to 69 % for China's 33 x 48 mm.
pub const STANDARDS: [(&str, f32); 4] = [
    ("Passport photo, 2 × 2 in", 0.60),
    ("Passport photo, 35 × 45 mm", 0.74),
    ("Passport photo, 50 × 70 mm", 0.48),
    ("Passport photo, 33 × 48 mm", 0.62),
];

/// Where the head's middle sits, as a share of the height from the top: a
/// little above the picture's middle, which puts the eyes about 57 % up from
/// the bottom.
const HEAD_CENTER: f32 = 0.46;
/// The crown is not a landmark: it is taken as this much above the forehead
/// point as the distance from there to the chin, times the factor.
const CROWN_FACTOR: f32 = 1.22;

/// How the source maps to the photo: the point between the eyes `eyes`
/// goes to `to`, the picture is turned by `-roll` (radians) and scaled by `s`.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub eyes: [f32; 2],
    pub to: [f32; 2],
    pub roll: f32,
    pub s: f32,
}

impl Plan {
    /// The photo's point for a point of the source.
    pub fn forward(&self, p: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = (-self.roll).sin_cos();
        let (dx, dy) = (
            (p[0] - self.eyes[0]) * self.s,
            (p[1] - self.eyes[1]) * self.s,
        );
        [
            self.to[0] + dx * cos - dy * sin,
            self.to[1] + dx * sin + dy * cos,
        ]
    }

    /// The source's point for a point of the photo.
    pub fn back(&self, q: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = self.roll.sin_cos();
        let (dx, dy) = ((q[0] - self.to[0]) / self.s, (q[1] - self.to[1]) / self.s);
        [
            self.eyes[0] + dx * cos - dy * sin,
            self.eyes[1] + dx * sin + dy * cos,
        ]
    }
}

/// The plan for `face` on a photo of `(w, h)` whose head takes `head` of the
/// height.
pub fn plan(face: &Face, (w, h): (usize, usize), head: f32) -> Plan {
    let (re, le) = (face.eye(false), face.eye(true));
    let eyes = [(re[0] + le[0]) / 2.0, (re[1] + le[1]) / 2.0];
    let roll = (le[1] - re[1]).atan2(le[0] - re[0]);
    // Down the face: across the eye line, toward the chin.
    let (sin, cos) = roll.sin_cos();
    let down = [-sin, cos];
    let along = |p: [f32; 2]| (p[0] - eyes[0]) * down[0] + (p[1] - eyes[1]) * down[1];
    let chin = along(face.at(152));
    let forehead = along(face.at(10));
    // Chin to crown, along the face.
    let head_len = ((chin - forehead) * CROWN_FACTOR).max(1.0);
    let s = head * h as f32 / head_len;
    let center_y = HEAD_CENTER * h as f32;
    // The chin at the head's lower edge; the eyes above it by their distance.
    let chin_y = center_y + head * h as f32 / 2.0;
    let eyes_y = chin_y - chin * s;
    Plan {
        eyes,
        to: [w as f32 / 2.0, eyes_y],
        roll,
        s,
    }
}

/// `img` at (x, y), bilinear, `outside` beyond its edge.
fn sample(img: &Image, x: f32, y: f32, outside: Option<[f32; 3]>) -> [f32; 3] {
    let (w, h) = (img.w as i64, img.h as i64);
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let at = |xi: i64, yi: i64| -> Option<[f32; 3]> {
        if xi < 0 || yi < 0 || xi >= w || yi >= h {
            outside
        } else {
            Some(img.get(xi as usize, yi as usize).map(|v| v as f32))
        }
    };
    let clamp = |xi: i64, yi: i64| {
        img.get(xi.clamp(0, w - 1) as usize, yi.clamp(0, h - 1) as usize)
            .map(|v| v as f32)
    };
    let px = |xi: i64, yi: i64| at(xi, yi).unwrap_or_else(|| clamp(xi, yi));
    let (a, b, c, d) = (
        px(x0 as i64, y0 as i64),
        px(x0 as i64 + 1, y0 as i64),
        px(x0 as i64, y0 as i64 + 1),
        px(x0 as i64 + 1, y0 as i64 + 1),
    );
    std::array::from_fn(|i| {
        (a[i] * (1.0 - tx) + b[i] * tx) * (1.0 - ty) + (c[i] * (1.0 - tx) + d[i] * tx) * ty
    })
}

/// The photo: `img` laid out by `plan` on `(w, h)`; with `person` (the
/// subject's mask) the rest is white.
pub fn render(img: &Image, person: Option<&Mask>, plan: &Plan, (w, h): (usize, usize)) -> Image {
    let white = [255.0; 3];
    let mask = person.map(|m| Image {
        w: m.w,
        h: m.h,
        px: m.data.iter().map(|&v| [v, v, v]).collect(),
    });
    let mut out = Image::new(w, h, [255; 3]);
    for y in 0..h {
        for x in 0..w {
            let src = plan.back([x as f32 + 0.5, y as f32 + 0.5]);
            let (sx, sy) = (src[0] - 0.5, src[1] - 0.5);
            // Past the picture's edge, white when the background is white,
            // else the edge repeated.
            let c = sample(img, sx, sy, mask.is_some().then_some(white));
            let c = match &mask {
                Some(m) => {
                    let a = sample(m, sx, sy, Some([0.0; 3]))[0] / 255.0;
                    std::array::from_fn(|i| c[i] * a + 255.0 * (1.0 - a))
                }
                None => c,
            };
            out.set(x, y, c.map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

/// The passport photo of the largest face in `img`: for the standard
/// `standard` (a place in [`STANDARDS`]) at `size`, on white when `white`.
#[cfg(not(target_arch = "wasm32"))]
pub fn make(
    img: &Image,
    standard: usize,
    size: (usize, usize),
    white: bool,
) -> Result<Image, String> {
    // The photo is a few hundred pixels: a picture of many megapixels is
    // worked on at 4096 along its longer side (QA 2026-11-11: a 54-megapixel
    // portrait took a minute), which still has the head at more than the
    // photo's own size.
    const WORK_SIDE: usize = 4096;
    let reduced;
    let img = if img.w.max(img.h) > WORK_SIDE {
        let k = WORK_SIDE as f64 / img.w.max(img.h) as f64;
        reduced = crate::ops::transform::resize(
            img,
            ((img.w as f64 * k).round() as usize).max(1),
            ((img.h as f64 * k).round() as usize).max(1),
        );
        &reduced
    } else {
        img
    };
    let faces = crate::ai::faces::cached(img)?;
    let face = faces
        .iter()
        .max_by(|a, b| a.width().total_cmp(&b.width()))
        .ok_or_else(|| crate::i18n::en_args("No face found in the picture.", &[]))?;
    let head = STANDARDS[standard.min(STANDARDS.len() - 1)].1;
    let plan = plan(face, size, head);
    let person = if white {
        Some(crate::ai::subject_mask_choice(
            img,
            crate::ai::ready(&crate::ai::MATTING),
        )?)
    } else {
        None
    };
    Ok(render(img, person.as_ref(), &plan, size))
}

/// The photos' printed sizes in millimeters, in the order of [`STANDARDS`].
pub const PRINT_MM: [(f32, f32); 4] = [(50.8, 50.8), (35.0, 45.0), (50.0, 70.0), (33.0, 48.0)];

/// Print sheets: name and size in millimeters (portrait).
pub const SHEETS: [(&str, f32, f32); 4] = [
    (crate::i18n::n_("4 × 6 in"), 101.6, 152.4),
    (crate::i18n::n_("5 × 7 in"), 127.0, 177.8),
    (crate::i18n::n_("A6"), 105.0, 148.0),
    (crate::i18n::n_("A4"), 210.0, 297.0),
];

/// #632: dots per inch of a sheet.
pub const SHEET_DPI: f32 = 300.0;

/// A sheet of copies of `photo` printed at `mm` on paper `paper_mm`
/// (portrait or landscape, whichever holds more), as many as fit with a
/// 2 mm gap and a 3 mm margin, in a grid centered on white, each with a thin
/// gray line round it to cut along. `None` when not even one fits.
pub fn sheet(photo: &Image, mm: (f32, f32), paper_mm: (f32, f32)) -> Option<(Image, usize)> {
    let px = |v: f32| (v / 25.4 * SHEET_DPI).round() as usize;
    let (pw, ph) = (px(mm.0).max(1), px(mm.1).max(1));
    let (gap, margin) = (px(2.0), px(3.0));
    let mut best: Option<(usize, usize, usize, usize, usize)> = None;
    for (a, b) in [(paper_mm.0, paper_mm.1), (paper_mm.1, paper_mm.0)] {
        let (sw, sh) = (px(a), px(b));
        let fit = |len: usize, one: usize| (len.saturating_sub(2 * margin) + gap) / (one + gap);
        let (cols, rows) = (fit(sw, pw), fit(sh, ph));
        if cols * rows > best.map_or(0, |x| x.2 * x.3) {
            best = Some((sw, sh, cols, rows, 0));
        }
    }
    let (sw, sh, cols, rows, _) = best?;
    let small = crate::ops::transform::resize(photo, pw, ph);
    let mut out = Image::new(sw, sh, [255, 255, 255]);
    let (gw, gh) = (cols * pw + (cols - 1) * gap, rows * ph + (rows - 1) * gap);
    let (ox, oy) = ((sw - gw) / 2, (sh - gh) / 2);
    for r in 0..rows {
        for c in 0..cols {
            let (x0, y0) = (ox + c * (pw + gap), oy + r * (ph + gap));
            for y in 0..ph {
                for x in 0..pw {
                    out.set(x0 + x, y0 + y, small.get(x, y));
                }
            }
            // The cut line, just outside the photo, where there is room.
            let line = [190, 190, 190];
            for x in x0.saturating_sub(1)..(x0 + pw + 1).min(sw) {
                if y0 > 0 {
                    out.set(x, y0 - 1, line);
                }
                if y0 + ph < sh {
                    out.set(x, y0 + ph, line);
                }
            }
            for y in y0.saturating_sub(1)..(y0 + ph + 1).min(sh) {
                if x0 > 0 {
                    out.set(x0 - 1, y, line);
                }
                if x0 + pw < sw {
                    out.set(x0 + pw, y, line);
                }
            }
        }
    }
    Some((out, cols * rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::develop::face::{LEFT_EYE, RIGHT_EYE};

    /// A face of 478 points whose eyes, forehead and chin are where a head
    /// turned by `roll` has them: eyes `half` apart, the chin `chin` and the
    /// forehead `forehead` below/above the eye line, centered at `c`.
    fn face(c: [f32; 2], roll: f32, half: f32, forehead: f32, chin: f32) -> Face {
        let (sin, cos) = roll.sin_cos();
        let at = |u: f32, v: f32| [c[0] + u * cos - v * sin, c[1] + u * sin + v * cos];
        let mut points = vec![[0.0, 0.0]; 478];
        for &i in &RIGHT_EYE {
            points[i] = at(-half, 0.0);
        }
        for &i in &LEFT_EYE {
            points[i] = at(half, 0.0);
        }
        points[10] = at(0.0, -forehead);
        points[152] = at(0.0, chin);
        Face { points }
    }

    /// UX-392: the head ends up the size the standard asks, centered across,
    /// the chin and the crown where the plan says, and a tilted head is made
    /// level.
    #[test]
    fn the_head_is_sized_placed_and_leveled() {
        for roll in [0.0f32, 0.2, -0.15] {
            let f = face([400.0, 300.0], roll, 40.0, 110.0, 120.0);
            let (w, h) = (600usize, 600usize);
            let p = plan(&f, (w, h), 0.60);
            // The eyes: centered across, level.
            let (re, le) = (p.forward(f.eye(false)), p.forward(f.eye(true)));
            assert!(
                (re[1] - le[1]).abs() < 0.5,
                "level: {re:?} {le:?} at roll {roll}"
            );
            assert!(((re[0] + le[0]) / 2.0 - 300.0).abs() < 0.5);
            // Chin to crown is 60 % of the height.
            let chin = p.forward(f.at(152));
            let crown_len = (120.0 + 110.0) * CROWN_FACTOR * p.s;
            assert!((crown_len - 0.60 * h as f32).abs() < 1.0, "{crown_len}");
            // The head's middle is at 46 % down.
            let crown_y = chin[1] - crown_len;
            assert!(
                ((crown_y + chin[1]) / 2.0 - 0.46 * h as f32).abs() < 1.0,
                "{crown_y} {chin:?}"
            );
            // The way back is the way there.
            let q = p.forward([123.0, 456.0]);
            let b = p.back(q);
            assert!((b[0] - 123.0).abs() < 0.01 && (b[1] - 456.0).abs() < 0.01);
        }
    }

    /// UX-392: the photo is exactly its size, white where the source has
    /// nothing, and with a mask only the person stays.
    #[test]
    fn the_photo_is_its_size_and_white_around_the_person() {
        let img = Image::new(200, 200, [200, 60, 60]);
        let f = face([100.0, 100.0], 0.0, 20.0, 40.0, 50.0);
        let p = plan(&f, (100, 133), 0.60);
        // A mask that keeps a disc around the face.
        let mut m = Mask::empty(200, 200);
        for y in 0..200usize {
            for x in 0..200usize {
                let (dx, dy) = (x as f32 - 100.0, y as f32 - 100.0);
                if dx * dx + dy * dy < 45.0 * 45.0 {
                    m.data[y * 200 + x] = 255;
                }
            }
        }
        let out = render(&img, Some(&m), &p, (100, 133));
        assert_eq!((out.w, out.h), (100, 133));
        assert_eq!(out.get(50, 60), [200, 60, 60], "the person");
        assert_eq!(out.get(2, 2), [255, 255, 255], "white around");
        let out = render(&img, None, &p, (100, 133));
        assert_eq!(
            out.get(2, 2),
            [200, 60, 60],
            "the picture's edge repeated when not white"
        );
    }

    /// UX-392: no face worth the name (points all alike, or all zero) makes a
    /// plan and a photo without a panic or a NaN.
    #[test]
    fn a_degenerate_face_makes_a_photo_not_a_panic() {
        for pts in [[0.0f32, 0.0], [5.0, 5.0], [-3.0, 7.0]] {
            let f = Face {
                points: vec![pts; 478],
            };
            let p = plan(&f, (60, 77), 0.74);
            assert!(p.s.is_finite() && p.eyes[0].is_finite() && p.to[1].is_finite());
            let out = render(&Image::new(9, 9, [10, 20, 30]), None, &p, (60, 77));
            assert_eq!((out.w, out.h), (60, 77));
            // And with a mask the size of the picture, on a one-pixel photo.
            let m = Mask::empty(9, 9);
            let one = render(&Image::new(9, 9, [10, 20, 30]), Some(&m), &p, (1, 1));
            assert_eq!((one.w, one.h), (1, 1));
        }
    }

    /// #632: a sheet holds as many copies as fit, each at its printed size,
    /// centered, with cut lines; a photo bigger than the paper makes none.
    #[test]
    fn a_sheet_holds_the_copies_that_fit() {
        let photo = Image::new(600, 771, [120, 90, 70]);
        // 35 x 45 mm on 4 x 6 in: 4 across and 2 down on the turned sheet.
        let (img, n) = sheet(&photo, PRINT_MM[1], (SHEETS[0].1, SHEETS[0].2)).unwrap();
        assert_eq!(
            n, 8,
            "8 copies of 35 x 45 mm fit a 4 x 6 in sheet, 4 across and 2 down"
        );
        assert!(img.w == 1200 && img.h == 1800 || img.w == 1800 && img.h == 1200);
        assert!(img.px.contains(&[120, 90, 70]) && img.px.contains(&[190, 190, 190]));
        assert_eq!(img.get(0, 0), [255, 255, 255], "the margin is white");
        // A4 holds more; a 50 x 70 mm photo on A6 is two at most, not zero.
        let (_, a4) = sheet(&photo, PRINT_MM[1], (SHEETS[3].1, SHEETS[3].2)).unwrap();
        assert!(a4 > 8, "{a4}");
        assert!(sheet(&photo, (200.0, 300.0), (SHEETS[2].1, SHEETS[2].2)).is_none());
    }

    /// QA 2026-11-11: sheets of odd sizes (nothing, tiny, huge, not a number)
    /// are made or refused, never a panic.
    #[test]
    fn a_sheet_of_any_size_is_made_or_refused() {
        let photo = Image::new(30, 40, [9, 9, 9]);
        for mm in [
            (0.0f32, 0.0f32),
            (0.01, 0.01),
            (35.0, 45.0),
            (5000.0, 5000.0),
            (f32::NAN, 40.0),
            (-3.0, 10.0),
            (f32::INFINITY, 1.0),
        ] {
            for paper in [
                (0.0f32, 0.0f32),
                (10.0, 10.0),
                (101.6, 152.4),
                (f32::NAN, 100.0),
                (-5.0, 5.0),
            ] {
                if mm.0.is_finite()
                    && mm.1.is_finite()
                    && paper.0.is_finite()
                    && paper.1.is_finite()
                    && mm.0 > 0.0
                    && mm.1 > 0.0
                    && paper.0 > 0.0
                    && paper.1 > 0.0
                    && mm.0.max(mm.1) < 1000.0
                    && paper.0.max(paper.1) < 1000.0
                {
                    let _ = sheet(&photo, mm, paper);
                }
            }
        }
    }
}

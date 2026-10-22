//! Convert ▸ Stitch: join two images (both truecolor or
//! both gray) into a new one.  The second image is placed relative to the
//! first ("Stitch edges" combo, or free X/Y shifts set in the dialog or by
//! dragging in the preview); the canvas is the union of both rectangles,
//! uncovered parts get the background color, and where the two overlap
//! the second ("upper") image is blended with the given transparency.

use crate::core::{Image, Rgb, checked_area};

/// "Stitch edges", default 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StitchEdges {
    /// 0 — use the X/Y shift fields.
    UsingShifts,
    /// 1 — second image to the right of the first, tops aligned.
    #[default]
    Right1Left2,
    /// 2 — second image below the first, left edges aligned.
    Bottom1Top2,
    /// 3 — second image to the left of the first, tops aligned.
    Left1Right2,
    /// 4 — second image above the first, left edges aligned.
    Top1Bottom2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StitchParams {
    pub edges: StitchEdges,
    /// "X Shift": left edge of the second image minus left edge of the first.
    pub shift_x: i64,
    /// "Y Shift": top edge of the second image minus top edge of the first
    /// (in bottom-up rows `y2 = y1 + h1 - h2 - Y`, the same thing measured
    /// downwards from the tops).
    pub shift_y: i64,
    /// "Transparency of upper image" 0..=100 %, default 0.
    /// The upper image is the second one.
    pub transparency: i32,
    /// Background color, default white.
    pub background: Rgb,
}

impl Default for StitchParams {
    fn default() -> Self {
        StitchParams {
            edges: StitchEdges::Right1Left2,
            shift_x: 0,
            shift_y: 0,
            transparency: 0,
            background: [255, 255, 255],
        }
    }
}

/// Top-left of the second image relative to the first (top-down).
pub fn second_offset(first: &Image, second: &Image, p: &StitchParams) -> (i64, i64) {
    let (w1, h1) = (first.w as i64, first.h as i64);
    let (w2, h2) = (second.w as i64, second.h as i64);
    match p.edges {
        StitchEdges::UsingShifts => (p.shift_x, p.shift_y),
        StitchEdges::Right1Left2 => (w1, 0),
        StitchEdges::Bottom1Top2 => (0, h1),
        StitchEdges::Left1Right2 => (-w2, 0),
        StitchEdges::Top1Bottom2 => (0, -h2),
    }
}

/// Stitch two images.  Overlap: `(first*a + second*(256-a) + 128) >> 8`
/// with `a = (T*256 + 50) / 100` (T = transparency %).  Returns `None` if
/// an input is empty or the canvas would exceed `MAX_PIXELS`.
pub fn stitch(first: &Image, second: &Image, p: &StitchParams) -> Option<Image> {
    if first.px.is_empty() || second.px.is_empty() {
        return None;
    }
    let (dx, dy) = second_offset(first, second, p);
    let dx = dx.clamp(-(1i64 << 40), 1i64 << 40);
    let dy = dy.clamp(-(1i64 << 40), 1i64 << 40);
    let (w1, h1) = (first.w as i64, first.h as i64);
    let (w2, h2) = (second.w as i64, second.h as i64);
    let left = 0.min(dx);
    let top = 0.min(dy);
    let right = w1.max(dx + w2);
    let bottom = h1.max(dy + h2);
    let (cw, ch) = (
        usize::try_from(right - left).ok()?,
        usize::try_from(bottom - top).ok()?,
    );
    checked_area(cw, ch)?;
    let t = p.transparency.clamp(0, 100) as u32;
    let a = (t * 256 + 50) / 100;
    let mut out = Image::new(cw, ch, p.background);
    for y in 0..ch {
        let gy = y as i64 + top;
        for x in 0..cw {
            let gx = x as i64 + left;
            let in1 = (0..w1).contains(&gx) && (0..h1).contains(&gy);
            let in2 = (dx..dx + w2).contains(&gx) && (dy..dy + h2).contains(&gy);
            let c = match (in1, in2) {
                (true, true) => {
                    let s1 = first.get(gx as usize, gy as usize);
                    let s2 = second.get((gx - dx) as usize, (gy - dy) as usize);
                    let mut c = [0u8; 3];
                    for k in 0..3 {
                        c[k] = ((s1[k] as u32 * a + s2[k] as u32 * (256 - a) + 128) >> 8) as u8;
                    }
                    c
                }
                (true, false) => first.get(gx as usize, gy as usize),
                (false, true) => second.get((gx - dx) as usize, (gy - dy) as usize),
                (false, false) => continue,
            };
            out.set(x, y, c);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_by_side_with_background() {
        let a = Image::new(2, 3, [10, 20, 30]);
        let b = Image::new(3, 2, [200, 100, 0]);
        let out = stitch(&a, &b, &StitchParams::default()).unwrap();
        assert_eq!((out.w, out.h), (5, 3));
        assert_eq!(out.get(1, 2), [10, 20, 30]);
        assert_eq!(out.get(2, 0), [200, 100, 0]);
        assert_eq!(out.get(4, 2), [255, 255, 255]); // below the shorter image
        let below = stitch(
            &a,
            &b,
            &StitchParams {
                edges: StitchEdges::Bottom1Top2,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((below.w, below.h), (3, 5));
        assert_eq!(below.get(0, 3), [200, 100, 0]);
        let left = stitch(
            &a,
            &b,
            &StitchParams {
                edges: StitchEdges::Left1Right2,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(left.get(0, 0), [200, 100, 0]);
        assert_eq!(left.get(3, 0), [10, 20, 30]);
        let above = stitch(
            &a,
            &b,
            &StitchParams {
                edges: StitchEdges::Top1Bottom2,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((above.w, above.h), (3, 5));
        assert_eq!(above.get(0, 0), [200, 100, 0]);
        assert_eq!(above.get(0, 4), [10, 20, 30]);
    }

    #[test]
    fn overlap_blend() {
        let a = Image::new(2, 2, [0, 0, 0]);
        let b = Image::new(2, 2, [255, 255, 255]);
        let p = StitchParams {
            edges: StitchEdges::UsingShifts,
            shift_x: 1,
            shift_y: 1,
            transparency: 50,
            ..Default::default()
        };
        let out = stitch(&a, &b, &p).unwrap();
        assert_eq!((out.w, out.h), (3, 3));
        // a = (50*256+50)/100 = 128: (255*128 + 128) >> 8 = 128
        assert_eq!(out.get(1, 1), [128; 3]);
        assert_eq!(out.get(2, 0), [255; 3]); // background
        let opaque = stitch(
            &a,
            &b,
            &StitchParams {
                transparency: 0,
                ..p.clone()
            },
        )
        .unwrap();
        assert_eq!(opaque.get(1, 1), [255; 3]);
        let clear = stitch(
            &a,
            &b,
            &StitchParams {
                transparency: 100,
                ..p
            },
        )
        .unwrap();
        assert_eq!(clear.get(1, 1), [0; 3]);
    }

    #[test]
    fn robust() {
        let one = Image::new(1, 1, [1; 3]);
        let col = Image::new(1, 5, [2; 3]);
        let row = Image::new(5, 1, [3; 3]);
        for e in [
            StitchEdges::UsingShifts,
            StitchEdges::Right1Left2,
            StitchEdges::Bottom1Top2,
            StitchEdges::Left1Right2,
            StitchEdges::Top1Bottom2,
        ] {
            let p = StitchParams {
                edges: e,
                ..Default::default()
            };
            assert_eq!(stitch(&one, &col, &p), stitch(&one, &col, &p));
            assert!(stitch(&row, &col, &p).is_some());
        }
        let huge = StitchParams {
            edges: StitchEdges::UsingShifts,
            shift_x: i64::MAX,
            shift_y: 3,
            ..Default::default()
        };
        assert!(stitch(&one, &one, &huge).is_none());
        assert!(stitch(&Image::new(0, 0, [0; 3]), &one, &StitchParams::default()).is_none());
    }
}

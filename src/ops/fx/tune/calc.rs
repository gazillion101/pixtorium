//! Calculator: pixel arithmetic between two images, with an optional
//! third "mask" image.
//!
//! The result is a **new image** the size of operand 1, filled from
//! operands 1, 2 and the mask. Each operand can be the full RGB image or
//! one channel of it. [`calculate`] returns an image the size of operand
//! 1: pixels inside `roi` are computed, and the rest are copied from
//! operand 1. Pass `op1.rect()` to compute the whole image.
//!
//! Per pixel:
//!
//! 1. **Channel selection** (one combo box per operand and the mask):
//!    RGB keeps the pixel. Red, Green and Blue copy that channel into all
//!    three. Gray (Value) sets all three to `(R+G+B+1)/3`.
//! 2. **Output kind**: the result is a grayscale image when
//!    operand 1 is a single channel (or an 8-bit image) **and**, for the
//!    two-operand operations, operand 2 is too. In that case every operand,
//!    the mask and the color are reduced to `(R+G+B+1)/3` first. That only
//!    changes the result for Extract, where the color becomes gray.
//! 3. **Operation**, per channel,
//!    with C `int` arithmetic (division truncates toward zero) and the
//!    result clamped to 0..=255:
//!
//! | # | Operation  | formula                                    | operands |
//! |---|------------|--------------------------------------------|----------|
//! | 0 | Add        | `(a+b)*100/value + offset`                 | 1, 2     |
//! | 1 | Subtract   | `(a-b)*value/100 + offset`                 | 1, 2     |
//! | 2 | Blend      | `(a*P + b*(1000-P))/1000`, or with the mask `(a*m + b*(255-m))/255` | 1, 2 (+mask) |
//! | 3 | Multiply   | `a*b/255`                                  | 1, 2     |
//! | 4 | Lighter    | the whole pixel of `b` if `ΣRGB(b) >= ΣRGB(a)`, else `a` | 1, 2 |
//! | 5 | Darker     | the whole pixel of `b` if `ΣRGB(b) <= ΣRGB(a)`, else `a` | 1, 2 |
//! | 6 | Difference | `|a-b|*scale/10`                           | 1, 2     |
//! | 7 | Shift      | `a + offset`                               | 1        |
//! | 8 | Extract    | `(a*P + C*(1000-P))/1000`, or with the mask `(a*m + C*(255-m))/255` | 1 (+mask) |
//!
//! (`a` = operand 1, `b` = operand 2, `m` = mask channel value,
//! `C` = color, `P` = percent in tenths of a percent.) The mask blends
//! divide by 255.

use crate::core::{Image, Rect, Rgb};

/// Calculator operation (the "Operation" button, stored as 0..=8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcOp {
    Add,
    Subtract,
    Blend,
    Multiply,
    Lighter,
    Darker,
    Difference,
    Shift,
    Extract,
}

impl CalcOp {
    /// From the stored index. Out-of-range values map to 8 (Extract).
    pub fn from_index(i: u32) -> Self {
        match i {
            0 => CalcOp::Add,
            1 => CalcOp::Subtract,
            2 => CalcOp::Blend,
            3 => CalcOp::Multiply,
            4 => CalcOp::Lighter,
            5 => CalcOp::Darker,
            6 => CalcOp::Difference,
            7 => CalcOp::Shift,
            _ => CalcOp::Extract,
        }
    }

    /// Whether operand 2 is used.
    pub fn needs_op2(self) -> bool {
        !matches!(self, CalcOp::Shift | CalcOp::Extract)
    }

    /// Whether the "Use mask" box applies (Blend and Extract only).
    pub fn can_use_mask(self) -> bool {
        matches!(self, CalcOp::Blend | CalcOp::Extract)
    }
}

/// Operand channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Rgb,
    Red,
    Green,
    Blue,
    /// "Gray (Value)": `(R+G+B+1)/3`, the rounded mean. It is not HSV
    /// value (the max) despite the label.
    Gray,
}

impl Channel {
    #[inline]
    fn select(self, p: Rgb) -> Rgb {
        match self {
            Channel::Rgb => p,
            Channel::Red => [p[0]; 3],
            Channel::Green => [p[1]; 3],
            Channel::Blue => [p[2]; 3],
            Channel::Gray => [gray(p); 3],
        }
    }
}

#[inline]
fn gray(p: Rgb) -> u8 {
    ((p[0] as u32 + p[1] as u32 + p[2] as u32 + 1) / 3) as u8
}

/// Calculator parameters. The numeric fields are scaled integers. The
/// dialog shows two edit/up-down boxes: "Scale"/"Percent", whose meaning
/// depends on the operation, and "Offset".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalcParams {
    /// Operation, default 0 (Add).
    pub op: CalcOp,
    /// Channel of operand 1, default RGB. Not saved in the settings.
    pub channel1: Channel,
    /// Channel of operand 2, default RGB.
    pub channel2: Channel,
    /// Channel of the mask, default RGB.
    pub mask_channel: Channel,
    /// "Use mask" check box, default off. It only matters for Blend
    /// and Extract.
    pub use_mask: bool,
    /// `Value`, the "Scale" of Add and Subtract in hundredths
    /// (shown with 2 decimals). Dialog range 100..=200 (1.00..2.00),
    /// default 100.
    pub value: i32,
    /// `Scale`, the "Scale" of Difference in tenths. Dialog range
    /// 1..=2559 (0.1..255.9), default 10.
    pub scale: i32,
    /// `Offset`, for Add, Subtract and Shift. Range -255..=255,
    /// default 0.
    pub offset: i32,
    /// `Percent`, the "Percent" of Blend and Extract in tenths of a
    /// percent. Dialog range 1..=999 (0.1%..99.9%), default 500.
    pub percent: i32,
    /// `R`,`G`,`B`, the color of Extract, default (128,128,128).
    pub color: Rgb,
}

impl Default for CalcParams {
    fn default() -> Self {
        CalcParams {
            op: CalcOp::Add,
            channel1: Channel::Rgb,
            channel2: Channel::Rgb,
            mask_channel: Channel::Rgb,
            use_mask: false,
            value: 100,
            scale: 10,
            offset: 0,
            percent: 500,
            color: [128, 128, 128],
        }
    }
}

/// Validation failures, each with the message shown to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcError {
    /// "No operands selected!"
    NoOperands,
    /// "No operand 1 selected!"
    NoOperand1,
    /// "No operand 2 selected!"
    NoOperand2,
    /// "No mask operand selected!"
    NoMask,
    /// "All operands must have same size!"
    SizeMismatch,
}

/// The operand checks. Operand 1 is always present in this API. Identical
/// operands (operand 1 and operand 2 the same window with the same
/// channel: "Operands identical. Processing will have no effect!") are
/// only a warning for the user and not an error here.
pub fn check(
    op1: &Image,
    op2: Option<&Image>,
    mask: Option<&Image>,
    params: &CalcParams,
) -> Result<(), CalcError> {
    if params.op.needs_op2() {
        match op2 {
            None => return Err(CalcError::NoOperand2),
            Some(b) if (b.w, b.h) != (op1.w, op1.h) => return Err(CalcError::SizeMismatch),
            _ => {}
        }
    }
    if params.op.can_use_mask() && params.use_mask {
        match mask {
            None => return Err(CalcError::NoMask),
            Some(m) if (m.w, m.h) != (op1.w, op1.h) => return Err(CalcError::SizeMismatch),
            _ => {}
        }
    }
    Ok(())
}

/// Whether the result is grayscale,
/// for RGB operands.
pub fn output_is_gray(params: &CalcParams) -> bool {
    params.channel1 != Channel::Rgb && (!params.op.needs_op2() || params.channel2 != Channel::Rgb)
}

#[inline]
fn clamp8(v: i64) -> u8 {
    v.clamp(0, 255) as u8
}

/// One output pixel from the channel-selected operand pixels.
fn calc_pixel(a: Rgb, b: Rgb, m: Rgb, color: Rgb, p: &CalcParams) -> Rgb {
    let sum = |q: Rgb| q.iter().map(|&c| c as u32).sum::<u32>();
    match p.op {
        CalcOp::Lighter => {
            if sum(b) < sum(a) {
                a
            } else {
                b
            }
        }
        CalcOp::Darker => {
            if sum(b) > sum(a) {
                a
            } else {
                b
            }
        }
        _ => {
            let value = (p.value as i64).max(1);
            let scale = p.scale as i64;
            let offset = p.offset as i64;
            let pc = p.percent as i64;
            let mut o = [0u8; 3];
            for c in 0..3 {
                let (x, y, k) = (a[c] as i64, b[c] as i64, m[c] as i64);
                let v = match p.op {
                    CalcOp::Add => (x + y) * 100 / value + offset,
                    CalcOp::Subtract => (x - y) * value / 100 + offset,
                    CalcOp::Blend if p.use_mask => (x * k + y * (255 - k)) / 255,
                    CalcOp::Blend => (x * pc + y * (1000 - pc)) / 1000,
                    CalcOp::Multiply => x * y / 255,
                    CalcOp::Difference => (x - y).abs() * scale / 10,
                    CalcOp::Shift => x + offset,
                    CalcOp::Extract => {
                        let col = color[c] as i64;
                        if p.use_mask {
                            (x * k + col * (255 - k)) / 255
                        } else {
                            (x * pc + col * (1000 - pc)) / 1000
                        }
                    }
                    CalcOp::Lighter | CalcOp::Darker => unreachable!(),
                };
                o[c] = clamp8(v);
            }
            o
        }
    }
}

/// **Calculator**. Combines `op1`, `op2` and an optional `mask` image
/// according to `params` (see the module docs). Returns an image the size
/// of `op1`. Pixels inside `roi` are computed and the rest are copies of
/// `op1`.
///
/// Missing or wrongly sized operands are reported by [`check`]. In that
/// case this function returns a copy of `op1`: an error box is shown and
/// nothing is done.
///
/// Robustness: `value` below 1 is treated as 1 (the dialog never allows
/// less than 100, but stored settings could hold 0, which would divide by
/// zero). All arithmetic is 64-bit, so out-of-range stored values cannot
/// overflow.
pub fn calculate(
    op1: &Image,
    op2: Option<&Image>,
    mask: Option<&Image>,
    roi: Rect,
    params: &CalcParams,
) -> Image {
    let mut out = op1.clone();
    if check(op1, op2, mask, params).is_err() {
        return out;
    }
    let gray_out = output_is_gray(params);
    let use_b = params.op.needs_op2();
    let use_m = params.op.can_use_mask() && params.use_mask;
    let color = if gray_out {
        [gray(params.color); 3]
    } else {
        params.color
    };
    let fix = |p: Rgb| if gray_out { [gray(p); 3] } else { p };

    let x0 = roi.x.min(op1.w);
    let y0 = roi.y.min(op1.h);
    let x1 = x0 + roi.w.min(op1.w - x0);
    let y1 = y0 + roi.h.min(op1.h - y0);
    for y in y0..y1 {
        for x in x0..x1 {
            let a = fix(params.channel1.select(op1.get(x, y)));
            let b = match (use_b, op2) {
                (true, Some(i)) => fix(params.channel2.select(i.get(x, y))),
                _ => [0; 3],
            };
            let m = match (use_m, mask) {
                (true, Some(i)) => fix(params.mask_channel.select(i.get(x, y))),
                _ => [0; 3],
            };
            out.set(x, y, calc_pixel(a, b, m, color, params));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize, k: usize) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                im.set(
                    x,
                    y,
                    [
                        (x * 17 + y * k) as u8,
                        (y * 13 + k) as u8,
                        (x * 5 + y * 3 * k) as u8,
                    ],
                );
            }
        }
        im
    }

    fn px(c: Rgb) -> Image {
        Image::new(1, 1, c)
    }

    fn run(a: Rgb, b: Rgb, p: &CalcParams) -> Rgb {
        calculate(
            &px(a),
            Some(&px(b)),
            None,
            Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            p,
        )
        .px[0]
    }

    #[test]
    fn arithmetic_known_values() {
        let mut p = CalcParams::default();
        assert_eq!(run([100, 200, 0], [100, 100, 0], &p), [200, 255, 0]);
        p.value = 200; // average
        assert_eq!(run([101, 200, 1], [100, 100, 0], &p), [100, 150, 0]);
        p.op = CalcOp::Subtract;
        p.value = 150;
        p.offset = 10;
        // (1-2)*150/100 = -1.5 truncates to -1, then +10 = 9.
        assert_eq!(run([1, 50, 0], [2, 0, 100], &p), [9, 85, 0]);
        p.op = CalcOp::Multiply;
        assert_eq!(run([255, 128, 10], [255, 128, 10], &p), [255, 64, 0]);
        p.op = CalcOp::Difference;
        p.scale = 25;
        assert_eq!(run([10, 200, 0], [20, 100, 0], &p), [25, 250, 0]);
        p.op = CalcOp::Shift;
        p.offset = -20;
        assert_eq!(
            calculate(&px([10, 30, 255]), None, None, px([0; 3]).rect(), &p).px[0],
            [0, 10, 235]
        );
    }

    #[test]
    fn blend_and_extract() {
        let mut p = CalcParams {
            op: CalcOp::Blend,
            ..Default::default()
        };
        // (101*500 + 0*500)/1000 = 50
        assert_eq!(run([101, 200, 0], [0, 100, 255], &p), [50, 150, 127]);
        p.percent = 900;
        assert_eq!(run([100, 0, 0], [0, 100, 0], &p), [90, 10, 0]);
        // Mask: (a*m + b*(255-m))/255, per channel of the mask.
        p.use_mask = true;
        let r = px([0; 3]).rect();
        let m = px([255, 0, 51]);
        let out = calculate(&px([200; 3]), Some(&px([100; 3])), Some(&m), r, &p);
        assert_eq!(out.px[0], [200, 100, 120]);
        // Missing mask: refused, operand 1 returned.
        assert_eq!(
            check(&px([1; 3]), Some(&px([1; 3])), None, &p),
            Err(CalcError::NoMask)
        );
        assert_eq!(
            calculate(&px([1; 3]), Some(&px([2; 3])), None, r, &p).px[0],
            [1; 3]
        );

        let mut p = CalcParams {
            op: CalcOp::Extract,
            ..Default::default()
        };
        // (200*500 + 128*500)/1000 = 164
        assert_eq!(
            calculate(&px([200, 0, 128]), None, None, r, &p).px[0],
            [164, 64, 128]
        );
        // Single-channel operand: gray output, the color becomes gray too.
        p.channel1 = Channel::Red;
        p.color = [0, 0, 255]; // gray (0+0+255+1)/3 = 85
        assert_eq!(
            calculate(&px([201, 0, 0]), None, None, r, &p).px[0],
            [143, 143, 143]
        );
    }

    #[test]
    fn lighter_darker_choose_whole_pixels() {
        let mut p = CalcParams {
            op: CalcOp::Lighter,
            ..Default::default()
        };
        assert_eq!(run([255, 0, 0], [0, 100, 100], &p), [255, 0, 0]);
        assert_eq!(run([100, 0, 0], [0, 50, 50], &p), [0, 50, 50]); // tie -> op2
        p.op = CalcOp::Darker;
        assert_eq!(run([255, 0, 0], [0, 100, 100], &p), [0, 100, 100]);
        assert_eq!(run([10, 0, 0], [0, 50, 50], &p), [10, 0, 0]);
    }

    #[test]
    fn channels() {
        let mut p = CalcParams {
            op: CalcOp::Shift,
            ..Default::default()
        };
        let r = px([0; 3]).rect();
        let c = [10, 20, 31];
        for (ch, want) in [
            (Channel::Rgb, c),
            (Channel::Red, [10; 3]),
            (Channel::Green, [20; 3]),
            (Channel::Blue, [31; 3]),
            (Channel::Gray, [20; 3]), // (10+20+31+1)/3
        ] {
            p.channel1 = ch;
            assert_eq!(calculate(&px(c), None, None, r, &p).px[0], want);
        }
    }

    #[test]
    fn errors_and_sizes() {
        let a = gradient(4, 4, 1);
        let b = gradient(4, 5, 2);
        let p = CalcParams::default();
        assert_eq!(check(&a, None, None, &p), Err(CalcError::NoOperand2));
        assert_eq!(check(&a, Some(&b), None, &p), Err(CalcError::SizeMismatch));
        assert_eq!(calculate(&a, Some(&b), None, a.rect(), &p), a);
        // A zero divisor from stored settings does not panic.
        let p = CalcParams {
            value: 0,
            ..Default::default()
        };
        let _ = calculate(&a, Some(&a), None, a.rect(), &p);
        // Extreme stored values do not overflow.
        let p = CalcParams {
            op: CalcOp::Blend,
            percent: i32::MAX,
            ..Default::default()
        };
        let _ = calculate(&a, Some(&a), None, a.rect(), &p);
    }

    #[test]
    fn roi_determinism_and_degenerate_sizes() {
        let a = gradient(10, 8, 1);
        let b = gradient(10, 8, 3);
        let roi = Rect {
            x: 2,
            y: 3,
            w: 5,
            h: 4,
        };
        let p = CalcParams {
            op: CalcOp::Difference,
            ..Default::default()
        };
        let o = calculate(&a, Some(&b), None, roi, &p);
        assert_eq!(o, calculate(&a, Some(&b), None, roi, &p));
        for y in 0..8 {
            for x in 0..10 {
                if !roi.contains(x, y) {
                    assert_eq!(o.get(x, y), a.get(x, y));
                }
            }
        }
        for (w, h) in [(1, 1), (1, 9), (9, 1)] {
            let a = gradient(w, h, 1);
            let b = gradient(w, h, 2);
            for i in 0..9 {
                let p = CalcParams {
                    op: CalcOp::from_index(i),
                    use_mask: true,
                    ..Default::default()
                };
                let edge = Rect {
                    x: w - 1,
                    y: h - 1,
                    w: 5,
                    h: 5,
                };
                let _ = calculate(&a, Some(&b), Some(&b), a.rect(), &p);
                let _ = calculate(&a, Some(&b), Some(&b), edge, &p);
            }
        }
    }

    #[test]
    fn default_is_plausible() {
        // Default Add of an image with black = the image.
        let a = gradient(8, 8, 1);
        let z = Image::new(8, 8, [0; 3]);
        assert_eq!(
            calculate(&a, Some(&z), None, a.rect(), &CalcParams::default()),
            a
        );
    }
}

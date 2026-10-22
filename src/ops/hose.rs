//! UX-209: the Picture hose, a stamp brush: a stroke
//! lays small pictures (leaves, grass, flowers, fruit, coffee …) along its
//! path, each over what is there by its own transparency.
//!
//! The first stamp lands where the stroke starts; then
//! every pixel of the path the pointer traced is tried, and a stamp lands
//! where the straight distance from the last one reaches Spacing. Style
//! chooses the stamp: Constant (always the chosen one), Incremental (the
//! chosen one, then the next, round the set, anew each stroke), Random, or
//! Angular (by the stroke's direction; the first point lays none). Size
//! scales every stamp. The stamps of a stroke cover one another, and the
//! stroke is laid on the picture at Opacity.
//!
//! From Photoshop's Shape Dynamics: Size
//! jitter (each stamp up to that much smaller, at random) and Angle jitter
//! (each turned at random, up to that share of a half turn either way).

use crate::core::{Image, Mask};

include!("hose_sets.rs");

/// How each stamp is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Constant,
    Incremental,
    Random,
    Angular,
}

/// One stamp of a set: its colors and transparency.
pub struct Stamp {
    pub img: Image,
    pub alpha: Mask,
}

/// The stamps of the set `name`, in the set's order.
pub fn stamps(name: &str) -> Option<Vec<Stamp>> {
    let set = SETS.iter().find(|s| s.0 == name)?;
    set.1
        .iter()
        .map(|b| {
            let (img, alpha) = crate::formats::load_bytes_rgba(b, None).ok()?;
            let alpha = alpha.unwrap_or_else(|| Mask {
                w: img.w,
                h: img.h,
                data: vec![255; img.w * img.h],
            });
            Some(Stamp { img, alpha })
        })
        .collect()
}

/// Where a stamp lands: the rectangle's top left, its size, which stamp,
/// and how far it is turned (degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub left: i64,
    pub top: i64,
    pub w: usize,
    pub h: usize,
    pub index: usize,
    pub angle: f32,
}

/// The settings that place the stamps.
#[derive(Clone, Copy, Debug)]
pub struct Placing {
    pub style: Style,
    /// The stamp Constant and Incremental start from.
    pub first: usize,
    pub spacing: i64,
    /// Size, percent.
    pub scale: u32,
    /// Photoshop's Size jitter and Angle jitter, percent.
    pub size_jitter: u32,
    pub angle_jitter: u32,
}

/// rand(): the classic C library generator, from its first seed.
struct Rand(u32);

impl Rand {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(214_013).wrapping_add(2_531_011);
        (self.0 >> 16) & 0x7fff
    }

    fn unit(&mut self) -> f32 {
        self.next() as f32 / 32767.0
    }
}

/// A DDA line: every integer point from `a` toward `b`, `a` included,
/// `b` not.
fn line_dda(a: (i64, i64), b: (i64, i64), mut f: impl FnMut(i64, i64)) {
    let (mut x, mut y) = a;
    let (mut dx, mut dy) = (b.0 - a.0, b.1 - a.1);
    let (mut xadd, mut yadd) = (1, 1);
    if dx < 0 {
        dx = -dx;
        xadd = -1;
    }
    if dy < 0 {
        dy = -dy;
        yadd = -1;
    }
    if dx > dy {
        let mut err = 2 * dy - dx;
        for _ in 0..dx {
            f(x, y);
            if err > 0 {
                y += yadd;
                err += 2 * dy - 2 * dx;
            } else {
                err += 2 * dy;
            }
            x += xadd;
        }
    } else {
        let mut err = 2 * dx - dy;
        for _ in 0..dy {
            f(x, y);
            if err > 0 {
                x += xadd;
                err += 2 * dx - 2 * dy;
            } else {
                err += 2 * dx;
            }
            y += yadd;
        }
    }
}

/// Where the stamps of `strokes` (each the points the pointer traced)
/// land, for stamps of the sizes `sizes`.
pub fn place(strokes: &[Vec<(i64, i64)>], sizes: &[(usize, usize)], p: &Placing) -> Vec<Placed> {
    let n = sizes.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let mut rand = Rand(1);
    let mut shape = Rand(7);
    let s2 = p.spacing.max(1).pow(2);
    for stroke in strokes {
        let Some(&start) = stroke.first() else {
            continue;
        };
        let mut first = true;
        let mut last = start;
        let mut next = p.first.min(n - 1);
        let mut at = |x: i64, y: i64, out: &mut Vec<Placed>| {
            if !first && (x - last.0).pow(2) + (y - last.1).pow(2) < s2 {
                return;
            }
            let index = match p.style {
                Style::Constant => Some(p.first.min(n - 1)),
                Style::Incremental => {
                    let i = next;
                    next = (next + 1) % n;
                    Some(i)
                }
                Style::Random => Some(rand.next() as usize % n),
                Style::Angular if first => None,
                Style::Angular => {
                    let a = ((y - last.1) as f64)
                        .atan2((x - last.0) as f64)
                        .to_degrees()
                        + 180.0;
                    Some(((a * n as f64 / 360.0) as usize).min(n - 1))
                }
            };
            if let Some(i) = index {
                let (sw, sh) = sizes[i];
                let k = if p.size_jitter > 0 {
                    1.0 - p.size_jitter.min(100) as f32 / 100.0 * shape.unit()
                } else {
                    1.0
                };
                let w = ((sw as u64 * p.scale as u64 / 100) as f32 * k)
                    .round()
                    .max(1.0) as usize;
                let h = ((sh as u64 * p.scale as u64 / 100) as f32 * k)
                    .round()
                    .max(1.0) as usize;
                let angle = if p.angle_jitter > 0 {
                    (shape.unit() * 2.0 - 1.0) * 180.0 * p.angle_jitter.min(100) as f32 / 100.0
                } else {
                    0.0
                };
                out.push(Placed {
                    left: x - (w / 2) as i64,
                    top: y - (h / 2) as i64,
                    w,
                    h,
                    index: i,
                    angle,
                });
            }
            last = (x, y);
            first = false;
        };
        at(start.0, start.1, &mut out);
        for seg in stroke.windows(2) {
            line_dda(seg[0], seg[1], |x, y| at(x, y, &mut out));
        }
    }
    out
}

/// The stamps laid on a w x h stroke layer: premultiplied colors and their
/// cover (0..1), the stamps over one another in order.
fn stroke_layer(
    w: usize,
    h: usize,
    placed: &[Placed],
    stamps: &[Stamp],
) -> (Vec<[f32; 3]>, Vec<f32>) {
    let mut col = vec![[0f32; 3]; w * h];
    let mut cov = vec![0f32; w * h];
    for p in placed {
        let s = &stamps[p.index];
        let (sw, sh) = (s.img.w as f32, s.img.h as f32);
        let (cx, cy) = (
            p.left as f32 + p.w as f32 / 2.0,
            p.top as f32 + p.h as f32 / 2.0,
        );
        let (sin, cos) = p.angle.to_radians().sin_cos();
        // The turned rectangle's reach.
        let r = ((p.w * p.w + p.h * p.h) as f32).sqrt() / 2.0 + 1.0;
        let (x0, x1) = (
            (cx - r).floor().max(0.0) as usize,
            ((cx + r).ceil().max(0.0) as usize).min(w),
        );
        let (y0, y1) = (
            (cy - r).floor().max(0.0) as usize,
            ((cy + r).ceil().max(0.0) as usize).min(h),
        );
        // Premultiplied bilinear sample of the stamp at (u, v).
        let sample = |u: f32, v: f32| -> Option<([f32; 3], f32)> {
            if u < -0.5 || v < -0.5 || u > sw - 0.5 || v > sh - 0.5 {
                return None;
            }
            let (u, v) = (u.clamp(0.0, sw - 1.0), v.clamp(0.0, sh - 1.0));
            let (iu, iv) = (u.floor() as usize, v.floor() as usize);
            let (fu, fv) = (u - iu as f32, v - iv as f32);
            let (iu1, iv1) = ((iu + 1).min(s.img.w - 1), (iv + 1).min(s.img.h - 1));
            let mut c = [0f32; 3];
            let mut a = 0f32;
            for (x, y, wt) in [
                (iu, iv, (1.0 - fu) * (1.0 - fv)),
                (iu1, iv, fu * (1.0 - fv)),
                (iu, iv1, (1.0 - fu) * fv),
                (iu1, iv1, fu * fv),
            ] {
                let al = s.alpha.get(x, y) as f32 / 255.0 * wt;
                let px = s.img.get(x, y);
                for k in 0..3 {
                    c[k] += px[k] as f32 * al;
                }
                a += al;
            }
            Some((c, a))
        };
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                // Back into the stamp: turn back, then scale.
                let (rx, ry) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                let u = (rx + p.w as f32 / 2.0) * sw / p.w as f32 - 0.5;
                let v = (ry + p.h as f32 / 2.0) * sh / p.h as f32 - 0.5;
                if let Some((c, a)) = sample(u, v)
                    && a > 0.0
                {
                    let i = y * w + x;
                    for k in 0..3 {
                        col[i][k] = c[k] + col[i][k] * (1.0 - a);
                    }
                    cov[i] = a + cov[i] * (1.0 - a);
                }
            }
        }
    }
    (col, cov)
}

/// The stamps of `placed` laid on `src` at `opacity` (percent); and where
/// they cover, for a layer that gains coverage there.
pub fn render(src: &Image, placed: &[Placed], stamps: &[Stamp], opacity: u32) -> (Image, Mask) {
    let (col, cov) = stroke_layer(src.w, src.h, placed, stamps);
    let o = opacity.min(100) as f32 / 100.0;
    let mut out = src.clone();
    let mut cover = Mask::empty(src.w, src.h);
    for (i, p) in out.px.iter_mut().enumerate() {
        let a = cov[i] * o;
        if a <= 0.0 {
            continue;
        }
        for k in 0..3 {
            p[k] = (p[k] as f32 * (1.0 - a) + col[i][k] * o)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        cover.data[i] = (a * 255.0).round() as u8;
    }
    (out, cover)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn incremental(scale: u32) -> Placing {
        Placing {
            style: Style::Incremental,
            first: 0,
            spacing: 5,
            scale,
            size_jitter: 0,
            angle_jitter: 0,
        }
    }

    /// Worked example: three stamps (10 x 10, 12 x 8,
    /// 8 x 8), spacing 5, a drag from (0, 0) to (12, 0), then on to (20, 0).
    #[test]
    fn stamps_land_along_the_stroke() {
        let sizes = [(10, 10), (12, 8), (8, 8)];
        let rect = |p: &Placed| {
            (
                p.left,
                p.top,
                p.left + p.w as i64,
                p.top + p.h as i64,
                p.index,
            )
        };
        let one = place(&[vec![(0, 0), (12, 0)]], &sizes, &incremental(100));
        assert_eq!(
            one.iter().map(rect).collect::<Vec<_>>(),
            [(-5, -5, 5, 5, 0), (-1, -4, 11, 4, 1), (6, -4, 14, 4, 2)]
        );
        let two = place(&[vec![(0, 0), (12, 0), (20, 0)]], &sizes, &incremental(100));
        assert_eq!(rect(&two[3]), (10, -5, 20, 5, 0), "round the set again");
        let big = place(&[vec![(0, 0), (12, 0)]], &sizes, &incremental(150));
        assert_eq!(rect(&big[0]), (-7, -7, 8, 8, 0));
        assert_eq!(rect(&big[1]), (-4, -6, 14, 6, 1));
    }

    /// Angular: the direction from the last stamp picks it; the first
    /// point lays none.
    #[test]
    fn angular_picks_by_direction() {
        let sizes = [(4, 4); 8];
        let p = Placing {
            style: Style::Angular,
            spacing: 5,
            ..incremental(100)
        };
        for (to, want) in [
            ((5, 0), 4),
            ((0, 5), 6),
            ((-5, 0), 7),
            ((0, -5), 2),
            ((5, 5), 5),
            ((5, -1), 3),
        ] {
            // A click at (0, 0), then straight on past the point.
            let far = (to.0 * 2, to.1 * 2);
            let got = place(&[vec![(0, 0), far]], &sizes, &p);
            assert_eq!(got[0].index, want, "{to:?}");
        }
    }

    /// A stamp covers the picture by its own transparency, at the
    /// stroke's opacity; the shipped sets all load.
    #[test]
    fn stamps_cover_by_their_transparency() {
        let mut img = Image::new(4, 4, [255, 0, 0]);
        let mut alpha = Mask::empty(4, 4);
        alpha.data.fill(255);
        alpha.set(0, 0, 0);
        img.set(1, 1, [0, 0, 255]);
        let st = [Stamp { img, alpha }];
        let placed = [Placed {
            left: 2,
            top: 2,
            w: 4,
            h: 4,
            index: 0,
            angle: 0.0,
        }];
        let (out, cover) = render(&Image::new(8, 8, [0, 255, 0]), &placed, &st, 100);
        assert_eq!(out.get(2, 2), [0, 255, 0], "a clear corner");
        assert_eq!(out.get(4, 4), [255, 0, 0]);
        assert_eq!(out.get(3, 3), [0, 0, 255]);
        assert_eq!((cover.get(4, 4), cover.get(0, 0)), (255, 0));
        let (half, _) = render(&Image::new(8, 8, [0, 255, 0]), &placed, &st, 50);
        assert_eq!(half.get(4, 4), [128, 128, 0]);
        let total: usize = SETS.iter().map(|s| stamps(s.0).unwrap().len()).sum();
        assert_eq!(total, 106);
    }
}

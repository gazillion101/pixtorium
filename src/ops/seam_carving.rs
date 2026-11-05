//! Content-aware scale (UX-362): the picture made narrower or wider (or
//! shorter or taller) by taking out or adding seams, the paths of pixels,
//! one in each row, that carry the least detail, so that what matters keeps
//! its size while the plain background gives or grows. A selection can
//! protect what must not change.
//!
//! The seams are found once on the (flattened) picture and kept as a [`Plan`]
//! of where each new pixel comes from, so that the same plan can be applied
//! to every layer, its transparency and its mask, and they stay together.

use crate::core::{Image, Mask};

/// One step of a plan.
#[derive(Clone, Debug)]
enum Stage {
    /// Pixels re-picked along one axis: for each line (a row when `columns`,
    /// else a column), the new pixels as pairs of sources, averaged when they
    /// differ (a seam grown by one pixel).
    Seams {
        columns: bool,
        lines: Vec<Vec<(u32, u32)>>,
    },
    /// Plain scaling to a size.
    Resize(usize, usize),
}

/// How to turn a picture into the new one.
#[derive(Clone, Debug)]
pub struct Plan {
    stages: Vec<Stage>,
    size: (usize, usize),
}

impl Plan {
    /// The size of what it makes.
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    /// The new picture from `img` (of the size the plan was made for).
    pub fn apply(&self, img: &Image) -> Image {
        let mut cur = img.clone();
        for s in &self.stages {
            cur = match s {
                Stage::Resize(w, h) => crate::ops::transform::resize(&cur, *w, *h),
                Stage::Seams { columns, lines } => pick(&cur, *columns, lines),
            };
        }
        cur
    }

    /// The same for a coverage or mask plane.
    pub fn apply_mask(&self, m: &Mask) -> Mask {
        let img = Image {
            w: m.w,
            h: m.h,
            px: m.data.iter().map(|&v| [v, v, v]).collect(),
        };
        let out = self.apply(&img);
        Mask {
            w: out.w,
            h: out.h,
            data: out.px.iter().map(|p| p[0]).collect(),
        }
    }
}

fn avg(a: [u8; 3], b: [u8; 3]) -> [u8; 3] {
    std::array::from_fn(|i| (a[i] as u16 + b[i] as u16).div_ceil(2) as u8)
}

fn pick(img: &Image, columns: bool, lines: &[Vec<(u32, u32)>]) -> Image {
    let (w, h) = (img.w, img.h);
    if columns {
        let nw = lines.first().map_or(w, Vec::len);
        let mut out = Image::new(nw, h, [0; 3]);
        for (y, line) in lines.iter().enumerate().take(h) {
            for (x, &(a, b)) in line.iter().enumerate() {
                let (a, b) = (img.get(a as usize, y), img.get(b as usize, y));
                out.set(x, y, avg(a, b));
            }
        }
        out
    } else {
        let nh = lines.first().map_or(h, Vec::len);
        let mut out = Image::new(w, nh, [0; 3]);
        for (x, line) in lines.iter().enumerate().take(w) {
            for (y, &(a, b)) in line.iter().enumerate() {
                let (a, b) = (img.get(x, a as usize), img.get(x, b as usize));
                out.set(x, y, avg(a, b));
            }
        }
        out
    }
}

/// A picture's lightness plane and what is protected, row by row.
struct Planes {
    w: usize,
    h: usize,
    lum: Vec<f32>,
    prot: Vec<bool>,
}

fn transposed<T: Copy>(p: &[T], w: usize, h: usize) -> Vec<T> {
    let mut out = Vec::with_capacity(p.len());
    for x in 0..w {
        for y in 0..h {
            out.push(p[y * w + x]);
        }
    }
    out
}

/// How much detail is at each pixel: the change of lightness around it.
fn energy(p: &Planes) -> Vec<f32> {
    let (w, h) = (p.w, p.h);
    let at = |x: i64, y: i64| {
        p.lum[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    let mut e = Vec::with_capacity(w * h);
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let v = (at(x + 1, y) - at(x - 1, y)).abs() + (at(x, y + 1) - at(x, y - 1)).abs();
            e.push(
                v + if p.prot[y as usize * w + x as usize] {
                    1.0e5
                } else {
                    0.0
                },
            );
        }
    }
    e
}

/// The cheapest vertical seam: the column of each row.
fn seam(e: &[f32], w: usize, h: usize) -> Vec<usize> {
    let mut cost = e.to_vec();
    for y in 1..h {
        for x in 0..w {
            let up = |dx: i64| {
                let xx = x as i64 + dx;
                if xx < 0 || xx >= w as i64 {
                    f32::INFINITY
                } else {
                    cost[(y - 1) * w + xx as usize]
                }
            };
            cost[y * w + x] += up(-1).min(up(0)).min(up(1));
        }
    }
    let last = &cost[(h - 1) * w..];
    let mut x = (0..w)
        .min_by(|&a, &b| last[a].total_cmp(&last[b]))
        .unwrap_or(0);
    let mut path = vec![0usize; h];
    path[h - 1] = x;
    for y in (0..h - 1).rev() {
        let best = [x.wrapping_sub(1), x, x + 1]
            .into_iter()
            .filter(|&c| c < w)
            .min_by(|&a, &b| cost[y * w + a].total_cmp(&cost[y * w + b]))
            .unwrap_or(x);
        path[y] = best;
        x = best;
    }
    path
}

/// The stage that changes the width of `p` by `k` seams (negative: taken
/// out, positive: grown), and the planes after it.
fn seams_stage(p: &Planes, k: i64) -> (Stage, Planes) {
    let (w, h) = (p.w, p.h);
    let n = k.unsigned_abs() as usize;
    // Take out `n` seams, keeping each remaining pixel's column in the picture as it was given.
    let mut cur = Planes {
        w,
        h,
        lum: p.lum.clone(),
        prot: p.prot.clone(),
    };
    let mut origin: Vec<Vec<u32>> = (0..h).map(|_| (0..w as u32).collect()).collect();
    let mut taken: Vec<Vec<u32>> = vec![Vec::new(); h];
    for _ in 0..n.min(w.saturating_sub(1)) {
        let e = energy(&cur);
        let s = seam(&e, cur.w, cur.h);
        let nw = cur.w - 1;
        let mut lum = Vec::with_capacity(nw * h);
        let mut prot = Vec::with_capacity(nw * h);
        for y in 0..h {
            let row = y * cur.w;
            taken[y].push(origin[y].remove(s[y]));
            for x in 0..cur.w {
                if x != s[y] {
                    lum.push(cur.lum[row + x]);
                    prot.push(cur.prot[row + x]);
                }
            }
        }
        cur = Planes {
            w: nw,
            h,
            lum,
            prot,
        };
    }
    if k < 0 {
        let lines: Vec<Vec<(u32, u32)>> = origin
            .iter()
            .map(|r| r.iter().map(|&x| (x, x)).collect())
            .collect();
        return (
            Stage::Seams {
                columns: true,
                lines: lines.clone(),
            },
            after(p, &lines),
        );
    }
    // Grow: each taken seam's pixel gets a neighbor between it and the next.
    let lines: Vec<Vec<(u32, u32)>> = (0..h)
        .map(|y| {
            let mut line = Vec::with_capacity(w + taken[y].len());
            let mut t = taken[y].clone();
            t.sort_unstable();
            for x in 0..w as u32 {
                line.push((x, x));
                if t.binary_search(&x).is_ok() {
                    line.push((x, (x + 1).min(w as u32 - 1)));
                }
            }
            line
        })
        .collect();
    (
        Stage::Seams {
            columns: true,
            lines: lines.clone(),
        },
        after(p, &lines),
    )
}

/// The planes after re-picking `lines` (rows of pairs of source columns).
fn after(p: &Planes, lines: &[Vec<(u32, u32)>]) -> Planes {
    let nw = lines.first().map_or(p.w, Vec::len);
    let mut lum = Vec::with_capacity(nw * p.h);
    let mut prot = Vec::with_capacity(nw * p.h);
    for (y, line) in lines.iter().enumerate() {
        for &(a, b) in line {
            let (ia, ib) = (y * p.w + a as usize, y * p.w + b as usize);
            lum.push((p.lum[ia] + p.lum[ib]) / 2.0);
            prot.push(p.prot[ia] || p.prot[ib]);
        }
    }
    Planes {
        w: nw,
        h: p.h,
        lum,
        prot,
    }
}

/// A plan to make `img` (with `protect`, a mask whose set part must not
/// change) `new_w` by `new_h`. `amount` (0..100) is the share of the change
/// made by seams; the rest is plain scaling at the end.
pub fn plan(img: &Image, protect: Option<&Mask>, new_w: usize, new_h: usize, amount: u32) -> Plan {
    let (new_w, new_h) = (new_w.max(1), new_h.max(1));
    let share = amount.min(100) as f64 / 100.0;
    let lum: Vec<f32> = img
        .px
        .iter()
        .map(|c| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32)
        .collect();
    let prot: Vec<bool> = match protect.filter(|m| (m.w, m.h) == (img.w, img.h)) {
        Some(m) => m.data.iter().map(|&v| v >= 128).collect(),
        None => vec![false; img.w * img.h],
    };
    let mut cur = Planes {
        w: img.w,
        h: img.h,
        lum,
        prot,
    };
    let mut stages = Vec::new();
    // Width.
    let dw = ((new_w as i64 - cur.w as i64) as f64 * share).round() as i64;
    if dw != 0 && cur.w > 1 {
        let (s, next) = seams_stage(&cur, dw);
        stages.push(s);
        cur = next;
    }
    // Height: the same on the turned planes.
    let dh = ((new_h as i64 - cur.h as i64) as f64 * share).round() as i64;
    if dh != 0 && cur.h > 1 {
        let t = Planes {
            w: cur.h,
            h: cur.w,
            lum: transposed(&cur.lum, cur.w, cur.h),
            prot: transposed(&cur.prot, cur.w, cur.h),
        };
        let (s, next) = seams_stage(&t, dh);
        let Stage::Seams { lines, .. } = s else {
            unreachable!()
        };
        stages.push(Stage::Seams {
            columns: false,
            lines,
        });
        cur = Planes {
            w: next.h,
            h: next.w,
            lum: transposed(&next.lum, next.w, next.h),
            prot: transposed(&next.prot, next.w, next.h),
        };
    }
    if (cur.w, cur.h) != (new_w, new_h) {
        stages.push(Stage::Resize(new_w, new_h));
    }
    Plan {
        stages,
        size: (new_w, new_h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat gray picture with a textured bar (the thing that matters) at
    /// columns `bar`; the texture is a checker, so it is full of edges.
    fn scene(w: usize, h: usize, bar: std::ops::Range<usize>) -> Image {
        let mut img = Image::new(w, h, [120, 120, 120]);
        for y in 0..h {
            for x in bar.clone() {
                let v = if (x + y) % 2 == 0 { 250 } else { 10 };
                img.set(x, y, [v, 40, 40]);
            }
        }
        img
    }

    /// Columns where the bar's red checker is.
    fn bar_width(img: &Image) -> usize {
        (0..img.w)
            .filter(|&x| (0..img.h).any(|y| img.get(x, y)[1] < 80))
            .count()
    }

    /// Making it narrower takes the flat background and keeps the bar: a
    /// plain scale would shrink the bar too.
    #[test]
    fn a_narrower_picture_keeps_what_has_detail() {
        let img = scene(100, 40, 40..60);
        let p = plan(&img, None, 70, 40, 100);
        assert_eq!(p.size(), (70, 40));
        let out = p.apply(&img);
        assert_eq!((out.w, out.h), (70, 40));
        assert!(
            bar_width(&out) >= 19,
            "the bar keeps its width: {}",
            bar_width(&out)
        );
        let plain = plan(&img, None, 70, 40, 0).apply(&img);
        assert!(
            bar_width(&plain) <= 15 || bar_width(&plain) < bar_width(&out),
            "plain scaling shrinks it: {}",
            bar_width(&plain)
        );
    }

    /// Making it wider grows the background, not the bar.
    #[test]
    fn a_wider_picture_grows_the_plain_part() {
        let img = scene(100, 40, 40..60);
        let out = plan(&img, None, 140, 40, 100).apply(&img);
        assert_eq!((out.w, out.h), (140, 40));
        assert!(bar_width(&out) <= 22, "{}", bar_width(&out));
    }

    /// The height works the same way, on rows.
    #[test]
    fn the_height_is_changed_too() {
        let mut img = Image::new(40, 100, [120; 3]);
        for y in 40..60 {
            for x in 0..40 {
                img.set(
                    x,
                    y,
                    if (x + y) % 2 == 0 {
                        [250, 40, 40]
                    } else {
                        [10, 40, 40]
                    },
                );
            }
        }
        let out = plan(&img, None, 40, 70, 100).apply(&img);
        assert_eq!((out.w, out.h), (40, 70));
        let rows = (0..out.h)
            .filter(|&y| (0..out.w).any(|x| out.get(x, y)[1] < 80))
            .count();
        assert!(rows >= 19, "{rows}");
        // And both at once.
        let both = plan(&img, None, 30, 120, 100).apply(&img);
        assert_eq!((both.w, both.h), (30, 120));
    }

    /// A protected part keeps its size even where it is as plain as the
    /// rest.
    #[test]
    fn a_protected_part_is_kept() {
        let mut img = Image::new(100, 30, [120; 3]);
        // A plain red block at 20..40, with a plain blue one at 60..80.
        for y in 0..30 {
            for x in 20..40 {
                img.set(x, y, [200, 30, 30]);
            }
            for x in 60..80 {
                img.set(x, y, [30, 30, 200]);
            }
        }
        let mut m = Mask::empty(100, 30);
        for y in 0..30 {
            for x in 18..42 {
                m.data[y * 100 + x] = 255;
            }
        }
        let out = plan(&img, Some(&m), 70, 30, 100).apply(&img);
        let red = (0..out.w)
            .filter(|&x| out.get(x, 15)[0] > 180 && out.get(x, 15)[2] < 60)
            .count();
        assert!(red >= 19, "the protected red block keeps its width: {red}");
    }

    /// The share of seams: none is plain scaling.
    #[test]
    fn no_amount_is_plain_scaling() {
        let img = scene(60, 30, 20..30);
        let out = plan(&img, None, 45, 30, 0).apply(&img);
        assert_eq!(out, crate::ops::transform::resize(&img, 45, 30));
        // Half and half lands on the size asked for.
        assert_eq!(plan(&img, None, 45, 30, 50).apply(&img).w, 45);
    }

    /// One plan applies to a mask the same way as to the picture: what is
    /// marked stays on the same pixels.
    #[test]
    fn a_plan_moves_a_mask_with_its_picture() {
        let img = scene(100, 20, 40..60);
        let mut mask = Mask::empty(100, 20);
        for y in 0..20 {
            for x in 40..60 {
                mask.data[y * 100 + x] = 255;
            }
        }
        let p = plan(&img, None, 70, 20, 100);
        let (out, m) = (p.apply(&img), p.apply_mask(&mask));
        assert_eq!((m.w, m.h), (out.w, out.h));
        for y in 0..out.h {
            for x in 0..out.w {
                let in_bar = out.get(x, y)[1] < 80;
                let marked = m.data[y * m.w + x] > 128;
                assert_eq!(in_bar, marked, "({x},{y})");
            }
        }
    }

    /// Tiny pictures and same-size requests do not break it.
    #[test]
    fn small_and_unchanged_sizes_work() {
        let img = scene(3, 2, 1..2);
        assert_eq!(plan(&img, None, 3, 2, 100).apply(&img), img);
        let out = plan(&img, None, 1, 1, 100).apply(&img);
        assert_eq!((out.w, out.h), (1, 1));
        let big = plan(&img, None, 6, 4, 100).apply(&img);
        assert_eq!((big.w, big.h), (6, 4));
    }
    /// On a document of several layers every layer, its coverage and its
    /// mask get the same seams, and a selection protects through the
    /// document's own path (the engine's apply).
    #[test]
    fn all_layers_get_the_same_seams() {
        use crate::engine::{Document, catalog};
        use serde_json::{Map, Value, json};
        let base = scene(100, 40, 40..60);
        let mut doc = Document::new(base.clone(), None);
        // A second layer: the same bar, opaque only where the bar is, with a
        // mask over the same columns.
        doc.stack.new_layer();
        if let crate::engine::layers::Content::Pixels { img, alpha } =
            &mut doc.stack.layers[1].content
        {
            *img = base.clone();
            for y in 0..40 {
                for x in 40..60 {
                    alpha.data[y * 100 + x] = 255;
                }
            }
        }
        let mut mask = Mask::full(100, 40);
        for y in 0..40 {
            for x in 0..40 {
                mask.data[y * 100 + x] = 0;
            }
        }
        doc.stack.layers[1].mask = Some(mask);
        let op = catalog::find("content_aware_scale").unwrap();
        let params: Map<String, Value> = json!({"width": 70}).as_object().unwrap().clone();
        doc.apply(
            "content_aware_scale",
            &params,
            &catalog::Images::new(),
            Default::default(),
        )
        .unwrap();
        let _ = op;
        assert_eq!((doc.stack.w, doc.stack.h), (70, 40));
        let top = &doc.stack.layers[1];
        let crate::engine::layers::Content::Pixels { img, alpha } = &top.content else {
            panic!()
        };
        assert_eq!((img.w, alpha.w, top.mask.as_ref().unwrap().w), (70, 70, 70));
        // The coverage is still exactly where the layer's bar is.
        for y in [0, 20, 39] {
            for x in 0..70 {
                let in_bar = img.get(x, y)[1] < 80;
                assert_eq!(in_bar, alpha.data[y * 70 + x] > 128, "({x},{y})");
            }
        }
        // And the mask's edge moved with the picture: the mask is zero left of
        // the bar and full from where the bar starts.
        let m = top.mask.as_ref().unwrap();
        let first_bar = (0..70).find(|&x| img.get(x, 20)[1] < 80).unwrap();
        assert!(m.data[20 * 70 + first_bar.saturating_sub(3)] < 128 || first_bar < 3);
        assert!(m.data[20 * 70 + first_bar + 3] > 128);
    }

    /// An agent runs it through the tools, with a selection protecting a part.
    #[test]
    fn a_selection_protects_through_the_document() {
        use crate::engine::{Combine, Document, catalog};
        use serde_json::{Map, Value, json};
        let mut img = Image::new(100, 30, [120; 3]);
        for y in 0..30 {
            for x in 20..40 {
                img.set(x, y, [200, 30, 30]);
            }
        }
        let mut doc = Document::new(img, None);
        let block = doc.select_rect(crate::core::Rect {
            x: 18,
            y: 0,
            w: 24,
            h: 30,
        });
        doc.select(block, Combine::Replace, 0, "Select");
        let params: Map<String, Value> = json!({"width": 70}).as_object().unwrap().clone();
        doc.apply(
            "content_aware_scale",
            &params,
            &catalog::Images::new(),
            Default::default(),
        )
        .unwrap();
        let out = doc.stack.flattened();
        let red = (0..out.w)
            .filter(|&x| out.get(x, 15)[0] > 180 && out.get(x, 15)[2] < 60)
            .count();
        assert!(red >= 19, "{red}");
        // With protection off the plain red block is carved like the rest.
        let mut img = Image::new(100, 30, [120; 3]);
        for y in 0..30 {
            for x in 20..40 {
                img.set(x, y, [200, 30, 30]);
            }
        }
        let mut doc = Document::new(img, None);
        let block = doc.select_rect(crate::core::Rect {
            x: 18,
            y: 0,
            w: 24,
            h: 30,
        });
        doc.select(block, Combine::Replace, 0, "Select");
        let off: Map<String, Value> = json!({"width": 70, "protect": false})
            .as_object()
            .unwrap()
            .clone();
        doc.apply(
            "content_aware_scale",
            &off,
            &catalog::Images::new(),
            Default::default(),
        )
        .unwrap();
        let out = doc.stack.flattened();
        let red = (0..out.w)
            .filter(|&x| out.get(x, 15)[0] > 180 && out.get(x, 15)[2] < 60)
            .count();
        assert!(red < 19, "unprotected, the plain block gives: {red}");
    }
}

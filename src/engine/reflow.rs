//! Resize a design for another target (#618, UX-391): the same design on a
//! canvas of another size and proportions. A layer that fills the canvas
//! (a background) is scaled to cover it and kept where the picture is
//! positioned, the middle to start; every other layer keeps its shape (one
//! scale for all, the smaller of the two that fit) and its place in
//! proportion, kept inside the canvas; text stays text, its size scaled.
//! Layer styles and adjustment settings are not scaled, and the layers'
//! extra light (HDR) is not carried.

use crate::core::{Image, Mask, Rect};
use crate::engine::layers::{Content, Layer, Stack};

fn gray(m: &Mask) -> Image {
    Image {
        w: m.w,
        h: m.h,
        px: m.data.iter().map(|&v| [v, v, v]).collect(),
    }
}

fn mask_of(i: &Image) -> Mask {
    Mask {
        w: i.w,
        h: i.h,
        data: i.px.iter().map(|p| p[0]).collect(),
    }
}

/// How one layer's pixels move: covering the canvas (kept where `at` says),
/// or a box of them placed at `at` after a scale of `k`.
#[derive(Clone, Copy)]
enum Move {
    /// The background: scaled to cover the canvas, the window on it chosen
    /// by `at` (0..1 across and down; (0.5, 0.5) is the middle).
    Cover { at: (f64, f64) },
    Box {
        from: Rect,
        k: f64,
        at: (usize, usize),
    },
}

/// `img` (and its coverage) on a canvas of `(tw, th)`.
fn moved(img: &Image, alpha: &Mask, how: Move, (tw, th): (usize, usize)) -> (Image, Mask) {
    let (w, h) = (img.w, img.h);
    let a = gray(alpha);
    match how {
        Move::Cover { at } => {
            let s = (tw as f64 / w as f64).max(th as f64 / h as f64);
            let (nw, nh) = (
                ((w as f64 * s).ceil() as usize).max(tw),
                ((h as f64 * s).ceil() as usize).max(th),
            );
            let x = ((nw - tw) as f64 * at.0.clamp(0.0, 1.0)).round() as usize;
            let y = ((nh - th) as f64 * at.1.clamp(0.0, 1.0)).round() as usize;
            let at = Rect {
                x: x.min(nw - tw),
                y: y.min(nh - th),
                w: tw,
                h: th,
            };
            let big = crate::ops::transform::resize(img, nw, nh).crop(at);
            let ba = crate::ops::transform::resize(&a, nw, nh).crop(at);
            (big, mask_of(&ba))
        }
        Move::Box { from, k, at } => {
            let nw = ((from.w as f64 * k).round() as usize).clamp(1, tw);
            let nh = ((from.h as f64 * k).round() as usize).clamp(1, th);
            let small = crate::ops::transform::resize(&img.crop(from), nw, nh);
            let small_a = crate::ops::transform::resize(&a.crop(from), nw, nh);
            let mut out = Image::new(tw, th, [0; 3]);
            let mut out_a = Mask::empty(tw, th);
            let (ox, oy) = (at.0.min(tw - nw), at.1.min(th - nh));
            for y in 0..nh {
                for x in 0..nw {
                    out.set(ox + x, oy + y, small.get(x, y));
                    out_a.data[(oy + y) * tw + ox + x] = small_a.get(x, y)[0];
                }
            }
            (out, out_a)
        }
    }
}

/// The box of `alpha` that is not (nearly) clear.
fn covered(alpha: &Mask) -> Option<Rect> {
    let (w, h) = (alpha.w, alpha.h);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if alpha.data[y * w + x] > 8 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    (x1 > x0 && y1 > y0).then_some(Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

/// Where the box `from` of a canvas `(w, h)` goes on `(tw, th)` after a scale
/// of `k`: its center in proportion, kept inside.
fn place(from: Rect, k: f64, (w, h): (usize, usize), (tw, th): (usize, usize)) -> (usize, usize) {
    let (nw, nh) = (from.w as f64 * k, from.h as f64 * k);
    let cx = (from.x as f64 + from.w as f64 / 2.0) * tw as f64 / w as f64;
    let cy = (from.y as f64 + from.h as f64 / 2.0) * th as f64 / h as f64;
    let x = (cx - nw / 2.0).clamp(0.0, (tw as f64 - nw).max(0.0));
    let y = (cy - nh / 2.0).clamp(0.0, (th as f64 - nh).max(0.0));
    (x.round() as usize, y.round() as usize)
}

/// The design on a canvas of `target`; the background is kept at `at`
/// (0..1 across and down, the window's place on the cover-scaled picture;
/// (0.5, 0.5) is the middle).
pub fn reflow(stack: &Stack, target: (usize, usize), at: (f64, f64)) -> Stack {
    let (w, h) = (stack.w, stack.h);
    let (tw, th) = target;
    let k = (tw as f64 / w as f64).min(th as f64 / h as f64);
    let mut layers = Vec::new();
    for l in &stack.layers {
        let mut d = l.clone().into_data();
        d.deep = None;
        d.light = None;
        // How this layer's pixels move; its mask moves the same way.
        let mut how = Move::Cover { at };
        if let Some(text) = &mut d.text {
            let (x, y, bw, bh) = crate::text::bounds(text);
            text.size = (text.size as f64 * k) as f32;
            let (nw, nh, _) = {
                let (_, _, a, b) = crate::text::bounds(text);
                (a, b, 0)
            };
            // Words wider than the canvas are made smaller to fit it.
            if nw as f64 > tw as f64 * 0.94 {
                text.size = (text.size as f64 * tw as f64 * 0.94 / nw as f64) as f32;
            }
            let (_, _, nw, nh2) = crate::text::bounds(text);
            let _ = nh;
            let from = Rect {
                x: x.max(0) as usize,
                y: y.max(0) as usize,
                w: bw.max(1) as usize,
                h: bh.max(1) as usize,
            };
            let cx = (from.x as f64 + from.w as f64 / 2.0) * tw as f64 / w as f64;
            let cy = (from.y as f64 + from.h as f64 / 2.0) * th as f64 / h as f64;
            text.x = (cx - nw as f64 / 2.0)
                .clamp(0.0, (tw as f64 - nw as f64).max(0.0))
                .round() as i32;
            text.y = (cy - nh2 as f64 / 2.0)
                .clamp(0.0, (th as f64 - nh2 as f64).max(0.0))
                .round() as i32;
            let (img, alpha) = crate::text::render(text, tw, th);
            d.content = Content::Pixels { img, alpha };
        } else if let Content::Pixels { img, alpha } = &d.content {
            how = match covered(alpha) {
                // A layer that fills the canvas is a background.
                Some(r) if r.w * 10 >= w * 9 && r.h * 10 >= h * 9 => Move::Cover { at },
                Some(r) => Move::Box {
                    from: r,
                    k,
                    at: place(r, k, (w, h), target),
                },
                None => Move::Box {
                    from: Rect {
                        x: 0,
                        y: 0,
                        w: 1,
                        h: 1,
                    },
                    k: 0.0,
                    at: (0, 0),
                },
            };
            let (i2, a2) = if matches!(how, Move::Box { k, .. } if k == 0.0) {
                (Image::new(tw, th, [0; 3]), Mask::empty(tw, th))
            } else {
                moved(img, alpha, how, target)
            };
            d.content = Content::Pixels { img: i2, alpha: a2 };
        }
        if let Some(m) = &d.mask {
            let blank = Image::new(m.w, m.h, [0; 3]);
            let (_, m2) = moved(&blank, m, how, target);
            d.mask = Some(m2);
        }
        layers.push(Layer::from(d));
    }
    let mut out = Stack::from_layers(tw, th, layers, stack.active);
    out.metadata = stack.metadata.clone();
    out.profile = stack.profile.clone();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pix(l: &Layer) -> Option<(&Image, &Mask)> {
        match &l.content {
            Content::Pixels { img, alpha } => Some((img, alpha)),
            _ => None,
        }
    }
    use crate::engine::layouts::{Brand, LAYOUTS, compose};

    /// UX-391: a banner made into a story keeps its background covering the
    /// canvas, its words as text layers inside it, and its logo's shape and
    /// proportional place.
    #[test]
    fn a_banner_becomes_a_story() {
        let logo = Image::new(100, 60, [0, 200, 0]);
        let banner = compose(0, &Brand::default(), Some(&logo));
        assert_eq!((banner.w, banner.h), (LAYOUTS[0].1, LAYOUTS[0].2));
        let story = reflow(&banner, (1080, 1920), (0.5, 0.5));
        assert_eq!((story.w, story.h), (1080, 1920));
        assert_eq!(story.layers.len(), banner.layers.len());
        // The background (the main color) still covers every pixel.
        let (rgb, alpha) = pix(&story.layers[0]).unwrap();
        assert!(alpha.data.iter().all(|&a| a == 255));
        assert_eq!(rgb.get(5, 5), Brand::default().accent);
        // The words are still text, all inside the canvas.
        let mut texts = 0;
        for l in story.layers.iter().filter(|l| l.text.is_some()) {
            texts += 1;
            let (_, a) = pix(l).unwrap();
            let r = covered(a).expect("the words are drawn");
            assert!(r.x + r.w <= 1080 && r.y + r.h <= 1920, "{r:?}");
        }
        assert_eq!(texts, 3);
        // The logo: same shape (a 100 x 60 block at the scale 0.9), its
        // center in proportion.
        let logo_layer = story.layers.last().unwrap();
        let (_, a) = pix(logo_layer).unwrap();
        let r = covered(a).unwrap();
        let k = 1080.0 / 1200.0;
        assert!((r.w as f64 - 100.0 * k).abs() < 3.0, "{r:?}");
        assert!((r.h as f64 - 60.0 * k).abs() < 3.0, "{r:?}");
        // Its center keeps its proportional place: 100/1200 across and
        // 80/628 down.
        let (cx, cy) = (r.x as f64 + r.w as f64 / 2.0, r.y as f64 + r.h as f64 / 2.0);
        assert!((cx - 100.0 * 0.9).abs() < 3.0, "{r:?}");
        assert!((cy - 80.0 / 628.0 * 1920.0).abs() < 3.0, "{r:?}");
        // And to a wide shape: the words shrink to fit.
        let wide = reflow(
            &compose(2, &Brand::default(), None),
            (1200, 628),
            (0.5, 0.5),
        );
        for l in wide.layers.iter().filter(|l| l.text.is_some()) {
            let (_, a) = pix(l).unwrap();
            let r = covered(a).unwrap();
            assert!(r.x + r.w <= 1200 && r.y + r.h <= 628, "{r:?}");
        }
    }

    /// UX-391: where the picture is placed decides which part of it the new
    /// canvas keeps: the middle to start.
    #[test]
    fn the_picture_is_kept_where_it_is_placed() {
        // A tall picture, red over blue, on a wide canvas: the canvas keeps
        // a band of it.
        let (w, h) = (200, 400);
        let mut img = Image::new(w, h, [200, 30, 30]);
        for y in 200..h {
            for x in 0..w {
                img.set(x, y, [30, 60, 200]);
            }
        }
        let picture = Stack::new(img);
        let band = |at: (f64, f64)| -> Image {
            let out = reflow(&picture, (200, 100), at);
            pix(&out.layers[0]).unwrap().0.clone()
        };
        let red = |q: &Image| q.px.iter().all(|p| p[0] > 150);
        let blue = |q: &Image| q.px.iter().all(|p| p[2] > 150);
        assert!(red(&band((0.5, 0.0))), "the top is kept at 0");
        assert!(blue(&band((0.5, 1.0))), "the bottom is kept at 1");
        let middle = band((0.5, 0.5));
        assert!(
            middle.px.iter().any(|p| p[0] > 150) && middle.px.iter().any(|p| p[2] > 150),
            "both bands meet in the middle"
        );
        // The other layers do not move with the picture: the composition
        // keeps its proportional place.
        let logo = Image::new(100, 60, [0, 200, 0]);
        let banner = compose(0, &Brand::default(), Some(&logo));
        let logo_at = |at: (f64, f64)| {
            let out = reflow(&banner, (1080, 1920), at);
            let (_, a) = pix(out.layers.last().unwrap()).unwrap();
            covered(a).unwrap()
        };
        assert_eq!(logo_at((0.0, 0.0)), logo_at((1.0, 1.0)));
    }
}

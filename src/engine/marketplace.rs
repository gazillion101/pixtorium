//! #631, #642: a picture checked against a store's main-image rules (a pure
//! white background, a smallest size, the product filling the frame), and
//! made right: the product trimmed, scaled to fill the asked share, centered
//! on white in a square.
//!
//! The rules are each store's published guidance as of 2026-11 and change;
//! the dialog says so. A check says what is measured, never that the store
//! will accept the picture.

use crate::core::{Image, Rect};
use crate::engine::layers::Stack;
use crate::i18n::{n_, tr_args};

/// One store's rules.
pub struct Rules {
    pub name: &'static str,
    /// The longest side must be at least this many pixels.
    pub min_side: usize,
    /// The product's frame covers at least this percent of the picture's
    /// longer side (0: no rule).
    pub fill: u8,
    /// The background must be pure white (RGB 255, 255, 255).
    pub white: bool,
    /// The side of the square a fix makes.
    pub target: usize,
}

pub const STORES: [Rules; 4] = [
    Rules {
        name: n_("Amazon main image"),
        min_side: 1000,
        fill: 85,
        white: true,
        target: 2000,
    },
    Rules {
        name: n_("eBay"),
        min_side: 500,
        fill: 0,
        white: false,
        target: 1600,
    },
    Rules {
        name: n_("Etsy"),
        min_side: 2000,
        fill: 0,
        white: false,
        target: 3000,
    },
    Rules {
        name: n_("Shopify"),
        min_side: 800,
        fill: 0,
        white: false,
        target: 2048,
    },
];

/// One thing measured.
pub struct Finding {
    pub what: &'static str,
    pub ok: bool,
    pub said: String,
}

/// The measures of a picture: how much of its edge is exactly white and how
/// much nearly, and the product's frame.
pub struct Measure {
    pub exact: f64,
    pub near: f64,
    pub frame: Option<Rect>,
}

fn is_white(p: [u8; 3]) -> bool {
    p == [255, 255, 255]
}

fn is_near_white(p: [u8; 3]) -> bool {
    p.iter().all(|&v| v >= 245)
}

/// The edge ring (2 percent of the shorter side, at least 1 pixel) and the
/// product's frame: what is neither clear nor nearly white.
pub fn measure(rgb: &Image, alpha: &crate::core::Mask) -> Measure {
    let (w, h) = (rgb.w, rgb.h);
    let ring = (w.min(h) / 50).max(1);
    let (mut exact, mut near, mut total) = (0usize, 0usize, 0usize);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            let a = alpha.data[y * w + x];
            let p = rgb.get(x, y);
            let white = a == 255 && is_white(p);
            let nearly = a == 255 && is_near_white(p);
            if x < ring || y < ring || x + ring >= w || y + ring >= h {
                total += 1;
                exact += white as usize;
                near += (nearly && !white) as usize;
            }
            if a > 8 && !nearly {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    let total = total.max(1) as f64;
    Measure {
        exact: exact as f64 / total,
        near: near as f64 / total,
        frame: (x1 > x0 && y1 > y0).then(|| Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }),
    }
}

/// The picture against a store's rules, one finding for each rule.
pub fn check(stack: &Stack, rules: &Rules) -> Vec<Finding> {
    let (rgb, alpha) = stack.in_srgb().composite_rgba(None);
    let m = measure(&rgb, &alpha);
    let mut out = Vec::new();
    let longest = rgb.w.max(rgb.h);
    out.push(Finding {
        what: n_("Size"),
        ok: longest >= rules.min_side,
        said: tr_args(
            "{w} × {h} px; the longest side should be at least {min}",
            &[
                ("w", &rgb.w.to_string()),
                ("h", &rgb.h.to_string()),
                ("min", &rules.min_side.to_string()),
            ],
        ),
    });
    if rules.white {
        let pct = (m.exact * 1000.0).floor() / 10.0;
        let ok = m.exact >= 0.995;
        let pct = pct.to_string();
        let said = if ok {
            tr_args("{pct}% of the edge is pure white", &[("pct", &pct)])
        } else if m.near > 0.0 {
            tr_args(
                "only {pct}% of the edge is pure white (255, 255, 255); {near}% is nearly white, which a store may suppress",
                &[("pct", &pct), ("near", &format!("{:.1}", m.near * 100.0))],
            )
        } else {
            tr_args(
                "only {pct}% of the edge is pure white (255, 255, 255)",
                &[("pct", &pct)],
            )
        };
        out.push(Finding {
            what: n_("White background"),
            ok,
            said,
        });
    }
    if rules.fill > 0 {
        let (ok, said) = match m.frame {
            None => (
                false,
                tr_args("no product found (the picture is all white or clear)", &[]),
            ),
            Some(f) => {
                let share = (f.w as f64 / rgb.w as f64).max(f.h as f64 / rgb.h as f64) * 100.0;
                (
                    share >= rules.fill as f64,
                    tr_args(
                        "the product fills {share}% of the frame; at least {min}% is asked",
                        &[
                            ("share", &format!("{share:.0}")),
                            ("min", &rules.fill.to_string()),
                        ],
                    ),
                )
            }
        };
        out.push(Finding {
            what: n_("Product size"),
            ok,
            said,
        });
    }
    out
}

/// The picture fixed for a store: the product trimmed, scaled so it fills
/// `fill` percent (85 for Amazon, else 90) of a `target` square, centered on
/// pure white. `None` when no product is found.
pub fn fix(stack: &Stack, rules: &Rules) -> Option<Stack> {
    let base = stack.in_srgb();
    let (rgb, alpha) = base.composite_rgba(None);
    let f = measure(&rgb, &alpha).frame?;
    let side = rules.target.max(rules.min_side);
    let a = Image {
        w: alpha.w,
        h: alpha.h,
        px: alpha.data.iter().map(|&v| [v, v, v]).collect(),
    };
    let draw = |share: f64| -> Image {
        let k = side as f64 * share / f.w.max(f.h) as f64;
        let (nw, nh) = (
            ((f.w as f64 * k).round() as usize).clamp(1, side),
            ((f.h as f64 * k).round() as usize).clamp(1, side),
        );
        let (small, small_a) = (
            crate::ops::transform::resize(&rgb.crop(f), nw, nh),
            crate::ops::transform::resize(&a.crop(f), nw, nh),
        );
        let mut out = Image::new(side, side, [255, 255, 255]);
        let (ox, oy) = ((side - nw) / 2, (side - nh) / 2);
        for y in 0..nh {
            for x in 0..nw {
                let (p, al) = (small.get(x, y), small_a.get(x, y)[0] as u32);
                // On pure white, so the edge is exactly white away from the product.
                let mix = |v: u8| ((v as u32 * al + 255 * (255 - al) + 127) / 255) as u8;
                out.set(ox + x, oy + y, [mix(p[0]), mix(p[1]), mix(p[2])]);
            }
        }
        out
    };
    // The share asked, a little over (a soft edge of the product is nearly
    // white and is not counted as product); a little more each time until
    // what is measured on the result is enough.
    let want = if rules.fill > 0 {
        rules.fill as f64
    } else {
        90.0
    };
    let mut out = draw((want + 2.0) / 100.0);
    for extra in [4.0, 6.0, 9.0, 12.0] {
        let solid = crate::core::Mask {
            w: out.w,
            h: out.h,
            data: vec![255; out.w * out.h],
        };
        let got = measure(&out, &solid)
            .frame
            .map_or(0.0, |r| (r.w.max(r.h) as f64 / side as f64) * 100.0);
        // (past 95 percent the product would touch the edge, which has to
        // stay pure white)
        if got >= want || want + extra > 95.0 {
            break;
        }
        out = draw((want + extra) / 100.0);
    }
    let mut s = Stack::new(out);
    s.metadata = base.metadata.clone();
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(w: usize, h: usize, bg: [u8; 3], product: Rect) -> Stack {
        let mut img = Image::new(w, h, bg);
        for y in product.y..product.y + product.h {
            for x in product.x..product.x + product.w {
                img.set(x, y, [200, 30, 30]);
            }
        }
        Stack::new(img)
    }

    fn rules() -> &'static Rules {
        &STORES[0]
    }

    /// #631: a small product on near-white paper fails size, white and fill,
    /// saying what was measured; the fix passes all three.
    #[test]
    fn a_picture_is_checked_and_fixed_for_amazon() {
        let s = photo(
            1200,
            900,
            [250, 250, 250],
            Rect {
                x: 400,
                y: 300,
                w: 300,
                h: 300,
            },
        );
        let r = check(&s, rules());
        assert_eq!(r.len(), 3);
        assert!(r[0].ok, "{}", r[0].said);
        assert!(
            !r[1].ok && r[1].said.contains("nearly white"),
            "{}",
            r[1].said
        );
        assert!(!r[2].ok && r[2].said.contains("fills 33%"), "{}", r[2].said);
        let fixed = fix(&s, rules()).unwrap();
        assert_eq!((fixed.w, fixed.h), (2000, 2000));
        let r = check(&fixed, rules());
        assert!(
            r.iter().all(|f| f.ok),
            "{:?}",
            r.iter().map(|f| &f.said).collect::<Vec<_>>()
        );
    }

    /// A picture already right is found right; a clear cutout counts as
    /// product only where it is opaque and is fixed onto pure white.
    #[test]
    fn a_right_picture_passes_and_a_cutout_is_put_on_white() {
        let s = photo(
            2000,
            2000,
            [255, 255, 255],
            Rect {
                x: 150,
                y: 150,
                w: 1700,
                h: 1700,
            },
        );
        assert!(check(&s, rules()).iter().all(|f| f.ok));
        let mut cut = Stack::new(Image::new(400, 300, [10, 10, 200]));
        let mut d = cut.layers.remove(0).into_data();
        let mut alpha = crate::core::Mask::empty(400, 300);
        for y in 100..200 {
            for x in 100..300 {
                alpha.data[y * 400 + x] = 255;
            }
        }
        d.content = crate::engine::layers::Content::Pixels {
            alpha,
            img: Image::new(400, 300, [10, 10, 200]),
        };
        cut.layers.push(crate::engine::layers::Layer::from(d));
        let fixed = fix(&cut, rules()).unwrap();
        assert!(check(&fixed, rules()).iter().all(|f| f.ok));
    }

    /// Nothing to find in a blank picture: said, not a crash.
    #[test]
    fn a_blank_picture_has_no_product() {
        let s = Stack::new(Image::new(50, 50, [255, 255, 255]));
        assert!(fix(&s, rules()).is_none());
        let r = check(&s, rules());
        assert!(!r[0].ok && r[1].ok && !r[2].ok);
        assert!(r[2].said.contains("no product"));
    }

    /// QA 2026-11-11: pictures of any size and any pixels (ten random
    /// ones, some clear, some one pixel wide) are checked and fixed without a
    /// panic, and a fix always passes what it can be made to pass.
    #[test]
    fn any_picture_is_checked_and_fixed_without_a_panic() {
        use crate::engine::layers::{Content, Layer};
        let mut seed = 0x1234_5678_9abc_def1u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..10 {
            let (w, h) = (1 + (next() % 60) as usize, 1 + (next() % 60) as usize);
            let mut img = Image::new(w, h, [255, 255, 255]);
            for p in img.px.iter_mut() {
                if next() % 3 == 0 {
                    *p = [
                        (next() % 256) as u8,
                        (next() % 256) as u8,
                        (next() % 256) as u8,
                    ];
                }
            }
            let mut stack = Stack::new(img.clone());
            if round % 2 == 0 {
                let mut d = stack.layers.remove(0).into_data();
                let mut alpha = crate::core::Mask::empty(w, h);
                for a in alpha.data.iter_mut() {
                    *a = if next() % 2 == 0 {
                        255
                    } else {
                        (next() % 256) as u8
                    };
                }
                d.content = Content::Pixels { alpha, img };
                stack.layers.push(Layer::from(d));
            }
            for rules in STORES.iter() {
                let _ = check(&stack, rules);
                if let Some(fixed) = fix(&stack, rules) {
                    assert_eq!(
                        (fixed.w, fixed.h),
                        (
                            rules.target.max(rules.min_side),
                            rules.target.max(rules.min_side)
                        )
                    );
                    // (A source of a few pixels, blown up, has a soft edge that
                    // cannot fill the share asked: the check then says so.)
                    let bad: Vec<String> = check(&fixed, rules)
                        .iter()
                        .filter(|f| !f.ok && (w.min(h) >= 16 || f.what != "Product size"))
                        .map(|f| f.said.clone())
                        .collect();
                    assert!(
                        bad.is_empty(),
                        "round {round} {} ({w}x{h}): {bad:?}",
                        rules.name
                    );
                }
            }
        }
    }
}

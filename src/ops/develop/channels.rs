//! Color adjustments that work channel by channel, as Photoshop's do
//! (docs/requirements/psd-complete.md, A-1 .. A-6): color balance,
//! channel mixer, selective color, gradient map, threshold and a 3D color
//! lookup table. All on the encoded (sRGB) values, as Photoshop applies
//! them.

use crate::core::{Image, Rect, Rgb};

fn each(src: &Image, roi: Rect, f: impl Fn([f32; 3]) -> [f32; 3] + Sync + Send) -> Image {
    let mut out = src.clone();
    crate::ops::develop::color::par_fill(&mut out, roi, |x, y| {
        let p = src.get(roi.x + x, roi.y + y);
        let v = f(p.map(|c| c as f32 / 255.0));
        Some(v.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
    });
    out
}

/// Photoshop's luminosity weights (Rec. 601), on encoded values.
fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

fn hsl_lightness(c: [f32; 3]) -> f32 {
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    (mx + mn) / 2.0
}

/// Sets HSL lightness to `l`, keeping hue and saturation.
fn with_lightness(c: [f32; 3], l: f32) -> [f32; 3] {
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let (l0, d) = ((mx + mn) / 2.0, mx - mn);
    if d < 1e-6 {
        return [l; 3];
    }
    let s = if l0 < 0.5 {
        d / (mx + mn)
    } else {
        d / (2.0 - mx - mn)
    };
    // Scale the color's offsets from its lightness to the new chroma.
    let new_d = if l < 0.5 {
        s * 2.0 * l
    } else {
        s * (2.0 - 2.0 * l)
    };
    let k = new_d / d;
    c.map(|v| l + (v - l0) * k)
}

/// A-1: color balance. `adj[range][axis]` in −100..100: ranges shadows,
/// midtones, highlights; axes cyan–red, magenta–green, yellow–blue. The
/// ranges are weighted by lightness as GIMP does it (after Photoshop).
pub fn color_balance(src: &Image, roi: Rect, adj: [[f32; 3]; 3], preserve: bool) -> Image {
    const A: f32 = 0.25;
    const B: f32 = 0.333;
    const SCALE: f32 = 0.7;
    each(src, roi, |c| {
        let l = hsl_lightness(c);
        let ws = ((l - B) / -A + 0.5).clamp(0.0, 1.0) * SCALE;
        let wm = ((l - B) / A + 0.5).clamp(0.0, 1.0)
            * ((l + B - 1.0) / -A + 0.5).clamp(0.0, 1.0)
            * SCALE;
        let wh = ((l + B - 1.0) / A + 0.5).clamp(0.0, 1.0) * SCALE;
        let mut out = c;
        for (axis, v) in out.iter_mut().enumerate() {
            *v += (adj[0][axis] * ws + adj[1][axis] * wm + adj[2][axis] * wh) / 100.0;
            *v = v.clamp(0.0, 1.0);
        }
        if preserve {
            with_lightness(out, l)
        } else {
            out
        }
    })
}

/// A-2: channel mixer. `rows[out]` = (red %, green %, blue %, constant %);
/// monochrome uses the first row for all three channels.
pub fn channel_mixer(src: &Image, roi: Rect, rows: [[f32; 4]; 3], mono: bool) -> Image {
    each(src, roi, |c| {
        let mix = |r: [f32; 4]| (r[0] * c[0] + r[1] * c[1] + r[2] * c[2] + r[3]) / 100.0;
        if mono {
            [mix(rows[0]); 3]
        } else {
            [mix(rows[0]), mix(rows[1]), mix(rows[2])]
        }
    })
}

/// The nine color ranges of selective color.
pub const SELECTIVE: [&str; 9] = [
    "reds", "yellows", "greens", "cyans", "blues", "magentas", "whites", "neutrals", "blacks",
];

/// A-3: selective color. `adj[range]` = (cyan, magenta, yellow, black) in
/// −100..100; relative scales by the ink already there. Each pixel belongs
/// to the ranges by how strongly it shows them (reds: red is the largest
/// channel, by how far it leads; whites and blacks by lightness).
pub fn selective_color(src: &Image, roi: Rect, adj: &[[f32; 4]; 9], relative: bool) -> Image {
    each(src, roi, |c| {
        let mut s = c;
        s.sort_by(f32::total_cmp);
        let (mn, md, mx) = (s[0], s[1], s[2]);
        let w = [
            if c[0] == mx { mx - md } else { 0.0 },                 // reds
            if c[2] == mn { md - mn } else { 0.0 },                 // yellows
            if c[1] == mx { mx - md } else { 0.0 },                 // greens
            if c[0] == mn { md - mn } else { 0.0 },                 // cyans
            if c[2] == mx { mx - md } else { 0.0 },                 // blues
            if c[1] == mn { md - mn } else { 0.0 },                 // magentas
            ((mn - 0.5) * 2.0).max(0.0),                            // whites
            (1.0 - ((mx - 0.5).abs() + (mn - 0.5).abs())).max(0.0), // neutrals
            ((0.5 - mx) * 2.0).max(0.0),                            // blacks
        ];
        // Work in inks: cyan = 1 − red, …
        let mut ink = [1.0 - c[0], 1.0 - c[1], 1.0 - c[2]];
        let base = ink;
        for (range, a) in adj.iter().enumerate() {
            if w[range] <= 0.0 {
                continue;
            }
            for (k, v) in ink.iter_mut().enumerate() {
                let scale = if relative { base[k] } else { 1.0 };
                let delta = (a[k] / 100.0 + a[3] / 100.0) * scale;
                *v += w[range] * delta;
            }
        }
        ink.map(|v| 1.0 - v.clamp(0.0, 1.0))
    })
}

/// A-4: gradient map. `stops` = (position 0..1, color), sorted or not;
/// the pixel's lightness picks the color.
pub fn gradient_map(src: &Image, roi: Rect, stops: &[(f32, Rgb)], reverse: bool) -> Image {
    let mut st: Vec<(f32, [f32; 3])> = stops
        .iter()
        .map(|(p, c)| (p.clamp(0.0, 1.0), c.map(|v| v as f32 / 255.0)))
        .collect();
    st.sort_by(|a, b| a.0.total_cmp(&b.0));
    if st.is_empty() {
        st = vec![(0.0, [0.0; 3]), (1.0, [1.0; 3])];
    }
    let lut: Vec<[f32; 3]> = (0..256)
        .map(|i| {
            let t = i as f32 / 255.0;
            let t = if reverse { 1.0 - t } else { t };
            match st.iter().position(|s| s.0 >= t) {
                Some(0) => st[0].1,
                None => st[st.len() - 1].1,
                Some(k) => {
                    let (a, b) = (st[k - 1], st[k]);
                    let f = if b.0 > a.0 {
                        (t - a.0) / (b.0 - a.0)
                    } else {
                        0.0
                    };
                    std::array::from_fn(|c| a.1[c] + (b.1[c] - a.1[c]) * f)
                }
            }
        })
        .collect();
    each(src, roi, |c| {
        lut[(luma(c) * 255.0).round().clamp(0.0, 255.0) as usize]
    })
}

/// A-5: threshold: lightness at or above `level` (1..255) is white.
pub fn threshold(src: &Image, roi: Rect, level: u8) -> Image {
    each(src, roi, |c| {
        if luma(c) * 255.0 + 0.5 >= level as f32 {
            [1.0; 3]
        } else {
            [0.0; 3]
        }
    })
}

/// A-6: a 3D lookup table of `n`³ colors (red fastest), trilinear.
pub fn color_lookup(src: &Image, roi: Rect, n: usize, table: &[[f32; 3]]) -> Image {
    if n < 2 || table.len() != n * n * n {
        return src.clone();
    }
    let at = |r: usize, g: usize, b: usize| table[r + n * (g + n * b)];
    each(src, roi, |c| {
        let p = c.map(|v| v * (n - 1) as f32);
        let i = p.map(|v| (v.floor() as usize).min(n - 2));
        let f: [f32; 3] = std::array::from_fn(|k| p[k] - i[k] as f32);
        let mut out = [0f32; 3];
        for (dr, wr) in [(0, 1.0 - f[0]), (1, f[0])] {
            for (dg, wg) in [(0, 1.0 - f[1]), (1, f[1])] {
                for (db, wb) in [(0, 1.0 - f[2]), (1, f[2])] {
                    let v = at(i[0] + dr, i[1] + dg, i[2] + db);
                    for k in 0..3 {
                        out[k] += wr * wg * wb * v[k];
                    }
                }
            }
        }
        out
    })
}

/// Reads a `.cube` file: its size and table (values in its domain, scaled
/// to 0..1).
pub fn parse_cube(text: &str) -> Option<(usize, Vec<[f32; 3]>)> {
    let (mut n, mut lo, mut hi) = (0usize, [0f32; 3], [1f32; 3]);
    let mut table = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("TITLE") {
            continue;
        }
        let mut w = line.split_whitespace();
        match w.next()? {
            "LUT_3D_SIZE" => n = w.next()?.parse().ok()?,
            "DOMAIN_MIN" => {
                lo = [
                    w.next()?.parse().ok()?,
                    w.next()?.parse().ok()?,
                    w.next()?.parse().ok()?,
                ]
            }
            "DOMAIN_MAX" => {
                hi = [
                    w.next()?.parse().ok()?,
                    w.next()?.parse().ok()?,
                    w.next()?.parse().ok()?,
                ]
            }
            "LUT_1D_SIZE" => return None,
            first => {
                let r: f32 = first.parse().ok()?;
                let (g, b): (f32, f32) = (w.next()?.parse().ok()?, w.next()?.parse().ok()?);
                table.push([r, g, b]);
            }
        }
    }
    if !(2..=128).contains(&n) || table.len() != n * n * n {
        return None;
    }
    let table = table
        .into_iter()
        .map(|v| std::array::from_fn(|k| (v[k] - lo[k]) / (hi[k] - lo[k]).max(1e-6)))
        .collect();
    Some((n, table))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> Image {
        let mut img = Image::new(256, 1, [0, 0, 0]);
        for x in 0..256 {
            img.set(x, 0, [x as u8, (255 - x) as u8, 128]);
        }
        img
    }

    #[test]
    fn color_balance_shifts_ranges_and_can_keep_lightness() {
        let img = Image::new(3, 1, [128, 128, 128]);
        let mut adj = [[0f32; 3]; 3];
        adj[1][0] = 50.0; // midtones toward red
        let out = color_balance(&img, img.rect(), adj, false);
        let p = out.get(0, 0);
        assert!(p[0] > 150 && p[1] == 128 && p[2] == 128, "{p:?}");
        // Shadows alone leave a midtone gray nearly alone.
        let mut sh = [[0f32; 3]; 3];
        sh[0][2] = 100.0;
        assert!(color_balance(&img, img.rect(), sh, false).get(0, 0)[2] < 140);
        let kept = color_balance(&img, img.rect(), adj, true).get(0, 0);
        let l =
            |p: [u8; 3]| (*p.iter().max().unwrap() as i32 + *p.iter().min().unwrap() as i32) / 2;
        assert!((l(kept) - 128).abs() <= 1, "{kept:?}");
        assert_eq!(color_balance(&img, img.rect(), [[0.0; 3]; 3], false), img);
    }

    #[test]
    fn channel_mixer_is_a_linear_map() {
        let img = ramp();
        let id = [
            [100.0, 0.0, 0.0, 0.0],
            [0.0, 100.0, 0.0, 0.0],
            [0.0, 0.0, 100.0, 0.0],
        ];
        assert_eq!(channel_mixer(&img, img.rect(), id, false), img);
        let swap = [
            [0.0, 100.0, 0.0, 0.0],
            [100.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 100.0, 0.0],
        ];
        let out = channel_mixer(&img, img.rect(), swap, false);
        assert_eq!(out.get(10, 0), [245, 10, 128]);
        let mono = channel_mixer(&img, img.rect(), [[50.0, 50.0, 0.0, 0.0]; 3], true);
        assert_eq!(mono.get(10, 0), [128, 128, 128]);
    }

    #[test]
    fn selective_color_touches_only_its_range() {
        let mut img = Image::new(2, 1, [220, 40, 40]);
        img.set(1, 0, [40, 40, 220]);
        let mut adj = [[0f32; 4]; 9];
        adj[0] = [100.0, 0.0, 0.0, 0.0]; // more cyan in the reds
        let out = selective_color(&img, img.rect(), &adj, false);
        assert!(
            out.get(0, 0)[0] < 120,
            "the red loses red: {:?}",
            out.get(0, 0)
        );
        assert_eq!(out.get(1, 0), img.get(1, 0), "the blue is not a red");
        assert_eq!(selective_color(&img, img.rect(), &[[0.0; 4]; 9], true), img);
    }

    #[test]
    fn gradient_map_threshold_and_lookup() {
        let img = ramp();
        let g = gradient_map(
            &img,
            img.rect(),
            &[(0.0, [255, 0, 0]), (1.0, [0, 0, 255])],
            false,
        );
        let dark = Image::new(1, 1, [0, 0, 0]);
        assert_eq!(
            gradient_map(
                &dark,
                dark.rect(),
                &[(0.0, [255, 0, 0]), (1.0, [0, 0, 255])],
                false
            )
            .get(0, 0),
            [255, 0, 0]
        );
        assert_eq!(
            gradient_map(
                &dark,
                dark.rect(),
                &[(0.0, [255, 0, 0]), (1.0, [0, 0, 255])],
                true
            )
            .get(0, 0),
            [0, 0, 255]
        );
        assert!(g.get(128, 0)[0] > 0 && g.get(128, 0)[2] > 0);
        let t = threshold(&img, img.rect(), 128);
        for p in &t.px {
            assert!(*p == [0, 0, 0] || *p == [255, 255, 255]);
        }
        // An identity cube changes nothing; an inverting one inverts.
        let id: Vec<[f32; 3]> = (0..8)
            .map(|i| [(i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32])
            .collect();
        assert_eq!(color_lookup(&img, img.rect(), 2, &id), img);
        let inv: Vec<[f32; 3]> = id.iter().map(|v| v.map(|c| 1.0 - c)).collect();
        assert_eq!(
            color_lookup(&img, img.rect(), 2, &inv).get(0, 0),
            [255, 0, 127]
        );
        let cube =
            "TITLE \"x\"\nLUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        assert_eq!(parse_cube(cube), Some((2, id)));
        assert!(parse_cube("LUT_3D_SIZE 3\n0 0 0\n").is_none());
    }
}

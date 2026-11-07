//! Photoshop adjustment layers as Pixtorium adjustment layers
//! (docs/requirements/psd-adjustments.md). One Photoshop layer may become
//! several Pixtorium layers, listed in the order they apply (bottom first).
//! Block layouts after Adobe's file format specification.

use serde_json::{Map, Value, json};

use crate::engine::blend::BlendMode;

/// One Pixtorium adjustment layer made from a Photoshop one.
#[derive(Clone, Debug, PartialEq)]
pub struct Adj {
    pub op: &'static str,
    pub params: Map<String, Value>,
    /// Overrides the Photoshop layer's blend mode (Photo Filter).
    pub blend: Option<BlendMode>,
    /// Multiplies the Photoshop layer's opacity (Photo Filter's density).
    pub opacity: f32,
}

/// The conversion of one Photoshop adjustment layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Converted {
    pub layers: Vec<Adj>,
    /// Not exact (named in the note shown when the file opens, P-2).
    pub approximated: bool,
}

fn adj(op: &'static str, params: Value) -> Adj {
    Adj {
        op,
        params: params.as_object().cloned().unwrap_or_default(),
        blend: None,
        opacity: 1.0,
    }
}

fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]))
}

fn bei16(d: &[u8], at: usize) -> Option<i16> {
    be16(d, at).map(|v| v as i16)
}

/// A number in an action descriptor: the item `key` (its length-prefixed
/// id) and its value, `long`, `doub`, `UntF` or `bool`. The first match
/// after `from`.
pub fn desc_num(d: &[u8], key: &str, from: usize) -> Option<f64> {
    let id: Vec<u8> = if key.len() == 4 {
        [&[0u8, 0, 0, 0][..], key.as_bytes()].concat()
    } else {
        [&(key.len() as u32).to_be_bytes()[..], key.as_bytes()].concat()
    };
    let at = d.get(from..)?.windows(id.len()).position(|w| w == id)? + from + id.len();
    let ty = d.get(at..at + 4)?;
    let v = at + 4;
    Some(match ty {
        b"long" => i32::from_be_bytes(d.get(v..v + 4)?.try_into().ok()?) as f64,
        b"doub" => f64::from_be_bytes(d.get(v..v + 8)?.try_into().ok()?),
        b"UntF" => f64::from_be_bytes(d.get(v + 4..v + 12)?.try_into().ok()?),
        b"bool" => *d.get(v)? as f64,
        _ => return None,
    })
}

/// The channels of the file an adjustment comes from: what its per-channel
/// settings (record or curve 1, 2, ...) apply to in Pixtorium's RGB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Inks {
    Rgb,
    /// One gray channel (the picture is gray in RGB): it is all three.
    Gray,
    /// Cyan, magenta, yellow, black, stored as light (255 = no ink), so
    /// that cyan's setting is red's where there is no black; black's
    /// becomes all three (approximated).
    Cmyk,
}

impl Inks {
    /// Channel `k` (1 = the first) as a Pixtorium channel, and whether that
    /// is approximated.
    fn channel(self, k: usize) -> Option<(&'static str, bool)> {
        match (self, k) {
            (Inks::Gray, 1) => Some(("all", false)),
            (Inks::Rgb | Inks::Cmyk, 1) => Some(("red", false)),
            (Inks::Rgb | Inks::Cmyk, 2) => Some(("green", false)),
            (Inks::Rgb | Inks::Cmyk, 3) => Some(("blue", false)),
            (Inks::Cmyk, 4) => Some(("all", true)),
            _ => None,
        }
    }
}

/// Levels (levl): 29 records of in black, in white, out black, out white,
/// gamma × 100; record 0 is the composite, then the file's channels.
fn levels(d: &[u8], inks: Inks) -> Option<Converted> {
    let rec = |k: usize| -> Option<[u16; 5]> {
        let at = 2 + k * 10;
        Some([
            be16(d, at)?,
            be16(d, at + 2)?,
            be16(d, at + 4)?,
            be16(d, at + 6)?,
            be16(d, at + 8)?,
        ])
    };
    let params = |r: [u16; 5], channel: &str| {
        json!({
            "channel": channel,
            "in_black": r[0].min(253), "in_white": r[1].clamp(2, 255),
            "out_black": r[2].min(255), "out_white": r[3].min(255),
            "gamma": (r[4] as f64 / 100.0).clamp(0.1, 9.99),
        })
    };
    let identity = [0, 255, 0, 255, 100];
    let mut layers = Vec::new();
    let mut approximated = false;
    // Channels first, then the composite (Photoshop's order).
    for k in 1..=4 {
        let Some((ch, approx)) = inks.channel(k) else {
            continue;
        };
        let r = rec(k)?;
        if r != identity {
            layers.push(adj(
                "levels",
                params(r, if ch == "all" { "rgb" } else { ch }),
            ));
            approximated |= approx;
        }
    }
    let composite = rec(0)?;
    if composite != identity || layers.is_empty() {
        layers.push(adj("levels", params(composite, "rgb")));
        // In CMYK the composite also changes the black.
        approximated |= inks == Inks::Cmyk && composite != identity;
    }
    Some(Converted {
        layers,
        approximated,
    })
}

/// Curves (curv): a filler byte, version 1 (bit map of the channels with
/// curves) or 4 (a count), then per curve its points as (output, input).
fn curves(d: &[u8], inks: Inks) -> Option<Converted> {
    let version = be16(d, 1)?;
    let map = u32::from_be_bytes(d.get(3..7)?.try_into().ok()?);
    let ids: Vec<u32> = match version {
        1 => (0..32).filter(|b| map & (1 << b) != 0).collect(),
        4 => (0..map.min(32)).collect(),
        _ => return None,
    };
    let mut at = 7;
    let mut by_channel = Vec::new();
    for id in ids {
        let n = be16(d, at)? as usize;
        if !(2..=19).contains(&n) {
            return None;
        }
        at += 2;
        let mut pts = Vec::with_capacity(n);
        for _ in 0..n {
            let (out, inp) = (be16(d, at)?, be16(d, at + 2)?);
            pts.push((inp.min(255), out.min(255)));
            at += 4;
        }
        let pts: Vec<Value> = drawn_as_photoshop(&pts)
            .into_iter()
            .map(|(i, o)| json!([i, o]))
            .collect();
        by_channel.push((id, pts));
    }
    let mut layers = Vec::new();
    let mut approximated = false;
    // Channels first, then the composite.
    for (id, pts) in by_channel.iter().filter(|c| c.0 != 0) {
        if let Some((ch, approx)) = inks.channel(*id as usize) {
            layers.push(adj(
                "curves",
                json!({"channel": ch, "points": pts, "smooth": true}),
            ));
            approximated |= approx;
        }
    }
    if let Some((_, pts)) = by_channel.iter().find(|c| c.0 == 0) {
        layers.push(adj(
            "curves",
            json!({"channel": "all", "points": pts, "smooth": true}),
        ));
        approximated |= inks == Inks::Cmyk;
    }
    // No curves at all: one that changes nothing (the layer is kept).
    if layers.is_empty() {
        layers.push(adj(
            "curves",
            json!({"channel": "all", "points": [[0, 0], [255, 255]], "smooth": true}),
        ));
    }
    Some(Converted {
        layers,
        approximated,
    })
}

/// Photoshop's curve through `points` (input, output): a natural cubic
/// spline, clipped to 0..255 and level beyond the first and last point.
fn natural_curve(points: &[(u16, u16)]) -> [f64; 256] {
    let mut p: Vec<(f64, f64)> = points.iter().map(|&(i, o)| (i as f64, o as f64)).collect();
    p.sort_by(|a, b| a.0.total_cmp(&b.0));
    p.dedup_by(|a, b| a.0 == b.0);
    let mut out = [0.0; 256];
    if p.len() < 2 {
        let v = p.first().map_or(0.0, |q| q.1);
        return out.map(|_| v);
    }
    let n = p.len();
    // Second derivatives, zero at both ends (natural), by the tridiagonal
    // system of the spline's continuity conditions.
    let mut m = vec![0.0; n];
    let (mut c, mut r) = (vec![0.0; n], vec![0.0; n]);
    for k in 1..n - 1 {
        let (h0, h1) = (p[k].0 - p[k - 1].0, p[k + 1].0 - p[k].0);
        let rhs = 6.0 * ((p[k + 1].1 - p[k].1) / h1 - (p[k].1 - p[k - 1].1) / h0);
        let diag = 2.0 * (h0 + h1) - h0 * c[k - 1];
        c[k] = h1 / diag;
        r[k] = (rhs - h0 * r[k - 1]) / diag;
    }
    for k in (1..n - 1).rev() {
        m[k] = r[k] - c[k] * m[k + 1];
    }
    for (x, v) in out.iter_mut().enumerate() {
        let x = (x as f64).clamp(p[0].0, p[n - 1].0);
        let k = p.partition_point(|q| q.0 <= x).clamp(1, n - 1);
        let ((x0, y0), (x1, y1)) = (p[k - 1], p[k]);
        let h = x1 - x0;
        let (a, b) = ((x1 - x) / h, (x - x0) / h);
        let y =
            a * y0 + b * y1 + ((a * a * a - a) * m[k - 1] + (b * b * b - b) * m[k]) * h * h / 6.0;
        *v = y.clamp(0.0, 255.0);
    }
    out
}

/// A curve's points for Pixtorium's Curves, drawn as Photoshop draws them:
/// the file's points with the ends made explicit (Photoshop holds the
/// first and last outputs; Curves would otherwise run to 0 and 255), and
/// where Photoshop's spline swings past the points (Pixtorium's never
/// overshoots) further points of it, until no input is more than a level
/// off (at most Curves' 32 points).
fn drawn_as_photoshop(points: &[(u16, u16)]) -> Vec<(u16, u16)> {
    fitted(points, &natural_curve(points)).0
}

/// Points for Curves that draw `target` (0..255 for each input): `start`
/// and the ends, then the input most off at a time, until none is more
/// than a level off or Curves' 32 points are used; and whether it got
/// there.
fn fitted(start: &[(u16, u16)], target: &[f64; 256]) -> (Vec<(u16, u16)>, bool) {
    let mut pts: Vec<(u16, u16)> = start.to_vec();
    pts.sort();
    pts.dedup_by_key(|q| q.0);
    let at = |x: usize| target[x].round() as u16;
    if pts.first().is_none_or(|q| q.0 > 0) {
        pts.insert(0, (0, at(0)));
    }
    if pts.last().is_some_and(|q| q.0 < 255) {
        pts.push((255, at(255)));
    }
    while pts.len() < 32 {
        let norm: Vec<(f32, f32)> = pts
            .iter()
            .map(|&(i, o)| (i as f32 / 255.0, o as f32 / 255.0))
            .collect();
        let ours = crate::ops::develop::tone::Monotone::new(&norm);
        let (worst, err) = (0..256)
            .map(|x| {
                (
                    x,
                    (ours.eval(x as f32 / 255.0) as f64 * 255.0 - target[x]).abs(),
                )
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0, 0.0));
        if err <= 1.0 {
            return (pts, true);
        }
        let k = pts.partition_point(|q| (q.0 as usize) < worst);
        if pts.get(k).is_some_and(|q| q.0 as usize == worst) {
            return (pts, false);
        }
        pts.insert(k, (worst as u16, at(worst)));
    }
    (pts, false)
}

/// Posterize (post), `n` levels: Photoshop's steps are
/// floor(floor(v·n/256)·255/(n−1)) (fitted on its pictures, exact), not
/// Pixtorium's. Up to 16 levels that staircase is straight-segment Curves
/// (two points a step, at most 32; inputs are whole numbers, so the
/// one-level ramps between steps are never hit); more levels stay
/// Pixtorium's Posterize, approximated.
fn posterize(n: u16) -> Converted {
    if n > 16 {
        return Converted {
            layers: vec![adj("posterize", json!({"levels": n}))],
            approximated: true,
        };
    }
    let n = n as u32;
    let mut pts = Vec::new();
    for k in 0..n {
        let out = k * 255 / (n - 1);
        let x0 = (k * 256).div_ceil(n);
        let x1 = ((k + 1) * 256).div_ceil(n).min(256) - 1;
        pts.push(json!([x0, out]));
        pts.push(json!([x1, out]));
    }
    Converted {
        layers: vec![adj(
            "curves",
            json!({"channel": "all", "points": pts, "smooth": false}),
        )],
        approximated: false,
    }
}

/// Levels expressing v' = a·v + b on 0..255, clipped (exact for any line).
fn line_levels(a: f64, b: f64) -> Adj {
    let f = |v: f64| a * v + b;
    // The inputs whose outputs land in 0..255.
    let (lo, hi) = if a.abs() < 1e-9 {
        (0.0, 255.0)
    } else {
        let (x0, x1) = ((0.0 - b) / a, (255.0 - b) / a);
        (x0.min(x1).max(0.0), x0.max(x1).min(255.0))
    };
    let (lo, hi) = if hi - lo < 2.0 {
        (lo, (lo + 2.0).min(255.0))
    } else {
        (lo, hi)
    };
    adj(
        "levels",
        json!({
            "channel": "rgb",
            "in_black": (lo.round() as i64).clamp(0, 253),
            "in_white": (hi.round() as i64).clamp(2, 255),
            "out_black": f(lo).round().clamp(0.0, 255.0),
            "out_white": f(hi).round().clamp(0.0, 255.0),
            "gamma": 1.0,
        }),
    )
}

/// Brightness/Contrast: the legacy formula (a line) exactly; the modern
/// one approximated by a curve.
fn brightness_contrast(brit: &[u8], cged: Option<&[u8]>) -> Option<Converted> {
    let (b, c, mean, legacy) = match cged {
        Some(d) => (
            desc_num(d, "Brgh", 0).unwrap_or(0.0),
            desc_num(d, "Cntr", 0).unwrap_or(0.0),
            desc_num(d, "means", 0).unwrap_or(127.0),
            desc_num(d, "useLegacy", 0).unwrap_or(0.0) != 0.0,
        ),
        None => (
            bei16(brit, 0)? as f64,
            bei16(brit, 2)? as f64,
            be16(brit, 4).unwrap_or(127) as f64,
            true,
        ),
    };
    if legacy {
        // v' = (v + brightness − mean)·k + mean: the brightness goes in
        // before the contrast scales (fitted on Photoshop's picture: 0.09
        // levels of error, against 13.5 with the brightness added after).
        let k = if c >= 0.0 {
            100.0 / (100.0 - c.min(99.0))
        } else {
            (100.0 + c) / 100.0
        };
        return Some(Converted {
            layers: vec![line_levels(k, mean - mean * k + b * k)],
            approximated: false,
        });
    }
    if b == 0.0 && c == 0.0 {
        return Some(Converted {
            layers: vec![adj(
                "curves",
                json!({"channel": "all", "points": [], "smooth": true}),
            )],
            approximated: false,
        });
    }
    // Brightness lifts the middle most; contrast steepens around the mean.
    let k = 1.0 + c / 100.0;
    let y = |x: f64| {
        let lifted = x + b * 0.5 * 4.0 * x * (255.0 - x) / (255.0 * 255.0);
        (mean + (lifted - mean) * k).clamp(0.0, 255.0)
    };
    let pts: Vec<Value> = [0.0, 48.0, 96.0, 160.0, 208.0, 255.0]
        .iter()
        .map(|&x| json!([x, y(x).round()]))
        .collect();
    Some(Converted {
        layers: vec![adj(
            "curves",
            json!({"channel": "all", "points": pts, "smooth": true}),
        )],
        approximated: true,
    })
}

/// Hue/Saturation (hue2): version, colorize flag, colorize hue,
/// saturation, lightness, then the master hue, saturation, lightness.
fn hue_saturation(d: &[u8]) -> Option<Converted> {
    let colorize = *d.get(2)? != 0;
    let (ch, cs, cl) = (bei16(d, 4)?, bei16(d, 6)?, bei16(d, 8)?);
    let (h, s, l) = (bei16(d, 10)?, bei16(d, 12)?, bei16(d, 14)?);
    let lightness = |l: i16| {
        let l = l.clamp(-100, 100) as f64 / 100.0;
        let (ob, ow) = if l >= 0.0 {
            (255.0 * l, 255.0)
        } else {
            (0.0, 255.0 * (1.0 + l))
        };
        adj(
            "levels",
            json!({"channel": "rgb", "in_black": 0, "in_white": 255, "gamma": 1.0,
                   "out_black": ob.round(), "out_white": ow.round()}),
        )
    };
    let mut layers = Vec::new();
    if colorize {
        // Photoshop's Colorize (fitted on its pictures within a level): each
        // pixel's HSL lightness, moved toward white or black by the
        // lightness, given the hue and saturation. Here: gray at the same
        // HSL lightness, the lightness as Levels, then on each channel the
        // color's value for that lightness, which bends only at mid gray
        // (straight Curves through black, mid gray and white).
        layers.push(adj("hue_saturation", json!({"saturation": -255})));
        if cl != 0 {
            layers.push(lightness(cl));
        }
        let sat = cs.clamp(0, 100) as f64 / 100.0;
        for (k, channel) in ["red", "green", "blue"].into_iter().enumerate() {
            let at = |v: u16| hsl(ch as f64, sat, v as f64 / 255.0)[k];
            let pts: Vec<Value> = [0u16, 127, 128, 255]
                .into_iter()
                .map(|v| json!([v, at(v)]))
                .collect();
            layers.push(adj(
                "curves",
                json!({"channel": channel, "points": pts, "smooth": false}),
            ));
        }
        return Some(Converted {
            layers,
            approximated: false,
        });
    }
    // UX-147 made Hue / saturation's saturation Photoshop's (HSL, lightness
    // kept), on a -255..255 scale for Photoshop's -100..100: one layer.
    if h != 0 || s != 0 {
        let mut p = serde_json::Map::new();
        if h != 0 {
            p.insert("hue_shift".into(), json!((h as i64).rem_euclid(360)));
        }
        if s != 0 {
            let sat = (s.clamp(-100, 100) as f64 * 2.55).round() as i64;
            p.insert("saturation".into(), json!(sat));
        }
        layers.push(adj("hue_saturation", serde_json::Value::Object(p)));
    }
    if l != 0 {
        layers.push(lightness(l));
    }
    if layers.is_empty() {
        layers.push(adj("vibrance", json!({"vibrance": 0, "saturation": 0})));
    }
    Some(Converted {
        layers,
        // Taking color out is Photoshop's own rule; a boost is close, not exact.
        approximated: s > 0,
    })
}

fn hsl(h: f64, s: f64, l: f64) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as i64 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// CIE L*a*b* (D50, as Photoshop stores it) to sRGB.
fn lab_to_srgb(l: f64, a: f64, b: f64) -> [u8; 3] {
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let inv = |t: f64| {
        if t > 6.0 / 29.0 {
            t * t * t
        } else {
            3.0 * (6.0f64 / 29.0).powi(2) * (t - 4.0 / 29.0)
        }
    };
    let (x, y, z) = (0.9642 * inv(fx), inv(fy), 0.8249 * inv(fz));
    // D50 XYZ to linear sRGB (Bradford-adapted).
    let r = 3.1339 * x - 1.6169 * y - 0.4906 * z;
    let g = -0.9788 * x + 1.9161 * y + 0.0335 * z;
    let bl = 0.0719 * x - 0.2290 * y + 1.4052 * z;
    [r, g, bl].map(|v| {
        let v = v.clamp(0.0, 1.0);
        let e = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (e * 255.0).round() as u8
    })
}

/// Photo Filter (phfl): a color (version 2: color space and components;
/// version 3: Lab × 100), its density %, and "preserve luminosity".
fn photo_filter(d: &[u8]) -> Option<Converted> {
    let version = be16(d, 0)?;
    let (color, rest) = match version {
        2 => {
            let space = be16(d, 2)?;
            let comp = |k: usize| be16(d, 4 + 2 * k);
            let c = match space {
                0 => [comp(0)?, comp(1)?, comp(2)?].map(|v| (v >> 8) as u8),
                7 => lab_to_srgb(
                    comp(0)? as f64 / 100.0,
                    comp(1)? as i16 as f64 / 100.0,
                    comp(2)? as i16 as f64 / 100.0,
                ),
                _ => return None,
            };
            (c, 12)
        }
        3 => {
            let v = |k: usize| -> Option<i32> {
                Some(i32::from_be_bytes(
                    d.get(2 + 4 * k..6 + 4 * k)?.try_into().ok()?,
                ))
            };
            (
                lab_to_srgb(
                    v(0)? as f64 / 100.0,
                    v(1)? as f64 / 100.0,
                    v(2)? as f64 / 100.0,
                ),
                14,
            )
        }
        _ => return None,
    };
    let density = u32::from_be_bytes(d.get(rest..rest + 4)?.try_into().ok()?).min(100);
    Some(Converted {
        layers: vec![Adj {
            op: "fill",
            params: json!({"color": hex(color)}).as_object().cloned()?,
            blend: Some(BlendMode::Multiply),
            opacity: density as f32 / 100.0,
        }],
        approximated: true,
    })
}

/// Exposure (expA): version, exposure, offset, gamma (big-endian floats).
fn exposure(d: &[u8]) -> Option<Converted> {
    let f = |at: usize| -> Option<f32> {
        Some(f32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
    };
    let (e, offset, gamma) = (f(2)?, f(6)?, f(10)?);
    if offset.abs() <= 1e-4 && (gamma - 1.0).abs() <= 1e-4 {
        return Some(Converted {
            layers: vec![adj(
                "light",
                json!({"exposure": (e as f64).clamp(-4.0, 4.0)}),
            )],
            approximated: false,
        });
    }
    // With an offset or gamma: Photoshop's curve, fitted on its pictures
    // (on a 2.2 gamma: linear values times 2^exposure, plus the offset,
    // to the power 1/gamma), as Curves.
    let (e, offset, gamma) = (e as f64, offset as f64, (gamma as f64).max(0.01));
    let mut target = [0.0; 256];
    for (v, t) in target.iter_mut().enumerate() {
        let lin = (v as f64 / 255.0).powf(2.2) * e.exp2() + offset;
        *t = (lin.max(0.0).powf(1.0 / gamma).min(1.0).powf(1.0 / 2.2) * 255.0).clamp(0.0, 255.0);
    }
    let (pts, exact) = fitted(&[], &target);
    Some(Converted {
        layers: vec![adj(
            "curves",
            json!({"channel": "all", "points": pts.iter().map(|&(i, o)| json!([i, o])).collect::<Vec<_>>(), "smooth": true}),
        )],
        approximated: !exact,
    })
}

/// Color Balance (blnc): shadows, midtones, highlights, each cyan–red,
/// magenta–green, yellow–blue; then "preserve luminosity".
fn color_balance(d: &[u8]) -> Option<Converted> {
    let v = |k: usize| bei16(d, 2 * k).map(|x| x.clamp(-100, 100));
    let names = ["shadows", "midtones", "highlights"];
    let axes = ["cyan_red", "magenta_green", "yellow_blue"];
    let mut p = Map::new();
    for (r, range) in names.iter().enumerate() {
        for (a, axis) in axes.iter().enumerate() {
            p.insert(format!("{range}_{axis}"), json!(v(r * 3 + a)?));
        }
    }
    p.insert(
        "preserve_luminosity".into(),
        json!(*d.get(18).unwrap_or(&1) != 0),
    );
    Some(Converted {
        layers: vec![Adj {
            op: "color_balance",
            params: p,
            blend: None,
            opacity: 1.0,
        }],
        approximated: true,
    })
}

/// Channel Mixer (mixr): version, monochrome, then per output channel
/// red, green, blue, (a fourth, for CMYK), constant.
fn channel_mixer(d: &[u8]) -> Option<Converted> {
    let mono = be16(d, 2)? != 0;
    let mut p = Map::new();
    for (k, out) in ["red", "green", "blue"].iter().enumerate() {
        let at = 4 + 10 * k;
        let v = |i: usize| bei16(d, at + 2 * i).map(|x| x.clamp(-200, 200));
        p.insert(format!("{out}_red"), json!(v(0)?));
        p.insert(format!("{out}_green"), json!(v(1)?));
        p.insert(format!("{out}_blue"), json!(v(2)?));
        p.insert(format!("{out}_constant"), json!(v(4)?));
    }
    p.insert("monochrome".into(), json!(mono));
    Some(Converted {
        layers: vec![Adj {
            op: "channel_mixer",
            params: p,
            blend: None,
            opacity: 1.0,
        }],
        approximated: false,
    })
}

/// Selective Color (selc): version, method (0 relative, 1 absolute), ten
/// plates of cyan, magenta, yellow, black; the first is unused, then reds
/// .. blacks.
fn selective_color(d: &[u8]) -> Option<Converted> {
    let method = if be16(d, 2)? == 1 {
        "absolute"
    } else {
        "relative"
    };
    let mut ranges = Vec::new();
    for k in 1..10 {
        let v: Vec<i16> = (0..4)
            .map(|i| bei16(d, 4 + 8 * k + 2 * i))
            .collect::<Option<_>>()?;
        if v.iter().any(|&x| x != 0) {
            ranges.push(json!([k - 1, v[0], v[1], v[2], v[3]]));
        }
    }
    Some(Converted {
        layers: vec![adj(
            "selective_color",
            json!({"ranges": ranges, "method": method}),
        )],
        approximated: true,
    })
}

/// Gradient Map (grdm): version, reverse, dither, (a method in version 3),
/// the gradient's name, then its color stops: location (0..4096),
/// midpoint, color type, color (four 16-bit values), padding.
fn gradient_map(d: &[u8]) -> Option<Converted> {
    let version = be16(d, 0)?;
    let reverse = *d.get(2)? != 0;
    let mut at = if version == 3 { 8 } else { 4 };
    let name_len = u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize;
    at += 4 + name_len.checked_mul(2)?;
    let n = be16(d, at)? as usize;
    at += 2;
    let mut stops = Vec::new();
    let mut midpoints = true;
    for _ in 0..n.min(64) {
        let loc = u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?);
        let mid = u32::from_be_bytes(d.get(at + 4..at + 8)?.try_into().ok()?);
        midpoints &= mid == 50;
        let c = |i: usize| be16(d, at + 10 + 2 * i).map(|v| (v as f64 / 257.0).round());
        stops.push(json!([
            (loc.min(4096) as f64 / 40.96).round(),
            c(0)?,
            c(1)?,
            c(2)?
        ]));
        at += 20;
    }
    Some(Converted {
        layers: vec![adj(
            "gradient_map",
            json!({"stops": stops, "reverse": reverse}),
        )],
        approximated: !midpoints,
    })
}

/// Color Lookup (clrL): a version, then a descriptor; the table as the
/// text of a .cube file, or none.
fn color_lookup(d: &[u8]) -> Option<Converted> {
    let desc = super::descriptor::read_versioned(d.get(2..)?)?;
    let empty = Converted {
        layers: vec![adj("color_lookup", json!({}))],
        approximated: false,
    };
    let Some(super::descriptor::Value::Raw(data)) = desc.get("LUT3DFileData") else {
        // No table chosen: nothing to do.
        return desc.get("profile").is_none().then_some(empty);
    };
    let (n, table) = crate::ops::develop::channels::parse_cube(&String::from_utf8_lossy(data))?;
    if n > 64 {
        return None;
    }
    let table: Vec<Value> = table.iter().map(|v| json!([v[0], v[1], v[2]])).collect();
    Some(Converted {
        layers: vec![adj("color_lookup", json!({"size": n, "table": table}))],
        approximated: false,
    })
}

/// [`convert_in`] for an RGB file (the tests' files).
#[cfg(test)]
pub fn convert(key: &[u8; 4], data: &[u8], cged: Option<&[u8]>) -> Option<Converted> {
    convert_in(key, data, cged, Inks::Rgb)
}

/// The conversion of the adjustment stored under `key`, in a file with
/// these channels; None when Pixtorium has no equivalent.
pub fn convert_in(
    key: &[u8; 4],
    data: &[u8],
    cged: Option<&[u8]>,
    inks: Inks,
) -> Option<Converted> {
    let exact = |layers: Vec<Adj>| Converted {
        layers,
        approximated: false,
    };
    match key {
        b"nvrt" => Some(exact(vec![adj("invert", json!({}))])),
        b"blnc" => color_balance(data),
        b"mixr" => channel_mixer(data),
        b"selc" => selective_color(data),
        b"grdm" => gradient_map(data),
        b"thrs" => Some(exact(vec![adj(
            "threshold",
            json!({"level": be16(data, 0)?.clamp(1, 255)}),
        )])),
        b"clrL" => color_lookup(data),
        b"levl" => levels(data, inks),
        b"curv" => curves(data, inks),
        b"brit" => brightness_contrast(data, cged),
        b"hue2" => hue_saturation(data),
        b"post" => Some(posterize(be16(data, 0)?.clamp(2, 64))),
        b"expA" => exposure(data),
        b"phfl" => photo_filter(data),
        b"vibA" => Some(Converted {
            layers: vec![adj(
                "vibrance",
                json!({
                    "vibrance": desc_num(data, "vibrance", 0).unwrap_or(0.0).clamp(-100.0, 100.0) as i64,
                    "saturation": desc_num(data, "Strt", 0).unwrap_or(0.0).clamp(-100.0, 100.0) as i64,
                }),
            )],
            approximated: true,
        }),
        b"blwh" => {
            let n = |k: &str| desc_num(data, k, 0).unwrap_or(0.0).clamp(-200.0, 300.0) as i64;
            let tint = desc_num(data, "useTint", 0).unwrap_or(0.0) != 0.0;
            let mut p = json!({
                "preset": "custom",
                "reds": n("Rd  "), "yellows": n("Yllw"), "greens": n("Grn "),
                "cyans": n("Cyn "), "blues": n("Bl  "), "magentas": n("Mgnt"),
                "tint": tint, "tint_amount": 100,
            });
            if tint {
                let at = data.windows(9).position(|w| w == b"tintColor").unwrap_or(0);
                let c = |k: &str| {
                    desc_num(data, k, at)
                        .unwrap_or(128.0)
                        .round()
                        .clamp(0.0, 255.0) as u8
                };
                p["tint_color"] = json!(hex([c("Rd  "), c("Grn "), c("Bl  ")]));
            }
            Some(exact(vec![adj("black_and_white", p)]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::catalog;

    fn be(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    /// Every converted layer is a valid adjustment.
    fn valid(c: &Converted) {
        for a in &c.layers {
            let op = catalog::find(a.op).unwrap();
            catalog::check(op, &a.params).unwrap_or_else(|e| panic!("{}: {e}", a.op));
        }
    }

    #[test]
    fn levels_channels_first_then_composite() {
        let mut recs = vec![2u16];
        recs.extend([7, 235, 0, 255, 72]);
        recs.extend([0, 255, 0, 255, 100]);
        recs.extend([10, 255, 0, 255, 100]);
        for _ in 3..29 {
            recs.extend([0, 255, 0, 255, 100]);
        }
        let c = convert(b"levl", &be(&recs), None).unwrap();
        valid(&c);
        assert!(!c.approximated);
        assert_eq!(c.layers.len(), 2);
        assert_eq!(c.layers[0].params["channel"], "green");
        assert_eq!(c.layers[1].params["channel"], "rgb");
        assert_eq!(c.layers[1].params["gamma"], 0.72);
    }

    /// Levels with record `k` set (the rest as they come), as bytes.
    fn levels_with(set: &[(usize, [u16; 5])]) -> Vec<u8> {
        let mut recs = vec![2u16];
        for k in 0..29 {
            let r = set
                .iter()
                .find(|s| s.0 == k)
                .map_or([0, 255, 0, 255, 100], |s| s.1);
            recs.extend(r);
        }
        be(&recs)
    }

    /// #590: in a grayscale file the first channel is the gray one, the
    /// whole picture (not red); in CMYK cyan, magenta and yellow are red,
    /// green and blue (stored as light), and black is all three, approximated.
    #[test]
    fn channel_settings_follow_the_file_s_channels() {
        let gray = levels_with(&[(1, [39, 217, 25, 255, 152])]);
        let c = convert_in(b"levl", &gray, None, Inks::Gray).unwrap();
        valid(&c);
        assert!(!c.approximated);
        assert_eq!(c.layers.len(), 1);
        assert_eq!(c.layers[0].params["channel"], "rgb");
        assert_eq!(c.layers[0].params["in_black"], 39);
        let cmyk = levels_with(&[(1, [0, 255, 0, 255, 160]), (4, [39, 255, 56, 255, 47])]);
        let c = convert_in(b"levl", &cmyk, None, Inks::Cmyk).unwrap();
        valid(&c);
        assert!(c.approximated, "black");
        let chans: Vec<&Value> = c.layers.iter().map(|l| &l.params["channel"]).collect();
        assert_eq!(chans, vec!["red", "rgb"]);
        let cyan_only = levels_with(&[(1, [0, 255, 0, 255, 160])]);
        assert!(
            !convert_in(b"levl", &cyan_only, None, Inks::Cmyk)
                .unwrap()
                .approximated
        );
        // Curves: a gray file's curve 1 is all channels.
        let mut d = vec![0u8];
        d.extend(be(&[1]));
        d.extend(2u32.to_be_bytes());
        d.extend(be(&[2, 0, 0, 255, 200]));
        let c = convert_in(b"curv", &d, None, Inks::Gray).unwrap();
        assert_eq!(c.layers[0].params["channel"], "all");
        let c = convert_in(b"curv", &d, None, Inks::Rgb).unwrap();
        assert_eq!(c.layers[0].params["channel"], "red");
        // No curves (Photoshop's empty Curves layer): one that changes nothing.
        let mut d = vec![0u8];
        d.extend(be(&[1]));
        d.extend(0u32.to_be_bytes());
        let c = convert_in(b"curv", &d, None, Inks::Gray).unwrap();
        valid(&c);
        assert_eq!(c.layers[0].params["points"], json!([[0, 0], [255, 255]]));
    }

    #[test]
    fn curves_points_are_input_output() {
        // Filler, version 1, map: composite and blue.
        let mut d = vec![0u8];
        d.extend(be(&[1]));
        d.extend(9u32.to_be_bytes());
        d.extend(be(&[3, 5, 0, 102, 131, 236, 248]));
        d.extend(be(&[2, 0, 0, 255, 200]));
        let c = convert(b"curv", &d, None).unwrap();
        valid(&c);
        assert_eq!(c.layers[0].params["channel"], "blue");
        // The file's points, and the end held level past the last one.
        let pts = c.layers[1].params["points"].as_array().unwrap().clone();
        for q in [
            json!([0, 5]),
            json!([131, 102]),
            json!([248, 236]),
            json!([255, 236]),
        ] {
            assert!(pts.contains(&q), "{q} in {pts:?}");
        }
    }

    /// The curve Pixtorium draws through an imported curve's points.
    fn drawn(points: &Value) -> Vec<f64> {
        let p: Vec<(f32, f32)> = points
            .as_array()
            .unwrap()
            .iter()
            .map(|q| {
                (
                    q[0].as_f64().unwrap() as f32 / 255.0,
                    q[1].as_f64().unwrap() as f32 / 255.0,
                )
            })
            .collect();
        let m = crate::ops::develop::tone::Monotone::new(&p);
        (0..256)
            .map(|x| m.eval(x as f32 / 255.0) as f64 * 255.0)
            .collect()
    }

    /// An imported curve looks as in Photoshop, whose spline swings past
    /// steep points (Curves never does): points are added where it does,
    /// so no input is more than a level off; a gentle curve keeps its own.
    #[test]
    fn a_steep_curve_is_drawn_as_photoshop_draws_it() {
        // Photoshop's blue curve of a test file: 0 at 78, 115 at 91, 133 at
        // 182; its spline reaches about 160 near 130.
        let steep = [(78, 0), (91, 115), (182, 133), (255, 255)];
        let photoshop = natural_curve(&steep);
        assert!(photoshop[130] > 150.0, "{}", photoshop[130]);
        let pts = drawn_as_photoshop(&steep);
        assert!(pts.len() > 5 && pts.len() <= 32, "{pts:?}");
        let ours = drawn(&json!(
            pts.iter().map(|&(i, o)| json!([i, o])).collect::<Vec<_>>()
        ));
        for x in 0..256 {
            assert!(
                (ours[x] - photoshop[x]).abs() <= 1.5,
                "at {x}: {} vs {}",
                ours[x],
                photoshop[x]
            );
        }
        assert!(ours[40] < 1.0, "level at 0 below the first point");
        // A gentle S keeps its points, with few added.
        let gentle = [(0, 0), (64, 50), (192, 205), (255, 255)];
        let pts = drawn_as_photoshop(&gentle);
        assert!(gentle.iter().all(|q| pts.contains(q)), "{pts:?}");
        assert!(pts.len() <= 6, "{pts:?}");
    }

    /// Photoshop's own pictures (psd-tools' brightnesscontrast_legacy_rgb:
    /// brightness 20, contrast 57): 60 becomes 18, 100 becomes 111, 140
    /// becomes 204 and 160 becomes 250, to a level; the brightness is
    /// scaled by the contrast too.
    #[test]
    fn legacy_brightness_with_contrast_matches_photoshops_picture() {
        let c = convert(b"brit", &be(&[20, 57, 127, 0]), None).unwrap();
        let p = &c.layers[0].params;
        // The line the Levels layer draws: black and white points mapped.
        let (ib, iw) = (
            p["in_black"].as_f64().unwrap(),
            p["in_white"].as_f64().unwrap(),
        );
        let (ob, ow) = (
            p["out_black"].as_f64().unwrap(),
            p["out_white"].as_f64().unwrap(),
        );
        let at = |v: f64| ob + (v - ib) / (iw - ib) * (ow - ob);
        for (v, want) in [(60.0, 18.0), (100.0, 111.0), (140.0, 204.0), (160.0, 250.0)] {
            assert!((at(v) - want).abs() <= 1.5, "{v}: {} vs {want}", at(v));
        }
    }

    #[test]
    fn legacy_brightness_contrast_is_an_exact_line() {
        // Brightness +20, no contrast: everything 20 brighter, clipped.
        let c = convert(b"brit", &be(&[20, 0, 127, 0]), None).unwrap();
        valid(&c);
        assert!(!c.approximated);
        let p = &c.layers[0].params;
        assert_eq!(
            (p["in_black"].clone(), p["in_white"].clone()),
            (json!(0), json!(235))
        );
        assert_eq!(
            (p["out_black"].clone(), p["out_white"].clone()),
            (json!(20.0), json!(255.0))
        );
    }

    /// Posterize is Photoshop's exactly up to 16 levels (a staircase of
    /// Curves), and Pixtorium's, approximated, above.
    #[test]
    fn posterize_is_photoshop_s_up_to_sixteen_levels() {
        for n in [2u16, 3, 7, 13, 16] {
            let c = convert(b"post", &be(&[n]), None).unwrap();
            valid(&c);
            assert!(!c.approximated, "{n}");
            let op = catalog::find(c.layers[0].op).unwrap();
            let mut img = crate::core::Image::new(256, 1, [0, 0, 0]);
            for v in 0..256 {
                img.set(v, 0, [v as u8; 3]);
            }
            let out =
                catalog::run(op, &c.layers[0].params, &img, None, &Default::default()).unwrap();
            for v in 0..256u32 {
                let want = (v * n as u32 / 256) * 255 / (n as u32 - 1);
                assert_eq!(out.get(v as usize, 0)[1] as u32, want, "{n} levels at {v}");
            }
        }
        let c = convert(b"post", &be(&[21]), None).unwrap();
        assert_eq!((c.layers[0].op, c.approximated), ("posterize", true));
    }

    /// Photoshop's Colorize, as fitted on its pictures (within a level of
    /// them): the HSL lightness moved by `cl` %, given hue `h` and
    /// saturation `s` %.
    fn colorized(c: [u8; 3], h: f64, s: f64, cl: f64) -> [u8; 3] {
        let (mx, mn) = (
            *c.iter().max().unwrap() as f64,
            *c.iter().min().unwrap() as f64,
        );
        let l = (mx + mn) / 2.0 / 255.0;
        let cl = cl / 100.0;
        let l = if cl >= 0.0 {
            l + (1.0 - l) * cl
        } else {
            l * (1.0 + cl)
        };
        hsl(h, s / 100.0, l)
    }

    /// Colorize is Photoshop's, within a level on every color: gray at the
    /// same HSL lightness, the lightness, then the color per channel.
    #[test]
    fn colorize_is_photoshop_s() {
        for (h, s, cl) in [(-118i16, 45i16, 14i16), (31, 100, -47), (200, 0, 0)] {
            let mut d = be(&[2]);
            d.extend([1, 0]);
            d.extend(be(&[h as u16, s as u16, cl as u16]));
            d.extend(be(&[0, 0, 0]));
            let c = convert(b"hue2", &d, None).unwrap();
            valid(&c);
            assert!(!c.approximated);
            let mut img = crate::core::Image::new(64, 4, [0, 0, 0]);
            for i in 0..64 {
                let v = i as u8 * 4;
                img.set(i, 0, [v, 255 - v, v / 2]);
                img.set(i, 1, [v, v, v]);
                img.set(i, 2, [255, v, 0]);
                img.set(i, 3, [v / 3, 200, 255 - v]);
            }
            let mut out = img.clone();
            for a in &c.layers {
                let op = catalog::find(a.op).unwrap();
                out = catalog::run(op, &a.params, &out, None, &Default::default()).unwrap();
            }
            for y in 0..4 {
                for x in 0..64 {
                    let want = colorized(img.get(x, y), h as f64, s as f64, cl as f64);
                    let got = out.get(x, y);
                    for k in 0..3 {
                        assert!(
                            (want[k] as i32 - got[k] as i32).abs() <= 2,
                            "{h} {s} {cl}: {:?} -> {got:?}, want {want:?}",
                            img.get(x, y)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn hue_saturation_master_and_lightness() {
        let mut d = be(&[2]);
        d.extend([0, 0]);
        d.extend(be(&[0, 25, 0]));
        d.extend(be(&[(-17i16) as u16, 19, 40]));
        let c = convert(b"hue2", &d, None).unwrap();
        valid(&c);
        let ops: Vec<_> = c.layers.iter().map(|a| a.op).collect();
        assert_eq!(
            ops,
            ["hue_saturation", "levels"],
            "hue and saturation in one layer"
        );
        assert_eq!(c.layers[0].params["hue_shift"], 343);
        assert_eq!(
            c.layers[0].params["saturation"], 48,
            "19 of 100 on our 255 scale"
        );
        assert_eq!(
            c.layers[1].params["out_black"], 102.0,
            "lightness +40: toward white"
        );
        assert!(c.approximated, "a boost is close, not exact");
    }

    /// UX-160: taking color out is exact (no approximation note), a
    /// saturation of -100 is the full -255 (gray at the same lightness), and
    /// saturation alone adds no hue shift.
    #[test]
    fn hue_saturation_minus_100_is_gray_and_exact() {
        let mut d = be(&[2]);
        d.extend([0, 0]);
        d.extend(be(&[0, 25, 0]));
        d.extend(be(&[0, (-100i16) as u16, 0]));
        let c = convert(b"hue2", &d, None).unwrap();
        valid(&c);
        let ops: Vec<_> = c.layers.iter().map(|a| a.op).collect();
        assert_eq!(ops, ["hue_saturation"]);
        assert_eq!(c.layers[0].params["saturation"], -255);
        assert!(!c.layers[0].params.contains_key("hue_shift"));
        assert!(!c.approximated);
        // Run through the editor: pure red becomes mid gray, not white.
        let red = crate::core::Image::new(1, 1, [255, 0, 0]);
        let out = crate::engine::catalog::run(
            crate::engine::catalog::find("hue_saturation").unwrap(),
            &c.layers[0].params,
            &red,
            None,
            &crate::engine::catalog::Images::new(),
        )
        .unwrap();
        assert_eq!(out.get(0, 0), [128, 128, 128]);
    }

    #[test]
    fn exposure_photo_filter_and_descriptors() {
        let mut d = be(&[1]);
        for f in [-0.39f32, 0.0168, 0.91] {
            d.extend(f.to_be_bytes());
        }
        let c = convert(b"expA", &d, None).unwrap();
        valid(&c);
        // With an offset and gamma: Photoshop's curve as Curves, within a
        // level (#590: fitted on its pictures): 128 to about 110.
        assert_eq!(c.layers[0].op, "curves");
        assert!(!c.approximated, "within a level");
        let pts = c.layers[0].params["points"].as_array().unwrap();
        let lin = |v: f64| {
            ((v / 255.0f64).powf(2.2) * (-0.39f64).exp2() + 0.0168)
                .powf(1.0 / 0.91)
                .powf(1.0 / 2.2)
                * 255.0
        };
        for p in pts {
            let (i, o) = (p[0].as_f64().unwrap(), p[1].as_f64().unwrap());
            assert!((o - lin(i).min(255.0)).abs() <= 0.6, "{i} -> {o}");
        }
        // Exposure alone stays Light, exact.
        let mut d = be(&[1]);
        for f in [1.5f32, 0.0, 1.0] {
            d.extend(f.to_be_bytes());
        }
        let c = convert(b"expA", &d, None).unwrap();
        assert_eq!((c.layers[0].op, c.approximated), ("light", false));
        // Photo filter: Lab (67.06, 32, 120), density 25 %: an orange
        // color fill, multiplied at 25 %.
        let mut p = be(&[2, 7, 6706, 3200, 12000, 0]);
        p.extend(25u32.to_be_bytes());
        p.push(1);
        let c = convert(b"phfl", &p, None).unwrap();
        valid(&c);
        let a = &c.layers[0];
        assert_eq!(
            (a.op, a.blend, a.opacity),
            ("fill", Some(BlendMode::Multiply), 0.25)
        );
        let col = crate::text::parse_hex(a.params["color"].as_str().unwrap()).unwrap();
        assert!(col[0] > col[1] && col[1] > col[2], "orange: {col:?}");
        // Vibrance from its descriptor.
        let mut v = 16u32.to_be_bytes().to_vec();
        v.extend(8u32.to_be_bytes());
        v.extend(b"vibrancelong");
        v.extend((-6i32).to_be_bytes());
        v.extend([0, 0, 0, 0]);
        v.extend(b"Strtlong");
        v.extend(2i32.to_be_bytes());
        let c = convert(b"vibA", &v, None).unwrap();
        valid(&c);
        assert_eq!(
            (
                c.layers[0].params["vibrance"].clone(),
                c.layers[0].params["saturation"].clone()
            ),
            (json!(-6), json!(2))
        );
        assert!(convert(b"selc", &[], None).is_none());
    }

    /// The exact conversions give Photoshop's documented results on pixels.
    #[test]
    fn exact_conversions_follow_photoshop_formulas() {
        use crate::core::Image;
        let ramp = || {
            let mut img = Image::new(256, 1, [0, 0, 0]);
            for x in 0..256 {
                img.set(x, 0, [x as u8, x as u8, x as u8]);
            }
            img
        };
        let run = |a: &Adj, img: &Image| {
            catalog::run(
                catalog::find(a.op).unwrap(),
                &a.params,
                img,
                None,
                &catalog::Images::new(),
            )
            .unwrap()
        };
        let close = |got: u8, want: f64, what: &str| {
            assert!(
                (got as f64 - want).abs() <= 1.0,
                "{what}: {got} vs {want:.1}"
            );
        };
        // Legacy Brightness/Contrast: v' = (v + b − 127)·k + 127, clipped
        // (the brightness before the contrast scales it).
        let c = convert(b"brit", &be(&[(-30i16) as u16, 40, 127, 0]), None).unwrap();
        let out = run(&c.layers[0], &ramp());
        let k = 100.0 / 60.0;
        for v in (0..256).step_by(17) {
            let want = ((v as f64 - 30.0 - 127.0) * k + 127.0).clamp(0.0, 255.0);
            close(
                out.get(v, 0)[0],
                want,
                &format!("brightness/contrast at {v}"),
            );
        }
        // Hue/Saturation lightness −40: v · 0.6.
        let mut d = be(&[2]);
        d.extend([0, 0]);
        d.extend(be(&[0, 25, 0, 0, 0, (-40i16) as u16]));
        let c = convert(b"hue2", &d, None).unwrap();
        let out = run(&c.layers[0], &ramp());
        for v in (0..256).step_by(17) {
            close(
                out.get(v, 0)[0],
                v as f64 * 0.6,
                &format!("lightness at {v}"),
            );
        }
        // Exposure: linear light × 2^e.
        let mut d = be(&[1]);
        for f in [-1.5f32, 0.0, 1.0] {
            d.extend(f.to_be_bytes());
        }
        let c = convert(b"expA", &d, None).unwrap();
        assert!(!c.approximated);
        let out = run(&c.layers[0], &ramp());
        use crate::ops::develop::color::{linear_to_srgb, srgb_to_linear};
        for v in (0..256).step_by(17) {
            let want =
                linear_to_srgb(srgb_to_linear(v as f32 / 255.0) * 2f32.powf(-1.5)) as f64 * 255.0;
            close(out.get(v, 0)[0], want, &format!("exposure at {v}"));
        }
    }

    #[test]
    fn the_remaining_adjustments_convert() {
        // Color Balance: midtones +10 red, preserve luminosity.
        let mut d = be(&[
            (-4i16) as u16,
            2,
            (-5i16) as u16,
            10,
            4,
            (-9i16) as u16,
            1,
            (-9i16) as u16,
            (-3i16) as u16,
        ]);
        d.push(1);
        let c = convert(b"blnc", &d, None).unwrap();
        valid(&c);
        assert_eq!(c.layers[0].params["midtones_cyan_red"], 10);
        assert_eq!(c.layers[0].params["preserve_luminosity"], true);
        // Channel Mixer: red and green swapped.
        let d = be(&[1, 0, 0, 100, 0, 0, 0, 100, 0, 0, 0, 0, 0, 0, 100, 0, 0]);
        let c = convert(b"mixr", &d, None).unwrap();
        valid(&c);
        assert!(!c.approximated);
        assert_eq!(
            (
                c.layers[0].params["red_green"].clone(),
                c.layers[0].params["green_red"].clone()
            ),
            (json!(100), json!(100))
        );
        // Selective Color: more cyan in the reds, absolute.
        let mut plates = vec![1u16, 1];
        plates.extend([0; 4]);
        plates.extend([30, 0, 0, 0]);
        plates.extend([0; 4 * 8]);
        let c = convert(b"selc", &be(&plates), None).unwrap();
        valid(&c);
        assert_eq!(c.layers[0].params["ranges"], json!([[0, 30, 0, 0, 0]]));
        assert_eq!(c.layers[0].params["method"], "absolute");
        // Threshold.
        let c = convert(b"thrs", &be(&[128, 0]), None).unwrap();
        valid(&c);
        assert_eq!(c.layers[0].params["level"], 128);
        // Gradient Map: black to red, reversed.
        let mut d = be(&[1]);
        d.extend([1, 0]);
        d.extend(2u32.to_be_bytes());
        d.extend(be(&[b'B' as u16, b'R' as u16]));
        d.extend(be(&[2]));
        for (loc, rgb) in [(0u32, [0u16, 0, 0]), (4096, [65535, 0, 0])] {
            d.extend(loc.to_be_bytes());
            d.extend(50u32.to_be_bytes());
            d.extend(be(&[0, rgb[0], rgb[1], rgb[2], 0, 0]));
        }
        let c = convert(b"grdm", &d, None).unwrap();
        valid(&c);
        assert_eq!(
            c.layers[0].params["stops"],
            json!([[0.0, 0.0, 0.0, 0.0], [100.0, 255.0, 0.0, 0.0]])
        );
        assert_eq!(c.layers[0].params["reverse"], true);
        // Color Lookup with a .cube table, and with none.
        use crate::formats::descriptor::tests::desc;
        let cube = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        let mut raw = b"tdta".to_vec();
        raw.extend((cube.len() as u32).to_be_bytes());
        raw.extend(cube.as_bytes());
        let mut d = be(&[1]);
        d.extend(16u32.to_be_bytes());
        d.extend(desc("null", &[("LUT3DFileData", raw)]));
        let c = convert(b"clrL", &d, None).unwrap();
        valid(&c);
        assert_eq!(c.layers[0].params["size"], 2);
        let mut d = be(&[1]);
        d.extend(16u32.to_be_bytes());
        d.extend(desc("null", &[]));
        assert!(
            convert(b"clrL", &d, None).unwrap().layers[0]
                .params
                .is_empty()
        );
    }
}

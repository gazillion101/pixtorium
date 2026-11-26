//! AS-133: what the editor measures of the picture, for the model to answer
//! "if it is too dark", "whether it is tilted" from facts: brightness and
//! clipping, color balance, whether it has color at all, noise, and the tilt
//! of its long straight lines. Measurements, not verdicts: a request to
//! change something is done whatever they say.

use crate::core::Image;
use serde_json::{Value, json};

/// The longest side the tones and colors are measured on.
const SIDE: usize = 512;
/// The longest side the tilt is looked for on.
const TILT_SIDE: usize = 1024;

/// A copy whose longest side is at most `side` (box average).
fn smaller(img: &Image, side: usize) -> Image {
    let long = img.w.max(img.h);
    if long <= side {
        return img.clone();
    }
    let k = long.div_ceil(side);
    let (w, h) = (img.w.div_ceil(k), img.h.div_ceil(k));
    let mut out = Image::new(w, h, [0, 0, 0]);
    for y in 0..h {
        for x in 0..w {
            let mut s = [0u32; 3];
            let mut n = 0u32;
            for yy in y * k..((y + 1) * k).min(img.h) {
                for xx in x * k..((x + 1) * k).min(img.w) {
                    let p = img.get(xx, yy);
                    for c in 0..3 {
                        s[c] += p[c] as u32;
                    }
                    n += 1;
                }
            }
            let n = n.max(1);
            out.set(x, y, [(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8]);
        }
    }
    out
}

fn luma(p: [u8; 3]) -> f64 {
    (p[0] as f64 * 0.299 + p[1] as f64 * 0.587 + p[2] as f64 * 0.114) / 255.0
}

/// The measurements, as numbers (`image_info`'s `measured`).
pub fn measure(img: &Image) -> Value {
    let s = smaller(img, SIDE);
    let n = (s.w * s.h).max(1) as f64;
    let (mut sum, mut hi, mut lo, mut chroma) = (0.0, 0.0, 0.0, 0.0);
    let mut hist = [0u32; 256];
    for p in &s.px {
        let l = luma(*p);
        sum += l;
        hist[(l * 255.0).round() as usize] += 1;
        if l >= 250.0 / 255.0 {
            hi += 1.0;
        }
        if l <= 5.0 / 255.0 {
            lo += 1.0;
        }
        let (mx, mn) = (
            p.iter().max().copied().unwrap_or(0),
            p.iter().min().copied().unwrap_or(0),
        );
        chroma += (mx - mn) as f64;
    }
    // The brightest tenth: where it starts (a well-exposed photo reaches
    // well up; an underexposed one has nothing bright), and its color (a
    // cast shows most in what should be near white: clouds, walls, paper).
    let mut acc = 0u32;
    let target = (0.9 * n) as u32;
    let top = hist
        .iter()
        .position(|&c| {
            acc += c;
            acc > target
        })
        .unwrap_or(255);
    let top_tenth = (top as f64 / 255.0 * 100.0).round();
    let (mut mid, mut mid_n) = ([0.0f64; 3], 0.0);
    for p in &s.px {
        let l = (luma(*p) * 255.0).round() as usize;
        if l >= top && l < 250 {
            for c in 0..3 {
                mid[c] += p[c] as f64;
            }
            mid_n += 1.0;
        }
    }
    let (warm, green) = if mid_n > 0.0 {
        let m = [mid[0] / mid_n, mid[1] / mid_n, mid[2] / mid_n];
        let avg = ((m[0] + m[1] + m[2]) / 3.0).max(1.0);
        (
            (m[0] - m[2]) / avg * 100.0,
            (m[1] - (m[0] + m[2]) / 2.0) / avg * 100.0,
        )
    } else {
        (0.0, 0.0)
    };
    let tilt = crate::ops::develop::geometry::detect_tilt(&smaller(img, TILT_SIDE));
    json!({
        "brightness": (sum / n * 100.0).round(),
        "brightest_tenth": top_tenth,
        "blown_out": (hi / n * 1000.0).round() / 10.0,
        "black": (lo / n * 1000.0).round() / 10.0,
        "warmth": warm.round(),
        "green": green.round(),
        "colorfulness": (chroma / n).round(),
        "noise": (crate::ops::develop::suggest::noise(img) * 10.0).round() / 10.0,
        "tilt": tilt.map(|t| (t as f64 * 10.0).round() / 10.0),
        // What the editor would do about it (the same as its suggestion
        // buttons), for the model's line.
        "suggested": crate::ops::develop::suggest::suggest(img)
            .into_iter()
            .map(|s| json!({"label": s.label, "op": s.op, "params": s.params, "why": s.why}))
            .collect::<Vec<_>>(),
    })
}

/// The problems the editor's suggestions name, by the suggestion's label:
/// what the line calls the problem.
const PROBLEMS: [(&str, &str); 5] = [
    ("Fix color cast", "a color cast"),
    ("Brighten", "too dark (underexposed)"),
    ("Lift shadows", "shadows too dark"),
    ("Recover highlights", "overexposed (bright parts blown out)"),
    ("Reduce noise", "grain (noisy)"),
];

/// Settings as the model copies them: 0.3, not 0.30000001192092896.
fn rounded(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), rounded(x))).collect()),
        Value::Number(n) if n.is_f64() => {
            json!((n.as_f64().unwrap_or(0.0) * 100.0).round() / 100.0)
        }
        _ => v.clone(),
    }
}

/// AS-134: the problems the editor finds in a picture, each with the call
/// that fixes it: its suggestions, as the line names them, a dark picture
/// once whichever of Brighten or Lift shadows names it.
pub fn problems(img: &Image) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for s in crate::ops::develop::suggest::suggest(img) {
        let what = match PROBLEMS.iter().find(|(k, _)| *k == s.label) {
            Some(("Lift shadows", _)) => PROBLEMS[1].1,
            Some((_, w)) => *w,
            None => continue,
        };
        if !out.iter().any(|(w, _)| *w == what) {
            out.push((what, format!("{} {}", s.op, rounded(&s.params))));
        }
    }
    out
}

/// AS-134: what an operation's reply adds, the editor having looked at the
/// result: the problems it fixed, the ones still there and the ones it
/// made, each left one with its call, so the model can see whether a fix
/// worked and correct itself.
pub fn after_line(before: &[(&str, String)], after: &[(&str, String)]) -> String {
    let had = |w: &str, l: &[(&str, String)]| l.iter().any(|(x, _)| *x == w);
    let named = |l: Vec<&(&str, String)>| {
        l.iter()
            .map(|(w, c)| format!("{w}: {c}"))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let gone: Vec<&str> = before
        .iter()
        .filter(|(w, _)| !had(w, after))
        .map(|(w, _)| *w)
        .collect();
    let still: Vec<_> = after.iter().filter(|(w, _)| had(w, before)).collect();
    let new: Vec<_> = after.iter().filter(|(w, _)| !had(w, before)).collect();
    let mut parts = Vec::new();
    if !gone.is_empty() {
        parts.push(format!("no longer found: {}", gone.join(", ")));
    }
    if !still.is_empty() {
        parts.push(format!("still found: {}", named(still)));
    }
    if !new.is_empty() {
        parts.push(format!("new: {}", named(new)));
    }
    if after.is_empty() {
        parts.push("nothing wrong found".to_string());
    }
    format!(" The editor looked at the result: {}.", parts.join("; "))
}

/// The line the model reads at the end of the request's notes (AS-133):
/// the editor's own suggestions for the picture, the same as its
/// suggestion buttons, each with its operation and settings; the problems
/// it did not find, said outright; and what the line is for. The model
/// relays a fact and copies a call instead of judging numbers: given the
/// numbers it read "28 % average" as fine on a picture darkened 1.7 stops.
pub fn line(m: &Value) -> String {
    let empty = Vec::new();
    let s = m["suggested"].as_array().unwrap_or(&empty);
    let label = |x: &Value| x["label"].as_str().unwrap_or("").to_string();
    let call = |x: &Value| format!("{} {}", x["op"].as_str().unwrap_or(""), x["params"]);
    let mut found = Vec::new();
    let mut also = Vec::new();
    for x in s {
        let l = label(x);
        match PROBLEMS.iter().find(|(k, _)| *k == l) {
            Some((_, what)) => {
                let why = x["why"]
                    .as_str()
                    .unwrap_or("")
                    .split(';')
                    .next()
                    .unwrap_or("");
                found.push(format!("{what}: {} ({why})", call(x)));
            }
            None => also.push(format!("{}: {}", l.to_lowercase(), call(x))),
        }
    }
    let names: Vec<&str> = s.iter().filter_map(|x| x["label"].as_str()).collect();
    let dark = names
        .iter()
        .any(|n| matches!(*n, "Brighten" | "Lift shadows"));
    // A dark picture is one problem, whichever of the two names it.
    let absent: Vec<&str> = PROBLEMS
        .iter()
        .filter(|(k, _)| *k != "Lift shadows")
        .filter(|(k, _)| {
            if *k == "Brighten" {
                !dark
            } else {
                !names.contains(k)
            }
        })
        .map(|(_, what)| *what)
        .collect();
    let found = if found.is_empty() {
        "no problem".to_string()
    } else {
        found.join("; ")
    };
    let also = if also.is_empty() {
        String::new()
    } else {
        format!(" To make it look better: {}.", also.join("; "))
    };
    let absent = if absent.is_empty() {
        "nothing else".to_string()
    } else {
        absent.join(", ")
    };
    format!(
        "\n[The editor looked at the picture: found {found}. Not found: {absent}.{also} A question about these (is it too dark, is it noisy) is answered in words from this, with an offer to fix, and nothing is changed until the person asks; to fix what is wrong, make the calls named here. A request to change something is done as asked, whatever this says.]"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(v: u8) -> Image {
        Image::new(64, 48, [v, v, v])
    }

    /// AS-133: a dark gray is dark, a mid gray neutral and colorless, and
    /// noise shows as noise.
    #[test]
    fn the_measurements_follow_the_picture() {
        let dark = measure(&gray(20));
        let mid = measure(&gray(128));
        assert!(dark["brightness"].as_f64().unwrap() < 15.0, "{dark}");
        assert!(
            (40.0..60.0).contains(&mid["brightness"].as_f64().unwrap()),
            "{mid}"
        );
        assert_eq!(mid["warmth"], 0.0);
        assert!(mid["colorfulness"].as_f64().unwrap() < 1.0);
        assert!(mid["noise"].as_f64().unwrap() < 0.5);
        let mut grainy = gray(128);
        let mut seed = 7u32;
        for p in grainy.px.iter_mut() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = (128 + ((seed >> 16) % 61) as i32 - 30) as u8;
            *p = [v, v, v];
        }
        assert!(measure(&grainy)["noise"].as_f64().unwrap() > 8.0);
        let blue = measure(&Image::new(64, 48, [100, 120, 160]));
        assert!(blue["warmth"].as_f64().unwrap() < -12.0, "{blue}");
    }

    /// The line names what the editor found, with the call, and what it
    /// did not find; and says the request comes first.
    #[test]
    fn the_line_names_what_was_found_and_not_found() {
        let dark = line(&measure(&Image::new(64, 48, [30, 28, 26])));
        assert!(
            dark.contains("found too dark (underexposed): light {"),
            "{dark}"
        );
        assert!(dark.contains("Not found: a color cast,"), "{dark}");
        assert!(dark.contains("grain (noisy)"), "{dark}");
        assert!(
            dark.contains("nothing is changed until the person asks"),
            "{dark}"
        );
        assert!(
            dark.contains("A request to change something is done as asked"),
            "{dark}"
        );
        let blue = line(&measure(&Image::new(64, 48, [100, 130, 200])));
        assert!(blue.contains("a color cast: white_balance"), "{blue}");
    }

    /// AS-134: a dark picture brightened is reported fixed, a fine one
    /// darkened has a new problem with its call, and one left dark is
    /// still found.
    #[test]
    fn the_reply_after_an_operation_says_what_changed() {
        let dark = problems(&Image::new(64, 48, [30, 28, 26]));
        assert!(
            dark.iter().any(|(w, _)| w.starts_with("too dark")),
            "{dark:?}"
        );
        assert_eq!(
            dark.iter()
                .filter(|(w, _)| w.starts_with("too dark"))
                .count(),
            1
        );
        let gone = after_line(&dark, &[]);
        assert_eq!(
            gone,
            " The editor looked at the result: no longer found: too dark (underexposed); nothing wrong found."
        );
        let made = after_line(&[], &dark);
        assert!(
            made.contains("new: too dark (underexposed): light {"),
            "{made}"
        );
        let still = after_line(&dark, &dark);
        assert!(still.contains("still found: too dark"), "{still}");
        assert!(!still.contains("no longer"), "{still}");
    }
}

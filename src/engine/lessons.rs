//! AS-87: lessons the assistant teaches. A lesson is a short goal,
//! not a script: the sample photo with one thing spoiled on purpose, what
//! is wrong with it, and how to tell from the picture when it is fixed.
//! The assistant opens the picture, teaches a step at a time (Guide me),
//! and checks the person's result.

use crate::core::Image;

/// The sample photo every lesson starts from.
pub const SAMPLE: &[u8] = include_bytes!("../../assets/sample.jpg");

/// One lesson.
pub struct Lesson {
    pub id: &'static str,
    pub title: &'static str,
    /// What is wrong with the picture, for the assistant.
    pub problem: &'static str,
    /// What to teach, for the assistant: the tools that fix it.
    pub teach: &'static str,
    /// The first step, opened for the person when the lesson starts: an
    /// operation and its suggested settings (JSON), or a tool by name.
    pub first: Step,
}

/// A lesson's step, as it is opened for the person.
pub enum Step {
    Operation(&'static str, &'static str),
    Tool(&'static str),
}

pub const LESSONS: &[Lesson] = &[
    Lesson {
        id: "dark",
        title: crate::i18n::n_("Fix a dark photo"),
        problem: "The photo is underexposed: everything is about a third as bright as it should be.",
        teach: "Brighten it with light (exposure first, then shadows); auto_enhance is the one-click way, mention it.",
        first: Step::Operation("light", r#"{"exposure": 1.5}"#),
    },
    Lesson {
        id: "color_cast",
        title: crate::i18n::n_("Fix a color cast"),
        problem: "The photo has a cold blue cast: reds are weak and blues too strong.",
        teach: "Neutralize it with white_balance (auto first, then manual temperature to taste).",
        first: Step::Operation("white_balance", r#"{"method": "auto"}"#),
    },
    Lesson {
        id: "haze",
        title: crate::i18n::n_("Bring back a hazy photo"),
        problem: "The photo is flat and hazy: low contrast, a milky veil over everything.",
        teach: "Restore it with levels (pull the black point up to where the picture's darkest tones begin), then light contrast and clarity; vibrance for the washed-out color.",
        first: Step::Operation("levels", "{}"),
    },
    Lesson {
        id: "tilt",
        title: crate::i18n::n_("Straighten a crooked horizon"),
        problem: "The photo is tilted 4 degrees clockwise: the mountains and trees lean.",
        teach: "Level it with straighten (auto measures the tilt; or drag along the horizon), which crops the corners.",
        first: Step::Operation("straighten", r#"{"auto": true}"#),
    },
    Lesson {
        id: "dust",
        title: crate::i18n::n_("Clean up dust spots"),
        problem: "The photo has about forty small dark dust spots, most in the sky.",
        teach: "Remove them with heal (or the Spot Healing brush), a few at a time; dust_and_scratches is the quick way for many, with its cost (softness).",
        first: Step::Tool("Spot healing"),
    },
];

/// The lesson named by its id or its title, leniently: case and
/// punctuation do not matter, and a request that contains the title
/// ("Teach me: Fix a dark photo") or names the lesson ("the dark one")
/// finds it.
pub fn find(id: &str) -> Option<&'static Lesson> {
    let plain = |s: &str| {
        s.to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let q = plain(id);
    if q.is_empty() {
        return None;
    }
    let words: Vec<&str> = q.split(' ').collect();
    LESSONS
        .iter()
        .find(|l| plain(l.id) == q || plain(l.title) == q)
        .or_else(|| LESSONS.iter().find(|l| q.contains(&plain(l.title))))
        .or_else(|| {
            LESSONS
                .iter()
                .find(|l| q.len() >= 6 && plain(l.title).contains(&q))
        })
        .or_else(|| {
            let hits: Vec<_> = LESSONS
                .iter()
                .filter(|l| {
                    let id = plain(l.id);
                    words
                        .windows(id.split(' ').count())
                        .any(|w| w.join(" ") == id)
                })
                .collect();
            (hits.len() == 1).then(|| hits[0])
        })
}

/// The sample, as it is.
pub fn sample() -> Image {
    crate::formats::load_bytes(SAMPLE, Some(crate::formats::Format::Jpeg))
        .expect("the bundled sample decodes")
}

/// Where the dust spots are: (x, y, radius), the same every time.
fn specks(w: usize, h: usize) -> Vec<(usize, usize, usize)> {
    let mut s: u32 = 380;
    let mut next = |n: usize| {
        s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        ((s >> 8) as usize) % n
    };
    (0..40)
        .map(|i| {
            // Most in the sky (the top third), where they show.
            let y = if i % 4 == 3 {
                h / 3 + next(h / 2)
            } else {
                10 + next(h / 3 - 20)
            };
            (10 + next(w - 20), y, 2 + next(2))
        })
        .collect()
}

fn luma(p: [u8; 3]) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// The lesson's picture: the sample with its problem.
pub fn picture(l: &Lesson) -> Image {
    let mut img = sample();
    let map = |img: &mut Image, f: &dyn Fn([u8; 3]) -> [u8; 3]| {
        for p in img.px.iter_mut() {
            *p = f(*p);
        }
    };
    match l.id {
        "dark" => map(&mut img, &|p| p.map(|v| (v as f32 * 0.34).round() as u8)),
        "color_cast" => map(&mut img, &|p| {
            [
                (p[0] as f32 * 0.78).round() as u8,
                (p[1] as f32 * 0.93).round() as u8,
                (p[2] as f32 * 1.12 + 18.0).round().min(255.0) as u8,
            ]
        }),
        "haze" => map(&mut img, &|p| {
            p.map(|v| (v as f32 * 0.45 + 0.55 * 205.0).round() as u8)
        }),
        "tilt" => {
            let (w, h) = (img.w, img.h);
            img = crate::ops::develop::geometry::rotated_crop(
                &img,
                w as f32 / 2.0,
                h as f32 / 2.0,
                w,
                h,
                -4.0,
                [255, 255, 255],
            );
        }
        "dust" => {
            for (x, y, r) in specks(img.w, img.h) {
                let r2 = (r * r) as i64;
                for dy in -(r as i64)..=r as i64 {
                    for dx in -(r as i64)..=r as i64 {
                        let (px, py) = (x as i64 + dx, y as i64 + dy);
                        if dx * dx + dy * dy <= r2
                            && px >= 0
                            && py >= 0
                            && (px as usize) < img.w
                            && (py as usize) < img.h
                        {
                            let q = img.get(px as usize, py as usize);
                            img.set(px as usize, py as usize, q.map(|v| (v as f32 * 0.25) as u8));
                        }
                    }
                }
            }
        }
        _ => {}
    }
    img
}

/// How the person's picture `now` compares with the fixed one: whether
/// the lesson's problem is fixed, and the measure that says so.
pub fn check(l: &Lesson, now: &Image) -> (bool, String) {
    let good = sample();
    if (now.w, now.h) != (good.w, good.h) && l.id != "tilt" {
        return (
            false,
            format!(
                "The picture is {} x {} now, not the lesson's {} x {}, so it cannot be measured; look at it with view_image instead.",
                now.w, now.h, good.w, good.h
            ),
        );
    }
    let mean = |img: &Image, c: usize| {
        img.px.iter().map(|p| p[c] as f64).sum::<f64>() / img.px.len() as f64
    };
    let mean_luma =
        |img: &Image| img.px.iter().map(|p| luma(*p) as f64).sum::<f64>() / img.px.len() as f64;
    let spread = |img: &Image| {
        let m = mean_luma(img);
        (img.px
            .iter()
            .map(|p| (luma(*p) as f64 - m).powi(2))
            .sum::<f64>()
            / img.px.len() as f64)
            .sqrt()
    };
    match l.id {
        "dark" => {
            let (a, b) = (mean_luma(now), mean_luma(&good));
            let r = a / b;
            (
                (0.8..=1.3).contains(&r),
                format!("Average brightness {a:.0} (the photo as taken: {b:.0}; the lesson's start: {:.0}).", b * 0.34),
            )
        }
        "color_cast" => {
            let (a, b) = (mean(now, 0) / mean(now, 2), mean(&good, 0) / mean(&good, 2));
            (
                (a / b - 1.0).abs() < 0.12,
                format!("Red to blue balance {a:.2} (the photo as taken: {b:.2}; 1 is neutral grey)."),
            )
        }
        "haze" => {
            let (a, b) = (spread(now), spread(&good));
            (
                a >= 0.75 * b,
                format!("Contrast (spread of brightness) {a:.0} (the photo as taken: {b:.0}; the lesson's start: {:.0}).", b * 0.45),
            )
        }
        "tilt" => (
            false,
            "A tilt is not measured: look at the picture with view_image and see whether the horizon and the trees stand straight.".into(),
        ),
        "dust" => {
            let spots = specks(good.w, good.h);
            let left = spots
                .iter()
                .filter(|&&(x, y, _)| (luma(now.get(x, y)) - luma(good.get(x, y))).abs() > 30.0)
                .count();
            (
                left <= spots.len() / 10,
                format!("{left} of the {} dust spots are still there.", spots.len()),
            )
        }
        _ => (false, "Unknown lesson.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AS-87: each lesson's picture has its problem (the check fails), and
    /// the photo as taken passes it.
    #[test]
    fn lessons_start_spoiled_and_the_photo_passes() {
        let good = sample();
        for l in LESSONS {
            let start = picture(l);
            assert_ne!(start, good, "{}", l.id);
            if l.id == "tilt" {
                continue;
            }
            assert!(
                !check(l, &start).0,
                "{} starts wrong: {}",
                l.id,
                check(l, &start).1
            );
            assert!(
                check(l, &good).0,
                "{} as taken: {}",
                l.id,
                check(l, &good).1
            );
        }
        assert_eq!(find("Fix a dark photo").map(|l| l.id), Some("dark"));
    }

    /// AS-87: a lesson is found by its id or its title as people and
    /// models write them; an unknown one is not guessed.
    #[test]
    fn lessons_are_found_by_title_too() {
        let id = |q: &str| find(q).map(|l| l.id);
        assert_eq!(id("tilt"), Some("tilt"));
        assert_eq!(id("Straighten a crooked horizon"), Some("tilt"));
        assert_eq!(id("straighten a crooked horizon."), Some("tilt"));
        assert_eq!(id("Teach me: Fix a dark photo"), Some("dark"));
        assert_eq!(id("crooked horizon"), Some("tilt"));
        assert_eq!(id("Fix a color cast"), Some("color_cast"));
        assert_eq!(id("color cast"), Some("color_cast"));
        assert_eq!(id("the dust lesson"), Some("dust"));
        assert_eq!(id("juggling"), None);
        assert_eq!(id(""), None);
        for l in LESSONS {
            assert_eq!(find(l.title).map(|f| f.id), Some(l.id));
            assert_eq!(find(l.id).map(|f| f.id), Some(l.id));
            if let Step::Operation(op, p) = l.first {
                let p: serde_json::Map<String, serde_json::Value> =
                    serde_json::from_str(p).unwrap();
                crate::engine::catalog::resolve(op, &p).unwrap();
            }
        }
    }
}

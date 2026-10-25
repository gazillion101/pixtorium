//! UX-229: the sample pictures to try the editor on: a landscape, two
//! portraits, a group of people and architecture by day and by night.
//! The photographs from Wikimedia Commons are CC0 (public domain); the
//! portraits are the author's own.

/// A sample: its title, where it is from, and the picture.
pub struct Sample {
    pub title: &'static str,
    pub credit: &'static str,
    pub bytes: &'static [u8],
}

pub const SAMPLES: &[Sample] = &[
    Sample {
        title: crate::i18n::n_("Mountain lake"),
        credit: crate::i18n::n_(
            "A public-domain photo of a mountain lake (Jevonin1, Wikimedia Commons)",
        ),
        bytes: include_bytes!("../../assets/sample.jpg"),
    },
    Sample {
        title: crate::i18n::n_("Portrait with a headband"),
        credit: crate::i18n::n_("A studio portrait (© Igor Plotnikov)"),
        bytes: include_bytes!("../../assets/samples/portrait_1.jpg"),
    },
    Sample {
        title: crate::i18n::n_("Portrait in a hat"),
        credit: crate::i18n::n_("A studio portrait (© Igor Plotnikov)"),
        bytes: include_bytes!("../../assets/samples/portrait_2.jpg"),
    },
    Sample {
        title: crate::i18n::n_("Friends around a fire"),
        credit: crate::i18n::n_(
            "A group of people in the desert (Phil Coffman, Unsplash via Wikimedia Commons, CC0)",
        ),
        bytes: include_bytes!("../../assets/samples/campfire.jpg"),
    },
    Sample {
        title: crate::i18n::n_("Painted house in Bavaria"),
        credit: crate::i18n::n_("Dorfstrasse 20, Oberammergau (Jebulon, Wikimedia Commons, CC0)"),
        bytes: include_bytes!("../../assets/samples/bavarian_house.jpg"),
    },
    Sample {
        title: crate::i18n::n_("Notre-Dame at night"),
        credit: crate::i18n::n_(
            "Notre-Dame de Paris after dark (Real Dreaming Reality, Wikimedia Commons, CC0)",
        ),
        bytes: include_bytes!("../../assets/samples/notre_dame_night.jpg"),
    },
];

/// The sample after `i`, round to the first (UX-269).
pub fn after(i: usize) -> usize {
    (i + 1) % SAMPLES.len()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_samples_take_turns_and_come_round() {
        let n = super::SAMPLES.len();
        assert_eq!(super::after(0), 1);
        assert_eq!(super::after(n - 1), 0);
        let mut seen = std::collections::BTreeSet::new();
        let mut i = 0;
        for _ in 0..n {
            seen.insert(i);
            i = super::after(i);
        }
        assert_eq!(seen.len(), n, "every sample comes up");
        assert_eq!(i, 0);
    }

    #[test]
    fn every_sample_opens() {
        for s in super::SAMPLES {
            let img =
                crate::formats::load_bytes(s.bytes, Some(crate::formats::Format::Jpeg)).unwrap();
            assert!(img.w.max(img.h) >= 1400, "{}: {}x{}", s.title, img.w, img.h);
        }
    }
}

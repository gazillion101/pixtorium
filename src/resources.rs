//! OM-27 (docs/design/on-device-resources.md, phase C1): one owner of the
//! card's memory. The assistant's server, the picture generator and the
//! on-device models each ask here before they load; the answer says whether
//! it fits, what to unload to make room, whether to run smaller (slower), or
//! to run on the processor and why. Nothing here touches a card: it is
//! decisions from numbers (the card's free memory as the caller reads it),
//! so every case is tested without hardware.

/// A model that can sit in the card's memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Component {
    pub id: &'static str,
    /// What it takes when it has all it wants, MiB.
    pub mib: u64,
    /// The least it can run with (layers or weights moved to the processor),
    /// slower; equal to `mib` when it cannot be squeezed.
    pub min_mib: u64,
}

/// What the manager decides for a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Load with this much, as it is: it fits.
    Grant { mib: u64 },
    /// Unload these (least recently used first), then load with `mib`.
    MakeRoom { unload: Vec<&'static str>, mib: u64 },
    /// Load with less than it wants (slower), after unloading these (maybe
    /// none).
    Squeeze { unload: Vec<&'static str>, mib: u64 },
    /// Run on the processor.
    Processor(Why),
}

/// Why a component runs on the processor (for the words the person reads).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The card is too small for it.
    CardTooSmall,
    /// Other programs hold the card's memory.
    OtherProgramsUseIt,
    /// There is no card.
    NoCard,
}

#[derive(Clone, Debug)]
struct Loaded {
    c: Component,
    /// A tick of the manager's clock: when it was last used.
    used: u64,
    /// In use now: never unloaded.
    busy: bool,
}

/// The card's budget and what is loaded in it.
#[derive(Debug)]
pub struct Manager {
    /// The card's memory in all, MiB (0: no card).
    total_mib: u64,
    /// Left free for the canvas and the system, MiB.
    margin_mib: u64,
    loaded: Vec<Loaded>,
    clock: u64,
}

/// The margin kept free: the editor's own canvas and the display.
pub const MARGIN_MIB: u64 = 1536;

impl Manager {
    pub fn new(total_mib: u64, margin_mib: u64) -> Manager {
        Manager {
            total_mib,
            margin_mib,
            loaded: Vec::new(),
            clock: 0,
        }
    }

    /// The card's memory in all, once it has been read (0: no card).
    pub fn set_total(&mut self, total_mib: u64) {
        self.total_mib = total_mib;
    }

    /// The components loaded with what each holds, MiB.
    pub fn loaded_mib(&self) -> Vec<(&'static str, u64)> {
        self.loaded.iter().map(|l| (l.c.id, l.c.mib)).collect()
    }

    /// The components loaded, by id.
    pub fn loaded(&self) -> Vec<&'static str> {
        self.loaded.iter().map(|l| l.c.id).collect()
    }

    fn ours(&self) -> u64 {
        self.loaded.iter().map(|l| l.c.mib).sum()
    }

    /// A component was used now (it becomes the most recent).
    pub fn touch(&mut self, id: &str) {
        self.clock += 1;
        let t = self.clock;
        if let Some(l) = self.loaded.iter_mut().find(|l| l.c.id == id) {
            l.used = t;
        }
    }

    /// Marks a component in use (not to be unloaded) or idle.
    /// Whether `id` is loaded and in use now.
    pub fn is_busy(&self, id: &str) -> bool {
        self.loaded.iter().any(|l| l.c.id == id && l.busy)
    }

    pub fn set_busy(&mut self, id: &str, busy: bool) {
        if let Some(l) = self.loaded.iter_mut().find(|l| l.c.id == id) {
            l.busy = busy;
        }
        if busy {
            self.touch(id);
        }
    }

    /// The component is loaded, with `mib` (its grant), or replaces itself.
    pub fn loaded_as(&mut self, c: Component, granted_mib: u64) {
        self.loaded.retain(|l| l.c.id != c.id);
        self.clock += 1;
        self.loaded.push(Loaded {
            c: Component {
                mib: granted_mib,
                ..c
            },
            used: self.clock,
            busy: false,
        });
    }

    /// The component was unloaded.
    pub fn unloaded(&mut self, id: &str) {
        self.loaded.retain(|l| l.c.id != id);
    }

    /// What to do for `c`, given the card's free memory now (`free_mib`, as
    /// read from the card: it already excludes what this program's loaded
    /// components hold).
    pub fn request(&self, c: Component, free_mib: u64) -> Decision {
        if self.total_mib == 0 {
            return Decision::Processor(Why::NoCard);
        }
        // What this component may use: free now, less the margin. A
        // component that is loaded already counts as free for itself.
        let own = self
            .loaded
            .iter()
            .find(|l| l.c.id == c.id)
            .map_or(0, |l| l.c.mib);
        let room = (free_mib + own).saturating_sub(self.margin_mib);
        if room >= c.mib {
            return Decision::Grant { mib: c.mib };
        }
        // Idle components other than this one, least recently used first.
        let mut idle: Vec<&Loaded> = self
            .loaded
            .iter()
            .filter(|l| !l.busy && l.c.id != c.id)
            .collect();
        idle.sort_by_key(|l| l.used);
        let mut unload = Vec::new();
        let mut room_now = room;
        for l in &idle {
            if room_now >= c.mib {
                break;
            }
            unload.push(l.c.id);
            room_now += l.c.mib;
        }
        if room_now >= c.mib {
            return Decision::MakeRoom { unload, mib: c.mib };
        }
        // Not even with everything idle unloaded: squeezed, if it can be.
        if c.min_mib < c.mib && room_now >= c.min_mib {
            // Unload only as many as the squeeze needs.
            let mut unload = Vec::new();
            let mut r = room;
            for l in &idle {
                if r >= c.min_mib {
                    break;
                }
                unload.push(l.c.id);
                r += l.c.mib;
            }
            return Decision::Squeeze {
                unload,
                mib: r.min(c.mib),
            };
        }
        // The processor: other programs, or a card that is too small.
        let usable = self.total_mib.saturating_sub(self.margin_mib);
        if c.min_mib > usable {
            Decision::Processor(Why::CardTooSmall)
        } else if free_mib + self.ours() < usable / 2 {
            Decision::Processor(Why::OtherProgramsUseIt)
        } else {
            Decision::Processor(Why::CardTooSmall)
        }
    }
}

/// What happened to a model, to tell the person in words (C5). Kept as data
/// so the words are made, in the interface's language, where they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The assistant was unloaded to make room for the pictures.
    AssistantUnloaded,
    /// The picture model was unloaded to make room for the assistant.
    GeneratorUnloaded,
    /// A model runs in less memory, more slowly.
    Squeezed(Part),
    /// A model runs on the processor, and why.
    OnProcessor(Part, Why),
}

/// Which model a note is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Assistant,
    Generator,
}

/// The manager of this program (the card is one), made from the best device.
#[cfg(not(target_arch = "wasm32"))]
pub fn shared() -> &'static std::sync::Mutex<Manager> {
    use std::sync::{Mutex, OnceLock};
    static M: OnceLock<Mutex<Manager>> = OnceLock::new();
    M.get_or_init(|| {
        let total = crate::hardware::detect().best().map_or(0, |d| d.total_mib);
        Mutex::new(Manager::new(total, MARGIN_MIB))
    })
}

/// The last thing worth telling the person, for the panels (C5, C6).
#[cfg(not(target_arch = "wasm32"))]
pub fn last_note() -> &'static std::sync::Mutex<Option<Note>> {
    static N: std::sync::OnceLock<std::sync::Mutex<Option<Note>>> = std::sync::OnceLock::new();
    N.get_or_init(Default::default)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn say(n: Note) {
    if let Ok(mut g) = last_note().lock() {
        *g = Some(n);
    }
}

/// The note in words, in the interface's language.
pub fn words(n: Note) -> String {
    use crate::i18n::tr;
    use Part::{Assistant as A, Generator as G};
    // One whole sentence each: a translation cannot fit a noun into another's.
    match n {
        Note::AssistantUnloaded => tr(
            "Making room: the assistant was unloaded while the picture is made, and loads again when you ask it something.",
        ),
        Note::GeneratorUnloaded => tr(
            "Making room: the picture model was unloaded for the assistant, and loads again when you make a picture.",
        ),
        Note::Squeezed(A) => tr(
            "The graphics memory is nearly full, so the assistant uses less of it and runs more slowly.",
        ),
        Note::Squeezed(G) => tr(
            "The graphics memory is nearly full, so the picture model uses less of it and runs more slowly.",
        ),
        Note::OnProcessor(A, Why::NoCard) => tr(
            "There is no graphics card, so the assistant runs on the processor, which is slow.",
        ),
        Note::OnProcessor(G, Why::NoCard) => tr(
            "There is no graphics card, so the picture model runs on the processor, which is slow.",
        ),
        Note::OnProcessor(A, Why::CardTooSmall) => tr(
            "The graphics card is too small for the assistant, so it runs on the processor, which is slow.",
        ),
        Note::OnProcessor(G, Why::CardTooSmall) => tr(
            "The graphics card is too small for the picture model, so it runs on the processor, which is slow.",
        ),
        Note::OnProcessor(A, Why::OtherProgramsUseIt) => tr(
            "Other programs are using the graphics memory, so the assistant runs on the processor, which is slow.",
        ),
        Note::OnProcessor(G, Why::OtherProgramsUseIt) => tr(
            "Other programs are using the graphics memory, so the picture model runs on the processor, which is slow.",
        ),
    }
    .to_string()
}

/// What the largest on-device model (matting, depth, finding) takes of the
/// card when the person lets them use it (OM-19), MiB.
pub const MODEL_MIB: u64 = 1200;

/// Whether an on-device model may go on the card now (OM-27, C4): there is
/// room for it beside the margin, with what the assistant and the picture
/// model hold already counted by the card's own free figure. `free_mib` None
/// (not readable): yes, as before.
pub fn model_fits_on_card(free_mib: Option<u64>) -> bool {
    free_mib.is_none_or(|f| f >= MODEL_MIB + MARGIN_MIB)
}

/// The assistant (the built-in model's server) as the manager sees it: 5.8 GB
/// as measured; with layers moved to the processor it runs on 2.8 GB.
pub const ASSISTANT: Component = Component {
    id: "assistant",
    mib: crate::hardware::ASSISTANT_MIB,
    min_mib: 2800,
};

/// The picture generator for a 512-pixel picture; squeezed to about 1.5 GB
/// (three times slower) by the text encoder and weights moving to memory.
pub const GENERATOR: Component = Component {
    id: "generator",
    mib: crate::hardware::GENERATOR_512_MIB,
    min_mib: 1500,
};

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024;

    fn mgr(total_gb: u64) -> Manager {
        Manager::new(total_gb * GB, MARGIN_MIB)
    }

    /// OM-27: a big card holds both models at once.
    #[test]
    fn a_big_card_holds_both() {
        let mut m = mgr(24);
        assert_eq!(m.request(ASSISTANT, 22 * GB), Decision::Grant { mib: 5800 });
        m.loaded_as(ASSISTANT, 5800);
        // 22 GB free before; now 16 GB.
        assert_eq!(
            m.request(GENERATOR, 22 * GB - 5800),
            Decision::Grant { mib: 3300 }
        );
    }

    /// OM-27: on an 8 GB card the generator asks and the idle assistant is
    /// unloaded for it; when the assistant is busy it is squeezed instead.
    #[test]
    fn an_8gb_card_takes_turns() {
        let mut m = mgr(8);
        m.loaded_as(ASSISTANT, 5800);
        let free = 8 * GB - 5800 - 500; // the canvas holds 500 MiB
        match m.request(GENERATOR, free) {
            Decision::MakeRoom { unload, mib } => {
                assert_eq!(unload, ["assistant"]);
                assert_eq!(mib, 3300);
            }
            d => panic!("{d:?}"),
        }
        // The assistant is answering: not unloaded; the generator runs
        // squeezed on what is left (1.5 GB at the least) or on the processor.
        m.set_busy("assistant", true);
        let d = m.request(GENERATOR, free);
        assert!(
            matches!(
                d,
                Decision::Processor(Why::CardTooSmall | Why::OtherProgramsUseIt)
            ),
            "{d:?}"
        );
    }

    /// OM-27: a small card squeezes the generator rather than refusing.
    #[test]
    fn a_4gb_card_squeezes_the_generator() {
        let m = mgr(4);
        // Nothing loaded: 4 GiB less the margin is 2.5 GiB for 3.3 wanted.
        match m.request(GENERATOR, 4 * GB - 300) {
            Decision::Squeeze { unload, mib } => {
                assert!(unload.is_empty());
                assert!((1500..3300).contains(&mib), "{mib}");
            }
            d => panic!("{d:?}"),
        }
        // A 2 GB card cannot even squeeze it.
        assert_eq!(
            mgr(2).request(GENERATOR, 2 * GB),
            Decision::Processor(Why::CardTooSmall)
        );
    }

    /// OM-27: no card is the processor, said as such; other programs holding
    /// the card are told apart from a small card.
    #[test]
    fn the_processor_is_said_and_why() {
        assert_eq!(
            Manager::new(0, MARGIN_MIB).request(ASSISTANT, 0),
            Decision::Processor(Why::NoCard)
        );
        // A 24 GB card nearly full of other programs' memory.
        assert_eq!(
            mgr(24).request(ASSISTANT, 2 * GB),
            Decision::Processor(Why::OtherProgramsUseIt)
        );
    }

    /// OM-27: the least recently used idle component goes first, and only as
    /// many as are needed.
    #[test]
    fn the_least_recently_used_goes_first() {
        let a = Component {
            id: "a",
            mib: 3000,
            min_mib: 3000,
        };
        let b = Component {
            id: "b",
            mib: 3000,
            min_mib: 3000,
        };
        let big = Component {
            id: "big",
            mib: 4000,
            min_mib: 4000,
        };
        let mut m = mgr(12);
        m.loaded_as(a, 3000);
        m.loaded_as(b, 3000);
        m.touch("a"); // a is now more recent than b
        // 12 GB - 6 loaded - margin: 4.5 free; big wants 4.0: fits.
        assert_eq!(
            m.request(big, 12 * GB - 6000),
            Decision::Grant { mib: 4000 }
        );
        // Only 2 GB free: one has to go: b (the older).
        match m.request(big, 2 * GB + 1536) {
            Decision::MakeRoom { unload, .. } => assert_eq!(unload, ["b"]),
            d => panic!("{d:?}"),
        }
        // Almost nothing free: both.
        match m.request(big, 600) {
            Decision::MakeRoom { unload, .. } => assert_eq!(unload, ["b", "a"]),
            d => panic!("{d:?}"),
        }
    }

    /// OM-27: asking again for what is loaded counts it as free for itself,
    /// and bookkeeping follows loads and unloads.
    #[test]
    fn a_loaded_component_may_ask_again() {
        let mut m = mgr(8);
        m.loaded_as(ASSISTANT, 5800);
        assert_eq!(m.loaded(), ["assistant"]);
        // 8 GiB card, the assistant holds 5.8; the card reports 2 GB free.
        assert_eq!(
            m.request(ASSISTANT, 2000),
            Decision::Grant { mib: 5800 },
            "its own memory is free for itself"
        );
        m.unloaded("assistant");
        assert!(m.loaded().is_empty());
    }
    /// OM-27 (C5): every note has words, and they name what happened.
    #[test]
    fn every_note_is_said_in_words() {
        let a = words(Note::AssistantUnloaded);
        assert!(a.contains("unloaded") && a.contains("loads again"), "{a}");
        let g = words(Note::GeneratorUnloaded);
        assert!(g.contains("picture model"), "{g}");
        assert!(words(Note::Squeezed(Part::Generator)).contains("the picture model uses less"));
        for (why, part) in [
            (Why::NoCard, "no graphics card"),
            (Why::CardTooSmall, "too small"),
            (Why::OtherProgramsUseIt, "Other programs"),
        ] {
            let w = words(Note::OnProcessor(Part::Assistant, why));
            assert!(w.contains(part) && w.contains("processor"), "{w}");
        }
    }
    /// OM-27 (C4): an on-device model goes on the card only with room for it.
    #[test]
    fn a_model_goes_on_the_card_only_with_room() {
        assert!(model_fits_on_card(None), "unreadable: as before");
        assert!(model_fits_on_card(Some(8 * GB)));
        assert!(model_fits_on_card(Some(MODEL_MIB + MARGIN_MIB)));
        assert!(!model_fits_on_card(Some(MODEL_MIB + MARGIN_MIB - 1)));
        assert!(!model_fits_on_card(Some(1000)), "the assistant holds it");
    }
}

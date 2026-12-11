//! Conformance with the Agda specification in `spec/`: the compiled spec
//! is the test oracle (agda-guardrails, spec-oracle skill). One
//! oracle process serves the whole run; the vocabulary is checked before
//! anything else; properties draw random inputs and compare the
//! implementation's answer with the oracle's.
//!
//! Build the oracle with `make oracle` (or `make spec-check`, which also
//! runs these tests and fails if the oracle is missing). Plain `cargo test`
//! skips these tests, with a note, when the oracle has not been built or
//! was built before a `spec/*.agda` file last changed.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, OnceLock};

use proptest::prelude::*;
use serde_json::{Map, Value};

use super::doc::Doc;
use super::marquee::{self, Selection};
use super::shell::{PanelEvent, PanelState, panel_step};
use crate::core::{Image, Mask};
use crate::engine::{Combine, Document, catalog, workspace};
use crate::selection::AreaKind;

struct Oracle {
    child: Child,
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
}

impl Oracle {
    fn start() -> Option<Oracle> {
        let spec = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("spec");
        let given = std::env::var_os("PIXTORIUM_ORACLE").map(PathBuf::from);
        let path = given.clone().unwrap_or_else(|| spec.join("build/Main"));
        let required = std::env::var_os("PIXTORIUM_REQUIRE_ORACLE").is_some();
        if !path.exists() {
            assert!(
                !required,
                "the spec oracle {} is missing: run `make oracle`",
                path.display()
            );
            return None;
        }
        // An oracle built before the spec last changed answers for an older
        // spec: skip (or, where it is required, fail) rather than report
        // the code wrong.
        if given.is_none() && older_than_spec(&path, &spec) {
            assert!(
                !required,
                "the spec oracle {} is older than the spec: run `make oracle`",
                path.display()
            );
            eprintln!(
                "the spec oracle {} is older than spec/*.agda (make oracle): skipped",
                path.display()
            );
            return None;
        }
        // An oracle built on another system (a Linux build copied to a
        // Mac) cannot run here: skip, or fail where it is required, with
        // what to do, rather than fail every property on its silence.
        if given.is_none() && !runs_here(&path) {
            assert!(
                !required,
                "the spec oracle {} was built for another system: run `make oracle`",
                path.display()
            );
            eprintln!(
                "the spec oracle {} was built for another system (make oracle): skipped",
                path.display()
            );
            return None;
        }
        // A nix-built binary links nix's glibc; a host LD_LIBRARY_PATH
        // (CUDA, venvs) shadows it and the child dies with "undefined symbol".
        let mut child = Command::new(&path)
            .env_remove("LD_LIBRARY_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("start the spec oracle");
        let stdin = child.stdin.take().expect("oracle stdin");
        let out = BufReader::new(child.stdout.take().expect("oracle stdout"));
        Some(Oracle { child, stdin, out })
    }

    fn ask(&mut self, query: &str) -> Value {
        writeln!(self.stdin, "{query}").expect("write to oracle");
        self.stdin.flush().expect("flush oracle");
        let mut line = String::new();
        self.out.read_line(&mut line).expect("read from oracle");
        let v: Value = serde_json::from_str(&line)
            .unwrap_or_else(|_| panic!("oracle sent {line:?} for {query:?}"));
        // An error reply is a broken query, never an answer.
        assert!(
            v.get("error").is_none(),
            "oracle rejected {query:?}: {line}"
        );
        v
    }
}

impl Drop for Oracle {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// Spec-assurance phase 2: `PIXTORIUM_SPEC_SCALE=N` runs every property
/// with N times its cases and, above 1, command sequences three times as
/// long (`scripts/spec_long.sh`); unset, the routine counts.
fn scale() -> u32 {
    std::env::var("PIXTORIUM_SPEC_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1u32)
        .clamp(1, 1000)
}

/// spec/History.agda's `limit`: the History steps kept.
const HISTORY_LIMIT: usize = 50;

fn cases(n: u32) -> u32 {
    n * scale()
}

fn len(n: usize) -> usize {
    if scale() > 1 { n * 3 } else { n }
}

/// Whether the program at `path` is built for this system: its first bytes
/// are this system's kind of program (ELF on Linux, Mach-O on macOS);
/// elsewhere it is taken to be.
fn runs_here(path: &std::path::Path) -> bool {
    let mut head = [0u8; 4];
    let read = std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
        .is_ok();
    read && is_native(head)
}

/// Whether a program starting with `head` is this system's kind.
fn is_native(head: [u8; 4]) -> bool {
    let elf = head == *b"\x7fELF";
    // Mach-O, 64-bit, little-endian; or a universal binary.
    let mach_o = head == [0xcf, 0xfa, 0xed, 0xfe] || head == [0xca, 0xfe, 0xba, 0xbe];
    if cfg!(target_os = "macos") {
        mach_o
    } else if cfg!(target_os = "linux") {
        elf
    } else {
        true
    }
}

#[test]
fn an_oracle_for_another_system_is_not_run() {
    let elf = *b"\x7fELF";
    let mach_o = [0xcf, 0xfa, 0xed, 0xfe];
    if cfg!(target_os = "macos") {
        assert!(is_native(mach_o) && !is_native(elf));
    }
    if cfg!(target_os = "linux") {
        assert!(is_native(elf) && !is_native(mach_o));
    }
    // A shell script, on either system, is not a compiled oracle.
    if cfg!(any(target_os = "macos", target_os = "linux")) {
        assert!(!is_native(*b"#!/b"));
    }
    assert!(!runs_here(std::path::Path::new("/no/such/oracle")));
}

/// Whether `oracle` was built before some `*.agda` file in `spec` last
/// changed.
fn older_than_spec(oracle: &std::path::Path, spec: &std::path::Path) -> bool {
    let built = match std::fs::metadata(oracle).and_then(|m| m.modified()) {
        Ok(t) => t,
        Err(_) => return false,
    };
    std::fs::read_dir(spec)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "agda"))
        .filter_map(|e| e.metadata().and_then(|m| m.modified()).ok())
        .any(|t| t > built)
}

#[test]
fn an_oracle_older_than_the_spec_is_stale() {
    use std::time::{Duration, SystemTime};
    let dir = tempfile::tempdir().expect("temp dir");
    let at = |name: &str, secs: u64| {
        let p = dir.path().join(name);
        let f = std::fs::File::create(&p).expect("file");
        f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .expect("time");
        p
    };
    let oracle = at("Main", 2_000_000);
    at("Layers.agda", 1_000_000);
    at("notes.txt", 3_000_000);
    assert!(
        !older_than_spec(&oracle, dir.path()),
        "built after the spec"
    );
    at("Panel.agda", 3_000_000);
    assert!(
        older_than_spec(&oracle, dir.path()),
        "the spec changed since"
    );
}

fn oracle() -> Option<&'static Mutex<Oracle>> {
    static O: OnceLock<Option<Mutex<Oracle>>> = OnceLock::new();
    O.get_or_init(|| Oracle::start().map(Mutex::new)).as_ref()
}

fn ask(query: &str) -> Value {
    oracle()
        .expect("oracle running")
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .ask(query)
}

macro_rules! need_oracle {
    () => {
        if oracle().is_none() {
            eprintln!("spec oracle not built (make oracle): skipped");
            return;
        }
    };
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .expect("a JSON array")
        .iter()
        .map(|s| s.as_str().expect("a string").to_string())
        .collect()
}

/// The layer events the harness drives (spec/Layers.agda).
const LAYER_EVENTS: [&str; 39] = [
    "new",
    "dup",
    "delete",
    "up",
    "down",
    "merge",
    "flatten",
    "select:",
    "toggle:",
    "rename:",
    "opacity:",
    "blend:",
    "adj:",
    "setadj:",
    "look:",
    "mask",
    "delmask",
    "invmask",
    "refine:",
    "text",
    "settext:",
    "offset:",
    "paint:",
    "match:",
    "geometry:",
    "generate",
    "move:",
    "lock:",
    "clip",
    "group",
    "ungroup",
    "fold:",
    "transform:",
    "bits:",
    "style",
    "editstyle:",
    "rmstyle",
    "clearstyles",
    "paste:",
];

/// The harness's drivers use exactly these event spellings.
const HISTORY_EVENTS: [&str; 4] = ["edit:", "fail", "undo", "redo"];

#[test]
fn vocabulary_matches_the_spec() {
    need_oracle!();
    let v = ask("vocab");
    let modes: Vec<String> = Combine::ALL.iter().map(|c| c.name().to_string()).collect();
    assert_eq!(
        strings(&v["modes"]),
        modes,
        "selection modes differ from spec/Selection.agda"
    );
    assert_eq!(
        strings(&v["history_events"]),
        HISTORY_EVENTS,
        "history events differ from spec/History.agda"
    );
    let panel: Vec<String> = super::shell::PanelEvent::TAGS
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        strings(&v["panel_events"]),
        panel,
        "panel events differ from spec/Panel.agda"
    );
    assert_eq!(
        strings(&v["layer_events"]),
        LAYER_EVENTS,
        "layer events differ from spec/Layers.agda"
    );
    assert_eq!(
        strings(&v["assistant_events"]),
        crate::assistant::policy::TAGS,
        "assistant events differ from spec/Assistant.agda"
    );
}

// ---------------------------------------------------------------- assistant

fn arb_assistant_events() -> impl Strategy<Value = Vec<crate::assistant::policy::Event>> {
    use crate::assistant::policy::Event;
    let label = prop_oneof![Just("A".to_string()), Just("B".to_string())];
    let ev = prop_oneof![
        2 => label.clone().prop_map(|l| Event::Edit(vec![l])),
        1 => (label.clone(), label.clone()).prop_map(|(a, b)| Event::Edit(vec![a, b])),
        3 => label.prop_map(|l| Event::Adjust(vec![l])),
        1 => Just(Event::Fail),
        2 => Just(Event::Check),
        3 => Just(Event::Answer),
        1 => Just(Event::Heard),
    ];
    proptest::collection::vec(ev, 0..len(14))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(300), ..ProptestConfig::default() })]

    /// The assistant's loop (docs/requirements/assistant.md, AS-6, AS-20):
    /// the record, the pending check and the accepted answer are what
    /// spec/Assistant.agda gives.
    #[test]
    fn the_assistant_loop_follows_the_spec(evs in arb_assistant_events()) {
        if oracle().is_none() { return Ok(()); }
        use crate::assistant::policy::Policy;
        let mut p = Policy::default();
        let mut q = String::from("assistant");
        for e in &evs {
            for w in Policy::words(e) {
                q.push(' ');
                q.push_str(&w);
            }
            p.step(e.clone());
        }
        let want = ask(&q);
        let got = serde_json::json!({"record": p.record, "pending": p.pending, "answered": p.answered});
        prop_assert_eq!(got, want, "after {}", q);
    }
}

// ---------------------------------------------------------------- selection

fn bits(b: &[bool]) -> String {
    b.iter().map(|&x| if x { '1' } else { '0' }).collect()
}

fn mask(b: &[bool]) -> Mask {
    Mask {
        w: b.len(),
        h: 1,
        data: b.iter().map(|&x| if x { 255 } else { 0 }).collect(),
    }
}

fn sel_text(m: Option<&Mask>) -> String {
    match m {
        None => "whole".into(),
        Some(m) => bits(&m.data.iter().map(|&v| v >= 128).collect::<Vec<_>>()),
    }
}

/// A current selection: none, or a row with at least one selected pixel
/// (an empty selection is "none" in the spec and the code).
fn arb_case() -> impl Strategy<Value = (Option<Vec<bool>>, Vec<bool>, usize)> {
    (1usize..=16).prop_flat_map(|n| {
        let some = proptest::collection::vec(any::<bool>(), n)
            .prop_filter("selects something", |b| b.contains(&true));
        (
            proptest::option::of(some),
            proptest::collection::vec(any::<bool>(), n),
            0usize..4,
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(400), ..ProptestConfig::default() })]

    #[test]
    fn engine_selection_combines_as_specified((cur, shape, m) in arb_case()) {
        if oracle().is_none() { return Ok(()); }
        let how = Combine::ALL[m];
        let cur_txt = cur.as_deref().map_or("whole".to_string(), bits);
        let want = ask(&format!("combine {cur_txt} {} {}", how.name(), bits(&shape)))["sel"].as_str().unwrap().to_string();
        let got = workspace::combine(cur.as_deref().map(mask), mask(&shape), how, 0);
        prop_assert_eq!(sel_text(got.as_ref()), want, "engine combine({}, {}, {})", cur_txt, how.name(), bits(&shape));
    }

    #[test]
    fn engine_selection_inverts_as_specified(cur in proptest::option::of(proptest::collection::vec(any::<bool>(), 1..16).prop_filter("selects something", |b| b.contains(&true)))) {
        if oracle().is_none() { return Ok(()); }
        let cur_txt = cur.as_deref().map_or("whole".to_string(), bits);
        let want = ask(&format!("invert {cur_txt}"))["sel"].as_str().unwrap().to_string();
        let got = workspace::invert(cur.as_deref().map(mask));
        prop_assert_eq!(sel_text(got.as_ref()), want, "engine invert({})", cur_txt);
    }
}

// ------------------------------------------------------------------ history

#[derive(Clone, Debug)]
enum Ev {
    Edit(u8),
    Fail,
    Undo,
    Redo,
}

fn arb_events() -> impl Strategy<Value = Vec<Ev>> {
    // Long enough to pass the 50-step limit.
    proptest::collection::vec(
        prop_oneof![
            6 => (0u8..8).prop_map(Ev::Edit),
            1 => Just(Ev::Fail),
            3 => Just(Ev::Undo),
            2 => Just(Ev::Redo),
        ],
        0..len(140),
    )
}

fn history_query(evs: &[Ev]) -> String {
    let mut q = String::from("history");
    for e in evs {
        q.push(' ');
        q.push_str(&match e {
            Ev::Edit(k) => format!("edit:L{k}"),
            Ev::Fail => "fail".into(),
            Ev::Undo => "undo".into(),
            Ev::Redo => "redo".into(),
        });
    }
    q
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(200), ..ProptestConfig::default() })]

    #[test]
    fn engine_history_is_as_specified(evs in arb_events()) {
        if oracle().is_none() { return Ok(()); }
        let want = ask(&history_query(&evs));
        let mut d = Document::new(Image::new(4, 1, [9, 9, 9]), None);
        for (i, e) in evs.iter().enumerate() {
            match e {
                // Edits alternate between pixel changes and selection
                // changes: both are history steps.
                Ev::Edit(k) if i % 2 == 0 => d.commit(&format!("L{k}"), Image::new(4, 1, [*k, i as u8, 0])),
                Ev::Edit(k) => {
                    // A selection different from the current one (an
                    // unchanged selection is no step: see the no-op case).
                    let mut b: Vec<bool> = (0..8).map(|j| (i >> (j % 7)) & 1 == 1).collect();
                    b[7] = true;
                    if d.selection.as_ref().map(|m| &m.data) == Some(&mask(&b).data) {
                        b[0] = !b[0];
                    }
                    let m = mask(&b);
                    d.set_selection(&format!("L{k}"), Some(Mask { w: 4, h: 2, data: m.data }));
                }
                Ev::Fail => assert!(d.apply("no_such_operation", &serde_json::Map::new(), &catalog::Images::new(), Default::default()).is_err()),
                Ev::Undo => { d.undo(); }
                Ev::Redo => { d.redo(); }
            }
        }
        let done: Vec<String> = d.history.clone();
        prop_assert_eq!(done, strings(&want["done"]), "engine done steps after {}", history_query(&evs));
        prop_assert_eq!(d.undone(), strings(&want["undone"]), "engine redo steps after {}", history_query(&evs));
    }
}

// ------------------------------------------------------------- app side

fn app_sel_text(s: Option<&Selection>) -> String {
    sel_text(s.map(|s| &s.mask))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(400), ..ProptestConfig::default() })]

    /// The desktop app's own selection model (marquee.rs): replace, add and
    /// subtract (it has no intersect tool).
    #[test]
    fn app_selection_combines_as_specified((cur, shape, m) in arb_case()) {
        if oracle().is_none() { return Ok(()); }
        let (how, app) = [
            (Combine::Replace, marquee::Combine::Replace),
            (Combine::Add, marquee::Combine::Add),
            (Combine::Subtract, marquee::Combine::Subtract),
            (Combine::Subtract, marquee::Combine::Subtract),
        ][m];
        let cur_txt = cur.as_deref().map_or("whole".to_string(), bits);
        let want = ask(&format!("combine {cur_txt} {} {}", how.name(), bits(&shape)))["sel"].as_str().unwrap().to_string();
        let old = cur.as_deref().and_then(|b| Selection::new(mask(b), AreaKind::Rect, false));
        let got = Selection::combine(old.as_ref(), mask(&shape), AreaKind::Rect, false, app);
        prop_assert_eq!(app_sel_text(got.as_ref()), want, "app combine({}, {}, {})", cur_txt, how.name(), bits(&shape));
    }

    #[test]
    fn app_selection_inverts_as_specified(cur in proptest::option::of(proptest::collection::vec(any::<bool>(), 1..16).prop_filter("selects something", |b| b.contains(&true)))) {
        if oracle().is_none() { return Ok(()); }
        let cur_txt = cur.as_deref().map_or("whole".to_string(), bits);
        let want = ask(&format!("invert {cur_txt}"))["sel"].as_str().unwrap().to_string();
        let old = cur.as_deref().and_then(|b| Selection::new(mask(b), AreaKind::Rect, false));
        let got = old.as_ref().and_then(Selection::inverted);
        prop_assert_eq!(app_sel_text(got.as_ref()), want, "app invert({})", cur_txt);
    }
}

#[derive(Clone, Debug)]
enum AppEv {
    Pixels(u8),
    Select(u8),
    /// A selection command that changes nothing: no step (spec: fail).
    SameSelection,
    Fail,
    Undo,
    Redo,
}

fn arb_app_events() -> impl Strategy<Value = Vec<AppEv>> {
    proptest::collection::vec(
        prop_oneof![
            3 => (0u8..8).prop_map(AppEv::Pixels),
            3 => (0u8..8).prop_map(AppEv::Select),
            1 => Just(AppEv::SameSelection),
            1 => Just(AppEv::Fail),
            3 => Just(AppEv::Undo),
            2 => Just(AppEv::Redo),
        ],
        0..len(140),
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(200), ..ProptestConfig::default() })]

    /// The desktop app's document (doc.rs), driven the way the app drives
    /// it: pixel steps, selection steps, failed jobs (step recorded, then
    /// dropped), and selection commands that change nothing.
    #[test]
    fn app_history_is_as_specified(evs in arb_app_events()) {
        if oracle().is_none() { return Ok(()); }
        let mut q = String::from("history");
        let mut d = Doc::new(1, "t".into(), None, Image::new(8, 1, [0, 0, 0]));
        let mut n = 0u32;
        for e in &evs {
            n += 1;
            match e {
                AppEv::Pixels(k) => {
                    d.push_undo(&format!("L{k}"));
                    d.set_image(Image::new(8, 1, [*k, n as u8, (n >> 8) as u8]));
                    q.push_str(&format!(" edit:L{k}"));
                }
                AppEv::Select(k) => {
                    // A selection different from the current one.
                    let cur = d.selection.as_ref().map(|s| s.mask.data.clone());
                    let mut b: Vec<bool> = (0..8).map(|i| (n >> (i % 6)) & 1 == 1).collect();
                    b[7] = true;
                    if cur.as_ref() == Some(&mask(&b).data) {
                        b[0] = !b[0];
                    }
                    d.change_selection(&format!("L{k}"), Selection::new(mask(&b), AreaKind::Rect, false));
                    q.push_str(&format!(" edit:L{k}"));
                }
                AppEv::SameSelection => {
                    // App::set_selection records nothing when nothing changes.
                    q.push_str(" fail");
                }
                AppEv::Fail => {
                    d.push_undo("Failed");
                    d.drop_last_undo();
                    q.push_str(" fail");
                }
                AppEv::Undo => { d.undo(); q.push_str(" undo"); }
                AppEv::Redo => { d.redo(); q.push_str(" redo"); }
            }
        }
        let want = ask(&q);
        prop_assert_eq!(d.history(), strings(&want["done"]), "app done steps after {}", q);
        prop_assert_eq!(d.redo_history(), strings(&want["undone"]), "app redo steps after {}", q);
    }
}

fn arb_panel_events() -> impl Strategy<Value = Vec<PanelEvent>> {
    proptest::collection::vec(
        prop_oneof![
            (0u8..4).prop_map(|k| PanelEvent::Open(format!("op{k}"))),
            Just(PanelEvent::Apply),
            Just(PanelEvent::ApplyFailed),
            Just(PanelEvent::Cancel),
            Just(PanelEvent::Escape),
            Just(PanelEvent::SwitchImage),
            Just(PanelEvent::TogglePin),
        ],
        0..len(40),
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(300), ..ProptestConfig::default() })]

    #[test]
    fn panel_is_as_specified(pinned in any::<bool>(), evs in arb_panel_events()) {
        if oracle().is_none() { return Ok(()); }
        let mut q = format!("panel {}", if pinned { 1 } else { 0 });
        let mut s = PanelState { current: None, pinned };
        for e in &evs {
            q.push(' ');
            q.push_str(&match e {
                PanelEvent::Open(o) => format!("open:{o}"),
                PanelEvent::Apply => "apply".into(),
                PanelEvent::ApplyFailed => "apply-failed".into(),
                PanelEvent::Cancel => "cancel".into(),
                PanelEvent::Escape => "escape".into(),
                PanelEvent::SwitchImage => "switch".into(),
                PanelEvent::TogglePin => "pin".into(),
            });
            s = panel_step(s, e);
        }
        let want = ask(&q);
        prop_assert_eq!(s.current.as_deref(), want["open"].as_str(), "panel open after {}", q);
        prop_assert_eq!(s.pinned, want["pinned"].as_bool().unwrap(), "panel pin after {}", q);
    }
}

// ------------------------------------------------------------------ layers

#[derive(Clone, Debug)]
enum LEv {
    New,
    Dup,
    Delete,
    Up,
    Down,
    Merge,
    Flatten,
    Select(usize),
    Toggle(usize),
}

fn arb_layer_events() -> impl Strategy<Value = Vec<LEv>> {
    proptest::collection::vec(
        prop_oneof![
            3 => Just(LEv::New),
            2 => Just(LEv::Dup),
            2 => Just(LEv::Delete),
            2 => Just(LEv::Up),
            2 => Just(LEv::Down),
            2 => Just(LEv::Merge),
            1 => Just(LEv::Flatten),
            2 => (0usize..7).prop_map(LEv::Select),
            2 => (0usize..7).prop_map(LEv::Toggle),
        ],
        0..len(60),
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(300), ..ProptestConfig::default() })]

    /// The engine's layer stack has the structure spec/Layers.agda gives,
    /// and its "changed" answers count the history steps the spec counts.
    #[test]
    fn layer_structure_is_as_specified(evs in arb_layer_events()) {
        if oracle().is_none() { return Ok(()); }
        use crate::engine::layers::Stack;
        let mut st = Stack::new(Image::new(3, 2, [50, 60, 70]));
        let mut q = String::from("layers");
        let mut steps = 0;
        for e in &evs {
            let (word, changed, is_step) = match e {
                LEv::New => ("new".to_string(), st.new_layer(), true),
                LEv::Dup => ("dup".to_string(), st.duplicate(), true),
                LEv::Delete => ("delete".to_string(), st.delete(), true),
                LEv::Up => ("up".to_string(), st.move_up(), true),
                LEv::Down => ("down".to_string(), st.move_down(), true),
                LEv::Merge => ("merge".to_string(), st.merge_down(), true),
                LEv::Flatten => ("flatten".to_string(), st.flatten(), true),
                LEv::Select(k) => (format!("select:{k}"), st.select(*k), false),
                LEv::Toggle(k) => (format!("toggle:{k}"), st.toggle(*k), false),
            };
            if changed && is_step {
                steps += 1;
            }
            q.push(' ');
            q.push_str(&word);
        }
        let want = ask(&q);
        let ids: Vec<u64> = st.layers.iter().map(|l| l.id).collect();
        let want_ids: Vec<u64> = want["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
        prop_assert_eq!(ids, want_ids, "layer order after {}", q);
        let vis: Vec<bool> = st.layers.iter().map(|l| l.visible).collect();
        let want_vis: Vec<bool> = want["visible"].as_array().unwrap().iter().map(|v| v.as_bool().unwrap()).collect();
        prop_assert_eq!(vis, want_vis, "visibility after {}", q);
        prop_assert_eq!(st.active as u64, want["active"].as_u64().unwrap(), "active layer after {}", q);
        prop_assert_eq!(steps, want["steps"].as_u64().unwrap(), "history steps after {}", q);
    }
}

/// The number spec/Layers.agda's `blendIndex` gives a blend mode: the
/// original eighteen in their order, Pass Through, then the ones added since.
fn spec_blend_index(m: crate::engine::blend::BlendMode) -> usize {
    use crate::engine::blend::BlendMode as B;
    [
        B::Normal,
        B::Darken,
        B::Multiply,
        B::ColorBurn,
        B::Lighten,
        B::Screen,
        B::ColorDodge,
        B::Add,
        B::Overlay,
        B::SoftLight,
        B::HardLight,
        B::Difference,
        B::Exclusion,
        B::Subtract,
        B::Hue,
        B::Saturation,
        B::Color,
        B::Luminosity,
        B::PassThrough,
        B::LinearLight,
        B::LinearBurn,
        B::DarkerColor,
        B::LighterColor,
        B::VividLight,
        B::PinLight,
        B::HardMix,
        B::Divide,
    ]
    .iter()
    .position(|x| *x == m)
    .expect("every blend mode has a place in the spec")
}

/// Every layer command, as the spec event it is; exhaustive on purpose (no
/// `_` arm): a new `LayerCmd` does not compile until the spec covers it.
/// `d`: the content outside the spec's model changed; `sel`: a selection
/// was given.
fn spec_word(cmd: &crate::engine::layers::LayerCmd, d: bool, sel: bool) -> String {
    use crate::engine::layers::LayerCmd as C;
    let b = |x: bool| if x { 1 } else { 0 };
    match cmd {
        C::New => "new".into(),
        // The same stack change as a new layer (spec/Layers.agda).
        C::Paste { .. } => "new".into(),
        C::Duplicate => "dup".into(),
        C::Delete => "delete".into(),
        C::MoveUp => "up".into(),
        C::MoveDown => "down".into(),
        C::MoveTo(k) => format!("move:{k}"),
        C::MergeDown => "merge".into(),
        C::Flatten => "flatten".into(),
        C::Select(k) => format!("select:{k}"),
        C::Toggle(k) => format!("toggle:{k}"),
        C::Rename(_) => format!("rename:{}", b(d)),
        C::Opacity(o) => format!("opacity:{o}"),
        C::Blend(m) => format!("blend:{}", spec_blend_index(*m)),
        C::AddAdjustment { .. } => format!("adj:{}", b(sel)),
        C::SetAdjustment(_) => format!("setadj:{}", b(d)),
        C::AddLook { steps, .. } => format!("look:{}:{}", steps.len(), b(sel)),
        C::MaskFromSelection => "mask".into(),
        C::DeleteMask => "delmask".into(),
        C::InvertMask => "invmask".into(),
        C::RefineMask(_) | C::HardenMask => format!("refine:{}", b(d)),
        C::MatchBelow(_) => format!("match:{}", b(d)),
        C::NewText(_) => "text".into(),
        C::SetText(_) => format!("settext:{}", b(d)),
        C::Offset(dx, dy) => format!("offset:{}", b(*dx != 0 || *dy != 0)),
        // L-61: as a move, what it does is told by the transform itself.
        C::Transform(t) => format!("transform:{}:{}", t.shape().name(), b(!t.is_identity())),
        C::Place { .. } => "generate".into(),
        C::Lock(k) => format!("lock:{}", k.name()),
        C::Clip => "clip".into(),
        C::Group => "group".into(),
        C::Ungroup => "ungroup".into(),
        C::Fold(k) => format!("fold:{k}"),
        // L-130 to L-135: the number of styles is modeled, the settings
        // are `d`.
        C::AddStyle(_) => "style".into(),
        C::EditStyle(_) => format!("editstyle:{}", b(d)),
        C::RemoveStyle(_) => "rmstyle".into(),
        C::ClearStyles => "clearstyles".into(),
        C::PasteStyles(v) => format!(
            "paste:{}:{}",
            crate::engine::styles::one_of_each(v).len(),
            b(d)
        ),
        C::SetBits(bits) => format!(
            "bits:{}",
            match bits {
                crate::depth::Bits::B8 => 0,
                crate::depth::Bits::B16 => 1,
                crate::depth::Bits::B32 => 2,
            }
        ),
    }
}

/// What the spec does not model, folded into a number: names, pixels (at
/// every depth), coverage, masks, text and adjustment parameters.
fn content_of(st: &crate::engine::layers::Stack) -> u64 {
    use crate::engine::layers::Content;
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (st.w, st.h).hash(&mut h);
    for l in &st.layers {
        l.name.hash(&mut h);
        match &l.content {
            Content::Pixels { img, alpha } => {
                img.px.hash(&mut h);
                alpha.data.hash(&mut h);
            }
            Content::Adjustment { op, params } => {
                op.hash(&mut h);
                Value::Object(params.clone()).to_string().hash(&mut h);
            }
            Content::Group => "group".hash(&mut h),
        }
        // What a 16 or 32-bit layer holds beyond its 8-bit view: a change
        // there (a turn of a picture that clamps to black) is a change.
        if let Some(d) = l.fractions() {
            d.lo.hash(&mut h);
        }
        if let Some(light) = l.light() {
            for p in &light.px {
                p.map(|c| c.to_bits()).hash(&mut h);
            }
        }
        l.mask.as_ref().map(|m| &m.data).hash(&mut h);
        // The styles' settings (their number is modeled).
        for s in &l.styles {
            s.to_json().to_string().hash(&mut h);
        }
        l.text
            .as_ref()
            .map(|t| t.to_json().to_string())
            .hash(&mut h);
    }
    h.finish()
}

/// The modeled attributes, as the oracle prints them.
fn modeled(st: &crate::engine::layers::Stack) -> Value {
    use crate::engine::layers::Content;
    let kind = |l: &crate::engine::layers::Layer| match (&l.content, &l.text) {
        (Content::Group, _) => "group",
        (Content::Adjustment { .. }, _) => "adjustment",
        (Content::Pixels { .. }, Some(_)) => "text",
        (Content::Pixels { .. }, None) => "pixels",
    };
    serde_json::json!({
        "ids": st.layers.iter().map(|l| l.id).collect::<Vec<_>>(),
        "visible": st.layers.iter().map(|l| l.visible).collect::<Vec<_>>(),
        "kinds": st.layers.iter().map(kind).collect::<Vec<_>>(),
        "masked": st.layers.iter().map(|l| l.mask.is_some()).collect::<Vec<_>>(),
        "opacity": st.layers.iter().map(|l| l.opacity).collect::<Vec<_>>(),
        "blend": st.layers.iter().map(|l| spec_blend_index(l.blend)).collect::<Vec<_>>(),
        "locks": st.layers.iter().map(|l| {
            let k = l.lock;
            [(k.alpha, 'a'), (k.image, 'p'), (k.position, 'm'), (k.all, 'A')]
                .iter()
                .map(|(on, c)| if *on { *c } else { '-' })
                .collect::<String>()
        }).collect::<Vec<_>>(),
        "clipped": st.layers.iter().map(|l| l.clipped).collect::<Vec<_>>(),
        "depth": st.layers.iter().map(|l| l.depth).collect::<Vec<_>>(),
        "expanded": st.layers.iter().map(|l| l.expanded).collect::<Vec<_>>(),
        "bits": st.layers.iter().map(|l| match l.bits() {
            crate::depth::Bits::B8 => 0,
            crate::depth::Bits::B16 => 1,
            crate::depth::Bits::B32 => 2,
        }).collect::<Vec<_>>(),
        "styles": st.layers.iter().map(|l| l.styles.len()).collect::<Vec<_>>(),
        "active": st.active,
    })
}

/// What the property does to both documents.
#[derive(Clone, Debug)]
enum DEv {
    /// A layer command; `sel`: with a selection.
    Cmd(crate::engine::layers::LayerCmd, bool),
    /// A pixel edit of the active layer: invert, or the identity levels.
    Paint(bool),
    /// Geometry: a half turn, or a turn by 0 degrees.
    Geometry(bool),
    /// A layer style command, made into a layer command from the layer's
    /// styles as they are when it runs (an absent kind to add, a present
    /// one to remove or change).
    Style(StyleOp),
}

/// The layer style commands the property draws (L-131 to L-135).
#[derive(Clone, Copy, Debug)]
enum StyleOp {
    Add,
    /// Change the first style (`true`: its size differs; else the same).
    Edit(bool),
    Remove,
    Clear,
    /// Paste this many styles (`true`: the first has another size).
    Paste(u8, bool),
}

/// The layer command a style op is, for the active layer as it is now.
fn style_cmd(op: StyleOp, st: &crate::engine::layers::Stack) -> crate::engine::layers::LayerCmd {
    use crate::engine::layers::LayerCmd as C;
    use crate::engine::styles::{LayerStyle, StyleKind};
    let have = &st.active_layer().styles;
    match op {
        StyleOp::Add => C::AddStyle(
            StyleKind::ALL
                .into_iter()
                .find(|k| !have.iter().any(|s| s.kind == *k))
                // All eight there: any kind, which is refused as the spec's
                // eighth-plus-one is.
                .unwrap_or(StyleKind::DropShadow),
        ),
        StyleOp::Edit(change) => {
            let mut s = have
                .first()
                .cloned()
                .unwrap_or_else(|| LayerStyle::new(StyleKind::Stroke));
            if change {
                let size = s.params.get("size").and_then(Value::as_i64).unwrap_or(3);
                s.params.insert("size".into(), serde_json::json!(size + 1));
            }
            C::EditStyle(s)
        }
        StyleOp::Remove => C::RemoveStyle(have.first().map_or(StyleKind::DropShadow, |s| s.kind)),
        StyleOp::Clear => C::ClearStyles,
        StyleOp::Paste(n, change) => {
            let mut v: Vec<LayerStyle> = StyleKind::ALL
                .into_iter()
                .take(n as usize)
                .map(LayerStyle::new)
                .collect();
            if change && let Some(s) = v.first_mut() {
                s.params.insert("size".into(), serde_json::json!(11));
            }
            C::PasteStyles(v)
        }
    }
}

fn arb_doc_events() -> impl Strategy<Value = Vec<DEv>> {
    use crate::engine::blend::BlendMode;
    use crate::engine::layers::LayerCmd as C;
    use crate::text::TextSpec;
    let text = |t: &str| TextSpec {
        text: t.into(),
        size: 2.0,
        ..TextSpec::default()
    };
    let words = ["A", "B"];
    let cmd = prop_oneof![
        3 => Just(C::New),
        2 => Just(C::Duplicate),
        2 => Just(C::Delete),
        2 => Just(C::MoveUp),
        2 => Just(C::MoveDown),
        2 => (0usize..7).prop_map(C::MoveTo),
        2 => Just(C::MergeDown),
        1 => Just(C::Flatten),
        2 => (0usize..7).prop_map(C::Select),
        2 => (0usize..7).prop_map(C::Toggle),
        1 => (0usize..2).prop_map(move |k| C::Rename(format!("Layer {k}"))),
        1 => (0u8..150).prop_map(C::Opacity),
        1 => (0usize..BlendMode::ALL.len()).prop_map(|i| C::Blend(BlendMode::ALL[i])),
        2 => Just(C::AddAdjustment { op: "invert", params: Map::new() }),
        2 => (0usize..2).prop_map(|g| {
            let mut p = Map::new();
            p.insert("gamma".into(), serde_json::json!(1.0 + g as f64));
            C::SetAdjustment(p)
        }),
        1 => (0usize..3).prop_map(|n| C::AddLook {
            name: "L".into(),
            steps: vec![("invert", Map::new()); n],
        }),
        2 => Just(C::MaskFromSelection),
        1 => Just(C::DeleteMask),
        1 => Just(C::InvertMask),
        1 => Just(C::RefineMask(2)),
        1 => Just(C::HardenMask),
        1 => Just(C::MatchBelow(80)),
        2 => (0usize..2).prop_map(move |k| C::NewText(text(words[k]))),
        2 => (0usize..2).prop_map(move |k| C::SetText(text(words[k]))),
        2 => (-1i64..=1, -1i64..=1).prop_map(|(x, y)| C::Offset(x, y)),
        // L-61: a move by a half pixel, a proportional scale, a turn, a
        // free scale and the identity.
        3 => (0usize..5).prop_map(|k| {
            use crate::ops::transform::Affine;
            C::Transform(match k {
                0 => Affine::moved(0.5, 0.0),
                1 => Affine { sx: 2.0, sy: 2.0, ..Affine::IDENTITY },
                2 => Affine { degrees: 90.0, ..Affine::IDENTITY },
                3 => Affine { sx: 1.0, sy: 0.5, ..Affine::IDENTITY },
                _ => Affine::IDENTITY,
            })
        }),
        3 => (0usize..4).prop_map(|k| C::Lock(crate::engine::layers::LockKind::ALL[k])),
        4 => Just(C::Clip),
        4 => Just(C::Group),
        3 => Just(C::Ungroup),
        2 => (0usize..7).prop_map(C::Fold),
        // L-114: Image › Mode.
        3 => (0usize..3).prop_map(|k| C::SetBits(
            [crate::depth::Bits::B8, crate::depth::Bits::B16, crate::depth::Bits::B32][k]
        )),
        1 => Just(C::Blend(BlendMode::PassThrough)),
        2 => Just(C::Place {
            img: Image::new(2, 2, [1, 2, 3]),
            alpha: Mask::full(2, 2),
            at: (1, 0),
            prompt: "p".into(),
        }),
    ];
    proptest::collection::vec(
        prop_oneof![
            8 => (cmd, any::<bool>()).prop_map(|(c, s)| DEv::Cmd(c, s)),
            1 => any::<bool>().prop_map(DEv::Paint),
            1 => any::<bool>().prop_map(DEv::Geometry),
            4 => prop_oneof![
                3 => Just(StyleOp::Add),
                2 => any::<bool>().prop_map(StyleOp::Edit),
                2 => Just(StyleOp::Remove),
                1 => Just(StyleOp::Clear),
                2 => (0u8..=9, any::<bool>()).prop_map(|(n, c)| StyleOp::Paste(n, c)),
            ].prop_map(DEv::Style),
        ],
        0..len(40),
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(300), ..ProptestConfig::default() })]

    /// Every layer command, pixel edit and geometric change, on every kind
    /// of layer, in both documents (the app's tabs and the engine's, which
    /// agents and pixtorium-mcp use): the layers, their kinds, masks,
    /// opacity and blend modes, the active layer and the history steps are
    /// the ones spec/Layers.agda gives; undoing them all restores the
    /// original image.
    #[test]
    fn documents_layer_as_specified(evs in arb_doc_events()) {
        if oracle().is_none() { return Ok(()); }
        let mut img = Image::new(4, 3, [50, 60, 70]);
        img.set(0, 0, [200, 10, 10]);
        let sel = {
            let mut m = Mask::empty(4, 3);
            m.data[..6].fill(255);
            m
        };
        let mut app = crate::ui::doc::Doc::new(1, "t".into(), None, img.clone());
        let mut eng = crate::engine::Document::new(img.clone(), None);
        let images = catalog::Images::new();
        let mut q = String::from("layers");
        for e in &evs {
            let (before_app, before_eng) = (content_of(&app.current_stack()), content_of(&eng.stack));
            let word = match e {
                DEv::Cmd(cmd, with_sel) => {
                    // Refusals are errors to agents and change nothing.
                    let _ = app.layer_command(cmd, with_sel.then_some(&sel));
                    eng.selection = with_sel.then(|| sel.clone());
                    let _ = eng.layer(cmd);
                    eng.selection = None;
                    let d = content_of(&app.current_stack()) != before_app;
                    prop_assert_eq!(d, content_of(&eng.stack) != before_eng, "app and engine disagree on {:?}", cmd);
                    spec_word(cmd, d, *with_sel)
                }
                DEv::Style(op) => {
                    let cmd = style_cmd(*op, &app.current_stack());
                    let _ = app.layer_command(&cmd, None);
                    let _ = eng.layer(&cmd);
                    let d = content_of(&app.current_stack()) != before_app;
                    prop_assert_eq!(d, content_of(&eng.stack) != before_eng, "app and engine disagree on {:?}", cmd);
                    spec_word(&cmd, d, false)
                }
                DEv::Paint(change) => {
                    let (name, p) = if *change { ("invert", Map::new()) } else { ("levels", Map::new()) };
                    let op = catalog::find(name).unwrap();
                    let _ = app.apply_catalog(op, &p, None, &images, true, Default::default());
                    let _ = eng.apply(name, &p, &images, Default::default());
                    let d = content_of(&app.current_stack()) != before_app;
                    prop_assert_eq!(d, content_of(&eng.stack) != before_eng, "app and engine disagree on paint");
                    format!("paint:{}", if d { 1 } else { 0 })
                }
                DEv::Geometry(change) => {
                    let mut p = Map::new();
                    p.insert("degrees".into(), serde_json::json!(if *change { 180.0 } else { 0.0 }));
                    let name = "rotate";
                    let op = catalog::find(name).unwrap();
                    let _ = app.apply_catalog(op, &p, None, &images, true, Default::default());
                    let _ = eng.apply(name, &p, &images, Default::default());
                    let d = content_of(&app.current_stack()) != before_app;
                    prop_assert_eq!(d, content_of(&eng.stack) != before_eng, "app and engine disagree on geometry");
                    format!("geometry:{}", if d { 1 } else { 0 })
                }
            };
            q.push(' ');
            q.push_str(&word);
        }
        let mut want = ask(&q);
        let steps = want["steps"].as_u64().unwrap() as usize;
        want.as_object_mut().unwrap().remove("steps");
        for (who, st, hist) in [
            ("app", app.current_stack(), app.history().len()),
            ("engine", eng.stack.clone(), eng.history.len()),
        ] {
            prop_assert_eq!(&modeled(&st), &want, "{}: layers after {}", who, q);
            // #677: the History keeps its newest 50 steps (spec/History.agda,
            // `limit`); the layers oracle counts every step.
            prop_assert_eq!(hist, steps.min(HISTORY_LIMIT), "{}: history steps after {}", who, q);
        }
        // The History is first in, first out: past the limit the oldest
        // steps are gone, so exactly HISTORY_LIMIT can be undone and the
        // picture does not come back to how it was opened (#677).
        let (mut a, mut e) = (0, 0);
        while app.undo().is_some() {
            a += 1;
        }
        while eng.undo().is_some() {
            e += 1;
        }
        prop_assert_eq!((a, e), (steps.min(HISTORY_LIMIT), steps.min(HISTORY_LIMIT)), "undone steps after {}", q);
        if steps <= HISTORY_LIMIT {
            prop_assert_eq!(content_of(&app.current_stack()), content_of(&crate::engine::layers::Stack::new(img.clone())));
            prop_assert_eq!(content_of(&eng.stack), content_of(&crate::engine::layers::Stack::new(img)));
        }
    }
}

/// Spec-assurance phase 2: unset, the routine counts and lengths.
#[test]
fn the_routine_run_keeps_its_counts() {
    if std::env::var_os("PIXTORIUM_SPEC_SCALE").is_none() {
        assert_eq!((cases(300), len(140)), (300, 140));
    }
}

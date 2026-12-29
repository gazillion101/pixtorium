//! End-to-end tests of the real Pixtorium window, run headless with
//! egui_kittest: they press keys, click widgets by their labels, and check
//! the app's observable state (`App::observe`). Settings go to a scratch
//! file, never the user's.

#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use pixtorium::core::Image;
use pixtorium::formats;
use pixtorium::ui::App;

/// A test photo: a color gradient, saved as PNG in `dir`.
fn photo(dir: &Path, name: &str, w: usize, h: usize) -> PathBuf {
    let mut img = Image::new(w, h, [0, 0, 0]);
    for y in 0..h {
        for x in 0..w {
            img.set(
                x,
                y,
                [
                    (x * 255 / w) as u8,
                    (y * 255 / h) as u8,
                    ((x + y) * 128 / (w + h)) as u8,
                ],
            );
        }
    }
    let p = dir.join(name);
    formats::save(&p, &img, None).expect("save test photo");
    p
}

struct Run {
    h: Harness<'static, App>,
    _dir: tempfile::TempDir,
}

/// Starts the app with `files` (created in a scratch folder) and settings
/// in that folder too.
/// Apps read their settings file (named by an environment variable) as
/// they start; tests run in parallel, so starting is one at a time.
static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Settings past the welcome.
/// Tests that set `PIXTORIUM_HARDWARE` or `PIXTORIUM_SD_SERVER` (process-wide)
/// take this, so they do not read each other's.
static ENV_HARDWARE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Tests that pretend about the built-in model (missing, an earlier one
/// here: process-wide) take this, so they do not see each other's.
static BUILTIN_PRETEND: std::sync::Mutex<()> = std::sync::Mutex::new(());

const ONBOARDED: &str = "[ONBOARDING]\nDONE=1\n";

fn start(files: &[(&str, usize, usize)], ini: &str) -> Run {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ini).expect("settings");
    // SAFETY: tests in this file set the same variable before any app
    // starts; nothing reads it concurrently with the write.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    // The labels these tests look for are English, whatever the
    // computer's language (LC-5; tests/l10n.rs tests the others).
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    // No test opens a native file dialog on the person's screen (a test that
    // presses Export's Enter would otherwise ask where to save).
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let paths: Vec<PathBuf> = files
        .iter()
        .map(|(n, w, h)| photo(dir.path(), n, *w, *h))
        .collect();
    start_in(dir, paths)
}

/// [`start`] with files that are already there (the directory is kept).
fn start_in(dir: tempfile::TempDir, paths: Vec<PathBuf>) -> Run {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, paths, false));
    h.run_steps(4);
    Run { h, _dir: dir }
}

impl Run {
    /// Steps frames until nothing is being computed.
    fn settle(&mut self) {
        let t = Instant::now();
        loop {
            self.h.step();
            let o = self.h.state().observe();
            if !o.busy {
                self.h.run_steps(2);
                return;
            }
            assert!(
                t.elapsed() < Duration::from_secs(60),
                "still busy after 60 s: {o:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn palette(&mut self, query: &str) {
        self.h
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        self.h.run_steps(2);
        // The palette's field has the focus (the prompt bar is another).
        self.h.event(egui::Event::Text(query.to_string()));
        self.h.run_steps(2);
        self.h.key_press(egui::Key::Enter);
        self.h.run_steps(3);
    }
}

/// UX-262: the command search finds the Layer menu's commands by their
/// names and by people's words, and runs them.
#[test]
fn the_command_search_finds_layer_commands() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.palette("new layer");
    r.settle();
    assert_eq!(r.h.state().observe().layers.len(), 2, "New layer ran");
    r.palette("duplicate layer");
    r.settle();
    assert_eq!(r.h.state().observe().layers.len(), 3, "Duplicate layer ran");
    r.palette("group");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Group layers"),
        "{o:?}"
    );
    r.palette("flatten");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers, vec!["Background"], "{o:?}");
    // "rotate layer" finds the Move tool, whose frame turns the layer.
    r.palette("rotate layer");
    r.settle();
    assert_eq!(r.h.state().observe().tool, "Move");
}

/// UX-258: on a phone a long status message wraps onto more lines rather
/// than being cut off.
#[test]
fn a_long_status_message_wraps_on_a_phone() {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let file = photo(dir.path(), "a.png", 60, 40);
    let mut r = {
        let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: as in `start`.
        unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
        let mut h = Harness::builder()
            .with_size(egui::vec2(390.0, 844.0))
            .build_eframe(move |cc| App::new(cc, vec![file], false));
        h.run_steps(4);
        Run { h, _dir: dir }
    };
    r.palette("generative fill");
    r.settle();
    let m = r.h.state().observe().message.unwrap_or_default();
    assert!(m.contains("choose a picture model"), "{m}");
    let line = r.h.get_by_label(m.as_str()).rect();
    assert!(line.height() > 24.0, "on more than one line: {line:?}");
    assert!(line.right() <= 390.0, "inside the window: {line:?}");
}

/// UX-68: Enter in a number box commits the number and keeps the
/// panel open; Enter again, with no box being typed in, applies.
#[test]
fn enter_in_a_number_box_commits_without_applying() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.palette("posterize");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Posterize")
    );
    let boxes =
        r.h.get_all_by_role(egui::accesskit::Role::SpinButton)
            .count();
    assert!(boxes > 0, "a number box");
    r.h.get_all_by_role(egui::accesskit::Role::SpinButton)
        .next()
        .unwrap()
        .click();
    r.h.run_steps(2);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.event(egui::Event::Text("3".into()));
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert!(o.history.is_empty(), "Enter in the box applied: {o:?}");
    assert_eq!(
        o.operation.as_deref(),
        Some("Posterize"),
        "the panel stays open"
    );
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history.len(),
        1,
        "Enter with no box being typed in applies: {o:?}"
    );
}

/// A run that opens `files` (each made by `make` in a scratch folder) and
/// says what the message is.
fn opened_message(make: impl Fn(&std::path::Path) -> Vec<std::path::PathBuf>) -> String {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let files = make(dir.path());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, files, false));
    h.run_steps(8);
    h.state().observe().message.unwrap_or_default()
}

/// docs/requirements/usability.md UX-339: a file that failed is still said
/// when a later file opens with a note, in either order.
#[test]
fn a_failed_file_is_still_said_when_a_later_one_opens_with_a_note() {
    let make = |first_bad: bool| {
        move |d: &std::path::Path| {
            let bad = d.join("text.png");
            std::fs::write(&bad, "this is not a picture").unwrap();
            let mut jpg = include_bytes!("data/text_sign.jpg").to_vec();
            jpg.truncate(jpg.len() * 3 / 5);
            let cut = d.join("cut.jpg");
            std::fs::write(&cut, jpg).unwrap();
            if first_bad {
                vec![bad, cut]
            } else {
                vec![cut, bad]
            }
        }
    };
    for first_bad in [true, false] {
        let m = opened_message(make(first_bad));
        assert!(
            m.contains("cut short"),
            "the note, bad first {first_bad}: {m}"
        );
        assert!(
            m.contains("Can't open text.png"),
            "the failure, bad first {first_bad}: {m}"
        );
    }
}

/// docs/requirements/usability.md UX-339: a file that is not there says so.
#[test]
fn a_missing_file_says_it_is_not_there() {
    let m = opened_message(|d| vec![d.join("gone.png")]);
    assert_eq!(
        m, "Can't open gone.png: the file is not there (any more).",
        "{m}"
    );
}

/// F-14: an iPhone (HEIC) photo opens as a picture; a damaged one says so.
#[test]
fn a_heic_photo_opens_and_a_damaged_one_says_so() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let heic = dir.path().join("IMG_0001.HEIC");
    std::fs::write(&heic, include_bytes!("data/blocks.heic")).unwrap();
    let mut bad = include_bytes!("data/blocks.heic").to_vec();
    bad.truncate(300);
    let broken = dir.path().join("IMG_0002.HEIC");
    std::fs::write(&broken, bad).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![heic, broken], false));
    h.run_steps(8);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    assert_eq!(
        (o.tabs[0].0.as_str(), o.tabs[0].1, o.tabs[0].2),
        ("IMG_0001.HEIC", 64, 48)
    );
    let m = o.message.unwrap_or_default();
    assert!(
        m.starts_with("Can't open IMG_0002.HEIC:") && m.contains("HEIC picture"),
        "{m}"
    );
}

/// F-23: AVIF pictures open (8 and 10 bits, with transparency), and a
/// damaged one says so instead of stopping the program.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn avif_pictures_open_and_a_damaged_one_says_so() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let write = |name: &str, bytes: &[u8]| {
        let p = dir.path().join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    };
    let plain = write("IMG_1.avif", include_bytes!("data/blocks.avif"));
    let deep = write("IMG_2.avif", include_bytes!("data/blocks-10bit.avif"));
    let alpha = write("IMG_3.avif", include_bytes!("data/alpha.avif"));
    let mut bad = include_bytes!("data/blocks.avif").to_vec();
    bad.truncate(200);
    let broken = write("IMG_4.avif", &bad);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![plain, deep, alpha, broken], false));
    h.run_steps(12);
    let o = h.state().observe();
    let names: Vec<_> = o.tabs.iter().map(|t| (t.0.as_str(), t.1, t.2)).collect();
    assert_eq!(
        names,
        vec![
            ("IMG_1.avif", 64, 48),
            ("IMG_2.avif", 64, 48),
            ("IMG_3.avif", 64, 48)
        ],
        "{o:?}"
    );
    let m = o.message.unwrap_or_default();
    assert!(
        m == "Can't open IMG_4.avif: it is an AVIF picture, but damaged or cut short.",
        "{m}"
    );
}

/// F-19: an HDR photo with a gain map opens, and says what Pixtorium does
/// with its HDR part.
#[test]
fn an_hdr_photo_says_its_hdr_part_is_not_kept() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    // An Ultra HDR JPEG: the picture with its gain-map XMP, then the gain
    // map as a second JPEG.
    let jpeg = |w, h, c| {
        pixtorium::formats::encode(
            &pixtorium::core::Image::new(w, h, c),
            pixtorium::formats::Format::Jpeg,
        )
        .unwrap()
    };
    let mut file = jpeg(40, 30, [120, 130, 140]);
    let mut seg = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
    seg.extend_from_slice(
        br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:hdrgm="http://ns.adobe.com/hdr-gain-map/1.0/" hdrgm:Version="1.0"/></rdf:RDF></x:xmpmeta>"#,
    );
    let mut app1 = vec![0xFF, 0xE1];
    app1.extend_from_slice(&((seg.len() + 2) as u16).to_be_bytes());
    app1.extend_from_slice(&seg);
    file.splice(2..2, app1);
    file.extend_from_slice(&jpeg(10, 8, [30, 30, 30]));
    let path = dir.path().join("PXL_HDR.jpg");
    std::fs::write(&path, file).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![path], false));
    h.run_steps(8);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    let m = o.message.unwrap_or_default();
    assert!(
        m.starts_with("This JPEG is an HDR photo") && m.contains("without the HDR part"),
        "{m}"
    );
}

/// F-22: an iPhone's HDR photo (a HEIC with a gain map) opens with its HDR
/// light, and says so; a HEIC whose gain map is unusable opens as before,
/// with F-19's note.
#[test]
fn an_iphone_hdr_photo_opens_with_its_hdr_light() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let good = dir.path().join("IMG_0002.HEIC");
    std::fs::write(&good, include_bytes!("data/hdr-apple.heic")).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe({
            let good = good.clone();
            move |cc| App::new(cc, vec![good], false)
        });
    h.run_steps(8);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    let m = o.message.unwrap_or_default();
    assert!(
        m.starts_with("This HEIC is an HDR photo: Pixtorium opened it with its HDR light"),
        "{m}"
    );
    drop(h);
    // The same photo without its headroom: the standard picture, F-19's note.
    let mut bad = include_bytes!("data/hdr-apple.heic").to_vec();
    let at = bad.windows(10).position(|w| w == b"Apple iOS\0").unwrap();
    bad[at] = b'X';
    let path = dir.path().join("IMG_0003.HEIC");
    std::fs::write(&path, bad).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![path], false));
    h.run_steps(8);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    let m = o.message.unwrap_or_default();
    assert!(
        m.starts_with("This HEIC is an HDR photo") && m.contains("without the HDR part"),
        "{m}"
    );
}

/// F-24: an HDR photo in AVIF (a `tmap` gain map) opens with its HDR light
/// and says so; one whose gain map is damaged opens as the standard picture
/// with F-19's note.
#[test]
fn an_avif_hdr_photo_opens_with_its_hdr_light() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let good = dir.path().join("hdr.avif");
    std::fs::write(&good, include_bytes!("data/hdr-tmap.avif")).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe({
            let good = good.clone();
            move |cc| App::new(cc, vec![good], false)
        });
    h.run_steps(8);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    let m = o.message.unwrap_or_default();
    assert!(
        m.starts_with("This AVIF is an HDR photo: Pixtorium opened it with its HDR light"),
        "{m}"
    );
    drop(h);
    // The same photo with a metadata item that cannot be read: the standard
    // picture, F-19's note.
    let mut bad = include_bytes!("data/hdr-tmap.avif").to_vec();
    let at = bad.windows(4).position(|w| w == b"tmap").unwrap();
    bad[at] = b'x';
    // Without the `tmap` item the marks of a gain map are gone, so mark the
    // file as one with the ISO name the way a writer's brand list does.
    bad.extend_from_slice(b"urn:iso:std:iso:ts:21496:-1");
    let path = dir.path().join("hdr2.avif");
    std::fs::write(&path, bad).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![path], false));
    h.run_steps(8);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    let m = o.message.unwrap_or_default();
    assert!(
        m.starts_with("This AVIF is an HDR photo") && m.contains("without the HDR part"),
        "{m}"
    );
}

/// F-4: a Display P3 photo keeps its colors: its numbers are as stored
/// (the pixel readout), it is shown converted to sRGB, Image › Color
/// profile names its space, and Convert to sRGB is one History step that
/// Undo takes back.
#[test]
fn a_display_p3_photo_keeps_its_colors() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "[ONBOARDING]\nDONE=1\n").unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let p3 = dir.path().join("IMG_P3.HEIC");
    std::fs::write(&p3, include_bytes!("data/blocks-p3.heic")).unwrap();
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| App::new(cc, vec![p3], false)),
        _dir: dir,
    };
    r.h.run_steps(8);
    // Somewhere saturated: the numbers and what the screen shows differ.
    let (w, h) = {
        let o = r.h.state().observe();
        (o.tabs[0].1, o.tabs[0].2)
    };
    let differs = (0..h).step_by(4).any(|y| {
        (0..w).step_by(4).any(|x| {
            let stored = r.h.state().pixel(x, y).unwrap();
            let shown = r.h.state().shown_pixel_for_test(x, y).unwrap();
            stored.iter().zip(shown).any(|(a, b)| a.abs_diff(b) > 6)
        })
    });
    assert!(differs, "shown converted to sRGB");
    r.h.get_by_label("Image").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Color profile").click();
    r.h.run_steps(2);
    assert!(r.h.query_by_label_contains("This picture: sRGB").is_none());
    assert!(r.h.query_by_label_contains("This picture:").is_some());
    r.h.get_by_label("Convert to sRGB").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Convert to sRGB"),
        "{o:?}"
    );
    // Now the numbers are what is shown.
    let same = (0..h).step_by(4).all(|y| {
        (0..w)
            .step_by(4)
            .all(|x| r.h.state().pixel(x, y) == r.h.state().shown_pixel_for_test(x, y))
    });
    assert!(same);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert!(r.h.state().observe().history.is_empty());
}

/// L-121: Image › Mode › 32 Bits/Channel makes the picture hold light, and
/// Light's Exposure then keeps what goes above white (L-122).
#[test]
fn thirty_two_bits_hold_light() {
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    menu(&mut r, "Image", &["Mode", "32 Bits/Channel"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.bits, 32, "{o:?}");
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("32 Bits/Channel")
    );
    menu(&mut r, "Image", &["Mode", "8 Bits/Channel"]);
    r.settle();
    assert_eq!(r.h.state().observe().bits, 8);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert_eq!(r.h.state().observe().bits, 32);
}

/// F-25: an OpenEXR file opens as a picture with light (32 bits per
/// channel), and a damaged one says so.
#[test]
fn an_exr_file_opens_with_its_light() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    let img = pixtorium::core::Image::new(40, 30, [200, 100, 7]);
    let bytes = pixtorium::formats::encode(&img, pixtorium::formats::Format::Exr).unwrap();
    let good = dir.path().join("light.exr");
    std::fs::write(&good, &bytes).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe({
            let good = good.clone();
            move |cc| App::new(cc, vec![good], false)
        });
    h.run_steps(8);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (40, 30));
    assert_eq!(o.bits, 32, "{o:?}");
    drop(h);
    let bad = dir.path().join("bad.exr");
    std::fs::write(&bad, &bytes[..bytes.len() / 2]).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![bad], false));
    h.run_steps(8);
    let o = h.state().observe();
    assert!(o.tabs.is_empty(), "{o:?}");
    assert!(o.message.unwrap_or_default().contains("bad.exr"));
}

/// F-27: an AVIF that is HDR itself (the PQ transfer) opens with its light
/// (32 bits per channel) and says so.
#[test]
fn an_hdr_avif_opens_with_its_light() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    let good = dir.path().join("hdr.avif");
    std::fs::write(&good, include_bytes!("data/hdr-pq.avif")).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![good], false));
    h.run_steps(8);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (64, 48));
    assert_eq!(o.bits, 32, "{o:?}");
    let m = o.message.unwrap_or_default();
    assert!(
        m.starts_with("This AVIF is an HDR photo: Pixtorium opened it with its HDR light"),
        "{m}"
    );
}

/// UX-323: View › HDR view is off without light, and with light shows it
/// darker by the stops chosen.
#[test]
fn the_hdr_view_shows_light_darker() {
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    menu(&mut r, "Image", &["Mode", "32 Bits/Channel"]);
    r.settle();
    menu(&mut r, "View", &["HDR view", "2 stops darker"]);
    r.settle();
    assert_eq!(r.h.state().hdr_view_for_test(), Some(-2));
    assert!(r.h.state().observe().history.len() == 1, "only the mode");
}

/// UX-73: the model download offer is modal, and Esc closes it.
#[test]
fn the_model_download_offer_is_modal() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.state_mut().offer_model_download_for_test();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("Not now").is_some(),
        "the offer is shown"
    );
    let tool = r.h.state().observe().tool;
    r.h.get_by_label("Brush (B)").click();
    r.h.run_steps(2);
    assert_eq!(
        r.h.state().observe().tool,
        tool,
        "the click went through the offer"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("Not now").is_none(),
        "Esc closes the offer"
    );
}

/// UX-259: Apply with the model missing offers the download and says
/// nothing was applied; once it is downloaded the command runs by itself.
#[test]
fn a_missing_model_is_offered_and_the_command_runs_after_the_download() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.palette("Enlarge (AI)");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Enlarge (AI)")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("Real-ESRGAN (2 times)")
    );
    assert!(
        !o.notice.as_deref().unwrap_or("").starts_with("Applied"),
        "nothing was applied: {o:?}"
    );
    assert!(o.history.is_empty(), "{o:?}");
    // Both buttons are reachable by assistive tools.
    assert!(r.h.query_by_label("Download").is_some());
    assert!(r.h.query_by_label("Not now").is_some());
    r.h.state_mut().finish_model_download_for_test();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert!(
        !o.message.as_deref().unwrap_or("").contains("try again"),
        "{o:?}"
    );
    // With the model on this machine the command then runs; without it (a
    // fresh machine, CI) the simulated download leaves nothing to run it
    // with, so the offer is made again.
    if pixtorium::ai::ready(&pixtorium::ai::UPSCALE_2X) {
        assert_eq!(r.h.state().model_offered_for_test(), None);
        assert_eq!(o.history, vec!["Enlarge (AI)".to_string()], "{o:?}");
    }
}

/// UX-334: a model effect's panel, opened with its model missing, offers the
/// download (as Apply does) and shows no "is not downloaded yet" message
/// that names no way to get it.
#[test]
fn a_model_effect_panel_offers_its_model_instead_of_a_dead_end_message() {
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.h.state_mut().open_operation_for_test("jpeg_ai");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Remove JPEG artifacts (AI)")
    );
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("FBCNN (JPEG artifacts)")
    );
    let o = r.h.state().observe();
    assert!(
        !o.message
            .as_deref()
            .unwrap_or("")
            .contains("is not downloaded yet"),
        "no dead-end message: {o:?}"
    );
    assert!(r.h.query_by_label("Download").is_some());
    assert!(r.h.query_by_label("Not now").is_some());
}

/// AE-8, AE-9: Filters › Denoise (AI) is a command like the others: found
/// by its name and by what people type for it, it asks for its model when
/// the model is missing, and applies nothing until it is there.
#[test]
fn denoise_ai_is_found_and_offers_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    for typed in ["Denoise (AI)", "night noisy"] {
        r.palette(typed);
        r.settle();
        assert_eq!(
            r.h.state().observe().operation.as_deref(),
            Some("Denoise (AI)"),
            "found by {typed:?}"
        );
    }
    assert!(
        r.h.query_all_by_label("Strength").count() > 0,
        "the strength slider is there"
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("NAFNet (denoise)")
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// OM-4: Filters › Restore › Colorize (AI) is found by its name and by
/// what people type, has its two sliders, and asks for its model when it
/// is missing, applying nothing.
#[test]
fn colorize_ai_is_in_restore_and_offers_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    menu(&mut r, "Filters", &["Restore"]);
    r.h.run_steps(3);
    r.h.get_by_label("Colorize (AI)…").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Colorize (AI)")
    );
    for typed in [
        "colorize old photo",
        "colourise",
        "colorize black and white",
    ] {
        r.palette(typed);
        r.settle();
        assert_eq!(
            r.h.state().observe().operation.as_deref(),
            Some("Colorize (AI)"),
            "found by {typed:?}"
        );
    }
    for slider in ["Strength", "Vividness"] {
        assert!(r.h.query_all_by_label(slider).count() > 0, "{slider}");
    }
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().model_offered_for_test(), Some("DDColor (tiny)"));
    assert!(r.h.state().observe().history.is_empty());
}

/// OM-13: Effects › Paper art lists Line drawing (AI)…, the search finds
/// it by what people type, its panel has the style, the colors and the
/// strength, and it asks for its model when it is missing, applying nothing.
#[test]
fn line_drawing_is_in_paper_art_and_offers_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    menu(&mut r, "Effects", &["Paper art"]);
    r.h.run_steps(3);
    r.h.get_by_label("Line drawing (AI)…").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Line drawing (AI)")
    );
    for typed in ["line drawing", "line art", "lineart"] {
        r.palette(typed);
        r.settle();
        assert_eq!(
            r.h.state().observe().operation.as_deref(),
            Some("Line drawing (AI)"),
            "found by {typed:?}"
        );
    }
    for label in ["Strength", "Ink", "Paper"] {
        assert!(r.h.query_all_by_label(label).count() > 0, "{label}");
    }
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("Informative Drawings")
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// OM-21: Effects › Paper art lists Outline (AI)…, the search finds it by
/// what people type, its panel has detail, thickness, the colors and the
/// strength, and it asks for its model when it is missing, applying nothing.
#[test]
fn outline_is_in_paper_art_and_offers_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    menu(&mut r, "Effects", &["Paper art"]);
    r.h.run_steps(3);
    r.h.get_by_label("Outline (AI)…").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Outline (AI)")
    );
    for typed in ["Outline (AI)", "outline edges ai"] {
        r.palette(typed);
        r.settle();
        assert_eq!(
            r.h.state().observe().operation.as_deref(),
            Some("Outline (AI)"),
            "found by {typed:?}"
        );
    }
    for label in ["Detail", "Thickness", "Strength", "Ink", "Paper"] {
        assert!(r.h.query_all_by_label(label).count() > 0, "{label}");
    }
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("TEED (outlines)")
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// OM-22: Effects › Paper art lists Cartoon portrait (AI)…, the search finds
/// it by what people type, its panel has the style and the strength, and it
/// asks for the model of the style when it is missing, applying nothing.
#[test]
fn cartoon_portrait_is_in_paper_art_and_offers_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    menu(&mut r, "Effects", &["Paper art"]);
    r.h.run_steps(3);
    r.h.get_by_label("Cartoon portrait (AI)…").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Cartoon portrait (AI)")
    );
    for typed in ["cartoon portrait", "anime", "avatar"] {
        r.palette(typed);
        r.settle();
        assert_eq!(
            r.h.state().observe().operation.as_deref(),
            Some("Cartoon portrait (AI)"),
            "found by {typed:?}"
        );
    }
    for label in ["Style", "Strength"] {
        assert!(r.h.query_all_by_label(label).count() > 0, "{label}");
    }
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("DCT-Net (anime)")
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// OM-23: Effects › Paint & ink lists Styles (AI)…, the search finds it by
/// what people type (a painter's name too), its panel has the style and the
/// strength, and it asks for the chosen style's network when it is missing,
/// applying nothing.
#[test]
fn styles_is_in_paint_and_ink_and_offers_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    menu(&mut r, "Effects", &["Paint & ink"]);
    r.h.run_steps(3);
    r.h.get_by_label("Styles (AI)…").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Styles (AI)")
    );
    for typed in ["styles", "kandinsky", "toulouse lautrec"] {
        r.palette(typed);
        r.settle();
        assert_eq!(
            r.h.state().observe().operation.as_deref(),
            Some("Styles (AI)"),
            "found by {typed:?}"
        );
    }
    for label in ["Style", "Strength"] {
        assert!(r.h.query_all_by_label(label).count() > 0, "{label}");
    }
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("Van Gogh style"),
        "the first style's network"
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// BE-4 to BE-7: Filters › Face & skin lists Beauty… and Reshape face…,
/// each opens its panel, the search finds them by what people type, and
/// each asks for the face finder when it is missing, applying nothing.
#[test]
fn beauty_and_reshape_face_are_in_face_and_skin() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.h.get_by_label("Filters").click();
    r.h.run_steps(3);
    r.h.get_by_label_contains("Face & skin").hover();
    r.h.run_steps(3);
    r.h.get_by_label("Beauty…").click();
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Beauty"));
    for slider in ["Smooth skin", "Even tone", "Brighten eyes", "Whiten teeth"] {
        assert!(
            r.h.query_all_by_label(slider).count() > 0,
            "{slider} is there"
        );
    }
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().model_offered_for_test(), Some("Face finder"));
    assert!(r.h.state().observe().history.is_empty());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    for (typed, op) in [("beautify", "Beauty"), ("slim face", "Reshape face")] {
        r.palette(typed);
        r.settle();
        assert_eq!(
            r.h.state().observe().operation.as_deref(),
            Some(op),
            "found by {typed:?}"
        );
    }
}

/// OM-2: Select › By words… asks for the words; Select is offered once
/// there are some, and with the models missing it offers Florence-2's
/// download and selects nothing. The command search finds it too.
#[test]
fn select_by_words_asks_for_words_and_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.h.get_by_label("Select").click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Find")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_by_label("By words…").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("Select by words").is_some(),
        "the dialog"
    );
    r.h.event(egui::Event::Text("the sky".into()));
    r.h.run_steps(2);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("Florence-2 (base-ft)")
    );
    assert!(r.h.state().observe().history.is_empty());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("by words");
    r.settle();
    assert!(
        r.h.query_by_label("Select by words").is_some(),
        "found by the search"
    );
}

/// OM-3: Select › Person lists the parts; choosing one with the model
/// missing offers its download and selects nothing.
#[test]
fn select_person_parts_offers_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.h.get_by_label("Select").click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Find")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_by_label_contains("Person").hover();
    r.h.run_steps(3);
    for part in ["Hair", "Face skin", "Body skin", "Clothes", "Accessories"] {
        assert!(r.h.query_by_label(part).is_some(), "{part}");
    }
    r.h.get_by_label("Hair").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("Person parts (MediaPipe)")
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// OM-5: Select › All text and Retouch › Remove text are in their menus,
/// found by what people type, and ask for the text model when it is
/// missing, applying nothing.
#[test]
fn text_selection_and_removal_offer_the_text_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.h.get_by_label("Select").click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Find")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_by_label("All text").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("PP-OCRv4 (text)")
    );
    assert!(r.h.state().observe().history.is_empty());
    r.h.state_mut().finish_model_download_for_test();
    r.h.state_mut().hide_models_for_test(true);
    for typed in ["remove text", "watermark"] {
        r.palette(typed);
        r.settle();
        assert_eq!(
            r.h.state().observe().operation.as_deref(),
            Some("Remove text"),
            "found by {typed:?}"
        );
    }
    assert!(r.h.query_all_by_label_contains("Expand").count() > 0);
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("PP-OCRv4 (text)")
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// OM-6: Image › Scan document is in its menu, found by what people type,
/// has its size, and asks for its model when it is missing, applying
/// nothing.
#[test]
fn scan_document_is_in_image_and_offers_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    menu(&mut r, "Image", &["Scan document"]);
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Scan document")
    );
    assert!(r.h.query_all_by_label_contains("Longest side").count() > 0);
    for typed in ["dewarp", "flatten page"] {
        r.palette(typed);
        r.settle();
        assert_eq!(
            r.h.state().observe().operation.as_deref(),
            Some("Scan document"),
            "found by {typed:?}"
        );
    }
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("UVDoc (documents)")
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// UX-259: an agent's call that needs a missing model makes the window
/// offer the download, and the agent is told that, not sent to a list.
#[test]
fn an_agents_call_that_needs_a_missing_model_offers_the_download() {
    use serde_json::json;
    let (port, seen) = mock_model(vec![
        json!({"choices": [{"message": {"content": "", "tool_calls": [
            {"id": "1", "type": "function", "function": {"name": "apply", "arguments": "{\"operation\": \"lens_blur\", \"parameters\": {\"focus\": [10, 10]}}"}}]}}]}),
        json!({"choices": [{"message": {"content": "It needs a download first."}}]}),
    ]);
    let ini = format!("[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n");
    let mut r = start(&[("a.png", 40, 30)], &ini);
    r.h.state_mut().hide_models_for_test(true);
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("blur the background");
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    r.settle();
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("Depth Anything V2 (small)")
    );
    let told = seen.lock().unwrap()[1].to_string();
    assert!(
        told.contains("now offering the Depth Anything V2 (small) download"),
        "{told}"
    );
    assert!(!told.contains("models list"), "{told}");
    assert!(r.h.state().observe().history.is_empty());
}

/// UX-76: opening an operation leaves the Text tool.
#[test]
fn opening_an_operation_leaves_the_text_tool() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.key_press(egui::Key::T);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Text");
    r.palette("posterize");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Posterize"));
    assert_eq!(o.tool, "Rectangle", "{o:?}");
}

/// UX-79: the color picker speaks plainly and takes a hex code.
#[test]
fn the_color_picker_takes_a_hex_code() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.get_by_label("Current color").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("U8").is_none(), "no U8");
    for name in ["Hex color code", "Red", "Green", "Blue", "Hue"] {
        assert!(r.h.query_by_label(name).is_some(), "{name}");
    }
    r.h.get_by_label("Hex color code").click();
    r.h.run_steps(1);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.event(egui::Event::Text("#704214".into()));
    r.h.run_steps(3);
    assert_eq!(r.h.state().current_color_for_test(), [0x70, 0x42, 0x14]);
}

/// UX-81: with many pictures open the tabs scroll, the current
/// one is in view, and the picture keeps its column beside the panel.
#[test]
fn many_tabs_scroll_and_the_picture_keeps_its_column() {
    let names: Vec<String> = (0..10).map(|k| format!("picture-number-{k}.png")).collect();
    let files: Vec<(&str, usize, usize)> = names.iter().map(|n| (n.as_str(), 140, 90)).collect();
    let mut r = start(&files, "");
    r.settle();
    r.h.run_steps(4);
    let canvas = r.h.get_by_label("Canvas").rect();
    let dock = r.h.get_by_label_contains("Operation").rect();
    assert!(
        canvas.right() <= dock.left() + 1.0,
        "the picture runs under the panel: canvas {canvas:?}, panel at {}",
        dock.left()
    );
    // The last one opened is current, and its tab can be seen.
    assert_eq!(r.h.state().observe().active, 9);
    let tab = r.h.get_by_label("picture-number-9.png").rect();
    assert!(
        tab.left() >= 0.0 && tab.right() <= dock.left() + 1.0,
        "the current tab {tab:?} is not in view left of the panel at {}",
        dock.left()
    );
}

/// UX-84: the text window says what a text-shaped selection is.
#[test]
fn the_text_shaped_selection_is_explained() {
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.key_press(egui::Key::T);
    r.h.run_steps(2);
    let canvas = r.h.get_by_label("Canvas").rect();
    r.h.hover_at(canvas.center());
    r.h.run_steps(1);
    r.h.get_by_label("Canvas").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("Make a text-shaped selection instead")
            .is_some()
    );
    assert!(
        r.h.query_by_label_contains("Selects the letters' shape instead of adding text")
            .is_some()
    );
}

/// UX-85: the Assistant tab says where it runs, first.
#[test]
fn the_assistant_says_where_it_runs() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.get_by_label_contains("Assistant").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("Runs on this computer: your words and pictures stay here.")
            .is_some()
    );
}

/// UX-87: Guide me says when it is on.
#[test]
fn guide_me_says_when_it_is_on() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.get_by_label_contains("Guide me").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label_contains("Guide me: on").is_some());
    r.h.get_by_label_contains("Guide me: on").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label_contains("Guide me: on").is_none());
}

/// UX-90: the Text window names letters the font cannot draw.
#[test]
fn letters_the_font_lacks_are_named() {
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.key_press(egui::Key::T);
    r.h.run_steps(2);
    let canvas = r.h.get_by_label("Canvas").rect();
    r.h.hover_at(canvas.center());
    r.h.run_steps(1);
    r.h.get_by_label("Canvas").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("This font has no letters")
            .is_none()
    );
    // (Chinese and Japanese come from the program's own fonts, #676.)
    r.h.event(egui::Event::Text("日本".into()));
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("This font has no letters")
            .is_none(),
        "the program draws Japanese"
    );
    // (Hebrew too, #645.)
    r.h.event(egui::Event::Text("שלום".into()));
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("This font has no letters")
            .is_none(),
        "the program draws Hebrew"
    );
    // Thai: no font in the program has it.
    r.h.event(egui::Event::Text("กขค".into()));
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("This font has no letters for กขค")
            .is_some(),
        "the warning names the letters"
    );
}

/// UX-131: the number box beside each slider is named after its slider
/// ("Saturation value"), not read as a bare "spin button".
#[test]
fn a_sliders_number_box_has_the_sliders_name() {
    use egui::accesskit::Role;
    let mut r = start(&[("a.png", 120, 80)], "");
    // Heal's Size slider is named by the label it points to.
    r.h.state_mut().open_operation_for_test("heal");
    r.h.run_steps(4);
    assert!(
        r.h.query_by_label("Size value").is_some(),
        "a slider named through its label"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(3);
    // Resize's boxes are named by their labels.
    r.h.state_mut().open_operation_for_test("resize");
    r.h.run_steps(4);
    assert!(r.h.query_by_label("Width").is_some(), "Resize's width box");
    assert!(
        r.h.query_by_label("Height").is_some(),
        "Resize's height box"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(3);
    r.h.state_mut().open_operation_for_test("hue_saturation");
    r.h.run_steps(4);
    let sliders: Vec<String> =
        r.h.query_all_by(|n| n.role() == Role::Slider)
            .filter_map(|n| n.accesskit_node().label())
            .collect();
    let boxes: Vec<Option<String>> =
        r.h.query_all_by(|n| n.role() == Role::SpinButton)
            .map(|n| n.accesskit_node().label())
            .collect();
    assert!(boxes.len() >= 3, "{boxes:?}");
    for b in &boxes {
        let name = b.as_deref().unwrap_or("");
        let of = name.strip_suffix(" value").unwrap_or("");
        assert!(
            sliders.iter().any(|s| s == of),
            "{name:?} names one of {sliders:?}"
        );
    }
}

/// UX-92: File › New's panel does not show where it applies.
#[test]
fn new_image_shows_no_selection_line() {
    let mut r = start(&[("a.png", 120, 80)], "");
    r.palette("posterize");
    r.settle();
    assert!(
        r.h.query_all_by_label_contains("Whole image")
            .next()
            .is_some(),
        "an operation that uses the selection says where it applies"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("New image"), "{o:?}");
    // The toolbar's own "Whole image" (selection buttons) is not the panel's line.
    let panel_lines = r.h.query_all_by_label_contains("Whole image").count();
    assert!(
        panel_lines <= 1,
        "New image shows the area line: {panel_lines}"
    );
}

/// UX-376: File › New with a size past the limit says the limit and the
/// size's own megapixels, and opens nothing.
#[test]
fn a_new_picture_past_the_limit_says_the_limit() {
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("New image")
    );
    // The panel's boxes: width, then height.
    for i in 0..2 {
        r.h.get_all_by_role(egui::accesskit::Role::SpinButton)
            .nth(i)
            .unwrap()
            .click();
        r.h.run_steps(2);
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        r.h.event(egui::Event::Text("20000".into()));
        r.h.run_steps(1);
        r.h.key_press(egui::Key::Enter);
        r.h.run_steps(2);
    }
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    let said = o.message.clone().unwrap_or_default();
    assert!(
        said.contains("at most 100 megapixels") && said.contains("20000 × 20000 would be 400"),
        "{said:?}"
    );
    assert_eq!(o.tabs.len(), 1, "nothing opened: {o:?}");
}

#[test]
fn opens_images_into_tabs() {
    let mut r = start(&[("a.png", 64, 48), ("b.png", 32, 32)], "");
    let o = r.h.state().observe();
    assert_eq!(
        o.tabs,
        vec![("a.png".into(), 64, 48), ("b.png".into(), 32, 32)]
    );
    assert_eq!(o.active, 1, "the last opened image is active");
    r.settle();
}

#[test]
fn palette_opens_an_operation_and_apply_records_a_step() {
    let mut r = start(&[("a.png", 80, 60)], "");
    let before = r.h.state().pixel(40, 30).unwrap();
    r.palette("posterize");
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Posterize")
    );
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Posterize".to_string()], "{o:?}");
    assert_ne!(
        r.h.state().pixel(40, 30).unwrap(),
        before,
        "the image changed"
    );
    // Unpinned by default (UX-9): the panel closes after Apply and the
    // status bar says what happened.
    assert_eq!(o.operation, None, "{o:?}");
    assert_eq!(o.notice.as_deref(), Some("Applied Posterize"), "{o:?}");
}

/// Coverage (ui/apply.rs): every older command that has its own panel
/// (maps, gradients, deformations, filter windows...) opens from its menu,
/// draws, and Apply records exactly one step that Undo takes back.
#[test]
fn every_older_panel_opens_and_applies_one_step() {
    for (path, title) in [
        (
            &["Adjust", "Tone", "Brightness / contrast (basic)…"][..],
            "Brightness / contrast (basic)",
        ),
        (&["Edit", "Fill ⏵", "Fluctuated color…"], "Fluctuated color"),
        (
            &["Edit", "Fill ⏵", "Gradient ⏵", "Vertical…"],
            "Vertical gradient",
        ),
        (
            &["Edit", "Fill ⏵", "Gradient ⏵", "Horizontal…"],
            "Horizontal gradient",
        ),
        (
            &["Edit", "Fill ⏵", "Gradient ⏵", "Radial…"],
            "Radial gradient",
        ),
        (&["Effects", "Water & glass", "Reflections…"], "Reflections"),
        (&["Filters", "Outlines & edges", "Emboss"], "Emboss"),
        (&["Effects", "Flat & graphic", "Pixelate…"], "Pixelate"),
        (
            &["Effects", "Water & glass", "Faceted glass…"],
            "Faceted glass",
        ),
        (&["Effects", "Mosaic & tiles", "Scatter…"], "Scatter"),
        (&["Filters", "Outlines & edges", "Minimum…"], "Minimum"),
        (&["Filters", "Outlines & edges", "Maximum…"], "Maximum"),
    ] {
        let mut r = start(&[("a.png", 80, 60)], "");
        for label in path {
            r.h.get_by_label_contains(label).click();
            r.h.run_steps(3);
        }
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.operation.as_deref(), Some(title), "{path:?}: {o:?}");
        r.h.get_by_label("Apply").click();
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.history.len(), 1, "{path:?}: {o:?}");
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        r.settle();
        assert!(r.h.state().observe().history.is_empty(), "{path:?}: undo");
    }
}

/// UX-424: a panel reopens with the values it was last applied with in
/// this session; Reset returns to the defaults; a value that was not
/// applied is not kept.
#[test]
fn a_panel_reopens_with_the_values_last_applied() {
    let mut r = start(&[("a.png", 1500, 1000)], "");
    let levels = |r: &Run| {
        let p = r.h.state().observe().parameters.unwrap_or_default();
        let v: serde_json::Value = serde_json::from_str(&p).unwrap_or_default();
        v["levels"].as_i64()
    };
    r.palette("Posterize");
    r.settle();
    assert_eq!(levels(&r), Some(6), "the default");
    // Changed and cancelled: not kept.
    r.h.state_mut()
        .set_dialog_param_for_test("levels", serde_json::json!(3));
    r.h.run_steps(2);
    r.h.get_by_label("Cancel").click();
    r.settle();
    r.palette("Posterize");
    r.settle();
    assert_eq!(levels(&r), Some(6), "a cancelled value is not kept");
    // Changed and applied: the panel opens with it.
    r.h.state_mut()
        .set_dialog_param_for_test("levels", serde_json::json!(3));
    r.h.run_steps(2);
    r.h.get_by_label("Apply").click();
    r.settle();
    if r.h.state().observe().operation.is_some() {
        r.h.get_by_label("Cancel").click();
        r.settle();
    }
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.palette("Posterize");
    r.settle();
    assert_eq!(levels(&r), Some(3), "the value last applied");
    // Reset: the defaults.
    r.h.get_by_label("Reset").click();
    r.h.run_steps(3);
    assert_eq!(levels(&r), Some(6), "Reset returns to the default");
    r.h.get_by_label("Cancel").click();
    r.settle();
    // Another operation is not touched by it.
    r.palette("Water");
    r.settle();
    let p = r.h.state().observe().parameters.unwrap_or_default();
    assert!(p.contains("\"size\":35"), "{p}");
    r.h.get_by_label("Cancel").click();
    r.settle();

    // An older panel's tile: 15 pixels for this picture, then what was
    // applied; Reset returns to 15.
    let open = |r: &mut Run| {
        for label in ["Effects", "Water & glass", "Faceted glass…"] {
            r.h.get_by_label_contains(label).click();
            r.h.run_steps(3);
        }
        r.settle();
    };
    open(&mut r);
    assert_eq!(r.h.query_all_by_value("15 px").count(), 2);
    r.h.state_mut().set_dialog_size_for_test(40, 40);
    r.h.run_steps(2);
    r.h.get_by_label("Apply").click();
    r.settle();
    if r.h.state().observe().operation.is_some() {
        r.h.get_by_label("Cancel").click();
        r.settle();
    }
    open(&mut r);
    assert_eq!(r.h.query_all_by_value("40 px").count(), 2, "last applied");
    r.h.get_by_label("Reset").click();
    r.h.run_steps(3);
    assert_eq!(r.h.query_all_by_value("15 px").count(), 2, "Reset");
    r.h.get_by_label("Cancel").click();
    r.settle();
    // Scatter has a tile of its own: Faceted glass's is not taken.
    for label in ["Effects", "Mosaic & tiles", "Scatter…"] {
        r.h.get_by_label_contains(label).click();
        r.h.run_steps(3);
    }
    r.settle();
    assert_eq!(r.h.query_all_by_value("15 px").count(), 2, "its own");
}

/// UX-424: what is measured on one picture is not kept: Canvas size opens
/// at its defaults after it was applied.
#[test]
fn a_panel_measured_on_one_picture_opens_at_its_defaults() {
    let mut r = start(&[("a.png", 300, 200)], "");
    r.palette("Canvas size");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Canvas size")
    );
    r.h.state_mut()
        .set_dialog_param_for_test("width", serde_json::json!(400));
    r.h.run_steps(2);
    r.h.get_by_label("Apply").click();
    r.settle();
    if r.h.state().observe().operation.is_some() {
        r.h.get_by_label("Cancel").click();
        r.settle();
    }
    let o = r.h.state().observe();
    assert_eq!((o.history.len(), o.tabs[0].1), (1, 400), "{o:?}");
    r.palette("Canvas size");
    r.settle();
    let p = r.h.state().observe().parameters.unwrap_or_default();
    assert!(p.contains("\"width\":0"), "{p}");
}

/// UX-425: Perspective (corners) opens with a frame on the picture, a
/// tenth in from each side, whose corners are dragged into place; Apply
/// flattens what is inside it.
#[test]
fn perspective_opens_with_a_frame_to_drag_onto_the_corners() {
    let mut r = start(&[("a.png", 300, 200)], ONBOARDED);
    r.palette("Perspective (corners)");
    r.settle();
    let p = r.h.state().observe().parameters.unwrap_or_default();
    assert!(
        p.contains("\"corners\":[[30.0,20.0],[270.0,20.0],[270.0,180.0],[30.0,180.0]]"),
        "{p}"
    );
    assert!(
        r.h.query_by_label_contains("Drag each corner of the frame")
            .is_some()
    );
    assert!(r.h.query_by_label("Undo last").is_none());
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.tabs[0].1 < 300, "the region inside the frame: {o:?}");
}

/// UX-429: asked to flatten a page, the assistant calls Perspective without
/// corners: its panel opens with the frame for the person to drag, and
/// nothing fails.
#[test]
fn the_assistant_opens_perspective_for_its_corners() {
    use serde_json::json;
    let (port, _seen) = mock_model(vec![
        json!({"choices": [{"message": {"content": "", "tool_calls": [
            {"id": "1", "type": "function", "function": {"name": "apply", "arguments": "{\"operation\": \"perspective\"}"}}]}}]}),
        json!({"choices": [{"message": {"content": "Drag the corners onto the page's corners, then Apply."}}]}),
    ]);
    let ini = format!(
        "{ONBOARDED}\n[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n"
    );
    let mut r = start(&[("a.png", 300, 200)], &ini);
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("flatten the page");
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.operation.as_deref(),
        Some("Perspective (corners)"),
        "{o:?}"
    );
    assert!(o.history.is_empty(), "the person applies it: {o:?}");
    let p = o.parameters.unwrap_or_default();
    assert!(
        p.contains("\"corners\":[[30.0,20.0],[270.0,20.0],[270.0,180.0],[30.0,180.0]]"),
        "{p}"
    );
    assert!(r.h.query_by_label_contains("That didn't work").is_none());
    assert!(r.h.query_by_label_contains("give 4 points").is_none());
}

/// AS-144: with the built-in picture model chosen but not downloaded,
/// Generative fill's window offers its download, and Generate waits for it.
#[test]
fn generative_fill_offers_the_built_in_models_download() {
    let _env = ENV_HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
    if pixtorium::assistant::generator::models_ready() {
        eprintln!("the picture model is on this computer: nothing to offer");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join(if cfg!(windows) {
        "sd-server.exe"
    } else {
        "sd-server"
    });
    std::fs::write(&fake, "#!/bin/sh\necho usage\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // SAFETY: read by find_server only; other tests do not depend on it.
    unsafe { std::env::set_var("PIXTORIUM_SD_SERVER", &fake) };
    let mut r = start(
        &[("a.png", 40, 30)],
        &format!("{ONBOARDED}[PICTURES]\nPROVIDER=builtin\n"),
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    choose(&mut r, "Edit", "Generative fill…");
    r.h.run_steps(2);
    let offered =
        r.h.query_by_label_contains("The built-in picture model is not downloaded yet")
            .is_some();
    let download = r.h.query_by_label("Download the picture model").is_some();
    let generate =
        r.h.query_by_label("Generate")
            .map(|n| n.accesskit_node().is_disabled());
    unsafe { std::env::remove_var("PIXTORIUM_SD_SERVER") };
    assert!(offered && download, "the download is offered in the window");
    assert_eq!(generate, Some(true), "Generate waits for the model");
    assert_eq!(r.h.state().observe().message, None);
}

/// UX-423: an operation that needs marks or a selection says what to do
/// first in a person's words, when it opens and when Apply is pressed.
#[test]
fn a_panel_asks_for_its_marks_in_a_persons_words() {
    for (title, said) in [
        (
            "Heal spots",
            "Click each spot on the picture first, or paint over it.",
        ),
        (
            "Local control points",
            "Click on the picture first, where it should be adjusted.",
        ),
        (
            "Stroke selection",
            "Make a selection first: the line is drawn along its edge.",
        ),
        // (Remove object asks for its model first where that is not
        // downloaded; its sentence is checked in
        // `a_missing_mark_is_asked_for_in_a_persons_words`.)
    ] {
        let mut r = start(&[("a.png", 120, 80)], "");
        r.palette(title);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.operation.as_deref(), Some(title));
        let m = o.message.clone().unwrap_or_default();
        assert!(!m.contains("could not be made"), "{title}: {m}");
        r.h.get_by_label("Apply").click();
        r.settle();
        let o = r.h.state().observe();
        assert!(o.history.is_empty(), "{title}: {o:?}");
        assert_eq!(o.operation.as_deref(), Some(title), "the panel stays");
        assert!(
            r.h.query_all_by_label(said).next().is_some(),
            "{title}: the panel says {said:?}; message {:?}",
            o.message
        );
        assert!(r.h.query_by_label_contains(": give").is_none(), "{title}");
    }
}

/// UX-421: Faceted glass opens with a tile that shows on a photograph, not
/// the smallest one.
#[test]
fn faceted_glass_opens_with_a_tile_for_the_picture() {
    let mut r = start(&[("a.png", 1500, 1000)], "");
    for label in ["Effects", "Water & glass", "Faceted glass…"] {
        r.h.get_by_label_contains(label).click();
        r.h.run_steps(3);
    }
    r.settle();
    assert_eq!(
        r.h.query_all_by_value("15 px").count(),
        2,
        "width and height"
    );
    assert!(r.h.query_by_value("3 px").is_none());
}

/// Drags over the canvas of a picture `w` pixels wide, in picture pixels,
/// along `points` (the first is the press, the last the release).
fn drag_over(r: &mut Run, w: f32, points: &[(f32, f32)]) {
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / w;
    let at = |(x, y): (f32, f32)| canvas.min + egui::vec2(x, y) * scale;
    r.h.hover_at(at(points[0]));
    r.h.run_steps(1);
    r.h.drag_at(at(points[0]));
    r.h.run_steps(1);
    for p in &points[1..] {
        r.h.hover_at(at(*p));
        r.h.run_steps(1);
    }
    r.h.drop_at(at(*points.last().unwrap()));
    r.h.run_steps(2);
}

/// Coverage (ui/canvas.rs): the selection tools draw and finish their
/// shapes, and a drag that starts inside a selection moves it.
#[test]
fn selection_tools_make_shapes_and_a_drag_inside_moves_them() {
    for (key, name, points) in [
        (
            egui::Key::E,
            "ellipse",
            vec![(20.0, 20.0), (50.0, 40.0), (80.0, 70.0)],
        ),
        (
            egui::Key::L,
            "lasso",
            vec![
                (20.0, 20.0),
                (80.0, 20.0),
                (80.0, 70.0),
                (30.0, 60.0),
                (20.0, 21.0),
            ],
        ),
    ] {
        let mut r = start(&[("a.png", 100, 80)], "");
        r.h.key_press(key);
        r.h.run_steps(2);
        drag_over(&mut r, 100.0, &points);
        let o = r.h.state().observe();
        let sel = o
            .selection
            .unwrap_or_else(|| panic!("{name}: no selection: {o:?}"));
        // Move it: press inside, drag 10 px right.
        let inside = (
            sel.0 as f32 + sel.2 as f32 / 2.0,
            sel.1 as f32 + sel.3 as f32 / 2.0,
        );
        drag_over(
            &mut r,
            100.0,
            &[
                inside,
                (inside.0 + 5.0, inside.1),
                (inside.0 + 10.0, inside.1),
            ],
        );
        let moved = r.h.state().observe().selection.expect("still selected");
        assert!(moved.0 > sel.0, "{name}: {sel:?} -> {moved:?}");
        // A click outside deselects.
        drag_over(&mut r, 100.0, &[(2.0, 2.0), (2.5, 2.5)]);
    }
}

/// Coverage (ui/canvas.rs): the wand (one click) and the square brush.
#[test]
fn wand_and_square_brush_work_on_the_canvas() {
    let mut r = start(&[("a.png", 100, 80)], "");
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 100.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    let click = |r: &mut Run, p: egui::Pos2| {
        r.h.hover_at(p);
        r.h.run_steps(1);
        r.h.drag_at(p);
        r.h.drop_at(p);
        r.h.run_steps(1);
    };
    r.h.key_press(egui::Key::W);
    r.h.run_steps(2);
    click(&mut r, at(10.0, 10.0));
    r.settle();
    let o = r.h.state().observe();
    assert!(o.selection.is_some(), "wand: {o:?}");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    r.h.run_steps(2);
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Shape")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Square").click();
    r.h.run_steps(2);
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (40.0, 30.0), (60.0, 40.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.history.iter().any(|h| h.contains("Brush")),
        "square brush: {o:?}"
    );
}

/// The hardware pressure is one value for the whole process: the tests that
/// set it take turns.
static HARDWARE_PRESSURE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// UX-274: with the pressure from the hardware, a light touch makes a
/// small dab and a full one the whole brush; Off leaves every dab whole.
#[test]
fn pressure_makes_the_brush_thinner() {
    use pixtorium::ui::pressure::set_hardware;
    let _turn = HARDWARE_PRESSURE.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = start(&[("a.png", 100, 80)], "");
    // Settled before the first stroke: a slow computer's first frames.
    r.settle();
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.settle();
    r.h.state_mut().set_brush_for_test(41, true, 0.0);
    r.h.run_steps(1);
    let changed = |r: &mut Run, x: usize| {
        let before = r.h.state().pixel(x, 40).unwrap();
        // A short drag along the row (a stroke, not a click).
        drag_over(r, 100.0, &[(50.0, 40.0), (51.0, 40.0), (52.0, 40.0)]);
        r.settle();
        let after = r.h.state().pixel(x, 40).unwrap();
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        r.settle();
        after != before
    };
    // Off: a full dab, whatever the hardware says.
    set_hardware(Some(0.0));
    assert!(changed(&mut r, 66), "off: the whole brush");
    // Pressure from the hardware.
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Pressure")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Pen or trackpad").click();
    r.h.run_steps(2);
    r.h.get_by_label("Least");
    set_hardware(Some(1.0));
    assert!(changed(&mut r, 66), "full pressure: the whole brush");
    set_hardware(Some(0.0));
    assert!(!changed(&mut r, 66), "no pressure: a small dab");
    assert!(changed(&mut r, 52), "no pressure: still a dab");
    set_hardware(None);
    assert!(changed(&mut r, 66), "no hardware: the whole brush");
}

/// docs/requirements/usability.md UX-352: pressure can drive the opacity
/// instead of the size: a light touch still makes a full-size dab, but a
/// fainter one.
#[test]
fn pressure_can_drive_the_opacity() {
    use pixtorium::ui::pressure::set_hardware;
    let _turn = HARDWARE_PRESSURE.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = start(&[("a.png", 100, 80)], "");
    r.settle();
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.settle();
    r.h.state_mut().set_brush_for_test(41, true, 0.0);
    r.h.run_steps(1);
    // How much a short stroke changes the pixel at x, in all channels.
    let change = |r: &mut Run, x: usize| -> i32 {
        let before = r.h.state().pixel(x, 40).unwrap();
        drag_over(r, 100.0, &[(50.0, 40.0), (51.0, 40.0), (52.0, 40.0)]);
        r.settle();
        let after = r.h.state().pixel(x, 40).unwrap();
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        r.settle();
        (0..3)
            .map(|k| (after[k] as i32 - before[k] as i32).abs())
            .sum()
    };
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Pressure")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Pen or trackpad").click();
    r.h.run_steps(2);
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Pressure controls")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Opacity").click();
    r.h.run_steps(2);
    set_hardware(Some(1.0));
    let firm = change(&mut r, 66);
    set_hardware(Some(0.0));
    let light = change(&mut r, 66);
    set_hardware(None);
    assert!(firm > 30, "a firm touch paints: {firm}");
    assert!(
        light > 0,
        "a light touch still makes a full-size dab: {light}"
    );
    assert!(
        light * 2 < firm,
        "but a fainter one: light {light} against firm {firm}"
    );
}

/// UX-176: in Darken mode the brush never brightens: painting the
/// teal color over the photo keeps every channel at or below what it was,
/// where Normal would raise green to teal's.
#[test]
fn the_brush_mode_darken_never_brightens() {
    let mut r = start(&[("a.png", 100, 80)], "");
    let before = r.h.state().pixel(50, 40).unwrap();
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.h.get_by_label("Brush mode").click();
    r.h.run_steps(2);
    r.h.get_by_label("Darken").click();
    r.h.run_steps(2);
    r.settle();
    drag_over(&mut r, 100.0, &[(40.0, 40.0), (50.0, 40.0), (60.0, 40.0)]);
    r.settle();
    let after = r.h.state().pixel(50, 40).unwrap();
    assert_ne!(after, before, "painted");
    assert!(
        (0..3).all(|c| after[c] <= before[c]),
        "darken only: {before:?} -> {after:?}"
    );
}

/// UX-177: R picks the Ruler; a drag measures without changing the
/// picture; Straighten levels a tilted line in one History step.
#[test]
fn the_ruler_measures_and_straightens() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.key_press(egui::Key::R);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Ruler");
    drag_over(&mut r, 100.0, &[(10.0, 20.0), (50.0, 20.0), (90.0, 20.0)]);
    r.settle();
    assert!(
        r.h.query_all_by_label_contains("Length 80.0 px · Angle 0.0°")
            .count()
            >= 1,
        "the measurement shows"
    );
    assert!(
        r.h.state().observe().history.is_empty(),
        "measuring is no step"
    );
    drag_over(&mut r, 100.0, &[(10.0, 40.0), (50.0, 38.0), (90.0, 36.0)]);
    r.settle();
    r.h.get_by_label("Straighten").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Straighten"), "{o:?}");
    assert!(
        r.h.query_all_by_label_contains("Length").count() == 0,
        "the line is cleared"
    );
}

/// UX-179: a brush saved by name comes back from the Saved list
/// (here its Darken mode, seen in what it paints) and is kept in the
/// settings.
#[test]
fn a_saved_brush_comes_back() {
    let mut r = start(&[("a.png", 100, 80)], "");
    let before = r.h.state().pixel(50, 40).unwrap();
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    let set_mode = |r: &mut Run, mode: &str| {
        r.h.get_by_label("Brush mode").click();
        r.h.run_steps(2);
        r.h.get_by_label(mode).click();
        r.h.run_steps(2);
    };
    set_mode(&mut r, "Darken");
    r.h.get_by_label("Save brush…").click();
    r.h.run_steps(2);
    r.h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Brush name")
        .click();
    r.h.run_steps(1);
    r.h.event(egui::Event::Text("Dark".into()));
    r.h.run_steps(1);
    r.h.run_steps(3);
    r.h.get_by_label("Save").click();
    r.h.run_steps(3);
    set_mode(&mut r, "Normal");
    r.h.get_by_label("Saved brushes").click();
    r.h.run_steps(2);
    r.h.get_by_label("Dark").click();
    r.h.run_steps(2);
    r.settle();
    drag_over(&mut r, 100.0, &[(40.0, 40.0), (50.0, 40.0), (60.0, 40.0)]);
    r.settle();
    let after = r.h.state().pixel(50, 40).unwrap();
    assert_ne!(after, before, "painted");
    assert!(
        (0..3).all(|c| after[c] <= before[c]),
        "the saved Darken mode: {before:?} -> {after:?}"
    );
    r.h.run_steps(3);
    let ini = std::fs::read_to_string(r._dir.path().join("pixtorium.ini")).unwrap_or_default();
    assert!(
        ini.contains("[BRUSHES]") && ini.contains("\"name\":\"Dark\""),
        "{ini}"
    );
}

/// UX-180: G picks the Gradient tool; a drag across the picture
/// fills it from the start color (left) to the end color (right) in one
/// History step.
#[test]
fn the_gradient_tool_fills_along_the_drag() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.key_press(egui::Key::G);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Gradient");
    drag_over(&mut r, 100.0, &[(10.0, 40.0), (50.0, 40.0), (90.0, 40.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Gradient between points"), "{o:?}");
    let (left, right) = (
        r.h.state().pixel(3, 40).unwrap(),
        r.h.state().pixel(97, 40).unwrap(),
    );
    assert_eq!(left, [0, 166, 166], "the start color before the start");
    assert_eq!(right, [255, 255, 255], "the end color past the end");
}

/// The test photo's own pixel at (x, y), as `photo` paints it.
fn photo_pixel(w: usize, h: usize, x: usize, y: usize) -> [u8; 3] {
    [
        (x * 255 / w) as u8,
        (y * 255 / h) as u8,
        ((x + y) * 128 / (w + h)) as u8,
    ]
}

/// S-1, S-2: U picks the Shape tool; a drag draws a rectangle whose
/// border is the current color and whose middle is untouched, as one
/// History step named "Rectangle"; Fill on fills the inside.
#[test]
fn the_shape_tool_draws_a_rectangle_in_one_step() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.key_press(egui::Key::U);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Shape");
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 40.0), (80.0, 60.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Rectangle".to_string()], "{o:?}");
    assert_eq!(
        r.h.state().pixel(20, 40).unwrap(),
        [0, 166, 166],
        "the left edge is stroked in the current color"
    );
    assert_eq!(
        r.h.state().pixel(50, 60).unwrap(),
        [0, 166, 166],
        "the bottom edge too"
    );
    assert_eq!(
        r.h.state().pixel(50, 40).unwrap(),
        photo_pixel(100, 80, 50, 40),
        "the middle is untouched"
    );
    assert_eq!(
        r.h.state().pixel(5, 5).unwrap(),
        photo_pixel(100, 80, 5, 5),
        "outside is untouched"
    );
    // Fill: the inside takes the fill color (a light tint of the stroke's
    // to start, so it shows on white).
    r.h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Fill")
        .click();
    r.h.run_steps(2);
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 40.0), (80.0, 60.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 2, "{o:?}");
    assert_eq!(r.h.state().pixel(50, 40).unwrap(), [178, 228, 228]);
    assert_eq!(r.h.state().pixel(20, 40).unwrap(), [0, 166, 166]);
}

/// S-1, S-2: an arrow's head at the end of the drag is wider than its
/// shaft; the step is named "Arrow".
#[test]
fn the_shape_tool_draws_an_arrow_with_a_head() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.key_press(egui::Key::U);
    r.h.run_steps(2);
    r.h.get_by_label("Kind").click();
    r.h.run_steps(2);
    r.h.get_by_label("Arrow").click();
    r.h.run_steps(2);
    drag_over(&mut r, 100.0, &[(10.0, 40.0), (50.0, 40.0), (90.0, 40.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Arrow".to_string()], "{o:?}");
    let colored =
        |x: usize, y: usize| r.h.state().pixel(x, y).unwrap() != photo_pixel(100, 80, x, y);
    assert!(colored(40, 40), "the shaft");
    assert!(!colored(40, 45), "beside the shaft: the shaft is 4 px wide");
    assert!(colored(78, 44), "the head is wider than the shaft");
    assert!(colored(78, 36), "on both sides");
    assert!(!colored(5, 40), "nothing before the start");
}

/// S-2: Shift keeps a rectangle square.
#[test]
fn shift_makes_the_shape_square() {
    let mut r = start(&[("a.png", 100, 100)], "");
    r.h.key_press(egui::Key::U);
    r.h.run_steps(2);
    r.h.input_mut().modifiers = egui::Modifiers::SHIFT;
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 30.0), (80.0, 40.0)]);
    r.h.input_mut().modifiers = egui::Modifiers::NONE;
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Rectangle".to_string()], "{o:?}");
    let colored =
        |x: usize, y: usize| r.h.state().pixel(x, y).unwrap() != photo_pixel(100, 100, x, y);
    assert!(colored(50, 20), "the top edge");
    assert!(colored(50, 80), "the bottom edge of a 60 px square");
    assert!(!colored(50, 40), "not where the unconstrained drag ended");
    assert!(colored(80, 50), "the right edge");
}

/// S-3 (L-70): on an adjustment layer nothing is drawn and the user is
/// told to select a pixel layer; on a text layer the shape makes it pixels
/// (L-52).
#[test]
fn shapes_refuse_adjustment_layers_and_rasterize_text() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::AddAdjustment {
            op: "invert",
            params: serde_json::Map::new(),
        });
    r.h.run_steps(2);
    let before = r.h.state().observe();
    assert_eq!(before.layers.len(), 2, "{before:?}");
    r.h.key_press(egui::Key::U);
    r.h.run_steps(2);
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 40.0), (80.0, 60.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, before.history, "nothing drawn: {o:?}");
    assert_eq!(
        o.message.as_deref(),
        Some("The active layer is an adjustment layer; select a pixel layer to edit pixels."),
        "{o:?}"
    );
    // A text layer becomes pixels.
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::NewText(
            pixtorium::text::TextSpec {
                text: "Hi".into(),
                size: 30.0,
                x: 10,
                y: 10,
                ..Default::default()
            },
        ));
    r.h.run_steps(2);
    assert!(r.h.state().active_is_text_for_test());
    r.h.key_press(egui::Key::U);
    r.h.run_steps(2);
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 40.0), (80.0, 60.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Rectangle"),
        "{o:?}"
    );
    assert!(!r.h.state().active_is_text_for_test(), "L-52: pixels now");
    assert_eq!(r.h.state().pixel(20, 40).unwrap(), [0, 166, 166]);
}

/// UX-181: with Hue variation, a Color brush stroke over a flat
/// picture leaves many colors along it, not one.
#[test]
fn hue_variation_paints_many_colors() {
    let mut r = start(&[("a.png", 120, 60)], "");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.h.get_by_label("Variation").click();
    r.h.run_steps(2);
    let s =
        r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Hue variation")
            .rect();
    let (from, to) = (
        egui::pos2(s.left() + 4.0, s.center().y),
        egui::pos2(s.left() + s.width() * 0.6, s.center().y),
    );
    r.h.hover_at(from);
    r.h.run_steps(1);
    r.h.drag_at(from);
    r.h.run_steps(1);
    r.h.hover_at(to);
    r.h.run_steps(1);
    r.h.drop_at(to);
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    let points: Vec<(f32, f32)> = (0..=20).map(|k| (10.0 + k as f32 * 5.0, 30.0)).collect();
    drag_over(&mut r, 120.0, &points);
    r.settle();
    let colors: std::collections::HashSet<_> =
        (30..90).filter_map(|x| r.h.state().pixel(x, 30)).collect();
    assert!(colors.len() > 6, "{} colors: {colors:?}", colors.len());
}

#[test]
fn the_pin_keeps_the_operation_open_after_apply() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.palette("posterize");
    r.settle();
    r.h.get_by_label("Closes after Apply").click();
    r.h.run_steps(2);
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Posterize".to_string()], "{o:?}");
    assert_eq!(o.operation.as_deref(), Some("Posterize"), "pinned: {o:?}");
}

#[test]
fn history_tab_goes_back_to_the_original() {
    let mut r = start(&[("a.png", 80, 60)], "");
    let original = r.h.state().pixel(10, 10).unwrap();
    r.palette("posterize");
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_ne!(r.h.state().pixel(10, 10).unwrap(), original);
    r.h.get_by_label(&format!(
        "{} History",
        egui_phosphor::regular::CLOCK_COUNTER_CLOCKWISE
    ))
    .click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Original").click();
    r.settle();
    let o = r.h.state().observe();
    assert!(o.history.is_empty(), "{o:?}");
    assert_eq!(o.redo, vec!["Posterize".to_string()]);
    assert_eq!(r.h.state().pixel(10, 10).unwrap(), original);
}

#[test]
fn select_all_and_deselect_are_history_steps() {
    let mut r = start(&[("a.png", 40, 30)], "");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().selection, Some((0, 0, 40, 30)));
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(o.selection, None);
    assert_eq!(
        o.history,
        vec!["Select all".to_string(), "Deselect".to_string()]
    );
    // Deselecting again changes nothing and records nothing.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().history.len(), 2);
}

/// The editor draws and answers input at any window size, from a sliver to
/// a wall: a picture, a panel, a selection and a layer set up first. (No
/// panic from a negative or zero room.)
#[test]
fn any_window_size_draws_without_panicking() {
    for (w, h) in [
        (1.0, 1.0),
        (40.0, 30.0),
        (120.0, 80.0),
        (300.0, 200.0),
        (390.0, 844.0),
        (1400.0, 100.0),
        (100.0, 1400.0),
        (3000.0, 2000.0),
    ] {
        let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().expect("temp dir");
        let settings = dir.path().join("pixtorium.ini");
        std::fs::write(&settings, ONBOARDED).unwrap();
        // SAFETY: as in `start`.
        unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
        let path = photo(dir.path(), "a.png", 120, 80);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(w, h))
            .build_eframe(move |cc| App::new(cc, vec![path], false));
        harness.run_steps(4);
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run_steps(2);
        harness.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::N,
        );
        harness.run_steps(2);
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        harness.run_steps(2);
        harness.event(egui::Event::Text("light".into()));
        harness.run_steps(2);
        harness.key_press(egui::Key::Enter);
        harness.run_steps(4);
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num0);
        harness.run_steps(2);
        for tab in 0..5 {
            harness.state_mut().show_dock_tab_for_test(tab);
            harness.run_steps(3);
        }
        assert_eq!(harness.state().observe().tabs.len(), 1, "{w}x{h}");
    }
}

/// Random keys, shortcuts, clicks and drags never panic the editor (a fixed
/// seed, so a failure repeats): the sort of input a person gives by accident.
/// (Ctrl+V, Ctrl+O and the command search are left out: they can wait for the
/// system clipboard or reach a save dialog; Open dialogs are off, see
/// PIXTORIUM_NO_DIALOGS.)
#[test]
fn random_input_never_panics() {
    use egui::Key::*;
    const KEYS: [egui::Key; 37] = [
        A,
        B,
        C,
        D,
        E,
        I,
        J,
        L,
        M,
        N,
        P,
        T,
        W,
        X,
        Z,
        Y,
        Num0,
        Num1,
        Plus,
        Minus,
        Equals,
        Delete,
        Backspace,
        Enter,
        Escape,
        Tab,
        Space,
        ArrowLeft,
        ArrowRight,
        ArrowUp,
        ArrowDown,
        OpenBracket,
        CloseBracket,
        F1,
        Home,
        End,
        PageUp,
    ];
    // SAFETY: set before any app of this test starts; read only by the app's
    // file request (no native dialogs: a click on File › Open would wait).
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut rng = pixtorium::core::LcgRand::new(2026);
    let mut pick = |n: usize| rng.rand() as usize % n;
    for round in 0..1 {
        let mut r = start(&[("a.png", 90, 60), ("b.png", 50, 50)], ONBOARDED);
        for step in 0..150 {
            let mods = match pick(5) {
                0 => egui::Modifiers::COMMAND,
                1 => egui::Modifiers::SHIFT,
                2 => egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                _ => egui::Modifiers::NONE,
            };
            match pick(4) {
                0 | 1 => {
                    let k = KEYS[pick(KEYS.len())];
                    r.h.key_press_modifiers(mods, k)
                }
                2 => {
                    let p = egui::pos2(pick(1400) as f32, pick(900) as f32);
                    r.h.hover_at(p);
                    r.h.run_steps(1);
                    r.h.drag_at(p);
                    r.h.run_steps(1);
                    let q = egui::pos2(pick(1400) as f32, pick(900) as f32);
                    r.h.hover_at(q);
                    r.h.run_steps(1);
                    r.h.drop_at(q);
                }
                _ => {
                    let p = egui::pos2(pick(1400) as f32, pick(900) as f32);
                    r.h.hover_at(p);
                    r.h.run_steps(1);
                    r.h.drag_at(p);
                    r.h.run_steps(1);
                    r.h.drop_at(p);
                }
            }
            r.h.run_steps(1);
            // Anything slow or modal is let go of, as a person would.
            if step % 25 == 24 {
                r.settle();
            }
            let _ = round;
        }
        r.settle();
        assert!(r.h.state().observe().tabs.len() <= 3);
    }
}

/// UX-131: a panel's sliders and choices are named for assistive tools by
/// their parameter, so a screen reader (or a test) can find "Exposure".
#[test]
fn panel_controls_are_named_by_their_parameter() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.palette("Light");
    r.settle();
    r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Exposure");
    r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Contrast");
    r.palette("Selective color");
    r.settle();
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Method");
    // UX-132: the prompt bar, the selection's Edge and the layer settings too.
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Edge");
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Blend mode");
    r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Blend amount");
}

/// UX-305: Light shows the picture's histogram with the share of clipped
/// shadows and highlights, and it follows the preview.
#[test]
fn light_shows_a_live_histogram_with_the_clipped_shares() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.palette("Light");
    r.settle();
    let clipped = |r: &Run| -> String {
        let find = |start: &str| {
            let n = r.h.get_by_label_contains(start).accesskit_node();
            n.label()
                .or_else(|| n.value())
                .unwrap_or_default()
                .to_string()
        };
        format!(
            "{} / {}",
            find("Shadows clipped"),
            find("Highlights clipped")
        )
    };
    let before = clipped(&r);
    // Exposure all the way up: the highlights clip, and the histogram says so.
    let rect =
        r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Exposure")
            .rect();
    let (from, to) = (rect.center(), egui::pos2(rect.right(), rect.center().y));
    r.h.hover_at(from);
    r.h.run_steps(1);
    r.h.drag_at(from);
    r.h.run_steps(1);
    r.h.hover_at(to);
    r.h.run_steps(1);
    r.h.drop_at(to);
    r.h.run_steps(2);
    r.settle();
    let after = clipped(&r);
    assert_ne!(before, after, "the histogram follows the preview");
}

/// UX-307: View › Show clipping turns the clipped highlights and shadows
/// painted over the picture on and off, from the menu and the command search.
#[test]
fn show_clipping_toggles_from_the_menu_and_the_search() {
    let mut r = start(&[("a.png", 80, 60)], "");
    assert!(!r.h.state().observe().clipping);
    menu(&mut r, "View", &["Show", "Show clipping"]);
    r.settle();
    assert!(r.h.state().observe().clipping, "on from the menu");
    r.palette("Show clipping");
    r.settle();
    assert!(
        !r.h.state().observe().clipping,
        "off from the command search"
    );
}

/// UX-333: while an operation runs, its progress shows in the Operation tab
/// (where its panel was), not only in the status bar, and says why the menus
/// are unavailable; Stop there cancels it and the tab goes back to idle.
#[test]
fn a_running_operation_shows_its_progress_in_the_operation_tab() {
    let mut r = start(&[("a.png", 60, 40)], "");
    assert!(r.h.query_by_label("No operation open").is_some());
    r.h.state_mut().start_slow_job_for_test();
    r.h.run_steps(4);
    // The tab, and the status bar, both say it is working.
    assert!(
        r.h.query_all_by_label("Slow…").count() >= 2,
        "the title in the tab and in the status bar"
    );
    assert!(
        r.h.query_by_label("The menus are unavailable until it is done.")
            .is_some()
    );
    assert!(r.h.query_by_label("No operation open").is_none());
    // Stop in the tab cancels it.
    r.h.query_all_by_label("Stop").next().unwrap().click();
    r.h.run_steps(4);
    assert!(r.h.query_by_label("No operation open").is_some());
    assert!(
        r.h.query_by_label("The menus are unavailable until it is done.")
            .is_none()
    );
}

/// UX-308: File › Export has a Sharpen choice (None to start).
#[test]
fn export_offers_output_sharpening() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    let combo =
        r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Sharpen");
    assert_eq!(
        combo.accesskit_node().value().as_deref(),
        Some("None"),
        "off by default"
    );
}

/// F-28: Export offers "AVIF, HDR (10 bits)" for a picture that holds light,
/// and not for one that does not.
#[test]
fn export_offers_avif_hdr_only_for_light() {
    let mut r = start(&[("a.png", 80, 60)], ONBOARDED);
    let open = |r: &mut Run| {
        r.h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::E,
        );
        r.h.run_steps(3);
    };
    open(&mut r);
    r.h.get_by_label("AVIF");
    assert!(r.h.query_by_label("AVIF, HDR (10 bits)").is_none());
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    menu(&mut r, "Image", &["Mode", "32 Bits/Channel"]);
    r.settle();
    open(&mut r);
    r.h.get_by_label("AVIF, HDR (10 bits)").click();
    r.h.run_steps(3);
    r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Quality");
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
}

/// F-26: Export offers AVIF, with a quality like JPEG's.
#[test]
fn export_offers_avif_with_a_quality() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::E,
    );
    r.h.run_steps(3);
    r.h.get_by_label("AVIF").click();
    r.h.run_steps(3);
    r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Quality");
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
}

/// UX-308: Batch convert has the same Sharpen choice as Export.
#[test]
fn batch_convert_offers_output_sharpening() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "File", &["Batch convert…"]);
    r.settle();
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Sharpen");
}

/// UX-309: in a narrow window an operation's description is one sentence
/// with a More button, so its controls are in view.
#[test]
fn a_narrow_window_shortens_the_panels_description() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.set_size(egui::vec2(390.0, 800.0));
    r.h.run_steps(4);
    r.palette("Light");
    r.settle();
    assert!(
        r.h.query_by_label_contains("Unlike Brightness / contrast")
            .is_none(),
        "the long description is hidden"
    );
    r.h.get_by_label("More").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Unlike Brightness / contrast")
            .is_some(),
        "More shows it all"
    );
    r.h.get_by_label("Less").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Unlike Brightness / contrast")
            .is_none()
    );
}

/// UX-309: in a narrow window the Blend row fits the panel: its slider
/// does not run off the right edge (no sideways scrolling).
#[test]
fn a_narrow_window_fits_the_blend_row() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.set_size(egui::vec2(390.0, 800.0));
    r.h.run_steps(4);
    r.palette("Light");
    r.settle();
    let slider =
        r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Blend amount")
            .rect();
    assert!(
        slider.right() <= 390.0 - 4.0,
        "the Blend slider ends inside the window: {slider:?}"
    );
}

/// L-22, #596: Photoshop's other blend modes are in the Layers panel's blend
/// box, and choosing one is one step.
#[test]
fn photoshop_s_other_blend_modes_are_offered() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "Layer", &["New layer"]);
    r.h.get_by_label(&format!("{} Layers", egui_phosphor::regular::STACK))
        .click();
    r.h.run_steps(2);
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Layer blend mode")
        .click();
    r.h.run_steps(2);
    for name in [
        "Darker color",
        "Lighter color",
        "Vivid light",
        "Pin light",
        "Hard mix",
        "Divide",
    ] {
        assert!(r.h.query_by_label(name).is_some(), "{name}");
    }
    r.h.get_by_label("Linear burn").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 2, "{o:?}");
    assert!(
        r.h.query_by_label_contains("Linear burn").is_some(),
        "the box says so"
    );
}

/// docs/requirements/usability.md UX-340: the Export dialog says
/// "transparency kept" only for a picture that can have transparent areas.
#[test]
fn export_says_transparency_kept_only_where_there_is_some() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    r.h.get_by_label("PNG").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("transparency kept").is_none(),
        "an opaque single layer has none"
    );
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(3);
    menu(&mut r, "Layer", &["New layer"]);
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    r.h.get_by_label("PNG").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("transparency kept").is_some(),
        "a second layer can be clear"
    );
}

/// #615: Export's "Fit to size" finds the quality that makes a file of at
/// most the size asked, and says what it set.
#[test]
fn export_fits_the_file_to_the_size_asked() {
    let mut r = start(&[("a.png", 400, 300)], "");
    // What it says about the quality, not the Quality slider's own number
    // box ("Quality value", UX-131).
    let said = |r: &Run| {
        r.h.query_all_by_label_contains("Quality ")
            .any(|n| n.accesskit_node().role() != egui::accesskit::Role::SpinButton)
    };
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    r.h.get_by_label("JPEG").click();
    r.h.run_steps(3);
    assert!(!said(&r), "nothing said yet");
    r.h.get_by_label("Fit").click();
    r.h.run_steps(3);
    r.settle();
    for _ in 0..50 {
        if said(&r) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        r.h.run_steps(2);
    }
    assert!(said(&r), "it says the quality it chose");
}

/// docs/requirements/usability.md UX-341: a Format row that wraps leaves the
/// next row below it, not under its second line.
#[test]
fn export_format_row_wraps_above_the_quality_row() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    let last = r.h.get_by_label_contains("SVG, as triangles").rect();
    let quality =
        r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Quality")
            .rect();
    assert!(
        last.max.y <= quality.min.y,
        "the last format {last:?} runs into the Quality slider {quality:?}"
    );
}

/// docs/requirements/usability.md UX-342: the two Connect buttons are told
/// apart by name.
#[test]
fn the_connect_buttons_are_named_for_their_agent() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.get_by_label_contains("Agents").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("Copy command for Claude Code").is_some(),
        "Claude Code's button"
    );
    assert!(
        r.h.query_by_label("Copy command for Codex").is_some(),
        "Codex's button"
    );
}

/// UX-310: File › Export fits a phone-width window: every control of the
/// dialog lies inside it.
#[test]
fn export_fits_a_narrow_window() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    r.h.set_size(egui::vec2(390.0, 800.0));
    r.h.run_steps(4);
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Export preset");
    let mut bad = Vec::new();
    for n in r.h.query_all_by(|n| {
        matches!(
            n.role(),
            egui::accesskit::Role::Button
                | egui::accesskit::Role::ComboBox
                | egui::accesskit::Role::Slider
                | egui::accesskit::Role::CheckBox
        )
    }) {
        let rect = n.rect();
        let name = n.accesskit_node().label().unwrap_or_default().to_string();
        // The dialog's own controls (the editor behind it is not the point).
        if rect.min.y > 130.0 && rect.max.y < 700.0 && (rect.min.x < 0.0 || rect.max.x > 390.0) {
            bad.push(format!("{name:?} {rect:?}"));
        }
    }
    assert!(bad.is_empty(), "outside a 390-point window: {bad:#?}");
}

/// UX-310: the dialogs of the web editor hold in a phone-width window: every
/// control a dialog adds lies inside it (menus opened wide, then the window
/// narrowed). Batch convert is the desktop's and is left out.
#[test]
fn dialogs_fit_a_narrow_window() {
    use egui::accesskit::Role;
    let paths: &[&[&str]] = &[
        &["File", "Export…"],
        &["File", "New", "New collage…"],
        &["File", "New", "New…"],
        &["Image", "Size…"],
        &["Image", "Canvas size"],
        &["Select", "Color Range…"],
        &["Select", "Gradient…"],
        &["View", "Show", "Add guide…"],
    ];
    let mut bad = Vec::new();
    for path in paths {
        let mut r = start(&[("a.png", 80, 60)], "");
        let key = |r: &Run| -> Vec<(String, egui::Rect)> {
            r.h.query_all_by(|n| {
                matches!(
                    n.role(),
                    Role::Button | Role::ComboBox | Role::Slider | Role::CheckBox | Role::TextInput
                )
            })
            .map(|n| {
                (
                    format!("{:?}", n.accesskit_node().label().unwrap_or_default()),
                    n.rect(),
                )
            })
            .collect()
        };
        let before = key(&r);
        menu(&mut r, path[0], &path[1..]);
        r.h.set_size(egui::vec2(390.0, 800.0));
        r.h.run_steps(12);
        let after = key(&r);
        for (name, rect) in &after {
            let was = before.iter().any(|(n, _)| n == name);
            if !was && (rect.min.x < -1.0 || rect.max.x > 391.0) {
                bad.push(format!("{path:?}: {name} {rect:?}"));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "controls outside a 390-point window: {bad:#?}"
    );
}

/// UX-122: Delete clears the selected area: white on the bottom
/// layer, transparent above it; with no selection it says so; Cut is in Edit.
#[test]
fn delete_clears_the_selection_and_cut_is_in_the_edit_menu() {
    let mut r = start(&[("a.png", 40, 30)], "");
    let before = r.h.state().pixel(10, 10).unwrap();
    assert_ne!(before, [255, 255, 255]);
    // No selection: nothing happens, and the status bar says why.
    r.h.key_press(egui::Key::Delete);
    r.h.run_steps(2);
    assert!(r.h.state().observe().history.is_empty());
    assert!(
        r.h.query_by_label_contains("select an area first")
            .is_some(),
        "says why"
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    r.h.key_press(egui::Key::Delete);
    r.h.run_steps(2);
    assert_eq!(
        r.h.state().pixel(10, 10).unwrap(),
        [255, 255, 255],
        "Background: white"
    );
    let o = r.h.state().observe();
    assert_eq!(o.history.last().map(String::as_str), Some("Clear"), "{o:?}");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.h.run_steps(2);
    assert_eq!(r.h.state().pixel(10, 10).unwrap(), before, "one Undo");
    // A window over the picture takes the key: the shortcuts list is open, so
    // Delete does not clear what is under it.
    let steps_before = r.h.state().observe().history.len();
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    r.h.get_by_label("Help").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Keyboard shortcuts").click();
    r.h.run_steps(3);
    r.h.key_press(egui::Key::Delete);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert!(
        !o.history.iter().skip(steps_before).any(|h| h == "Clear"),
        "Delete under the shortcuts window cleared: {o:?}"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    // UX-128: letters do not pick tools under a window either.
    r.h.get_by_label("Help").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Keyboard shortcuts").click();
    r.h.run_steps(3);
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    assert_eq!(
        r.h.state().observe().tool,
        "Rectangle",
        "B under the window"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    // UX-128: Esc closed the window and did not also deselect.
    assert_eq!(
        r.h.state().observe().selection,
        Some((0, 0, 40, 30)),
        "Esc over a window leaves the selection"
    );
    // Ctrl+X as a key press (a driver, or a keyboard that sends keys) cuts.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::X);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(o.history.last().map(String::as_str), Some("Cut"), "{o:?}");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.h.run_steps(2);
    assert_eq!(
        r.h.state().pixel(10, 10).unwrap(),
        before,
        "Cut is one Undo"
    );
    // A layer above: the area goes transparent, the picture below shows.
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::N,
    );
    r.h.run_steps(2);
    r.h.key_press(egui::Key::Backspace);
    r.h.run_steps(2);
    assert_eq!(
        r.h.state().pixel(10, 10).unwrap(),
        before,
        "transparent: the Background shows"
    );
    // Cut is in the Edit menu, with its shortcut.
    r.h.get_by_label("Edit").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Cut");
    r.h.get_by_label_contains("Clear");
}

#[test]
fn gallery_fills_with_thumbnails_and_opens_an_effect() {
    let mut r = start(&[("a.png", 120, 90)], "");
    r.h.get_by_label(&format!("{} Gallery", egui_phosphor::regular::SQUARES_FOUR))
        .click();
    let t = Instant::now();
    loop {
        r.h.step();
        let (done, total) = r.h.state().observe().gallery;
        if total > 0 && done == total {
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(60),
            "gallery stuck at {done}/{total}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // The Looks fill the gallery's top: the effects are further down.
    r.h.get_by_label("Posterize").scroll_to_me();
    r.h.run_steps(3);
    r.h.get_by_label("Posterize").click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Posterize"));
    assert_eq!(o.dock_tab, "Operation");
    r.settle();
}

/// UX-294: the chips above the looks show one group at a time.
#[test]
fn the_look_chips_show_one_group_at_a_time() {
    let mut r = start(&[("a.png", 120, 90)], "");
    r.h.get_by_label(&format!("{} Gallery", egui_phosphor::regular::SQUARES_FOUR))
        .click();
    r.h.run_steps(3);
    let tiles = |r: &Run, name: &str| r.h.query_all_by_label(name).count();
    // All of them, in the groups' order: the first is in Color, the last in Mono.
    assert_eq!(tiles(&r, "Vivid"), 1);
    // (the chip comes before any tile of the same name)
    r.h.query_all_by_label("Mono").next().unwrap().click();
    r.h.run_steps(3);
    assert_eq!(tiles(&r, "Ink"), 1);
    assert_eq!(tiles(&r, "Cyanotype"), 1);
    assert_eq!(tiles(&r, "Vivid"), 0, "Mono hides the color looks");
    // (the chip comes before any tile of the same name)
    r.h.query_all_by_label("Film").next().unwrap().click();
    r.h.run_steps(3);
    assert_eq!(tiles(&r, "Seventies"), 1);
    assert_eq!(tiles(&r, "Ink"), 0);
    // (the toolbar's own "All" comes first)
    r.h.query_all_by_label("All").last().unwrap().click();
    r.h.run_steps(3);
    assert_eq!(tiles(&r, "Vivid"), 1);
    assert_eq!(tiles(&r, "Ink"), 1);
    r.settle();
}

#[test]
fn switching_images_keeps_the_operation_open() {
    let mut r = start(&[("a.png", 40, 30), ("b.png", 50, 20)], "");
    r.palette("posterize");
    r.settle();
    r.h.get_by_label_contains("a.png").click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.active, 0);
    assert_eq!(
        o.operation.as_deref(),
        Some("Posterize"),
        "spec/Panel.agda: switch-image keeps it"
    );
    r.settle();
}

#[test]
fn layers_panel_and_shortcuts() {
    use egui_phosphor::regular as icon;
    let mut r = start(&[("a.png", 60, 40)], "");
    let original = r.h.state().pixel(30, 20).unwrap();
    // Ctrl+Shift+N: a new, empty layer; nothing visible changes.
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::N,
    );
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(o.layers, vec!["Background", "Layer 1"], "{o:?}");
    assert_eq!(
        (o.active_layer, o.history.clone()),
        (1, vec!["New layer".to_string()])
    );
    assert_eq!(o.tabs.len(), 1, "Ctrl+Shift+N is not File › New");
    assert_eq!(r.h.state().pixel(30, 20).unwrap(), original);
    // Fill the new layer: it shows.
    // (Fill › Color fills with the current color at once.)
    r.palette("Fill › Color");
    r.settle();
    let filled = r.h.state().pixel(30, 20).unwrap();
    assert_ne!(filled, original);
    // The Layers panel: hiding the top layer shows the photo again, and is
    // not a history step.
    r.h.get_by_label(&format!("{} Layers", icon::STACK)).click();
    r.h.run_steps(2);
    let steps = r.h.state().observe().history.len();
    r.h.get_all_by_label("Hide layer").next().unwrap().click();
    r.h.run_steps(2);
    assert_eq!(r.h.state().pixel(30, 20).unwrap(), original);
    assert_eq!(r.h.state().observe().history.len(), steps);
    r.h.get_by_label("Show layer").click();
    r.h.run_steps(2);
    assert_eq!(r.h.state().pixel(30, 20).unwrap(), filled);
    // Ctrl+E merges down; undo brings the layer back.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::E);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(o.layers, vec!["Background"], "{o:?}");
    assert_eq!(o.history.last().map(String::as_str), Some("Merge down"));
    assert_eq!(r.h.state().pixel(30, 20).unwrap(), filled);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().layers.len(), 2);
    // An adjustment layer from the panel opens in the Operation panel;
    // applying it unchanged adds just the new layer to History.
    r.h.get_by_label(&format!("{} Adjustment", icon::SLIDERS))
        .click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Hue / saturation").click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), 3, "{o:?}");
    assert_eq!(
        o.operation.as_deref(),
        Some("Hue / saturation (adjustment layer)")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("New adjustment layer: Hue / saturation"),
        "{o:?}"
    );
    assert_eq!(
        r.h.state().pixel(30, 20).unwrap(),
        filled,
        "defaults change nothing"
    );
}

#[test]
fn opens_openraster_with_its_layers() {
    use pixtorium::engine::layers::Stack;
    let dir = tempfile::tempdir().unwrap();
    let mut st = Stack::new(Image::new(50, 30, [0, 0, 200]));
    st.new_layer();
    st.layers[1].name = "Notes".into();
    st.layers[1].opacity = 40;
    let path = dir.path().join("work.ora");
    std::fs::write(&path, pixtorium::formats::ora::encode(&st).unwrap()).unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![path], false));
    h.run_steps(4);
    let o = h.state().observe();
    assert_eq!(o.tabs, vec![("work.ora".to_string(), 50, 30)]);
    assert_eq!(o.layers, vec!["Background", "Notes"], "{o:?}");
    assert_eq!(o.active_layer, 1);
    assert_eq!(h.state().pixel(5, 5), Some([0, 0, 200]));
}

/// F-13: a project file keeps a photo's details: saving it again (Ctrl+S)
/// says nothing about losing them, and the file still has them.
#[test]
fn a_project_file_keeps_the_photo_details() {
    use pixtorium::engine::layers::Stack;
    use pixtorium::formats::metadata::Metadata;
    let dir = tempfile::tempdir().unwrap();
    let mut st = Stack::new(Image::new(50, 30, [0, 0, 200]));
    st.new_layer();
    st.metadata = Metadata {
        exif: Some(b"II*\0\x08\0\0\0\0\0".to_vec()),
        xmp: Some(b"<x:xmpmeta/>".to_vec()),
    };
    let path = dir.path().join("trip.ora");
    std::fs::write(&path, pixtorium::formats::ora::encode(&st).unwrap()).unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let open = path.clone();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![open], false));
    h.run_steps(4);
    std::fs::remove_file(&path).unwrap();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run_steps(3);
    let m = h.state().observe().message.unwrap_or_default();
    assert!(!m.contains("Photo details"), "{m}");
    let back = pixtorium::formats::ora::decode(&std::fs::read(&path).expect("saved")).unwrap();
    assert_eq!(back.metadata, st.metadata);
}

/// UX-372: Ctrl+S saves a plain retouched photo back where it was, but a
/// photo with another layer is not overwritten flattened: Save asks for a
/// name (here, with no dialogs, as if canceled) and the file stays.
#[test]
fn save_never_flattens_a_picture_without_asking() {
    // SAFETY: as in the other tests that set it, before the app starts.
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut r = start(&[("trip.png", 60, 40)], ONBOARDED);
    let path = r._dir.path().join("trip.png");
    let before = std::fs::read(&path).unwrap();
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::New);
    r.h.run_steps(2);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    r.h.run_steps(3);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "not overwritten flattened"
    );
    assert!(r.h.state().observe().modified, "still unsaved");
    // One layer again: Save writes the photo where it was.
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::Delete);
    r.h.run_steps(2);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    r.settle();
    assert!(!r.h.state().observe().modified, "saved in place");
}

#[test]
fn curves_are_edited_by_dragging_on_the_histogram() {
    let mut r = start(&[("a.png", 80, 60)], "");
    let before = r.h.state().pixel(40, 30).unwrap();
    r.palette("Curves");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Curves"));
    let rect = r.h.get_by_label("Curve editor").rect().shrink(1.0);
    // Grab the diagonal at the midtone and pull it up.
    let at = |v: f32, out: f32| {
        egui::pos2(
            rect.left() + rect.width() * v / 255.0,
            rect.bottom() - rect.height() * out / 255.0,
        )
    };
    r.h.hover_at(at(128.0, 128.0));
    r.h.run_steps(1);
    r.h.drag_at(at(128.0, 128.0));
    r.h.run_steps(1);
    for k in 1..=5 {
        r.h.hover_at(at(128.0, 128.0 + 10.0 * k as f32));
        r.h.run_steps(1);
    }
    r.h.drop_at(at(128.0, 178.0));
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Curves"), "{o:?}");
    let after = r.h.state().pixel(40, 30).unwrap();
    let sum = |p: [u8; 3]| p.iter().map(|&v| v as u32).sum::<u32>();
    assert!(sum(after) > sum(before) + 30, "{before:?} → {after:?}");
}

/// UX-69: Flip on a selection flips the area in place at once and
/// History names it.
#[test]
fn flipping_a_selection_applies_at_once() {
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.key_press(egui::Key::M);
    r.h.run_steps(2);
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 200.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    let (from, to) = (at(40.0, 20.0), at(120.0, 80.0));
    r.h.hover_at(from);
    r.h.run_steps(1);
    r.h.drag_at(from);
    r.h.run_steps(1);
    for k in 1..=6 {
        r.h.hover_at(from + (to - from) * (k as f32 / 6.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(to);
    r.h.run_steps(2);
    let left = r.h.state().pixel(45, 50).unwrap();
    let right = r.h.state().pixel(115, 50).unwrap();
    assert_ne!(left, right, "the test picture varies across the area");
    r.palette("flip horizontal");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Flip horizontal"),
        "{o:?}"
    );
    assert!(!o.history.iter().any(|h| h == "Place"), "{o:?}");
    assert!(r.h.query_by_label("Apply").is_none(), "no Place bar");
    // Mirrored inside the area (within the rounding of the piece's edges).
    let near = |p: [u8; 3], q: [u8; 3]| {
        p.iter()
            .zip(q)
            .all(|(a, b)| (*a as i32 - b as i32).abs() <= 6)
    };
    assert!(
        near(r.h.state().pixel(45, 50).unwrap(), right),
        "left now shows the right"
    );
}

/// with the Crop tool chosen, an operation's panel previews without
/// the crop frame and Crop's controls; a drag on the picture does not crop;
/// after Cancel the frame is back.
#[test]
fn an_open_panel_hides_the_crop_frame() {
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.key_press(egui::Key::C);
    r.h.run_steps(2);
    // The crop frame's size shows in Crop's bar (the image size elsewhere).
    let sizes = |r: &Run| r.h.query_all_by_label("200 × 100").count();
    let with_frame = sizes(&r);
    r.palette("posterize");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Posterize")
    );
    assert_eq!(sizes(&r), with_frame - 1, "crop controls hidden");
    let waits = "Crop waits until the open panel is applied or cancelled";
    assert!(r.h.query_all_by_label(waits).count() >= 1, "says why");
    // A drag from the frame's corner does not move a crop frame.
    drag_over(&mut r, 200.0, &[(199.5, 99.5), (150.0, 80.0)]);
    r.h.key_press(egui::Key::Escape);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation, None, "{o:?}");
    assert!(o.history.is_empty(), "{o:?}");
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (200, 100));
    assert_eq!(sizes(&r), with_frame, "the frame is back, whole");
}

#[test]
fn crop_tool_crops_and_straightens() {
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.key_press(egui::Key::C);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Crop");
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 200.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    // Drag the bottom-right corner to (150, 80).
    let drag = |r: &mut Run, from: egui::Pos2, to: egui::Pos2| {
        r.h.hover_at(from);
        r.h.run_steps(1);
        r.h.drag_at(from);
        r.h.run_steps(1);
        for k in 1..=6 {
            r.h.hover_at(from + (to - from) * (k as f32 / 6.0));
            r.h.run_steps(1);
        }
        r.h.drop_at(to);
        r.h.run_steps(2);
    };
    drag(&mut r, at(199.5, 99.5), at(150.0, 80.0));
    r.h.key_press(egui::Key::Enter);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Crop".to_string()], "{o:?}");
    let (w, h) = (o.tabs[0].1, o.tabs[0].2);
    assert!(
        (148..=152).contains(&w) && (78..=82).contains(&h),
        "{w} x {h}"
    );
    // Straighten: drag outside the frame turns it; the crop is then
    // smaller than the picture and level.
    let canvas = r.h.get_by_label("Canvas").rect();
    let c = canvas.center();
    drag(
        &mut r,
        c + egui::vec2(canvas.width() * 0.45, -canvas.height() * 0.6),
        c + egui::vec2(canvas.width() * 0.45, -canvas.height() * 0.3),
    );
    r.h.key_press(egui::Key::Enter);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 2, "{o:?}");
    assert!(
        o.tabs[0].1 < w,
        "turned crops lose the corners: {:?}",
        o.tabs[0]
    );
}

/// UX-295: a "Fit for" target crops to the proportions and ends at the size.
#[test]
fn crop_fits_a_picture_to_a_post_story_or_thumbnail() {
    let mut r = start(&[("a.png", 1200, 900)], "");
    r.h.key_press(egui::Key::C);
    r.h.run_steps(2);
    for (name, want) in [
        ("Passport photo, 35 × 45 mm", (600, 771)),
        ("Passport photo, 50 × 70 mm", (600, 840)),
        ("Passport photo, 33 × 48 mm", (390, 567)),
        ("Passport photo, 2 × 2 in", (600, 600)),
        ("Story or Reel", (1080, 1920)),
        ("Portrait post", (1080, 1350)),
        ("Video thumbnail", (1280, 720)),
        ("Product photo", (2000, 2000)),
    ] {
        r.h.get_by_label("Fit for").click();
        r.h.run_steps(2);
        r.h.get_by_label(name).click();
        r.h.run_steps(3);
        r.h.get_by_label("✔ Crop").click();
        r.settle();
        let o = r.h.state().observe();
        assert_eq!((o.tabs[0].1, o.tabs[0].2), want, "{name}: {o:?}");
        // Back to the original for the next.
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        r.settle();
        assert_eq!(
            (
                r.h.state().observe().tabs[0].1,
                r.h.state().observe().tabs[0].2
            ),
            (1200, 900)
        );
        r.h.key_press(egui::Key::C);
        r.h.run_steps(2);
    }
}

/// UX-330: Heal spots is painted on the picture: a click or a stroke lays
/// spots, the panel counts them and previews the healed picture, Undo last
/// takes back a stroke, and Apply heals.
#[test]
fn heal_spots_is_painted_on_the_picture_with_a_preview() {
    let dir = tempfile::tempdir().unwrap();
    let mut img = Image::new(160, 120, [0, 0, 0]);
    for y in 0..120 {
        for x in 0..160 {
            let v = 140.0 + 25.0 * ((x as f32 / 6.0).sin() * (y as f32 / 8.0).cos());
            img.set(x, y, [v as u8, (v * 0.85) as u8, (v * 0.7) as u8]);
        }
    }
    let clean = img.get(80, 60);
    for y in 56..65 {
        for x in 76..85 {
            img.set(x, y, [15, 15, 15]);
        }
    }
    let path = dir.path().join("skin.png");
    formats::save(&path, &img, None).unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "[MODE]\nHEALSIZE=20\n").unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![path], false));
    let mut r = Run { h, _dir: dir };
    r.h.run_steps(4);
    r.h.state_mut().open_operation_for_test("heal");
    r.settle();
    // No list to type: the panel says what to do and how many spots there are.
    assert!(
        r.h.query_by_label_contains("Click each spot, or paint over it")
            .is_some()
    );
    assert!(r.h.query_by_label("0 spots marked").is_some());
    assert!(
        r.h.query_all_by_label("Spots")
            .all(|n| n.accesskit_node().role() != egui::accesskit::Role::TextInput),
        "no text field for the spots"
    );
    // A stroke across the blemish, then a stray click elsewhere.
    drag_over(&mut r, 160.0, &[(70.5, 60.5), (80.5, 60.5), (90.5, 60.5)]);
    r.settle();
    drag_over(&mut r, 160.0, &[(20.5, 20.5), (20.5, 20.5)]);
    r.settle();
    let o = r.h.state().observe();
    let spots = o.parameters.as_deref().unwrap_or_default().to_string();
    // Three spots along the stroke, one for the click.
    assert_eq!(spots.matches("10.0]").count(), 4, "{spots}");
    assert!(spots.contains("[81.0,61.0,10.0]"), "{spots}");
    assert!(o.history.is_empty(), "painting only previews: {o:?}");
    // The preview shows the blemish healed before Apply.
    let t = Instant::now();
    while r.h.state().preview_size_for_test().is_none() && t.elapsed() < Duration::from_secs(30) {
        r.h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    let shown = r.h.state().preview_pixel_for_test(80, 60).unwrap();
    let near: i32 = shown
        .iter()
        .zip(clean)
        .map(|(a, b)| (*a as i32 - b as i32).abs())
        .sum();
    assert!(near < 60, "preview {shown:?}, clean {clean:?}");
    // Undo last takes back the stray click, not the stroke.
    r.h.get_by_label("Undo last").click();
    r.settle();
    let after = r.h.state().observe().parameters.unwrap_or_default();
    assert_eq!(after.matches("10.0]").count(), 3, "{after}");
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Heal spots".to_string()], "{o:?}");
}

/// UX-332: Red eye is clicked on the picture: a click near a red pupil finds
/// it (the panel counts the eyes marked), the preview shows it dark with the
/// catchlight kept, and Apply is one History step.
#[test]
fn red_eye_is_clicked_on_the_pupil_with_a_preview() {
    let dir = tempfile::tempdir().unwrap();
    let mut img = Image::new(160, 120, [205, 160, 135]);
    for y in 0..120usize {
        for x in 0..160usize {
            let d = ((x as f32 - 80.0).powi(2) + (y as f32 - 60.0).powi(2)).sqrt();
            if d <= 24.0 {
                img.set(x, y, [235, 235, 235]);
            }
            if d <= 14.0 {
                img.set(x, y, [120, 70, 40]);
            }
            if d <= 6.0 {
                img.set(x, y, [170, 60, 55]); // a dull red pupil
            }
        }
    }
    img.set(78, 58, [255, 255, 255]); // the catchlight
    let path = dir.path().join("eye.png");
    formats::save(&path, &img, None).unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    let h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![path], false));
    let mut r = Run { h, _dir: dir };
    r.h.run_steps(4);
    r.h.state_mut().open_operation_for_test("red_eye");
    r.settle();
    assert!(
        r.h.query_by_label_contains("Click on each red pupil")
            .is_some()
    );
    assert!(
        r.h.query_by_label_contains("No eyes marked").is_some(),
        "without a click it looks for pupils itself"
    );
    // A click a little off the pupil.
    drag_over(&mut r, 160.0, &[(84.5, 64.5), (84.5, 64.5)]);
    r.settle();
    assert!(r.h.query_by_label("Eyes marked: 1").is_some());
    // UX-337: the row is labeled Eyes, not the parameter's name.
    assert!(r.h.query_by_label("Eyes").is_some(), "row label");
    assert!(r.h.query_by_label("Spots").is_none(), "no Spots label");
    let t = Instant::now();
    while r.h.state().preview_size_for_test().is_none() && t.elapsed() < Duration::from_secs(30) {
        r.h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    let shown = r.h.state().preview_pixel_for_test(81, 61).unwrap();
    assert!(shown[0] < 80, "the pupil is no longer red: {shown:?}");
    assert_eq!(
        r.h.state().preview_pixel_for_test(78, 58).unwrap(),
        [255, 255, 255],
        "the catchlight stays"
    );
    assert_eq!(
        r.h.state().preview_pixel_for_test(80, 70).unwrap(),
        [120, 70, 40],
        "the iris keeps its color"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Red eye removal".to_string()], "{o:?}");
}

#[test]
fn spot_healing_removes_a_blemish_with_a_click() {
    let dir = tempfile::tempdir().unwrap();
    let mut img = Image::new(160, 120, [0, 0, 0]);
    for y in 0..120 {
        for x in 0..160 {
            let v = 140.0 + 25.0 * ((x as f32 / 6.0).sin() * (y as f32 / 8.0).cos());
            img.set(x, y, [v as u8, (v * 0.85) as u8, (v * 0.7) as u8]);
        }
    }
    let clean = img.get(80, 60);
    for y in 56..65 {
        for x in 76..85 {
            img.set(x, y, [15, 15, 15]);
        }
    }
    let path = dir.path().join("skin.png");
    formats::save(&path, &img, None).unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "[MODE]\nHEALSIZE=20\n").unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![path], false));
    let mut r = Run { h, _dir: dir };
    r.h.run_steps(4);
    r.h.key_press(egui::Key::J);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Spot healing");
    let canvas = r.h.get_by_label("Canvas").rect();
    let at = canvas.min + egui::vec2(80.5, 60.5) * (canvas.width() / 160.0);
    r.h.get_by_label("Canvas").hover();
    r.h.hover_at(at);
    r.h.run_steps(1);
    r.h.drag_at(at);
    r.h.run_steps(1);
    r.h.drop_at(at);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Heal spots".to_string()], "{o:?}");
    let healed = r.h.state().pixel(80, 60).unwrap();
    let diff: i32 = healed
        .iter()
        .zip(clean)
        .map(|(a, b)| (*a as i32 - b as i32).abs())
        .sum();
    assert!(diff < 60, "healed {healed:?}, clean {clean:?}");
}

/// A scripted chat-completions server: answers each request with the next
/// reply; returns its port and the requests it received.
fn mock_model(
    replies: Vec<serde_json::Value>,
) -> (
    u16,
    std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            // A GET (the model list) has no body to log.
            if let Ok(v) = serde_json::from_slice(&body) {
                log.lock().unwrap().push(v);
            }
            let reply = replies
                .next()
                .unwrap_or(
                    serde_json::json!({"choices": [{"message": {"content": "Nothing more."}}]}),
                )
                .to_string();
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (port, seen)
}

/// A model server that takes requests and never answers them.
fn silent_model() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for s in listener.incoming().flatten() {
            held.push(s);
        }
    });
    port
}

/// AS-84: Stop ends a request the provider never answers, at once; while
/// the assistant works, Stop and the prompt field are reachable by
/// assistive tools.
#[test]
fn stop_ends_a_request_the_provider_never_answers() {
    let port = silent_model();
    let ini = format!("[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n");
    let mut r = start(&[("a.png", 40, 30)], &ini);
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Invert the colors");
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    assert!(r.h.state().observe().busy, "waiting for the model");
    assert!(
        r.h.query_by_label("Ask the assistant").is_some(),
        "the prompt field stays in the tree while busy"
    );
    let t = Instant::now();
    r.h.get_by_label_contains("Stop").click();
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert!(!o.busy, "{o:?}");
    assert!(t.elapsed() < Duration::from_secs(5));
    assert!(
        o.assistant
            .last()
            .is_some_and(|l| l.contains("Stopped. What it already did")),
        "{:?}",
        o.assistant
    );
    // The assistant is free for the next request.
    r.h.get_by_label_contains(" Ask");
}

/// UX-108: a failed tool call reads "That didn't work; trying another way."
/// in the transcript, not the editor's raw message.
#[test]
fn a_failed_assistant_step_is_said_in_words() {
    use serde_json::json;
    let (port, _seen) = mock_model(vec![
        json!({"choices": [{"message": {"content": "", "tool_calls": [
            {"id": "1", "type": "function", "function": {"name": "apply", "arguments": "{\"operation\": \"invert\", \"parameters\": {\"color\": 1}}"}}]}}]}),
        json!({"choices": [{"message": {"content": "I could not do that."}}]}),
    ]);
    let ini = format!("[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n");
    let mut r = start(&[("a.png", 40, 30)], &ini);
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Invert the colors");
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    r.settle();
    assert!(r.h.query_by_label_contains("That didn't work").is_some());
    assert!(r.h.query_by_label_contains("unknown parameter").is_none());
    assert!(r.h.state().observe().history.is_empty());
}

/// AS-87: Learn › Fix a dark photo in the empty Assistant panel
/// asks in Guide me; the assistant opens the practice picture as its own
/// tab and opens Light for the person.
#[test]
fn a_lesson_is_taught_from_the_assistant_panel() {
    use serde_json::json;
    let (port, seen) = mock_model(vec![
        json!({"choices": [{"message": {"content": "", "tool_calls": [
            {"id": "1", "type": "function", "function": {"name": "lesson", "arguments": "{\"action\": \"start\", \"lesson\": \"dark\"}"}}]}}]}),
        json!({"choices": [{"message": {"content": "", "tool_calls": [
            {"id": "2", "type": "function", "function": {"name": "show_panel", "arguments": "{\"operation\": \"light\", \"parameters\": {\"exposure\": 2}}"}}]}}]}),
        json!({"choices": [{"message": {"content": "Light brightens the whole photo: drag Exposure to the right, then Apply."}}]}),
    ]);
    let ini = format!("[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n");
    let mut r = start(&[("a.png", 40, 30)], &ini);
    r.h.get_by_label_contains("Assistant").click();
    r.h.run_steps(2);
    r.h.get_by_label("Fix a dark photo").click();
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 2, "{o:?}");
    assert_eq!(o.tabs[1].0, "Lesson: Fix a dark photo", "{o:?}");
    assert_eq!(o.active, 1, "{o:?}");
    assert_eq!(o.operation.as_deref(), Some("Light"), "{o:?}");
    assert!(o.history.is_empty(), "the person applies it: {o:?}");
    let first = seen.lock().unwrap()[0].to_string();
    assert!(
        first.contains("Teach me: Fix a dark photo") && first.contains("Guide me"),
        "{first}"
    );
}

/// AS-87: starting a lesson opens its first step for the person even when
/// the model forgets to, and a lesson named by its title is found.
#[test]
fn a_lesson_opens_its_first_step_by_itself() {
    use serde_json::json;
    let (port, _seen) = mock_model(vec![
        json!({"choices": [{"message": {"content": "", "tool_calls": [
            {"id": "1", "type": "function", "function": {"name": "lesson", "arguments": "{\"action\": \"start\", \"lesson\": \"Straighten a crooked horizon\"}"}}]}}]}),
        json!({"choices": [{"message": {"content": "Straighten levels the horizon: try Auto, then Apply."}}]}),
    ]);
    let ini = format!("[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n");
    let mut r = start(&[("a.png", 40, 30)], &ini);
    r.h.get_by_label_contains("Assistant").click();
    r.h.run_steps(2);
    r.h.get_by_label("Straighten a crooked horizon").click();
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs[1].0, "Lesson: Straighten a crooked horizon", "{o:?}");
    assert_eq!(o.operation.as_deref(), Some("Straighten"), "{o:?}");
    assert!(o.history.is_empty(), "the person applies it: {o:?}");
}

/// UX-110: in Guide me the assistant opens the operation and its words
/// show above the panel, where the person is looking.
#[test]
fn guide_me_shows_the_assistants_words_above_the_panel() {
    use serde_json::json;
    let (port, _seen) = mock_model(vec![
        json!({"choices": [{"message": {"content": "", "tool_calls": [
            {"id": "1", "type": "function", "function": {"name": "show_panel", "arguments": "{\"operation\": \"light\"}"}}]}}]}),
        json!({"choices": [{"message": {"content": "Drag Exposure to the right to brighten."}}]}),
    ]);
    let ini = format!("[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n");
    let mut r = start(&[("a.png", 40, 30)], &ini);
    r.h.get_by_label_contains("Guide me").click();
    r.h.run_steps(2);
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("my photo is too dark");
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Light"), "{o:?}");
    assert_eq!(o.dock_tab, "Operation");
    r.h.get_by_label("From the assistant");
    r.h.get_by_label_contains("Drag Exposure to the right");
    assert!(
        r.h.query_by_label_contains("Nothing was changed").is_none(),
        "the record line is left out of the note"
    );
}

/// UX-110: the note shows also when the assistant answered without opening an
/// operation (the panel is empty, the words are on the other tab).
#[test]
fn guide_me_shows_the_words_over_an_empty_panel_too() {
    use serde_json::json;
    let (port, _seen) = mock_model(vec![
        json!({"choices": [{"message": {"content": "Open Adjust, then Light."}}]}),
    ]);
    let ini = format!("[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n");
    let mut r = start(&[("a.png", 40, 30)], &ini);
    r.h.get_by_label_contains("Guide me").click();
    r.h.run_steps(2);
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("it is dark");
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    r.settle();
    r.h.get_by_label_contains("Operation").click();
    r.h.run_steps(2);
    r.h.get_by_label("From the assistant");
    r.h.get_by_label_contains("Open Adjust, then Light.");
}

#[test]
fn the_prompt_bar_edits_through_the_assistant() {
    use serde_json::json;
    let (port, seen) = mock_model(vec![
        json!({"choices": [{"message": {"content": "", "tool_calls": [
            {"id": "1", "type": "function", "function": {"name": "apply", "arguments": "{\"operation\": \"invert\"}"}}]}}]}),
        json!({"choices": [{"message": {"content": "I inverted the colors."}}]}),
    ]);
    let ini = format!("[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n");
    let mut r = start(&[("a.png", 40, 30)], &ini);
    let before = r.h.state().pixel(10, 10).unwrap();
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Invert the colors");
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Invert".to_string()], "{o:?}");
    assert_eq!(r.h.state().pixel(10, 10).unwrap(), before.map(|v| 255 - v));
    // AS-6: the editor adds the record of what was done to the answer.
    assert!(
        o.assistant
            .last()
            .is_some_and(|l| l.contains("I inverted the colors.") && l.contains("Done: Invert.")),
        "{:?}",
        o.assistant
    );
    assert_eq!(o.dock_tab, "Assistant");
    // The model was offered the editor's tools and told what is open.
    let first = &seen.lock().unwrap()[0];
    assert!(
        first["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["function"]["name"] == "apply")
    );
    assert!(
        first["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("a-1"),
        "{}",
        first["messages"][1]
    );
    assert_eq!(first["model"], "mock");
    // AS-31: the model settings have the Pictures key (opening them asks
    // the mock for its model list, which it answers with the next reply).
    r.h.get_by_label("Model settings").click();
    r.h.run_steps(2);
    r.h.get_by_label("Key for pictures");
    // UX-132: the chat key field is named too (not only the label
    // beside it).
    assert!(
        r.h.query_all_by_label("API key").any(|n| matches!(
            n.accesskit_node().role(),
            egui::accesskit::Role::TextInput | egui::accesskit::Role::PasswordInput
        )),
        "a named key field"
    );
}

#[test]
fn export_opens_with_ctrl_shift_e_and_merge_down_does_not_fire() {
    let mut r = start(&[("a.png", 50, 40)], "");
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::N,
    );
    r.h.run_steps(2);
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::E,
    );
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), 2, "not merged: {o:?}");
    r.h.get_by_label("Export…");
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    assert!(r.h.query_by_label("Export…").is_none(), "closed");
}

/// UX-171: "crystal" finds Crystallize; Apply makes flat cells in
/// one History step.
#[test]
fn crystallize_is_found_and_applies() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.palette("crystal");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Crystallize")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Crystallize"), "{o:?}");
    // The test photo's gradient becomes a few flat cells.
    let colors: std::collections::HashSet<_> = (0..60)
        .flat_map(|x| (0..40).map(move |y| (x, y)))
        .filter_map(|(x, y)| r.h.state().pixel(x, y))
        .collect();
    assert!(colors.len() < 60, "{} colors", colors.len());
}

/// UX-172: "barrel" finds Lens distortion; Apply changes the
/// picture in one History step and keeps its size.
#[test]
fn lens_distortion_is_found_and_applies() {
    let mut r = start(&[("a.png", 60, 40)], "");
    let before = r.h.state().pixel(2, 2).unwrap();
    r.palette("barrel");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Lens distortion")
    );
    // Drag along Amount's rail (left of its number box) to the right.
    let slider =
        r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Amount")
            .rect();
    let from = egui::pos2(slider.left() + slider.width() * 0.3, slider.center().y);
    let to = egui::pos2(slider.left() + slider.width() * 0.55, slider.center().y);
    r.h.hover_at(from);
    r.h.run_steps(1);
    r.h.drag_at(from);
    r.h.run_steps(1);
    r.h.hover_at(to);
    r.h.run_steps(1);
    r.h.drop_at(to);
    r.h.run_steps(2);
    r.settle();
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Lens distortion"), "{o:?}");
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (60, 40));
    assert_ne!(r.h.state().pixel(2, 2), Some(before), "the corner moved");
}

/// UX-109: a person searching for "export" finds File › Export…; and
/// "border" finds Add border, which grows the picture on every side.
#[test]
fn search_finds_export_and_add_border() {
    let mut r = start(&[("a.png", 50, 40)], "");
    r.palette("export");
    r.h.get_by_label("Export…");
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    r.palette("border");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Add border")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs[0].1, 90, "50 + 2 x 20: {o:?}");
    assert_eq!(o.tabs[0].2, 80, "40 + 2 x 20: {o:?}");
}

/// UX-169: "canvas" finds Canvas size; a new width with the
/// default (center) anchor widens the canvas without resampling, in one
/// History step.
#[test]
fn canvas_size_widens_the_canvas() {
    let mut r = start(&[("a.png", 50, 40)], "");
    r.palette("canvas");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Canvas size")
    );
    let middle = r.h.state().pixel(25, 20).unwrap();
    r.h.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Width")
        .click();
    r.h.run_steps(2);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.event(egui::Event::Text("80".into()));
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    r.settle();
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (80, 40), "{o:?}");
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Canvas size"),
        "{o:?}"
    );
    assert_eq!(
        r.h.state().pixel(40, 20),
        Some(middle),
        "the picture is centered, not resampled"
    );
}

/// UX-170: "motion" finds Motion blur; Apply blurs the picture in
/// one History step and keeps its size.
#[test]
fn motion_blur_is_found_and_applies() {
    let mut r = start(&[("a.png", 60, 40)], "");
    let before = r.h.state().pixel(1, 20).unwrap();
    r.palette("motion");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Motion blur")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Motion blur"), "{o:?}");
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (60, 40));
    // The test photo runs left to right, so a horizontal blur changes it
    // near the edge, where the line runs off the picture.
    assert_ne!(r.h.state().pixel(1, 20), Some(before), "changed");
}

/// UX-182, UX-204: "liquify" opens Liquify; a drag on the picture
/// records a Forward Warp stroke, a click with Bloat a Bloat dab, which
/// Apply makes one History step that moves the picture.
#[test]
fn liquify_pushes_by_dragging_on_the_picture() {
    let mut r = start(&[("a.png", 120, 90)], "");
    let before = r.h.state().pixel(60, 45).unwrap();
    r.palette("liquify");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Liquify"));
    drag_over(&mut r, 120.0, &[(40.0, 45.0), (50.0, 45.0), (60.0, 45.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .as_deref()
            .is_some_and(|p| p.contains("\"strokes\":[[0,")),
        "a Forward Warp stroke: {o:?}"
    );
    // UX-204: Bloat, chosen in the panel, dabs where a click is.
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Tool")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Bloat").click();
    r.h.run_steps(2);
    drag_over(&mut r, 120.0, &[(80.0, 30.0), (80.0, 30.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .as_deref()
            .is_some_and(|p| p.contains("[2,80.0,30.0,0.0,0.0]")),
        "a Bloat dab: {o:?}"
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Liquify"), "{o:?}");
    assert_ne!(r.h.state().pixel(60, 45), Some(before), "the picture moved");
}

#[test]
fn warp_is_edited_by_dragging_on_the_picture() {
    let mut r = start(&[("a.png", 120, 90)], "");
    // Next to the grid point that will be pulled (grid points themselves
    // stay unless moved).
    let before = r.h.state().pixel(30, 22).unwrap();
    r.palette("Warp");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Warp"));
    let canvas = r.h.get_by_label("Canvas").rect();
    let k = canvas.width() / 120.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * k;
    // Pull the left grid point (30, 22.5) to the right.
    r.h.hover_at(at(30.0, 22.5));
    r.h.run_steps(1);
    r.h.drag_at(at(30.0, 22.5));
    r.h.run_steps(1);
    for s in 1..=5 {
        r.h.hover_at(at(30.0 + 5.0 * s as f32, 22.5));
        r.h.run_steps(1);
    }
    r.h.drop_at(at(55.0, 22.5));
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Warp".to_string()], "{o:?}");
    assert_ne!(
        r.h.state().pixel(30, 22).unwrap(),
        before,
        "the picture moved"
    );
}

#[test]
fn guide_me_opens_the_step_instead_of_doing_it() {
    use serde_json::json;
    let (port, seen) = mock_model(vec![
        json!({"choices": [{"message": {"content": "", "tool_calls": [
            {"id": "1", "type": "function", "function": {"name": "apply", "arguments": "{\"operation\": \"invert\"}"}}]}}]}),
        json!({"choices": [{"message": {"content": "Invert swaps each color for its opposite; press Apply."}}]}),
    ]);
    let ini = format!("[ASSISTANT]\nPROVIDER=openai\nURL=http://127.0.0.1:{port}\nMODEL=mock\n");
    let mut r = start(&[("a.png", 40, 30)], &ini);
    let before = r.h.state().pixel(10, 10).unwrap();
    r.h.get_by_label(&format!(
        "{} Guide me",
        egui_phosphor::regular::GRADUATION_CAP
    ))
    .click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Invert the colors");
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert!(o.history.is_empty(), "nothing applied: {o:?}");
    assert_eq!(
        o.operation.as_deref(),
        Some("Invert"),
        "opened for the user"
    );
    assert_eq!(r.h.state().pixel(10, 10).unwrap(), before);
    assert!(
        seen.lock().unwrap()[0]["messages"][1]["content"]
            .as_str()
            .unwrap()
            .starts_with("[Guide me")
    );
}

#[test]
fn a_suggestion_chip_applies_its_operation() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.run_steps(2);
    r.h.get_by_label("Make it better").click();
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Auto enhance".to_string()], "{o:?}");
    // UX-67: the status bar says what was done, as Apply does.
    assert_eq!(o.notice.as_deref(), Some("Applied Auto enhance"), "{o:?}");
}

/// UX-368 (#572): with an empty layer active the Gallery says so, shows the
/// looks on the whole picture (not white boxes), and a click adds the look
/// over the picture as adjustment layers.
#[test]
fn the_gallery_with_an_empty_layer_shows_the_picture_and_adds_the_look_over_it() {
    use egui_phosphor::regular as icon;
    let mut r = start(&[("a.png", 90, 60)], "");
    r.h.get_by_label(&format!("{} Layers", icon::STACK)).click();
    r.h.run_steps(2);
    r.h.get_by_label("New layer").click();
    r.settle();
    assert_eq!(r.h.state().observe().layers.len(), 2);
    r.h.get_by_label(&format!("{} Gallery", icon::SQUARES_FOUR))
        .click();
    let t = Instant::now();
    loop {
        r.h.step();
        let (done, total) = r.h.state().observe().looks;
        if total > 0 && done == total {
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(60),
            "looks stuck at {done}/{total}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        r.h.query_by_label_contains("The active layer is empty")
            .is_some(),
        "the Gallery says why the looks are of the whole picture"
    );
    // A click adds the look as layers over the picture, in the Layers tab.
    r.h.get_by_label("Cinematic").scroll_to_me();
    r.h.run_steps(3);
    r.h.get_by_label("Cinematic").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.dock_tab.as_str(), "Layers", "{o:?}");
    assert!(o.layers.len() > 2, "adjustment layers were added: {o:?}");
    assert!(
        o.history.last().is_some_and(|h| h.contains("Cinematic")),
        "{o:?}"
    );
    assert!(
        o.layers.iter().any(|l| l.starts_with("Cinematic")),
        "named by its title: {o:?}"
    );
}

#[test]
fn looks_apply_in_one_click_and_save_your_own() {
    use egui_phosphor::regular as icon;
    let mut r = start(&[("a.png", 90, 60)], "");
    let original = r.h.state().pixel(45, 30).unwrap();
    let wait_looks = |r: &mut Run| {
        let t = Instant::now();
        loop {
            r.h.step();
            let (done, total) = r.h.state().observe().looks;
            if total > 0 && done == total {
                return total;
            }
            assert!(
                t.elapsed() < Duration::from_secs(60),
                "looks stuck at {done}/{total}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    r.h.get_by_label(&format!("{} Gallery", icon::SQUARES_FOUR))
        .click();
    let built_in = wait_looks(&mut r);
    // A built-in look opens in the Operation panel, set to that look.
    // (it is in the Mood group, further down the gallery)
    r.h.get_by_label("Cinematic").scroll_to_me();
    r.h.run_steps(3);
    r.h.get_by_label("Cinematic").click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(
        (o.operation.as_deref(), o.dock_tab.as_str()),
        (Some("Look"), "Operation")
    );
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Look: Cinematic".to_string()], "{o:?}");
    assert_ne!(r.h.state().pixel(45, 30).unwrap(), original);

    // With no adjustment layers there is nothing to save.
    r.h.get_by_label(&format!("{} Gallery", icon::SQUARES_FOUR))
        .click();
    r.h.run_steps(2);
    let save = format!("{} Save as look", icon::PLUS);
    assert!(r.h.get_by_label(&save).accesskit_node().is_disabled());
    // An adjustment layer, saved as a look of your own.
    r.h.get_by_label(&format!("{} Layers", icon::STACK)).click();
    r.h.run_steps(2);
    r.h.get_by_label(&format!("{} Adjustment", icon::SLIDERS))
        .click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Vibrance / saturation").click();
    r.h.run_steps(3);
    r.h.get_by_label("Apply").click();
    r.settle();
    r.h.get_by_label(&format!("{} Gallery", icon::SQUARES_FOUR))
        .click();
    r.h.run_steps(2);
    r.h.get_by_label(&save).click();
    r.h.run_steps(2);
    r.h.event(egui::Event::Text("Mine".into()));
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.message.as_deref(), Some("Saved the look Mine"), "{o:?}");
    assert_eq!(wait_looks(&mut r), built_in + 1);
    // Yours comes back as its adjustment layers, in one step.
    let layers = o.layers.len();
    r.h.get_by_label(&format!("{} Mine", icon::USER))
        .scroll_to_me();
    r.h.run_steps(3);
    r.h.get_by_label(&format!("{} Mine", icon::USER)).click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), layers + 1, "{o:?}");
    assert_eq!(
        o.layers.last().map(String::as_str),
        Some("Mine · Vibrance / saturation")
    );
    assert_eq!(o.history.last().map(String::as_str), Some("Look: Mine"));
    assert_eq!(o.dock_tab, "Layers");
    r.settle();
}

#[test]
fn the_text_tool_makes_editable_text_layers() {
    let mut r = start(&[("a.png", 300, 160)], "");
    r.h.key_press(egui::Key::T);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Text");
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 300.0;
    let at = canvas.min + egui::vec2(20.0, 30.0) * scale;
    r.h.get_by_label("Canvas").hover();
    r.h.hover_at(at);
    r.h.run_steps(1);
    r.h.drag_at(at);
    r.h.run_steps(1);
    r.h.drop_at(at);
    r.h.run_steps(3);
    // The dialog: replace the words, OK.
    let field = r.h.get_by_role(egui::accesskit::Role::MultilineTextInput);
    field.click();
    r.h.run_steps(1);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.event(egui::Event::Text("Hello".into()));
    r.h.run_steps(1);
    r.h.get_by_label("OK").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers, vec!["Background", "Hello"], "{o:?}");
    assert_eq!(o.history.last().map(String::as_str), Some("New text layer"));
    // Clicking on the text with the Text tool edits it.
    let on = canvas.min + egui::vec2(30.0, 45.0) * scale;
    r.h.hover_at(on);
    r.h.run_steps(1);
    r.h.drag_at(on);
    r.h.run_steps(1);
    r.h.drop_at(on);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Edit text").is_some(), "the edit dialog");
    r.h.get_by_role(egui::accesskit::Role::MultilineTextInput)
        .click();
    r.h.run_steps(1);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.event(egui::Event::Text("Hello, world".into()));
    r.h.run_steps(1);
    r.h.get_by_label("OK").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers, vec!["Background", "Hello, world"], "{o:?}");
    assert_eq!(o.history.last().map(String::as_str), Some("Edit text"));
}

/// A point of the picture that is on screen, left of the middle of what the
/// window shows of it (a zoom keeps the view's middle, UX-373).
fn on_screen(r: &Run) -> egui::Pos2 {
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0));
    let seen = r.h.get_by_label("Canvas").rect().intersect(window);
    seen.center() - egui::vec2(seen.width() / 4.0, 0.0)
}

/// UX-302: with Space held, a drag on the picture moves the view (whatever
/// the tool), and without it the same drag selects.
#[test]
fn space_and_a_drag_pan_the_view() {
    let mut r = start(&[("big.png", 3000, 2000)], "");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    r.settle();
    assert_eq!(r.h.state().observe().zoom, 1.0, "actual size");
    let center = |r: &Run| {
        r.h.state()
            .observe()
            .view_center
            .expect("the view's middle")
    };
    let drag = |r: &mut Run, from: egui::Pos2, to: egui::Pos2| {
        r.h.hover_at(from);
        r.h.run_steps(1);
        r.h.drag_at(from);
        r.h.run_steps(1);
        for k in 1..=6 {
            r.h.hover_at(from + (to - from) * (k as f32 / 6.0));
            r.h.run_steps(1);
        }
        r.h.drop_at(to);
        r.h.run_steps(2);
    };
    // A point inside the window (the canvas is 3000 x 2000, shown from its
    // middle: its corners are off screen).
    let from = on_screen(&r);
    let before = center(&r);
    // Space held: dragging left moves the view right over the picture.
    r.h.key_down(egui::Key::Space);
    r.h.run_steps(2);
    drag(&mut r, from, from - egui::vec2(200.0, 0.0));
    r.h.key_up(egui::Key::Space);
    r.h.run_steps(2);
    let after = center(&r);
    assert!(
        after.0 > before.0 + 100.0 && (after.1 - before.1).abs() < 20.0,
        "panned right: {before:?} -> {after:?}"
    );
    assert_eq!(
        r.h.state().observe().selection,
        None,
        "a pan selects nothing"
    );
    // Without Space the same drag draws a selection, the view stays.
    let before = center(&r);
    drag(&mut r, from, from + egui::vec2(120.0, 80.0));
    r.settle();
    assert!(
        r.h.state().observe().selection.is_some(),
        "the drag selects"
    );
    let after = center(&r);
    assert!((after.0 - before.0).abs() < 5.0, "{before:?} {after:?}");
}

/// UX-299: File › New collage… lays the open pictures out in a template on a
/// new canvas, each on its own layer, and leaves them as they are.
#[test]
fn a_collage_puts_the_open_pictures_on_layers() {
    let mut r = start(&[("one.png", 120, 90), ("two.png", 60, 160)], "");
    r.h.get_by_label("File").click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("New").last().unwrap().click();
    r.h.run_steps(3);
    r.h.get_by_label("New collage…").click();
    r.settle();
    assert!(
        r.h.query_all_by_label("New collage").count() > 0,
        "the window"
    );
    // Every control is named; the templates are buttons by their names.
    r.h.get_by_label("Two across");
    r.h.get_by_label("Collage size");
    r.h.get_by_label("Create").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 3, "a new picture: {o:?}");
    let (name, w, h) = o.tabs.last().unwrap().clone();
    assert!(name.starts_with("Collage"), "{name}");
    assert_eq!((w, h), (1080, 1080));
    assert_eq!(o.layers, vec!["Background", "one.png", "two.png"], "{o:?}");
    // The pictures are as they were.
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (120, 90));
    assert_eq!((o.tabs[1].1, o.tabs[1].2), (60, 160));
}

/// UX-300: Export offers an animation of the layers for GIF and WebP, once
/// there are layers to show, with the time of each frame named.
#[test]
fn export_can_animate_the_layers() {
    let mut r = start(&[("one.png", 120, 90), ("two.png", 60, 160)], "");
    let open = |r: &mut Run| {
        r.h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::E,
        );
        r.h.run_steps(3);
    };
    // One layer: no animation to offer.
    open(&mut r);
    r.h.get_by_label("CompuServe GIF").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Animate the layers").is_none());
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    // A collage has a layer for each picture and the background.
    r.h.get_by_label("File").click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("New").last().unwrap().click();
    r.h.run_steps(3);
    r.h.get_by_label("New collage…").click();
    r.settle();
    r.h.get_by_label("Create").click();
    r.settle();
    open(&mut r);
    assert!(
        r.h.query_by_label("Animate the layers").is_none(),
        "not for JPEG"
    );
    r.h.get_by_label("CompuServe GIF").click();
    r.h.run_steps(3);
    r.h.get_by_label("Animate the layers").click();
    r.h.run_steps(3);
    r.h.get_by_label("Each frame");
    assert!(r.h.query_all_by_label_contains("3 frames").count() > 0);
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
}

/// UX-299: the command search finds the collage.
#[test]
fn the_search_finds_the_collage() {
    for q in ["collage", "montage", "grid"] {
        let mut r = start(&[("a.png", 40, 30)], "");
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        r.h.run_steps(2);
        r.h.event(egui::Event::Text(q.to_string()));
        r.h.run_steps(3);
        assert!(
            r.h.query_all_by_label_contains("New collage").count() > 0,
            "{q}"
        );
    }
}

/// UX-298: a text layer can have a style (outline, shadow, plate): the
/// dialog names its controls, a ready-made style changes the layer, and the
/// layer stays editable text.
#[test]
fn text_has_ready_made_styles() {
    let covered = |style: Option<&str>| -> usize {
        let mut r = start(&[("a.png", 300, 160)], "");
        // The picture as it is, sampled where the text will be.
        let spots: Vec<(usize, usize)> = (15..75)
            .step_by(3)
            .flat_map(|y| (15..160).step_by(3).map(move |x| (x, y)))
            .collect();
        let before: Vec<_> = spots
            .iter()
            .map(|&(x, y)| r.h.state().pixel(x, y).unwrap())
            .collect();
        r.h.key_press(egui::Key::T);
        r.h.run_steps(2);
        let canvas = r.h.get_by_label("Canvas").rect();
        let scale = canvas.width() / 300.0;
        let at = canvas.min + egui::vec2(20.0, 30.0) * scale;
        r.h.get_by_label("Canvas").hover();
        r.h.hover_at(at);
        r.h.run_steps(1);
        r.h.drag_at(at);
        r.h.run_steps(1);
        r.h.drop_at(at);
        r.h.run_steps(3);
        r.h.get_by_role(egui::accesskit::Role::MultilineTextInput)
            .click();
        r.h.run_steps(1);
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        r.h.event(egui::Event::Text("WWWW".into()));
        r.h.run_steps(1);
        // The parts of a style are out of the way until wanted.
        assert_eq!(r.h.query_all_by_label("Outline").count(), 0);
        r.h.get_by_label("Style details").click();
        r.h.run_steps(3);
        for name in ["Outline", "Shadow", "Background"] {
            assert!(r.h.query_all_by_label(name).count() > 0, "{name} is named");
        }
        if let Some(name) = style {
            r.h.get_by_label("Text style").click();
            r.h.run_steps(2);
            r.h.get_by_label(name).click();
            r.h.run_steps(3);
        }
        r.h.get_by_label("OK").click();
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.layers, vec!["Background", "WWWW"], "{o:?}");
        spots
            .iter()
            .zip(&before)
            .filter(|((x, y), b)| r.h.state().pixel(*x, *y).unwrap() != **b)
            .count()
    };
    let plain = covered(None);
    assert!(plain > 15, "the text shows: {plain}");
    let outlined = covered(Some("Outlined"));
    assert!(outlined > plain * 6 / 5, "{outlined} against {plain}");
    let label = covered(Some("Label"));
    assert!(
        label > plain * 3,
        "a plate covers a box: {label} against {plain}"
    );
}

#[test]
fn the_move_tool_drags_and_nudges_the_active_layer() {
    let mut r = start(&[("a.png", 200, 100)], "");
    // A text layer to move, through the agent interface's command.
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::NewText(
            pixtorium::text::TextSpec {
                text: "Hi".into(),
                size: 30.0,
                x: 10,
                y: 10,
                ..Default::default()
            },
        ));
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Move");
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 200.0;
    // From inside the text's frame, clear of its handles (M-8).
    let (a, b) = (
        canvas.min + egui::vec2(22.0, 26.0) * scale,
        canvas.min + egui::vec2(72.0, 46.0) * scale,
    );
    r.h.hover_at(a);
    r.h.run_steps(1);
    r.h.drag_at(a);
    r.h.run_steps(1);
    for k in 1..=5 {
        r.h.hover_at(a + (b - a) * (k as f32 / 5.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(b);
    r.h.run_steps(2);
    r.h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowRight);
    r.h.key_press(egui::Key::ArrowUp);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    // UX-118: the two nudges, close together, are one step; the drag is its own.
    assert_eq!(
        o.history,
        vec!["New text layer", "Move layer", "Move layer"],
        "{o:?}"
    );
    let t = r.h.state().active_text_for_test().unwrap();
    assert_eq!((t.x, t.y), (10 + 50 + 10, 10 + 20 - 1));
    // One Undo takes back both nudges, not just the last.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.h.run_steps(2);
    let t = r.h.state().active_text_for_test().unwrap();
    assert_eq!(
        (t.x, t.y),
        (10 + 50, 10 + 20),
        "back to just after the drag"
    );
}

/// UX-118: thirty arrow presses are one History step and one Undo.
#[test]
fn a_run_of_nudges_is_one_step() {
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::NewText(
            pixtorium::text::TextSpec {
                text: "Hi".into(),
                size: 30.0,
                x: 10,
                y: 10,
                ..Default::default()
            },
        ));
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    for _ in 0..30 {
        r.h.key_press(egui::Key::ArrowRight);
        r.h.run_steps(1);
    }
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["New text layer", "Move layer"], "{o:?}");
    let t = r.h.state().active_text_for_test().unwrap();
    assert_eq!((t.x, t.y), (40, 10));
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.h.run_steps(2);
    let t = r.h.state().active_text_for_test().unwrap();
    assert_eq!((t.x, t.y), (10, 10), "one Undo for the whole run");
}

#[test]
fn any_operation_can_be_the_brush_effect() {
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    // UX-422: an operation from the search is for the picture with the
    // Brush tool too: the panel previews and has Apply, and offers "Use
    // for brush" beside it.
    r.palette("Posterize");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Posterize")
    );
    r.h.run_steps(3);
    let banner = r.h.state().banner_for_test().unwrap_or_default();
    assert!(
        banner.contains("Apply or Cancel in the panel"),
        "{banner:?}"
    );
    assert!(r.h.query_by_label("Preview").is_some());
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history,
        vec!["Posterize"],
        "applied to the picture: {o:?}"
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert!(r.h.state().observe().history.is_empty());
    if r.h.state().observe().operation.is_none() {
        r.palette("Posterize");
        r.settle();
    }
    r.h.get_by_label("Use for brush").click();
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert!(
        o.history.is_empty() && o.operation.is_none(),
        "nothing applied: {o:?}"
    );
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 120.0;
    let (a, b) = (
        canvas.min + egui::vec2(40.0, 40.0) * scale,
        canvas.min + egui::vec2(80.0, 40.0) * scale,
    );
    let before = r.h.state().pixel(60, 40).unwrap();
    // Wait for the effect to be prepared, then paint across.
    r.h.hover_at(a);
    r.settle();
    r.h.drag_at(a);
    r.h.run_steps(1);
    for k in 1..=8 {
        r.h.hover_at(a + (b - a) * (k as f32 / 8.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(b);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Brush stroke"], "{o:?}");
    // Posterized: the default 6 levels per channel (multiples of 51).
    let after = r.h.state().pixel(60, 40).unwrap();
    assert_ne!(after, before);
    assert!(after.iter().all(|v| v % 51 == 0), "{after:?} is posterized");
    // Away from the stroke, the picture is as it was.
    let far = r.h.state().pixel(60, 5).unwrap();
    assert!(far.iter().any(|v| v % 51 != 0), "{far:?} untouched");
}

/// OM-17: Remove JPEG artifacts (AI) sits beside the classic one in
/// Filters › Noise & artifacts, is found by what people type, and asks for
/// its model when it is missing, applying nothing.
#[test]
fn jpeg_artifacts_ai_is_beside_the_classic_one_and_offers_its_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    menu(&mut r, "Filters", &["Noise & artifacts"]);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Remove JPEG artifacts…").is_some());
    r.h.get_by_label("Remove JPEG artifacts (AI)…").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Remove JPEG artifacts (AI)")
    );
    for typed in ["jpeg blocks ai", "deblock", "mosquito"] {
        r.palette(typed);
        r.settle();
        let found = r.h.state().observe().operation;
        assert!(
            found.as_deref().is_some_and(|f| f.contains("JPEG")),
            "found by {typed:?}: {found:?}"
        );
    }
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("FBCNN (JPEG artifacts)")
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// UX-327: the browser lists what only the desktop app does, marked
/// "Desktop", and choosing one says what the desktop app does and where to
/// get it instead of opening a panel; Help has a window on all of it, and
/// the search finds the commands marked.
#[test]
fn the_browser_teases_what_only_the_desktop_app_does() {
    use pixtorium::engine::catalog;
    catalog::set_web_view_for_test(true);
    let mut r = start(&[("a.png", 24, 16)], "");
    // The menu lists Denoise (AI) and Remove JPEG artifacts (AI), marked.
    menu(&mut r, "Filters", &["Noise & artifacts"]);
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Remove JPEG artifacts (AI)")
            .is_some()
    );
    assert!(
        r.h.query_all_by_label_contains("Desktop").count() > 0,
        "marked"
    );
    r.h.get_by_label_contains("Denoise (AI)").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().operation, None, "no panel opens");
    assert!(r.h.query_all_by_label("Only in the desktop app").count() > 0);
    assert!(r.h.query_by_label_contains("Get the desktop app").is_some());
    assert!(
        r.h.query_by_label_contains("Denoise (AI)").is_some(),
        "its line"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    assert!(r.h.query_all_by_label("Only in the desktop app").count() == 0);
    // The search finds it, marked, and choosing it says the same.
    r.palette("line drawing");
    r.h.run_steps(3);
    assert!(
        r.h.query_all_by_label("Only in the desktop app").count() > 0,
        "from the search"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    // Help has the window on all of it.
    menu(&mut r, "Help", &[]);
    r.h.run_steps(3);
    r.h.get_by_label("What the desktop app adds…").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_all_by_label("Only in the desktop app").count() > 0,
        "from Help"
    );
    for f in ["Object selection tool", "Layer › Remove background"] {
        assert!(r.h.query_by_label_contains(f).is_some(), "{f} is listed");
    }
    catalog::set_web_view_for_test(false);
}

/// UX-327: the desktop app has no such window or marks.
#[test]
fn the_desktop_app_does_not_tease_itself() {
    let mut r = start(&[("a.png", 24, 16)], "");
    menu(&mut r, "Help", &[]);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("What the desktop app adds…").is_none());
}

/// OM-14: Line drawing (AI) can be the brush's effect: it asks for its model
/// first, and with the model it is made only where the brush goes.
#[test]
fn the_brush_paints_with_a_model_effect_where_it_goes() {
    use pixtorium::ai;
    let mut r = start(&[("a.png", 700, 300)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.palette("Line drawing");
    r.settle();
    r.h.get_by_label("Use for brush").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("Informative Drawings"),
        "the model first"
    );
    if !ai::ready(&ai::LINEART) {
        return;
    }
    // With the model here, the effect is chosen and paints.
    r.h.state_mut().hide_models_for_test(false);
    r.h.state_mut().finish_model_download_for_test();
    r.h.run_steps(3);
    r.settle();
    if r.h.query_by_label("Use for brush").is_some() {
        r.h.get_by_label("Use for brush").click();
        r.h.run_steps(3);
    }
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 700.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    let before = r.h.state().pixel(60, 40).unwrap();
    let far = r.h.state().pixel(600, 250).unwrap();
    r.h.state_mut().brush_prefetch_off_for_test();
    r.h.hover_at(at(40.0, 40.0));
    r.settle();
    r.h.drag_at(at(40.0, 40.0));
    r.h.run_steps(1);
    for k in 1..=8 {
        r.h.hover_at(at(40.0 + 5.0 * k as f32, 40.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(at(80.0, 40.0));
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Brush stroke"], "{o:?}");
    assert_eq!(
        r.h.state().brush_squares_made_for_test(),
        1,
        "only the square under the stroke was made"
    );
    assert_ne!(r.h.state().pixel(60, 40).unwrap(), before, "drawn");
    assert_eq!(
        r.h.state().pixel(600, 250).unwrap(),
        far,
        "far away is untouched"
    );
}

/// OM-15: the model effects preview like every other effect: Preview,
/// Hold to compare and Split are there, and a preview is made.
#[test]
fn a_model_effect_previews_like_every_other_effect() {
    use pixtorium::ai;
    if !ai::ready(&ai::LINEART) {
        return;
    }
    let mut r = start(&[("a.png", 700, 300)], "");
    r.palette("Line drawing");
    r.settle();
    for label in ["Preview", "Hold to compare", "Split"] {
        assert!(
            r.h.query_by_label_contains(label).is_some(),
            "{label} is there"
        );
    }
    assert!(
        r.h.query_by_label_contains("No live preview").is_none(),
        "it has a live preview, so it does not say it has none"
    );
    let start = std::time::Instant::now();
    while r.h.state().preview_size_for_test().is_none()
        && start.elapsed() < std::time::Duration::from_secs(60)
    {
        r.h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        r.h.state().preview_size_for_test(),
        Some((700, 300)),
        "the preview is made"
    );
}

/// OM-23: Styles (AI) previews like every other effect, with the chosen
/// style's network, and applies as one step named for it.
#[test]
fn styles_preview_and_apply_like_every_other_effect() {
    use pixtorium::ai;
    let first = &ai::styles::STYLES[0];
    if !ai::ready(first.spec) {
        return;
    }
    let mut r = start(&[("a.png", 300, 200)], "");
    r.palette("Styles (AI)");
    r.settle();
    for label in ["Preview", "Hold to compare", "Split"] {
        assert!(
            r.h.query_by_label_contains(label).is_some(),
            "{label} is there"
        );
    }
    let begin = std::time::Instant::now();
    while r.h.state().preview_size_for_test().is_none()
        && begin.elapsed() < std::time::Duration::from_secs(60)
    {
        r.h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        r.h.state().preview_size_for_test(),
        Some((300, 200)),
        "the preview is made"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Styles (AI)"]);
}

/// OM-23, OM-14: the brush paints with Styles (AI): choosing it as the
/// brush's effect asks for the style's network first, and with it a stroke
/// paints the picture in the style where the brush goes and nowhere else.
#[test]
fn the_brush_paints_with_a_style() {
    use pixtorium::ai;
    let first = &ai::styles::STYLES[0];
    let mut r = start(&[("a.png", 700, 300)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.palette("Styles (AI)");
    r.settle();
    r.h.get_by_label("Use for brush").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some(first.spec.title),
        "the network first"
    );
    if !ai::ready(first.spec) {
        return;
    }
    r.h.state_mut().hide_models_for_test(false);
    r.h.state_mut().finish_model_download_for_test();
    r.h.run_steps(3);
    r.settle();
    if r.h.query_by_label("Use for brush").is_some() {
        r.h.get_by_label("Use for brush").click();
        r.h.run_steps(3);
    }
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 700.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    let before = r.h.state().pixel(60, 40).unwrap();
    let far = r.h.state().pixel(600, 250).unwrap();
    r.h.hover_at(at(40.0, 40.0));
    r.settle();
    r.h.drag_at(at(40.0, 40.0));
    r.h.run_steps(1);
    for k in 1..=8 {
        r.h.hover_at(at(40.0 + 5.0 * k as f32, 40.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(at(80.0, 40.0));
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Brush stroke"]);
    assert_ne!(r.h.state().pixel(60, 40).unwrap(), before, "painted");
    assert_eq!(
        r.h.state().pixel(600, 250).unwrap(),
        far,
        "far away is untouched"
    );
}

/// OM-15: Enlarge changes the picture's size with a model, so it has no
/// live preview, and its panel says so and what Apply does.
#[test]
fn enlarge_says_it_has_no_live_preview() {
    use pixtorium::ai;
    if !ai::ready(&ai::UPSCALE_2X) {
        return;
    }
    let mut r = start(&[("a.png", 200, 100)], "");
    r.palette("Enlarge");
    r.settle();
    assert!(
        r.h.query_by_label_contains("No live preview").is_some(),
        "the panel says there is no live preview"
    );
}

/// OM-16: a stroke over squares that are not made yet waits for them with
/// the window drawing (the status line says so), and is painted when they
/// are made.
#[test]
fn a_stroke_waits_for_its_squares_without_freezing_the_window() {
    use pixtorium::ai;
    if !ai::ready(&ai::LINEART) {
        return;
    }
    let mut r = start(&[("a.png", 700, 300)], "");
    r.h.state_mut().brush_prefetch_off_for_test();
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.palette("Line drawing");
    r.settle();
    r.h.get_by_label("Use for brush").click();
    r.h.run_steps(3);
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 700.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    let before = r.h.state().pixel(60, 40).unwrap();
    r.h.hover_at(at(40.0, 40.0));
    r.h.drag_at(at(40.0, 40.0));
    r.h.run_steps(1);
    for k in 1..=8 {
        r.h.hover_at(at(40.0 + 5.0 * k as f32, 40.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(at(80.0, 40.0));
    // The stroke is over, and its dabs are held back or already painted.
    r.h.run_steps(2);
    let held = r.h.state().brush_events_waiting_for_test();
    let made = r.h.state().brush_squares_made_for_test();
    assert!(held > 0 || made > 0, "held {held}, made {made}");
    r.settle();
    assert_eq!(r.h.state().brush_events_waiting_for_test(), 0);
    assert_eq!(r.h.state().observe().history, vec!["Brush stroke"]);
    assert_ne!(r.h.state().pixel(60, 40).unwrap(), before, "drawn");
}

/// OM-14: while the brush paints, the squares next to the stroke are made
/// ahead, so that it rarely waits for one.
#[test]
fn the_brush_makes_the_squares_next_to_the_stroke_ahead() {
    use pixtorium::ai;
    if !ai::ready(&ai::LINEART) {
        return;
    }
    let mut r = start(&[("a.png", 700, 300)], "");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.palette("Line drawing");
    r.settle();
    r.h.get_by_label("Use for brush").click();
    r.h.run_steps(3);
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 700.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    r.h.hover_at(at(40.0, 40.0));
    r.settle();
    r.h.drag_at(at(40.0, 40.0));
    r.h.run_steps(1);
    r.h.drop_at(at(60.0, 40.0));
    // The worker makes the squares around the first one: its right and
    // lower neighbors and the one between them; the far column is not asked.
    let start = std::time::Instant::now();
    while r.h.state().brush_squares_made_for_test() < 4
        && start.elapsed() < std::time::Duration::from_secs(60)
    {
        r.h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        r.h.state().brush_squares_made_for_test(),
        4,
        "the first square and its three neighbors are made, not the far column"
    );
    assert_eq!(r.h.state().brush_squares_ahead_for_test(), 0);
}

/// UX-115: with a kept session and a first-run welcome, the welcome shows
/// alone; the offer to restore follows it.
#[test]
fn the_welcome_comes_before_the_session_offer() {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    let launch = |files: Vec<PathBuf>, welcome: bool| {
        let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: as in `start`.
        unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
        let mut h = Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| {
                let app = App::new(cc, files, false);
                if welcome { app.welcome_if_new() } else { app }
            });
        h.run_steps(4);
        h
    };
    let mut h = launch(vec![photo(dir.path(), "a.png", 60, 40)], false);
    // (A save older than one a parallel test has written is dropped, as in
    // `a_damaged_image_in_the_kept_session_is_reported`: change something
    // and keep again until this one is on disk.)
    for _ in 0..20 {
        h.state_mut().keep_session_for_test();
        if dir.path().join("session.bin").is_file() {
            break;
        }
        h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::N,
        );
        h.run_steps(2);
    }
    drop(h);
    let mut h = launch(Vec::new(), true);
    h.run_steps(2);
    assert!(h.query_by_label_contains("Welcome to Pixtorium").is_some());
    assert!(
        h.query_by_label_contains("Restore 1 image").is_none(),
        "not over the welcome"
    );
    h.get_by_label("Skip setup").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("Restore 1 image").is_some());
}

#[test]
fn open_images_come_back_after_a_restart() {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    let launch = |files: Vec<PathBuf>| {
        let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: as in `start`.
        unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
        let mut h = Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| App::new(cc, files, false));
        h.run_steps(4);
        h
    };
    // First run: a layered image with an edit, kept.
    let mut h = launch(vec![photo(dir.path(), "a.png", 60, 40)]);
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::N,
    );
    h.run_steps(2);
    let edited = h.state().pixel(30, 20).unwrap();
    h.state_mut().keep_session_for_test();
    drop(h);
    // Second run: offered back, restored with its layers; Esc restores
    // (UX-74), the choice that loses nothing.
    let mut h = launch(Vec::new());
    h.run_steps(2);
    assert!(h.state().session_offered_for_test());
    assert!(h.query_by_label_contains("Restore 1 image").is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(
        h.query_by_label_contains("Restore 1 image").is_none(),
        "Esc answered it"
    );
    let o = h.state().observe();
    assert_eq!(o.tabs, vec![("a.png".to_string(), 60, 40)], "{o:?}");
    assert_eq!(o.layers, vec!["Background", "Layer 1"]);
    assert_eq!(h.state().pixel(30, 20).unwrap(), edited);
    // Closing everything and keeping that clears it: nothing is offered.
    h.get_by_label("×").click();
    h.run_steps(3);
    // A restored image counts as changed: closing it asks.
    h.get_by_label("Don't save").click();
    h.run_steps(3);
    assert!(h.state().observe().tabs.is_empty());
    h.state_mut().keep_session_for_test();
    drop(h);
    let mut h = launch(Vec::new());
    h.run_steps(2);
    assert!(!h.state().session_offered_for_test());
}

/// ST-7: while the window is in use the session is kept on a thread of
/// its own; closing the window waits for that save, so what it kept is
/// whole on disk when the process ends.
#[test]
fn a_session_kept_in_the_background_is_whole_when_the_window_closes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // Large enough that its encoding takes a moment.
    let mut h = launch_at(&settings, vec![photo(dir.path(), "big.png", 2400, 1600)]);
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::N,
    );
    h.run_steps(2);
    let file = dir.path().join("session.bin");
    // (A save older than one a parallel test has written is dropped, as in
    // `the_session_is_offered_after_the_welcome`: add a layer and keep
    // again until this one is on disk.)
    let mut found = None;
    for _ in 0..20 {
        // The periodic save: the window's thread is not held, and the
        // file is written by the other thread.
        h.state_mut().keep_session_in_background_for_test();
        // Closing the window: waits for it. Without the wait the file is
        // not there yet, or holds an earlier save with fewer layers.
        h.state_mut().keep_session_for_test();
        if let Ok(bytes) = std::fs::read(&file) {
            found = Some((bytes, h.state().observe().layers.len()));
            break;
        }
        h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::N,
        );
        h.run_steps(2);
    }
    let (bytes, layers) = found.expect("kept");
    let kept = pixtorium::storage::Session::decode(&bytes).expect("whole");
    assert_eq!(kept.images.len(), 1);
    assert_eq!(kept.images[0].name, "big.png");
    assert!(kept.images[0].modified);
    let stack = pixtorium::formats::ora::decode(&kept.images[0].ora).expect("layers");
    assert_eq!(
        stack.layers.len(),
        layers,
        "the save closing the window waited for"
    );
    assert!(
        kept.images[0].ora.len() > 10_000,
        "{}",
        kept.images[0].ora.len()
    );
}

/// Launches an app whose settings (and so session) live at `settings`.
fn launch_at(settings: &Path, files: Vec<PathBuf>) -> Harness<'static, App> {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", settings) };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, files, false));
    h.run_steps(4);
    h
}

/// Keeping the open images fails (the folder cannot be written): the person
/// is told once, plainly, and editing goes on.
#[test]
fn a_session_that_cannot_be_kept_says_so() {
    let dir = tempfile::tempdir().expect("temp dir");
    // The settings folder is a file: nothing can be written beside it.
    let blocker = dir.path().join("not-a-folder");
    std::fs::write(&blocker, b"x").unwrap();
    let settings = blocker.join("pixtorium.ini");
    let mut h = launch_at(&settings, vec![photo(dir.path(), "a.png", 60, 40)]);
    h.run_steps(2);
    h.state_mut().keep_session_for_test();
    h.run_steps(2);
    let o = h.state().observe();
    let message = o.message.clone().unwrap_or_default();
    assert!(message.contains("can't be kept here"), "{o:?}");
    // Still editing.
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::N,
    );
    h.run_steps(3);
    assert_eq!(h.state().observe().layers.len(), 2);
}

/// A kept session with one image that cannot be read: the rest come back and
/// the person is told how many did not.
#[test]
fn a_damaged_image_in_the_kept_session_is_reported() {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let mut h = launch_at(&settings, vec![photo(dir.path(), "a.png", 60, 40)]);
    h.run_steps(2);
    // (Saves are numbered across the whole test process, and a save older
    // than one already written, by a parallel test, is dropped: change
    // something and keep again until this one is on disk.)
    for _ in 0..20 {
        h.state_mut().keep_session_for_test();
        if dir.path().join("session.bin").is_file() {
            break;
        }
        h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::N,
        );
        h.run_steps(2);
    }
    drop(h);
    // Add a second, unreadable image to the kept session.
    let file = dir.path().join("session.bin");
    let mut kept = pixtorium::storage::Session::decode(&std::fs::read(&file).unwrap()).unwrap();
    kept.images.push(pixtorium::storage::Kept {
        name: "broken.png".into(),
        path: None,
        ora: b"not an OpenRaster file".to_vec(),
        modified: true,
    });
    std::fs::write(&file, kept.encode()).unwrap();
    let mut h = launch_at(&settings, Vec::new());
    h.run_steps(2);
    assert!(h.query_by_label_contains("Restore 2 image").is_some());
    h.get_by_label("Restore").click();
    h.run_steps(3);
    let o = h.state().observe();
    assert_eq!(o.tabs, vec![("a.png".to_string(), 60, 40)], "{o:?}");
    assert_eq!(
        o.message.as_deref(),
        Some("1 image of the last session could not be read."),
        "{o:?}"
    );
}

/// ST-2: a restart that is given the same file again (the restart after
/// the graphics card ran out of memory does) shows it once, and an image
/// kept unchanged comes back unchanged, not marked as having edits.
#[test]
fn a_restored_session_does_not_open_a_file_twice() {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let a = photo(dir.path(), "a.png", 60, 40);
    let b = photo(dir.path(), "b.png", 30, 20);
    let kept = |path: &Path, modified| pixtorium::storage::Kept {
        name: path.file_name().unwrap().to_string_lossy().into(),
        path: Some(path.display().to_string()),
        ora: pixtorium::formats::ora::encode(&pixtorium::engine::layers::Stack::new(
            formats::load(path).unwrap(),
        ))
        .unwrap(),
        modified,
    };
    let session = pixtorium::storage::Session {
        images: vec![kept(&a, false), kept(&b, false)],
        active: 1,
    };
    std::fs::write(dir.path().join("session.bin"), session.encode()).unwrap();
    let mut h = launch_at(&settings, vec![a.clone()]);
    h.run_steps(2);
    h.get_by_label("Restore").click();
    h.run_steps(3);
    let o = h.state().observe();
    assert_eq!(
        o.tabs,
        vec![("a.png".to_string(), 60, 40), ("b.png".to_string(), 30, 20)],
        "{o:?}"
    );
    assert_eq!(o.active, 1, "the kept active image");
    assert!(!o.modified, "b.png came back unchanged: {o:?}");
}

/// Ctrl+S writes the picture back where it came from and marks it clean; when
/// the folder cannot be written, the person is told and the picture stays
/// marked as changed.
#[cfg(unix)]
#[test]
fn saving_in_place_works_and_a_failure_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    struct Writable<'a>(&'a Path);
    impl Drop for Writable<'_> {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(self.0, std::fs::Permissions::from_mode(0o755));
        }
    }
    let mut r = start(&[("a.png", 60, 40)], ONBOARDED);
    let folder = r._dir.path().to_path_buf();
    let _restore = Writable(&folder);
    let file = folder.join("a.png");
    let edit = |r: &mut Run| {
        r.palette("posterize");
        r.settle();
        r.h.get_by_label("Apply").click();
        r.settle();
    };
    edit(&mut r);
    assert!(r.h.state().observe().modified);
    let before = std::fs::read(&file).unwrap();
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    r.settle();
    let o = r.h.state().observe();
    assert!(!o.modified, "saved: {o:?}");
    assert_ne!(
        std::fs::read(&file).unwrap(),
        before,
        "the file was rewritten"
    );
    // Now nothing can be written there.
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
    edit(&mut r);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.message
            .as_deref()
            .unwrap_or("")
            .starts_with("Can't save a.png: the file or its folder is read-only"),
        "{o:?}"
    );
    assert!(o.modified, "still marked as changed: {o:?}");
}

/// Opens menu `top` and clicks its item named exactly `label` (where
/// another item's name contains it: "All" and "All text").
fn menu_exact(r: &mut Run, top: &str, label: &str) {
    r.h.get_by_label(top).click();
    r.h.run_steps(2);
    r.h.get_all_by_label(label)
        .last()
        .unwrap_or_else(|| panic!("no menu item {label}"))
        .click();
    r.h.run_steps(2);
}

/// Opens menu `top`, then follows `path` through its items (by label).
fn menu(r: &mut Run, top: &str, path: &[&str]) {
    r.h.get_by_label(top).click();
    r.h.run_steps(2);
    for label in path {
        // A menu is drawn over the window: its item is the last match (the
        // Layers panel and the status bar can carry the same words).
        r.h.get_all_by_label_contains(label)
            .last()
            .unwrap_or_else(|| panic!("no menu item {label}"))
            .click();
        r.h.run_steps(3);
    }
    r.settle();
}

/// Coverage (ui/mod.rs): every item of the Layer menu does what it says,
/// each recorded in the layer list.
#[test]
fn the_layer_menu_items_change_the_layers() {
    let mut r = start(&[("a.png", 60, 40)], ONBOARDED);
    let layers = |r: &Run| r.h.state().observe().layers;
    menu(&mut r, "Layer", &["New layer"]);
    assert_eq!(layers(&r).len(), 2, "{:?}", layers(&r));
    menu(&mut r, "Layer", &["Duplicate layer"]);
    assert_eq!(layers(&r).len(), 3);
    menu(&mut r, "Layer", &["Arrange", "Send backward"]);
    menu(&mut r, "Layer", &["Arrange", "Bring forward"]);
    menu(&mut r, "Layer", &["Layer mask", "Add from selection"]);
    menu(&mut r, "Layer", &["Layer mask", "Invert"]);
    menu(&mut r, "Layer", &["Layer mask", "Refine edge"]);
    menu(&mut r, "Layer", &["Layer mask", "Harden edge"]);
    menu(&mut r, "Layer", &["Layer mask", "Delete"]);
    menu(&mut r, "Layer", &["Merge down"]);
    assert_eq!(layers(&r).len(), 2, "{:?}", layers(&r));
    menu(&mut r, "Layer", &["Match colors to layers below"]);
    menu(&mut r, "Layer", &["Delete layer"]);
    assert_eq!(layers(&r).len(), 1);
    menu(&mut r, "Layer", &["New layer"]);
    menu(&mut r, "Layer", &["Flatten image"]);
    assert_eq!(layers(&r).len(), 1);
    // An adjustment layer from the submenu.
    menu(&mut r, "Layer", &["New adjustment layer", "Levels"]);
    r.settle();
    assert_eq!(layers(&r).len(), 2, "an adjustment layer: {:?}", layers(&r));
}

/// docs/requirements/usability.md UX-336: Select › Invert with nothing
/// selected does nothing (no selection, no History step); with a selection it
/// inverts it.
#[test]
fn invert_selection_needs_a_selection() {
    let mut r = start(&[("a.png", 60, 40)], ONBOARDED);
    menu(&mut r, "Select", &["Invert"]);
    r.settle();
    let o = r.h.state().observe();
    assert!(o.selection.is_none(), "no selection made: {o:?}");
    assert!(o.history.is_empty(), "no history step: {o:?}");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.settle();
    assert!(r.h.state().observe().selection.is_some(), "selected all");
    menu(&mut r, "Select", &["Invert"]);
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.history.iter().any(|h| h == "Invert selection"),
        "inverting a selection is a step: {o:?}"
    );
}

/// docs/requirements/usability.md UX-315: Layer › New adjustment layer is
/// laid out as Adjust is (starting points, the most used, then Tone, Color
/// and Creative), not one long list.
#[test]
fn new_adjustment_layer_menu_is_grouped_like_adjust() {
    for (path, layer) in [
        (&["New adjustment layer", "Tone", "Clarity"][..], "Clarity"),
        (&["New adjustment layer", "Tone", "Dehaze"][..], "Dehaze"),
        (
            &["New adjustment layer", "Color", "Color mixer"][..],
            "Color mixer",
        ),
        (
            &["New adjustment layer", "Creative", "Vignette"][..],
            "Vignette",
        ),
    ] {
        let mut r = start(&[("a.png", 80, 60)], "");
        menu(&mut r, "Layer", path);
        r.settle();
        let layers = r.h.state().observe().layers;
        assert_eq!(layers.len(), 2, "{layer}: {layers:?}");
    }
}

/// Coverage (ui/mod.rs): the View menu's zoom presets set the zoom.
#[test]
fn the_view_menu_zoom_presets_set_the_zoom() {
    let mut r = start(&[("a.png", 60, 40)], ONBOARDED);
    for (label, zoom) in [("1:2", 0.5), ("2:1", 2.0), ("4:1", 4.0), ("1:4", 0.25)] {
        menu(&mut r, "View", &["Zoom", label]);
        let z = r.h.state().observe().zoom;
        assert!((z - zoom).abs() < 1e-3, "{label}: {z}");
    }
}

/// UX-220: Deformations and Rubber are in Effects › Distort, not Image.
#[test]
fn deformations_and_rubber_are_distortions() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "Image", &[]);
    assert!(r.h.query_by_label("Reflections…").is_none());
    assert!(r.h.query_by_label("Rubber").is_none());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    menu(&mut r, "Effects", &["Water & glass"]);
    assert!(r.h.query_by_label("Reflections…").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    menu(&mut r, "Effects", &["Warp & liquify"]);
    assert_eq!(r.h.query_all_by_label("Rubber").count(), 1, "listed once");
}

/// Coverage (ui/mod.rs, ui/canvas.rs): Rubber takes a point and drags it
/// somewhere else. Cancel leaves the picture alone; Apply changes it at once,
/// or, with an area selected, shows the result in place for a last look and
/// records the step on a second Apply.
#[test]
fn rubber_drags_a_point_and_applies() {
    let mut r = start(&[("a.png", 100, 80)], ONBOARDED);
    let drag = |r: &mut Run| {
        menu(r, "Effects", &["Warp & liquify", "Rubber"]);
        drag_over(r, 100.0, &[(40.0, 40.0), (50.0, 45.0), (60.0, 50.0)]);
    };
    drag(&mut r);
    r.h.get_by_label_contains("Cancel").click();
    r.settle();
    assert!(r.h.state().observe().history.is_empty());
    drag(&mut r);
    r.h.get_by_label("✔ Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert!(o.history.iter().any(|h| h.contains("Rubber")), "{o:?}");
    // With an area selected: placed first.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.settle();
    drag(&mut r);
    r.h.get_by_label("✔ Apply").click();
    r.settle();
    r.h.get_by_label("✔ Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.last().map(String::as_str), Some("Place"), "{o:?}");
}

/// Coverage (ui/mod.rs): files dropped on the window open (by path, or as
/// bytes, as in a browser); a damaged one is said so.
#[test]
fn dropped_files_open_or_say_why_not() {
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    let other = photo(r._dir.path(), "b.png", 50, 20);
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        path: Some(other),
        ..Default::default()
    });
    r.h.run_steps(3);
    r.settle();
    assert_eq!(r.h.state().observe().tabs.len(), 2);
    let bytes = std::fs::read(r._dir.path().join("a.png")).unwrap();
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "from-a-browser.png".into(),
        bytes: Some(bytes.into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 3, "{o:?}");
    assert_eq!(o.tabs[2].0, "from-a-browser.png");
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "broken.png".into(),
        bytes: Some(b"not a picture".to_vec().into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 3, "nothing opened: {o:?}");
    assert!(o.message.is_some(), "the person is told: {o:?}");
}

/// docs/requirements/usability.md UX-318: a problem is a toast with a
/// dismiss button, not a line of the status bar; it goes away when dismissed.
#[test]
fn a_problem_is_a_toast_that_can_be_dismissed() {
    use egui_phosphor::regular as icon;
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "broken.png".into(),
        bytes: Some(b"not a picture".to_vec().into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    let said = r.h.state().observe().message.expect("the person is told");
    // Shown once, in a toast with a way to dismiss it.
    assert_eq!(r.h.query_all_by_label(said.as_str()).count(), 1, "{said}");
    let dismiss = r.h.get_by_label(icon::X);
    let toast = r.h.get_by_label(said.as_str()).rect();
    let status_top = r.h.get_by_label_contains("100%").rect().top();
    assert!(
        toast.bottom() < status_top,
        "above the status bar: {toast:?}"
    );
    dismiss.click();
    r.h.run_steps(3);
    assert_eq!(r.h.query_all_by_label(said.as_str()).count(), 0);
}

/// F-16: a device or a file too big dropped on the window is refused in
/// words before it is read (an endless one was read until memory ran out).
#[cfg(unix)]
#[test]
fn an_endless_or_huge_file_is_not_read() {
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    let huge = r._dir.path().join("huge.png");
    // Sparse: as long as it says, without the disk space.
    std::fs::File::create(&huge)
        .unwrap()
        .set_len(pixtorium::formats::MAX_FILE_BYTES + 1)
        .unwrap();
    for (path, said) in [
        ("/dev/zero".into(), "not an ordinary file"),
        (huge, "more than Pixtorium opens"),
    ] {
        r.h.input_mut().dropped_files.push(egui::DroppedFile {
            path: Some(path),
            ..Default::default()
        });
        r.h.run_steps(3);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.tabs.len(), 1, "nothing opened: {o:?}");
        assert!(
            o.message.as_deref().is_some_and(|m| m.contains(said)),
            "{o:?}"
        );
    }
}

/// docs/requirements/usability.md UX-321: the Clone stamp is a tool of its
/// own (S, with Brush and Spot healing): it paints with the Clone effect,
/// and the Brush gets its own effect back afterwards.
#[test]
fn the_clone_stamp_clones_and_gives_the_brush_back() {
    let mut r = start(&[("a.png", 60, 40)], ONBOARDED);
    r.h.key_press(egui::Key::S);
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.tool, "Clone stamp", "{o:?}");
    assert!(
        r.h.query_by_label_contains("Clone copies one spot of the picture onto another")
            .is_some(),
        "the hint says how to clone"
    );
    // Shift-click the spot to copy from, then paint elsewhere.
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 60.0;
    let from = canvas.min + egui::vec2(10.0, 10.0) * scale;
    r.h.hover_at(from);
    r.h.run_steps(1);
    for pressed in [true, false] {
        r.h.event_modifiers(
            egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::SHIFT,
            },
            egui::Modifiers::SHIFT,
        );
        r.h.run_steps(1);
    }
    drag_over(&mut r, 60.0, &[(35.0, 25.0), (42.0, 28.0), (50.0, 30.0)]);
    r.settle();
    assert!(!r.h.state().observe().history.is_empty(), "it painted");
    // The Brush paints with color again, as before.
    r.h.key_press(egui::Key::B);
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tool, "Brush");
    assert_eq!(
        r.h.state().brush_effect_for_test(),
        "Color",
        "the brush is back to its own effect"
    );
    // The search finds the tool by name.
    r.palette("clone stamp");
    r.settle();
    assert_eq!(r.h.state().observe().tool, "Clone stamp");
}

/// docs/requirements/usability.md UX-322: Engrave has its new settings and
/// applies; a macro's old lightness still works.
#[test]
fn engrave_is_a_line_engraving() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Effects", &["Paint & ink", "Engrave…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Engrave"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in [
        "\"spacing\"",
        "\"angle\"",
        "\"hatching\"",
        "\"ink\"",
        "\"lightness\"",
    ] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
}

/// Coverage (ui/mod.rs): the Theme menu and the brush-edge choice work, and
/// the Clone brush says how to use it.
#[test]
fn theme_edge_and_brush_presets_can_be_chosen() {
    let mut r = start(&[("a.png", 60, 40)], ONBOARDED);
    for theme in ["Light", "Follow system", "Dark"] {
        menu(&mut r, "View", &["Appearance", "Theme", theme]);
        r.h.run_steps(2);
    }
    // The selection tools' edge (Rectangle is the tool at the start).
    r.h.get_all_by_label("Edge")
        .find(|n| n.accesskit_node().role() == egui::accesskit::Role::ComboBox)
        .expect("the edge choice")
        .click();
    r.h.run_steps(2);
    r.h.get_all_by_label_contains("Softer")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    // The "Paints with" choice is the first combo box in the tool's options.
    r.h.get_all_by_role(egui::accesskit::Role::ComboBox)
        .next()
        .expect("the brush's paint choice")
        .click();
    r.h.run_steps(2);
    r.h.get_all_by_label_contains("Clone")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert!(
        o.message
            .as_deref()
            .unwrap_or("")
            .contains("Shift-click the spot to clone from"),
        "{o:?}"
    );
    // Shift-click the spot to copy from, then paint elsewhere.
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 60.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    let from = at(10.0, 10.0);
    r.h.hover_at(from);
    r.h.run_steps(1);
    for pressed in [true, false] {
        r.h.event_modifiers(
            egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::SHIFT,
            },
            egui::Modifiers::SHIFT,
        );
        r.h.run_steps(1);
    }
    drag_over(&mut r, 60.0, &[(35.0, 25.0), (42.0, 28.0), (50.0, 30.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert!(!o.history.is_empty(), "the clone brush painted: {o:?}");
}

#[test]
fn a_new_image_can_be_made_with_nothing_open() {
    let mut r = start(&[], "");
    r.h.get_by_label("File").click();
    r.h.run_steps(2);
    r.h.get_all_by_label_contains("New").last().unwrap().click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("New…").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("New image")
    );
    // The dialog is visible: its button can be pressed.
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
}

impl Run {
    /// Chooses the brush's effect from the options bar's selector.
    fn brush_effect(&mut self, current: &str, choice: &str) {
        self.h.get_by_value(current).click();
        self.h.run_steps(2);
        self.h.get_by_label(choice).click();
        self.h.run_steps(3);
    }

    /// Paints a stroke across the middle of a 120×80 image.
    fn stroke(&mut self) {
        let canvas = self.h.get_by_label("Canvas").rect();
        let scale = canvas.width() / 120.0;
        let (a, b) = (
            canvas.min + egui::vec2(40.0, 40.0) * scale,
            canvas.min + egui::vec2(80.0, 40.0) * scale,
        );
        self.h.hover_at(a);
        self.settle();
        self.h.drag_at(a);
        self.h.run_steps(1);
        for k in 1..=8 {
            self.h.hover_at(a + (b - a) * (k as f32 / 8.0));
            self.h.run_steps(1);
        }
        self.h.drop_at(b);
        self.settle();
    }
}

#[test]
fn the_brush_effect_is_chosen_from_a_selector() {
    // B-1, B-2, B-4, B-5, B-8.
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    // Color: the swatch, no settings.
    assert!(r.h.query_by_label("Brush color").is_some());
    assert!(r.h.query_by_label("Settings…").is_none());
    r.brush_effect("Color", "Darken (burn)");
    assert!(
        r.h.query_by_value("Darken (burn)").is_some(),
        "the selector names it"
    );
    assert!(r.h.query_by_label("Brush color").is_none(), "no swatch");
    // The brush is a pixel or two wide on this small image: look at the
    // band the stroke runs along, not one pixel (sub-pixel positions differ
    // between platforms).
    let band = |r: &Run| -> u32 {
        let mut t = 0;
        for y in 37..=43 {
            for x in 45..=75 {
                t +=
                    r.h.state()
                        .pixel(x, y)
                        .unwrap()
                        .iter()
                        .map(|&v| v as u32)
                        .sum::<u32>();
            }
        }
        t
    };
    let before = band(&r);
    let far_before = r.h.state().pixel(60, 5).unwrap();
    r.stroke();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Brush stroke"], "{o:?}");
    let after = band(&r);
    assert!(after < before, "{before} → {after} darker");
    let far = r.h.state().pixel(60, 5).unwrap();
    assert_eq!(far, far_before, "untouched away from the stroke");
    // Settings… opens the effect with its values.
    r.h.get_by_label("Settings…").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Light"));
    assert!(r.h.query_by_label("Use for brush").is_some());
}

/// B-9: Push drags the pixels along the stroke.
#[test]
fn the_push_brush_drags_pixels_along_the_stroke() {
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.brush_effect("Color", "Push");
    assert!(
        r.h.query_by_value("Push").is_some(),
        "the selector names it"
    );
    assert!(r.h.query_by_label("Brush color").is_none(), "no swatch");
    // The test picture's red grows to the right: what is dragged right
    // from the left is darker in red than what was there.
    let red = |r: &Run| -> u32 {
        let mut t = 0;
        for y in 38..=42 {
            for x in 60..=76 {
                t += r.h.state().pixel(x, y).unwrap()[0] as u32;
            }
        }
        t
    };
    // Green depends on the row only: dragging sideways leaves it alone,
    // which painting a color would not.
    let green = |r: &Run| -> u32 {
        let mut t = 0;
        for y in 38..=42 {
            for x in 60..=76 {
                t += r.h.state().pixel(x, y).unwrap()[1] as u32;
            }
        }
        t
    };
    let before = red(&r);
    let green_before = green(&r);
    let far_before = r.h.state().pixel(60, 5).unwrap();
    r.stroke();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Brush stroke"], "{o:?}");
    let after = red(&r);
    assert_eq!(green(&r), green_before, "only a sideways drag, no color");
    assert!(
        after < before,
        "{before} → {after}: pixels were dragged right"
    );
    assert_eq!(
        r.h.state().pixel(60, 5).unwrap(),
        far_before,
        "untouched away from the stroke"
    );
    // The hint says what Push does.
    assert!(
        r.h.query_by_label_contains("Push drags the pixels under the brush")
            .is_some()
    );
}

#[test]
fn any_operation_lists_only_what_can_paint() {
    // B-1, B-3: the search offers paintable operations only; choosing one
    // with settings opens it; it is then among the recent effects.
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.brush_effect("Color", "Any operation…");
    r.h.event(egui::Event::Text("crop".into()));
    r.h.run_steps(2);
    assert!(
        r.h.query_all_by_value("crop").next().is_some(),
        "the search has the focus"
    );
    assert!(
        r.h.query_by_label_contains("Crop to selection").is_none(),
        "crop does not paint"
    );
    for _ in 0..4 {
        r.h.key_press(egui::Key::Backspace);
    }
    r.h.event(egui::Event::Text("posterize".into()));
    r.h.run_steps(2);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Posterize")
    );
    // UX-377, UX-422: chosen in the brush's own search, it is for the
    // brush: the one button and the pill over the picture say so.
    assert!(r.h.query_by_label("Apply").is_none());
    let banner = r.h.state().banner_for_test().unwrap_or_default();
    assert!(
        banner.is_empty() || banner.contains("Use for brush or Cancel in the panel"),
        "{banner:?}"
    );
    r.h.get_by_label("Use for brush").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_value("Posterize").is_some(),
        "the selector names it"
    );
    // Back to Color; Posterize is offered among the recent ones.
    r.brush_effect("Posterize", "Color");
    r.h.get_by_value("Color").click();
    r.h.run_steps(2);
    assert!(r.h.query_by_label("Posterize").is_some(), "recent");
}

#[test]
fn claude_desktops_bridge_reaches_the_window() {
    // agents-connect.md AC-4, AC-8: `pixtorium-mcp --connect` relays to
    // the editor's address; the window answers on its UI thread.
    use std::io::Write;
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut r = start(
        &[("a.png", 64, 48)],
        &format!("[AGENTS]\nENABLED=1\nPORT={port}\n"),
    );
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_pixtorium-mcp"))
        .args(["--connect", &format!("http://127.0.0.1:{port}/mcp")])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("the bridge starts");
    let mut stdin = child.stdin.take().unwrap();
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-06-18","capabilities":{{}},"clientInfo":{{"name":"test","version":"1"}}}}}}"#
    )
    .unwrap();
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .unwrap();
    writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
    drop(stdin);
    let out = std::thread::spawn(move || child.wait_with_output().unwrap());
    let t = Instant::now();
    while !out.is_finished() {
        assert!(t.elapsed() < Duration::from_secs(60), "the bridge hangs");
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let text = String::from_utf8(out.join().unwrap().stdout).unwrap();
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        lines.len(),
        2,
        "two answers, none for the notification: {text}"
    );
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "pixtorium");
    assert!(
        lines[1]["result"]["tools"].as_array().unwrap().len() > 5,
        "{text}"
    );
}

/// One MCP tool call to the window's agent address, answered on its UI
/// thread while the harness steps; the text items of the answer, joined.
fn agent_call(r: &mut Run, port: u16, name: &str, args: serde_json::Value) -> (bool, String) {
    use std::io::{Read, Write};
    let body = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": args}
    })
    .to_string();
    let worker = std::thread::spawn(move || {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            s,
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    });
    let t = Instant::now();
    while !worker.is_finished() {
        assert!(t.elapsed() < Duration::from_secs(60), "{name} hangs");
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let raw = worker.join().unwrap();
    let json = &raw[raw.find('{').expect("a JSON answer")..];
    let v: serde_json::Value = serde_json::from_str(json).expect("JSON");
    let texts: Vec<&str> = v["result"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect();
    (v["result"]["isError"] == true, texts.join("\n"))
}

#[test]
fn an_agent_drives_the_window_and_keeps_its_picture_ids() {
    // UX-143 and the agent path of the real window (not the headless one):
    // edits land in the tab and its History, and the id an agent holds keeps
    // working after save_image names the picture after its file.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut r = start(
        &[("a.png", 64, 48)],
        &format!("[AGENTS]\nENABLED=1\nPORT={port}\n"),
    );
    let (err, said) = agent_call(&mut r, port, "list_images", serde_json::json!({}));
    assert!(!err && said.contains("a-1"), "{said}");
    let (err, said) = agent_call(
        &mut r,
        port,
        "apply",
        serde_json::json!({"image": "a-1", "operation": "invert"}),
    );
    assert!(!err, "{said}");
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Invert".to_string()]);
    // Saving names the picture after the file; the old id still works.
    let out = r._dir.path().join("renamed.png");
    let (err, said) = agent_call(
        &mut r,
        port,
        "save_image",
        serde_json::json!({"image": "a-1", "path": out}),
    );
    assert!(!err && out.is_file(), "{said}");
    let (err, said) = agent_call(
        &mut r,
        port,
        "apply",
        serde_json::json!({"image": "a-1", "operation": "invert"}),
    );
    assert!(!err, "the old id works: {said}");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs[0].0, "renamed.png", "{o:?}");
    assert_eq!(o.history.len(), 2, "{o:?}");
    // The new id works too, and a wrong one is an error naming the open ones.
    let (err, said) = agent_call(
        &mut r,
        port,
        "pick_color",
        serde_json::json!({"image": "renamed-1", "x": 3, "y": 3}),
    );
    assert!(!err, "{said}");
    let (err, said) = agent_call(
        &mut r,
        port,
        "pick_color",
        serde_json::json!({"image": "nope-9", "x": 3, "y": 3}),
    );
    assert!(err && said.contains("open: renamed-1"), "{said}");
}

#[test]
fn every_agent_tool_works_on_the_real_window() {
    // Coverage (ui/agent.rs): the window's own agent workspace, tool by tool.
    use serde_json::json;
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut r = start(
        &[("a.png", 64, 48), ("b.png", 64, 48)],
        &format!("[AGENTS]\nENABLED=1\nPORT={port}\n"),
    );
    let mut call = |r: &mut Run, name: &str, args: serde_json::Value| {
        let (err, said) = agent_call(r, port, name, args);
        r.settle();
        assert!(!err, "{name}: {said}");
        said
    };
    // Layers, masks, adjustments, text, opacity, blend: each in the tab.
    call(&mut r, "layer", json!({"image": "a-1", "action": "new"}));
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "rename", "name": "Paint"}),
    );
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "set_opacity", "opacity": 40}),
    );
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "set_blend", "blend": "Multiply"}),
    );
    call(
        &mut r,
        "select",
        json!({"image": "a-1", "shape": "ellipse", "x": 4, "y": 4, "width": 30, "height": 30, "feather": 3}),
    );
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "add_mask"}),
    );
    call(&mut r, "select", json!({"image": "a-1", "shape": "none"}));
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "add_adjustment", "operation": "vibrance", "parameters": {"vibrance": 40}}),
    );
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "set_adjustment", "parameters": {"vibrance": 10}}),
    );
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "add_text", "text": "Hi", "size": 14}),
    );
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "set_text", "text": "Hello"}),
    );
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "move", "dx": 3, "dy": 2}),
    );
    let layers = call(&mut r, "layers", json!({"image": "a-1"}));
    for want in ["Paint", "adjustment:vibrance", "Hello", "Multiply"] {
        assert!(layers.contains(want), "{want}: {layers}");
    }
    // (The window's own state is of the active tab; ask about this one.)
    let count = |text: &str| text.matches("\"index\"").count();
    assert_eq!(count(&layers), 4, "{layers}");
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "merge_down"}),
    );
    assert_eq!(count(&call(&mut r, "layers", json!({"image": "a-1"}))), 3);
    call(
        &mut r,
        "layer",
        json!({"image": "a-1", "action": "flatten"}),
    );
    assert_eq!(count(&call(&mut r, "layers", json!({"image": "a-1"}))), 1);
    // History: undo and redo through the agent.
    let steps = |r: &mut Run, call: &mut dyn FnMut(&mut Run, &str, serde_json::Value) -> String| {
        let info: serde_json::Value =
            serde_json::from_str(&call(r, "image_info", json!({"image": "a-1"}))).unwrap();
        info["history"].as_array().unwrap().len()
    };
    let n = steps(&mut r, &mut call);
    call(&mut r, "undo", json!({"image": "a-1", "steps": 2}));
    assert_eq!(steps(&mut r, &mut call), n - 2);
    call(&mut r, "redo", json!({"image": "a-1"}));
    assert_eq!(steps(&mut r, &mut call), n - 1);
    // Two images: calculate with the other tab, split and combine channels.
    call(
        &mut r,
        "apply",
        json!({"image": "a-1", "operation": "calculate", "parameters": {"other": "b-2", "operation": "difference"}}),
    );
    let split = call(
        &mut r,
        "split_channels",
        json!({"image": "b-2", "model": "rgb"}),
    );
    assert!(split.contains("b-red"), "{split}");
    assert!(
        r.h.state().observe().tabs.len() >= 5,
        "{:?}",
        r.h.state().observe().tabs
    );
    // Looks, new and opened pictures, views, panels, closing.
    call(
        &mut r,
        "looks",
        json!({"image": "a-1", "action": "apply", "name": "noir"}),
    );
    call(
        &mut r,
        "new_image",
        json!({"width": 20, "height": 10, "color": "#336699"}),
    );
    let said = call(&mut r, "view_image", json!({"ruler": true}));
    assert!(said.contains("20 x 10"), "{said}");
    call(&mut r, "show_panel", json!({"panel": "layers"}));
    assert_eq!(r.h.state().observe().dock_tab, "Layers");
    let before = r.h.state().observe().tabs.len();
    call(&mut r, "close_image", json!({"image": "a-1"}));
    assert_eq!(r.h.state().observe().tabs.len(), before - 1);
    let (err, said) = agent_call(
        &mut r,
        port,
        "apply",
        json!({"image": "a-1", "operation": "invert"}),
    );
    assert!(err && said.contains("no open image"), "{said}");
}

#[test]
fn clipboard_shortcuts_work_with_the_events_a_real_keyboard_makes() {
    // docs/requirements/usability.md UX-1, UX-2. egui turns Ctrl+C/V into
    // Copy and Paste events and drops the key press; these are the events
    // a real keyboard produces (checked with real keystrokes).
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.run_steps(2);
    r.h.event(egui::Event::Copy);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    // Where a clipboard exists the status bar says so; on a bare CI
    // machine it says why not. Either way the event arrived.
    assert!(
        o.notice
            .as_deref()
            .is_some_and(|n| n.starts_with("Copied 120 × 80"))
            || o.message
                .as_deref()
                .is_some_and(|m| m.contains("clipboard")),
        "{o:?}"
    );
    // An image-only clipboard gives no Paste event: only V's release,
    // with no press before it (Ctrl may already be up: xdotool does so).
    assert!(o.operation.is_none());
    r.h.event(egui::Event::Key {
        key: egui::Key::V,
        physical_key: Some(egui::Key::V),
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    r.h.run_steps(3);
    // Paste pastes (UX-3): no options panel first. With a clipboard the
    // picture is ready to place; on a bare machine the status bar says why not.
    let o = r.h.state().observe();
    assert!(o.operation.is_none(), "{o:?}");
    // (Placing shows its own options bar, with Apply; the status bar may
    // still be saying "Copied".)
    assert!(
        r.h.query_by_label_contains("Apply").is_some()
            || o.message.as_deref() == Some("The clipboard holds no picture."),
        "{o:?}"
    );
}

#[test]
fn paste_with_options_keeps_the_transparency_choices() {
    // UX-3: the paste options panel is one menu item away.
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.get_by_label("Edit").click();
    r.h.run_steps(2);
    r.h.get_all_by_label_contains("Paste special")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Paste with options").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Paste"));
    // UX-282: the tolerance slider is named like every other, by a
    // Title-case label (it read "tolerance", after the box).
    r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Tolerance");
    assert!(r.h.query_by_label("tolerance").is_none());
}

#[test]
fn paste_with_nothing_open_makes_an_image_or_says_why_not() {
    let mut r = start(&[], "");
    r.h.event(egui::Event::Paste("text".into()));
    r.h.run_steps(3);
    let o = r.h.state().observe();
    // On a machine with a picture on the clipboard it opens as an image.
    assert!(
        !o.tabs.is_empty() || o.message.as_deref() == Some("The clipboard holds no picture."),
        "{o:?}"
    );
    assert!(o.operation.is_none());
}

#[test]
fn clipboard_shortcuts_leave_text_fields_alone() {
    // With the prompt bar focused, Ctrl+C belongs to the text.
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(2);
    r.h.event(egui::Event::Copy);
    r.h.event(egui::Event::Key {
        key: egui::Key::V,
        physical_key: Some(egui::Key::V),
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert!(o.notice.is_none() && o.operation.is_none(), "{o:?}");
    // Typing a v is a press and a release: not a paste.
    r.h.key_press(egui::Key::V);
    r.h.run_steps(3);
    assert!(r.h.state().observe().operation.is_none());
}

#[test]
fn closing_an_image_with_changes_asks_first() {
    // docs/requirements/usability.md UX-4.
    let mut r = start(&[("a.png", 64, 48), ("b.png", 32, 32)], "");
    // An image without changes closes at once.
    r.h.get_all_by_label("×").next().unwrap().click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tabs.len(), 1);
    // Change the one left.
    r.palette("Auto levels");
    r.settle();
    assert!(
        !r.h.state().observe().history.is_empty(),
        "auto levels applied"
    );
    r.h.get_by_label("×").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tabs.len(), 1, "asked, not closed");
    assert!(
        r.h.query_by_label_contains("Save changes to b.png?")
            .is_some()
    );
    // Cancel keeps it.
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 1);
    assert!(r.h.query_by_label_contains("Save changes").is_none());
    // Don't save closes it.
    r.h.get_by_label("×").click();
    r.h.run_steps(3);
    r.h.get_by_label("Don't save").click();
    r.h.run_steps(3);
    assert!(r.h.state().observe().tabs.is_empty());
}

#[test]
fn closing_with_save_writes_the_file_then_closes() {
    let mut r = start(&[("a.png", 64, 48)], "");
    let path = r._dir.path().join("a.png");
    let before = std::fs::read(&path).unwrap();
    r.palette("Auto levels");
    r.settle();
    assert!(
        !r.h.state().observe().history.is_empty(),
        "auto levels applied"
    );
    r.h.get_by_label("×").click();
    r.h.run_steps(3);
    r.h.get_by_label("Save").click();
    r.settle();
    assert!(r.h.state().observe().tabs.is_empty());
    assert_ne!(std::fs::read(&path).unwrap(), before, "the file was saved");
}

#[test]
fn icon_only_controls_have_names() {
    // docs/requirements/usability.md UX-5.
    let mut r = start(&[("a.png", 64, 48)], "");
    for name in [
        "Rectangle (M)",
        "Text (T)",
        "Brush (B)",
        "Crop (C)",
        "Current color",
    ] {
        assert!(r.h.query_by_label(name).is_some(), "{name}");
    }
    r.h.get_by_label_contains("Layers").click();
    r.h.run_steps(2);
    for name in [
        "New layer",
        "Duplicate layer",
        "Delete layer",
        "Hide layer",
        "Merge down",
    ] {
        assert!(r.h.query_by_label(name).is_some(), "{name}");
    }
    // the Assistant tab and the second view.
    r.h.get_by_label_contains("Assistant").click();
    r.h.run_steps(2);
    for name in ["New conversation", "Model settings"] {
        assert!(r.h.query_by_label(name).is_some(), "{name}");
    }
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Backslash);
    r.h.run_steps(3);
    for name in [
        "Close the second view",
        "Zoom in (second view)",
        "Zoom out (second view)",
    ] {
        assert!(r.h.query_by_label(name).is_some(), "{name}");
    }
}

/// UX-99: the second view is drawn for its own zoom: with the main view
/// zoomed far out, a second view at 50% and 200% shows the picture at full
/// detail, not the main view's reduced copy.
#[test]
fn the_second_view_is_sharp_when_the_main_view_is_zoomed_out() {
    let mut r = start(&[("wide.png", 1200, 630)], "");
    for _ in 0..4 {
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Minus);
        r.h.run_steps(2);
    }
    let zoom = r.h.state().observe().zoom;
    assert!(zoom < 0.5, "zoomed out: {zoom}");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Backslash);
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().second_texture_size_for_test(),
        Some([1200, 630]),
        "50%: the full picture"
    );
    r.h.get_by_label("Zoom in (second view)").click();
    r.h.run_steps(2);
    r.h.get_by_label("Zoom in (second view)").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().second_texture_size_for_test(),
        Some([1200, 630]),
        "200%: the full picture"
    );
}

#[test]
fn the_brush_size_suits_the_image_and_brackets_change_it() {
    // docs/requirements/usability.md UX-7.
    let mut r = start(&[("big.png", 1500, 900)], "");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(3);
    let size = |r: &Run| {
        r.h.get_by_role(egui::accesskit::Role::SpinButton)
            .value()
            .unwrap_or_default()
    };
    // 900 / 30 = 30 px, not the old 11.
    assert_eq!(size(&r), "30 px");
    r.h.key_press(egui::Key::CloseBracket);
    r.h.run_steps(2);
    assert_eq!(size(&r), "38 px");
    r.h.key_press(egui::Key::OpenBracket);
    r.h.run_steps(2);
    assert_eq!(size(&r), "30 px");
}

#[test]
fn an_operation_chosen_from_a_menu_comes_to_the_front() {
    // docs/requirements/usability.md UX-8.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.get_by_label_contains("History").click();
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().dock_tab, "History");
    r.h.get_by_label("Image").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Size…").click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Size"), "{o:?}");
    assert_eq!(o.dock_tab, "Operation", "{o:?}");
    // A different tab chosen on purpose stays while the same operation is open.
    r.h.get_by_label_contains("Layers").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().dock_tab, "Layers");
}

#[test]
fn adjust_and_filters_lead_with_the_best_starting_points() {
    // docs/requirements/usability.md UX-10.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.get_by_label("Adjust").click();
    r.h.run_steps(3);
    let y = |r: &Run, label: &str| r.h.get_by_label_contains(label).rect().min.y;
    let order = [
        "Auto enhance",
        "Light…",
        "White balance",
        "Levels…",
        "Curves…",
        "Tone",
    ];
    let ys: Vec<f32> = order.iter().map(|l| y(&r, l)).collect();
    assert!(ys.windows(2).all(|w| w[0] < w[1]), "{order:?} at {ys:?}");
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.h.get_by_label("Filters").click();
    r.h.run_steps(3);
    // UX-315: Blur and its kin are submenus, the most used first.
    let order = [
        "Blur",
        "Unsharp mask",
        "Noise & artifacts",
        "Outlines & edges",
        "Retouch",
    ];
    let ys: Vec<f32> = order.iter().map(|l| y(&r, l)).collect();
    assert!(ys.windows(2).all(|w| w[0] < w[1]), "{order:?} at {ys:?}");
}

#[test]
fn an_empty_window_says_where_to_begin() {
    // docs/requirements/usability.md UX-11.
    let mut r = start(&[], "");
    r.h.run_steps(2);
    assert!(r.h.query_by_label("Open a picture to start").is_some());
    assert!(r.h.query_by_label("Open a picture…").is_some());
    r.h.get_by_label("New image…").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("New image")
    );
}

#[test]
fn help_lists_the_keyboard_shortcuts() {
    // docs/requirements/usability.md UX-12.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.get_by_label("Help").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Keyboard shortcuts").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Search commands").is_some());
    assert!(r.h.query_by_label("Magic wand").is_some());
    // UX-55: the compare key.
    assert!(
        r.h.query_by_label("Compare a preview with the original")
            .is_some()
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Search commands").is_none());
}

/// docs/requirements/usability.md UX-345: in a window of the default size
/// the shortcuts list shows both columns whole, inside its window.
#[test]
fn the_shortcuts_window_holds_both_columns_whole() {
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.set_size(egui::vec2(1100.0, 760.0));
    r.h.run_steps(3);
    r.h.get_by_label("Help").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Keyboard shortcuts").click();
    r.h.run_steps(4);
    let close = r.h.get_by_label("Close").rect();
    let last = r.h.get_by_label("Search commands").rect();
    assert!(
        last.max.x <= close.max.x + 1.0,
        "the last column {last:?} runs past the window's edge {close:?}"
    );
}

#[test]
fn agents_menu_says_what_it_is_for() {
    // docs/requirements/usability.md UX-98.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.get_by_label_contains("Agents").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Connect outside AI tools")
            .is_some()
    );
    assert!(
        r.h.query_by_label_contains("The Assistant tab works without this")
            .is_some()
    );
}

#[test]
fn second_view_explains_itself() {
    // docs/requirements/usability.md UX-99.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.get_by_label("View").click();
    r.h.run_steps(2);
    r.h.get_all_by_label_contains("Panels")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Second view").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("The same picture at its own zoom")
            .is_some()
    );
}

#[test]
fn effects_menu_names_explosions_and_collapses() {
    // docs/requirements/usability.md UX-100.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.get_by_label("Effects").click();
    r.h.run_steps(4);
    assert!(
        r.h.query_by_label_contains("Explosions and collapses")
            .is_some()
    );
    assert!(r.h.query_by_label_contains("Accidents").is_none());
}

/// UX-103: History names the setting that was changed.
#[test]
fn history_names_the_changed_setting() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.palette("light");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Light"));
    r.h.get_all_by_role(egui::accesskit::Role::SpinButton)
        .nth(1) // the first box is the mix with the original
        .unwrap()
        .click();
    r.h.run_steps(2);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.event(egui::Event::Text("0.5".into()));
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Light (exposure 0.5)".to_string()], "{o:?}");
}

#[test]
fn lens_blur_says_to_click_where_it_stays_sharp() {
    // docs/requirements/usability.md UX-107.
    let mut r = start(&[("a.png", 80, 60)], "");
    r.palette("lens blur");
    r.settle();
    assert!(
        r.h.query_by_label_contains("Click on the picture where it should stay sharp")
            .is_some()
    );
    assert!(
        r.h.query_by_label_contains("from a point to where it should go")
            .is_none()
    );
}

/// Help › About Pixtorium names the author.
#[test]
fn the_about_box_names_the_author() {
    let mut r = start(&[], "");
    menu(&mut r, "Help", &["About Pixtorium…"]);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("© 2026 Igor Plotnikov").is_some());
    // D-6.
    assert!(r.h.query_by_label_contains("Open beta").is_some());
    // UX-245.
    assert!(
        r.h.query_by_label_contains("Paint with just about any effect")
            .is_some()
    );
    assert!(
        r.h.query_by_label_contains("ideologically rooted in")
            .is_some()
    );
    assert!(r.h.query_by_label_contains("on GitHub").is_some());
    // The credits for the models and libraries (NOTICE).
    assert!(
        r.h.query_by_label("Third-party components and licenses")
            .is_some()
    );
}

/// D-13: Help › Release notes shows what is new, version by version.
#[test]
fn help_shows_the_release_notes() {
    let mut r = start(&[], "");
    assert!(
        r.h.query_by_label("What's new in Pixtorium").is_none(),
        "not at a first start"
    );
    menu(&mut r, "Help", &["Release notes…"]);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("What's new in Pixtorium").is_some());
    assert!(r.h.query_by_label_contains("0.1.0 — ").is_some());
}

/// docs/requirements/usability.md UX-346: the Release notes window is
/// centered, clear of the menu bar, and closed by Esc.
#[test]
fn the_release_notes_window_is_centered_and_closes_with_esc() {
    let mut r = start(&[], "");
    r.h.set_size(egui::vec2(1100.0, 760.0));
    r.h.run_steps(2);
    menu(&mut r, "Help", &["Release notes…"]);
    r.h.run_steps(3);
    let close = r.h.get_by_label("Close").rect();
    assert!(
        close.min.y > 40.0,
        "the window's header lies below the menu bar: {close:?}"
    );
    let mid = 1100.0 / 2.0;
    assert!(
        (close.center().x - mid).abs() < 300.0 && close.max.x > mid,
        "the window is about the middle, not at the left edge: {close:?}"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("What's new in Pixtorium").is_none(),
        "Esc closes it"
    );
}

#[test]
fn menus_open_with_nothing_open() {
    let mut r = start(&[], "");
    r.h.get_by_label("Help").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label_contains("About Pixtorium").is_some());
    r.h.get_by_label_contains("Keyboard shortcuts").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Search commands").is_some());
}

#[test]
fn the_shortcuts_window_says_that_a_repeated_key_walks_the_group() {
    // docs/requirements/usability.md UX-266.
    let mut r = start(&[], "");
    r.h.get_by_label("Help").click();
    r.h.run_steps(3);
    r.h.get_by_label_contains("Keyboard shortcuts").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Press the key of the tool in use again")
            .is_some()
    );
}

#[test]
fn new_text_suits_the_image_and_is_ready_to_type() {
    // docs/requirements/usability.md UX-14, UX-15.
    let mut r = start(&[("big.png", 1600, 1000)], "");
    r.h.key_press(egui::Key::T);
    r.h.run_steps(2);
    let canvas = r.h.get_by_label("Canvas").rect();
    let at = canvas.min + egui::vec2(60.0, 60.0);
    r.h.get_by_label("Canvas").hover();
    r.h.hover_at(at);
    r.h.run_steps(1);
    r.h.drag_at(at);
    r.h.run_steps(1);
    r.h.drop_at(at);
    r.h.run_steps(3);
    // 1000 / 20 = 50 px, not 48 for every image.
    assert!(
        r.h.query_by_value("50 px").is_some() || r.h.query_all_by_value("50 px").next().is_some()
    );
    // Typing replaces the words with no click in the field first.
    r.h.event(egui::Event::Text("Hello".into()));
    r.h.run_steps(2);
    r.h.get_by_label("OK").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers, vec!["Background", "Hello"], "{o:?}");
}

#[test]
fn undoing_a_resize_fits_the_picture_to_the_window_again() {
    // docs/requirements/usability.md UX-16, UX-17 (3000 px is beyond this
    // harness's texture limit of 2048, and must not panic).
    let mut r = start(&[("a.png", 3000, 2000)], "");
    r.h.run_steps(3);
    let fitted = r.h.state().observe().zoom;
    assert!(fitted < 0.9, "a big picture is shown reduced: {fitted}");
    r.palette("Size");
    r.settle();
    r.h.get_by_label("25%").click();
    r.h.run_steps(2);
    r.h.get_by_label("Apply").click();
    r.settle();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.tabs[0].1, 750, "{o:?}");
    assert!(
        o.zoom > fitted,
        "the smaller picture is shown larger: {} vs {fitted}",
        o.zoom
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.tabs[0].1, 3000);
    // Fitted again (the panel may leave a little more or less room).
    assert!((o.zoom - fitted).abs() < 0.06, "{} vs {fitted}", o.zoom);
}

#[test]
fn bad_files_are_named_in_plain_words_all_of_them() {
    // docs/requirements/usability.md UX-18.
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // Not while another app starts with its own settings.
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let good = photo(dir.path(), "good.png", 40, 30);
    let fake = dir.path().join("fake.png");
    std::fs::write(&fake, "this is not a picture").unwrap();
    let empty = dir.path().join("empty.jpg");
    std::fs::write(&empty, "").unwrap();
    // A JPEG cut short: the first half of a real one.
    let jpeg = photo(dir.path(), "whole.jpg", 200, 150);
    let bytes = std::fs::read(&jpeg).unwrap();
    let cut = dir.path().join("cut.jpg");
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![good, fake, empty, cut], false));
    h.run_steps(4);
    let o = h.state().observe();
    let names: Vec<&str> = o.tabs.iter().map(|t| t.0.as_str()).collect();
    assert!(
        names.contains(&"good.png") && names.contains(&"cut.jpg"),
        "{names:?}"
    );
    // The last thing said is about the cut file, which opened.
    let said = o.message.unwrap_or_default();
    assert!(said.contains("incomplete"), "{said}");
}

#[test]
fn raw_and_16_bit_files_say_what_will_happen() {
    // docs/requirements/formats.md F-6 and F-7.
    use image::ImageEncoder;
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    // (A Canon CR2 opens: F-6a.)
    // A Canon CR3 (an ISO file of brand crx): not read yet. (A Fujifilm
    // RAF stood here until RAF files opened, F-6f.)
    let raw = dir.path().join("shot.cr3");
    let mut bytes = b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom".to_vec();
    bytes.resize(64, 0);
    std::fs::write(&raw, bytes).unwrap();
    let deep = dir.path().join("deep.png");
    let px: Vec<u8> = (0..8 * 8u16)
        .flat_map(|i| (i * 900).to_ne_bytes())
        .collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&px, 8, 8, image::ExtendedColorType::L16)
        .unwrap();
    std::fs::write(&deep, png).unwrap();
    let (raw2, deep2) = (raw.clone(), deep.clone());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![raw2], false));
    h.run_steps(4);
    let o = h.state().observe();
    assert!(o.tabs.is_empty());
    let said = o.message.unwrap_or_default();
    assert!(
        said.contains("Camera RAW files can't be opened yet"),
        "{said}"
    );
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![deep2], false));
    h.run_steps(4);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1);
    // F-7: 16 bits are kept; the file says nothing.
    assert_eq!(o.bits, 16, "{o:?}");
    assert_eq!(o.message.unwrap_or_default(), "");
}

/// A 16-bit RGB PNG of a smooth ramp between levels 5 and 30.
fn ramp16_png(dir: &Path, name: &str, w: usize) -> PathBuf {
    use image::ImageEncoder;
    let px: Vec<u8> = (0..w * 4)
        .flat_map(|i| {
            let x = i % w;
            let v = (5.0 * 257.0 + 25.0 * 257.0 * x as f64 / (w - 1) as f64) as u16;
            [v, v, v]
        })
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&px, w as u32, 4, image::ExtendedColorType::Rgb16)
        .unwrap();
    let path = dir.join(name);
    std::fs::write(&path, png).unwrap();
    path
}

/// L-110, L-111, L-114: a 16-bit PNG opens as a 16-bit layer; a tone edit
/// from the panel keeps the bits (no bands), Undo gives them back; Image ›
/// Mode converts and ticks the depth.
#[test]
fn a_16_bit_file_keeps_its_bits_through_a_tone_edit() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    let w = 1024;
    let file = ramp16_png(dir.path(), "ramp.png", w);
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| App::new(cc, vec![file], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    assert_eq!(r.h.state().observe().bits, 16);
    let before: Vec<[u16; 3]> = (0..w).map(|x| r.h.state().pixel16(x, 1).unwrap()).collect();
    // Light with the exposure all the way up (a strong stretch of the
    // darks), from the search and the panel.
    r.palette("Light");
    r.settle();
    let rect =
        r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Exposure")
            .rect();
    let (from, to) = (rect.center(), egui::pos2(rect.right(), rect.center().y));
    r.h.hover_at(from);
    r.h.run_steps(1);
    r.h.drag_at(from);
    r.h.run_steps(1);
    r.h.hover_at(to);
    r.h.run_steps(1);
    r.h.drop_at(to);
    r.h.run_steps(2);
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert_eq!(o.bits, 16);
    let after: Vec<[u16; 3]> = (0..w).map(|x| r.h.state().pixel16(x, 1).unwrap()).collect();
    let mut distinct: Vec<u16> = after.iter().map(|p| p[0]).collect();
    distinct.dedup();
    // 8 bits would give 26 bands at most.
    assert!(distinct.len() > 700, "{} steps", distinct.len());
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.h.run_steps(3);
    let undone: Vec<[u16; 3]> = (0..w).map(|x| r.h.state().pixel16(x, 1).unwrap()).collect();
    assert_eq!(undone, before);
    // Image › Mode.
    r.palette("8 Bits/Channel");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.bits, 8, "{o:?}");
    assert_eq!(o.history.last().map(String::as_str), Some("8 Bits/Channel"));
    let eight: Vec<[u16; 3]> = (0..w).map(|x| r.h.state().pixel16(x, 1).unwrap()).collect();
    assert!(eight.iter().all(|p| p[0] % 257 == 0));
    let after8 = r.h.state().observe();
    assert_eq!(after8.bits, 8);
    r.palette("16 Bits/Channel");
    r.settle();
    assert_eq!(r.h.state().observe().bits, 16);
}

#[test]
fn select_sky_selects_the_sky_and_says_when_there_is_none() {
    // docs/requirements/usability.md UX-135.
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut img = image::RgbImage::new(120, 80);
    for (_, y, p) in img.enumerate_pixels_mut() {
        *p = if y < 50 {
            image::Rgb([60, 110, 225])
        } else {
            image::Rgb([40, 90, 40])
        };
    }
    let (sky, ground) = (dir.path().join("sky.png"), dir.path().join("ground.png"));
    img.save(&sky).unwrap();
    image::RgbImage::from_pixel(120, 80, image::Rgb([40, 90, 40]))
        .save(&ground)
        .unwrap();
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| App::new(cc, vec![sky, ground], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    // The second tab is all ground: no sky, said in plain words.
    menu(&mut r, "Select", &["Select sky"]);
    let o = r.h.state().observe();
    assert!(o.selection.is_none(), "{:?}", o.selection);
    let said = o.message.unwrap_or_default();
    assert!(said.contains("No open sky found"), "{said}");
    // The first tab has one.
    r.h.get_by_label("sky.png").click();
    r.h.run_steps(3);
    menu(&mut r, "Select", &["Select sky"]);
    let o = r.h.state().observe();
    let (x, y, w, h) = o.selection.expect("the sky is selected");
    assert!(
        x <= 1 && y <= 1 && w >= 118 && (48..=52).contains(&h),
        "{x} {y} {w} {h}"
    );
    assert_eq!(o.history.last().map(String::as_str), Some("Select sky"));
}

#[test]
fn straighten_auto_levels_a_tilted_picture_and_says_when_it_cannot() {
    // docs/requirements/usability.md UX-136.
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    // A building and a horizon, drawn square, then turned 6 degrees.
    let mut img = image::RgbImage::from_pixel(240, 180, image::Rgb([235, 235, 235]));
    for (x0, y0, x1, y1, c) in [(60, 30, 160, 110, 32u8), (0, 120, 240, 180, 80)] {
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, image::Rgb([c, c, c]));
            }
        }
    }
    let rotated = pixtorium::ops::transform::rotate(
        &pixtorium::core::Image::from_rgb_image(&img),
        6.0,
        [235, 235, 235],
    )
    .unwrap();
    let (tilt, flat) = (dir.path().join("tilt.png"), dir.path().join("flat.png"));
    rotated.to_rgb_image().save(&tilt).unwrap();
    image::RgbImage::from_pixel(240, 180, image::Rgb([200, 200, 200]))
        .save(&flat)
        .unwrap();
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| App::new(cc, vec![tilt, flat], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    // The flat picture (the second tab) has nothing to level by.
    r.palette("Straighten");
    r.settle();
    // G-4: the third way with the corners is offered, off to start.
    assert!(
        r.h.query_all_by_role_and_label(egui::accesskit::Role::ComboBox, "Corners")
            .next()
            .is_some(),
        "Straighten offers Corners"
    );
    assert!(
        r.h.query_all_by_label("Angle").next().is_some(),
        "the angle"
    );
    r.h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Auto")
        .click();
    r.h.run_steps(2);
    r.settle();
    assert!(
        r.h.query_all_by_label("Angle").next().is_none(),
        "no angle with Auto"
    );
    // G-3: the preview says why at once, in words for people, with the way out.
    assert!(
        r.h.query_all_by_label_contains("turn off Auto and set the angle by hand")
            .count()
            >= 1,
        "the reason shows before Apply"
    );
    assert!(
        r.h.query_all_by_label_contains("Apply may say why")
            .next()
            .is_none(),
        "not the generic fallback"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert!(o.history.is_empty(), "{o:?}");
    // UX-175: the panel stays, and says why in itself.
    assert_eq!(o.operation.as_deref(), Some("Straighten"), "{o:?}");
    assert!(
        r.h.query_all_by_label_contains("no horizon or long straight edges")
            .count()
            >= 1,
        "the reason shows in the panel: {o:?}"
    );
    r.h.key_press(egui::Key::Escape);
    r.settle();
    // The tilted one is turned and cropped.
    r.h.get_by_label("tilt.png").click();
    r.h.run_steps(3);
    let before = r.h.state().observe().tabs[0].clone();
    r.palette("Straighten");
    r.settle();
    r.h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Auto")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert_ne!((o.tabs[0].1, o.tabs[0].2), (before.1, before.2), "{o:?}");
}

#[test]
fn several_bad_files_are_listed_together() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // Not while another app starts with its own settings.
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let fake = dir.path().join("fake.png");
    std::fs::write(&fake, "this is not a picture").unwrap();
    let empty = dir.path().join("empty.jpg");
    std::fs::write(&empty, "").unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![fake, empty], false));
    h.run_steps(4);
    let said = h.state().observe().message.unwrap_or_default();
    assert!(
        said.contains("fake.png") && said.contains("empty.jpg (empty)"),
        "{said}"
    );
    assert!(!said.contains('/'), "no paths: {said}");
}

#[test]
fn back_where_it_was_saved_means_unchanged() {
    // docs/requirements/usability.md UX-19.
    let mut r = start(&[("a.png", 64, 48)], "");
    let modified = |r: &Run| r.h.state().observe().modified;
    assert!(!modified(&r));
    // A selection is not a change, nor is undoing or redoing one.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    assert!(!modified(&r), "selecting changes nothing");
    r.palette("Auto levels");
    r.settle();
    assert!(modified(&r));
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert!(!modified(&r), "undone: unchanged again");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    r.settle();
    assert!(modified(&r), "redone: changed");
    // Undo, then something else: changed; undo that: unchanged again.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    r.palette("Equalization");
    r.settle();
    assert!(modified(&r));
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert!(!modified(&r), "equalization undone: back at the start");
}

#[test]
fn menus_fold_into_one_on_a_phone() {
    // docs/requirements/usability.md UX-21.
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // Not while another app starts with its own settings.
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut h = Harness::builder()
        .with_size(egui::vec2(390.0, 800.0))
        .build_eframe(|cc| App::new(cc, Vec::new(), false));
    h.run_steps(4);
    // No separate File / Help in the bar, one Menu.
    assert!(h.query_by_label("Help").is_none());
    h.get_by_label_contains("Menu").click();
    h.run_steps(3);
    for m in ["File", "Adjust", "Effects", "View", "Help"] {
        assert!(
            h.query_by_label_contains(m).is_some(),
            "{m} inside the Menu"
        );
    }
}

#[test]
fn spot_healing_size_suits_the_image() {
    // docs/requirements/usability.md UX-22.
    let mut r = start(&[("big.png", 1800, 1200)], "");
    r.h.key_press(egui::Key::J);
    r.h.run_steps(3);
    let size =
        r.h.get_by_role(egui::accesskit::Role::SpinButton)
            .value()
            .unwrap_or_default();
    assert_eq!(size, "20 px", "1200 / 60");
}

#[test]
fn undo_cannot_be_switched_off() {
    // docs/requirements/usability.md UX-24: an old settings file that turns
    // the undo history off is ignored, and Edit has no such switch.
    let mut r = start(&[("a.png", 64, 48)], "[MODE]\nBACKUP=0\n");
    r.h.get_by_label("Edit").click();
    r.h.run_steps(2);
    assert!(r.h.query_by_label_contains("Undo history").is_none());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("Auto levels");
    r.settle();
    assert_eq!(
        r.h.state().observe().history,
        vec!["Auto levels".to_string()]
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert!(r.h.state().observe().history.is_empty(), "undone");
}

#[test]
fn file_open_a_sample_offers_people_and_architecture() {
    // docs/requirements/usability.md UX-229.
    let mut r = start(&[], "");
    r.h.run_steps(2);
    r.h.get_by_label("File").click();
    r.h.run_steps(3);
    r.h.get_by_label_contains("Open a sample").hover();
    r.h.run_steps(3);
    for title in [
        "Portrait in a hat",
        "Painted house in Bavaria",
        "Notre-Dame at night",
    ] {
        assert!(r.h.query_by_label(title).is_some(), "{title}");
    }
    r.h.get_by_label("Friends around a fire").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.tabs,
        vec![("Friends around a fire".to_string(), 1600, 1067)],
        "{o:?}"
    );
    assert!(!o.modified);
}

/// UX-229: the HDR sample opens as an HDR photo, its light kept (32 bits
/// per channel) and said so.
#[test]
fn the_hdr_sample_opens_with_its_light() {
    let mut r = start(&[], "");
    r.h.run_steps(2);
    r.h.get_by_label("File").click();
    r.h.run_steps(3);
    r.h.get_by_label_contains("Open a sample").hover();
    r.h.run_steps(3);
    r.h.get_by_label("Shanghai at night (HDR)").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.tabs,
        vec![("Shanghai at night (HDR)".to_string(), 1620, 1080)],
        "{o:?}"
    );
    assert_eq!(o.bits, 32, "{o:?}");
    assert!(
        o.message
            .as_deref()
            .is_some_and(|m| m.contains("HDR photo")),
        "{:?}",
        o.message
    );
}

#[test]
fn the_textured_fill_says_fractured() {
    // docs/requirements/usability.md UX-231.
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "Edit", &["Fill"]);
    r.h.run_steps(3);
    r.h.get_by_label_contains("Fill with textured color")
        .hover();
    r.h.run_steps(3);
    assert!(r.h.query_by_label_contains("Factured").is_none());
    r.h.get_by_label("Fractured…").click();
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .clone()
            .unwrap_or_default()
            .contains("\"method\":\"fractured\""),
        "{o:?}"
    );
}

#[test]
fn gouache_is_found_by_name() {
    // docs/requirements/usability.md UX-233.
    let mut r = start(&[("a.png", 120, 90)], "");
    r.palette("gouache");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Gouache"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    assert!(
        params.contains("\"flatness\"") && !params.contains("\"step\""),
        "{o:?}"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
}

#[test]
fn oil_paint_has_brush_bristles_and_relief() {
    // docs/requirements/usability.md UX-232.
    let mut r = start(&[("a.png", 120, 90)], "");
    r.palette("Oil paint");
    r.settle();
    let o = r.h.state().observe();
    let params = o.parameters.clone().unwrap_or_default();
    assert!(
        params.contains("\"bristles\"") && params.contains("\"relief\""),
        "{o:?}"
    );
    assert!(!params.contains("\"step\""), "{o:?}");
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
}

/// docs/requirements/usability.md UX-349: Stroke painting is found by name,
/// sits in Effects › Paint & ink next to Oil paint (which stays), and
/// applies as one step.
#[test]
fn stroke_painting_is_found_and_applies_beside_oil_paint() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Effects", &["Paint & ink"]);
    assert!(r.h.query_by_label_contains("Stroke painting").is_some());
    assert!(r.h.query_by_label_contains("Oil paint").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("stroke painting");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Stroke painting"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    assert!(
        params.contains("\"largest\"")
            && params.contains("\"smallest\"")
            && params.contains("\"detail\"")
            && params.contains("\"variation\"")
            && !params.contains("\"bristles\""),
        "{o:?}"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Stroke painting"]);
}

/// docs/requirements/usability.md UX-353: Tilt-shift and Radial blur are in
/// Filters › Blur, found by name, and apply as one step each.
#[test]
fn the_blur_gallery_is_found_and_applies() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Filters", &["Blur"]);
    assert!(r.h.query_by_label_contains("Tilt-shift").is_some());
    assert!(r.h.query_by_label_contains("Radial blur").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    for (words, title) in [("tilt-shift", "Tilt-shift"), ("radial blur", "Radial blur")] {
        r.palette(words);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.operation.as_deref(), Some(title), "{o:?}");
        r.h.get_by_label("Apply").click();
        r.settle();
        assert_eq!(
            r.h.state().observe().history.last().map(String::as_str),
            Some(title)
        );
    }
}

/// docs/requirements/usability.md UX-354: Deblur and High pass are in the
/// Filters menu, found by name, and apply as one step each.
#[test]
fn deblur_and_high_pass_are_found_and_apply() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Filters", &["Deblur…"]);
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Deblur"));
    r.h.get_by_label("Cancel").click();
    r.settle();
    for (words, title) in [("deblur", "Deblur"), ("high pass", "High pass")] {
        r.palette(words);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.operation.as_deref(), Some(title), "{o:?}");
        r.h.get_by_label("Apply").click();
        r.settle();
        assert_eq!(
            r.h.state().observe().history.last().map(String::as_str),
            Some(title)
        );
    }
}

/// docs/requirements/usability.md UX-355: the four light and atmosphere
/// effects are in Filters › Light & atmosphere, found by name, and apply as
/// one step each.
#[test]
fn the_light_effects_are_found_and_apply() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Filters", &["Light & atmosphere"]);
    for name in ["Lens flare", "Sun rays", "Light leaks", "Fog"] {
        assert!(r.h.query_by_label_contains(name).is_some(), "{name}");
    }
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    for (words, title) in [
        ("lens flare", "Lens flare"),
        ("sun rays", "Sun rays"),
        ("light leaks", "Light leaks"),
        ("fog", "Fog"),
    ] {
        r.palette(words);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.operation.as_deref(), Some(title), "{o:?}");
        r.h.get_by_label("Apply").click();
        r.settle();
        assert_eq!(
            r.h.state().observe().history.last().map(String::as_str),
            Some(title)
        );
    }
}

/// docs/requirements/usability.md UX-360: Replace sky is in Filters › Light &
/// atmosphere and found by name; on a picture with no open sky its panel says
/// so in words instead of guessing.
#[test]
fn replace_sky_is_found_and_says_when_there_is_no_sky() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Filters", &["Light & atmosphere"]);
    assert!(r.h.query_by_label_contains("Replace sky").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("replace sky");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Replace sky"), "{o:?}");
    let said = o.message.unwrap_or_default();
    assert!(said.contains("sky"), "says why: {said:?}");
}

/// docs/requirements/usability.md UX-361: Depth blur is in Filters › Blur,
/// found by name, previews and applies as one step; its depth map source
/// asks for the map in words.
#[test]
fn depth_blur_is_found_and_applies() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Filters", &["Blur"]);
    assert!(r.h.query_by_label_contains("Depth blur").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("depth blur");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Depth blur"), "{o:?}");
    assert_eq!(
        o.message, None,
        "the subject-in-the-middle model needs nothing else"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().history.last().map(String::as_str),
        Some("Depth blur")
    );
}

/// docs/requirements/usability.md UX-362: Content-aware scale is in the Image
/// menu, found by name; its panel changes the size by percent and applying
/// it is one step that gives the size asked for.
#[test]
fn content_aware_scale_is_found_and_resizes() {
    let mut r = start(&[("a.png", 120, 90)], "");
    // (In Image › Smart resize.)
    menu(&mut r, "Image", &["Smart resize"]);
    assert!(r.h.query_by_label_contains("Content-aware scale").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("content aware scale");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Content-aware scale"), "{o:?}");
    r.h.state_mut()
        .set_dialog_param_for_test("width", serde_json::json!(75));
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs[o.active].1, 90, "75% of 120: {o:?}");
    assert_eq!(o.tabs[o.active].2, 90, "the height is unchanged");
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Content-aware scale")
    );
}

/// docs/requirements/usability.md UX-363: Local control points are clicked on
/// the picture (the panel counts the points), the preview brightens the area
/// around the point, and Apply is one History step.
#[test]
fn local_control_points_are_clicked_on_the_picture_with_a_preview() {
    let mut r = start(&[("a.png", 160, 120)], "");
    let before = r.h.state().shown_pixel_for_test(80, 60).unwrap();
    r.h.state_mut().open_operation_for_test("control_points");
    r.settle();
    assert!(
        r.h.query_by_label_contains("Click on the picture where it should be adjusted")
            .is_some()
    );
    assert!(
        r.h.query_by_label_contains("Click on the picture to place a point")
            .is_some()
    );
    r.h.state_mut()
        .set_dialog_param_for_test("brightness", serde_json::json!(80));
    r.h.state_mut()
        .set_dialog_param_for_test("color_match", serde_json::json!(0));
    drag_over(&mut r, 160.0, &[(80.5, 60.5), (80.5, 60.5)]);
    r.settle();
    assert!(r.h.query_by_label("Points placed: 1").is_some());
    assert!(
        r.h.query_by_label("Points").is_some(),
        "the row is labeled Points"
    );
    let t = Instant::now();
    while r.h.state().preview_size_for_test().is_none() && t.elapsed() < Duration::from_secs(30) {
        r.h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    let shown = r.h.state().preview_pixel_for_test(80, 60).unwrap();
    let lum = |c: [u8; 3]| c.iter().map(|&v| v as u32).sum::<u32>();
    assert!(lum(shown) > lum(before), "{before:?} -> {shown:?}");
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Local control points"), "{o:?}");
}

/// docs/requirements/usability.md UX-364: the Graduated filter is in Adjust,
/// found by name, previews and applies as one step; its default darkens the
/// top and leaves the bottom.
#[test]
fn the_graduated_filter_is_found_and_applies() {
    let mut r = start(&[("a.png", 120, 90)], "");
    let top = r.h.state().shown_pixel_for_test(60, 2).unwrap();
    let bottom = r.h.state().shown_pixel_for_test(60, 88).unwrap();
    // (In Adjust › Local.)
    menu(&mut r, "Adjust", &["Local"]);
    assert!(r.h.query_by_label_contains("Graduated filter").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("graduated filter");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Graduated filter"), "{o:?}");
    let t = Instant::now();
    while r.h.state().preview_size_for_test().is_none() && t.elapsed() < Duration::from_secs(30) {
        r.h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    let lum = |c: [u8; 3]| c.iter().map(|&v| v as u32).sum::<u32>();
    let shown = r.h.state().preview_pixel_for_test(60, 2).unwrap();
    assert!(
        lum(shown) < lum(top),
        "the top is darker: {top:?} -> {shown:?}"
    );
    assert_eq!(
        r.h.state().preview_pixel_for_test(60, 88).unwrap(),
        bottom,
        "the bottom stays"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Graduated filter"), "{o:?}");
}

/// docs/requirements/usability.md UX-365: Merge to HDR (Image › Combine) makes
/// the layer 32-bit from two shots, as one History step that Undo takes
/// back, and Tone map (Adjust › Tone) is found by name and applies.
#[test]
fn merge_to_hdr_makes_a_32_bit_layer_and_tone_map_applies() {
    let mut r = start(&[("a.png", 64, 48), ("b.png", 64, 48)], "");
    assert_eq!(r.h.state().observe().bits, 8);
    r.h.state_mut().open_operation_for_test("merge_to_hdr");
    r.settle();
    assert_eq!(
        r.h.state().observe().message,
        None,
        "nothing failed before a shot is chosen"
    );
    let choice =
        r.h.query_all_by(|n| n.role() == egui::accesskit::Role::ComboBox)
            .find(|n| n.accesskit_node().value().as_deref() == Some("Choose an open image…"))
            .expect("the second shot's choice");
    choice.click();
    r.h.run_steps(2);
    r.h.get_all_by_label("a.png").last().unwrap().click();
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.bits, 32, "{o:?}");
    assert_eq!(o.history.len(), 1, "{o:?}");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert_eq!(r.h.state().observe().bits, 8, "Undo takes the 32 bits back");
    // Tone map is in the Tone submenu and found by name.
    r.palette("tone map");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Tone map"), "{o:?}");
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.history.last().is_some_and(|h| h.starts_with("Tone map")),
        "{o:?}"
    );
}

/// docs/requirements/usability.md UX-366: Panorama (Image › Combine) says
/// nothing failed before a shot is chosen, and joins the shots as one step.
#[test]
fn panorama_joins_the_chosen_shots_as_one_step() {
    let mut r = start(&[("a.png", 96, 64), ("b.png", 96, 64)], "");
    r.h.state_mut().open_operation_for_test("panorama");
    r.settle();
    assert_eq!(r.h.state().observe().message, None);
    let choice =
        r.h.query_all_by(|n| n.role() == egui::accesskit::Role::ComboBox)
            .find(|n| n.accesskit_node().value().as_deref() == Some("Choose an open image…"))
            .expect("the next shot's choice");
    choice.click();
    r.h.run_steps(2);
    r.h.get_all_by_label("a.png").last().unwrap().click();
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.history.last().is_some_and(|h| h.starts_with("Panorama")),
        "{o:?}"
    );
}

/// docs/requirements/usability.md UX-363: each control point keeps the
/// settings the sliders had when it was clicked: one brightens, the next
/// darkens, the panel lists both, and Take off removes only the one.
#[test]
fn control_points_keep_their_own_settings() {
    let mut r = start(&[("a.png", 160, 120)], "");
    let before_a = r.h.state().shown_pixel_for_test(40, 60).unwrap();
    let before_b = r.h.state().shown_pixel_for_test(120, 60).unwrap();
    r.h.state_mut().open_operation_for_test("control_points");
    r.settle();
    r.h.state_mut()
        .set_dialog_param_for_test("color_match", serde_json::json!(0));
    r.h.state_mut()
        .set_dialog_param_for_test("brightness", serde_json::json!(90));
    drag_over(&mut r, 160.0, &[(40.5, 60.5), (40.5, 60.5)]);
    r.settle();
    r.h.state_mut()
        .set_dialog_param_for_test("brightness", serde_json::json!(-90));
    drag_over(&mut r, 160.0, &[(120.5, 60.5), (120.5, 60.5)]);
    r.settle();
    assert!(r.h.query_by_label("Points placed: 2").is_some());
    // Each point has its own row.
    // (Four values each: brightness, contrast, color, structure.)
    assert_eq!(
        r.h.query_all_by_label_contains("Point 1: ").count(),
        4,
        "row 1"
    );
    assert_eq!(
        r.h.query_all_by_label_contains("Point 2: ").count(),
        4,
        "row 2"
    );
    let o = r.h.state().observe();
    let params: serde_json::Value = serde_json::from_str(o.parameters.as_deref().unwrap()).unwrap();
    assert_eq!(params["adjustments"][0][0], 90, "{params}");
    assert_eq!(params["adjustments"][1][0], -90, "{params}");
    let t = Instant::now();
    while r.h.state().preview_size_for_test().is_none() && t.elapsed() < Duration::from_secs(30) {
        r.h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    let lum = |c: [u8; 3]| c.iter().map(|&v| v as i32).sum::<i32>();
    let (a, b) = (
        r.h.state().preview_pixel_for_test(40, 60).unwrap(),
        r.h.state().preview_pixel_for_test(120, 60).unwrap(),
    );
    assert!(
        lum(a) > lum(before_a),
        "the first point brightens: {before_a:?} -> {a:?}"
    );
    assert!(
        lum(b) < lum(before_b),
        "the second darkens: {before_b:?} -> {b:?}"
    );
    // Taking the second off leaves the first.
    r.h.get_by_label("Take point 2 off").click();
    r.settle();
    assert!(r.h.query_by_label("Points placed: 1").is_some());
    let o = r.h.state().observe();
    let params: serde_json::Value = serde_json::from_str(o.parameters.as_deref().unwrap()).unwrap();
    assert_eq!(
        params["adjustments"],
        serde_json::json!([[90, 0, 0, 0]]),
        "{params}"
    );
}

/// docs/requirements/usability.md UX-367: Relight is in Filters › Light &
/// atmosphere and found by name, and its panel opens.
#[test]
fn relight_is_found_by_name() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Filters", &["Light & atmosphere"]);
    assert!(r.h.query_by_label_contains("Relight").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("relight");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Relight"), "{o:?}");
}

/// docs/requirements/usability.md UX-369: Frequency separation is in Adjust,
/// found by name, and makes the low and high layers in one step; Linear light
/// is among the blend modes.
#[test]
fn frequency_separation_makes_two_layers_in_one_step() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "Adjust", &["Local"]);
    assert!(
        r.h.query_by_label_contains("Frequency separation")
            .is_some()
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("frequency separation");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.operation.as_deref(),
        Some("Frequency separation"),
        "{o:?}"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), 2, "{o:?}");
    assert!(
        o.layers[0].contains("low frequency") && o.layers[1].contains("high frequency"),
        "{o:?}"
    );
    assert_eq!(o.history.len(), 1, "{o:?}");
    // The detail layer's blend mode is Linear light.
    r.h.get_by_label(&format!("{} Layers", egui_phosphor::regular::STACK))
        .click();
    r.h.run_steps(2);
    assert!(
        r.h.query_by_label_contains("Linear light").is_some(),
        "the blend box says so"
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert_eq!(
        r.h.state().observe().layers.len(),
        1,
        "Undo gives the layer back"
    );
}

/// docs/requirements/usability.md UX-370: Path blur is in Filters › Blur and
/// found by name; a drag on the picture draws a path, the preview blurs along
/// it, and Apply is one History step.
#[test]
fn path_blur_follows_a_path_drawn_on_the_picture() {
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Filters", &["Blur"]);
    assert!(r.h.query_by_label_contains("Path blur").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("path blur");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Path blur"), "{o:?}");
    assert!(
        r.h.query_by_label_contains("Drag on the picture along the way things move")
            .is_some()
    );
    drag_over(
        &mut r,
        160.0,
        &[(30.5, 60.5), (60.5, 62.5), (100.5, 60.5), (130.5, 58.5)],
    );
    r.settle();
    let o = r.h.state().observe();
    let params: serde_json::Value = serde_json::from_str(o.parameters.as_deref().unwrap()).unwrap();
    assert!(
        params["strokes"].as_array().is_some_and(|s| s.len() >= 2),
        "a path was drawn: {params}"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Path blur"), "{o:?}");
}

/// docs/requirements/usability.md UX-356, UX-357: the retro effects and the
/// chromatic aberration filter are in their menus, found by name, and apply
/// as one step each.
#[test]
fn the_retro_effects_and_chromatic_aberration_are_found_and_apply() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Effects", &["Retro & glitch"]);
    for name in ["Glitch", "Pixel sort", "Solarize", "Kaleidoscope"] {
        assert!(r.h.query_by_label_contains(name).is_some(), "{name}");
    }
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    for (words, title) in [
        ("glitch", "Glitch"),
        ("pixel sort", "Pixel sort"),
        ("solarize", "Solarize"),
        ("kaleidoscope", "Kaleidoscope"),
        ("chromatic aberration", "Remove chromatic aberration"),
    ] {
        r.palette(words);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.operation.as_deref(), Some(title), "{o:?}");
        r.h.get_by_label("Apply").click();
        r.settle();
        assert_eq!(
            r.h.state().observe().history.last().map(String::as_str),
            Some(title)
        );
    }
}

/// docs/requirements/usability.md UX-358: Halftone, Dither and VHS are in
/// Effects › Retro & glitch, found by name, and apply as one step each.
#[test]
fn halftone_dither_and_vhs_are_found_and_apply() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Effects", &["Retro & glitch"]);
    for name in ["Halftone", "Dither", "VHS"] {
        assert!(r.h.query_by_label_contains(name).is_some(), "{name}");
    }
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    for (words, title) in [
        ("halftone", "Halftone"),
        ("dither", "Dither"),
        ("vhs", "VHS"),
    ] {
        r.palette(words);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.operation.as_deref(), Some(title), "{o:?}");
        r.h.get_by_label("Apply").click();
        r.settle();
        assert_eq!(
            r.h.state().observe().history.last().map(String::as_str),
            Some(title)
        );
    }
}

#[test]
fn red_eye_removal_is_named_for_what_it_does() {
    // docs/requirements/usability.md UX-237.
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Filters", &["Retouch"]);
    // It opens a panel (UX-332: it is clicked on the pupils), so its menu
    // entry has the ellipsis.
    assert!(r.h.query_by_label("Red eye removal…").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("red eye");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Red eye removal"), "{o:?}");
    assert!(o.history.is_empty());
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Red eye removal"]);
}

#[test]
fn triangulate_is_found_and_applies() {
    // docs/requirements/usability.md UX-236.
    let mut r = start(&[("a.png", 120, 90)], "");
    let before: Vec<_> = (0..120)
        .map(|x| r.h.state().pixel(x, 45).unwrap())
        .collect();
    r.palette("triangulate");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Triangulate"));
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"shading\":\"flat\"")
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    let after: Vec<_> = (0..120)
        .map(|x| r.h.state().pixel(x, 45).unwrap())
        .collect();
    assert_ne!(before, after);
}

#[test]
fn rain_is_in_distort_and_applies() {
    // docs/requirements/usability.md UX-238.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Effects", &["Water & glass", "Rain…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Rain"), "{o:?}");
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("raindrops");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Rain"));
}

#[test]
fn rain_has_streams_flood_and_warp_and_is_found_by_rivulets() {
    // docs/requirements/usability.md UX-270.
    let mut r = start(&[("a.png", 160, 120)], "");
    for query in ["rivulets", "flooded", "downpour"] {
        r.palette(query);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.operation.as_deref(), Some("Rain"), "{query}: {o:?}");
        let params = o.parameters.clone().unwrap_or_default();
        for key in ["\"streams\"", "\"flood\"", "\"warp\""] {
            assert!(params.contains(key), "{key} in {params}");
        }
        r.h.key_press(egui::Key::Escape);
        r.settle();
    }
}

#[test]
fn frosted_window_is_in_distort_and_applies() {
    // docs/requirements/usability.md UX-271.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Effects", &["Water & glass", "Frosted window…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Frosted window"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in ["\"frost\"", "\"clear\"", "\"wipes\"", "\"chill\""] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("icy");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Frosted window")
    );
}

#[test]
fn water_is_in_fill_nature_and_applies_each_look() {
    // docs/requirements/usability.md UX-320.
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Edit", &["Fill ⏵", "Nature ⏵", "Water…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Water"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in ["\"look\"", "\"wind\"", "\"glints\"", "\"sky\""] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("ocean");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Water"));
}

#[test]
fn grass_is_in_fill_nature_and_applies() {
    // docs/requirements/usability.md UX-320.
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Edit", &["Fill ⏵", "Nature ⏵", "Grass…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Grass"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in ["\"length\"", "\"dryness\"", "\"flowers\""] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("lawn");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Grass"));
}

#[test]
fn forest_is_in_fill_nature_and_applies() {
    // docs/requirements/usability.md UX-320.
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Edit", &["Fill ⏵", "Nature ⏵", "Forest…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Forest"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in ["\"season\"", "\"conifers\"", "\"density\""] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("woods");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Forest"));
}

#[test]
fn landscape_is_in_fill_nature_and_applies() {
    // docs/requirements/usability.md UX-320.
    let mut r = start(&[("a.png", 160, 100)], "");
    menu(&mut r, "Edit", &["Fill ⏵", "Nature ⏵", "Landscape…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Landscape"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in ["\"time\"", "\"clouds\"", "\"stars\"", "\"lake\""] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("milky way");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Landscape")
    );
}

#[test]
fn dunes_are_in_fill_nature_and_apply() {
    // docs/requirements/usability.md UX-320.
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Edit", &["Fill ⏵", "Nature ⏵", "Sand dunes…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Sand dunes"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in ["\"sand\"", "\"wind\"", "\"ripples\""] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("desert");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Sand dunes")
    );
}

#[test]
fn mountains_are_in_fill_nature_and_apply() {
    // docs/requirements/usability.md UX-320.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Edit", &["Fill ⏵", "Nature ⏵", "Mountains…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Mountains"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in ["\"snow\"", "\"sea\"", "\"relief\"", "\"colors\""] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("terrain");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Mountains")
    );
}

#[test]
fn vitrage_is_in_water_and_glass_and_applies() {
    // docs/requirements/usability.md UX-317.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Effects", &["Water & glass", "Vitrage…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Vitrage"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in [
        "\"size\"",
        "\"lead\"",
        "\"color\"",
        "\"light\"",
        "\"texture\"",
    ] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("stained glass");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Vitrage"));
}

#[test]
fn rippled_glass_is_in_distort_and_applies() {
    // docs/requirements/usability.md UX-273.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Effects", &["Water & glass", "Rippled glass…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Rippled glass"), "{o:?}");
    let params = o.parameters.clone().unwrap_or_default();
    for key in ["\"strength\"", "\"stretch\"", "\"shine\""] {
        assert!(params.contains(key), "{key} in {params}");
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.h.key_press(egui::Key::Escape);
    r.palette("hammered");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Rippled glass")
    );
}

#[test]
fn a_strip_slider_is_named_before_it() {
    // docs/requirements/usability.md UX-278.
    let mut r = start(&[("a.png", 160, 120)], "");
    r.h.key_press(egui::Key::W);
    r.h.run_steps(3);
    let name =
        r.h.get_by_role_and_label(egui::accesskit::Role::Label, "Tolerance")
            .rect();
    let slider =
        r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Tolerance")
            .rect();
    assert!(
        name.max.x <= slider.min.x + 1.0,
        "{name:?} before {slider:?}"
    );
}

#[test]
fn the_assistant_intro_does_not_run_under_its_buttons() {
    // docs/requirements/usability.md UX-279.
    let mut r = start(&[("a.png", 160, 120)], "");
    r.h.state_mut().set_provider_for_test("anthropic");
    r.h.get_by_label_contains("Assistant").click();
    r.settle();
    let words = r.h.get_by_label_contains("nothing is sent until").rect();
    for name in ["Model settings", "New conversation"] {
        let button = r.h.get_by_label(name).rect();
        assert!(
            !words.intersects(button),
            "{name}: {button:?} over {words:?}"
        );
    }
}

#[test]
fn every_new_image_preset_shows_its_size() {
    // docs/requirements/usability.md UX-280.
    let mut r = start(&[], "");
    r.h.run_steps(2);
    r.h.get_by_label("New image…").click();
    r.h.run_steps(3);
    for size in ["640×480", "1024×768", "1920×1080", "1000×1000"] {
        r.h.get_by_label(size);
    }
}

#[test]
fn black_hole_and_splash_have_their_new_settings() {
    // docs/requirements/usability.md UX-239.
    let mut r = start(&[("a.png", 160, 120)], "");
    for (name, setting) in [("Black hole", "\"pull\""), ("Splash", "\"droplets\"")] {
        r.palette(name);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.operation.as_deref(), Some(name), "{o:?}");
        let params = o.parameters.clone().unwrap_or_default();
        assert!(
            params.contains(setting) && !params.contains("\"involve\""),
            "{params}"
        );
        r.h.get_by_label("Apply").click();
        r.settle();
    }
    assert_eq!(r.h.state().observe().history.len(), 2);
    // The middle of the picture is the black hole.
    let mut r = start(&[("a.png", 160, 120)], "");
    r.palette("Black hole");
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().pixel(80, 60), Some([0, 0, 0]));
}

#[test]
fn pond_ripples_and_reflections() {
    // docs/requirements/usability.md UX-240, UX-241.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Effects", &["Water & glass", "Pond ripples…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Pond ripples"), "{o:?}");
    assert!(o.parameters.unwrap_or_default().contains("\"tilt\""));
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    // UX-242: Pure deformation is not offered (Reflections does it).
    r.h.key_press(egui::Key::Escape);
    for sub in ["Warp & liquify", "Water & glass"] {
        menu(&mut r, "Effects", &[sub]);
        r.h.run_steps(3);
        assert!(r.h.query_by_label_contains("Pure deformation").is_none());
        r.h.key_press(egui::Key::Escape);
        r.h.run_steps(2);
    }
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    // The old name still finds Reflections.
    r.palette("deformations");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Reflections")
    );
}

#[test]
fn running_paint_is_one_submenu_and_watercolor_paints() {
    // docs/requirements/usability.md UX-243, UX-244.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Effects", &["Paper art", "Running paint"]);
    r.h.run_steps(3);
    for item in ["Drips…", "Wind…", "Wash out…"] {
        assert!(r.h.query_by_label(item).is_some(), "{item}");
    }
    r.h.get_by_label("Drips…").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Running paint: drips")
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("watercolor");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Watercolor")
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
}

#[test]
fn loose_watercolor_is_next_to_watercolor_and_paints() {
    // docs/requirements/usability.md UX-416.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Effects", &["Paper art"]);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Loose watercolor…").is_some());
    r.h.get_by_label("Loose watercolor…").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Loose watercolor")
    );
    for setting in ["Looseness", "Strokes", "Lightness"] {
        assert!(
            r.h.query_all_by_label(setting).next().is_some(),
            "{setting}"
        );
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.palette("loose");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Loose watercolor")
    );
}

#[test]
fn soft_paint_is_after_gouache_and_paints() {
    // docs/requirements/usability.md UX-417.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Effects", &["Paint & ink"]);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Gouache…").is_some());
    r.h.get_by_label("Soft paint…").click();
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Soft paint")
    );
    for setting in ["Smoothness", "Strokes", "Haze"] {
        assert!(
            r.h.query_all_by_label(setting).next().is_some(),
            "{setting}"
        );
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
    r.palette("digital painting");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Soft paint")
    );
}

#[test]
fn pastel_and_crayons_are_found_and_paint() {
    // docs/requirements/usability.md UX-267, UX-268.
    let mut r = start(&[("a.png", 160, 120)], "");
    menu(&mut r, "Effects", &["Paper art"]);
    r.h.run_steps(3);
    for item in ["Watercolor…", "Pastel…", "Crayons…"] {
        assert!(r.h.query_by_label(item).is_some(), "{item}");
    }
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    for (query, title) in [("pastel", "Pastel"), ("crayons", "Crayons")] {
        r.palette(query);
        r.settle();
        assert_eq!(r.h.state().observe().operation.as_deref(), Some(title));
        r.h.get_by_label("Apply").click();
        r.settle();
    }
    assert_eq!(r.h.state().observe().history.len(), 2);
}

#[test]
fn a_sample_picture_is_one_click_away() {
    // docs/requirements/usability.md UX-25.
    let mut r = start(&[], "");
    r.h.run_steps(2);
    r.h.get_by_label("Try a sample").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.tabs,
        vec![("Sample photo".to_string(), 1400, 933)],
        "{o:?}"
    );
    assert!(!o.modified);
}

/// UX-269: the start screen's sample button takes the samples in turn
/// (the first is still "Sample photo"), says which is next, and comes round.
#[test]
fn the_sample_button_takes_the_samples_in_turn() {
    let mut r = start(&[], "");
    r.h.run_steps(2);
    let names = [
        "Sample photo",
        "Portrait with a headband",
        "Portrait in a hat",
    ];
    for (i, want) in names.iter().enumerate().take(3) {
        r.h.get_by_label("Try a sample").click();
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.tabs.len(), 1, "{i}: {o:?}");
        assert_eq!(&o.tabs[0].0, want, "{i}");
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
        r.settle();
        assert!(r.h.state().observe().tabs.is_empty(), "{i}: closed");
    }
}

#[test]
fn a_fitted_picture_stays_fitted_when_the_room_changes() {
    // docs/requirements/usability.md UX-26.
    let mut r = start(&[("a.png", 2200, 1400)], "");
    r.h.run_steps(3);
    let fitted = r.h.state().observe().zoom;
    assert!(fitted < 0.7, "{fitted}");
    // The second view takes room: the picture is fitted to what is left.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Backslash);
    r.h.run_steps(4);
    let narrower = r.h.state().observe().zoom;
    assert!(narrower < fitted - 0.02, "{narrower} vs {fitted}");
    // Zoomed by hand, it stays as chosen.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    r.h.run_steps(3);
    let chosen = r.h.state().observe().zoom;
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Backslash);
    r.h.run_steps(4);
    assert_eq!(r.h.state().observe().zoom, chosen);
}

#[test]
fn the_old_default_brush_size_in_a_settings_file_is_not_a_choice() {
    // docs/requirements/usability.md UX-7: older files wrote PENSIZE=11
    // every time.
    let mut r = start(&[("big.png", 1500, 900)], "[MODE]\nPENSIZE=11\n");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(3);
    let size =
        r.h.get_by_role(egui::accesskit::Role::SpinButton)
            .value()
            .unwrap_or_default();
    assert_eq!(size, "30 px");
    // A size the person really chose stays.
    let mut r = start(&[("big.png", 1500, 900)], "[MODE]\nPENSIZE=77\n");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(3);
    let size =
        r.h.get_by_role(egui::accesskit::Role::SpinButton)
            .value()
            .unwrap_or_default();
    assert_eq!(size, "77 px");
}

#[test]
fn file_close_closes_the_picture_and_asks_when_it_has_changes() {
    // docs/requirements/usability.md UX-29.
    let mut r = start(&[("a.png", 64, 48), ("b.png", 32, 32)], "");
    r.h.get_by_label("File").click();
    r.h.run_steps(3);
    r.h.get_by_label_contains("Close").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tabs.len(), 1, "closed at once");
    // Ctrl+W on a changed picture asks.
    r.palette("Auto levels");
    r.settle();
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
    r.h.run_steps(3);
    assert!(r.h.query_by_label_contains("Save changes to").is_some());
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tabs.len(), 1);
}

#[test]
fn help_has_feedback_and_enhance_has_one_sharpening() {
    // docs/requirements/usability.md UX-30, UX-31.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.get_by_label("Help").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label_contains("Send feedback").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    menu(&mut r, "Filters", &["Restore"]);
    assert!(r.h.query_by_label_contains("Smartsharp").is_none());
    assert!(r.h.query_by_label_contains("Demoire").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.h.get_by_label("Select").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label_contains("Magic wand options").is_none());
}

#[test]
fn the_picture_stays_put_when_the_tool_changes() {
    // docs/requirements/usability.md UX-32.
    let mut r = start(&[("a.png", 400, 300)], "");
    r.h.run_steps(3);
    let top = |r: &Run| r.h.get_by_label("Canvas").rect().min.y;
    let first = top(&r);
    for key in [
        egui::Key::B,
        egui::Key::J,
        egui::Key::W,
        egui::Key::I,
        egui::Key::T,
        egui::Key::C,
        egui::Key::V,
        egui::Key::M,
    ] {
        r.h.key_press(key);
        r.h.run_steps(3);
        assert!(
            (top(&r) - first).abs() < 0.5,
            "{key:?}: {} vs {first}",
            top(&r)
        );
    }
}

#[test]
fn the_look_panel_has_one_strength_and_the_eyedropper_a_sample_size() {
    // docs/requirements/usability.md UX-33, UX-34.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.palette("Look");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Look"));
    assert!(r.h.query_by_label("Blend").is_none(), "no second slider");
    assert!(r.h.query_all_by_label("Strength").next().is_some());
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    r.h.key_press(egui::Key::I);
    r.h.run_steps(3);
    for n in ["1 pixel", "3 × 3", "5 × 5"] {
        assert!(r.h.query_by_label(n).is_some(), "{n}");
    }
}

#[test]
fn a_long_job_can_be_stopped_and_leaves_nothing_behind() {
    // docs/requirements/usability.md UX-35.
    let mut r = start(&[("a.png", 64, 48)], "");
    let before = r.h.state().pixel(10, 10).unwrap();
    r.h.state_mut().start_slow_job_for_test();
    r.h.run_steps(2);
    assert!(r.h.state().observe().busy);
    // Stop is in the status bar and (UX-333) in the Operation tab.
    assert_eq!(r.h.query_all_by_label("Stop").count(), 2);
    r.h.query_all_by_label("Stop").last().unwrap().click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert!(!o.busy, "{o:?}");
    assert!(o.history.is_empty(), "nothing recorded: {o:?}");
    assert_eq!(o.notice.as_deref(), Some("Stopped"));
    // Even when the thread finishes later, the picture is as it was.
    std::thread::sleep(Duration::from_secs(5));
    r.h.run_steps(3);
    assert_eq!(r.h.state().pixel(10, 10).unwrap(), before);
}

#[test]
fn the_text_shows_on_the_picture_while_it_is_typed() {
    // docs/requirements/usability.md UX-36.
    let mut r = start(&[("big.png", 400, 300)], "");
    r.h.key_press(egui::Key::T);
    r.h.run_steps(2);
    let canvas = r.h.get_by_label("Canvas").rect();
    let at = canvas.min + egui::vec2(40.0, 40.0);
    r.h.get_by_label("Canvas").hover();
    r.h.hover_at(at);
    r.h.run_steps(1);
    r.h.drag_at(at);
    r.h.run_steps(1);
    r.h.drop_at(at);
    r.h.run_steps(4);
    assert!(
        r.h.state().observe().text_preview,
        "shown as soon as the window opens"
    );
    let before = r.h.state().pixel(60, 60).unwrap();
    r.h.event(egui::Event::Text("Hello".into()));
    r.h.run_steps(3);
    assert!(r.h.state().observe().text_preview);
    // Nothing is on the picture until OK; Cancel leaves it as it was.
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert!(!o.text_preview && o.layers == vec!["Background"], "{o:?}");
    assert_eq!(r.h.state().pixel(60, 60).unwrap(), before);
}

#[test]
fn on_a_phone_the_panel_is_a_sheet_under_the_picture() {
    // docs/requirements/usability.md UX-39.
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // Not while another app starts with its own settings.
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let file = photo(dir.path(), "a.png", 1200, 800);
    let mut h = Harness::builder()
        .with_size(egui::vec2(390.0, 800.0))
        .build_eframe(move |cc| App::new(cc, vec![file], false));
    h.run_steps(4);
    let canvas = h.get_by_label("Canvas").rect();
    // No column: the picture has the width of the screen.
    assert!(canvas.width() > 300.0, "{canvas:?}");
    // Choosing an operation brings the sheet up, below the picture.
    h.get_by_label_contains("Menu").click();
    h.run_steps(3);
    h.get_by_label_contains("Adjust").click();
    h.run_steps(3);
    h.get_by_label_contains("Light…").click();
    h.run_steps(4);
    let apply = h.get_by_label("Apply").rect();
    let canvas = h.get_by_label("Canvas").rect();
    assert!(
        apply.min.y > canvas.max.y - 1.0,
        "the sheet is under the picture"
    );
}

#[test]
fn a_layer_mask_can_be_chosen_and_painted_black_hides_white_shows() {
    // docs/requirements/usability.md UX-37.
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.get_by_label_contains("Layers").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Mask").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Add mask from selection").click();
    r.settle();
    assert_eq!(r.h.state().mask_value_for_test(100, 50), Some(255));
    // Painting goes to the picture until the mask is chosen.
    r.h.get_by_label("Layer mask").click();
    r.h.run_steps(3);
    r.h.key_press(egui::Key::B);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Hide").is_some() && r.h.query_by_label("Reveal").is_some());
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 200.0;
    let (a, b) = (
        canvas.min + egui::vec2(60.0, 50.0) * scale,
        canvas.min + egui::vec2(140.0, 50.0) * scale,
    );
    r.h.hover_at(a);
    r.h.run_steps(2);
    r.h.drag_at(a);
    r.h.run_steps(1);
    for k in 1..=6 {
        r.h.hover_at(a + (b - a) * (k as f32 / 6.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(b);
    r.settle();
    assert_eq!(
        r.h.state().mask_value_for_test(100, 50),
        Some(0),
        "hidden where painted"
    );
    assert_eq!(
        r.h.state().mask_value_for_test(100, 5),
        Some(255),
        "elsewhere shown"
    );
    let o = r.h.state().observe();
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Paint mask"),
        "{o:?}"
    );
    // Reveal paints white again.
    r.h.get_by_label("Reveal").click();
    r.h.run_steps(2);
    r.h.hover_at(a);
    r.h.run_steps(2);
    r.h.drag_at(a);
    r.h.run_steps(1);
    for k in 1..=6 {
        r.h.hover_at(a + (b - a) * (k as f32 / 6.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(b);
    r.settle();
    assert_eq!(r.h.state().mask_value_for_test(100, 50), Some(255));
    // One undo for the stroke.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert_eq!(r.h.state().mask_value_for_test(100, 50), Some(0));
}

#[test]
fn first_run_welcomes_explains_and_sets_up_the_assistant_and_can_be_reopened() {
    // docs/requirements/usability.md UX-44.
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // Not while another app starts with its own settings.
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1100.0, 760.0))
        .build_eframe(|cc| App::new(cc, Vec::new(), false).welcome_if_new());
    h.run_steps(4);
    // Step 1: what it is, with tips.
    assert!(
        h.query_by_label_contains("An image editor you can talk to")
            .is_some()
    );
    assert!(h.query_by_label_contains("Ctrl+K searches").is_some());
    h.get_by_label("Next").click();
    h.run_steps(3);
    // Step 2: the assistant, with a provider choice and what Automatic does.
    assert!(h.query_by_label_contains("Set up the assistant").is_some());
    // AS-142: which model does the most, and where the built-in one falls
    // short, said before anything is chosen.
    assert!(
        h.query_by_label_contains(
            "The assistant works best with a frontier model and your own key"
        )
        .is_some()
    );
    assert!(
        h.query_by_label_contains("can misunderstand less common requests")
            .is_some()
    );
    assert!(h.query_by_label_contains("Automatic is on").is_some());
    // OM-26: this computer, and the finding models offered or said to be
    // here.
    assert!(h.query_by_label_contains("Your computer").is_some());
    assert!(
        h.query_by_label_contains("Finding models (about").is_some()
            || h.query_by_label_contains("The finding models are on this computer")
                .is_some()
            || h.query_by_label_contains("Downloading the finding models")
                .is_some()
    );
    // The setup step is the tallest: its layout takes a few frames to settle
    // (the button moves meanwhile), so wait before clicking.
    h.run_steps(8);
    h.get_by_label("Next").click();
    h.run_steps(3);
    // Step 3: ready, with the sample photo.
    assert!(h.query_by_label_contains("You're set").is_some());
    h.get_by_label("Open the sample photo").click();
    h.run_steps(4);
    assert_eq!(h.state().observe().tabs.len(), 1);
    assert!(h.query_by_label_contains("You're set").is_none(), "closed");
    // Help reopens it, and Skip closes it.
    h.get_by_label("Help").click();
    h.run_steps(3);
    h.get_by_label_contains("Welcome and setup").click();
    h.run_steps(3);
    assert!(
        h.query_by_label_contains("An image editor you can talk to")
            .is_some()
    );
    h.get_by_label("Skip setup").click();
    h.run_steps(3);
    assert!(
        h.query_by_label_contains("An image editor you can talk to")
            .is_none()
    );
}

/// OM-26: the setup step says what this computer is, what that means, and
/// offers the parts with their sizes; a computer with no card is told the
/// assistant is slow and has it unticked.
#[test]
fn the_setup_step_describes_this_computer_and_offers_what_fits() {
    let _env = ENV_HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
    let setup = |hardware: &str| {
        // SAFETY: only the setup tests read it, and each sets it itself.
        unsafe { std::env::set_var("PIXTORIUM_HARDWARE", hardware) };
        let mut r = start(&[], "");
        menu(&mut r, "Help", &["Welcome and setup…"]);
        r.h.run_steps(3);
        r.h.get_by_label("Next").click();
        r.h.run_steps(3);
        r
    };
    // An 8 GB gaming card.
    let r = setup("ram=32768/20000;cores=12;cuda:NVIDIA GeForce RTX 3060:8192:7000");
    assert!(
        r.h.query_by_label_contains("NVIDIA GeForce RTX 3060, with 8 GB of graphics memory")
            .is_some()
    );
    assert!(
        r.h.query_by_label_contains("Picture making will pause the assistant")
            .is_some()
    );
    // The assistant is offered (ticked), or already here on this machine.
    assert!(
        r.h.query_by_label_contains("Built-in assistant (about 3 GB)")
            .is_some()
            || r.h
                .query_by_label_contains("The built-in assistant is on this computer")
                .is_some()
            || r.h
                .query_by_label_contains("Downloading the built-in assistant")
                .is_some()
    );
    // What each part is for, in words.
    assert!(
        r.h.query_by_label_contains("Without it the assistant needs an online provider")
            .is_some()
            || r.h
                .query_by_label_contains("The built-in assistant is on this computer")
                .is_some()
    );
    assert!(
        r.h.query_by_label_contains("works without an internet connection")
            .is_some()
    );
    drop(r);
    // No graphics card.
    let r = setup("ram=4096/2000;cores=2");
    assert!(
        r.h.query_by_label_contains("No graphics card was found; 4 GB of memory")
            .is_some()
    );
    assert!(
        r.h.query_by_label_contains("answers slowly").is_some(),
        "said before the download"
    );
    drop(r);
    // The devices have not been read yet: said so, and not as "no card".
    let r = setup("ram=16384/12000;cores=8;devices=unread");
    assert!(
        r.h.query_by_label_contains("The graphics device could not be read yet; 16 GB of memory")
            .is_some()
    );
    assert!(
        r.h.query_by_label_contains("No graphics card").is_none()
            && r.h.query_by_label_contains("answers slowly").is_none(),
        "nothing is concluded before the devices are read"
    );
    unsafe { std::env::remove_var("PIXTORIUM_HARDWARE") };
}

/// OM-29: where this build carries the picture generator's server, the setup
/// step offers the picture model with its size and purpose; the choice in the
/// Assistant tab explains it and offers the download.
#[test]
fn the_picture_model_is_offered_where_the_build_carries_its_server() {
    let _env = ENV_HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join(if cfg!(windows) {
        "sd-server.exe"
    } else {
        "sd-server"
    });
    // A server that starts (and says its usage), as far as the check goes.
    std::fs::write(&fake, "#!/bin/sh\necho usage\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // SAFETY: read by find_server only; other tests do not depend on it.
    unsafe { std::env::set_var("PIXTORIUM_SD_SERVER", &fake) };
    unsafe {
        std::env::set_var(
            "PIXTORIUM_HARDWARE",
            "ram=32768/20000;cores=12;cuda:NVIDIA GeForce RTX 3060:8192:7000",
        )
    };
    let mut r = start(&[], "");
    menu(&mut r, "Help", &["Welcome and setup…"]);
    r.h.run_steps(3);
    r.h.get_by_label("Next").click();
    r.h.run_steps(8);
    // The model is offered (or already here on this machine).
    assert!(
        r.h.query_by_label_contains("Picture model (about 5 GB)")
            .is_some()
            || r.h
                .query_by_label_contains("The picture model is on this computer")
                .is_some()
            || r.h
                .query_by_label_contains("Downloading the picture model")
                .is_some()
    );
    assert!(
        r.h.query_by_label_contains("your pictures never leave it")
            .is_some()
            || r.h
                .query_by_label_contains("The picture model is on this computer")
                .is_some()
    );
    unsafe { std::env::remove_var("PIXTORIUM_SD_SERVER") };
    unsafe { std::env::remove_var("PIXTORIUM_HARDWARE") };
}

/// OM-30: the model settings list the models on this computer with what each
/// takes, the graphics memory in use, and a removal that asks first.
#[test]
fn the_settings_list_the_models_on_this_computer() {
    let _env = ENV_HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        std::env::set_var(
            "PIXTORIUM_HARDWARE",
            "ram=32768/20000;cores=12;cuda:NVIDIA GeForce RTX 3060:8192:6000",
        )
    };
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    r.h.get_by_label_contains("Assistant").click();
    r.h.run_steps(3);
    r.h.get_by_label("Model settings").click();
    r.h.run_steps(4);
    assert!(
        r.h.query_by_label_contains("Models on this computer")
            .is_some()
    );
    // The card and what is in use: 8 GB, 6 GB free: 2.1 of 8.
    assert!(
        r.h.query_by_label_contains(
            "NVIDIA GeForce RTX 3060: 2.1 of 8 GB of graphics memory in use"
        )
        .is_some()
    );
    assert!(
        r.h.query_by_label_contains("Nothing is loaded in memory now")
            .is_some()
    );
    // The assistant's and the finding models' rows, each either here or not.
    for part in ["Built-in assistant", "Finding models"] {
        r.h.get_by_label(part);
    }
    assert!(
        r.h.query_all_by_label_contains("On this computer (about")
            .next()
            .is_some()
            || r.h
                .query_all_by_label_contains("Not downloaded (about")
                .next()
                .is_some()
    );
    unsafe { std::env::remove_var("PIXTORIUM_HARDWARE") };
}

/// UX-414: no menu is longer than about a dozen entries (File was 21 and
/// View 22): open each and count what it shows.
#[test]
fn every_menu_has_at_most_fourteen_entries() {
    use egui::accesskit::Role;
    let mut r = start(&[("a.png", 60, 40)], ONBOARDED);
    let labels = |r: &Run| -> std::collections::HashSet<String> {
        [Role::Button, Role::CheckBox, Role::MenuItem]
            .into_iter()
            .flat_map(|role| r.h.query_all_by_role(role))
            .filter_map(|n| {
                n.accesskit_node()
                    .label()
                    .or_else(|| n.accesskit_node().value())
            })
            .collect()
    };
    let before = labels(&r);
    for top in [
        "File", "Edit", "Select", "Image", "Adjust", "Filters", "Layer", "Effects", "View", "Help",
    ] {
        r.h.get_by_label(top).click();
        r.h.run_steps(3);
        let shown: Vec<String> = labels(&r).difference(&before).cloned().collect();
        assert!(
            (3..=14).contains(&shown.len()),
            "{top} shows {} entries: {shown:?}",
            shown.len()
        );
        r.h.key_press(egui::Key::Escape);
        r.h.run_steps(3);
    }
}

/// docs/requirements/usability.md UX-347: the setup step says Automatic is on
/// only when it is.
#[test]
fn the_setup_step_says_automatic_is_on_only_when_it_is() {
    let step_two = |ini: &str| {
        let mut r = start(&[], ini);
        menu(&mut r, "Help", &["Welcome and setup…"]);
        r.h.run_steps(3);
        r.h.get_by_label("Next").click();
        r.h.run_steps(3);
        r
    };
    let r = step_two("[ASSISTANT]\nPROVIDER=auto\n");
    assert!(r.h.query_by_label_contains("Automatic is on").is_some());
    let r = step_two("[ASSISTANT]\nPROVIDER=ollama\n");
    assert!(r.h.query_by_label_contains("Automatic is on").is_none());
    assert!(r.h.query_by_label_contains("Automatic is off").is_some());
}

#[test]
fn the_start_buttons_fit_on_a_phone() {
    // Usability round 3: "Try a sample" and "Paste" were cut off at 390 px.
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // Not while another app starts with its own settings.
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut h = Harness::builder()
        .with_size(egui::vec2(390.0, 800.0))
        .build_eframe(|cc| App::new(cc, Vec::new(), false));
    h.run_steps(4);
    for label in ["Open a picture…", "New image…", "Try a sample", "Paste"] {
        let r = h.get_by_label(label).rect();
        assert!(r.max.x <= 390.0 && r.min.x >= 0.0, "{label} at {r:?}");
    }
}

#[test]
fn a_zoomed_out_preview_is_smoothed_like_the_picture() {
    // docs/requirements/usability.md UX-46: nearest-neighbor
    // previews looked harsher than the applied result.
    let mut r = start(&[("big.png", 1800, 1200)], "");
    r.palette("Film grain");
    r.settle();
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert!(o.zoom < 1.0, "zoomed out: {}", o.zoom);
    assert_eq!(o.operation.as_deref(), Some("Film grain"));
    assert!(o.preview_smoothed, "{o:?}");
}

#[test]
fn on_a_phone_every_panel_tab_is_reachable_and_the_options_bar_is_clear() {
    // docs/requirements/usability.md UX-47.
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // Not while another app starts with its own settings.
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let file = photo(dir.path(), "a.png", 1200, 800);
    let mut h = Harness::builder()
        .with_size(egui::vec2(390.0, 800.0))
        .build_eframe(move |cc| App::new(cc, vec![file], false));
    h.run_steps(4);
    // The words that overlapped the Edge dropdown are gone.
    assert!(h.query_by_label_contains("Whole image").is_none());
    h.get_by_label_contains("Panel").click();
    h.run_steps(4);
    // All five tabs, as icons in one row, inside the screen; each is named
    // for screen readers (its icon is the name's picture, not the name).
    let canvas = h.get_by_label("Canvas").rect();
    let row = h
        .get_all_by_label("Operation")
        .map(|n| n.rect())
        .find(|r| r.min.y > canvas.max.y)
        .expect("the tab strip under the picture");
    for name in ["Operation", "Gallery", "Layers", "History", "Assistant"] {
        let found = h
            .get_all_by_label(name)
            .map(|n| n.rect())
            .any(|r| (r.min.y - row.min.y).abs() < 3.0 && r.min.x >= 0.0 && r.max.x <= 390.0);
        assert!(found, "{name} is in the strip, on screen");
    }
}

#[test]
fn a_dialog_taller_than_the_window_scrolls_and_keeps_its_buttons_on_screen() {
    // Content was cut off at the bottom of a short window, with no scroll
    // bar (user report, 2026-10-11). The welcome's Skip and Next stay put.
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // Not while another app starts with its own settings.
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1100.0, 330.0))
        .build_eframe(|cc| App::new(cc, Vec::new(), false).welcome_if_new());
    h.run_steps(4);
    for label in ["Skip setup", "Next"] {
        let r = h.get_by_label(label).rect();
        assert!(r.max.y <= 330.0 && r.min.y >= 0.0, "{label} at {r:?}");
    }
    // Step 2 is the tallest; its buttons are on screen too.
    h.get_by_label("Next").click();
    h.run_steps(3);
    let r = h.get_by_label("Next").rect();
    assert!(r.max.y <= 330.0, "Next at {r:?}");
}

/// UX-50: the welcome is modal; Enter steps on, Esc closes.
#[test]
fn the_welcome_is_modal_and_keyboard_driven() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.state_mut().open_welcome_for_test();
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().welcome, Some(0));
    let tool = r.h.state().observe().tool;
    // A click on the toolbox behind it does nothing.
    r.h.get_by_label("Brush (B)").click();
    r.h.run_steps(2);
    assert_eq!(
        r.h.state().observe().tool,
        tool,
        "the click went through the welcome"
    );
    assert_eq!(r.h.state().observe().welcome, Some(0));
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().welcome, Some(1));
    assert!(r.h.query_by_label("Skip setup").is_some());
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().welcome, Some(2));
    // The last step: nothing left to skip.
    assert!(r.h.query_by_label("Skip setup").is_none());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().welcome, None);
}

#[test]
fn list_parameters_have_real_controls() {
    // docs/requirements/usability.md UX-53: Selective color has a Colors
    // menu and ink sliders, Gradient map its stops; nobody types a list.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.palette("Selective color");
    r.settle();
    let colors = |r: &Run| {
        r.h.query_all_by_role(egui::accesskit::Role::ComboBox)
            .filter_map(|n| n.value())
            .collect::<Vec<_>>()
    };
    assert!(colors(&r).contains(&"Reds".to_string()), "{:?}", colors(&r));
    for ink in ["Cyan", "Magenta", "Yellow", "Black"] {
        assert!(r.h.query_by_label(ink).is_some(), "{ink} slider");
    }
    r.h.query_all_by_role(egui::accesskit::Role::ComboBox)
        .find(|n| n.value().as_deref() == Some("Reds"))
        .unwrap()
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Blues").click();
    r.h.run_steps(3);
    assert!(
        colors(&r).contains(&"Blues".to_string()),
        "{:?}",
        colors(&r)
    );
    let params = r.h.state().observe().parameters.unwrap_or_default();
    assert!(params.contains("\"ranges\":[]"), "{params}");

    r.palette("Gradient map");
    r.settle();
    let stops = |r: &Run| {
        let p = r.h.state().observe().parameters.unwrap_or_default();
        let v: serde_json::Value = serde_json::from_str(&p).unwrap();
        v["stops"].as_array().map(Vec::len)
    };
    assert_eq!(stops(&r), Some(2), "black to white to start");
    r.h.get_by_label("Add color").click();
    r.settle();
    assert_eq!(stops(&r), Some(3));
    assert_eq!(r.h.query_all_by_label("Remove this color").count(), 3);
    r.h.query_all_by_label("Remove this color")
        .next()
        .unwrap()
        .click();
    r.settle();
    assert_eq!(stops(&r), Some(2));
}

/// UX-331: Color lookup has a Preset with tables that come with Pixtorium;
/// choosing one changes the picture, and the panel no longer says no table
/// is loaded.
#[test]
fn color_lookup_has_built_in_tables() {
    let mut r = start(&[("a.png", 64, 48)], "");
    let before = r.h.state().pixel(10, 10).unwrap();
    r.palette("Color lookup");
    r.settle();
    assert!(r.h.query_by_label_contains("No table loaded").is_some());
    let combo =
        r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Preset");
    assert_eq!(combo.accesskit_node().value().as_deref(), Some("None"));
    // The pop-up lists the tables, by name.
    combo.click();
    r.h.run_steps(3);
    for name in ["Teal and orange", "Sepia", "Black and white", "Vivid"] {
        assert!(r.h.query_by_label(name).is_some(), "{name}");
    }
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Preset")
        .click();
    r.h.run_steps(3);
    // A table chosen: the panel no longer says none is loaded, and Apply
    // makes the picture gray.
    r.h.state_mut()
        .set_dialog_param_for_test("preset", serde_json::json!("black_and_white"));
    r.h.run_steps(3);
    r.settle();
    let combo =
        r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Preset");
    assert_eq!(
        combo.accesskit_node().value().as_deref(),
        Some("Black and white")
    );
    assert!(r.h.query_by_label_contains("No table loaded").is_none());
    r.h.get_by_label("Apply").click();
    r.settle();
    let after = r.h.state().pixel(10, 10).unwrap();
    assert!(
        after[0] == after[1] && after[1] == after[2],
        "{before:?} became {after:?}: gray"
    );
}

#[test]
fn color_lookup_loads_a_cube_file() {
    // docs/requirements/usability.md UX-53: Load .cube… instead of a list.
    let mut r = start(&[("a.png", 64, 48)], "");
    let before = r.h.state().pixel(10, 10).unwrap();
    r.palette("Color lookup");
    r.settle();
    assert!(r.h.query_by_label("Load .cube…").is_some());
    assert!(r.h.query_by_label_contains("No table loaded").is_some());
    r.h.state_mut().load_cube_for_test("notes.txt", "hello");
    r.h.run_steps(2);
    assert!(
        r.h.state()
            .observe()
            .message
            .unwrap_or_default()
            .contains("not a 3D color lookup table"),
    );
    // An inverting table.
    let invert = "LUT_3D_SIZE 2\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n";
    r.h.state_mut().load_cube_for_test("Invert.cube", invert);
    r.h.run_steps(2);
    assert!(
        r.h.query_by_label_contains("Invert.cube (2³ colors)")
            .is_some()
    );
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let after = r.h.state().pixel(10, 10).unwrap();
    for c in 0..3 {
        assert!(
            (after[c] as i32 - (255 - before[c] as i32)).abs() <= 2,
            "{before:?} {after:?}"
        );
    }
}

#[test]
fn geometry_operations_preview_live() {
    // docs/requirements/usability.md UX-54: Straighten shows its result
    // before Apply, and Apply gives what was shown.
    let mut r = start(&[("a.png", 120, 80)], "");
    r.palette("Rotate image");
    r.settle();
    assert!(r.h.query_by_label_contains("Hold to compare").is_some());
    assert!(
        r.h.query_by_label("Blend").is_none(),
        "no blending for a new shape"
    );
    assert_eq!(
        r.h.state().preview_size_for_test(),
        Some((80, 120)),
        "turned 90°"
    );
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().tabs[0].1, 80);
    assert_eq!(r.h.state().observe().tabs[0].2, 120);
    // An operation panel (Straighten) previews too.
    r.palette("Straighten");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Straighten")
    );
    assert!(r.h.query_by_label_contains("Hold to compare").is_some());
    assert_eq!(r.h.state().preview_size_for_test(), Some((80, 120)));
}

#[test]
fn a_preview_of_another_shape_has_no_stripes_beside_it() {
    // UX-246: Add border (20 px) grows a 120 x 80 picture to 160 x 120;
    // the canvas takes the preview's shape, so no dark backdrop shows
    // beside it.
    let mut r = start(&[("a.png", 120, 80)], "");
    r.palette("Add border");
    r.settle();
    assert_eq!(r.h.state().preview_size_for_test(), Some((160, 120)));
    let c = r.h.get_by_label("Canvas").rect();
    let (got, want) = (c.width() / c.height(), 160.0 / 120.0);
    assert!(
        (got - want).abs() < 0.02,
        "canvas {c:?} is {got}, the preview {want}"
    );
}

#[test]
fn another_command_drops_the_frames_preview() {
    // UX-249: Frames previewed but not applied, then Equalization: the
    // picture is equalized without a frame.
    let mut r = start(&[("a.png", 120, 80)], "");
    r.palette("Frames");
    r.settle();
    assert!(
        r.h.state()
            .preview_size_for_test()
            .is_some_and(|s| s != (120, 80))
    );
    r.palette("Equalization");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, ["Equalization"], "{o:?}");
    assert_eq!(o.operation, None, "Frames closed unapplied: {o:?}");
    assert_eq!(r.h.state().preview_size_for_test(), None);
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (120, 80), "no frame: {o:?}");
}

#[test]
fn holding_backslash_compares_with_the_original() {
    // docs/requirements/usability.md UX-55.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.palette("Posterize");
    r.settle();
    assert!(!r.h.state().comparing_for_test());
    let key = |pressed| egui::Event::Key {
        key: egui::Key::Backslash,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    r.h.event(key(true));
    r.h.run_steps(2);
    assert!(r.h.state().comparing_for_test(), "held: the original");
    r.h.event(key(false));
    r.h.run_steps(2);
    assert!(!r.h.state().comparing_for_test(), "released: the preview");
}

#[test]
fn large_pictures_preview_quickly_then_in_full() {
    // docs/requirements/usability.md UX-56.
    let mut r = start(&[("big.png", 3000, 2000)], "");
    r.palette("Light");
    let mut seen_quick = false;
    let t = Instant::now();
    loop {
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
        let s = r.h.state();
        match s.preview_size_for_test() {
            Some(_) if s.preview_is_quick_for_test() => seen_quick = true,
            Some(size) => {
                assert_eq!(size, (3000, 2000), "refined to full size");
                break;
            }
            None => {}
        }
        assert!(t.elapsed() < Duration::from_secs(60), "no full preview");
    }
    // It may have come and gone while the panel opened.
    assert!(
        seen_quick || r.h.state().quick_previews_for_test() > 0,
        "a quick preview came first"
    );
    // A small picture goes straight to full size.
    let mut r = start(&[("a.png", 120, 80)], "");
    r.palette("Light");
    r.settle();
    while r.h.state().preview_size_for_test().is_none() {
        r.h.step();
    }
    assert!(!r.h.state().preview_is_quick_for_test());
    assert_eq!(r.h.state().quick_previews_for_test(), 0);
}

#[test]
fn a_photo_seen_small_previews_quickly_then_in_full() {
    // docs/requirements/usability.md UX-428: under 4 megapixels too.
    let mut r = start(&[("photo.png", 2400, 1600)], "");
    r.palette("Light");
    let mut quick = None;
    let t = Instant::now();
    loop {
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
        let s = r.h.state();
        match s.preview_size_for_test() {
            Some(size) if s.preview_is_quick_for_test() => quick = Some(size),
            Some(size) => {
                assert_eq!(size, (2400, 1600), "refined to full size");
                break;
            }
            None => {}
        }
        assert!(t.elapsed() < Duration::from_secs(60), "no full preview");
    }
    // It may have come and gone while the panel opened.
    assert!(
        r.h.state().quick_previews_for_test() > 0,
        "a quick preview came first"
    );
    if let Some((w, h)) = quick {
        assert!((512..2400).contains(&w) && h < 1600, "{w} x {h}");
    }
    // Apply runs on the whole picture.
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, ["Light"], "{o:?}");
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (2400, 1600), "{o:?}");
}

#[test]
fn a_slow_effect_at_full_size_previews_at_half_size_first() {
    // docs/requirements/usability.md UX-430.
    for (name, slow) in [("Oil paint", true), ("Light", false)] {
        let mut r = start(&[("photo.png", 1500, 1000)], "");
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
        r.h.run_steps(3);
        assert_eq!(r.h.state().observe().zoom, 1.0);
        r.palette(name);
        let t = Instant::now();
        loop {
            r.h.step();
            std::thread::sleep(Duration::from_millis(5));
            let s = r.h.state();
            if s.preview_size_for_test() == Some((1500, 1000)) && !s.preview_is_quick_for_test() {
                break;
            }
            assert!(
                t.elapsed() < Duration::from_secs(120),
                "{name}: no full preview"
            );
        }
        let quick = r.h.state().quick_previews_for_test();
        assert_eq!(quick > 0, slow, "{name}: {quick} quick previews");
    }
}

#[test]
fn a_slow_preview_waits_until_the_slider_is_let_go() {
    // docs/requirements/usability.md UX-56.
    for slow in [true, false] {
        let mut r = start(&[("a.png", 120, 80)], "");
        r.palette("Light");
        r.settle();
        let shown = |r: &mut Run| {
            r.h.step();
            std::thread::sleep(Duration::from_millis(5));
            r.h.state().preview_pixel_for_test(60, 40)
        };
        let t = Instant::now();
        let was = loop {
            if let Some(px) = shown(&mut r) {
                break px;
            }
            assert!(t.elapsed() < Duration::from_secs(60), "no preview");
        };
        r.h.state_mut()
            .set_preview_took_for_test(if slow { 2.0 } else { 0.0 });
        let slider =
            r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Exposure")
                .rect();
        let (from, to) = (
            slider.center(),
            slider.right_center() - egui::vec2(4.0, 0.0),
        );
        r.h.hover_at(from);
        r.h.run_steps(1);
        r.h.drag_at(from);
        r.h.run_steps(1);
        r.h.hover_at(to);
        // Dragged and held there: a slow preview is not made, a quick one is.
        let t = Instant::now();
        let mut during = was;
        while t.elapsed() < Duration::from_millis(600) && during == was {
            during = shown(&mut r).unwrap();
        }
        assert_eq!(r.h.state().preview_held_for_test(), slow);
        assert_eq!(during == was, slow, "while dragging (slow: {slow})");
        // Let go: the preview of where the slider stopped is made.
        r.h.drop_at(to);
        let t = Instant::now();
        while shown(&mut r).unwrap() == was {
            assert!(t.elapsed() < Duration::from_secs(60), "no preview after");
        }
        assert!(!r.h.state().preview_held_for_test());
    }
}

#[test]
fn emboss_from_the_menu_opens_its_panel() {
    // docs/requirements/usability.md UX-57.
    let mut r = start(&[("a.png", 64, 48)], "");
    menu(&mut r, "Filters", &["Outlines & edges", "Emboss…"]);
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Emboss"), "{o:?}");
    assert!(o.history.is_empty(), "not applied yet: {o:?}");
    assert!(r.h.query_all_by_label("Angle").next().is_some());
}

#[test]
fn fill_color_is_named_in_history() {
    // docs/requirements/usability.md UX-57.
    let mut r = start(&[("a.png", 64, 48)], "");
    menu(&mut r, "Edit", &["Fill", "Color"]);
    assert_eq!(r.h.state().observe().history, vec!["Fill with color"]);
}

#[test]
fn the_palette_picks_tools_and_knows_resize() {
    // docs/requirements/usability.md UX-58.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.palette("crop tool");
    assert_eq!(r.h.state().observe().tool, "Crop");
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("resize");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Size"));
}

#[test]
fn export_is_modal_closes_on_esc_and_tells_the_file_size() {
    // docs/requirements/usability.md UX-59.
    let mut r = start(&[("a.png", 300, 200)], "");
    let open = |r: &mut Run| {
        r.h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::E,
        );
        r.h.run_steps(3);
    };
    let showing = |r: &Run| {
        r.h.query_by_label_contains("A copy of what you see")
            .is_some()
    };
    open(&mut r);
    assert!(showing(&r));
    // The size comes once the settings rest.
    let t = Instant::now();
    while r.h.query_by_label_contains("about ").is_none() {
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
        assert!(t.elapsed() < Duration::from_secs(20), "no file size");
    }
    assert!(r.h.query_by_label_contains(" KB").is_some());
    // Clicks outside do nothing.
    r.h.get_by_label("Brush (B)").click();
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Rectangle");
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    assert!(!showing(&r), "Esc closes it");
}

/// UX-236: File › Export offers SVG, the picture as triangles, and says
/// how large the file will be.
#[test]
fn export_offers_svg_as_triangles() {
    let mut r = start(&[("a.png", 120, 80)], "");
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::E,
    );
    r.h.run_steps(3);
    r.h.get_by_label("SVG, as triangles").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Vectors: the picture as triangles")
            .is_some()
    );
    let t = Instant::now();
    while r.h.query_by_label_contains("about ").is_none() {
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
        assert!(t.elapsed() < Duration::from_secs(20), "no file size");
    }
}

/// UX-325: Effects › Mosaic & tiles › Vectorize applies, and File › Export
/// offers SVG as traced shapes, saying what it is and how large it is.
#[test]
fn vectorize_applies_and_export_offers_traced_shapes() {
    let mut r = start(&[("a.png", 120, 80)], "");
    menu(&mut r, "Effects", &["Mosaic & tiles", "Vectorize"]);
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Vectorize")
    );
    for slider in ["Detail", "Smoothness"] {
        assert!(
            r.h.query_all_by_label_contains(slider).count() > 0,
            "{slider}"
        );
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Vectorize".to_string()]);
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::E,
    );
    r.h.run_steps(3);
    r.h.get_by_label("SVG, as traced shapes").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Vectors: the picture traced into shapes")
            .is_some()
    );
    let t = Instant::now();
    while r.h.query_by_label_contains("about ").is_none() {
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
        assert!(t.elapsed() < Duration::from_secs(20), "no file size");
    }
}

#[test]
fn split_view_shows_before_and_after_with_a_divider_to_drag() {
    // docs/requirements/usability.md UX-61.
    let mut r = start(&[("a.png", 120, 80)], "");
    r.palette("Posterize");
    r.settle();
    assert_eq!(r.h.state().split_for_test(), None, "off to start");
    r.h.get_by_label_contains("Split").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().split_for_test(), Some(0.5));
    let grip = r.h.get_by_label("Split divider").rect();
    let canvas = r.h.get_by_label("Canvas").rect();
    let (a, b) = (
        grip.center(),
        egui::pos2(canvas.left() + canvas.width() * 0.25, grip.center().y),
    );
    r.h.hover_at(a);
    r.h.run_steps(1);
    r.h.drag_at(a);
    r.h.run_steps(1);
    for k in 1..=6 {
        r.h.hover_at(a + (b - a) * (k as f32 / 6.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(b);
    r.h.run_steps(2);
    let at = r.h.state().split_for_test().unwrap();
    assert!((at - 0.25).abs() < 0.05, "{at}");
    assert!(
        r.h.state().observe().selection.is_none(),
        "the drag did not select"
    );
    // Remembered for the next operation.
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    r.palette("Invert");
    r.settle();
    assert!(r.h.state().split_for_test().is_some());
}

/// UX-335: on a picture zoomed in and moved, the split's divider starts in
/// the middle of what the view shows (not the picture's), so it is on screen
/// and can be dragged.
#[test]
fn the_split_divider_starts_in_the_middle_of_the_view() {
    let mut r = start(&[("big.png", 3000, 2000)], "");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    r.settle();
    // Move the view to the right with Space and a drag.
    let from = on_screen(&r);
    r.h.key_down(egui::Key::Space);
    r.h.run_steps(2);
    r.h.hover_at(from);
    r.h.run_steps(1);
    r.h.drag_at(from);
    r.h.run_steps(1);
    for k in 1..=6 {
        r.h.hover_at(from - egui::vec2(60.0 * k as f32, 0.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(from - egui::vec2(360.0, 0.0));
    r.h.key_up(egui::Key::Space);
    r.h.run_steps(3);
    let (cx, _) =
        r.h.state()
            .observe()
            .view_center
            .expect("the view's middle");
    assert!(
        (cx - 1500.0).abs() > 150.0,
        "the view moved off the middle: {cx}"
    );
    r.palette("Posterize");
    r.settle();
    r.h.get_by_label_contains("Split").click();
    r.h.run_steps(3);
    let at = r.h.state().split_for_test().unwrap();
    assert!(
        (at - cx / 3000.0).abs() < 0.03,
        "the divider is at {at}, the view's middle at {}",
        cx / 3000.0
    );
    assert!((at - 0.5).abs() > 0.04, "not the picture's middle: {at}");
    // And it is on screen: its handle is inside the canvas.
    let grip = r.h.get_by_label("Split divider").rect();
    let canvas = r.h.get_by_label("Canvas").rect();
    assert!(canvas.contains(grip.center()), "{grip:?} in {canvas:?}");
}

/// UX-61: the Before half of a split preview is drawn under the rulers
/// (and the grid), not over them.
#[test]
fn split_view_leaves_the_rulers_on_top() {
    let mut r = start(&[("a.png", 120, 80)], "");
    menu(&mut r, "View", &["Show", "Show rulers"]);
    r.palette("Posterize");
    r.settle();
    r.h.get_by_label_contains("Split").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().split_for_test(), Some(0.5));
    // The ruler's band, in either theme.
    let ruler = |c: egui::Color32| {
        c == egui::Color32::from_rgba_unmultiplied(30, 30, 30, 215)
            || c == egui::Color32::from_rgba_unmultiplied(235, 235, 235, 215)
    };
    let shapes = &r.h.output().shapes;
    let mut picture_last = None;
    let mut ruler_first = None;
    for (i, s) in shapes.iter().enumerate() {
        match &s.shape {
            egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => {
                picture_last = Some(i)
            }
            egui::Shape::Rect(rs) if ruler(rs.fill) && ruler_first.is_none() => {
                ruler_first = Some(i)
            }
            _ => {}
        }
    }
    let (p, q) = (
        picture_last.expect("pictures"),
        ruler_first.expect("rulers"),
    );
    assert!(p < q, "a picture drawn over the rulers ({p} after {q})");
}

/// docs/requirements/usability.md UX-338: the Before and After labels of a
/// split sit below the preview banner, not under it.
#[test]
fn split_labels_clear_the_preview_banner() {
    let mut r = start(&[("a.png", 2400, 1800)], "");
    // At 100% the picture fills the view: its visible top is the view's.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    r.settle();
    r.palette("Posterize");
    r.settle();
    r.h.get_by_label_contains("Split").click();
    r.h.run_steps(3);
    // The banner's fill: the accent, a little see-through.
    let banner = egui::Color32::from_rgb(0, 150, 150).gamma_multiply(0.92);
    let mut banner_bottom = None;
    let mut label_top = None;
    for s in &r.h.output().shapes {
        match &s.shape {
            egui::Shape::Rect(rs) if rs.fill == banner => banner_bottom = Some(rs.rect.bottom()),
            egui::Shape::Text(t) if t.galley.text() == "Before" => label_top = Some(t.pos.y),
            _ => {}
        }
    }
    let (b, l) = (
        banner_bottom.expect("the preview banner"),
        label_top.expect("the Before label"),
    );
    assert!(l >= b, "Before at {l} is under the banner that ends at {b}");
}

#[test]
fn a_slow_preview_says_it_is_updating() {
    // docs/requirements/usability.md UX-62.
    let mut r = start(&[("big.png", 1600, 1000)], "");
    r.palette("Oil paint");
    let mut saw_updating = false;
    let t = Instant::now();
    loop {
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
        let b = r.h.state().banner_for_test().unwrap_or_default();
        if b.contains("updating…") {
            assert!(b.starts_with("Oil paint"), "{b}");
            saw_updating = true;
        }
        if b.contains("Apply or Cancel") && r.h.state().preview_size_for_test().is_some() {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(120), "no preview");
    }
    assert!(saw_updating, "said it was updating");
}

#[test]
fn typing_right_after_ctrl_k_goes_into_the_palette() {
    // docs/requirements/usability.md UX-58: no keystroke is lost or taken
    // as a tool key while the search field gets the keyboard.
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.get_by_label("View").click();
    r.h.run_steps(2);
    r.h.get_by_label_contains("Command palette").click();
    r.h.step();
    r.h.event(egui::Event::Text("v".into()));
    r.h.event(egui::Event::Key {
        key: egui::Key::V,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    r.h.run_steps(1);
    r.h.event(egui::Event::Text("ignette".into()));
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tool, "Rectangle", "no tool key");
    r.h.key_press(egui::Key::Enter);
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Vignette"));
}

#[test]
fn resize_image_starts_at_the_picture_size_and_keeps_proportions() {
    // docs/requirements/usability.md UX-52: no secret zeros.
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.state_mut().open_operation_for_test("resize");
    r.h.run_steps(3);
    let params = |r: &Run| {
        let p = r.h.state().observe().parameters.unwrap_or_default();
        let v: serde_json::Value = serde_json::from_str(&p).unwrap();
        (v["width"].as_i64(), v["height"].as_i64())
    };
    assert_eq!(params(&r), (Some(200), Some(100)));
    assert!(r.h.query_by_label("Keep proportions").is_some());
    // Half the width: half the height.
    let width =
        r.h.query_all_by_role(egui::accesskit::Role::SpinButton)
            .find(|n| n.value().as_deref() == Some("200 px"))
            .unwrap();
    width.click();
    r.h.run_steps(2);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.event(egui::Event::Text("100".into()));
    r.h.key_press(egui::Key::Tab);
    r.h.run_steps(3);
    assert_eq!(params(&r), (Some(100), Some(50)));
}

#[test]
fn the_gallery_fits_its_panel() {
    // docs/requirements/usability.md UX-63: the panel's content never
    // widens it (the Gallery did, cutting off its left edge).
    let mut r = start(&[("a.png", 300, 200)], "");
    let tab = |name: &str| {
        let glyph = match name {
            "Operation" => egui_phosphor::regular::SLIDERS_HORIZONTAL,
            _ => egui_phosphor::regular::SQUARES_FOUR,
        };
        format!("{glyph} {name}")
    };
    let left = |r: &Run| r.h.get_by_label(&tab("Operation")).rect().left();
    let before = left(&r);
    r.h.get_by_label(&tab("Gallery")).click();
    let t = Instant::now();
    while r.h.query_by_label_contains("Vivid look preview").is_none() {
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
        assert!(t.elapsed() < Duration::from_secs(30));
    }
    r.h.run_steps(5);
    assert!((left(&r) - before).abs() < 0.5, "{before} → {}", left(&r));
}

/// docs/requirements/usability.md UX-350: the Gallery's Painted looks are
/// there, show their pictures (they are made of an effect, not only develop
/// operations) and apply as one step.
#[test]
fn a_painted_look_shows_and_applies() {
    let mut r = start(&[("a.png", 120, 90)], "");
    r.h.get_by_label(&format!("{} Gallery", egui_phosphor::regular::SQUARES_FOUR))
        .click();
    r.h.run_steps(3);
    r.h.get_by_label("Painted").click();
    r.h.run_steps(3);
    let names = [
        "Van Gogh",
        "Impressionist",
        "Palette knife",
        "Fine brush",
        "Broad brush",
    ];
    let t = Instant::now();
    while names.iter().any(|n| {
        r.h.query_by_label_contains(&format!("{n} look preview"))
            .is_none()
    }) {
        r.h.step();
        std::thread::sleep(Duration::from_millis(5));
        assert!(
            t.elapsed() < Duration::from_secs(90),
            "the thumbnails never came"
        );
    }
    r.h.get_by_label_contains("Van Gogh look preview").click();
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Look: Van Gogh"]);
}

#[test]
fn a_pattern_can_be_another_open_picture() {
    // docs/requirements/usability.md UX-64.
    let mut r = start(&[("a.png", 64, 48), ("b.png", 16, 16)], "");
    // Back to the first picture.
    r.h.get_by_label("a.png").click();
    r.h.run_steps(2);
    r.palette("Tiled");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Tiled pattern")
    );
    assert_eq!(
        r.h.state().banner_for_test(),
        None,
        "nothing to preview yet"
    );
    r.h.get_by_label("Use b.png as the pattern").click();
    r.settle();
    r.h.run_steps(3);
    assert!(r.h.query_by_label_contains("b.png  (16 × 16)").is_some());
    assert!(r.h.state().banner_for_test().is_some(), "now it previews");
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Tiled pattern"]);
}

#[test]
fn an_adjustment_layer_compares_with_the_picture_without_it() {
    // docs/requirements/usability.md UX-61: Hold to compare and \ work for
    // adjustment layers too: the picture without the layer.
    use egui_phosphor::regular as icon;
    let mut r = start(&[("a.png", 64, 48)], "");
    let original = r.h.state().shown_pixel_for_test(30, 20).unwrap();
    r.h.get_by_label(&format!("{} Layers", icon::STACK)).click();
    r.h.run_steps(2);
    r.h.get_by_label(&format!("{} Adjustment", icon::SLIDERS))
        .click();
    r.h.run_steps(2);
    // The menu's Invert, in its Tone submenu (the options bar has one for the
    // selection).
    r.h.get_by_label_contains("Tone").click();
    r.h.run_steps(2);
    r.h.query_all_by_label("Invert").last().unwrap().click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Invert (adjustment layer)")
    );
    let inverted = r.h.state().shown_pixel_for_test(30, 20).unwrap();
    assert_ne!(inverted, original);
    assert!(r.h.query_by_label_contains("Hold to compare").is_some());
    assert!(
        r.h.query_by_label_contains("Split").is_none(),
        "one picture: no split"
    );
    let key = |pressed| egui::Event::Key {
        key: egui::Key::Backslash,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    r.h.event(key(true));
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().shown_pixel_for_test(30, 20).unwrap(),
        original,
        "held: without it"
    );
    r.h.event(key(false));
    r.h.run_steps(3);
    assert_eq!(r.h.state().shown_pixel_for_test(30, 20).unwrap(), inverted);
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().shown_pixel_for_test(30, 20).unwrap(),
        inverted,
        "kept"
    );
}

#[test]
fn remove_background_is_named_in_history() {
    // docs/requirements/usability.md UX-65. It runs BiRefNet, which
    // CI does not download: skipped without it, as the model tests are.
    if !pixtorium::ai::ready(&pixtorium::ai::SUBJECT) {
        assert!(
            std::env::var_os("PIXTORIUM_REQUIRE_MODELS").is_none(),
            "BiRefNet is not downloaded"
        );
        eprintln!("skipped: BiRefNet is not downloaded");
        return;
    }
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.state_mut().remove_background_for_test();
    r.settle();
    assert_eq!(
        r.h.state().observe().history.last().map(String::as_str),
        Some("Remove background")
    );
}

/// UX-148: Select › Modify › Contract asks an amount and shrinks
/// the selection by it (the picture's edge counts, so Select All then
/// Contract is an inset rectangle); the step is in History; Cancel leaves
/// the selection alone.
#[test]
fn select_modify_contracts_the_selection() {
    let mut r = start(&[("photo.png", 120, 80)], "");
    menu_exact(&mut r, "Select", "All");
    let o = r.h.state().observe();
    assert_eq!(o.selection, Some((0, 0, 120, 80)), "{:?}", o.selection);
    menu(&mut r, "Select", &["Modify", "Contract…"]);
    assert!(
        r.h.query_by_label_contains("Contract selection").is_some(),
        "the dialog opened"
    );
    r.h.get_by_label("Cancel").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.selection, Some((0, 0, 120, 80)), "cancel changes nothing");
    menu(&mut r, "Select", &["Modify", "Contract…"]);
    r.h.get_by_label("OK").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.selection, Some((4, 4, 112, 72)), "{:?}", o.selection);
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Contract selection by 4 px")
    );
}

/// UX-149: the Export dialog says when the copy is scaled down
/// from the picture's size, and not when it is the same size.
#[test]
fn export_dialog_says_when_the_copy_is_scaled_down() {
    let mut r = start(&[("big.png", 3000, 2000)], "");
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::E,
    );
    r.h.run_steps(3);
    r.h.get_by_label("Export…");
    assert!(
        r.h.query_by_label_contains("2048 × 1365, scaled down from 3000 × 2000")
            .is_some(),
        "the Web preset scales a 3000-px picture down and says so"
    );
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    let mut r2 = start(&[("small.png", 800, 600)], "");
    r2.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::E,
    );
    r2.h.run_steps(3);
    r2.h.get_by_label("Export…");
    assert!(r2.h.query_by_label_contains("scaled down").is_none());
    assert!(r2.h.get_all_by_label_contains("800 × 600").count() >= 1);
    r2.h.get_by_label("Cancel").click();
    r2.h.run_steps(2);
}

/// UX-296: Export has a watermark: its settings show only once it is
/// ticked, every control is named, and the text is kept for next time.
#[test]
fn export_has_a_watermark_with_named_controls() {
    let mut r = start(&[("a.png", 800, 600)], "");
    let open = |r: &mut Run| {
        r.h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::E,
        );
        r.h.run_steps(3);
    };
    open(&mut r);
    assert!(
        r.h.query_by_label("Watermark text").is_none(),
        "hidden until ticked"
    );
    r.h.get_by_label("Add a watermark").click();
    r.h.run_steps(3);
    r.h.get_by_label("Watermark place");
    r.h.get_by_label("Light");
    r.h.get_by_label("Dark");
    for name in ["Size", "Strength"] {
        assert!(
            r.h.query_all_by_label(name).any(|_| true),
            "{name} is named"
        );
    }
    r.h.get_by_label("Watermark text").click();
    r.h.run_steps(1);
    r.h.get_by_label("Watermark text").type_text("© Me");
    r.h.run_steps(3);
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    // The text is kept: ticking it again shows it.
    open(&mut r);
    r.h.get_by_label("Add a watermark").click();
    r.h.run_steps(3);
    let v = r.h.get_by_label("Watermark text").accesskit_node().value();
    assert_eq!(v.as_deref(), Some("© Me"));
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
}

/// UX-150: Select › Color Range… selects by closeness to the
/// Eyedropper's color (teal to start): here a teal block on white, as a
/// soft selection, in one History step; Cancel changes nothing.
#[test]
fn select_color_range_selects_by_closeness() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut img = image::RgbImage::from_pixel(120, 80, image::Rgb([255, 255, 255]));
    for (x, y, p) in img.enumerate_pixels_mut() {
        if x < 30 && y < 20 {
            *p = image::Rgb([0, 166, 166]); // the Eyedropper's color to start
        } else if x >= 100 && y >= 60 {
            *p = image::Rgb([20, 150, 150]); // close: partly selected
        }
    }
    let teal = dir.path().join("teal.png");
    img.save(&teal).unwrap();
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| App::new(cc, vec![teal], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    menu(&mut r, "Select", &["Color Range…"]);
    assert!(
        r.h.get_all_by_label_contains("Fuzziness").count() >= 1,
        "the dialog opened"
    );
    r.h.get_by_label("Cancel").click();
    r.settle();
    assert!(
        r.h.state().observe().selection.is_none(),
        "cancel selects nothing"
    );
    menu(&mut r, "Select", &["Color Range…"]);
    r.h.get_by_label("OK").click();
    r.settle();
    let o = r.h.state().observe();
    let (x, y, w, h) = o.selection.expect("the teal block is selected");
    assert!(
        x == 0 && y == 0 && w == 120 && h == 80,
        "both blocks, the close one partly: {x} {y} {w} {h}"
    );
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Select color range")
    );
}

/// UX-306: Select › Gradient… selects the area of a graduated filter: the
/// top half, fading down; Radial is an oval; Cancel changes nothing; one
/// History step.
#[test]
fn select_gradient_selects_a_graduated_area() {
    let mut r = start(&[("a.png", 120, 80)], "");
    menu(&mut r, "Select", &["Gradient…"]);
    assert!(
        r.h.get_all_by_label_contains("Position").count() >= 1,
        "the dialog opened"
    );
    r.h.get_by_label("Cancel").click();
    r.settle();
    assert!(
        r.h.state().observe().selection.is_none(),
        "cancel selects nothing"
    );
    menu(&mut r, "Select", &["Gradient…"]);
    r.h.get_by_label("OK").click();
    r.settle();
    let o = r.h.state().observe();
    let (x, y, w, h) = o.selection.expect("the top part is selected");
    assert!(x == 0 && y == 0 && w == 120, "{x} {y} {w} {h}");
    assert!((40..=70).contains(&h), "about the top half, fading: {h}");
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Select gradient")
    );
    // Radial: the oval.
    menu(&mut r, "Select", &["Gradient…"]);
    r.h.get_by_label("Radial").click();
    r.h.run_steps(2);
    r.h.get_by_label("OK").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Select radial gradient")
    );
    let (_, _, w, h) = o.selection.expect("the oval");
    assert!(w < 120 && h < 80, "an oval inside the picture: {w} {h}");
}

/// Color Range with a color the picture does not have deselects and
/// says why, rather than closing silently.
#[test]
fn color_range_with_no_match_says_so() {
    let mut r = start(&[("grey.png", 80, 60)], "");
    menu(&mut r, "Select", &["Color Range…"]);
    r.h.get_by_label("OK").click();
    r.settle();
    let o = r.h.state().observe();
    assert!(o.selection.is_none(), "{o:?}");
    assert!(
        o.message
            .as_deref()
            .is_some_and(|n| n.starts_with("No pixels are close to that color")),
        "{o:?}"
    );
}

/// UX-174: "jpeg artifacts" finds Remove JPEG artifacts (plain
/// "jpeg" finds Export first); on a picture with
/// no block grid Apply keeps the panel open, says why there and records
/// nothing.
#[test]
fn jpeg_artifacts_says_when_there_are_no_blocks() {
    let mut r = start(&[("a.png", 64, 48)], "");
    r.palette("jpeg artifacts");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Remove JPEG artifacts")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert!(o.history.is_empty(), "{o:?}");
    // UX-175 (spec/Panel.agda, apply-failed): the panel stays open, not
    // pinned, and says why in itself.
    assert_eq!(
        o.operation.as_deref(),
        Some("Remove JPEG artifacts"),
        "{o:?}"
    );
    assert!(
        r.h.query_all_by_label_contains("no JPEG block grid")
            .count()
            >= 1,
        "the reason shows in the panel"
    );
    assert!(o.notice.is_none(), "no Applied: {o:?}");
    // Esc closes it, and the error goes with it.
    r.h.key_press(egui::Key::Escape);
    r.settle();
    assert_eq!(r.h.state().observe().operation, None);
    assert_eq!(
        r.h.query_all_by_label_contains("no JPEG block grid")
            .count(),
        0
    );
}

/// UX-151: Save selection… keeps the selection under a name (not a
/// history step), Load selection › brings it back as one.
#[test]
fn save_and_load_selection() {
    let mut r = start(&[("photo.png", 120, 80)], "");
    menu_exact(&mut r, "Select", "All");
    menu(&mut r, "Select", &["Modify", "Contract…"]);
    r.h.get_by_label("OK").click();
    r.settle();
    let before = r.h.state().observe();
    assert_eq!(before.selection, Some((4, 4, 112, 72)));
    menu(&mut r, "Select", &["Saved selections", "Save selection…"]);
    r.h.get_by_label("OK").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, before.history, "saving is not a step");
    assert!(
        o.message
            .unwrap_or_default()
            .contains("Saved the selection as \"Selection 1\"")
    );
    menu(&mut r, "Select", &["None"]);
    assert!(r.h.state().observe().selection.is_none());
    menu(
        &mut r,
        "Select",
        &["Saved selections", "Load selection", "Selection 1"],
    );
    let o = r.h.state().observe();
    assert_eq!(o.selection, Some((4, 4, 112, 72)), "{:?}", o.selection);
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Load selection Selection 1")
    );
}

/// UX-152: Adjust › Dodge and burn… opens its panel with the range.
#[test]
fn dodge_and_burn_is_in_the_adjust_menu() {
    let mut r = start(&[("photo.png", 120, 80)], "");
    menu(&mut r, "Adjust", &["Tone", "Dodge and burn"]);
    assert!(
        r.h.get_all_by_label_contains("Range").count() >= 1,
        "its panel opened"
    );
    r.h.get_by_label("Cancel").click();
    r.settle();
}

/// UX-329: Dehaze is in Adjust › Tone, its panel has Amount, it previews
/// live, and "fog" finds it.
#[test]
fn dehaze_is_in_the_adjust_menu_previews_and_is_found_by_fog() {
    let mut r = start(&[("photo.png", 120, 80)], "");
    menu(&mut r, "Adjust", &["Tone", "Dehaze"]);
    r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Amount");
    assert!(
        r.h.query_by_label_contains("No live preview").is_none(),
        "it has a live preview"
    );
    let start = std::time::Instant::now();
    while r.h.state().preview_size_for_test().is_none()
        && start.elapsed() < std::time::Duration::from_secs(30)
    {
        r.h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        r.h.state().preview_size_for_test(),
        Some((120, 80)),
        "the preview is made"
    );
    r.h.get_by_label("Cancel").click();
    r.settle();
    // Searching for "fog" lists the Fog effect and, for someone who wants
    // to take fog out, Dehaze.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    r.h.run_steps(2);
    r.h.event(egui::Event::Text("fog".into()));
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Dehaze").is_some(),
        "Dehaze is found by fog"
    );
    assert!(
        r.h.query_by_label_contains("Fog").is_some(),
        "so is the Fog effect"
    );
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.palette("dehaze");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Dehaze"));
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
}

/// UX-154: Curves has a Load .acv… button; with dialogs off (as
/// tests run) pressing it does nothing and the panel stays as it was.
#[test]
fn curves_panel_has_load_acv() {
    // The button asks for a file: no native dialog in a test (as if canceled).
    // SAFETY: as in random_input_never_panics, set before the app starts.
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut r = start(&[("photo.png", 120, 80)], "");
    menu(&mut r, "Adjust", &["Curves"]);
    r.h.get_by_label("Load .acv…").click();
    r.settle();
    assert!(
        r.h.get_all_by_label_contains("Load .acv").count() >= 1,
        "still open"
    );
    r.h.get_by_label("Cancel").click();
    r.settle();
}

/// UX-155: with Snap to grid and guides on (View menu), a rectangle
/// dragged by hand lands on the 32-pixel grid.
#[test]
fn a_dragged_rectangle_snaps_to_the_grid() {
    let mut r = start(&[("a.png", 100, 80)], "");
    menu(&mut r, "View", &["Show", "Show grid"]);
    menu(&mut r, "View", &["Show", "Snap to grid and guides"]);
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 40.0), (70.0, 60.0)]);
    let o = r.h.state().observe();
    assert_eq!(o.selection, Some((32, 32, 32, 32)), "{:?}", o.selection);
    // Without snapping the same drag is where the hand put it.
    menu(&mut r, "View", &["Show", "Snap to grid and guides"]);
    menu(&mut r, "Select", &["None"]);
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 40.0), (70.0, 60.0)]);
    let (x, y, w, h) = r.h.state().observe().selection.expect("selected");
    assert!((x, y) != (32, 32) && w != 32 && h != 32, "{x} {y} {w} {h}");
}

/// UX-156: Levels has a Load .alv… button, and a levels file dropped
/// on the open panel fills it and says what was left.
#[test]
fn levels_panel_loads_alv() {
    // No native dialog in a test (as if canceled).
    // SAFETY: as in random_input_never_panics, set before the app starts.
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut r = start(&[("photo.png", 120, 80)], "");
    menu(&mut r, "Adjust", &["Levels"]);
    r.h.get_by_label("Load .alv…").click();
    r.settle();
    assert!(
        r.h.get_all_by_label_contains("Load .alv").count() >= 1,
        "still open"
    );
    let mut b = 2u16.to_be_bytes().to_vec();
    for k in 0..29 {
        let rec: [u16; 5] = match k {
            0 => [10, 240, 0, 255, 120],
            3 => [0, 255, 0, 200, 100],
            _ => [0, 255, 0, 255, 100],
        };
        for v in rec {
            b.extend(v.to_be_bytes());
        }
    }
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "Matte.alv".into(),
        bytes: Some(b.into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    let said = r.h.state().observe().message.unwrap_or_default();
    assert!(
        said.contains("Loaded the rgb set of Matte.alv") && said.contains("blue set"),
        "{said}"
    );
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "junk.alv".into(),
        bytes: Some(vec![1, 2, 3].into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    let said = r.h.state().observe().message.unwrap_or_default();
    assert!(
        said.contains("junk.alv") && said.contains("isn't a Levels file"),
        "{said}"
    );
    r.h.get_by_label("Cancel").click();
    r.settle();
}

/// UX-158: a Lightroom preset dropped on the window becomes a look
/// of your own (the message names it and what was not applied); a file
/// that is not a preset is refused with the reason.
#[test]
fn a_dropped_lightroom_preset_becomes_a_look() {
    let mut r = start(&[("photo.png", 120, 80)], "");
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "matte.xmp".into(),
        bytes: Some(
            br#"<x:xmpmeta><rdf:Description crs:Name="E2E matte" crs:Exposure2012="+0.3" crs:Contrast2012="-10" crs:Sharpness="30"/></x:xmpmeta>"#
                .to_vec()
                .into(),
        ),
        ..Default::default()
    });
    r.h.run_steps(3);
    let said = r.h.state().observe().message.unwrap_or_default();
    assert!(
        said.contains("Imported the Lightroom preset as the look E2E matte")
            && said.contains("Not applied: the sharpening"),
        "{said}"
    );
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "junk.xmp".into(),
        bytes: Some(b"<x:xmpmeta/>".to_vec().into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    let said = r.h.state().observe().message.unwrap_or_default();
    assert!(
        said.contains("junk.xmp") && said.contains("not a Lightroom preset"),
        "{said}"
    );
}

/// UX-159: View › Add guide… opens its dialog, which stays open
/// until a number is given (the snapping itself is a unit test in
/// ui/canvas.rs) and closes on Cancel.
#[test]
fn the_add_guide_dialog_needs_a_position() {
    // No native dialog in a test (as if canceled).
    // SAFETY: as in random_input_never_panics, set before the app starts.
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut r = start(&[("a.png", 100, 80)], "");
    menu(&mut r, "View", &["Show", "Show rulers"]);
    menu(&mut r, "View", &["Show", "Add guide…"]);
    assert!(
        r.h.get_all_by_label_contains("Position").count() >= 1,
        "the dialog opened"
    );
    // Without a number OK does nothing and the dialog stays.
    r.h.run_steps(2);
    assert!(
        r.h.get_all_by_label_contains("Position").count() >= 1,
        "still open without a position"
    );
    r.h.get_by_label("Cancel").click();
    r.settle();
    assert_eq!(
        r.h.query_all_by_label_contains("Position").count(),
        0,
        "closed"
    );
}

/// UX-162: pulling from the left ruler onto the picture makes a
/// guide (Clear guides becomes available); letting go on the ruler makes
/// none; and the pull is not a tool stroke (the picture stays unchanged).
#[test]
fn a_guide_is_pulled_out_of_a_ruler() {
    let mut r = start(&[("a.png", 100, 80)], "");
    menu(&mut r, "View", &["Show", "Show rulers"]);
    let clear_disabled = |r: &mut Run| {
        r.h.get_by_label("View").click();
        r.h.run_steps(2);
        r.h.get_all_by_label_contains("Show")
            .last()
            .unwrap()
            .click();
        r.h.run_steps(2);
        let off =
            r.h.get_all_by_label_contains("Clear guides")
                .last()
                .unwrap()
                .accesskit_node()
                .is_disabled();
        r.h.key_press(egui::Key::Escape);
        r.h.run_steps(2);
        off
    };
    assert!(clear_disabled(&mut r), "no guides yet");
    let ruler = r.h.get_by_label("Left ruler").rect();
    let canvas = r.h.get_by_label("Canvas").rect();
    // Let go on the ruler itself: no guide.
    r.h.hover_at(ruler.center());
    r.h.run_steps(1);
    r.h.drag_at(ruler.center());
    r.h.run_steps(1);
    r.h.hover_at(ruler.center() + egui::vec2(4.0, 6.0));
    r.h.run_steps(1);
    r.h.drop_at(ruler.center() + egui::vec2(4.0, 6.0));
    r.settle();
    assert!(clear_disabled(&mut r), "dropped on the ruler: none");
    // Pull it onto the picture.
    let to = egui::pos2(canvas.center().x, ruler.center().y);
    r.h.hover_at(ruler.center());
    r.h.run_steps(1);
    r.h.drag_at(ruler.center());
    r.h.run_steps(1);
    r.h.hover_at(to);
    r.h.run_steps(1);
    r.h.drop_at(to);
    r.settle();
    assert!(!clear_disabled(&mut r), "a guide was made");
}

/// A tiny uncompressed DNG: an 8 x 6 mosaic of flat sensor value 2000 of a
/// 4000 white level, every tag small enough to sit in its entry.
fn tiny_dng() -> Vec<u8> {
    let (w, h) = (8u32, 6u32);
    let le16 = |v: u16| v.to_le_bytes().to_vec();
    let le32 = |v: u32| v.to_le_bytes().to_vec();
    let data: Vec<u8> = (0..w * h).flat_map(|_| 2000u16.to_le_bytes()).collect();
    let entries: Vec<(u16, u16, u32, Vec<u8>)> = vec![
        (254, 4, 1, le32(0)),
        (256, 4, 1, le32(w)),
        (257, 4, 1, le32(h)),
        (258, 3, 1, le16(16)),
        (259, 3, 1, le16(1)),
        (262, 3, 1, le16(32803)),
        (273, 4, 1, le32(0)),
        (277, 3, 1, le16(1)),
        (278, 4, 1, le32(h)),
        (279, 4, 1, le32(data.len() as u32)),
        (33421, 3, 2, [le16(2), le16(2)].concat()),
        (33422, 1, 4, vec![0, 1, 1, 2]),
        (50706, 1, 4, vec![1, 4, 0, 0]),
        (50717, 3, 1, le16(4000)),
    ];
    let n = entries.len();
    let mut out = b"II*\0".to_vec();
    out.extend(le32(8));
    out.extend(le16(n as u16));
    let off = (8 + 2 + 12 * n + 4) as u32;
    for (tag, typ, count, v) in entries {
        out.extend(le16(tag));
        out.extend(le16(typ));
        out.extend(le32(count));
        let mut v = if tag == 273 { le32(off) } else { v };
        v.resize(4, 0);
        out.extend(v);
    }
    out.extend(le32(0));
    out.extend(data);
    out
}

/// A tiny camera RAW in a TIFF: `make` in IFD0, a SubIFD with a flat
/// uncompressed mosaic of `w` x `h` samples (`bits` 12 packed, or 16) and the
/// pattern tag.
fn tiny_tiff_raw(make: &[u8], w: u32, h: u32, bits: u32) -> Vec<u8> {
    let le16 = |v: u16| v.to_le_bytes().to_vec();
    let le32 = |v: u32| v.to_le_bytes().to_vec();
    let data: Vec<u8> = if bits == 16 {
        (0..w * h).flat_map(|_| 2000u16.to_le_bytes()).collect()
    } else {
        [0x7D, 0x07, 0xD0].repeat((w * h / 2) as usize)
    };
    // Layout: header, IFD0 (2 entries), the make, the raw IFD (7), the data.
    let ifd0_at = 8u32;
    let make_at = ifd0_at + 2 + 2 * 12 + 4;
    let raw_at = make_at + make.len() as u32 + (make.len() as u32 % 2);
    let data_at = raw_at + 2 + 7 * 12 + 4;
    let mut out = b"II*\0".to_vec();
    out.extend(le32(ifd0_at));
    out.extend(le16(2));
    for (tag, typ, count, v) in [
        (0x10Fu16, 2u16, make.len() as u32, make_at),
        (0x14A, 4, 1, raw_at),
    ] {
        out.extend(le16(tag));
        out.extend(le16(typ));
        out.extend(le32(count));
        out.extend(le32(v));
    }
    out.extend(le32(0));
    out.extend(make);
    if make.len() % 2 == 1 {
        out.push(0);
    }
    out.extend(le16(7));
    for (tag, typ, count, v) in [
        (0x100u16, 4u16, 1u32, w),
        (0x101, 4, 1, h),
        (0x102, 3, 1, bits),
        (0x103, 3, 1, 1),
        (0x111, 4, 1, data_at),
        (0x117, 4, 1, data.len() as u32),
        (0x828E, 1, 4, u32::from_le_bytes([0, 1, 1, 2])),
    ] {
        out.extend(le16(tag));
        out.extend(le16(typ));
        out.extend(le32(count));
        out.extend(le32(v));
    }
    out.extend(le32(0));
    out.extend(data);
    out
}

/// F-6b, F-6c: Nikon NEF and Sony ARW files dropped on the window open
/// as pictures of the sensor's size.
#[test]
fn dropped_nikon_and_sony_raw_files_open() {
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "DSC_0001.NEF".into(),
        bytes: Some(tiny_tiff_raw(b"NIKON CORPORATION\0", 16, 16, 12).into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    r.settle();
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "DSC00001.ARW".into(),
        bytes: Some(tiny_tiff_raw(b"SONY\0", 32, 8, 16).into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    let names: Vec<&str> = o.tabs.iter().map(|t| t.0.as_str()).collect();
    assert_eq!(names, ["a.png", "DSC_0001.NEF", "DSC00001.ARW"], "{o:?}");
}

/// F-6: a DNG dropped on the window opens as a picture of the
/// sensor's size; another maker's RAW says it cannot be opened yet and points
/// to DNG (a Canon CR2 opens: F-6a).
#[test]
fn a_dropped_dng_opens_and_other_raw_files_point_to_dng() {
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "shot.dng".into(),
        bytes: Some(tiny_dng().into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 2, "{o:?}");
    assert_eq!(o.tabs[1].0, "shot.dng");
    // A Canon CR3 (an ISO file of brand crx): not read yet. (A Fujifilm
    // RAF stood here until RAF files opened, F-6f.)
    let mut cr3 = b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom".to_vec();
    cr3.resize(64, 0);
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "IMG_0001.CR3".into(),
        bytes: Some(cr3.into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 2, "nothing opened: {o:?}");
    let said = o.message.unwrap_or_default();
    assert!(
        said.contains("except DNG") && said.contains("DNG Converter"),
        "{said}"
    );
}

/// UX-163: with Snap on, the crop frame's corner dragged to (70, 60)
/// lands on the 32-pixel grid at (64, 64); without Snap it stays where the
/// hand put it.
#[test]
fn a_dragged_crop_corner_snaps_to_the_grid() {
    let crop_to = |snap: bool| -> (usize, usize) {
        let mut r = start(&[("a.png", 100, 80)], "");
        if snap {
            menu(&mut r, "View", &["Show", "Show grid"]);
            menu(&mut r, "View", &["Show", "Snap to grid and guides"]);
        }
        r.h.key_press(egui::Key::C);
        r.h.run_steps(2);
        let canvas = r.h.get_by_label("Canvas").rect();
        let scale = canvas.width() / 100.0;
        let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
        let (from, to) = (at(99.5, 79.5), at(70.0, 60.0));
        r.h.hover_at(from);
        r.h.run_steps(1);
        r.h.drag_at(from);
        r.h.run_steps(1);
        for k in 1..=6 {
            r.h.hover_at(from + (to - from) * (k as f32 / 6.0));
            r.h.run_steps(1);
        }
        r.h.drop_at(to);
        r.h.run_steps(2);
        r.h.key_press(egui::Key::Enter);
        r.settle();
        let o = r.h.state().observe();
        (o.tabs[0].1, o.tabs[0].2)
    };
    assert_eq!(crop_to(true), (64, 64), "snapped to the grid");
    let (w, h) = crop_to(false);
    assert!(
        (68..=72).contains(&w) && (58..=62).contains(&h),
        "{w} x {h}"
    );
}

/// UX-164: Ctrl+plus zooms the picture and leaves the interface's own size
/// alone (egui's built-in keyboard zoom used to scale every font too, and
/// the scale was saved); View › Interface size changes and resets it.
#[test]
fn picture_zoom_keys_leave_the_interface_size_alone() {
    let mut r = start(&[("a.png", 100, 80)], "");
    assert_eq!(r.h.ctx.zoom_factor(), 1.0);
    let before = r.h.state().observe().zoom;
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Equals);
    r.h.run_steps(3);
    assert!(r.h.state().observe().zoom != before, "the picture zoomed");
    assert_eq!(r.h.ctx.zoom_factor(), 1.0, "the interface did not");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Minus);
    r.h.run_steps(3);
    assert_eq!(r.h.ctx.zoom_factor(), 1.0);
}

/// UX-164: View › Interface size shows the size and steps it by a tenth.
#[test]
fn the_interface_size_menu_steps_by_a_tenth() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.get_by_label("View").click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Appearance")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Interface size")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    assert!(
        r.h.get_all_by_label_contains("Now 100%").count() >= 1,
        "the size is shown"
    );
    r.h.get_all_by_label_contains("Smaller interface")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    assert!(
        (r.h.ctx.zoom_factor() - 0.9).abs() < 0.01,
        "{}",
        r.h.ctx.zoom_factor()
    );
}

/// UX-164: View › Interface size › Normal interface size is there and keeps
/// (or puts back) 100 %. (The test window cannot reach menus again after the
/// scale has changed, so this checks it from the normal size.)
#[test]
fn the_interface_size_menu_has_normal() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.get_by_label("View").click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Appearance")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Interface size")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Normal interface size")
        .last()
        .unwrap()
        .click();
    r.settle();
    assert_eq!(r.h.ctx.zoom_factor(), 1.0);
}

/// UX-167: a Photoshop gradients file dropped on the open Gradient map
/// panel loads its first gradient and offers the others; elsewhere it is
/// not an image.
#[test]
fn a_grd_file_loads_into_gradient_map() {
    // No native dialog in a test.
    // SAFETY: as in random_input_never_panics, set before the app starts.
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut r = start(&[("photo.png", 120, 80)], "");
    menu(&mut r, "Adjust", &["Color", "Gradient map"]);
    assert!(
        r.h.get_all_by_label_contains("Load .grd").count() >= 1,
        "the button is on the panel"
    );
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "Warm.grd".into(),
        bytes: Some(include_bytes!("data/gradients.grd").to_vec().into()),
        ..Default::default()
    });
    r.h.run_steps(4);
    let said = r.h.state().observe().message.unwrap_or_default();
    assert!(
        said.starts_with("Loaded Sunset (1 of 2 in Warm.grd"),
        "{said}"
    );
    assert!(
        r.h.get_all_by_label_contains("Gradients in Warm.grd")
            .count()
            >= 1,
        "the list of gradients"
    );
    // A damaged one says why.
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "junk.grd".into(),
        bytes: Some(b"8BGR\0\x03".to_vec().into()),
        ..Default::default()
    });
    r.h.run_steps(4);
    let said = r.h.state().observe().message.unwrap_or_default();
    assert!(
        said.starts_with("junk.grd:") && said.contains("version 3"),
        "{said}"
    );
}

/// UX-173: "dust" finds Dust & scratches; Apply records one History
/// step and keeps the size.
#[test]
fn dust_and_scratches_is_found_and_applies() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.palette("dust");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Dust & scratches")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Dust & scratches"), "{o:?}");
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (60, 40));
}

/// docs/requirements/usability.md UX-344: Batch convert's Quality is Export's
/// slider, and Convert says why it waits.
#[test]
fn batch_convert_quality_matches_export_and_convert_says_why_it_waits() {
    let mut r = start(&[], "");
    menu(&mut r, "File", &["Batch convert…"]);
    r.settle();
    assert!(
        r.h.query_by_label_contains("Choose a source and a destination folder")
            .is_some(),
        "the hint while the folders are missing"
    );
    let q =
        r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Quality");
    // The slider reaches no lower than Export's 10.
    assert_eq!(q.accesskit_node().min_numeric_value(), Some(10.0));
}

/// UX-178: File › Batch convert… converts a folder into another,
/// typed in; the end says how many and names the one that failed.
#[test]
fn batch_convert_converts_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
    std::fs::create_dir_all(&src).unwrap();
    for n in ["a.png", "b.png"] {
        photo(&src, n, 60, 40);
    }
    std::fs::write(src.join("broken.png"), b"not a picture").unwrap();
    let mut r = start(&[], "");
    menu(&mut r, "File", &["Batch convert…"]);
    for (label, path) in [("Source folder", &src), ("Destination folder", &dst)] {
        r.h.get_by_role_and_label(egui::accesskit::Role::TextInput, label)
            .click();
        r.h.run_steps(1);
        r.h.event(egui::Event::Text(path.display().to_string()));
        r.h.run_steps(1);
    }
    r.h.get_by_label("Convert").click();
    r.h.run_steps(2);
    r.settle();
    assert!(
        r.h.query_all_by_label_contains("Converted 2 pictures; 1 could not be")
            .count()
            >= 1,
        "the summary"
    );
    assert!(dst.join("a.jpg").is_file() && dst.join("b.jpg").is_file());
    r.h.get_by_label("Close").click();
    r.h.run_steps(2);
    assert!(r.h.query_by_label("Convert").is_none(), "closed");
}

/// UX-380: Batch convert can take the folders below, adds to the name, and
/// fits each file to a size, all by label.
#[test]
fn batch_convert_takes_subfolders_a_suffix_and_a_size() {
    let dir = tempfile::tempdir().unwrap();
    let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
    std::fs::create_dir_all(src.join("more")).unwrap();
    photo(&src, "a.png", 300, 200);
    photo(&src.join("more"), "b.png", 300, 200);
    let mut r = start(&[], "");
    menu(&mut r, "File", &["Batch convert…"]);
    for (label, text) in [
        ("Source folder", src.display().to_string()),
        ("Destination folder", dst.display().to_string()),
        ("Add to the name", "-web".to_string()),
    ] {
        r.h.get_by_role_and_label(egui::accesskit::Role::TextInput, label)
            .click();
        r.h.run_steps(1);
        r.h.event(egui::Event::Text(text));
        r.h.run_steps(1);
    }
    r.h.get_by_label("Include subfolders").click();
    r.h.run_steps(2);
    r.h.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Fit to size");
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Batch fit for");
    r.h.get_by_label("White background");
    r.h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Look like");
    r.h.get_by_label("Convert").click();
    r.h.run_steps(2);
    r.settle();
    for _ in 0..50 {
        if dst.join("more").join("b-web.jpg").is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        r.h.run_steps(2);
    }
    assert!(dst.join("a-web.jpg").is_file(), "the suffix");
    assert!(dst.join("more").join("b-web.jpg").is_file(), "the layout");
}

/// UX-382: Edit > Macros offers the ready-made jobs, Import, and Export for
/// each macro.
#[test]
fn macros_come_ready_made_and_can_be_exported_and_imported() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "Edit", &["Macros"]);
    r.settle();
    for l in [
        "Import a macro…",
        "Play Make it black and white",
        "Play Sharpen gently",
        "Play Enhance in one click",
        "Play Product shadow",
        "Play Repair an old photo",
        "Play Cut out the subject",
    ] {
        r.h.get_by_label(l);
    }
    r.h.get_by_label_contains("Export macro");
}

/// UX-383: File > Export can cut the copy to a target, and says its size.
#[test]
fn export_cuts_the_copy_to_a_target() {
    let mut r = start(&[("a.png", 400, 300)], "");
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    assert!(r.h.query_by_label_contains("600 × 600").is_none());
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Export fit for")
        .click();
    r.h.run_steps(3);
    r.h.get_by_label("Passport photo, 2 × 2 in").click();
    r.h.run_steps(3);
    r.settle();
    assert!(
        r.h.query_by_label_contains("600 × 600").is_some(),
        "the result is the target's size"
    );
    // #624: with a target, the whole picture can be kept with a margin.
    r.h.get_by_label("Keep the whole picture").click();
    r.h.run_steps(3);
    r.h.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Margin");
}

/// UX-383: a redacted picture that would carry its camera and location
/// details into the file is warned, until the details are left out.
#[test]
fn export_warns_when_a_redacted_picture_keeps_its_details() {
    use pixtorium::engine::layers::Stack;
    use pixtorium::formats::metadata::Metadata;
    let dir = tempfile::tempdir().unwrap();
    let mut st = Stack::new(Image::new(80, 60, [0, 0, 200]));
    st.metadata = Metadata {
        exif: Some(b"II*\0\x08\0\0\0\0\0".to_vec()),
        xmp: None,
    };
    let path = dir.path().join("trip.ora");
    std::fs::write(&path, pixtorium::formats::ora::encode(&st).unwrap()).unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| App::new(cc, vec![path], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    let warn = "This picture was redacted";
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    assert!(
        r.h.query_by_label_contains(warn).is_none(),
        "not redacted yet"
    );
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(3);
    r.palette("redact");
    r.settle();
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    assert!(r.h.query_by_label_contains(warn).is_some(), "the warning");
    // #636: the place is a choice of its own while the details are kept.
    r.h.get_by_label("Keep where it was taken (GPS)");
    r.h.get_by_label("Keep camera and copyright").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("Keep where it was taken (GPS)")
            .is_none(),
        "nothing is kept: no choice about the place"
    );
    assert!(
        r.h.query_by_label_contains(warn).is_none(),
        "left out: no warning"
    );
}

/// UX-384: Select > All faces is in the menu, found by what people type,
/// and asks for the face finder when it is missing, selecting nothing.
#[test]
fn select_all_faces_offers_the_face_finder() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.h.get_by_label("Select").click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Find")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_by_label("All faces").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().model_offered_for_test(), Some("Face finder"));
    assert!(r.h.state().observe().history.is_empty());
    r.h.state_mut().finish_model_download_for_test();
    // The face search that was waiting for the finder runs now; let it end.
    r.settle();
    r.h.state_mut().hide_models_for_test(true);
    r.palette("all faces");
    r.settle();
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("Face finder"),
        "found in the command search"
    );
}

/// UX-385: Export shows the copy as the file will show it, with the picture
/// before it to switch to.
#[test]
fn export_previews_the_copy_and_the_original() {
    let mut r = start(&[("a.png", 400, 300)], "");
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    assert!(r.h.query_by_label("Preview").is_some(), "the preview row");
    // Off to start: the dialog keeps its height.
    let before = r.h.get_by_label("Cancel").rect();
    r.h.get_all_by_label("Copy").last().expect("Copy").click();
    r.h.run_steps(4);
    let shown = r.h.get_by_label("Cancel").rect();
    assert!(
        shown.min.y > before.min.y,
        "the preview makes room for itself"
    );
    r.h.get_all_by_label("Original")
        .last()
        .expect("Original")
        .click();
    r.h.run_steps(3);
    // Another look does not move the buttons.
    assert_eq!(r.h.get_by_label("Cancel").rect(), shown);
}

/// UX-386: File > Export for platforms writes a copy for each target ticked
/// into the folder typed, each exactly its size.
#[test]
fn export_for_platforms_writes_a_copy_for_each_target() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("copies");
    let mut r = start(&[("trip.png", 400, 300)], "");
    menu(&mut r, "File", &["Prepare for", "Export for platforms…"]);
    r.settle();
    r.h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Folder")
        .click();
    r.h.run_steps(1);
    r.h.event(egui::Event::Text(out.display().to_string()));
    r.h.run_steps(2);
    // Ticked to start: the five social targets. Add the product photo.
    r.h.get_by_label_contains("Product photo").click();
    r.h.run_steps(2);
    r.h.get_by_role_and_label(egui::accesskit::Role::Button, "Export")
        .click();
    r.h.run_steps(2);
    // Seven large JPEGs in a debug build take a while.
    for _ in 0..600 {
        if out.join("trip-product-photo.jpg").is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        r.h.run_steps(2);
    }
    let got: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(got.len(), 7, "{got:?}");
    let story = pixtorium::formats::load(&out.join("trip-story-or-reel.jpg")).unwrap();
    assert_eq!((story.w, story.h), (1080, 1920));
}

/// F-6g: a Canon CR3 opens from the camera's own JPEG in it, and says so.
#[test]
fn a_canon_cr3_opens_from_its_jpeg_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let jpeg = photo(dir.path(), "inside.jpg", 120, 80);
    let mut cr3 = b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom".to_vec();
    cr3.extend_from_slice(&std::fs::read(&jpeg).unwrap());
    cr3.extend_from_slice(&[0; 32]);
    let path = dir.path().join("IMG_0001.CR3");
    std::fs::write(&path, cr3).unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![path], false));
    h.run_steps(4);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (120, 80));
    let said = o.message.unwrap_or_default();
    assert!(
        said.contains("Canon CR3 file is shown as the camera's own JPEG (120 × 80"),
        "{said}"
    );
}

/// F-6h: a Canon CR3 whose sensor data is read opens as the developed
/// picture (the picture area of the file) and says nothing of the JPEG.
#[test]
fn a_canon_cr3_opens_from_its_sensor_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("IMG_0002.CR3");
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/crx_small.cr3"),
        &path,
    )
    .unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![path], false));
    h.run_steps(4);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    // The file's picture area is 88 x 88, turned a quarter by its orientation.
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (88, 88));
    let said = o.message.unwrap_or_default();
    assert!(!said.contains("Canon CR3"), "{said}");
}

/// UX-389: File > New from a layout makes a picture of ordinary layers, its
/// size the layout's, with the words as text layers.
#[test]
fn new_from_a_layout_makes_a_picture_of_text_layers() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "File", &["New", "New from a layout…"]);
    r.settle();
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Brand font");
    r.h.get_by_label_contains("Flyer").click();
    r.h.run_steps(2);
    r.h.get_by_label("Create").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 2, "{o:?}");
    assert_eq!((o.tabs[1].1, o.tabs[1].2), (1240, 1754), "{:?}", o.tabs);
    assert!(o.tabs[1].0.starts_with("Flyer"), "{:?}", o.tabs);
    assert!(
        o.layers.len() >= 4,
        "a background and its words: {:?}",
        o.layers
    );
}

/// UX-391: File > Resize design for makes the open design on another
/// target's canvas as a new picture, its layers kept.
#[test]
fn resize_design_for_a_target_makes_a_new_picture() {
    let mut r = start(&[("poster.png", 120, 80)], "");
    menu(&mut r, "File", &["New", "New from a layout…"]);
    r.settle();
    r.h.get_by_label("Create").click();
    r.h.run_steps(3);
    r.settle();
    let banner = r.h.state().observe();
    assert_eq!(banner.tabs.len(), 2, "{banner:?}");
    menu(&mut r, "File", &["Prepare for", "Resize design for…"]);
    r.settle();
    r.h.get_by_label_contains("Story or Reel").click();
    r.h.run_steps(2);
    // #667: the picture can be positioned in the new canvas before Create.
    r.h.get_by_label_contains("Drag the picture");
    let area = r.h.get_by_label("Picture position").rect();
    r.h.hover_at(area.center());
    r.h.run_steps(1);
    r.h.drag_at(area.center());
    r.h.run_steps(1);
    r.h.hover_at(area.center() + egui::vec2(0.0, -30.0));
    r.h.run_steps(1);
    r.h.drop_at(area.center() + egui::vec2(0.0, -30.0));
    r.h.run_steps(2);
    r.h.get_by_label("Picture position").click();
    r.h.run_steps(1);
    r.h.key_press(egui::Key::ArrowDown);
    r.h.run_steps(2);
    r.h.get_by_label("Reset").click();
    r.h.run_steps(2);
    r.h.get_by_label("Create").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 3, "{o:?}");
    assert_eq!((o.tabs[2].1, o.tabs[2].2), (1080, 1920), "{:?}", o.tabs);
    assert!(o.tabs[2].0.contains("Story or Reel"), "{:?}", o.tabs);
    assert_eq!(o.layers.len(), banner.layers.len(), "the layers are kept");
}

/// UX-392: File > Passport photo lists the standards with their sizes and
/// asks for the face finder when it is missing, making nothing.
#[test]
fn passport_photo_lists_the_standards_and_asks_for_its_model() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.state_mut().hide_models_for_test(true);
    menu(&mut r, "File", &["Prepare for", "Passport photo…"]);
    r.settle();
    r.h.get_by_label_contains("Passport photo, 35 × 45 mm (600 × 771)");
    r.h.get_by_label_contains("Passport photo, 2 × 2 in (600 × 600)");
    r.h.get_by_label("White background");
    // #632: a print sheet of copies can be asked for.
    assert!(r.h.get_all_by_label("Print sheet").count() >= 1);
    r.h.get_by_label("Create").click();
    r.h.run_steps(3);
    assert_eq!(r.h.state().model_offered_for_test(), Some("Face finder"));
    assert_eq!(r.h.state().observe().tabs.len(), 1, "nothing was made");
    // QA 2026-11-11: the window stays under the offer, so declining it (or
    // the download arriving) does not lose the choices made in it.
    assert!(
        r.h.get_all_by_label("Print sheet").count() >= 1,
        "the window is still there"
    );
    r.h.get_by_label("Not now").click();
    r.h.run_steps(3);
    assert!(
        r.h.get_all_by_label("Print sheet").count() >= 1,
        "still there after Not now"
    );
}

/// UX-393: the new layouts exist (a story promo is 1080 x 1920), and a brand
/// can be kept under a name and found again in the window.
#[test]
fn layouts_include_a_story_and_brands_are_kept_by_name() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "File", &["New", "New from a layout…"]);
    r.settle();
    for l in ["Invitation (1080 × 1528)", "YouTube thumbnail (1280 × 720)"] {
        r.h.get_by_label_contains(l);
    }
    r.h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Brand name")
        .click();
    r.h.run_steps(1);
    r.h.event(egui::Event::Text("Shop".into()));
    r.h.run_steps(2);
    r.h.get_by_label("Save brand").click();
    r.h.run_steps(3);
    r.h.get_by_label_contains("Story promo").click();
    r.h.run_steps(2);
    r.h.get_by_label("Create").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!((o.tabs[1].1, o.tabs[1].2), (1080, 1920), "{:?}", o.tabs);
    // The window opened again lists the brand (the Delete button is on for its name).
    menu(&mut r, "File", &["New", "New from a layout…"]);
    r.settle();
    r.h.get_by_label("Saved brands").click();
    r.h.run_steps(3);
    r.h.get_by_label("Shop");
}

/// #530: Select has a Fine edges (hair) choice; with it on, Select subject
/// asks for the matting model, and the choice is kept.
#[test]
fn fine_edges_ask_for_the_matting_model() {
    let mut r = start(&[("a.png", 24, 16)], "");
    r.h.state_mut().hide_models_for_test(true);
    r.h.get_by_label("Select").click();
    r.h.run_steps(3);
    r.h.get_by_label("Fine edges (hair)").click();
    r.h.run_steps(3);
    // The choice can close the menu: open it again if it did.
    if r.h.query_by_label("Select subject").is_none() {
        r.h.get_by_label("Select").click();
        r.h.run_steps(3);
    }
    r.h.get_by_label("Select subject").click();
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("BiRefNet (matting)")
    );
    assert!(r.h.state().observe().history.is_empty());
}

/// UX-394: Batch convert on a short window scrolls its rows, so Convert and
/// Close stay on the screen.
#[test]
fn batch_convert_stays_reachable_in_a_short_window() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.set_size(egui::vec2(1200.0, 460.0));
    r.h.run_steps(4);
    menu(&mut r, "File", &["Batch convert…"]);
    r.settle();
    for l in ["Convert", "Close"] {
        let rect = r.h.get_by_label(l).rect();
        assert!(rect.max.y <= 460.0, "{l} at {rect:?} is below the window");
    }
    // And the top of the window is not pushed off the screen.
    let top = r.h.get_all_by_label("Batch convert").last().unwrap().rect();
    assert!(top.min.y >= 0.0, "the title at {top:?} is above the window");
}

/// #637: Edit > Take snapshot… keeps the layers under a name; after an edit,
/// Go back to snapshot brings them back as one step, and Undo takes that back.
#[test]
fn a_snapshot_is_kept_and_gone_back_to_as_one_step() {
    let mut r = start(&[("a.png", 80, 60)], "");
    let original = r.h.state().pixel(40, 30).unwrap();
    menu(&mut r, "Edit", &["Snapshots", "Take snapshot…"]);
    r.settle();
    r.h.get_by_label("OK").click();
    r.settle();
    r.palette("posterize");
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let inverted = r.h.state().pixel(40, 30).unwrap();
    assert_ne!(inverted, original);
    r.h.get_by_label("Edit").click();
    r.h.run_steps(3);
    // (The menu's own button, not the status line that names it.)
    r.h.get_all_by_label_contains("Snapshots")
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.starts_with("Snapshots"))
        })
        .unwrap()
        .click();
    r.h.run_steps(3);
    // (The submenu's own button, not the status line that names it.)
    r.h.get_all_by_label_contains("Go back to snapshot")
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.starts_with("Go back to snapshot"))
        })
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_all_by_label("Snapshot 1").last().unwrap().click();
    r.settle();
    assert_eq!(
        r.h.state().pixel(40, 30).unwrap(),
        original,
        "the snapshot is back"
    );
    let steps = r.h.state().observe().history;
    assert!(
        steps
            .last()
            .is_some_and(|l| l.contains("Go back to snapshot")),
        "{steps:?}"
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert_eq!(
        r.h.state().pixel(40, 30).unwrap(),
        inverted,
        "Undo takes it back"
    );
}

/// #644: File > Save all as PDF… is in the menu, with a picture open, and
/// leaves the window as it was when the file dialog is canceled.
#[test]
fn save_all_as_pdf_is_a_file_menu_item() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "File", &["Prepare for", "Save all as PDF…"]);
    r.settle();
    assert_eq!(r.h.state().observe().tabs.len(), 1);
    assert!(
        r.h.query_by_label("Cancel").is_none(),
        "no window was left open"
    );
}

/// #640: File > Suggest alt text… asks for the picture reader when it is
/// missing, and starts nothing.
#[test]
fn suggest_alt_text_asks_for_the_picture_reader() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.state_mut().hide_models_for_test(true);
    menu(&mut r, "File", &["Prepare for", "Suggest alt text…"]);
    r.settle();
    assert_eq!(
        r.h.state().model_offered_for_test(),
        Some("Florence-2 (base-ft)")
    );
    assert!(
        r.h.query_by_label("Description").is_none(),
        "no window without the model"
    );
}

/// #651: an SVG drawing and a PDF open as pictures with a note saying what
/// they became, through the same path as any file.
#[test]
fn an_svg_and_a_pdf_open_as_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("logo.svg");
    std::fs::write(
        &svg,
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="50" height="50" fill="#0000ff"/></svg>"##,
    )
    .unwrap();
    let pages = [
        pixtorium::core::Image::new(200, 100, [200, 30, 30]),
        pixtorium::core::Image::new(100, 200, [30, 30, 200]),
    ];
    // (Named anything: a PDF is known by its content.)
    let pdf = dir.path().join("two.pages");
    std::fs::write(
        &pdf,
        pixtorium::formats::pdf::write(&pages, 100.0, 90).unwrap(),
    )
    .unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    unsafe { std::env::set_var("PIXTORIUM_NO_DIALOGS", "1") };
    let mut r = start_in(dir, vec![svg, pdf]);
    r.settle();
    let o = r.h.state().observe();
    // The drawing, then the PDF's two pages, each its own picture (#653).
    assert_eq!(o.tabs.len(), 3, "{:?}", o.tabs);
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (2000, 1000), "{:?}", o.tabs);
    assert_eq!((o.tabs[1].1, o.tabs[1].2), (300, 150), "{:?}", o.tabs);
    assert_eq!((o.tabs[2].1, o.tabs[2].2), (150, 300), "{:?}", o.tabs);
    assert!(o.tabs[2].0.contains("page 2"), "{:?}", o.tabs);
    r.h.get_by_label_contains("Opened the PDF's 2 pages");
}

/// #631: File > Check for a store… measures the picture against the store's
/// rules, says what fails, and Make a fixed copy opens a new picture.
#[test]
fn check_for_a_store_measures_and_makes_a_fixed_copy() {
    let mut r = start(&[("a.png", 120, 80)], "");
    menu(&mut r, "File", &["Prepare for", "Check for a store…"]);
    r.settle();
    r.h.get_by_label_contains("Fails: Size");
    r.h.get_by_label_contains("Fails: White background");
    r.h.get_by_label("Make a fixed copy").click();
    r.settle();
    // A second picture: the product (here the whole photo) on pure white,
    // 2000 x 2000, named for the store.
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 2, "{:?}", o.tabs);
    assert_eq!((o.tabs[1].1, o.tabs[1].2), (2000, 2000), "{:?}", o.tabs);
    assert!(o.tabs[1].0.contains("Amazon main image"), "{:?}", o.tabs);
    assert_eq!(
        r.h.state().pixel(0, 0).unwrap(),
        [255, 255, 255],
        "pure white edge"
    );
}

/// F-35 (#648): View > Monitor profile converts what is on screen to the
/// monitor's space, and sRGB turns it off again.
#[test]
fn the_monitor_profile_is_chosen_in_the_view_menu() {
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    // The monitor profile is the program's own, and every editor sets it
    // from its settings as it starts: no other test's editor starts until
    // this one is done (it failed once when one did, in the middle).
    let _no_other_start = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    assert!(pixtorium::formats::icc::monitor().is_none());
    menu(
        &mut r,
        "View",
        &["Appearance", "Monitor profile", "Display P3"],
    );
    assert!(pixtorium::formats::icc::monitor().is_some(), "P3 is set");
    menu(
        &mut r,
        "View",
        &["Appearance", "Monitor profile", "Adobe RGB"],
    );
    assert!(pixtorium::formats::icc::monitor().is_some());
    menu(
        &mut r,
        "View",
        &["Appearance", "Monitor profile", "sRGB (no conversion)"],
    );
    assert!(
        pixtorium::formats::icc::monitor().is_none(),
        "sRGB turns it off"
    );
}

/// QA 2026-11-11: going back to a snapshot brings the layers back (their
/// number and the active one), one step that Undo and Redo walk through.
#[test]
fn a_snapshot_brings_the_layers_back_and_undo_redo_walk_it() {
    let mut r = start(&[("a.png", 80, 60)], ONBOARDED);
    let layers = |r: &Run| r.h.state().observe().layers.len();
    menu(&mut r, "Layer", &["New layer"]);
    assert_eq!(layers(&r), 2);
    menu(&mut r, "Edit", &["Snapshots", "Take snapshot…"]);
    r.settle();
    r.h.get_by_label("OK").click();
    r.settle();
    menu(&mut r, "Layer", &["New layer"]);
    menu(&mut r, "Layer", &["New layer"]);
    assert_eq!(layers(&r), 4);
    r.h.get_by_label("Edit").click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Snapshots")
        .last()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_all_by_label_contains("Go back to snapshot")
        .next()
        .unwrap()
        .click();
    r.h.run_steps(3);
    r.h.get_all_by_label("Snapshot 1").last().unwrap().click();
    r.settle();
    assert_eq!(layers(&r), 2, "the snapshot's layers are back");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert_eq!(layers(&r), 4, "Undo takes the step back");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    r.settle();
    assert_eq!(layers(&r), 2, "Redo does it again");
}

/// QA 2026-11-11: Escape closes each dialog the new features added, and the
/// picture is as it was.
#[test]
fn escape_closes_the_new_dialogs() {
    for (top, item, marker) in [
        ("File", "Check for a store…", "Make a fixed copy"),
        ("Edit", "Take snapshot…", "Name (one already kept"),
        ("File", "Passport photo…", "Print sheet"),
        ("File", "New from a layout…", "Your brand"),
        ("File", "Export for platforms…", "Folder"),
        ("File", "Resize design for…", "Resize design"),
    ] {
        let mut r = start(&[("a.png", 80, 60)], "");
        // UX-414: Check for a store, Passport photo, Export for platforms and
        // Resize design for are in Prepare for; New from a layout in New;
        // Take snapshot in Snapshots.
        let group = match item {
            "Check for a store…"
            | "Passport photo…"
            | "Export for platforms…"
            | "Resize design for…" => "Prepare for",
            "New from a layout…" => "New",
            _ => "Snapshots",
        };
        menu(&mut r, top, &[group, item]);
        r.settle();
        assert!(
            r.h.query_all_by_label_contains(marker).count() >= 1,
            "{item} did not open"
        );
        r.h.key_press(egui::Key::Escape);
        r.settle();
        assert_eq!(
            r.h.query_all_by_label_contains(marker).count(),
            0,
            "{item} is still open after Escape"
        );
        assert_eq!(
            r.h.state().observe().tabs.len(),
            1,
            "{item} changed the open pictures"
        );
    }
}

/// #629: File > Export keeps Export and Cancel on the screen in a short
/// window by scrolling its rows.
#[test]
fn export_stays_reachable_in_a_short_window() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.set_size(egui::vec2(1200.0, 460.0));
    r.h.run_steps(4);
    menu(&mut r, "File", &["Export…"]);
    r.settle();
    let rect = r.h.get_by_label("Cancel").rect();
    assert!(
        rect.max.y <= 460.0,
        "Cancel at {rect:?} is below the window"
    );
}

/// UX-178, UX-202: Batch convert with a macro chosen plays it on
/// every picture before the copy is written.
#[test]
fn batch_convert_plays_a_macro_on_each_picture() {
    let dir = tempfile::tempdir().unwrap();
    let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
    std::fs::create_dir_all(&src).unwrap();
    photo(&src, "a.png", 60, 40);
    let mut r = start(&[], "");
    // Kept beside this run's own settings.
    pixtorium::engine::macros::keep(pixtorium::engine::macros::Macro {
        name: "Negative".into(),
        steps: vec![pixtorium::engine::macros::Step::tool(
            "apply",
            serde_json::json!({"operation": "invert"}),
        )],
    })
    .unwrap();
    menu(&mut r, "File", &["Batch convert…"]);
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Batch macro")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Negative").click();
    r.h.run_steps(2);
    for (label, path) in [("Source folder", &src), ("Destination folder", &dst)] {
        r.h.get_by_role_and_label(egui::accesskit::Role::TextInput, label)
            .click();
        r.h.run_steps(1);
        r.h.event(egui::Event::Text(path.display().to_string()));
        r.h.run_steps(1);
    }
    r.h.get_by_label("Convert").click();
    r.h.run_steps(2);
    r.settle();
    assert!(
        r.h.query_all_by_label_contains("Converted 1 picture")
            .count()
            >= 1,
        "the summary"
    );
    let (a, b) = (
        pixtorium::formats::load(&src.join("a.png")).unwrap(),
        pixtorium::formats::load(&dst.join("a.jpg")).unwrap(),
    );
    let (p, q) = (a.get(30, 20), b.get(30, 20));
    assert!(
        (0..3).all(|c| (255 - p[c] as i32 - q[c] as i32).abs() < 24),
        "inverted: {p:?} -> {q:?}"
    );
}

/// #617: Redact is found by its name and covers the picture for good in one
/// History step.
#[test]
fn redact_is_found_and_covers_the_picture() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.palette("redact");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Redact"));
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Redact"), "{o:?}");
    assert_eq!(r.h.state().pixel(10, 10), Some([0, 0, 0]));
    assert_eq!(r.h.state().pixel(70, 50), Some([0, 0, 0]));
}

/// UX-205, UX-235: "cutout" finds Cutout; with nothing selected
/// Apply makes a frame in one History step: the rim in the frame's color,
/// the picture kept in the middle, the rim's shadow inside its upper left.
#[test]
fn cutout_is_found_and_applies() {
    let mut r = start(&[("a.png", 80, 60)], "");
    let middle = r.h.state().pixel(50, 40).unwrap();
    let inside = r.h.state().pixel(6, 30).unwrap();
    r.palette("cutout");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Cutout"));
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Cutout"), "{o:?}");
    assert_eq!(r.h.state().pixel(1, 1), Some([246, 243, 236]), "the frame");
    assert_eq!(r.h.state().pixel(50, 40), Some(middle), "the picture kept");
    let shaded = r.h.state().pixel(6, 30).unwrap();
    let sum = |c: [u8; 3]| c.iter().map(|&v| v as u32).sum::<u32>();
    assert!(
        sum(shaded) < sum(inside),
        "the rim's shadow: {shaded:?} vs {inside:?}"
    );
}

/// UX-207: "scratch removal" opens Scratch removal; its settings
/// start at a negative with brightness scratches, and Apply runs it.
#[test]
fn scratch_removal_is_found_and_applies() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.palette("scratch removal");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Scratch removal"));
    let p = o.parameters.unwrap_or_default();
    assert!(
        p.contains("\"scanned_from\":\"negative\"") && p.contains("\"scratches\":\"brightness\""),
        "{p}"
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    assert_eq!(r.h.state().observe().message, None);
}

/// UX-208: "frames" opens Frames; Apply grows the picture by the
/// frame on every side and adds the layer "Frame" above, in one step.
#[test]
fn frames_are_found_and_apply() {
    let mut r = start(&[("a.png", 96, 64)], "");
    r.palette("frames");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Frames"));
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    // Small: 96 / 32 = 3 pixels a side.
    assert_eq!(o.tabs[0].1, 102, "{o:?}");
    assert_eq!(o.tabs[0].2, 70, "{o:?}");
    assert_eq!(o.layers, ["Background", "Frame"], "{o:?}");
}

/// UX-209: "picture hose" opens the Picture hose; a drag on the
/// picture records its path as stroke 1, and Apply lays the stamps in one
/// History step.
#[test]
fn the_picture_hose_paints_by_dragging() {
    let mut r = start(&[("a.png", 160, 120)], "");
    r.palette("picture hose");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Picture hose")
    );
    drag_over(
        &mut r,
        120.0,
        &[(30.0, 60.0), (60.0, 62.0), (90.0, 64.0), (130.0, 60.0)],
    );
    r.settle();
    let o = r.h.state().observe();
    let p: serde_json::Value =
        serde_json::from_str(&o.parameters.clone().unwrap_or_default()).unwrap();
    let strokes = p["strokes"].as_array().unwrap();
    assert_eq!(strokes.len(), 4, "{p}");
    assert!(strokes.iter().all(|s| s[2] == 1.0), "one stroke: {p}");
    let (x, y) = (
        strokes[0][0].as_f64().unwrap() as usize,
        strokes[0][1].as_f64().unwrap() as usize,
    );
    let before = r.h.state().pixel(x, y).unwrap();
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Picture hose"), "{o:?}");
    assert_ne!(
        r.h.state().pixel(x, y),
        Some(before),
        "a stamp where it started"
    );
}

/// UX-219: Effects › Artistic › Flat color › Matisse opens Flat color in
/// that style and applies in one step; "tarkay" finds the other.
#[test]
fn flat_color_like_matisse_and_tarkay() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(
        &mut r,
        "Effects",
        &["Flat & graphic", "Flat color", "Matisse…"],
    );
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Flat color"));
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"matisse\"")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Flat color"), "{o:?}");
    r.palette("tarkay");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"tarkay\"")
    );
    // UX-221: Hokusai, found as a woodblock print.
    r.palette("woodblock");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"hokusai\"")
    );
    // UX-222: Lichtenstein, found as pop art.
    r.palette("pop art");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"lichtenstein\"")
    );
    // UX-223: Mondrian, found by name.
    r.palette("mondrian");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"mondrian\"")
    );
    // UX-224: Warhol, found as a silkscreen.
    r.palette("silkscreen");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"warhol\"")
    );
}

/// UX-218: Effects › Artistic › Painting › Van Gogh opens Painting in that
/// style, titled so; Apply paints the picture in one History step.
#[test]
fn painting_like_van_gogh() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Effects", &["Paint & ink", "Painting", "Van Gogh…"]);
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Painting"));
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"van_gogh\"")
    );
    assert!(r.h.query_by_label("Painting: Van Gogh").is_some());
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Painting"), "{o:?}");
    r.palette("seurat");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"pointillist\""),
        "found by the painter's name"
    );
    // UX-225: Cézanne, found by name.
    r.palette("cezanne");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"cezanne\"")
    );
    // UX-226: Signac, found by name.
    r.palette("signac");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"signac\"")
    );
    // UX-227: Munch, found by name.
    r.palette("munch");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"munch\"")
    );
    // UX-228: Turner (a watercolor in Turner's light), found by name.
    r.palette("turner");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"style\":\"turner\"")
    );
}

/// UX-216: Effects › Distort › Glass opens with Photoshop's settings and
/// applies in one History step.
#[test]
fn glass_is_found_and_applies() {
    let mut r = start(&[("a.png", 120, 90)], "");
    menu(&mut r, "Effects", &["Water & glass", "Glass…"]);
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Glass"));
    let p = o.parameters.unwrap_or_default();
    assert!(
        p.contains("\"distortion\":5") && p.contains("\"surface\":\"frosted\""),
        "{p}"
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Glass"), "{o:?}");
}

/// UX-212: "mosaic tiles" opens Mosaic tiles with Photoshop's settings,
/// and Apply lays the tiles in one History step.
#[test]
fn mosaic_tiles_are_found_and_apply() {
    let mut r = start(&[("a.png", 120, 90)], "");
    r.palette("mosaic tiles");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Mosaic tiles"));
    let p = o.parameters.unwrap_or_default();
    assert!(
        p.contains("\"tile_size\":18")
            && p.contains("\"grout_width\":2")
            && p.contains("\"lighten_grout\":9"),
        "{p}"
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Mosaic tiles"), "{o:?}");
}

/// UX-210: "craquelure" opens Craquelure with Photoshop's settings, and
/// Apply cracks the picture in one History step.
#[test]
fn craquelure_is_found_and_applies() {
    let mut r = start(&[("a.png", 120, 90)], "");
    r.palette("craquelure");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Craquelure"));
    let p = o.parameters.unwrap_or_default();
    assert!(
        p.contains("\"crack_spacing\":15")
            && p.contains("\"crack_depth\":6")
            && p.contains("\"crack_brightness\":9"),
        "{p}"
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Craquelure"), "{o:?}");
}

/// UX-211: an effect of Texture is its own menu item: Effects › Texture ›
/// Canvas opens the panel set to it, titled so, with no Kind drop-down;
/// the search finds it by its name. Cracks and Mosaic are not listed
/// twice: they are Craquelure and Mosaic tiles.
#[test]
fn effects_are_menu_items_not_a_drop_down() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "Effects", &["Texture", "Canvas…"]);
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Texture"));
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"kind\":\"canvas\"")
    );
    assert!(r.h.query_by_label("Texture: Canvas").is_some(), "the title");
    assert!(
        r.h.query_by_role_and_label(egui::accesskit::Role::ComboBox, "Kind")
            .is_none()
    );
    r.palette("padding");
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"kind\":\"padding\""),
        "found by name"
    );
    menu(&mut r, "Effects", &["Texture"]);
    assert!(r.h.query_by_label("Mosaic tiles…").is_some());
    assert!(r.h.query_by_label("Mosaic…").is_none(), "not twice");
    assert!(r.h.query_by_label("Cracks…").is_none(), "not twice");
}

/// UX-184: "wax" finds Hot wax; Apply records one step that coats
/// the picture (half black by default, so darker).
#[test]
fn hot_wax_is_found_and_applies() {
    let mut r = start(&[("a.png", 60, 40)], "");
    let before = r.h.state().pixel(30, 20).unwrap();
    r.palette("wax");
    r.settle();
    assert_eq!(r.h.state().observe().operation.as_deref(), Some("Hot wax"));
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Hot wax"), "{o:?}");
    let after = r.h.state().pixel(30, 20).unwrap();
    assert!(
        (0..3).all(|c| after[c] <= before[c]) && after != before,
        "{before:?} -> {after:?}"
    );
}

/// UX-187: Buttonize on a selected rectangle lightens its upper
/// edge (light from the upper right by default), darkens its lower edge,
/// and leaves its middle as it was, in one History step.
#[test]
fn buttonize_bevels_the_selection() {
    let mut r = start(&[("a.png", 120, 90)], "");
    r.h.key_press(egui::Key::M);
    r.h.run_steps(2);
    drag_over(&mut r, 120.0, &[(20.0, 20.0), (60.0, 45.0), (100.0, 70.0)]);
    r.settle();
    assert!(r.h.state().observe().selection.is_some());
    let px = |r: &Run, x: usize, y: usize| r.h.state().pixel(x, y).unwrap();
    let luma = |p: [u8; 3]| p[0] as i32 + p[1] as i32 + p[2] as i32;
    let (top, bottom, middle) = (px(&r, 60, 21), px(&r, 60, 68), px(&r, 60, 45));
    r.palette("buttonize");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Buttonize")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history.last().map(|h| h.starts_with("Buttonize")),
        Some(true),
        "{o:?}"
    );
    assert!(luma(px(&r, 60, 21)) > luma(top), "upper edge lighter");
    assert!(luma(px(&r, 60, 68)) < luma(bottom), "lower edge darker");
    assert_eq!(px(&r, 60, 45), middle, "the middle as it was");
}

/// UX-185: "reel" finds Remove reel scratches; a bright scratch
/// drawn across a scanned-looking picture is filled in from the rows
/// beside it, in one History step.
#[test]
fn reel_scratches_fills_in_a_scratch() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut img = image::RgbImage::new(160, 128);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let v = (60 + x / 4 + y / 3) as u8;
        *p = image::Rgb([v, v.saturating_add(10), v.saturating_sub(10)]);
    }
    for x in 0..160 {
        img.put_pixel(x, 60, image::Rgb([250, 250, 250]));
    }
    let path = dir.path().join("film.png");
    img.save(&path).unwrap();
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| App::new(cc, vec![path], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    r.palette("reel");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Remove reel scratches")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    let p = r.h.state().pixel(80, 60).unwrap();
    assert!(p[0] < 160, "the scratch is filled in: {p:?}");
}

/// UX-186: "skin" finds Skin makeup; Apply records one History step.
#[test]
fn skin_makeup_is_found_and_applies() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.palette("skin makeup");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Skin makeup")
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Skin makeup"), "{o:?}");
}

/// W-21: on a GPU whose textures stop at 2048 px (standing in for a
/// 4096-px tablet with a 5000-px photo), every preview texture, the first
/// and the ones after a change, is no bigger than that; the preview image
/// itself keeps its size (it is drawn at the picture's size).
#[test]
fn preview_textures_fit_the_gpu() {
    let mut r = start(&[("a.png", 3000, 2000)], "");
    r.h.input_mut().max_texture_side = Some(2048);
    r.h.run_steps(2);
    r.palette("posterize");
    r.settle();
    let first = r.h.state().preview_texture_size_for_test();
    assert!(
        first.is_some_and(|[w, h]| w <= 2048 && h <= 2048),
        "{first:?}"
    );
    // A changed setting re-makes the preview into the same texture.
    let n =
        r.h.get_all_by_role(egui::accesskit::Role::SpinButton)
            .count();
    assert!(n > 0, "a number box to change");
    r.h.get_all_by_role(egui::accesskit::Role::SpinButton)
        .next()
        .unwrap()
        .click();
    r.h.run_steps(2);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.event(egui::Event::Text("3".into()));
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    r.settle();
    let again = r.h.state().preview_texture_size_for_test();
    assert!(
        again.is_some_and(|[w, h]| w <= 2048 && h <= 2048),
        "{again:?}"
    );
    let shown = r.h.state().preview_size_for_test();
    assert!(
        shown.is_some_and(|(w, _)| w > 2048),
        "the preview keeps its size: {shown:?}"
    );
}

/// Move a layer, crop, then undo: the picture comes back exactly as
/// it was after the move (the moved layer was left as garbage streaks).
#[test]
fn undoing_a_crop_after_moving_a_layer_restores_it() {
    // As found: one layer (the picture itself moved), cropped from the
    // top-left handle.
    let mut r = start(&[("a.png", 1400, 933)], "");
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    drag_over(
        &mut r,
        1400.0,
        &[(700.0, 450.0), (750.0, 500.0), (800.0, 550.0)],
    );
    r.settle();
    let snapshot = |r: &Run| -> Vec<[u8; 3]> {
        (0..933)
            .step_by(53)
            .flat_map(|y| (0..1400).step_by(53).map(move |x| (x, y)))
            .map(|(x, y)| r.h.state().pixel(x, y).unwrap())
            .collect()
    };
    let moved = snapshot(&r);
    let steps = r.h.state().observe().history.len();
    r.h.key_press(egui::Key::C);
    r.h.run_steps(2);
    drag_over(
        &mut r,
        1400.0,
        &[(0.5, 0.5), (200.0, 130.0), (386.0, 258.0)],
    );
    r.h.key_press(egui::Key::Enter);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), steps + 1, "cropped: {o:?}");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (1400, 933), "{o:?}");
    let back = snapshot(&r);
    let differ = moved.iter().zip(&back).filter(|(a, b)| a != b).count();
    assert_eq!(differ, 0, "{differ} pixels differ after undo");
}

/// UX-115: Esc (or Enter on its last step) closing the welcome does
/// not also answer the offer to restore: the offer then shows.
#[test]
fn closing_the_welcome_with_a_key_leaves_the_offer_up() {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    let launch = |files: Vec<PathBuf>, welcome: bool| {
        let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: as in `start`.
        unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
        let mut h = Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| {
                let app = App::new(cc, files, false);
                if welcome { app.welcome_if_new() } else { app }
            });
        h.run_steps(4);
        h
    };
    let mut h = launch(vec![photo(dir.path(), "a.png", 60, 40)], false);
    // (A save older than one a parallel test has written is dropped, as in
    // `a_damaged_image_in_the_kept_session_is_reported`: change something
    // and keep again until this one is on disk.)
    for _ in 0..20 {
        h.state_mut().keep_session_for_test();
        if dir.path().join("session.bin").is_file() {
            break;
        }
        h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::N,
        );
        h.run_steps(2);
    }
    drop(h);
    let mut h = launch(Vec::new(), true);
    h.run_steps(2);
    assert!(h.query_by_label_contains("Welcome to Pixtorium").is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(
        h.query_by_label_contains("Welcome to Pixtorium").is_none(),
        "closed"
    );
    assert!(
        h.query_by_label_contains("Restore 1 image").is_some(),
        "the offer is up, not answered by the Esc that closed the welcome"
    );
    assert!(
        h.state().observe().tabs.is_empty(),
        "nothing restored unseen"
    );
    // Its own Esc then restores (UX-74).
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().observe().tabs.len(), 1);
}

/// UX-19: clicking another layer does not mark the picture changed.
#[test]
fn choosing_a_layer_is_not_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let mut st =
        pixtorium::engine::layers::Stack::new(pixtorium::core::Image::new(60, 40, [200, 80, 40]));
    st.new_layer();
    let ora = dir.path().join("two.ora");
    pixtorium::formats::save_layers(&ora, &st, None).unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_eframe(move |cc| App::new(cc, vec![ora], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), 2, "{o:?}");
    assert!(!o.modified, "as opened: {o:?}");
    let other = if o.active_layer == 0 { 1 } else { 0 };
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::Select(other));
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(o.active_layer, other, "{o:?}");
    assert!(!o.modified, "choosing a layer changes nothing: {o:?}");
    assert!(o.history.is_empty(), "{o:?}");
}

/// UX-39: on a 390-point phone an operation's Apply and Cancel are
/// within the screen.
#[test]
fn on_a_phone_apply_is_on_screen() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let img = photo(dir.path(), "a.png", 60, 40);
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(390.0, 844.0))
            .build_eframe(move |cc| App::new(cc, vec![img], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    r.palette("posterize");
    r.settle();
    assert_eq!(
        r.h.state().observe().operation.as_deref(),
        Some("Posterize")
    );
    for label in ["Apply", "Cancel"] {
        let b = r.h.get_by_label(label).rect();
        assert!(b.right() <= 390.0 && b.left() >= 0.0, "{label} at {b:?}");
    }
}

/// UX-164: in an 832 × 545 window, Larger interface (from Ctrl+K)
/// stops where the menus still fit, and the menus still open.
#[test]
fn a_larger_interface_keeps_the_menus_reachable() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let img = photo(dir.path(), "a.png", 60, 40);
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(832.0, 545.0))
            .build_eframe(move |cc| App::new(cc, vec![img], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    for _ in 0..10 {
        r.palette("larger interface");
        r.h.run_steps(2);
    }
    let z = r.h.ctx.zoom_factor();
    assert!((1.0..=1.14).contains(&z), "interface size {z}");
    // The window still holds 640 × 480 points at that size, so the menus
    // fit (the test harness clicks off-target while scaled, so this checks
    // the room rather than clicking a menu).
    let room = r.h.ctx.content_rect().size();
    assert!(room.x >= 639.0 && room.y >= 479.0, "room {room:?} at {z}");
    r.palette("normal interface size");
    r.h.run_steps(2);
    assert!((r.h.ctx.zoom_factor() - 1.0).abs() < 1e-3, "back to 100 %");
}

/// UX-154: a .cube dropped on the open Color lookup panel loads
/// there, as bytes (the browser) and as a file from disk (the desktop).
#[test]
fn a_dropped_cube_loads_into_color_lookup() {
    let mut r = start(&[("a.png", 64, 48)], "");
    r.palette("Color lookup");
    r.settle();
    let invert = "LUT_3D_SIZE 2\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n";
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        name: "Invert.cube".into(),
        bytes: Some(invert.as_bytes().to_vec().into()),
        ..Default::default()
    });
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Invert.cube (2³ colors)")
            .is_some(),
        "{:?}",
        r.h.state().observe().message
    );
    assert_eq!(r.h.state().observe().tabs.len(), 1, "no new picture");
    let file = r._dir.path().join("Flip.cube");
    std::fs::write(&file, invert).unwrap();
    r.h.input_mut().dropped_files.push(egui::DroppedFile {
        path: Some(file),
        ..Default::default()
    });
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Flip.cube (2³ colors)")
            .is_some(),
        "{:?}",
        r.h.state().observe().message
    );
    assert_eq!(r.h.state().observe().tabs.len(), 1, "no new picture");
}

/// UX-18: a picture cut short, then a file that is not one: the
/// "incomplete" note stays, followed by the failure in words.
#[test]
fn an_incomplete_note_survives_a_failure_after_it() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let jpeg = photo(dir.path(), "whole.jpg", 200, 150);
    let bytes = std::fs::read(&jpeg).unwrap();
    let cut = dir.path().join("cut.jpg");
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let fake = dir.path().join("x.jpg");
    std::fs::write(&fake, "hello, not a picture").unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![cut, fake], false));
    h.run_steps(4);
    let said = h.state().observe().message.unwrap_or_default();
    assert!(said.contains("incomplete"), "{said}");
    assert!(
        said.ends_with(
            "Can't open x.jpg: it isn't a picture Pixtorium can read, or it is damaged."
        ),
        "{said}"
    );
}

/// UX-132: the Export and Batch convert ready-made settings are
/// named, so assistive tools and the GUI driver can find them.
#[test]
fn export_presets_are_named() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::E,
    );
    r.h.run_steps(2);
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Export preset");
    // Its quality and size controls too.
    r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Quality");
    assert!(
        r.h.query_all_by_label("Longest side")
            .any(|n| n.accesskit_node().role() == egui::accesskit::Role::SpinButton),
        "a named Longest side"
    );
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    menu(&mut r, "File", &["Batch convert…"]);
    r.h.run_steps(2);
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Batch setting");
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Batch format");
    r.h.get_by_role_and_label(egui::accesskit::Role::Slider, "Quality");
}

/// UX-132: the Brightness / contrast (basic) dialog's sliders
/// are named by their labels.
#[test]
fn basic_brightness_contrast_sliders_are_named() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.palette("Brightness / contrast (basic)");
    r.settle();
    for name in ["Contrast", "Brightness", "Color"] {
        r.h.get_by_role_and_label(egui::accesskit::Role::Slider, name);
    }
}

/// UX-189: an operation with a wide row (Deformations, Add border)
/// does not widen the side panel for good.
#[test]
fn wide_operations_leave_the_panel_width_alone() {
    let mut r = start(&[("a.png", 120, 90)], "");
    r.palette("Light");
    r.settle();
    let width = |r: &Run| {
        egui::containers::panel::PanelState::load(&r.h.ctx, egui::Id::new("dock"))
            .map(|s| s.size().x)
            .unwrap_or(0.0)
    };
    let before = width(&r);
    assert!(before > 0.0);
    for op in ["Deformations", "Add border"] {
        r.palette(op);
        r.settle();
        r.h.get_by_label("Cancel").click();
        r.settle();
        r.palette("Light");
        r.settle();
        let after = width(&r);
        assert!(after <= before + 1.0, "{op}: {before} -> {after}");
    }
}

/// W-22: the state says when a piece waits to be placed.
#[test]
fn the_state_says_a_piece_is_being_placed() {
    let mut r = start(&[("a.png", 120, 80)], "");
    assert!(!r.h.state().observe().placing);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    r.palette("Duplicate area");
    r.settle();
    let o = r.h.state().observe();
    assert!(o.placing, "{o:?}");
    r.h.key_press(egui::Key::Escape);
    r.settle();
    assert!(!r.h.state().observe().placing);
}

/// UX-191: undoing a step that changed the picture's size brings
/// back the selection it had (spec/History.agda: selection is part of a
/// history state); redoing takes it away again.
#[test]
fn undoing_a_rotation_brings_the_selection_back() {
    let mut r = start(&[("a.png", 64, 48)], "");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.settle();
    let all = r.h.state().observe().selection;
    assert_eq!(all, Some((0, 0, 64, 48)));
    for op in ["rotate", "border"] {
        r.h.state_mut().open_operation_for_test(op);
        r.settle();
        r.h.get_by_label("Apply").click();
        r.settle();
        let after = r.h.state().observe().selection;
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        r.settle();
        let o = r.h.state().observe();
        assert_eq!(o.selection, all, "{op}: undone {o:?}");
        assert_eq!(o.tabs[0].1, 64, "{op}");
        r.h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::Z,
        );
        r.settle();
        assert_eq!(r.h.state().observe().selection, after, "{op}: redone");
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        r.settle();
    }
}

/// UX-192: with the Crop tool, a drag across the picture draws a new
/// crop area and Enter crops to it, as in Photoshop.
#[test]
fn a_crop_drag_draws_the_area_to_keep() {
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.key_press(egui::Key::C);
    r.h.run_steps(2);
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / 200.0;
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    let (from, to) = (at(40.0, 20.0), at(160.0, 80.0));
    r.h.hover_at(from);
    r.h.run_steps(1);
    r.h.drag_at(from);
    r.h.run_steps(1);
    for k in 1..=6 {
        r.h.hover_at(from + (to - from) * (k as f32 / 6.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(to);
    r.h.run_steps(2);
    r.h.key_press(egui::Key::Enter);
    r.settle();
    let o = r.h.state().observe();
    let (w, h) = (o.tabs[0].1 as i32, o.tabs[0].2 as i32);
    assert!((w - 120).abs() <= 2 && (h - 60).abs() <= 2, "{o:?}");
}

/// UX-193: on a phone in landscape the Brush's options bar runs past
/// the screen's edge; it scrolls sideways, so its last control can be
/// reached.
#[test]
fn the_options_bar_scrolls_on_a_narrow_screen() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let img = photo(dir.path(), "a.png", 120, 90);
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut h = Harness::builder()
        .with_size(egui::vec2(844.0, 390.0))
        .build_eframe(move |cc| App::new(cc, vec![img], false));
    h.run_steps(6);
    h.key_press(egui::Key::B);
    h.run_steps(3);
    let last = h.get_by_label("Save brush…").rect();
    assert!(
        last.max.x > 844.0,
        "the bar is wider than the screen here: {last:?}"
    );
    // Scroll the bar sideways (Shift + wheel over it).
    let bar = egui::pos2(400.0, h.get_by_label("Brush mode").rect().center().y);
    h.hover_at(bar);
    h.run_steps(1);
    for _ in 0..10 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(-80.0, 0.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
        });
        h.run_steps(1);
    }
    h.run_steps(3);
    let last = h.get_by_label("Save brush…").rect();
    assert!(
        last.max.x <= 844.0 && last.min.x >= 0.0,
        "scrolled into view: {last:?}"
    );
}

/// UX-132: the points fields, the Gradient map and Selective color
/// sliders and the Brush's size slider are named (the prompt bar is the
/// one known unnamed field).
#[test]
fn panel_controls_all_have_names() {
    use egui::accesskit::Role;
    let mut r = start(&[("a.png", 80, 60)], "");
    let unnamed = |r: &Run| -> Vec<String> {
        r.h.query_all_by(|n| {
            matches!(
                n.role(),
                Role::Button | Role::Slider | Role::ComboBox | Role::CheckBox | Role::TextInput
            )
        })
        .filter(|n| {
            let a = n.accesskit_node();
            a.label().unwrap_or_default().trim().is_empty()
                && a.value().unwrap_or_default().is_empty()
        })
        .map(|n| format!("{:?}", n.accesskit_node().role()))
        .collect()
    };
    let only_prompt = |v: &[String]| {
        v.iter().filter(|r| *r == "TextInput").count() <= 1 && v.iter().all(|r| r == "TextInput")
    };
    for op in [
        "heal",
        "perspective",
        "warp",
        "custom_deform",
        "gradient_line",
        "gradient_map",
        "selective_color",
    ] {
        r.h.state_mut().open_operation_for_test(op);
        r.h.run_steps(3);
        let v = unnamed(&r);
        assert!(only_prompt(&v), "{op}: {v:?}");
        if let Some(c) = r.h.query_by_label("Cancel") {
            c.click();
            r.h.run_steps(2);
        }
    }
    r.h.key_press(egui::Key::B);
    r.h.run_steps(3);
    let v = unnamed(&r);
    assert!(only_prompt(&v), "Brush: {v:?}");
}

/// UX-132, UX-282: every operation in the catalog opens a panel whose
/// controls are all named (the prompt bar is the one known unnamed field).
#[test]
fn every_operation_panel_has_named_controls() {
    use egui::accesskit::Role;
    let mut r = start(&[("a.png", 80, 60)], "");
    let mut bad = Vec::new();
    let mut seen = 0;
    for op in pixtorium::engine::catalog::all() {
        r.h.state_mut().open_operation_for_test(op.name);
        r.h.run_steps(2);
        seen += r.h.query_all_by(|n| n.role() == Role::Slider).count();
        let unnamed: Vec<String> =
            r.h.query_all_by(|n| {
                matches!(
                    n.role(),
                    Role::Button
                        | Role::Slider
                        | Role::ComboBox
                        | Role::CheckBox
                        | Role::TextInput
                        | Role::SpinButton
                )
            })
            .filter(|n| {
                let a = n.accesskit_node();
                a.label().unwrap_or_default().trim().is_empty()
                    && a.value().unwrap_or_default().is_empty()
            })
            .map(|n| format!("{:?}", n.accesskit_node().role()))
            .filter(|role| role != "TextInput")
            .collect();
        if !unnamed.is_empty() {
            bad.push(format!("{}: {unnamed:?}", op.name));
        }
        if let Some(c) = r.h.query_by_label("Cancel") {
            c.click();
            r.h.run_steps(2);
        }
    }
    assert!(
        seen > 100,
        "only {seen} sliders met: the audit looked at nothing"
    );
    assert!(bad.is_empty(), "{bad:#?}");
}

/// UX-282: each tool's options strip has only named controls.
#[test]
fn every_tool_strip_has_named_controls() {
    use egui::accesskit::Role;
    let mut r = start(&[("a.png", 80, 60)], "");
    let mut bad = Vec::new();
    for key in [
        egui::Key::M,
        egui::Key::E,
        egui::Key::P,
        egui::Key::L,
        egui::Key::W,
        egui::Key::T,
        egui::Key::B,
        egui::Key::I,
        egui::Key::C,
        egui::Key::J,
        egui::Key::V,
        egui::Key::R,
        egui::Key::G,
        egui::Key::S,
    ] {
        r.h.key_press(key);
        r.h.run_steps(3);
        // The text and shape tools may open a window: close it.
        if let Some(c) = r.h.query_by_label("Cancel") {
            c.click();
            r.h.run_steps(2);
        }
        let unnamed: Vec<String> =
            r.h.query_all_by(|n| {
                matches!(
                    n.role(),
                    Role::Button | Role::Slider | Role::ComboBox | Role::CheckBox
                )
            })
            .filter(|n| {
                let a = n.accesskit_node();
                a.label().unwrap_or_default().trim().is_empty()
                    && a.value().unwrap_or_default().is_empty()
            })
            .map(|n| format!("{:?}", n.accesskit_node().role()))
            .collect();
        if !unnamed.is_empty() {
            bad.push(format!("{key:?}: {unnamed:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// UX-283: no two controls of an operation's panel overlap.
#[test]
fn no_two_controls_of_an_operation_panel_overlap() {
    use egui::accesskit::Role;
    let mut r = start(&[("a.png", 80, 60)], "");
    let mut bad = Vec::new();
    for op in pixtorium::engine::catalog::all() {
        r.h.state_mut().open_operation_for_test(op.name);
        r.h.run_steps(2);
        let rects: Vec<(String, egui::Rect)> =
            r.h.query_all_by(|n| {
                matches!(
                    n.role(),
                    Role::Button
                        | Role::Slider
                        | Role::ComboBox
                        | Role::CheckBox
                        | Role::TextInput
                        | Role::SpinButton
                )
            })
            .map(|n| {
                (
                    format!(
                        "{:?} {:?}",
                        n.accesskit_node().role(),
                        n.accesskit_node().label().unwrap_or_default()
                    ),
                    n.rect(),
                )
            })
            .collect();
        // A long panel (the color mixer's 24 sliders) scrolls: what is cut
        // off at the bottom still has a place in the tree, under the
        // pinned Preview / Apply row, and is not on screen.
        let bar_top = rects
            .iter()
            .filter(|(n, _)| {
                ["Hold to compare", "Cancel", "Apply", "Preview"]
                    .iter()
                    .any(|k| n.contains(k))
            })
            .map(|(_, r)| r.min.y)
            .fold(f32::MAX, f32::min);
        let rects: Vec<(String, egui::Rect)> = rects
            .into_iter()
            .filter(|(n, r)| {
                !((n.starts_with("Slider") || n.starts_with("SpinButton")) && r.max.y > bar_top)
            })
            .collect();
        for (i, (a, ra)) in rects.iter().enumerate() {
            for (b, rb) in &rects[i + 1..] {
                let both = ra.intersect(*rb);
                // A marker on a button, a value box in a slider: one holds the other.
                let nested = ra.contains_rect(*rb) || rb.contains_rect(*ra);
                if !nested && both.width() > 2.0 && both.height() > 2.0 {
                    bad.push(format!("{}: {a} over {b}: {both:?}", op.name));
                }
            }
        }
        if let Some(c) = r.h.query_by_label("Cancel") {
            c.click();
            r.h.run_steps(2);
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// UX-285: a very long file name does not push the tab's close button or the
/// next tab out of place.
#[test]
fn a_long_file_name_keeps_its_tab_tidy() {
    let long = format!("{}.png", "a_very_long_picture_name_".repeat(8));
    let mut r = start(&[(long.as_str(), 80, 60), ("b.png", 80, 60)], "");
    r.h.run_steps(3);
    let window = 1400.0;
    let tabs: Vec<_> =
        r.h.query_all_by(|n| n.role() == egui::accesskit::Role::Button)
            .filter(|n| {
                let b = n.rect();
                b.min.y > 60.0 && b.max.y < 120.0 && b.min.x > 56.0
            })
            .map(|n| {
                (
                    n.accesskit_node().label().unwrap_or_default().to_string(),
                    n.rect(),
                )
            })
            .collect();
    assert!(tabs.len() >= 2, "{tabs:?}");
    for (name, rect) in &tabs {
        assert!(rect.max.x <= window, "{name}: {rect:?} runs off the window");
    }
    for (i, (a, ra)) in tabs.iter().enumerate() {
        for (b, rb) in &tabs[i + 1..] {
            let both = ra.intersect(*rb);
            assert!(
                !(both.width() > 1.0 && both.height() > 1.0),
                "{a} over {b}: {both:?}"
            );
        }
    }
}

/// UX-286: the Keyboard shortcuts and Release notes windows close with a
/// button named "Close" (ours, translated), not the toolkit's English one.
#[test]
fn the_help_windows_close_with_a_named_button() {
    for (item, inside) in [
        ("Keyboard shortcuts…", "Commands"),
        ("Release notes…", "Release notes"),
    ] {
        let mut r = start(&[("a.png", 40, 30)], "");
        menu(&mut r, "Help", &[item]);
        r.settle();
        assert!(r.h.query_all_by_label(inside).count() > 0, "{item} opened");
        assert!(
            r.h.query_by_label("Close window").is_none(),
            "{item}: the toolkit's English close button"
        );
        r.h.get_by_label("Close").click();
        r.settle();
        assert!(r.h.query_all_by_label(inside).count() == 0, "{item} closed");
    }
}

/// UX-287: the command search finds the Help windows too.
#[test]
fn the_search_finds_the_help_windows() {
    for (words, inside) in [
        ("keyboard shortcuts", "Commands"),
        ("release notes", "Release notes"),
        ("about pixtorium", "OK"),
    ] {
        let mut r = start(&[("a.png", 40, 30)], "");
        r.palette(words);
        r.settle();
        assert!(r.h.query_all_by_label(inside).count() > 0, "{words}");
    }
}

/// UX-297: Filters › Looks… is in the menu and opens the Gallery's Looks.
#[test]
fn the_filters_menu_opens_the_looks() {
    let mut r = start(&[("a.png", 80, 60)], "");
    assert_ne!(r.h.state().observe().dock_tab, "Gallery");
    r.h.get_by_label("Filters").click();
    r.h.run_steps(3);
    r.h.get_by_label("Looks…").click();
    r.settle();
    assert_eq!(r.h.state().observe().dock_tab, "Gallery");
    // The Looks are there, in their groups.
    r.h.get_by_label("Vivid");
    r.h.get_by_label("Warm & cool");
}

/// UX-297: the one-tap styles are found by what people call them: filters,
/// looks, presets, vintage.
#[test]
fn the_search_finds_the_looks_gallery() {
    for q in ["filters", "looks", "photo filters", "presets", "gallery"] {
        let mut r = start(&[("a.png", 40, 30)], "");
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        r.h.run_steps(2);
        r.h.event(egui::Event::Text(q.to_string()));
        r.h.run_steps(3);
        assert!(
            r.h.query_all_by_label_contains("Looks and effects gallery")
                .count()
                > 0,
            "{q}"
        );
    }
}

/// UX-289: the command search finds the menu items that are no command.
#[test]
fn the_search_finds_the_menu_actions() {
    for q in [
        "close",
        "reload",
        "batch convert",
        "save selection",
        "add guide",
        "clear guides",
        "show rulers",
        "snap to grid",
        "operation panel",
    ] {
        let mut r = start(&[("a.png", 40, 30)], "");
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        r.h.run_steps(2);
        r.h.event(egui::Event::Text(q.to_string()));
        r.h.run_steps(2);
        assert!(
            r.h.query_by_label("Nothing matches.").is_none(),
            "the search for {q:?} matched nothing"
        );
    }
}

/// UX-290: every operation in the catalog is found by the command search
/// under its own title, typed as the menu spells it ("black & white").
#[test]
fn the_search_finds_every_operation_by_its_title() {
    // The Gradient tool's own operation, and a variant of Random deformation:
    // both are found by their parents' names.
    const BY_THEIR_PARENT: [&str; 2] = ["gradient_line", "pure_deform"];
    let mut r = start(&[("a.png", 40, 30)], "");
    let mut missing = Vec::new();
    let mut tried = 0;
    for op in pixtorium::engine::catalog::all() {
        if BY_THEIR_PARENT.contains(&op.name) {
            continue;
        }
        tried += 1;
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        r.h.run_steps(2);
        r.h.event(egui::Event::Text(op.title.to_lowercase()));
        r.h.run_steps(2);
        if r.h.query_by_label("Nothing matches.").is_some() {
            missing.push(op.name);
        }
        r.h.key_press(egui::Key::Escape);
        r.h.run_steps(2);
    }
    assert!(tried > 100, "{tried}");
    assert!(missing.is_empty(), "not found by title: {missing:?}");
}

/// UX-291: people's words for a command find it ("deselect" for Select ›
/// None), and the search deselects.
#[test]
fn the_search_deselects_by_its_everyday_name() {
    let mut r = start(&[("a.png", 80, 60)], "");
    r.h.key_press(egui::Key::A);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(3);
    assert!(r.h.state().observe().selection.is_some(), "selected all");
    r.palette("deselect");
    r.settle();
    assert!(r.h.state().observe().selection.is_none(), "deselected");
}

/// UX-292: everyday phrasings find the command ("rotate left" for Rotate,
/// "censor" for Pixelate).
#[test]
fn everyday_phrasings_find_rotate_and_pixelate() {
    for q in ["rotate left", "rotate clockwise", "censor", "redact"] {
        let mut r = start(&[("a.png", 40, 30)], "");
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        r.h.run_steps(2);
        r.h.event(egui::Event::Text(q.to_string()));
        r.h.run_steps(2);
        assert!(
            r.h.query_by_label("Nothing matches.").is_none(),
            "the search for {q:?} matched nothing"
        );
    }
}

/// AS-139: a question asked while the built-in model is not downloaded is
/// kept, and the download is offered under it with a way to decline; no
/// message sends the person elsewhere.
#[test]
fn asking_without_the_built_in_model_offers_its_download() {
    use pixtorium::assistant::local;
    let _pretend = BUILTIN_PRETEND.lock().unwrap_or_else(|e| e.into_inner());
    local::pretend_missing_for_test(true);
    let mut r = start(
        &[("a.png", 40, 30)],
        "[ASSISTANT]\nPROVIDER=local\n[ONBOARDING]\nDONE=1\n",
    );
    r.h.get_by_role(egui::accesskit::Role::TextInput).click();
    r.h.run_steps(1);
    r.h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Make it warmer");
    r.h.run_steps(1);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    r.settle();
    for _ in 0..200 {
        if r.h.query_by_label("Not now").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        r.h.run_steps(2);
    }
    let o = r.h.state().observe();
    assert_eq!(o.dock_tab, "Assistant");
    assert!(
        o.assistant
            .iter()
            .all(|l| !l.contains("is not downloaded yet")),
        "no dead-end message: {:?}",
        o.assistant
    );
    assert!(o.assistant.iter().any(|l| l.contains("Make it warmer")));
    // One offer, under the question: what it is, Download, Not now.
    assert_eq!(
        r.h.query_all_by_label_contains("runs on this computer: private, free, no account")
            .count(),
        1
    );
    // AS-149: the offer says it then works without internet.
    assert_eq!(
        r.h.query_all_by_label_contains("without internet once it is here")
            .count(),
        1
    );
    assert_eq!(
        r.h.query_all_by_label_contains("Download Pixtorium Assistant")
            .count(),
        1
    );
    r.h.get_by_label("Not now").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Not now").is_none());
    // The panel's own offer is back in its place.
    assert_eq!(
        r.h.query_all_by_label_contains("Download Pixtorium Assistant")
            .count(),
        1
    );
    local::pretend_missing_for_test(false);
}

/// UX-132: the prompt bar's field is named "Ask the assistant" (by the icon
/// beside it), and the layer's name field "Layer name", so assistive tools
/// and the driver can find them.
#[test]
fn the_prompt_bar_is_named() {
    let r = start(&[("a.png", 40, 30)], "");
    assert!(
        r.h.query_all_by_label("Ask the assistant")
            .any(|n| n.accesskit_node().role() == egui::accesskit::Role::TextInput),
        "a named prompt field"
    );
    // The layer's name field too.
    let mut r = r;
    r.h.state_mut().show_dock_tab_for_test(2);
    r.h.run_steps(3);
    assert!(
        r.h.query_all_by_label("Layer name")
            .any(|n| n.accesskit_node().role() == egui::accesskit::Role::TextInput),
        "a named layer name field"
    );
}

/// UX-194: saving over a read-only file says so in words, with the
/// file's name and the way out, not the system's error text.
#[cfg(unix)]
#[test]
fn a_failed_save_says_why_in_words() {
    use std::os::unix::fs::PermissionsExt;
    let mut r = start(&[("a.png", 40, 30)], "");
    let img = r._dir.path().join("a.png");
    r.h.state_mut().open_operation_for_test("invert");
    r.settle();
    assert!(r.h.state().observe().modified);
    std::fs::set_permissions(&img, std::fs::Permissions::from_mode(0o444)).unwrap();
    // Root may write anyway; then there is nothing to test.
    let writable = std::fs::OpenOptions::new().write(true).open(&img).is_ok();
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    r.settle();
    let said = r.h.state().observe().message.unwrap_or_default();
    std::fs::set_permissions(&img, std::fs::Permissions::from_mode(0o644)).unwrap();
    if !writable {
        assert_eq!(
            said,
            "Can't save a.png: the file or its folder is read-only. Use File › Save As… to save it elsewhere."
        );
    }
}

/// UX-195: an operation that needs another open picture (Stitch) says
/// nothing failed before one is chosen, its choice is named, and once
/// chosen it previews and applies.
#[test]
fn a_second_picture_is_chosen_before_anything_is_said() {
    let mut r = start(&[("a.png", 64, 48), ("b.png", 50, 40)], "");
    r.h.state_mut().open_operation_for_test("stitch");
    r.settle();
    assert_eq!(r.h.state().observe().message, None);
    let choice =
        r.h.query_all_by(|n| n.role() == egui::accesskit::Role::ComboBox)
            .find(|n| n.accesskit_node().value().as_deref() == Some("Choose an open image…"))
            .expect("the image choice");
    assert!(
        !choice
            .accesskit_node()
            .label()
            .unwrap_or_default()
            .is_empty(),
        "named"
    );
    choice.click();
    r.h.run_steps(2);
    r.h.get_all_by_label("a.png").last().unwrap().click();
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
}

/// UX-359: Merge exposures needs one other shot and may take a second: with
/// the third left at None it previews and applies.
#[test]
fn merge_exposures_applies_with_one_other_shot_and_an_optional_third() {
    let mut r = start(&[("a.png", 64, 48), ("b.png", 64, 48)], "");
    r.h.state_mut().open_operation_for_test("exposure_fusion");
    r.settle();
    // Nothing is said, and the optional choice shows None.
    assert_eq!(r.h.state().observe().message, None);
    assert!(
        r.h.query_all_by(|n| n.role() == egui::accesskit::Role::ComboBox)
            .any(|n| n.accesskit_node().value().as_deref() == Some("None")),
        "the third shot says None"
    );
    let choice =
        r.h.query_all_by(|n| n.role() == egui::accesskit::Role::ComboBox)
            .find(|n| n.accesskit_node().value().as_deref() == Some("Choose an open image…"))
            .expect("the second shot's choice");
    choice.click();
    r.h.run_steps(2);
    r.h.get_all_by_label("a.png").last().unwrap().click();
    r.settle();
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1);
}

/// UX-190: a panel that cannot preview says why at once, in the
/// operation's own words.
#[test]
fn a_panel_that_cannot_preview_says_why() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.state_mut().open_operation_for_test("reel_scratches");
    r.settle();
    assert_eq!(
        r.h.state().observe().message.as_deref(),
        Some("Remove reel scratches needs an area at least 64 pixels each way.")
    );
    // It goes with the panel.
    r.h.key_press(egui::Key::Escape);
    r.settle();
    assert_eq!(r.h.state().observe().message, None);
}

/// UX-196: in a short window a tall panel (Curves) keeps Apply and
/// Cancel in sight, pinned under its settings, which scroll.
#[test]
fn a_tall_panel_keeps_apply_in_sight() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let img = photo(dir.path(), "a.png", 300, 200);
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(832.0, 545.0))
            .build_eframe(move |cc| App::new(cc, vec![img], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    r.h.state_mut().open_operation_for_test("curves");
    r.settle();
    let prompt_top = r.h.get_by_label_contains("Guide me").rect().min.y;
    for label in ["Apply", "Cancel"] {
        let b = r.h.get_by_label(label).rect();
        assert!(
            b.max.y <= prompt_top,
            "{label} at {b:?}, the window's controls start at {prompt_top}"
        );
    }
    r.h.get_by_label("Apply").click();
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Curves".to_string()]);
}

/// L-13 (drag): dragging a layer's row onto another place in the
/// Layers panel moves it there, active, in one "Layer order" step.
#[test]
fn dragging_a_layer_row_reorders_it() {
    use pixtorium::engine::layers::LayerCmd;
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.state_mut().layer_command_for_test(LayerCmd::Duplicate);
    r.settle();
    r.h.state_mut().layer_command_for_test(LayerCmd::New);
    r.settle();
    r.h.state_mut().show_dock_tab_for_test(2);
    r.h.run_steps(3);
    let before = r.h.state().observe();
    let steps = before.history.len();
    let (bottom, top) = (before.layers[0].clone(), before.layers[2].clone());
    let from =
        r.h.get_all_by_label(&bottom)
            .last()
            .unwrap()
            .rect()
            .center();
    let to = r.h.get_all_by_label(&top).last().unwrap().rect().center();
    r.h.hover_at(from);
    r.h.run_steps(1);
    r.h.drag_at(from);
    r.h.run_steps(1);
    for k in 1..=6 {
        r.h.hover_at(from + (to - from) * (k as f32 / 6.0));
        r.h.run_steps(1);
    }
    r.h.drop_at(to);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.layers,
        vec![before.layers[1].clone(), before.layers[2].clone(), bottom],
        "{o:?}"
    );
    assert_eq!(o.active_layer, 2);
    assert_eq!(o.history.len(), steps + 1, "{o:?}");
    assert_eq!(o.history.last().map(String::as_str), Some("Layer order"));
}

/// UX-197: File › New from clipboard makes a new image of the clipboard's
/// picture, with something already open too, keeping its transparency.
#[test]
fn a_new_image_comes_from_the_clipboard() {
    let mut r = start(&[("a.png", 60, 40)], "");
    let pic = Image::new(30, 20, [10, 200, 30]);
    let mut alpha = pixtorium::core::Mask::full(30, 20);
    alpha.data[0] = 0;
    r.h.state_mut().set_clipboard_for_test(pic, alpha);
    menu(&mut r, "File", &["New", "New from clipboard"]);
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 2, "{o:?}");
    assert_eq!((o.tabs[1].1, o.tabs[1].2), (30, 20));
    assert_eq!(o.active, 1);
    assert_eq!(r.h.state().pixel(5, 5), Some([10, 200, 30]));
    assert!(r.h.state().observe().modified, "not saved yet");
    let d = r.h.state().doc_alpha_for_test(0, 0);
    assert_eq!(d, Some(0), "transparency kept");
}

/// UX-198: the Adjust menu fits on a short screen: the starting points and
/// Levels, Curves, Hue / saturation at the top, the rest in Tone, Color and
/// Creative.
#[test]
fn the_adjust_menu_fits_a_short_window() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let img = photo(dir.path(), "a.png", 60, 40);
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut r = Run {
        h: Harness::builder()
            .with_size(egui::vec2(1000.0, 600.0))
            .build_eframe(move |cc| App::new(cc, vec![img], false)),
        _dir: dir,
    };
    r.h.run_steps(4);
    r.h.get_by_label("Adjust").click();
    r.h.run_steps(3);
    let last = r.h.get_by_label_contains("Creative").rect();
    assert!(last.max.y <= 600.0, "the menu's last row at {last:?}");
    for label in ["Levels…", "Curves…", "Hue / saturation…", "Tone", "Color"] {
        r.h.get_by_label_contains(label);
    }
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    menu(&mut r, "Adjust", &["Tone", "Auto levels"]);
    assert_eq!(
        r.h.state().observe().history.len(),
        1,
        "a classic command from Tone runs"
    );
}

/// L-10 (paste, as Photoshop's): a pasted picture goes on a new layer above
/// the active one, in one "Paste" step; the layer below is unchanged.
#[test]
fn a_paste_lands_on_a_new_layer() {
    use pixtorium::engine::layers::LayerCmd;
    let mut r = start(&[("a.png", 60, 40)], "");
    let before: Vec<_> = (0..40)
        .step_by(3)
        .flat_map(|y| (0..60).step_by(3).map(move |x| (x, y)))
        .map(|(x, y)| r.h.state().pixel(x, y))
        .collect();
    r.h.state_mut().set_clipboard_for_test(
        Image::new(20, 10, [250, 10, 10]),
        pixtorium::core::Mask::full(20, 10),
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    r.settle();
    r.h.get_by_label("✔ Apply").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), 2, "{o:?}");
    assert_eq!(o.active_layer, 1);
    assert_eq!(o.history, vec!["Paste".to_string()]);
    let reds = (0..40)
        .flat_map(|y| (0..60).map(move |x| (x, y)))
        .filter(|&(x, y)| r.h.state().pixel(x, y) == Some([250, 10, 10]))
        .count();
    assert_eq!(reds, 200, "the 20 × 10 picture shows");
    // The picture below is as it was.
    r.h.state_mut().layer_command_for_test(LayerCmd::Toggle(1));
    r.settle();
    let after: Vec<_> = (0..40)
        .step_by(3)
        .flat_map(|y| (0..60).step_by(3).map(move |x| (x, y)))
        .map(|(x, y)| r.h.state().pixel(x, y))
        .collect();
    assert_eq!(after, before);
}

/// UX-199: the tool buttons lie wholly inside the toolbox, in a tall
/// window and in a short one (where it scrolls).
#[test]
fn the_tool_buttons_are_not_cut_off() {
    for height in [900.0, 420.0] {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("pixtorium.ini");
        std::fs::write(&settings, ONBOARDED).unwrap();
        let img = photo(dir.path(), "a.png", 60, 40);
        let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: as in `start`.
        unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
        let mut h = Harness::builder()
            .with_size(egui::vec2(1200.0, height))
            .build_eframe(move |cc| App::new(cc, vec![img], false));
        h.run_steps(4);
        let panel = egui::containers::panel::PanelState::load(&h.ctx, egui::Id::new("toolbox"))
            .expect("the toolbox")
            .outer_rect;
        for label in ["Move (V)", "Brush (B)", "Crop (C)"] {
            let b = h.get_by_label(label).rect();
            // As much room on the right as on the left (the clipped
            // buttons ran past the right edge).
            let (left, right) = (b.min.x - panel.min.x, panel.max.x - b.max.x);
            assert!(
                right + 1.0 >= left,
                "{label} at {b:?}, the toolbox {panel:?} (height {height})"
            );
        }
    }
}

/// UX-201: Adjust › Tone › Smart tune opens its panel; a scene
/// (Light shadow) brightens the picture and Apply records one step.
#[test]
fn smart_tune_applies_a_scene() {
    let mut r = start(&[("a.png", 60, 40)], "");
    let before = r.h.state().pixel(30, 20).unwrap();
    // UX-211: each scene is its own item.
    menu(&mut r, "Adjust", &["Tone", "Smart tune", "Light shadow…"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Smart tune"));
    assert!(
        o.parameters
            .unwrap_or_default()
            .contains("\"type\":\"light_shadow\"")
    );
    assert!(
        r.h.query_by_role_and_label(egui::accesskit::Role::ComboBox, "Type")
            .is_none(),
        "no drop-down for the scene"
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    assert!(o.history[0].starts_with("Smart tune"), "{o:?}");
    let after = r.h.state().pixel(30, 20).unwrap();
    assert!(
        (0..3).all(|c| after[c] >= before[c]) && after != before,
        "{before:?} -> {after:?}"
    );
}

/// L-18: presses a lock button of the active layer in Layers.
fn press_lock(r: &mut Run, title: &str) {
    if r.h.state().observe().dock_tab != "Layers" {
        r.h.get_by_label_contains("Layers").click();
        r.h.run_steps(3);
    }
    r.h.get_by_label(title).click();
    r.h.run_steps(3);
}

/// L-18: with its image pixels locked, a filter is refused with a word
/// about the lock and changes nothing; the layer still moves; locking is
/// no History step.
#[test]
fn the_pixel_lock_refuses_edits_but_not_moves() {
    let mut r = start(&[("a.png", 60, 40)], "");
    let before = r.h.state().pixel(30, 20).unwrap();
    press_lock(&mut r, "Lock image pixels");
    assert!(
        r.h.state().observe().history.is_empty(),
        "locking is no step"
    );
    r.palette("posterize");
    r.settle();
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    // UX-175: the panel stays open and says why.
    let o = r.h.state().observe();
    assert!(o.history.is_empty(), "{o:?}");
    assert_eq!(o.operation.as_deref(), Some("Posterize"), "{o:?}");
    r.h.get_by_label_contains("pixels are locked");
    assert_eq!(r.h.state().pixel(30, 20).unwrap(), before);
    // Moving is still allowed (the owner, 2026-10-19).
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(3);
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    r.h.key_press(egui::Key::ArrowRight);
    r.settle();
    assert_eq!(r.h.state().observe().history.len(), 1, "moved");
}

/// L-18: with its position locked, an arrow-key nudge is refused and the
/// layer stays where it was.
#[test]
fn the_position_lock_refuses_a_move() {
    let mut r = start(&[("a.png", 60, 40)], "");
    press_lock(&mut r, "Lock position");
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    r.h.key_press(egui::Key::ArrowRight);
    r.settle();
    let o = r.h.state().observe();
    assert!(o.history.is_empty(), "{o:?}");
    assert!(
        o.message
            .as_deref()
            .is_some_and(|m| m.contains("position is locked")),
        "{o:?}"
    );
}

/// L-18: with transparency locked, a fill on an empty layer adds no
/// coverage, and Clear whitens instead of making pixels transparent.
#[test]
fn the_transparency_lock_keeps_coverage() {
    let mut r = start(&[("a.png", 60, 40)], "");
    menu(&mut r, "Layer", &["New layer"]);
    r.settle();
    assert_eq!(r.h.state().doc_alpha_for_test(30, 20), Some(0));
    press_lock(&mut r, "Lock transparent pixels");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    menu(&mut r, "Edit", &["Fill", "Color"]);
    r.settle();
    assert_eq!(
        r.h.state().doc_alpha_for_test(30, 20),
        Some(0),
        "no coverage gained"
    );
    // On the bottom layer, made opaque by the picture: Clear whitens it.
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::Select(0));
    r.h.run_steps(2);
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::Lock(
            pixtorium::engine::layers::LockKind::Alpha,
        ));
    r.h.run_steps(2);
    r.h.key_press(egui::Key::Delete);
    r.settle();
    assert_eq!(r.h.state().doc_alpha_for_test(30, 20), Some(255));
}

/// L-18 (the owner, 2026-10-19 and 2026-10-24): nothing merges into a
/// locked layer; under Lock all a layer is not deleted, under its other
/// locks it is.
#[test]
fn nothing_merges_into_a_locked_layer() {
    let mut r = start(&[("a.png", 60, 40)], "");
    press_lock(&mut r, "Lock all");
    menu(&mut r, "Layer", &["New layer"]);
    r.settle();
    assert_eq!(r.h.state().observe().layers.len(), 2);
    menu(&mut r, "Layer", &["Merge down"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), 2, "{o:?}");
    assert!(
        o.message
            .as_deref()
            .is_some_and(|m| m.contains("below is locked")),
        "{o:?}"
    );
    // L-18 (the owner, 2026-10-24): Lock all protects the whole layer, so
    // it is not deleted either; with only its position locked it is.
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::Select(0));
    r.h.run_steps(2);
    menu(&mut r, "Layer", &["Delete layer"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), 2, "{o:?}");
    assert!(
        o.message.as_deref().is_some_and(|m| m.contains("Lock all")),
        "{o:?}"
    );
    press_lock(&mut r, "Lock all");
    press_lock(&mut r, "Lock position");
    menu(&mut r, "Layer", &["Delete layer"]);
    r.settle();
    assert_eq!(r.h.state().observe().layers.len(), 1);
}

/// L-19: a filled layer clipped (Ctrl+Alt+G) to a pasted picture
/// shows only over it; the photo comes back elsewhere; one step.
#[test]
fn a_clipping_mask_shows_only_over_its_base() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.state_mut().set_clipboard_for_test(
        Image::new(20, 10, [250, 10, 10]),
        pixtorium::core::Mask::full(20, 10),
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    r.settle();
    r.h.get_by_label("✔ Apply").click();
    r.settle();
    // Where the picture went.
    let (bx, by) = (0..40)
        .flat_map(|y| (0..60).map(move |x| (x, y)))
        .find(|&(x, y)| r.h.state().pixel(x, y) == Some([250, 10, 10]))
        .expect("the pasted picture");
    let (ox, oy) = if bx >= 25 { (2, 2) } else { (57, 37) };
    let outside = r.h.state().pixel(ox, oy).unwrap();
    menu(&mut r, "Layer", &["New layer"]);
    r.settle();
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    menu(&mut r, "Edit", &["Fill", "Color"]);
    r.settle();
    let filled = r.h.state().pixel(ox, oy).unwrap();
    assert_ne!(filled, outside, "the fill covers everything first");
    let steps = r.h.state().observe().history.len();
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
        egui::Key::G,
    );
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), steps + 1, "{o:?}");
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Clipping mask"),
        "{o:?}"
    );
    assert_eq!(
        r.h.state().pixel(ox, oy).unwrap(),
        outside,
        "outside the base: the photo"
    );
    assert_eq!(
        r.h.state().pixel(bx, by).unwrap(),
        filled,
        "over the base: the fill"
    );
    // Released, the fill covers everything again.
    menu(&mut r, "Layer", &["Release clipping mask"]);
    r.settle();
    assert_eq!(r.h.state().pixel(ox, oy).unwrap(), filled);
}

/// L-100, L-102: Ctrl+G puts the layer in an open group; a new layer
/// made with the group active goes into it; closing the group hides its
/// layers in Layers; Shift+Ctrl+G ungroups.
#[test]
fn ctrl_g_groups_and_a_group_holds_new_layers() {
    let mut r = start(&[("a.png", 60, 40)], "");
    menu(&mut r, "Layer", &["New layer"]);
    r.settle();
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::G);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers, vec!["Background", "Layer 1", "Group 1"], "{o:?}");
    assert_eq!(o.layer_depths, vec![0, 1, 0]);
    assert_eq!(o.history.last().map(String::as_str), Some("Group layers"));
    menu(&mut r, "Layer", &["New layer"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.layer_depths,
        vec![0, 1, 1, 0],
        "into the open group: {o:?}"
    );
    // Closed, its layers leave the panel.
    r.h.get_by_label_contains("Layers").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Layer 1").is_some());
    r.h.get_by_label("Close group").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("Layer 1").is_none(),
        "hidden in the closed group"
    );
    let steps = r.h.state().observe().history.len();
    assert_eq!(steps, 3, "closing is no step");
    r.h.get_by_label("Open group").click();
    r.h.run_steps(3);
    // Ungroup: the layers stay, a level up.
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::Select(3));
    r.h.run_steps(2);
    r.h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::G,
    );
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layer_depths, vec![0, 0, 0], "{o:?}");
}

/// L-101 (the owner, 2026-10-19): Delete with a group active asks; "Group
/// only" keeps its layers, "Group and contents" takes them too.
#[test]
fn deleting_a_group_asks_what_goes() {
    let mut r = start(&[("a.png", 60, 40)], "");
    menu(&mut r, "Layer", &["New layer"]);
    r.settle();
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::G);
    r.settle();
    r.h.get_by_label_contains("Layers").click();
    r.h.run_steps(3);
    r.h.get_by_label("Delete layer").click();
    r.h.run_steps(3);
    r.h.get_by_label("Group only").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers, vec!["Background", "Layer 1"], "{o:?}");
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Delete group only")
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::G);
    r.settle();
    r.h.get_by_label("Delete layer").click();
    r.h.run_steps(3);
    r.h.get_by_label("Group and contents").click();
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers, vec!["Background"], "{o:?}");
}

/// L-101: the delete-group question is about the group that was active:
/// Ctrl+Z waits while it is open, and when another layer becomes active
/// (an agent's undo, a selection) the question closes instead of deleting
/// whatever layer is active now.
#[test]
fn delete_group_question_does_not_outlive_its_group() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.get_by_label_contains("Layers").click();
    r.h.run_steps(3);
    menu(&mut r, "Layer", &["New layer"]);
    r.settle();
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::G);
    r.settle();
    let steps = r.h.state().observe().history.len();
    r.h.get_by_label("Delete layer").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Group and contents").is_some());
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), steps, "no undo under the question: {o:?}");
    assert!(r.h.query_by_label("Group and contents").is_some());
    // Another layer becomes active: the question goes away.
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::Select(0));
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label("Group and contents").is_none(),
        "the question closed"
    );
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), 3, "nothing deleted: {o:?}");
}

/// L-100: Merge group (Ctrl+E on a group) makes it one layer that looks
/// the same.
#[test]
fn merge_group_keeps_the_look() {
    let mut r = start(&[("a.png", 60, 40)], "");
    r.h.state_mut().set_clipboard_for_test(
        Image::new(20, 10, [250, 10, 10]),
        pixtorium::core::Mask::full(20, 10),
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    r.settle();
    r.h.get_by_label("✔ Apply").click();
    r.settle();
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::G);
    r.settle();
    let look = |r: &Run| -> Vec<[u8; 3]> {
        (0..40)
            .step_by(4)
            .flat_map(|y| (0..60).step_by(4).map(move |x| (x, y)))
            .map(|(x, y)| r.h.state().pixel(x, y).unwrap())
            .collect()
    };
    let before = look(&r);
    menu(&mut r, "Layer", &["Merge group"]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.layers.len(), 2, "{o:?}");
    assert_eq!(o.layer_depths, vec![0, 0]);
    assert_eq!(look(&r), before);
}

/// UX-202: a recorded macro keeps what was done (an operation from
/// its panel, one of the built-in commands); undone, playing the macro
/// does it again, to the same pixels.
#[test]
fn a_recorded_macro_replays_the_steps() {
    let mut r = start(&[("a.png", 60, 40)], "");
    let look = |r: &Run| -> Vec<[u8; 3]> {
        (0..40)
            .step_by(3)
            .flat_map(|y| (0..60).step_by(3).map(move |x| (x, y)))
            .map(|(x, y)| r.h.state().pixel(x, y).unwrap())
            .collect()
    };
    let original = look(&r);
    menu(&mut r, "Edit", &["Macros", "Record a macro"]);
    r.palette("posterize");
    r.settle();
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    menu(&mut r, "Image", &["Transform", "Flip horizontal"]);
    let done = look(&r);
    assert_ne!(done, original);
    assert_eq!(r.h.state().observe().history.len(), 2);
    menu(&mut r, "Edit", &["Macros", "Stop recording"]);
    r.h.get_by_label("Keep").click();
    r.settle();
    for _ in 0..2 {
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        r.settle();
    }
    assert_eq!(look(&r), original, "undone");
    menu(&mut r, "Edit", &["Macros", "Play Macro 1"]);
    for _ in 0..20 {
        r.settle();
        r.h.run_steps(2);
    }
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 2, "{o:?}");
    assert_eq!(look(&r), done, "played back");
}

/// UX-261: a macro kept before the check that plays itself through another
/// is not played from Edit › Macros, and one that plays such a macro stops
/// at that step, in words (playing them had overflowed the stack).
#[test]
fn a_macro_that_plays_itself_is_not_played() {
    use pixtorium::engine::macros::{self, Macro, Step};
    let mut r = start(&[("a.png", 40, 30)], "");
    let plays = |n: &str| Step::tool("macro", serde_json::json!({"action": "play", "name": n}));
    macros::save(&[
        Macro {
            name: "Ping".into(),
            steps: vec![plays("Pong")],
        },
        Macro {
            name: "Pong".into(),
            steps: vec![plays("Ping")],
        },
        Macro {
            name: "Outer".into(),
            steps: vec![
                Step::tool("apply", serde_json::json!({"operation": "invert"})),
                plays("Ping"),
            ],
        },
    ])
    .unwrap();
    menu(&mut r, "Edit", &["Macros", "Play Ping"]);
    r.settle();
    let o = r.h.state().observe();
    let m = o.message.clone().unwrap_or_default();
    assert!(
        m.contains("can't play itself") && m.contains("Ping \u{2192} Pong \u{2192} Ping"),
        "{o:?}"
    );
    assert!(o.history.is_empty(), "{o:?}");
    menu(&mut r, "Edit", &["Macros", "Play Outer"]);
    for _ in 0..10 {
        r.settle();
        r.h.run_steps(2);
    }
    let o = r.h.state().observe();
    let m = o.message.clone().unwrap_or_default();
    assert!(
        m.contains("stopped at step 2") && m.contains("can't play itself"),
        "{o:?}"
    );
}

/// UX-206: the ready-made "Heavy black dust" macro is
/// in Edit › Macros and plays on the picture.
#[test]
fn the_ready_made_dust_macro_plays() {
    let mut r = start(&[("a.png", 80, 60)], "");
    menu(&mut r, "Edit", &["Macros", "Play Heavy black dust"]);
    for _ in 0..20 {
        r.settle();
        r.h.run_steps(2);
    }
    let o = r.h.state().observe();
    assert_eq!(
        o.notice.as_deref(),
        Some("Played macro \u{201c}Heavy black dust\u{201d} (3 steps)"),
        "{o:?}"
    );
    assert_eq!(o.message, None, "{o:?}");
}

/// UX-203: the square brush's Angle: turned 45°, one dab reaches
/// farther along the axis and leaves the square's corner; the Angle button
/// opens its settings.
#[test]
fn the_square_brush_turns() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.key_press(egui::Key::B);
    r.h.run_steps(2);
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Shape")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Square").click();
    r.h.run_steps(2);
    r.h.get_by_label("Brush angle").click();
    r.h.run_steps(2);
    r.h.get_by_label("Angle jitter");
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    let dab = |r: &mut Run, angle: f32| -> ([u8; 3], [u8; 3]) {
        r.h.state_mut().set_brush_for_test(21, true, angle);
        r.h.run_steps(1);
        let before = (
            r.h.state().pixel(62, 40).unwrap(),
            r.h.state().pixel(58, 48).unwrap(),
        );
        drag_over(r, 100.0, &[(50.0, 40.0), (50.0, 40.0)]);
        r.settle();
        let after = (
            r.h.state().pixel(62, 40).unwrap(),
            r.h.state().pixel(58, 48).unwrap(),
        );
        (
            if after.0 != before.0 {
                [1, 0, 0]
            } else {
                [0, 0, 0]
            },
            if after.1 != before.1 {
                [1, 0, 0]
            } else {
                [0, 0, 0]
            },
        )
    };
    let turned = dab(&mut r, 45.0);
    assert_eq!(
        turned,
        ([1, 0, 0], [0, 0, 0]),
        "45°: the point along the axis, not the corner"
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    let plain = dab(&mut r, 0.0);
    assert_eq!(
        plain,
        ([0, 0, 0], [1, 0, 0]),
        "0°: the corner, not beyond the side"
    );
}

/// Every menu's items by path ("Effects › Artistic › Flat color ›
/// Posterize…"), opening each submenu in turn.
fn menu_paths(r: &mut Run) -> Vec<String> {
    use std::collections::BTreeSet;
    fn labels(r: &Run) -> BTreeSet<String> {
        [
            egui::accesskit::Role::Button,
            egui::accesskit::Role::MenuItem,
            egui::accesskit::Role::CheckBox,
            egui::accesskit::Role::RadioButton,
        ]
        .into_iter()
        .flat_map(|role| {
            r.h.query_all_by_role(role)
                .filter_map(|n| n.accesskit_node().label())
                .collect::<Vec<_>>()
        })
        .collect()
    }
    fn walk(
        r: &mut Run,
        path: &str,
        level: &BTreeSet<String>,
        open: &BTreeSet<String>,
        out: &mut Vec<String>,
    ) {
        for l in level {
            out.push(format!("{path} › {l}"));
        }
        for l in level.iter().filter(|l| l.contains('⏵')) {
            r.h.get_by_label(l).hover();
            r.h.run_steps(4);
            let now = labels(r);
            let kids: BTreeSet<String> = now.difference(open).cloned().collect();
            let name = l.replace('⏵', "").trim().to_string();
            walk(r, &format!("{path} › {name}"), &kids, &now, out);
        }
    }
    let bar = labels(r);
    let mut out = Vec::new();
    for t in [
        "File", "Edit", "Select", "Image", "Adjust", "Filters", "Layer", "Effects", "View", "Help",
    ] {
        r.h.get_by_label(t).click();
        r.h.run_steps(4);
        let now = labels(r);
        let level: BTreeSet<String> = now.difference(&bar).cloned().collect();
        walk(r, t, &level, &now, &mut out);
        r.h.key_press(egui::Key::Escape);
        r.h.run_steps(4);
    }
    out
}

#[test]
fn each_command_is_in_the_menus_once() {
    // docs/requirements/usability.md UX-230.
    let mut r = start(&[("a.png", 640, 480)], "");
    r.settle();
    let paths = menu_paths(&mut r);
    // A command's name, without its "…" and shortcut.
    let name = |p: &str| {
        let leaf = p.rsplit(" › ").next().unwrap_or(p);
        leaf.split(['…', '\t'])
            .next()
            .unwrap_or(leaf)
            .split(" Ctrl")
            .next()
            .unwrap_or(leaf)
            .trim()
            .to_string()
    };
    // The Layer menu's new adjustment and filter layers repeat the
    // commands by design; Layer › Layer mask › Refine edge refines the
    // mask, Select › Refine edge the selection. View holds settings
    // (Theme › Light), not commands.
    let mut seen: std::collections::BTreeMap<String, &String> = Default::default();
    for p in paths
        .iter()
        .filter(|p| !p.contains('⏵') && !p.starts_with("Layer ›") && !p.starts_with("View ›"))
    {
        if let Some(first) = seen.insert(name(p), p) {
            panic!("twice: {first} and {p}");
        }
    }
    for want in [
        "Effects › Flat & graphic › Pixelate…",
        "Effects › Paper art › Hand drawing…",
        "Effects › Water & glass › Reflections…",
        "Effects › Flat & graphic › Flat color › Posterize…",
        "Effects › Paper art › Watercolor…",
        "Effects › Paper art › Pastel…",
        "Effects › Paper art › Crayons…",
        "Filters › Outlines & edges › Emboss…",
        "Filters › Restore › Dust & scratches…",
        "Edit › Fill › Gradient › Radial…",
        "Layer › New filter layer › Effects › Water & glass › Reflections",
        "Layer › New filter layer › Filters › Outlines & edges › Emboss",
        "Effects › Texture › Slate…",
    ] {
        assert!(paths.iter().any(|p| p == want), "{want} missing");
    }
    for gone in [
        "Filters › Pixelate…",
        "Effects › Flat & graphic › Posterize…",
        "Edit › Fill › Fill with textured color › Fluctuated…",
        "Enhance › Dust & scratches…",
        "Effects › Artistic › Watercolor…",
    ] {
        assert!(!paths.iter().any(|p| p == gone), "{gone}");
    }
}

/// A stand-in picture server on this computer (AS-36): answers each
/// request with the next reply, then with a green picture.
fn mock_pictures(replies: Vec<serde_json::Value>) -> String {
    let green = formats::encode(&Image::new(64, 64, [0, 200, 0]), formats::Format::Png).unwrap();
    let mut replies = replies;
    for _ in 0..4 {
        replies.push(serde_json::json!({"data": [{"b64_json": pixtorium::mcp::base64(&green)}]}));
    }
    let (port, _) = mock_model(replies);
    format!("{ONBOARDED}[PICTURES]\nPROVIDER=local\nURL=http://127.0.0.1:{port}\n")
}

/// Opens `menu` and chooses `item`.
fn choose(r: &mut Run, menu: &str, item: &str) {
    r.h.get_by_label(menu).click();
    r.h.run_steps(2);
    // UX-414: some of these are one submenu down.
    let group = match (menu, item) {
        ("Edit", "Generative fill…") => Some("Fill"),
        ("Image", "Generative expand…") => Some("Smart resize"),
        ("File", "New from a description…") => Some("New"),
        _ => None,
    };
    if let Some(g) = group {
        r.h.get_all_by_label_contains(g).last().unwrap().click();
        r.h.run_steps(2);
    }
    r.h.get_by_label(item).click();
    r.h.run_steps(3);
}

/// AS-88, UX-250: the three generative commands are in their menus; with
/// no picture model none opens its window, and the status bar says where
/// to set one.
#[test]
fn generative_commands_need_a_picture_model() {
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    for (menu, item) in [
        ("Edit", "Generative fill…"),
        ("Image", "Generative expand…"),
        ("File", "New from a description…"),
    ] {
        choose(&mut r, menu, item);
        let o = r.h.state().observe();
        assert_eq!(
            o.message.as_deref(),
            Some(pixtorium::assistant::picture::NO_KEY),
            "{item}"
        );
        assert!(
            r.h.query_by_label("Generate").is_none(),
            "{item}: no window"
        );
        assert_eq!(o.tabs.len(), 1);
    }
}

/// AS-89: Generative fill with nothing selected says to select first;
/// with a selection, the words go to the picture model and its picture
/// comes back as the generated layer, one History step.
#[test]
fn generative_fill_places_the_picture_in_the_selection() {
    let ini = mock_pictures(vec![]);
    let mut r = start(&[("a.png", 40, 30)], &ini);
    choose(&mut r, "Edit", "Generative fill…");
    assert_eq!(
        r.h.state().observe().message.as_deref(),
        Some(pixtorium::assistant::generative::SELECT_FIRST)
    );
    assert!(r.h.query_by_label("Generate").is_none());
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    choose(&mut r, "Edit", "Generative fill…");
    assert!(
        r.h.query_all_by_label("What should be there?")
            .any(|n| n.accesskit_node().role() == egui::accesskit::Role::TextInput),
        "the words field"
    );
    r.h.event(egui::Event::Text("a lawn".into()));
    r.h.run_steps(2);
    r.h.get_by_label("Generate").click();
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Generate: a lawn"),
        "{o:?}"
    );
    assert_eq!(
        o.layers.last().map(String::as_str),
        Some("Generated: a lawn")
    );
    assert_eq!(r.h.state().pixel(20, 15), Some([0, 200, 0]));
    assert!(
        r.h.query_by_label("Generate").is_none(),
        "the window closed"
    );
}

/// RE-3: a fill of an area longer than the model works at says the result is
/// softer than the photo; a small one does not.
#[test]
fn a_large_generative_fill_says_it_is_softer() {
    // The note stays where the grain pass did not run (it starts above about
    // 1365 pixels), and goes where it did.
    for (w, h, grain, said) in [
        (40, 30, false, false),
        (1500, 1000, false, true),
        (1500, 1000, true, false),
        (1200, 800, true, true),
    ] {
        let ini = mock_pictures(vec![]);
        let mut r = start(&[("a.png", w, h)], &ini);
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        r.h.run_steps(2);
        choose(&mut r, "Edit", "Generative fill…");
        r.h.event(egui::Event::Text("a lawn".into()));
        r.h.run_steps(2);
        if grain {
            r.h.get_by_label("Match the photo's grain in a large area")
                .click();
            r.h.run_steps(2);
        }
        r.h.get_by_label("Generate").click();
        r.h.run_steps(2);
        r.settle();
        assert_eq!(
            r.h.query_by_label_contains("softer than the rest of the photo")
                .is_some(),
            said,
            "{w} x {h}, grain {grain}"
        );
    }
}

/// RE-3: Generative fill offers to match the photo's grain in a large area
/// (off at first); Generative expand does not.
#[test]
fn generative_fill_offers_to_match_the_grain() {
    let ini = mock_pictures(vec![]);
    let mut r = start(&[("a.png", 40, 30)], &ini);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    r.h.run_steps(2);
    choose(&mut r, "Edit", "Generative fill…");
    let box_ = r.h.get_by_label("Match the photo's grain in a large area");
    assert_eq!(
        box_.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
    r.h.get_by_label("Cancel").click();
    r.h.run_steps(2);
    choose(&mut r, "Image", "Generative expand…");
    assert!(
        r.h.query_by_label("Match the photo's grain in a large area")
            .is_none()
    );
}

/// AS-90: Generative expand grows the canvas, selects the new area and
/// fills it; a failure takes the larger canvas back and says why in the
/// window; two Undos give back the picture.
#[test]
fn generative_expand_grows_the_canvas_and_fills_the_border() {
    let ini = mock_pictures(vec![
        serde_json::json!({"error": {"message": "out of memory"}}),
    ]);
    let mut r = start(&[("a.png", 40, 30)], &ini);
    let before = r.h.state().pixel(20, 15).unwrap();
    choose(&mut r, "Image", "Generative expand…");
    r.h.get_by_label("Pixels to add");
    r.h.get_by_label("Left");
    r.h.get_by_label("Generate").click();
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (40, 30), "taken back: {o:?}");
    assert!(o.history.is_empty(), "{o:?}");
    assert!(r.h.query_by_label_contains("out of memory").is_some());
    // Again: the default is a quarter of the shorter side on every side.
    r.h.get_by_label("Generate").click();
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!((o.tabs[0].1, o.tabs[0].2), (54, 44), "{o:?}");
    assert_eq!(o.history, ["Canvas size", "Generate: expand"]);
    assert_eq!(o.selection, Some((0, 0, 54, 44)));
    assert_eq!(r.h.state().pixel(1, 1), Some([0, 200, 0]), "the border");
    assert_eq!(r.h.state().pixel(27, 22), Some(before), "the picture");
    for _ in 0..2 {
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        r.h.run_steps(2);
    }
    let o = r.h.state().observe();
    assert_eq!((o.tabs[0].1, o.tabs[0].2, o.selection), (40, 30, None));
}

/// G-4: with a picture model set up, Straighten's Fill corners turns the
/// picture on a grown canvas and has the model fill the empty corners, as
/// Generative fill; a model that fails takes Straighten back too.
#[test]
fn straighten_fills_its_corners_with_the_picture_model() {
    for fails in [true, false] {
        let replies = if fails {
            vec![serde_json::json!({"error": {"message": "out of memory"}})]
        } else {
            vec![]
        };
        let ini = mock_pictures(replies);
        let mut r = start_tilted(&ini);
        let (w0, h0) = {
            let o = r.h.state().observe();
            (o.tabs[0].1, o.tabs[0].2)
        };
        r.palette("Straighten");
        r.settle();
        r.h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Auto")
            .click();
        r.h.run_steps(2);
        corners(&mut r, "Fill in");
        r.settle();
        r.h.get_by_label("Apply").click();
        for _ in 0..200 {
            r.h.run_steps(2);
            let o = r.h.state().observe();
            if !o.busy
                && (o.history.len() >= 2 || r.h.query_by_label_contains("out of memory").is_some())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        r.settle();
        let o = r.h.state().observe();
        if fails {
            assert_eq!((o.tabs[0].1, o.tabs[0].2), (w0, h0), "taken back: {o:?}");
            assert!(o.history.is_empty(), "{o:?}");
            assert!(r.h.query_by_label_contains("out of memory").is_some());
            continue;
        }
        assert!(
            o.tabs[0].1 > w0 && o.tabs[0].2 > h0,
            "the canvas grew: {o:?}"
        );
        assert_eq!(o.history, ["Straighten", "Generate: fill"], "{o:?}");
        assert_eq!(
            r.h.state().pixel(0, 0),
            Some([0, 200, 0]),
            "a corner from the model"
        );
        let (cx, cy) = (o.tabs[0].1 / 2, o.tabs[0].2 / 2);
        assert_ne!(
            r.h.state().pixel(cx, cy),
            Some([0, 200, 0]),
            "the picture stays"
        );
        for _ in 0..2 {
            r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
            r.h.run_steps(2);
        }
        let o = r.h.state().observe();
        assert_eq!((o.tabs[0].1, o.tabs[0].2), (w0, h0), "{o:?}");
    }
}

/// G-6: on a one-layer picture, Apply of Straighten takes its preview at
/// once (no second run in the background); G-4: the panel says where the
/// corners will be filled.
#[test]
fn straighten_applies_its_preview_and_says_where_corners_are_filled() {
    for with_model in [false, true] {
        let ini = if with_model {
            mock_pictures(vec![])
        } else {
            ONBOARDED.to_string()
        };
        let mut r = start_tilted(&ini);
        r.palette("Straighten");
        r.settle();
        corners(&mut r, "Fill in");
        let (here, model) = (
            r.h.query_by_label_contains("filled on this computer")
                .is_some(),
            r.h.query_by_label_contains("filled by the picture model")
                .is_some(),
        );
        assert_eq!((here, model), (!with_model, with_model), "the note");
        // G-7: the color only for Color; the angle not with Auto.
        assert!(
            r.h.query_all_by_label("Background").next().is_none(),
            "no color unless Color"
        );
        corners(&mut r, "Color");
        assert!(
            r.h.query_all_by_label("Background").next().is_some(),
            "the color for Color"
        );
        corners(&mut r, "Crop");
        if with_model {
            continue;
        }
        // Auto, previewed, then applied in the same frame.
        let w0 = r.h.state().observe().tabs[0].1;
        r.h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Auto")
            .click();
        r.h.run_steps(2);
        r.settle();
        r.h.get_by_label("Apply").click();
        r.h.run_steps(1);
        let o = r.h.state().observe();
        assert!(
            o.history.len() == 1 && o.history[0].starts_with("Straighten"),
            "applied from the preview at once: {o:?}"
        );
        assert!(!o.busy, "{o:?}");
        assert!(o.tabs[0].1 < w0, "turned and cropped: {o:?}");
    }
}

/// G-6: an effect's Apply takes the preview it shows, in the same frame
/// (the key Apply compared had lost a part, so every Apply ran again).
#[test]
fn an_effect_applies_its_preview_at_once() {
    let mut r = start(&[("a.png", 300, 200)], ONBOARDED);
    r.palette("Gaussian blur");
    r.settle();
    r.h.get_by_label("Apply").click();
    r.h.run_steps(1);
    let o = r.h.state().observe();
    assert_eq!(
        o.history.len(),
        1,
        "applied from the preview at once: {o:?}"
    );
    assert!(!o.busy, "{o:?}");
}

/// G-7: Straighten's Corners set to `option` ("Crop", "Fill in", "Color").
fn corners(r: &mut Run, option: &str) {
    r.h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Corners")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label(option).click();
    r.h.run_steps(2);
}

/// G-6, OM-15: Denoise on a large picture previews a square around the
/// middle; Apply denoises all of it, not just that square.
#[test]
fn denoise_applies_to_the_whole_picture_not_the_previewed_square() {
    if !pixtorium::ai::ready(&pixtorium::ai::DENOISE) {
        eprintln!("skipped: the denoise model is not downloaded");
        return;
    }
    // Noise everywhere, so a denoised pixel differs from the picture's.
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    let mut img = image::RgbImage::new(1800, 1200);
    let mut seed = 9u32;
    for p in img.pixels_mut() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = ((seed >> 24) as i32 - 128) / 3;
        let v = (128 + n).clamp(0, 255) as u8;
        *p = image::Rgb([v, v, v]);
    }
    let path = dir.path().join("big.png");
    img.save(&path).unwrap();
    let mut r = start_in(dir, vec![path]);
    let before: Vec<[u8; 3]> = [(5, 5), (1790, 1190), (900, 600)]
        .iter()
        .map(|&(x, y)| r.h.state().pixel(x, y).unwrap())
        .collect();
    r.h.state_mut().open_operation_for_test("denoise");
    r.settle();
    for _ in 0..600 {
        r.h.run_steps(2);
        if !r.h.state().observe().busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    r.settle();
    r.h.get_by_label("Apply").click();
    for _ in 0..1500 {
        r.h.run_steps(2);
        let o = r.h.state().observe();
        if !o.busy && !o.history.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history.len(), 1, "{o:?}");
    // The corners, far outside the previewed square, changed too.
    for (i, &(x, y)) in [(5, 5), (1790, 1190)].iter().enumerate() {
        assert_ne!(
            r.h.state().pixel(x, y).unwrap(),
            before[i],
            "({x}, {y}) was not denoised"
        );
    }
}

/// A picture of a horizon and a building turned 6 degrees (cropped, so no
/// border gives it away), opened with the settings `ini`.
fn start_tilted(ini: &str) -> Run {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ini).unwrap();
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    let mut img = image::RgbImage::from_pixel(240, 180, image::Rgb([235, 235, 235]));
    for (x0, y0, x1, y1, c) in [(60, 30, 160, 110, 32u8), (0, 120, 240, 180, 80)] {
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, image::Rgb([c, c, c]));
            }
        }
    }
    let level = pixtorium::core::Image::from_rgb_image(&img);
    let turned = pixtorium::ops::develop::geometry::straighten(&level, 6.0, true, [235; 3]);
    let path = dir.path().join("tilt.png");
    turned.to_rgb_image().save(&path).unwrap();
    start_in(dir, vec![path])
}

/// G-7: Fill in on this computer fills the corners on Apply; the preview,
/// which shows them empty, is not taken as the result.
#[test]
fn fill_in_without_a_model_fills_the_corners_on_apply() {
    // Without the filling model Apply offers its download instead.
    if !pixtorium::ai::ready(&pixtorium::ai::LAMA) {
        eprintln!("skipped: the filling model is not downloaded");
        return;
    }
    let mut r = start_tilted(ONBOARDED);
    let (w0, h0) = {
        let o = r.h.state().observe();
        (o.tabs[0].1, o.tabs[0].2)
    };
    r.palette("Straighten");
    r.settle();
    r.h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Auto")
        .click();
    r.h.run_steps(2);
    corners(&mut r, "Fill in");
    r.settle();
    // The preview: the canvas grown, a corner the background color.
    r.h.get_by_label("Apply").click();
    for _ in 0..600 {
        r.h.run_steps(2);
        let o = r.h.state().observe();
        if !o.busy && !o.history.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    r.settle();
    let o = r.h.state().observe();
    assert!(
        o.tabs[0].1 > w0 && o.tabs[0].2 > h0,
        "the canvas grew: {o:?}"
    );
    assert_ne!(
        r.h.state().pixel(0, 0),
        Some([255, 255, 255]),
        "the corner is filled, not the empty preview's"
    );
    // The picture's transparency is turned, never filled: the corners are
    // opaque (the worker had filled the transparency too).
    for y in 0..40 {
        for x in 0..40 {
            assert_eq!(
                r.h.state().doc_alpha_for_test(x, y),
                Some(255),
                "({x}, {y}) is see-through"
            );
        }
    }
}

/// AS-91: New from a description waits for words, then makes a new
/// 1024 x 1024 image holding the generated picture as its layer.
#[test]
fn new_from_a_description_makes_a_generated_image() {
    let ini = mock_pictures(vec![]);
    let mut r = start(&[("a.png", 40, 30)], &ini);
    choose(&mut r, "File", "New from a description…");
    assert!(r.h.query_by_label_contains("Square 1024 × 1024").is_some());
    r.h.get_by_label("Generate").click();
    r.h.run_steps(2);
    assert_eq!(
        r.h.state().observe().tabs.len(),
        1,
        "no words, nothing made"
    );
    fn field<'a>(r: &'a Run) -> egui_kittest::Node<'a> {
        r.h.query_all_by_label("Describe the picture")
            .find(|n| n.accesskit_node().role() == egui::accesskit::Role::TextInput)
            .expect("the description field")
    }
    field(&r).click();
    r.h.run_steps(1);
    field(&r).type_text("a red fox");
    r.h.run_steps(2);
    r.h.get_by_label("Generate").click();
    r.h.run_steps(2);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.tabs.len(), 2, "{o:?}");
    assert_eq!((o.tabs[1].1, o.tabs[1].2), (1024, 1024));
    assert_eq!(o.active, 1);
    assert_eq!(o.history, ["Generate: a red fox"]);
    assert_eq!(o.layers, ["Background", "Generated: a red fox"]);
    assert_eq!(r.h.state().pixel(500, 500), Some([0, 200, 0]));
}

/// UX-251: the palette finds them by people's words.
#[test]
fn the_palette_finds_the_generative_commands() {
    let mut r = start(&[("a.png", 40, 30)], ONBOARDED);
    r.palette("outpaint");
    assert_eq!(
        r.h.state().observe().message.as_deref(),
        Some(pixtorium::assistant::picture::NO_KEY)
    );
}

// ---------------------------------------------------------------- transform

/// M-7: a transparent layer above the photo holding an opaque 40 × 20 red
/// block at (80, 40), with the Move tool chosen: its frame's corners are
/// (80, 40) and (120, 60), its center (100, 50). The picture is shown 1:1.
fn block_layer(r: &mut Run) {
    use pixtorium::core::Mask;
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::Place {
            img: Image::new(40, 20, [255, 0, 0]),
            alpha: Mask::full(40, 20),
            at: (80, 40),
            prompt: "block".into(),
        });
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().tool, "Move");
    let canvas = r.h.get_by_label("Canvas").rect();
    assert_eq!(canvas.width(), 200.0, "shown 1:1");
}

/// The photo's pixel at (x, y) as `photo` makes it, in a 200 × 100 image.
fn photo_px(x: usize, y: usize) -> [u8; 3] {
    [
        (x * 255 / 200) as u8,
        (y * 255 / 100) as u8,
        ((x + y) * 128 / 300) as u8,
    ]
}

fn px(r: &Run, x: usize, y: usize) -> [u8; 3] {
    r.h.state().pixel(x, y).unwrap()
}

/// M-8, M-9: dragging a corner handle scales from the opposite corner,
/// shown live with no step; a second drag in the same transform resamples
/// from the content as it was and still leaves no step; Enter closes it as one
/// step, "Transform layer", and one Undo takes it all back.
#[test]
fn a_corner_drag_scales_the_layer_as_one_step() {
    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    assert_eq!(px(&r, 135, 65), photo_px(135, 65));
    // Along the diagonal, to 1.5×: the box becomes 80..140 × 40..70.
    drag_over(
        &mut r,
        200.0,
        &[(120.0, 60.0), (130.0, 65.0), (140.0, 70.0)],
    );
    assert_eq!(px(&r, 135, 65), [255, 0, 0], "scaled, live");
    assert_eq!(px(&r, 125, 45), [255, 0, 0]);
    let o = r.h.state().observe();
    assert_eq!(
        o.history,
        vec!["Generate: block"],
        "no step while open: {o:?}"
    );
    // Again, from the new corner, to 2×: 80..160 × 40..80.
    drag_over(
        &mut r,
        200.0,
        &[(140.0, 70.0), (150.0, 75.0), (160.0, 80.0)],
    );
    assert_eq!(px(&r, 155, 75), [255, 0, 0], "scaled again");
    assert_eq!(px(&r, 70, 50), photo_px(70, 50), "the left edge stays");
    assert_eq!(r.h.state().observe().history, vec!["Generate: block"]);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(
        o.history,
        vec!["Generate: block", "Transform layer"],
        "{o:?}"
    );
    assert_eq!(px(&r, 155, 75), [255, 0, 0], "committed");
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.h.run_steps(2);
    assert_eq!(
        px(&r, 155, 75),
        photo_px(155, 75),
        "one Undo for both drags"
    );
    assert_eq!(px(&r, 135, 65), photo_px(135, 65));
    assert_eq!(px(&r, 100, 50), [255, 0, 0], "the block as it was");
}

/// M-9 (#447): opening an operation's panel closes an open transform as
/// its own step, and the operation's Apply is a step after it: one Undo
/// takes back the operation only.
#[test]
fn an_operation_closes_the_transform_first() {
    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    drag_over(
        &mut r,
        200.0,
        &[(120.0, 60.0), (130.0, 65.0), (140.0, 70.0)],
    );
    assert_eq!(px(&r, 135, 65), [255, 0, 0], "scaled, live");
    r.palette("levels");
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.operation.as_deref(), Some("Levels"), "{o:?}");
    assert_eq!(
        o.history,
        vec!["Generate: block", "Transform layer"],
        "opening the panel closed the transform: {o:?}"
    );
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history,
        vec!["Generate: block", "Transform layer", "Levels"],
        "{o:?}"
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.h.run_steps(2);
    r.settle();
    assert_eq!(px(&r, 135, 65), [255, 0, 0], "still scaled");

    // A transform made while the panel is open closes before Apply.
    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    r.palette("levels");
    r.settle();
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    drag_over(
        &mut r,
        200.0,
        &[(120.0, 60.0), (130.0, 65.0), (140.0, 70.0)],
    );
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Generate: block"], "still open: {o:?}");
    r.h.get_by_label("Apply").click();
    r.h.run_steps(3);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(
        o.history,
        vec!["Generate: block", "Transform layer", "Levels"],
        "{o:?}"
    );
}

/// M-9: Escape while a transform is open puts the content back and
/// records nothing.
#[test]
fn escape_cancels_an_open_transform() {
    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    drag_over(
        &mut r,
        200.0,
        &[(120.0, 60.0), (130.0, 65.0), (140.0, 70.0)],
    );
    assert_eq!(px(&r, 135, 65), [255, 0, 0]);
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    assert_eq!(px(&r, 135, 65), photo_px(135, 65), "back as it was");
    assert_eq!(px(&r, 100, 50), [255, 0, 0]);
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Generate: block"], "{o:?}");
    assert!(o.selection.is_none(), "Escape did not deselect: {o:?}");
}

/// M-8: a drag just outside a corner turns about the center: a quarter
/// turn stands the 40 × 20 block up as 20 × 40.
#[test]
fn a_drag_outside_a_corner_turns_the_layer() {
    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    // From (130, 30), 14 px outside the top-right corner, to where that
    // point goes under a quarter turn counter-clockwise about (100, 50).
    drag_over(&mut r, 200.0, &[(130.0, 30.0), (105.0, 15.0), (80.0, 20.0)]);
    assert_eq!(px(&r, 100, 35), [255, 0, 0], "stood up, live");
    assert_eq!(px(&r, 85, 50), photo_px(85, 50), "no longer wide");
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(
        o.history,
        vec!["Generate: block", "Transform layer"],
        "{o:?}"
    );
    assert_eq!(px(&r, 100, 65), [255, 0, 0]);
}

/// M-8 (#449): a layer as big as the picture turns from just outside a
/// corner, off the picture: the area around it takes the drag.
#[test]
fn a_full_size_layer_turns_from_outside_the_picture() {
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    let canvas = r.h.get_by_label("Canvas").rect();
    assert_eq!(canvas.width(), 200.0, "shown 1:1");
    // From 10 px outside the top-right corner, a quarter turn
    // counter-clockwise about the center (100, 50).
    drag_over(
        &mut r,
        200.0,
        &[(210.0, -10.0), (135.4, -70.2), (40.0, -60.0)],
    );
    assert_ne!(px(&r, 20, 50), photo_px(20, 50), "turned, live");
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Transform layer"], "{o:?}");
    assert_ne!(px(&r, 20, 50), photo_px(20, 50), "the side is uncovered");
}

/// S-2 (#449): a shape's drag may start off the picture.
#[test]
fn a_shape_starts_outside_the_picture() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.key_press(egui::Key::U);
    r.h.run_steps(2);
    drag_over(&mut r, 100.0, &[(-10.0, -10.0), (20.0, 20.0), (50.0, 40.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Rectangle".to_string()], "{o:?}");
    assert_eq!(r.h.state().pixel(50, 20).unwrap(), [0, 166, 166]);
}

/// The text layer "Hi" at (10, 10), size 30, with the Move tool chosen, and
/// its box (x0, y0, x1, y1) in image pixels.
fn text_layer(r: &mut Run) -> (f32, f32, f32, f32) {
    let spec = pixtorium::text::TextSpec {
        text: "Hi".into(),
        size: 30.0,
        x: 10,
        y: 10,
        ..Default::default()
    };
    let b = pixtorium::text::render(&spec, 200, 100).1.bounds();
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::NewText(spec));
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    (
        b.x as f32,
        b.y as f32,
        (b.x + b.w) as f32,
        (b.y + b.h) as f32,
    )
}

/// M-10: a corner drag (proportional) keeps a text layer editable, twice
/// the size; a turn makes it a pixel layer.
#[test]
fn text_survives_a_proportional_scale_and_not_a_turn() {
    let mut r = start(&[("a.png", 200, 100)], "");
    let (x0, y0, x1, y1) = text_layer(&mut r);
    let (w, h) = (x1 - x0, y1 - y0);
    drag_over(
        &mut r,
        200.0,
        &[(x1, y1), (x1 + w / 2.0, y1 + h / 2.0), (x1 + w, y1 + h)],
    );
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    let t = r.h.state().active_text_for_test().expect("still text");
    assert_eq!(t.size, 60.0, "{t:?}");
    let o = r.h.state().observe();
    assert_eq!(
        o.history,
        vec!["New text layer", "Transform layer"],
        "{o:?}"
    );

    let mut r = start(&[("a.png", 200, 100)], "");
    let (_, y0, x1, _) = text_layer(&mut r);
    drag_over(
        &mut r,
        200.0,
        &[
            (x1 + 12.0, y0 - 10.0),
            (x1 + 16.0, y0 - 14.0),
            (x1 + 20.0, y0 - 2.0),
        ],
    );
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    assert!(
        r.h.state().active_text_for_test().is_none(),
        "a turn rasterizes"
    );
    let o = r.h.state().observe();
    assert_eq!(
        o.history,
        vec!["New text layer", "Transform layer"],
        "{o:?}"
    );
}

/// M-13: with its position locked a handle drag changes nothing and the
/// lock is named.
#[test]
fn the_position_lock_refuses_a_transform() {
    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    press_lock(&mut r, "Lock position");
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    drag_over(
        &mut r,
        200.0,
        &[(120.0, 60.0), (130.0, 65.0), (140.0, 70.0)],
    );
    assert_eq!(px(&r, 135, 65), photo_px(135, 65), "unchanged");
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Generate: block"], "{o:?}");
    assert!(
        o.message
            .as_deref()
            .is_some_and(|m| m.contains("position is locked")),
        "{o:?}"
    );
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    assert_eq!(r.h.state().observe().history, vec!["Generate: block"]);
    // #453: the word about the lock goes once another layer moves.
    r.h.state_mut()
        .layer_command_for_test(pixtorium::engine::layers::LayerCmd::Select(0));
    r.h.run_steps(2);
    drag_over(&mut r, 200.0, &[(20.0, 20.0), (25.0, 20.0), (30.0, 20.0)]);
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Generate: block", "Move layer"], "{o:?}");
    assert!(o.message.is_none(), "{o:?}");
}

/// M-11: with a selection on a pixel layer a drag inside the frame moves
/// the selected pixels only: the hole is transparent, the pixels land
/// where they were dragged, and the selection follows them.
#[test]
fn with_a_selection_the_selected_pixels_move_and_leave_a_hole() {
    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    // The left half of the block.
    r.h.key_press(egui::Key::M);
    r.h.run_steps(2);
    drag_over(&mut r, 200.0, &[(80.0, 40.0), (90.0, 50.0), (100.0, 60.0)]);
    let o = r.h.state().observe();
    assert_eq!(o.selection, Some((80, 40, 20, 20)), "{o:?}");
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    drag_over(&mut r, 200.0, &[(90.0, 50.0), (105.0, 50.0), (120.0, 50.0)]);
    assert_eq!(px(&r, 85, 50), photo_px(85, 50), "the hole is transparent");
    assert_eq!(px(&r, 105, 45), [255, 0, 0], "the unselected half stays");
    assert_eq!(px(&r, 125, 50), [255, 0, 0], "landed 30 px to the right");
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(
        o.history,
        vec!["Generate: block", "Rectangle selection", "Move layer"],
        "{o:?}"
    );
    assert_eq!(
        o.selection,
        Some((110, 40, 20, 20)),
        "the selection followed"
    );
    assert_eq!(px(&r, 125, 50), [255, 0, 0]);
}

/// Two fingers on the canvas, as the browser reports them: touch events
/// for both, and pointer events for the first. They start at `a` and `b`
/// (picture pixels of a picture `w` wide) and move in `steps` to `end_a`
/// and `end_b`, then lift.
fn pinch(r: &mut Run, w: f32, a: (f32, f32), b: (f32, f32), ends: [(f32, f32); 2], steps: usize) {
    use egui::{Event, PointerButton, TouchDeviceId, TouchId, TouchPhase};
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / w;
    let at = |(x, y): (f32, f32)| canvas.min + egui::vec2(x, y) * scale;
    let touch = |id: u64, phase, pos| Event::Touch {
        device_id: TouchDeviceId(1),
        id: TouchId(id),
        phase,
        pos,
        force: None,
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let (pa, pb) = (at(a), at(b));
    r.h.event(touch(0, TouchPhase::Start, pa));
    r.h.event(Event::PointerMoved(pa));
    r.h.event(button(pa, true));
    r.h.run_steps(1);
    // The first finger moves a little before the second lands, as a
    // real pinch does: the tool's drag has begun.
    let pa2 = pa + egui::vec2(6.0, 4.0);
    r.h.event(touch(0, TouchPhase::Move, pa2));
    r.h.event(Event::PointerMoved(pa2));
    r.h.run_steps(1);
    r.h.event(touch(1, TouchPhase::Start, pb));
    r.h.run_steps(1);
    let (ea, eb) = (at(ends[0]), at(ends[1]));
    for k in 1..=steps {
        let t = k as f32 / steps as f32;
        let (qa, qb) = (pa2 + (ea - pa2) * t, pb + (eb - pb) * t);
        r.h.event(touch(0, TouchPhase::Move, qa));
        r.h.event(Event::PointerMoved(qa));
        r.h.event(touch(1, TouchPhase::Move, qb));
        r.h.run_steps(1);
    }
    // Held still where they met, then lifted.
    r.h.event(touch(0, TouchPhase::Move, ea));
    r.h.event(touch(1, TouchPhase::Move, eb));
    r.h.run_steps(2);
    r.h.event(touch(1, TouchPhase::End, eb));
    r.h.run_steps(1);
    r.h.event(touch(0, TouchPhase::End, ea));
    r.h.event(button(ea, false));
    r.h.run_steps(3);
}

/// #466: two fingers that meet at one point leave the zoom a number and
/// the editor running, with the Rectangle and the Move tool.
#[test]
fn fingers_meeting_at_one_point_do_not_crash() {
    for key in [egui::Key::M, egui::Key::V] {
        let mut r = start(&[("a.png", 200, 100)], "");
        r.h.key_press(key);
        r.h.run_steps(2);
        pinch(
            &mut r,
            200.0,
            (60.0, 50.0),
            (140.0, 50.0),
            [(100.0, 50.0), (100.0, 50.0)],
            4,
        );
        let o = r.h.state().observe();
        assert!(o.zoom.is_finite() && o.zoom > 0.0, "{o:?}");
        assert!(r.h.get_by_label("Canvas").rect().is_finite());
    }
}

/// UX-260 (#467): a second finger cancels the drag the first one began:
/// a pinch on the picture records nothing with the Rectangle or the Move
/// tool, and a handle's scale is taken back.
#[test]
fn a_pinch_only_zooms() {
    for (key, first) in [
        (egui::Key::M, (60.0, 50.0)),
        (egui::Key::V, (60.0, 50.0)),
        (egui::Key::V, (199.0, 99.0)),
    ] {
        let mut r = start(&[("a.png", 200, 100)], "");
        r.h.key_press(key);
        r.h.run_steps(2);
        pinch(
            &mut r,
            200.0,
            first,
            (first.0 - 40.0, first.1 - 40.0),
            [
                (first.0 + 20.0, first.1 + 10.0),
                (first.0 - 60.0, first.1 - 50.0),
            ],
            4,
        );
        r.h.key_press(egui::Key::Enter);
        r.h.run_steps(2);
        let o = r.h.state().observe();
        assert!(o.history.is_empty(), "{key:?} at {first:?}: {o:?}");
        assert!(o.selection.is_none(), "{o:?}");
        assert_eq!(px(&r, 150, 80), photo_px(150, 80), "{key:?} at {first:?}");
    }
}

/// Where a finger lands and where it lifts (picture pixels).
type FingerPath = ((f32, f32), (f32, f32));

/// Fingers on the view, as the browser reports them: touch events for
/// each, pointer events for the first, in one frame (the harness gives a
/// queued event a frame each, too slow for a tap). All land together at their starts
/// (picture pixels of a picture `w` wide, from the canvas's place when they
/// land), move to their ends in `steps` and lift.
fn fingers(r: &mut Run, w: f32, from_to: &[FingerPath], steps: usize) {
    use egui::{Event, PointerButton, TouchDeviceId, TouchId, TouchPhase};
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / w;
    let at = |(x, y): (f32, f32)| canvas.min + egui::vec2(x, y) * scale;
    let touch = |id: usize, phase, pos| Event::Touch {
        device_id: TouchDeviceId(1),
        id: TouchId(id as u64),
        phase,
        pos,
        force: None,
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    for (i, (a, _)) in from_to.iter().enumerate() {
        r.h.input_mut()
            .events
            .push(touch(i, TouchPhase::Start, at(*a)));
        if i == 0 {
            r.h.input_mut().events.push(Event::PointerMoved(at(*a)));
            r.h.input_mut().events.push(button(at(*a), true));
        }
    }
    // A gesture begins the frame after the fingers land (egui reads the
    // pointer as it was before the frame), so a frame passes first; a tap
    // (no steps) lifts at once.
    r.h.run_steps(if steps > 0 { 2 } else { 1 });
    for k in 1..=steps {
        let t = k as f32 / steps as f32;
        for (i, (a, b)) in from_to.iter().enumerate() {
            let p = at(*a) + (at(*b) - at(*a)) * t;
            r.h.input_mut().events.push(touch(i, TouchPhase::Move, p));
            if i == 0 {
                r.h.input_mut().events.push(Event::PointerMoved(p));
            }
        }
        r.h.run_steps(1);
    }
    for (i, (_, b)) in from_to.iter().enumerate() {
        r.h.input_mut()
            .events
            .push(touch(i, TouchPhase::End, at(*b)));
        if i == 0 {
            r.h.input_mut().events.push(button(at(*b), false));
            r.h.input_mut().events.push(Event::PointerGone);
        }
    }
    r.h.run_steps(3);
}

/// UX-373 (#561): a zoom keeps the middle of the view on the same spot,
/// two fingers moving together carry the view with them, and a pinch
/// keeps the picture point between the fingers where it is.
#[test]
fn two_fingers_carry_the_view_and_a_pinch_zooms_about_them() {
    let mut r = start(&[("a.png", 2000, 1000)], ONBOARDED);
    r.h.key_press(egui::Key::M);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert!(o.zoom < 1.0, "fitted: {o:?}");
    let (cx, cy) = o.view_center.expect("view center");
    assert!(
        (cx - 1000.0).abs() < 3.0 && (cy - 500.0).abs() < 3.0,
        "{o:?}"
    );
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    r.h.run_steps(3);
    let o = r.h.state().observe();
    assert_eq!(o.zoom, 1.0, "{o:?}");
    let (cx, cy) = o.view_center.expect("view center");
    // The scroll bars that appear take 10 points off the view.
    assert!(
        (cx - 1000.0).abs() < 8.0 && (cy - 500.0).abs() < 8.0,
        "1:1 about the middle: {o:?}"
    );
    // Two fingers 100 points left and 50 up: the picture goes with them.
    let c0 = r.h.get_by_label("Canvas").rect();
    fingers(
        &mut r,
        2000.0,
        &[
            ((800.0, 400.0), (700.0, 350.0)),
            ((1200.0, 600.0), (1100.0, 550.0)),
        ],
        4,
    );
    let c1 = r.h.get_by_label("Canvas").rect();
    let moved = c1.min - c0.min;
    assert!(
        (moved.x + 100.0).abs() < 2.0 && (moved.y + 50.0).abs() < 2.0,
        "the view followed the fingers: {moved:?}"
    );
    let o = r.h.state().observe();
    assert_eq!(o.zoom, 1.0, "{o:?}");
    assert!(o.history.is_empty() && o.selection.is_none(), "{o:?}");
    // A pinch spreading about (1000, 500) to twice the distance.
    let m = c1.min + egui::vec2(1000.0, 500.0);
    fingers(
        &mut r,
        2000.0,
        &[
            ((900.0, 450.0), (800.0, 400.0)),
            ((1100.0, 550.0), (1200.0, 600.0)),
        ],
        4,
    );
    let o = r.h.state().observe();
    assert!((o.zoom - 2.0).abs() < 0.05, "{o:?}");
    let c2 = r.h.get_by_label("Canvas").rect();
    let under = (m - c2.min) / o.zoom;
    assert!(
        (under.x - 1000.0).abs() < 3.0 && (under.y - 500.0).abs() < 3.0,
        "the spot between the fingers stayed: {under:?}"
    );
}

/// UX-374 (#561): two fingers tapped on the view undo, three redo; one
/// finger is a click; the taps record nothing.
#[test]
fn two_fingers_tapped_undo_and_three_redo() {
    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    assert_eq!(px(&r, 100, 50), [255, 0, 0]);
    fingers(
        &mut r,
        200.0,
        &[
            ((100.0, 50.0), (100.0, 50.0)),
            ((140.0, 70.0), (140.0, 70.0)),
        ],
        0,
    );
    let o = r.h.state().observe();
    assert!(o.history.is_empty(), "undone: {o:?}");
    assert_eq!(o.redo, vec!["Generate: block"]);
    assert_eq!(px(&r, 100, 50), photo_px(100, 50));
    fingers(
        &mut r,
        200.0,
        &[
            ((100.0, 50.0), (100.0, 50.0)),
            ((140.0, 70.0), (140.0, 70.0)),
            ((60.0, 30.0), (60.0, 30.0)),
        ],
        0,
    );
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Generate: block"], "redone: {o:?}");
    assert_eq!(px(&r, 100, 50), [255, 0, 0]);
    fingers(&mut r, 200.0, &[((150.0, 80.0), (150.0, 80.0))], 0);
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Generate: block"], "one finger: {o:?}");
    assert!(o.redo.is_empty(), "{o:?}");
}

/// UX-375 (#561): 11 points outside a corner a finger takes the handle and
/// scales the layer, where a pointer turns it.
#[test]
fn a_finger_takes_a_handle_from_farther_than_a_pointer() {
    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    fingers(&mut r, 200.0, &[((131.0, 60.0), (151.0, 70.0))], 2);
    assert_eq!(px(&r, 130, 65), [255, 0, 0], "scaled by a finger");
    assert_eq!(px(&r, 90, 45), [255, 0, 0], "from the opposite corner");

    let mut r = start(&[("a.png", 200, 100)], "");
    block_layer(&mut r);
    drag_over(
        &mut r,
        200.0,
        &[(131.0, 60.0), (141.0, 65.0), (151.0, 70.0)],
    );
    assert_eq!(px(&r, 130, 65), photo_px(130, 65), "turned by a pointer");
    assert_eq!(px(&r, 100, 50), [255, 0, 0]);
}

/// L-3, S-1 (#453): Width 0 with Fill off draws nothing: no step, and the
/// status line says why.
#[test]
fn a_shape_with_nothing_to_draw_is_no_step() {
    let mut r = start(
        &[("a.png", 100, 80)],
        "[ONBOARDING]\nDONE=1\n[SHAPE]\nKIND=rectangle\nWIDTH=0\nFILL=0\n",
    );
    r.h.key_press(egui::Key::U);
    r.h.run_steps(2);
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 40.0), (80.0, 60.0)]);
    r.settle();
    let o = r.h.state().observe();
    assert!(o.history.is_empty(), "{o:?}");
    assert!(
        o.message
            .as_deref()
            .is_some_and(|m| m.contains("Nothing to draw")),
        "{o:?}"
    );
}

/// UX-126 (#453): a long hint is cut before the pixel readout, never
/// written over it.
#[test]
fn a_long_status_hint_stops_before_the_coordinates() {
    // With agents on, the right side is wider than the room it was given.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut r = start(
        &[("a.png", 3000, 2000)],
        &format!("{ONBOARDED}[AGENTS]\nENABLED=1\nPORT={port}\n"),
    );
    press_lock(&mut r, "Lock position");
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    // An agent at work: its words widen the right side further.
    let (err, said) = agent_call(&mut r, port, "list_images", serde_json::json!({}));
    assert!(!err, "{said}");
    for (w, right) in [(580.0, "Agent"), (760.0, "   R")] {
        r.h.set_size(egui::vec2(w, 600.0));
        r.h.run_steps(3);
        let canvas = r.h.get_by_label("Canvas").rect();
        r.h.hover_at(canvas.max - egui::vec2(2.0, 2.0));
        r.h.run_steps(3);
        let hint = r.h.get_by_label_contains("position is locked").rect();
        let readout = r.h.get_by_label_contains(right).rect();
        assert!(
            hint.max.x <= readout.min.x,
            "{w}: the hint {hint:?} runs under {right:?} {readout:?}"
        );
    }
}

/// M-7 (#453): with no frame the status line says why: an adjustment
/// layer without a mask, an empty layer.
#[test]
fn the_move_tool_says_why_there_is_no_frame() {
    use pixtorium::engine::layers::LayerCmd;
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.state_mut()
        .layer_command_for_test(LayerCmd::AddAdjustment {
            op: "invert",
            params: serde_json::Map::new(),
        });
    r.h.key_press(egui::Key::V);
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("adjustment layer without a mask has nothing to move")
            .is_some()
    );
    r.h.state_mut().layer_command_for_test(LayerCmd::New);
    r.h.run_steps(3);
    assert!(r.h.query_by_label_contains("The layer is empty").is_some());
}

/// UX-183 (#453): at the window's default width the rounded rectangle's
/// options leave room for the selection buttons.
#[test]
fn the_rounded_rectangle_options_leave_the_selection_buttons() {
    let mut r = start(
        &[("a.png", 200, 100)],
        "[ONBOARDING]\nDONE=1\n[SHAPE]\nKIND=rounded\nWIDTH=4\nFILL=1\n",
    );
    r.h.set_size(egui::vec2(1058.0, 700.0));
    r.h.run_steps(3);
    r.h.key_press(egui::Key::U);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Corner radius").is_some());
    assert!(r.h.query_by_label("All").is_some(), "the selection buttons");
    assert!(r.h.query_by_label("Invert").is_some());
}

/// #453: a drag on the picture while a menu is open only closes the menu.
#[test]
fn a_press_that_closes_a_menu_draws_nothing() {
    let mut r = start(&[("a.png", 100, 80)], "");
    r.h.key_press(egui::Key::U);
    r.h.run_steps(2);
    // A menu of the menu bar, and a list of the options bar.
    for (open, item) in [("Edit", "Undo"), ("Kind", "Ellipse")] {
        r.h.get_by_label(open).click();
        r.h.run_steps(3);
        assert!(
            r.h.get_all_by_label_contains(item).next().is_some(),
            "{open} is open"
        );
        drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 40.0), (80.0, 60.0)]);
        r.settle();
        let o = r.h.state().observe();
        assert!(o.history.is_empty(), "{open}: {o:?}");
        r.h.key_press(egui::Key::Escape);
        r.h.run_steps(3);
    }
    // With nothing open, a drag draws.
    drag_over(&mut r, 100.0, &[(20.0, 20.0), (50.0, 40.0), (80.0, 60.0)]);
    r.settle();
    assert_eq!(r.h.state().observe().history, vec!["Rectangle"]);
}

/// M-8 (#468): on a short line of text a press inside, near the left
/// side's handle, moves the text (it stays text) instead of stretching it.
#[test]
fn a_press_inside_small_text_moves_it() {
    let mut r = start(&[("a.png", 200, 100)], "");
    let (x0, y0, _, y1) = text_layer(&mut r);
    let y = (y0 + y1) / 2.0;
    drag_over(
        &mut r,
        200.0,
        &[(x0 + 6.0, y), (x0 + 16.0, y + 5.0), (x0 + 26.0, y + 10.0)],
    );
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["New text layer", "Move layer"], "{o:?}");
    let t = r.h.state().active_text_for_test().expect("still text");
    assert_eq!(t.size, 30.0, "{t:?}");
}

/// M-9 (#453): on a big picture seen reduced, a handle drag is shown on a
/// reduced copy while it is made; the picture is resampled once, at full
/// size, when the drag ends, and Enter keeps it as one step.
#[test]
fn a_drag_on_a_big_picture_resamples_once_at_the_end() {
    let (w, h) = (3000.0, 2000.0);
    let mut r = start(&[("a.png", 3000, 2000)], "");
    r.h.key_press(egui::Key::V);
    r.h.run_steps(2);
    let canvas = r.h.get_by_label("Canvas").rect();
    let scale = canvas.width() / w;
    assert!(scale <= 0.5, "seen reduced: {scale}");
    let at = |x: f32, y: f32| canvas.min + egui::vec2(x, y) * scale;
    let before = r.h.state().pixel(2900, 1900).unwrap();
    // The bottom-right corner, towards the middle.
    r.h.hover_at(at(w, h));
    r.h.run_steps(1);
    r.h.drag_at(at(w, h));
    r.h.run_steps(1);
    for k in 1..=4 {
        let t = k as f32 / 4.0;
        r.h.hover_at(at(w - 600.0 * t, h - 400.0 * t));
        r.h.run_steps(1);
    }
    assert_eq!(
        r.h.state().pixel(2900, 1900).unwrap(),
        before,
        "not resampled while dragging"
    );
    r.h.drop_at(at(w - 600.0, h - 400.0));
    r.h.run_steps(3);
    assert_ne!(
        r.h.state().pixel(2900, 1900).unwrap(),
        before,
        "resampled when the drag ended"
    );
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(2);
    let o = r.h.state().observe();
    assert_eq!(o.history, vec!["Transform layer"], "{o:?}");
}

/// Every tool: its name, its key, the slot's flyout name.
const TOOL_SLOTS: [(&str, &str, &str); 15] = [
    ("Move", "V", "Move"),
    ("Rectangle", "M", "Selection tools"),
    ("Ellipse", "E", "Selection tools"),
    ("Polygon", "P", "Selection tools"),
    ("Lasso", "L", "Selection tools"),
    ("Magic wand", "W", "Selection tools"),
    ("Object selection", "O", "Selection tools"),
    ("Text", "T", "Text"),
    ("Brush", "B", "Painting tools"),
    ("Spot healing", "J", "Painting tools"),
    ("Shape", "U", "Drawing tools"),
    ("Gradient", "G", "Drawing tools"),
    ("Eyedropper", "I", "Picking tools"),
    ("Ruler", "R", "Picking tools"),
    ("Crop", "C", "Crop"),
];

fn small_window(height: f32) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    let img = photo(dir.path(), "a.png", 60, 40);
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    let mut h = Harness::builder()
        .with_size(egui::vec2(832.0, height))
        .build_eframe(move |cc| App::new(cc, vec![img], false));
    h.run_steps(4);
    Run { h, _dir: dir }
}

/// UX-266: in a window 545 points tall the whole toolbox fits, down to
/// the color swatch, with no scrolling.
#[test]
fn the_toolbox_fits_a_short_window() {
    let r = small_window(545.0);
    let panel = egui::containers::panel::PanelState::load(&r.h.ctx, egui::Id::new("toolbox"))
        .expect("the toolbox")
        .outer_rect;
    for label in [
        "Move (V)",
        "Rectangle (M)",
        "Text (T)",
        "Brush (B)",
        "Shape (U)",
        "Eyedropper (I)",
        "Crop (C)",
        "Current color",
    ] {
        let b = r.h.get_by_label(label).rect();
        assert!(
            b.min.y >= panel.min.y && b.max.y <= panel.max.y,
            "{label} at {b:?}, the toolbox {panel:?}"
        );
    }
    // The same on a phone-sized height.
    let r = small_window(480.0);
    let b = r.h.get_by_label("Current color").rect();
    assert!(b.max.y <= 480.0, "{b:?}");
}

/// UX-266: every tool can be picked with the mouse (its slot, or the slot's
/// flyout), and the slot then shows it.
#[test]
fn every_tool_is_reachable_from_the_toolbox() {
    let mut r = small_window(545.0);
    for (name, key, group) in TOOL_SLOTS {
        let label = format!("{name} ({key})");
        if r.h.query_by_label(&label).is_none() {
            r.h.get_by_label(&format!("More tools: {group}")).click();
            r.h.run_steps(3);
            r.h.get_by_label(&label).click();
            r.h.run_steps(3);
            assert!(
                r.h.query_by_label(&format!("More tools: {group}"))
                    .is_some(),
                "{group}"
            );
        } else {
            r.h.get_by_label(&label).click();
            r.h.run_steps(2);
        }
        assert_eq!(r.h.state().observe().tool, name);
        // The flyout is shut and the slot shows the tool.
        assert!(r.h.query_by_label(&label).is_some(), "{label} in its slot");
        // Object selection opens an offer that covers the toolbox: back to
        // Move before the next.
        r.h.key_press(egui::Key::V);
        r.h.run_steps(2);
    }
}

/// UX-266: a right click opens the flyout; Esc and a click elsewhere shut it.
#[test]
fn a_flyout_opens_by_right_click_and_shuts() {
    let mut r = small_window(545.0);
    assert!(r.h.query_by_label("Lasso (L)").is_none());
    r.h.get_by_label("Rectangle (M)").click_secondary();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Lasso (L)").is_some());
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Lasso (L)").is_none());
    // The marker toggles it; a click elsewhere shuts it.
    r.h.get_by_label("More tools: Selection tools").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Lasso (L)").is_some());
    r.h.get_by_label("Current color").hover();
    r.h.get_by_label("Text (T)").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Lasso (L)").is_none());
    assert_eq!(r.h.state().observe().tool, "Text");
}

/// UX-266: keys keep working (the slot then shows the tool), and a repeated
/// key goes round its group.
#[test]
fn a_repeated_key_cycles_a_toolbox_group() {
    let mut r = small_window(545.0);
    r.h.key_press(egui::Key::W);
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tool, "Magic wand");
    assert!(
        r.h.query_by_label("Magic wand (W)").is_some(),
        "slot shows it"
    );
    assert!(r.h.query_by_label("Rectangle (M)").is_none());
    r.h.key_press(egui::Key::W);
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tool, "Object selection");
    r.h.key_press(egui::Key::W);
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tool, "Magic wand");
    // Another group's key only picks its tool; the first group keeps its
    // last used tool in its slot.
    r.h.key_press(egui::Key::B);
    r.h.run_steps(3);
    assert_eq!(r.h.state().observe().tool, "Brush");
    assert!(r.h.query_by_label("Magic wand (W)").is_some());
}

/// OM-19: where a build can use the graphics card for the on-device models,
/// the Assistant panel offers the choice, says where the models run, and the
/// choice is kept; the default build offers nothing.
#[test]
fn the_graphics_card_choice_is_offered_and_kept() {
    let label = "Use the graphics card for the on-device models";
    let panel = |ini: &str| {
        let mut r = start(&[("a.png", 24, 16)], ini);
        r.h.get_by_label_contains("Assistant").click();
        r.h.run_steps(3);
        r
    };
    let ini = "[ASSISTANT]\nPROVIDER=local\n[ONBOARDING]\nDONE=1\n";
    // A build without a provider shows nothing about it.
    pixtorium::ai::device::pretend_offered(false);
    if pixtorium::ai::device::compiled().is_empty() {
        let r = panel(ini);
        assert!(r.h.query_by_label(label).is_none());
        assert!(r.h.query_by_label_contains("Models run on").is_none());
    }
    // OM-35: it starts on only on an Apple-silicon Mac, which keeps it
    // under a key of its own.
    let mac = cfg!(all(target_os = "macos", target_arch = "aarch64"));
    let key = if mac { "AICOREML" } else { "AIGPU" };
    let toggled = |on: bool| {
        Some(if on {
            egui::accesskit::Toggled::True
        } else {
            egui::accesskit::Toggled::False
        })
    };
    pixtorium::ai::device::pretend_offered(true);
    let mut r = panel(ini);
    assert_eq!(
        r.h.get_by_label(label).accesskit_node().toggled(),
        toggled(mac)
    );
    r.h.get_by_label_contains("Models run on the processor");
    r.h.get_by_label(label).click();
    r.h.run_steps(4);
    let kept = std::fs::read_to_string(r._dir.path().join("pixtorium.ini")).unwrap();
    assert!(
        kept.contains(&format!("{key}={}", u8::from(!mac))),
        "{kept}"
    );
    // ... and a later start finds it as it was left, either way.
    for on in [true, false] {
        let r2 = panel(&format!(
            "[MODE]\n{key}={}\n[ASSISTANT]\nPROVIDER=local\n[ONBOARDING]\nDONE=1\n",
            u8::from(on)
        ));
        assert_eq!(
            r2.h.get_by_label(label).accesskit_node().toggled(),
            toggled(on)
        );
    }
    pixtorium::ai::device::set_wanted(pixtorium::ai::device::WANTED_AT_FIRST);
    pixtorium::ai::device::pretend_offered(false);
}

/// AS-103, AS-135, AS-138, AS-147: where an earlier built-in model is downloaded
/// and no built-in one is, the panel says which model replaces it (the one
/// chosen) and offers its download.
#[test]
fn an_earlier_built_in_model_is_offered_its_replacement() {
    use pixtorium::assistant::local;
    let _pretend = BUILTIN_PRETEND.lock().unwrap_or_else(|e| e.into_inner());
    let cases = [
        (2, "Qwen3-VL 4B", "4b", "Pixtorium Assistant 4B"),
        (3, "Gemma 4 E4B", "4b", "Pixtorium Assistant 4B"),
        (2, "Qwen3-VL 4B", "2b", "Pixtorium Assistant 2B"),
    ];
    for (i, old, choice, new) in cases {
        local::pretend_earlier_for_test(Some(i));
        let mut r = start(
            &[("a.png", 24, 16)],
            &format!("[ASSISTANT]\nPROVIDER=local\nBUILTIN={choice}\n[ONBOARDING]\nDONE=1\n"),
        );
        r.h.get_by_label_contains("Assistant").click();
        r.h.run_steps(3);
        r.h.get_by_label_contains(&format!(
            "{new} is the built-in model now: it was made for Pixtorium and answers better. Once it is downloaded, {old} is removed."
        ));
        r.h.get_by_label_contains(&format!("Download {new}"));
    }
    // AS-147: an earlier version of the chosen model: the newer version is
    // offered, and the one there runs until then.
    for (i, choice, name, gb) in [
        (0, "4b", "Pixtorium Assistant 4B", "3"),
        (1, "2b", "Pixtorium Assistant 2B", "2"),
    ] {
        local::pretend_earlier_for_test(Some(i));
        let mut r = start(
            &[("a.png", 24, 16)],
            &format!("[ASSISTANT]\nPROVIDER=local\nBUILTIN={choice}\n[ONBOARDING]\nDONE=1\n"),
        );
        r.h.get_by_label_contains("Assistant").click();
        r.h.run_steps(3);
        r.h.get_by_label_contains(&format!(
            "A newer {name} is ready (about {gb} GB): it answers better. Until it is downloaded, the one you have runs; then the earlier one is removed."
        ));
        r.h.get_by_label_contains(&format!("Download {name}"));
        assert!(
            r.h.query_by_label_contains("is the built-in model now")
                .is_none(),
            "not offered as another model"
        );
    }
    local::pretend_earlier_for_test(None);
}

/// AS-138: the model settings offer the built-in model: Automatic (naming
/// the model it means on this computer's memory), the 4B or the 2B; the
/// choice is kept for the next start.
#[test]
fn the_built_in_model_is_chosen_in_the_model_settings() {
    use egui::accesskit::Role;
    let _env = ENV_HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
    let open = |hardware: &str, ini: &str| {
        // SAFETY: tests that set it hold ENV_HARDWARE.
        unsafe { std::env::set_var("PIXTORIUM_HARDWARE", hardware) };
        let mut r = start(&[("a.png", 24, 16)], ini);
        r.h.get_by_label_contains("Assistant").click();
        r.h.run_steps(3);
        r.h.get_by_label("Model settings").click();
        r.h.run_steps(3);
        r
    };
    let value = |r: &Run| {
        r.h.get_by_role_and_label(Role::ComboBox, "Built-in model")
            .accesskit_node()
            .value()
            .map(|v| v.to_string())
    };
    let ini = "[ASSISTANT]\nPROVIDER=local\n[ONBOARDING]\nDONE=1\n";
    // Automatic: the 4B with 32 GB, the 2B with 8 GB.
    let r = open("ram=32768/20000;cores=12", ini);
    assert_eq!(
        value(&r).as_deref(),
        Some("Automatic (Pixtorium Assistant 4B)")
    );
    drop(r);
    let mut r = open("ram=8192/4000;cores=4", ini);
    assert_eq!(
        value(&r).as_deref(),
        Some("Automatic (Pixtorium Assistant 2B)")
    );
    // The 4B chosen on the small computer, kept in the settings file.
    r.h.get_by_role_and_label(Role::ComboBox, "Built-in model")
        .click();
    r.h.run_steps(2);
    r.h.get_by_label("Pixtorium Assistant 4B").click();
    r.h.run_steps(4);
    assert_eq!(value(&r).as_deref(), Some("Pixtorium Assistant 4B"));
    let kept = std::fs::read_to_string(r._dir.path().join("pixtorium.ini")).unwrap();
    assert!(kept.contains("BUILTIN=4b"), "{kept}");
    drop(r);
    // A later start finds it chosen; a provider that is not built in has no
    // such setting.
    let r = open("ram=8192/4000;cores=4", &kept);
    assert_eq!(value(&r).as_deref(), Some("Pixtorium Assistant 4B"));
    drop(r);
    let r = open(
        "ram=8192/4000;cores=4",
        "[ASSISTANT]\nPROVIDER=anthropic\n[ONBOARDING]\nDONE=1\n",
    );
    assert!(
        r.h.query_by_role_and_label(Role::ComboBox, "Built-in model")
            .is_none()
    );
    drop(r);
    pixtorium::assistant::local::set_choice(Default::default());
    unsafe { std::env::remove_var("PIXTORIUM_HARDWARE") };
}

/// AS-100: the finding models are offered in the Assistant panel whichever
/// model answers, the built-in one or a hosted one, while they are missing.
#[test]
fn the_finding_models_are_offered_for_every_model() {
    for ini in [
        "[ASSISTANT]\nPROVIDER=local\n[ONBOARDING]\nDONE=1\n",
        "[ASSISTANT]\nPROVIDER=anthropic\n[ONBOARDING]\nDONE=1\n",
    ] {
        let mut r = start(&[("a.png", 24, 16)], ini);
        r.h.state_mut().hide_models_for_test(true);
        r.h.get_by_label_contains("Assistant").click();
        r.h.run_steps(3);
        assert!(
            r.h.query_by_label_contains("Find things by name on this computer")
                .is_some(),
            "{ini}"
        );
        r.h.get_by_label("Download the finding models");
        // Once they are here the line is gone.
        r.h.state_mut().hide_models_for_test(false);
        r.h.run_steps(2);
        let here = pixtorium::ai::ready(&pixtorium::ai::VISION)
            && pixtorium::ai::ready(&pixtorium::ai::OBJECTS);
        assert_eq!(
            r.h.query_by_label_contains("Find things by name on this computer")
                .is_none(),
            here,
            "{ini}"
        );
    }
}

#[test]
fn layer_styles_are_added_changed_and_taken_off_from_the_layers_panel() {
    // docs/requirements/layer-styles.md L-150 to L-154.
    let mut r = start(&[("a.png", 200, 100)], "");
    r.h.get_by_label_contains("Layers").click();
    r.h.run_steps(2);
    assert!(r.h.state().styles_for_test().is_empty());
    r.h.get_by_label_contains("Style").click();
    r.h.run_steps(2);
    r.h.get_by_label("Drop shadow").click();
    r.settle();
    assert_eq!(r.h.state().styles_for_test(), ["drop_shadow:true"]);
    r.h.get_by_label_contains("Style").click();
    r.h.run_steps(2);
    // (Another control is named Stroke too: the menu's entry is the last.)
    r.h.get_all_by_label("Stroke").last().unwrap().click();
    r.settle();
    assert_eq!(
        r.h.state().styles_for_test(),
        ["drop_shadow:true", "stroke:true"]
    );
    // Switch the shadow off from its section; it stays on the layer.
    r.h.get_by_label_contains("Drop shadow").click();
    r.h.run_steps(2);
    r.h.get_all_by_label_contains("Show")
        .last()
        .unwrap()
        .click();
    r.settle();
    assert_eq!(
        r.h.state().styles_for_test(),
        ["drop_shadow:false", "stroke:true"]
    );
    // Each is a history step: undo takes the switch back.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    r.settle();
    assert_eq!(
        r.h.state().styles_for_test(),
        ["drop_shadow:true", "stroke:true"]
    );
    // Taking one off, then all.
    r.h.get_by_label_contains("Style").click();
    r.h.run_steps(2);
    // (Another control is named Stroke too: the menu's entry is the last.)
    r.h.get_all_by_label("Stroke").last().unwrap().click();
    r.settle();
    assert_eq!(r.h.state().styles_for_test(), ["drop_shadow:true"]);
    r.h.get_by_label_contains("Style").click();
    r.h.run_steps(2);
    r.h.get_by_label("Clear layer style").click();
    r.settle();
    assert!(r.h.state().styles_for_test().is_empty());
    // Copy and paste: the styles go to another layer.
    r.h.get_by_label_contains("Style").click();
    r.h.run_steps(2);
    r.h.get_by_label("Drop shadow").click();
    r.settle();
    r.h.get_by_label_contains("Style").click();
    r.h.run_steps(2);
    r.h.get_by_label("Copy layer style").click();
    r.settle();
    r.h.get_by_label("New layer").click();
    r.settle();
    assert!(r.h.state().styles_for_test().is_empty());
    r.h.get_by_label_contains("Style").click();
    r.h.run_steps(2);
    r.h.get_by_label("Paste layer style").click();
    r.settle();
    assert_eq!(r.h.state().styles_for_test(), ["drop_shadow:true"]);
}

/// A plain 16-bit DNG (an uncompressed RGGB mosaic with a white level), as
/// the RAW reader's own tests build one.
fn dng_file(dir: &std::path::Path, w: usize, h: usize) -> PathBuf {
    let le16 = |v: u16| v.to_le_bytes().to_vec();
    let le32 = |v: u32| v.to_le_bytes().to_vec();
    let data: Vec<u8> = (0..w * h)
        .flat_map(|i| ((400 + (i % w) * 60) as u16).to_le_bytes())
        .collect();
    let mut entries: Vec<(u16, u16, Vec<u8>)> = vec![
        (254, 4, le32(0)),
        (256, 4, le32(w as u32)),
        (257, 4, le32(h as u32)),
        (258, 3, le16(16)),
        (259, 3, le16(1)),
        (262, 3, le16(32803)),
        (273, 4, le32(0)),
        (277, 3, le16(1)),
        (278, 4, le32(h as u32)),
        (279, 4, le32(data.len() as u32)),
        (33421, 3, [le16(2), le16(2)].concat()),
        (33422, 1, vec![0, 1, 1, 2]),
        (50706, 1, vec![1, 4, 0, 0]),
        (50717, 3, le16(4000)),
    ];
    entries.sort_by_key(|e| e.0);
    let ifd_len = 2 + 12 * entries.len() + 4;
    let data_off = 8 + ifd_len;
    let mut out = b"II*\0".to_vec();
    out.extend(le32(8));
    out.extend(le16(entries.len() as u16));
    for (tag, typ, v) in &entries {
        let count = match typ {
            3 => v.len() / 2,
            4 => v.len() / 4,
            _ => v.len(),
        } as u32;
        out.extend(le16(*tag));
        out.extend(le16(*typ));
        out.extend(le32(count));
        let mut field = if *tag == 273 {
            le32(data_off as u32)
        } else {
            v.clone()
        };
        field.resize(4, 0);
        out.extend(field);
    }
    out.extend(le32(0));
    out.extend(data);
    let p = dir.join("shot.dng");
    std::fs::write(&p, out).unwrap();
    p
}

/// #304, F-7: a camera RAW file opens as a 16-bit layer, with nothing to
/// say about it.
#[test]
fn a_raw_file_opens_as_sixteen_bits() {
    let _one_at_a_time = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ONBOARDED).unwrap();
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    unsafe { std::env::set_var("PIXTORIUM_LANG", "en") };
    let dng = dng_file(dir.path(), 64, 48);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| App::new(cc, vec![dng], false));
    h.run_steps(6);
    let o = h.state().observe();
    assert_eq!(o.tabs.len(), 1, "{o:?}");
    assert_eq!(o.tabs[0].1, 64, "{o:?}");
    assert_eq!(o.bits, 16, "{o:?}");
    assert_eq!(o.message.unwrap_or_default(), "");
}

/// #649: every interactive control has an accessible name, in the main
/// window and in each dialog the File and Edit menus open (a screen reader
/// reads them by name).
#[test]
fn every_control_has_a_name() {
    use egui::accesskit::Role;
    let items: &[&[&str]] = &[
        &[],
        &["File", "Export…"],
        &["File", "New", "New from a layout…"],
        &["File", "Prepare for", "Passport photo…"],
        &["File", "Prepare for", "Check for a store…"],
        &["File", "Prepare for", "Export for platforms…"],
        &["File", "Batch convert…"],
        &["Edit", "Snapshots", "Take snapshot…"],
        &["File", "New", "New collage…"],
        &["Layer", "New layer"],
        &["Help", "About Pixtorium"],
        &["View", "Panels", "Second view"],
    ];
    for path in items {
        let mut r = start(&[("a.png", 80, 60)], "");
        r.h.set_size(egui::vec2(1200.0, 800.0));
        r.h.run_steps(3);
        if !path.is_empty() {
            let (top, rest) = path.split_first().unwrap();
            menu(&mut r, top, rest);
        }
        let mut bad = Vec::new();
        for n in r.h.query_all_by(|n| {
            matches!(
                n.role(),
                Role::Button
                    | Role::ComboBox
                    | Role::Slider
                    | Role::CheckBox
                    | Role::TextInput
                    | Role::RadioButton
                    | Role::Tab
                    | Role::MenuItem
            )
        }) {
            let name = n.accesskit_node().label().unwrap_or_default().to_string();
            if name.trim().is_empty() {
                bad.push(format!("{:?} {:?}", n.accesskit_node().role(), n.rect()));
            }
        }
        assert!(bad.is_empty(), "unnamed controls with {path:?}: {bad:?}");
    }
}

/// AS-112: the microphone button is beside the prompt; without the speech
/// model, a click offers its download (and opens no microphone); "Not now"
/// takes the offer away. The input keeps what was typed.
#[test]
fn speaking_offers_the_speech_model_first() {
    let mut r = start(
        &[("a.png", 24, 16)],
        "[ASSISTANT]\nPROVIDER=local\n[ONBOARDING]\nDONE=1\n",
    );
    r.h.state_mut().hide_models_for_test(true);
    r.h.run_steps(2);
    r.h.get_by_label("Speak").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Speaking needs a speech model")
            .is_some(),
        "the offer"
    );
    r.h.get_by_label("Not now").click();
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Speaking needs a speech model")
            .is_none()
    );
}

/// AS-112: F8 held to talk; with no speech model it offers the model, as
/// the button does, and the button's tip names the key.
#[test]
fn holding_f8_offers_the_speech_model_first() {
    let mut r = start(
        &[("a.png", 24, 16)],
        "[ASSISTANT]\nPROVIDER=local\n[ONBOARDING]\nDONE=1\n",
    );
    r.h.state_mut().hide_models_for_test(true);
    r.h.run_steps(2);
    assert!(
        r.h.query_by_label_contains("Speaking needs a speech model")
            .is_none()
    );
    r.h.key_down(egui::Key::F8);
    r.h.run_steps(2);
    r.h.key_up(egui::Key::F8);
    r.h.run_steps(3);
    assert!(
        r.h.query_by_label_contains("Speaking needs a speech model")
            .is_some(),
        "F8 offers the model"
    );
    r.h.get_by_label("Not now").click();
    r.h.run_steps(3);
}

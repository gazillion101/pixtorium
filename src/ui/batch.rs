//! UX-178: File › Batch convert, the folder-to-folder converter
//! (desktop; the browser has no folders).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use eframe::egui;

use crate::engine::macros::{self, Macro};
use crate::formats::{self, Export};
use crate::i18n::{tr, tr_args, tr_n};

/// How far a run is, shared with the panel: files done, files in all, and
/// a stop request (honored between files).
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub stop: AtomicBool,
}

/// What a run did: the files written, and each that failed with why.
#[derive(Debug, Default)]
pub struct Report {
    pub written: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
    /// Which of the `failed` could not be opened (the others failed in the
    /// macro or in writing): those are said as File > Open says them.
    pub unopened: Vec<PathBuf>,
    /// Pictures that were converted but opened with a note: cut short, a
    /// TIFF of many pages, an animation (the note is the English text).
    pub noted: Vec<(PathBuf, String)>,
    pub stopped: bool,
}

impl Report {
    /// The panel's line at the end.
    pub fn summary(&self) -> String {
        let mut s = tr_n(
            "Converted {n} picture",
            "Converted {n} pictures",
            self.written.len() as u64,
            &[],
        );
        if self.stopped {
            s.push_str(tr(" (stopped)"));
        }
        if !self.failed.is_empty() {
            s.push_str(&tr_args(
                "; {n} could not be:",
                &[("n", &self.failed.len())],
            ));
            // UX-343: the plain reasons File > Open gives, one line per file.
            for (p, why) in &self.failed {
                let name = p
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                s.push('\n');
                if self.unopened.contains(p) {
                    let empty = std::fs::metadata(p).is_ok_and(|m| m.len() == 0);
                    s.push_str(&super::open_failure(&[(name, empty)], why));
                } else {
                    s.push_str(&format!("{name}: {why}"));
                }
            }
        }
        if !self.noted.is_empty() {
            s.push('\n');
            s.push_str(&tr_n(
                "{n} picture opened with a note:",
                "{n} pictures opened with a note:",
                self.noted.len() as u64,
                &[],
            ));
            for (p, note) in &self.noted {
                let name = p
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                s.push_str(&format!("\n{name}: {}", crate::i18n::shown(note)));
            }
        }
        s
    }
}

/// The pictures Pixtorium reads in `dir` (not its subfolders), by name.
pub fn pictures_in(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut v: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                super::platform::IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str())
            })
        })
        .collect();
    v.sort();
    Ok(v)
}

/// Where `src`'s copy goes in `dst`: its name with the format's extension,
/// " (1)", " (2)" … added rather than overwrite anything.
pub fn target(src: &Path, dst: &Path, ext: &str) -> PathBuf {
    let stem = src
        .file_stem()
        .map_or_else(|| "picture".into(), |s| s.to_string_lossy().into_owned());
    let mut p = dst.join(format!("{stem}.{ext}"));
    let mut n = 1;
    while p.exists() {
        p = dst.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    p
}

/// Converts every picture in `src` into `dst` by `e`, with the macro `m`
/// played on each first (UX-178), counting in `progress`. A file
/// that fails is reported and the rest go on.
pub fn convert_folder(
    src: &Path,
    dst: &Path,
    e: &Export,
    m: Option<&Macro>,
    progress: &Arc<Progress>,
) -> Result<Report, String> {
    let files = pictures_in(src)?;
    std::fs::create_dir_all(dst).map_err(|err| format!("{}: {err}", dst.display()))?;
    progress.total.store(files.len(), Ordering::Relaxed);
    let ext = e.format.extensions()[0];
    let mut report = Report::default();
    for f in files {
        if progress.stop.load(Ordering::Relaxed) {
            report.stopped = true;
            break;
        }
        // The error, and whether it was in opening the file.
        let one = || -> Result<(PathBuf, Vec<String>), (String, bool)> {
            // What opening it says (cut short, many pages …) is said here too.
            let (mut stack, notes) =
                formats::open_layers_path_noted(&f).map_err(|err| (err.to_string(), true))?;
            if let Some(m) = m {
                stack = crate::mcp::macro_on(stack, m).map_err(|err| (err, false))?;
            }
            let bytes = formats::export(&stack, e).map_err(|err| (err.to_string(), false))?;
            let out = target(&f, dst, ext);
            std::fs::write(&out, bytes).map_err(|err| (err.to_string(), false))?;
            Ok((out, notes))
        };
        match one() {
            Ok((out, notes)) => {
                for note in notes {
                    report.noted.push((f.clone(), note));
                }
                report.written.push(out);
            }
            Err((why, opening)) => {
                if opening {
                    report.unopened.push(f.clone());
                }
                report.failed.push((f, why));
            }
        }
        progress.done.fetch_add(1, Ordering::Relaxed);
    }
    Ok(report)
}

/// A run's result, when it arrives.
type Running = std::sync::mpsc::Receiver<Result<Report, String>>;

/// The dialog's state: folders, settings, the run and its result.
pub struct Dialog {
    pub src: String,
    pub dst: String,
    pub export: Export,
    /// The macro played on each picture first, by name.
    pub play: Option<String>,
    run: Option<(Arc<Progress>, Running)>,
    result: Option<String>,
}

impl Default for Dialog {
    fn default() -> Self {
        Dialog {
            src: String::new(),
            dst: String::new(),
            export: Export::PRESETS[0].1,
            play: None,
            run: None,
            result: None,
        }
    }
}

impl Dialog {
    /// A run is going.
    pub fn busy(&self) -> bool {
        self.run.is_some()
    }
}

/// The formats a copy can be written in.
const FORMATS: &[formats::Format] = &[
    formats::Format::Jpeg,
    formats::Format::Png,
    formats::Format::WebP,
    #[cfg(not(target_arch = "wasm32"))]
    formats::Format::Avif,
    formats::Format::Tiff,
    formats::Format::Bmp,
];

fn choose_folder(title: &str) -> Option<PathBuf> {
    // For tests that press anything: no native dialog.
    if std::env::var_os("PIXTORIUM_NO_DIALOGS").is_some() {
        return None;
    }
    rfd::FileDialog::new().set_title(title).pick_folder()
}

impl super::App {
    /// UX-178: File › Batch convert…, while open.
    pub(super) fn batch_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.batch.take() else {
            return;
        };
        if let Some((_, rx)) = &d.run {
            match rx.try_recv() {
                Ok(r) => {
                    d.result = Some(match r {
                        Ok(report) => report.summary(),
                        Err(e) => e,
                    });
                    d.run = None;
                }
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let mut open = true;
        let mut wm = self.tools.watermark.clone();
        egui::Modal::new(egui::Id::new("batch")).show(ctx, |ui| {
            ui.heading(tr("Batch convert"));
            ui.label(
                egui::RichText::new(tr(
                    "Converted copies of every picture in a folder. The originals stay as they are.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            let idle = d.run.is_none();
            egui::Grid::new("batch").num_columns(3).spacing([10.0, 8.0]).show(ui, |ui| {
                for (label, path, title) in [
                    (tr("Source folder"), &mut d.src, tr("Pictures to convert")),
                    (tr("Destination folder"), &mut d.dst, tr("Where the copies go")),
                ] {
                    ui.label(label);
                    let r = ui.add_enabled(idle, egui::TextEdit::singleline(path).desired_width(260.0));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, label));
                    if ui.add_enabled(idle, egui::Button::new(tr("Choose…"))).clicked()
                        && let Some(p) = choose_folder(title)
                    {
                        *path = p.display().to_string();
                    }
                    ui.end_row();
                }
                // a macro played on each picture first, as the
                // Image Processor's Run Action.
                ui.label(tr("Macro"));
                let all = macros::all();
                let combo = egui::ComboBox::from_id_salt("batch-macro")
                    .selected_text(d.play.clone().unwrap_or_else(|| tr("None").into()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.play, None, tr("None"));
                        for m in &all {
                            ui.selectable_value(&mut d.play, Some(m.name.clone()), &m.name);
                        }
                    });
                super::widgets::named_combo(combo.response, tr("Batch macro"));
                ui.end_row();
                ui.label(tr("Setting"));
                let combo = egui::ComboBox::from_id_salt("batch-preset")
                    .selected_text(tr("Ready-made…"))
                    .show_ui(ui, |ui| {
                        for (name, e) in Export::PRESETS {
                            if ui.selectable_label(d.export == e, tr(name)).clicked() {
                                d.export = e;
                            }
                        }
                    });
                // UX-132: named for assistive tools and the driver.
                super::widgets::named_combo(combo.response, tr("Batch setting"));
                ui.end_row();
                ui.label(tr("Format"));
                let combo = egui::ComboBox::from_id_salt("batch-format")
                    .selected_text(d.export.format.ui_description())
                    .show_ui(ui, |ui| {
                        for &f in FORMATS {
                            ui.selectable_value(&mut d.export.format, f, f.ui_description());
                        }
                    });
                super::widgets::named_combo(combo.response, tr("Batch format"));
                ui.end_row();
                if matches!(
                    d.export.format,
                    formats::Format::Jpeg | formats::Format::WebP | formats::Format::Avif
                ) {
                    // UX-132: named by its label.
                    let l = ui.label(tr("Quality"));
                    // UX-344: the same slider as File > Export's.
                    ui.add(egui::Slider::new(&mut d.export.quality, 10..=100).suffix("%"))
                        .labelled_by(l.id);
                    if d.export.format == formats::Format::WebP {
                        ui.label(egui::RichText::new(tr("100 = lossless")).weak());
                    }
                    ui.end_row();
                }
                ui.label(tr("Longest side"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut d.export.long_side).range(0..=30000).suffix(" px"));
                    ui.label(egui::RichText::new(tr("0 keeps the size; never enlarged")).weak());
                });
                ui.end_row();
                // UX-308: the same output sharpening as File › Export.
                super::export_ui::sharpen_row(ui, &mut d.export.sharpen);
                // UX-296: the same watermark as File › Export.
                super::export_ui::watermark_cells(ui, &mut wm, &mut d.export.mark);
                ui.end_row();
            });
            ui.add_space(6.0);
            if let Some((p, _)) = &d.run {
                let (done, total) = (p.done.load(Ordering::Relaxed), p.total.load(Ordering::Relaxed));
                ui.add(
                    egui::ProgressBar::new(if total > 0 { done as f32 / total as f32 } else { 0.0 })
                        .text(tr_args("{done} of {total}", &[("done", &done), ("total", &total)])),
                );
            }
            if let Some(r) = &d.result {
                ui.label(r);
            }
            let ready = !d.src.trim().is_empty() && !d.dst.trim().is_empty();
            ui.horizontal(|ui| {
                if idle {
                    if ui.add_enabled(ready, egui::Button::new(tr("Convert"))).clicked() {
                        let p = Arc::new(Progress::default());
                        let (src, dst, e, q) =
                            (PathBuf::from(d.src.trim()), PathBuf::from(d.dst.trim()), d.export, p.clone());
                        let m = d.play.as_deref().and_then(macros::find);
                        crate::watermark::set(wm.clone());
                        let rx = super::platform::spawn(move || convert_folder(&src, &dst, &e, m.as_ref(), &q));
                        d.run = Some((p, rx));
                        d.result = None;
                    }
                    if ui.button(tr("Close")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        open = false;
                    }
                    if !ready {
                        // UX-344: why Convert waits, beside the buttons.
                        ui.label(
                            egui::RichText::new(tr(
                                "Choose a source and a destination folder to start.",
                            ))
                            .weak(),
                        );
                    }
                } else if ui.button(tr("Stop")).clicked()
                    && let Some((p, _)) = &d.run
                {
                    p.stop.store(true, Ordering::Relaxed);
                }
            });
        });
        if wm != self.tools.watermark {
            self.tools.watermark = wm;
        }
        if open {
            self.batch = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Image;
    use crate::formats::Format;

    /// UX-178: a folder of pictures becomes JPEGs at the longest side, the
    /// originals untouched; a damaged file is reported and the rest still
    /// convert; nothing is overwritten.
    #[test]
    fn a_folder_converts_and_failures_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        formats::save(
            &src.join("a.png"),
            &Image::new(400, 200, [200, 30, 30]),
            None,
        )
        .unwrap();
        formats::save(
            &src.join("b.bmp"),
            &Image::new(100, 300, [30, 200, 30]),
            None,
        )
        .unwrap();
        std::fs::write(src.join("broken.png"), b"not a picture").unwrap();
        std::fs::write(src.join("notes.txt"), b"skip me").unwrap();
        let before = std::fs::read(src.join("a.png")).unwrap();
        let e = Export {
            format: Format::Jpeg,
            quality: 85,
            long_side: 100,
            strip_metadata: false,
            mark: false,
            frame_ms: 0,
            sharpen: 0,
        };
        let p = Arc::new(Progress::default());
        let r = convert_folder(&src, &dst, &e, None, &p).unwrap();
        assert_eq!(r.written.len(), 2, "{r:?}");
        assert_eq!(r.failed.len(), 1, "{r:?}");
        assert!(r.failed[0].0.ends_with("broken.png"));
        assert_eq!(
            (
                p.done.load(Ordering::Relaxed),
                p.total.load(Ordering::Relaxed)
            ),
            (3, 3)
        );
        let a = formats::load(&dst.join("a.jpg")).unwrap();
        assert_eq!((a.w, a.h), (100, 50), "scaled to the longest side");
        let b = formats::load(&dst.join("b.jpg")).unwrap();
        assert_eq!((b.w, b.h), (33, 100));
        assert_eq!(
            std::fs::read(src.join("a.png")).unwrap(),
            before,
            "original untouched"
        );
        // Again into the same folder: copies, not overwrites.
        let again = convert_folder(&src, &dst, &e, None, &Arc::new(Progress::default())).unwrap();
        assert!(again.written[0].ends_with("a (1).jpg"), "{again:?}");
        assert!(
            r.summary()
                .starts_with("Converted 2 pictures; 1 could not be:\nCan't open broken.png: ")
        );
    }

    /// UX-296: with the watermark on, every converted picture carries it.
    #[test]
    fn a_batch_adds_the_watermark_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        for n in ["a.png", "b.png"] {
            formats::save(&src.join(n), &Image::new(600, 400, [60, 90, 120]), None).unwrap();
        }
        // (the same as the export test's: both set the one watermark)
        crate::watermark::set(crate::watermark::Watermark {
            text: "© Test".into(),
            ..Default::default()
        });
        let e = Export {
            format: Format::Png,
            quality: 100,
            long_side: 0,
            strip_metadata: true,
            mark: true,
            frame_ms: 0,
            sharpen: 0,
        };
        let r = convert_folder(&src, &dst, &e, None, &Arc::new(Progress::default())).unwrap();
        assert_eq!(r.written.len(), 2, "{r:?}");
        for n in ["a.png", "b.png"] {
            let img = formats::load(&dst.join(n)).unwrap();
            assert!(
                img.px.iter().any(|p| *p != [60, 90, 120]),
                "{n} has no mark"
            );
        }
    }

    /// UX-178, UX-18: a picture that opens with a note (cut short) is
    /// converted and the summary says so, as opening it does.
    #[test]
    fn a_cut_short_picture_is_named_in_the_summary() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("in");
        std::fs::create_dir_all(&src).unwrap();
        let mut img = Image::new(120, 90, [0; 3]);
        for y in 0..90 {
            for x in 0..120 {
                img.set(x, y, [(x * 2) as u8, (y * 2) as u8, ((x * y) % 256) as u8]);
            }
        }
        let jpeg = formats::export(
            &crate::engine::layers::Stack::new(img.clone()),
            &Export::PRESETS[0].1,
        )
        .unwrap();
        std::fs::write(src.join("broken.jpg"), &jpeg[..jpeg.len() * 6 / 10]).unwrap();
        formats::save(&src.join("whole.png"), &img, None).unwrap();
        let mut e = Export::PRESETS[0].1;
        e.format = formats::Format::Png;
        let r = convert_folder(
            &src,
            &dir.path().join("out"),
            &e,
            None,
            &Arc::new(Progress::default()),
        )
        .unwrap();
        assert_eq!(r.written.len(), 2, "{r:?}");
        assert_eq!(r.noted.len(), 1, "{r:?}");
        let s = r.summary();
        assert!(
            s.starts_with("Converted 2 pictures\n1 picture opened with a note:\nbroken.jpg: This JPEG file is incomplete"),
            "{s}"
        );
    }

    /// UX-343: a failed file is said in the words File > Open uses, not the
    /// decoder's.
    #[test]
    fn a_failed_file_is_said_plainly() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty.png");
        std::fs::write(&empty, "").unwrap();
        let text = dir.path().join("text.png");
        std::fs::write(&text, "not a picture").unwrap();
        let r = Report {
            unopened: vec![empty.clone(), text.clone()],
            failed: vec![
                (empty, "unexpected end of file".into()),
                (
                    text,
                    "Format error decoding Png: Invalid PNG signature.".into(),
                ),
            ],
            ..Report::default()
        };
        let s = r.summary();
        assert!(
            s.contains("\nCan't open empty.png: the file is empty."),
            "{s}"
        );
        assert!(
            s.contains(
                "\nCan't open text.png: it isn't a picture Pixtorium can read, or it is damaged."
            ),
            "{s}"
        );
        assert!(!s.contains("Invalid PNG"), "{s}");
    }

    /// UX-343: only an open failure is said as File > Open says it; a macro's
    /// or a write's keeps its own words.
    #[test]
    fn a_failure_after_opening_keeps_its_words() {
        let r = Report {
            failed: vec![(PathBuf::from("a.png"), "macro Old: step 1 failed".into())],
            ..Report::default()
        };
        assert!(
            r.summary().contains("\na.png: macro Old: step 1 failed"),
            "{}",
            r.summary()
        );
    }

    /// UX-178: Stop ends the run before the next file.
    #[test]
    fn stop_ends_between_files() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("in");
        std::fs::create_dir_all(&src).unwrap();
        formats::save(&src.join("a.png"), &Image::new(10, 10, [0; 3]), None).unwrap();
        let p = Arc::new(Progress::default());
        p.stop.store(true, Ordering::Relaxed);
        let r = convert_folder(
            &src,
            &dir.path().join("out"),
            &Export::PRESETS[0].1,
            None,
            &p,
        )
        .unwrap();
        assert!(r.stopped && r.written.is_empty());
    }
}

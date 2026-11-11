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
        if self.written.is_empty() && self.failed.is_empty() && !self.stopped {
            return tr("There are no pictures in the source folder.").into();
        }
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

/// The pictures in `dir` and, with `subfolders`, in the folders below it,
/// each with the folder it sits in, relative to `dir` (empty for `dir`
/// itself). `skip` (the destination, when it lies inside) is not entered.
fn pictures_under(
    dir: &Path,
    subfolders: bool,
    skip: &Path,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut all = Vec::new();
    let mut todo = vec![PathBuf::new()];
    while let Some(rel) = todo.pop() {
        let here = dir.join(&rel);
        all.extend(pictures_in(&here)?.into_iter().map(|p| (p, rel.clone())));
        if subfolders {
            let mut below: Vec<PathBuf> = std::fs::read_dir(&here)
                .map_err(|e| format!("{}: {e}", here.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_dir() && p.as_path() != skip)
                .collect();
            below.sort();
            todo.extend(
                below
                    .into_iter()
                    .rev()
                    .filter_map(|p| p.file_name().map(|n| rel.join(n))),
            );
        }
    }
    Ok(all)
}

/// Where `src`'s copy goes in `dst`: its name and `suffix` with the format's
/// extension, " (1)", " (2)" … added rather than overwrite anything or take a
/// name in `taken` (copies planned but not yet written).
fn named(
    src: &Path,
    dst: &Path,
    suffix: &str,
    ext: &str,
    taken: &std::collections::HashSet<PathBuf>,
) -> PathBuf {
    let stem = src
        .file_stem()
        .map_or_else(|| "picture".into(), |s| s.to_string_lossy().into_owned());
    let mut p = dst.join(format!("{stem}{suffix}.{ext}"));
    let mut n = 1;
    while p.exists() || taken.contains(&p) {
        p = dst.join(format!("{stem}{suffix} ({n}).{ext}"));
        n += 1;
    }
    p
}

/// What a run does besides the export settings.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Also the pictures in the folders below the source; the copies keep
    /// that layout.
    pub subfolders: bool,
    /// Added to each name before the extension (`photo` → `photo-web.jpg`);
    /// `{n}` stands for the picture's number in the run (`-{n}` → `-07`).
    pub suffix: String,
    /// Each file at most this many KB (0: the export settings as they are).
    pub max_kb: u32,
    /// #614: every copy cropped from the middle to a target's proportions
    /// and scaled to exactly its size (the longest side is then not used).
    pub fit: Option<(usize, usize)>,
    /// #614: transparent areas filled with white, whatever the format.
    pub white: bool,
    /// #624: with a target, keep the whole picture (a cutout trimmed to the
    /// product) inside it with this margin in percent, not cropped.
    pub whole: Option<u8>,
    /// #627: a picture whose color and brightness every copy takes on (a
    /// file path), and how far, percent: a shoot comes out consistent.
    pub match_to: Option<(PathBuf, u8)>,
}

/// Why a picture failed, and whether it was in opening the file.
type Failure = (String, bool);

/// One picture's turn: where it goes, and what happened.
struct Job {
    from: PathBuf,
    to: PathBuf,
    outcome: Option<Result<(PathBuf, Vec<String>), Failure>>,
}

/// Opens `f`, plays the macro, writes the copy to `out`. The error, and
/// whether it was in opening the file.
fn convert_one(
    f: &Path,
    out: &Path,
    e: &Export,
    m: Option<&Macro>,
    opts: &Options,
    reference: &Option<(crate::ops::develop::matching::Stats, u8)>,
) -> Result<Vec<String>, Failure> {
    let max_kb = opts.max_kb;
    let reference = reference.as_ref();
    // What opening it says (cut short, many pages …) is said here too.
    let (mut stack, mut notes) =
        formats::open_layers_path_noted(f).map_err(|err| (err.to_string(), true))?;
    if let Some(m) = m {
        stack = crate::mcp::macro_on(stack, m).map_err(|err| (err, false))?;
    }
    if let Some((to, strength)) = reference {
        stack = formats::match_stack(&stack, to, *strength);
    }
    let mut at = *e;
    if opts.fit.is_some() || opts.white {
        stack = formats::fit_stack(&stack, opts.fit, opts.white, opts.whole);
        if opts.fit.is_some() {
            at.long_side = 0;
        }
    }
    let e = &at;
    let e = if max_kb > 0 {
        formats::fit_export(&stack, e, max_kb as usize * 1000)
            .ok_or_else(|| (tr("No picture that small can be made.").to_string(), false))?
    } else {
        *e
    };
    // A target's size is exact unless the size limit could not be met at it:
    // say which copies came out smaller (QA 2026-11-11, #654).
    if let Some((tw, th)) = opts.fit
        && e.long_side != 0
    {
        let (w, h) = formats::export_size(stack.w, stack.h, e.long_side);
        if (w, h) != (tw, th) {
            notes.push(crate::i18n::en_args(
                "This copy is {w} × {h} px, smaller than the {tw} × {th} target, to fit {kb} KB.",
                &[
                    ("w", &w),
                    ("h", &h),
                    ("tw", &tw),
                    ("th", &th),
                    ("kb", &max_kb),
                ],
            ));
        }
    }
    let bytes = formats::export(&stack, &e).map_err(|err| (err.to_string(), false))?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|err| (err.to_string(), false))?;
    }
    std::fs::write(out, bytes).map_err(|err| (err.to_string(), false))?;
    Ok(notes)
}

/// Converts every picture in `src` into `dst` by `e`, with the macro `m`
/// played on each first (UX-178), counting in `progress`. A file
/// that fails is reported and the rest go on. The pictures are done on
/// several threads at once (UX-380); the names are settled first, in the
/// folder's order, so no two copies take the same one.
pub fn convert_folder(
    src: &Path,
    dst: &Path,
    e: &Export,
    m: Option<&Macro>,
    opts: &Options,
    progress: &Arc<Progress>,
) -> Result<Report, String> {
    std::fs::create_dir_all(dst).map_err(|err| format!("{}: {err}", dst.display()))?;
    let found = pictures_under(src, opts.subfolders, dst)?;
    progress.total.store(found.len(), Ordering::Relaxed);
    // #627: the reference's color, worked out once.
    let reference = match &opts.match_to {
        None => None,
        Some((path, strength)) => {
            let img = formats::load(path).map_err(|err| format!("{}: {err}", path.display()))?;
            let stats = crate::ops::develop::matching::stats(&img, None)
                .ok_or_else(|| format!("{}: the picture is empty", path.display()))?;
            Some((stats, *strength))
        }
    };
    let ext = e.format.extensions()[0];
    let mut taken = std::collections::HashSet::new();
    let digits = found.len().to_string().len();
    let jobs: Vec<std::sync::Mutex<Job>> = found
        .into_iter()
        .enumerate()
        .map(|(i, (from, rel))| {
            // #616: {n} is the picture's number in the run, 001, 002 ...
            let suffix = opts
                .suffix
                .replace("{n}", &format!("{:0digits$}", i + 1, digits = digits));
            let to = named(&from, &dst.join(rel), &suffix, ext, &taken);
            taken.insert(to.clone());
            std::sync::Mutex::new(Job {
                from,
                to,
                outcome: None,
            })
        })
        .collect();
    let next = AtomicUsize::new(0);
    let work = || {
        loop {
            if progress.stop.load(Ordering::Relaxed) {
                return;
            }
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = jobs.get(i) else {
                return;
            };
            let (from, to) = {
                let j = job.lock().unwrap();
                (j.from.clone(), j.to.clone())
            };
            let r = convert_one(&from, &to, e, m, opts, &reference).map(|notes| (to, notes));
            job.lock().unwrap().outcome = Some(r);
            progress.done.fetch_add(1, Ordering::Relaxed);
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = batch_threads().min(jobs.len().max(1));
        std::thread::scope(|s| {
            for _ in 1..threads {
                s.spawn(work);
            }
            work();
        });
    }
    #[cfg(target_arch = "wasm32")]
    work();
    let mut report = Report::default();
    for job in jobs {
        let j = job.into_inner().unwrap();
        match j.outcome {
            Some(Ok((out, notes))) => {
                for note in notes {
                    report.noted.push((j.from.clone(), note));
                }
                report.written.push(out);
            }
            Some(Err((why, opening))) => {
                if opening {
                    report.unopened.push(j.from.clone());
                }
                report.failed.push((j.from, why));
            }
            None => report.stopped = true,
        }
    }
    Ok(report)
}

/// How many pictures are worked on at once: the cores but one, at most
/// four (each holds a whole picture, and the effects use cores too).
#[cfg(not(target_arch = "wasm32"))]
fn batch_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get().saturating_sub(1))
        .clamp(1, 4)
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
    pub opts: Options,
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
            opts: Options::default(),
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

pub(super) fn choose_folder(title: &str) -> Option<PathBuf> {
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
            // The rows scroll when the window is short, so Convert stays in reach.
            let room = (ctx.content_rect().height() - 230.0).max(160.0);
            egui::ScrollArea::vertical()
                .max_height(room)
                .auto_shrink([false, true])
                .show(ui, |ui| {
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
                    ui.add_enabled(
                        d.opts.fit.is_none(),
                        egui::DragValue::new(&mut d.export.long_side).range(0..=30000).suffix(" px"),
                    );
                    ui.label(egui::RichText::new(tr("0 keeps the size; never enlarged")).weak());
                });
                ui.end_row();
                // #614: a target's size, as Crop's Fit for.
                ui.label(tr("Fit for"));
                ui.horizontal(|ui| {
                    let now = d
                        .opts
                        .fit
                        .and_then(|s| super::crop::FITS.iter().find(|f| (f.1, f.2) == s));
                    let combo = egui::ComboBox::from_id_salt("batch-fit")
                        .selected_text(now.map_or(tr("None"), |f| tr(f.0)))
                        .height(320.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut d.opts.fit, None, tr("None"));
                            for (name, w, h, why) in super::crop::FITS {
                                ui.selectable_value(&mut d.opts.fit, Some((w, h)), tr(name))
                                    .on_hover_text(tr(why));
                            }
                        });
                    super::widgets::named_combo(combo.response, tr("Batch fit for"));
                    ui.checkbox(&mut d.opts.white, tr("White background"));
                });
                ui.end_row();
                // #624: the product whole, in the middle, with room around it.
                if d.opts.fit.is_some() {
                    ui.label("");
                    ui.horizontal(|ui| {
                        let mut on = d.opts.whole.is_some();
                        ui.checkbox(&mut on, tr("Keep the whole picture"));
                        let mut m = d.opts.whole.unwrap_or(10);
                        if on {
                            let l = ui.label(tr("Margin"));
                            ui.add(egui::DragValue::new(&mut m).range(0..=40).suffix(" %"))
                                .labelled_by(l.id);
                        }
                        d.opts.whole = on.then_some(m);
                    });
                    ui.end_row();
                }
                // #620: the size limit, as File > Export's Fit to size.
                let l = ui.label(tr("Fit to size"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut d.opts.max_kb).range(0..=50000).suffix(" KB"))
                        .labelled_by(l.id);
                    ui.label(egui::RichText::new(tr("(0 = as is)")).weak());
                });
                ui.end_row();
                // #627: every copy takes on the color of one picture.
                ui.label(tr("Look like"));
                ui.horizontal(|ui| {
                    let mut path = d.opts.match_to.as_ref().map_or(String::new(), |m| m.0.display().to_string());
                    let strength = d.opts.match_to.as_ref().map_or(80, |m| m.1);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut path)
                            .desired_width(200.0)
                            .hint_text(tr("a picture, or none")),
                    );
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, tr("Look like")));
                    if ui.button(tr("Choose…")).clicked()
                        && std::env::var_os("PIXTORIUM_NO_DIALOGS").is_none()
                        && let Some(p) = rfd::FileDialog::new()
                            .set_title(tr("Look like"))
                            .add_filter("Pictures", super::platform::IMAGE_EXTS)
                            .pick_file()
                    {
                        path = p.display().to_string();
                    }
                    let mut st = strength as u32;
                    if !path.trim().is_empty() {
                        let l = ui.label(tr("Strength"));
                        ui.add(egui::DragValue::new(&mut st).range(0..=100).suffix(" %"))
                            .labelled_by(l.id);
                    }
                    d.opts.match_to = (!path.trim().is_empty()).then(|| (PathBuf::from(path.trim()), st as u8));
                });
                ui.end_row();
                ui.label(tr("Photo details"));
                let mut keep = !d.export.strip_metadata;
                ui.checkbox(&mut keep, tr("Keep camera and copyright"));
                d.export.strip_metadata = !keep;
                ui.end_row();
                if keep {
                    ui.label("");
                    let mut place = !d.export.strip_location;
                    ui.checkbox(&mut place, tr("Keep where it was taken (GPS)"));
                    d.export.strip_location = !place;
                    ui.end_row();
                }
                ui.label(tr("Folders"));
                ui.checkbox(&mut d.opts.subfolders, tr("Include subfolders"));
                ui.end_row();
                let l = ui.label(tr("Add to the name"));
                ui.add(egui::TextEdit::singleline(&mut d.opts.suffix).desired_width(120.0).hint_text("-web, -{n}"))
                    .labelled_by(l.id);
                ui.end_row();
                // UX-308: the same output sharpening as File › Export.
                super::export_ui::sharpen_row(ui, &mut d.export.sharpen);
                // UX-296: the same watermark as File › Export.
                super::export_ui::watermark_cells(ui, &mut wm, &mut d.export.mark);
                ui.end_row();
            });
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
                        let (src, dst, e, q, o) = (
                            PathBuf::from(d.src.trim()),
                            PathBuf::from(d.dst.trim()),
                            d.export,
                            p.clone(),
                            d.opts.clone(),
                        );
                        let m = d.play.as_deref().and_then(macros::find);
                        crate::watermark::set(wm.clone());
                        let rx = super::platform::spawn(move || convert_folder(&src, &dst, &e, m.as_ref(), &o, &q));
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

    /// QA 2026-11-11: a folder of camera files is scanned for every kind the
    /// program opens: Canon CR3 and Fujifilm RAF were left out of the list, so
    /// a batch skipped them without a word.
    #[test]
    fn a_folder_scan_lists_every_camera_raw_kind_and_svg_and_pdf() {
        let dir = tempfile::tempdir().unwrap();
        for n in [
            "a.CR3", "b.raf", "c.dng", "d.nef", "e.svg", "f.PDF", "g.txt", "h.doc",
        ] {
            std::fs::write(dir.path().join(n), b"x").unwrap();
        }
        let names: Vec<String> = pictures_in(dir.path())
            .unwrap()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        for want in ["a.CR3", "b.raf", "c.dng", "d.nef", "e.svg", "f.PDF"] {
            assert!(
                names.iter().any(|n| n == want),
                "{want} missing from {names:?}"
            );
        }
        assert!(
            !names.iter().any(|n| n == "g.txt" || n == "h.doc"),
            "{names:?}"
        );
    }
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
            strip_location: false,
            mark: false,
            frame_ms: 0,
            sharpen: 0,
        };
        let p = Arc::new(Progress::default());
        let r = convert_folder(&src, &dst, &e, None, &Options::default(), &p).unwrap();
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
        let again = convert_folder(
            &src,
            &dst,
            &e,
            None,
            &Options::default(),
            &Arc::new(Progress::default()),
        )
        .unwrap();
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
            strip_location: false,
            mark: true,
            frame_ms: 0,
            sharpen: 0,
        };
        let r = convert_folder(
            &src,
            &dst,
            &e,
            None,
            &Options::default(),
            &Arc::new(Progress::default()),
        )
        .unwrap();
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
            &Options::default(),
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
            &Options::default(),
            &p,
        )
        .unwrap();
        assert!(r.stopped && r.written.is_empty());
    }

    fn fresh(w: usize, h: usize, seed: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let v = (x * 7 + y * 13 + seed * 31) % 251;
                img.set(x, y, [v as u8, (v * 3 % 256) as u8, (x * y % 256) as u8]);
            }
        }
        img
    }

    /// #620: the folders below are done too and the copies keep the layout,
    /// a destination inside the source is not entered again, and the suffix
    /// goes before the extension.
    #[test]
    fn subfolders_keep_their_layout_and_a_suffix_is_added() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("in"), dir.path().join("in").join("out"));
        std::fs::create_dir_all(src.join("a").join("b")).unwrap();
        for p in ["top.png", "a/mid.png", "a/b/deep.png"] {
            formats::save(&src.join(p), &fresh(40, 30, 1), None).unwrap();
        }
        let mut e = Export::PRESETS[0].1;
        e.format = Format::Png;
        let opts = Options {
            subfolders: true,
            suffix: "-web".into(),
            ..Options::default()
        };
        let p = Arc::new(Progress::default());
        let r = convert_folder(&src, &dst, &e, None, &opts, &p).unwrap();
        assert_eq!(r.written.len(), 3, "{r:?}");
        for p in ["top-web.png", "a/mid-web.png", "a/b/deep-web.png"] {
            assert!(dst.join(p).is_file(), "{p}");
        }
        // Run again: the copies are not copied (the destination is skipped), and nothing is overwritten.
        let r = convert_folder(&src, &dst, &e, None, &opts, &p).unwrap();
        assert_eq!(r.written.len(), 3, "{r:?}");
        assert!(dst.join("top-web (1).png").is_file());
        assert!(!dst.join("out").exists());
        // Without the option the folders below are left alone.
        let flat = dir.path().join("flat");
        let r = convert_folder(&src, &flat, &e, None, &Options::default(), &p).unwrap();
        assert_eq!(r.written.len(), 1, "{r:?}");
    }

    /// #620: a size limit gives each file at most that many KB.
    #[test]
    fn each_file_is_fitted_to_the_size_asked() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        for i in 0..2 {
            formats::save(&src.join(format!("p{i}.png")), &fresh(600, 400, i), None).unwrap();
        }
        let mut e = Export::PRESETS[0].1;
        e.format = Format::Jpeg;
        e.quality = 95;
        e.long_side = 0;
        let big = convert_folder(
            &src,
            &dst.join("big"),
            &e,
            None,
            &Options::default(),
            &Arc::new(Progress::default()),
        )
        .unwrap();
        let big_size = std::fs::metadata(&big.written[0]).unwrap().len();
        let opts = Options {
            max_kb: 20,
            ..Options::default()
        };
        let r = convert_folder(
            &src,
            &dst.join("small"),
            &e,
            None,
            &opts,
            &Arc::new(Progress::default()),
        )
        .unwrap();
        assert_eq!(r.written.len(), 2, "{r:?}");
        for f in &r.written {
            let n = std::fs::metadata(f).unwrap().len();
            assert!(n <= 20_000 && n < big_size, "{} is {n} bytes", f.display());
        }
    }

    /// #622: many pictures done at once all arrive, each under its own name
    /// even when two share a stem, and the report keeps the folder's order.
    #[test]
    fn a_crowd_of_pictures_is_converted_in_order_under_distinct_names() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        for i in 0..24 {
            formats::save(&src.join(format!("p{i:02}.png")), &fresh(64, 48, i), None).unwrap();
        }
        // The same stem in two formats.
        formats::save(&src.join("p00.bmp"), &fresh(64, 48, 99), None).unwrap();
        let mut e = Export::PRESETS[0].1;
        e.format = Format::Png;
        e.long_side = 0;
        let p = Arc::new(Progress::default());
        let r = convert_folder(&src, &dst, &e, None, &Options::default(), &p).unwrap();
        assert_eq!(r.written.len(), 25, "{r:?}");
        assert_eq!(p.done.load(Ordering::Relaxed), 25);
        let names: Vec<String> = r
            .written
            .iter()
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 25, "distinct names: {names:?}");
        // Sorted source order: p00.bmp before p00.png.
        assert_eq!(&names[..3], ["p00.png", "p00 (1).png", "p01.png"]);
        // Each copy is its own picture, not another's.
        let again = formats::load(&dst.join("p05.png")).unwrap();
        assert_eq!(again.px, fresh(64, 48, 5).px);
    }

    /// #619: nothing to convert is said, never reported as done.
    #[test]
    fn an_empty_folder_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("in");
        std::fs::create_dir_all(&src).unwrap();
        let r = convert_folder(
            &src,
            &dir.path().join("out"),
            &Export::PRESETS[0].1,
            None,
            &Options::default(),
            &Arc::new(Progress::default()),
        )
        .unwrap();
        assert_eq!(r.summary(), "There are no pictures in the source folder.");
    }

    /// #614: every copy is a target's exact size, cropped from the middle,
    /// and with a white background asked for a cutout's clear areas are
    /// white in a PNG too.
    #[test]
    fn copies_are_cut_to_a_target_on_white() {
        use crate::engine::layers::{Content, Layer, Stack};
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        let mut s = Stack::new(Image::new(200, 100, [200, 30, 30]));
        let mut d = s.layers.remove(0).into_data();
        let mut a = crate::core::Mask {
            w: 200,
            h: 100,
            data: vec![255; 200 * 100],
        };
        a.data[..200 * 100 / 2].fill(0);
        d.content = Content::Pixels {
            alpha: a,
            img: Image::new(200, 100, [200, 30, 30]),
        };
        s.layers.push(Layer::from(d));
        let mut png = Export::PRESETS[0].1;
        png.format = Format::Png;
        std::fs::write(src.join("cutout.png"), formats::export(&s, &png).unwrap()).unwrap();
        let opts = Options {
            fit: Some((60, 60)),
            white: true,
            ..Options::default()
        };
        let r = convert_folder(
            &src,
            &dst,
            &png,
            None,
            &opts,
            &Arc::new(Progress::default()),
        )
        .unwrap();
        assert_eq!(r.written.len(), 1, "{r:?}");
        let (img, alpha) =
            formats::load_bytes_rgba(&std::fs::read(&r.written[0]).unwrap(), None).unwrap();
        assert_eq!((img.w, img.h), (60, 60));
        assert!(alpha.is_none_or(|a| a.data.iter().all(|&v| v == 255)));
        assert_eq!(img.get(30, 5), [255, 255, 255], "the clear top is white");
        assert_eq!(img.get(30, 55), [200, 30, 30]);
    }

    /// QA 2026-11-11, #654: a copy that came out smaller than its target
    /// because the size limit could not be met at the target's size says so.
    #[test]
    fn a_copy_smaller_than_its_target_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        let mut noisy = Image::new(300, 300, [0; 3]);
        for y in 0..300 {
            for x in 0..300 {
                noisy.set(
                    x,
                    y,
                    [
                        ((x * 31 + y * 17) % 256) as u8,
                        ((x * y) % 256) as u8,
                        ((x + 3 * y) % 256) as u8,
                    ],
                );
            }
        }
        formats::save(&src.join("noise.png"), &noisy, None).unwrap();
        let mut e = Export::PRESETS[0].1;
        e.format = Format::Jpeg;
        let opts = Options {
            fit: Some((300, 300)),
            max_kb: 5,
            ..Options::default()
        };
        let r =
            convert_folder(&src, &dst, &e, None, &opts, &Arc::new(Progress::default())).unwrap();
        assert_eq!(r.written.len(), 1, "{r:?}");
        let said = format!("{r:?}");
        assert!(
            said.contains("smaller than the 300 × 300 target, to fit 5 KB"),
            "{said}"
        );
    }

    /// #616: `{n}` in the added text is the picture's number in the run,
    /// padded to the count's width, so a series is numbered.
    #[test]
    fn the_added_text_can_number_the_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        for i in 0..10 {
            formats::save(&src.join(format!("p{i}.png")), &fresh(20, 20, i), None).unwrap();
        }
        let mut e = Export::PRESETS[0].1;
        e.format = Format::Png;
        let opts = Options {
            suffix: "-{n}".into(),
            ..Options::default()
        };
        let r =
            convert_folder(&src, &dst, &e, None, &opts, &Arc::new(Progress::default())).unwrap();
        assert_eq!(r.written.len(), 10, "{r:?}");
        assert!(dst.join("p0-01.png").is_file() && dst.join("p9-10.png").is_file());
    }

    /// #627: every copy takes on the reference's color and brightness, so a
    /// dark and a bright picture of one shoot come out alike.
    #[test]
    fn copies_take_on_the_color_of_a_reference() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        let dark = {
            let mut i = Image::new(60, 40, [0; 3]);
            for y in 0..40 {
                for x in 0..60 {
                    let v = (20 + x / 3 + y / 4) as u8;
                    i.set(x, y, [v, v, v + 10]);
                }
            }
            i
        };
        formats::save(&src.join("dark.png"), &dark, None).unwrap();
        let mut light = dark.clone();
        for p in &mut light.px {
            *p = p.map(|v| v.saturating_add(150));
        }
        let reference = dir.path().join("ref.png");
        formats::save(&reference, &light, None).unwrap();
        let mut e = Export::PRESETS[0].1;
        e.format = Format::Png;
        e.long_side = 0;
        let plain = convert_folder(
            &src,
            &dst.join("a"),
            &e,
            None,
            &Options::default(),
            &Arc::new(Progress::default()),
        )
        .unwrap();
        let opts = Options {
            match_to: Some((reference, 100)),
            ..Options::default()
        };
        let matched = convert_folder(
            &src,
            &dst.join("b"),
            &e,
            None,
            &opts,
            &Arc::new(Progress::default()),
        )
        .unwrap();
        let mean = |p: &std::path::Path| {
            let i = formats::load(p).unwrap();
            i.px.iter().map(|p| p[0] as u32).sum::<u32>() / i.px.len() as u32
        };
        let (before, after) = (mean(&plain.written[0]), mean(&matched.written[0]));
        let want = light.px.iter().map(|p| p[0] as u32).sum::<u32>() / light.px.len() as u32;
        assert!(after > before + 80, "brighter: {before} -> {after}");
        assert!(
            after.abs_diff(want) < 25,
            "near the reference's {want}: {after}"
        );
        // A reference that is not there fails the run in words.
        let opts = Options {
            match_to: Some((dir.path().join("none.png"), 100)),
            ..Options::default()
        };
        let r = convert_folder(
            &src,
            &dst.join("c"),
            &e,
            None,
            &opts,
            &Arc::new(Progress::default()),
        );
        assert!(r.is_err());
    }
}

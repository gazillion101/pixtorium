//! #618: File › Export for platforms…: one copy of the open picture for each
//! target ticked (the sizes of Crop's Fit for), cut from the middle and
//! saved as a JPEG with a white background, into one folder (desktop).

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use eframe::egui;

use crate::formats::{self, Export};
use crate::i18n::{tr, tr_args, tr_n};

/// The dialog's state: which targets, where, and the run.
pub struct Dialog {
    ticked: Vec<bool>,
    pub dir: String,
    run: Option<Receiver<Result<Vec<PathBuf>, String>>>,
    result: Option<String>,
}

impl Default for Dialog {
    fn default() -> Self {
        Dialog {
            // The posts, the story, the thumbnail, the link preview and the pin.
            ticked: (0..super::crop::FITS.len()).map(|i| i < 6).collect(),
            dir: String::new(),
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

/// A target's name as part of a file name: `Story or Reel` → `story-or-reel`.
pub fn slug(name: &str) -> String {
    name.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Writes a copy of `stack` for each of `targets` (indices of
/// `crop::FITS`) into `dir` as `stem-target.jpg`; nothing is overwritten.
pub fn export_for(
    stack: &crate::engine::layers::Stack,
    stem: &str,
    dir: &Path,
    targets: &[usize],
) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut e = Export::PRESETS[0].1;
    e.long_side = 0;
    e.quality = 90;
    e.sharpen = 1;
    let mut written = Vec::new();
    for &i in targets {
        let (name, w, h, _) = super::crop::FITS[i];
        let copy = formats::fit_stack(stack, Some((w, h)), true, None);
        let bytes = formats::export(&copy, &e).map_err(|err| err.to_string())?;
        let mut path = dir.join(format!("{stem}-{}.jpg", slug(name)));
        let mut n = 1;
        while path.exists() {
            path = dir.join(format!("{stem}-{} ({n}).jpg", slug(name)));
            n += 1;
        }
        std::fs::write(&path, bytes).map_err(|err| format!("{}: {err}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}

impl super::App {
    /// File › Export for platforms…, while open.
    pub(super) fn platforms_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.platforms.take() else {
            return;
        };
        if let Some(rx) = &d.run {
            match rx.try_recv() {
                Ok(r) => {
                    d.result = Some(match r {
                        Ok(files) => tr_n(
                            "Wrote {n} copy",
                            "Wrote {n} copies",
                            files.len() as u64,
                            &[],
                        ),
                        Err(e) => tr_args("Can't export: {err}", &[("err", &e)]),
                    });
                    d.run = None;
                }
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let mut open = true;
        let has_doc = self.docs.get(self.active).is_some();
        egui::Modal::new(egui::Id::new("platforms")).show(ctx, |ui| {
            ui.heading(tr("Export for platforms"));
            ui.label(
                egui::RichText::new(tr(
                    "One copy of the picture for each target ticked, cut to its size and saved as a JPEG on a white background.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            let idle = d.run.is_none();
            for (i, (name, w, h, why)) in super::crop::FITS.iter().enumerate() {
                ui.add_enabled(
                    idle,
                    egui::Checkbox::new(
                        &mut d.ticked[i],
                        format!("{} ({w} × {h})", tr(name)),
                    ),
                )
                .on_hover_text(tr(why));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let l = ui.label(tr("Folder"));
                ui.add_enabled(
                    idle,
                    egui::TextEdit::singleline(&mut d.dir).desired_width(260.0),
                )
                .labelled_by(l.id);
                if ui.add_enabled(idle, egui::Button::new(tr("Choose…"))).clicked()
                    && let Some(p) = super::batch::choose_folder(tr("Where the copies go"))
                {
                    d.dir = p.display().to_string();
                }
            });
            if let Some(r) = &d.result {
                ui.label(r);
            }
            let ready = has_doc && idle && !d.dir.trim().is_empty() && d.ticked.iter().any(|t| *t);
            ui.horizontal(|ui| {
                if ui.add_enabled(ready, egui::Button::new(tr("Export"))).clicked()
                    && let Some(doc) = self.docs.get(self.active)
                {
                    let stem = Path::new(&doc.name)
                        .file_stem()
                        .map_or("picture".into(), |s| s.to_string_lossy().into_owned());
                    let stack = doc.current_stack();
                    let dir = PathBuf::from(d.dir.trim());
                    let targets: Vec<usize> = (0..d.ticked.len()).filter(|&i| d.ticked[i]).collect();
                    d.run = Some(super::platform::spawn(move || {
                        export_for(&stack, &stem, &dir, &targets)
                    }));
                    d.result = None;
                }
                if ui.button(tr("Close")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    open = false;
                }
            });
        });
        if open {
            self.platforms = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Image;
    use crate::engine::layers::Stack;

    /// #618: a copy for every target ticked, each exactly its size, named
    /// by the picture and the target, none overwriting an earlier one.
    #[test]
    fn a_copy_is_made_for_each_platform_ticked() {
        let dir = tempfile::tempdir().unwrap();
        let stack = Stack::new(Image::new(300, 200, [200, 60, 20]));
        let story = super::super::crop::FITS
            .iter()
            .position(|f| f.0 == "Story or Reel")
            .unwrap();
        let thumb = super::super::crop::FITS
            .iter()
            .position(|f| f.0 == "Video thumbnail")
            .unwrap();
        let files = export_for(&stack, "trip", dir.path(), &[story, thumb]).unwrap();
        assert_eq!(files.len(), 2);
        assert!(dir.path().join("trip-story-or-reel.jpg").is_file());
        let t = formats::load(&dir.path().join("trip-video-thumbnail.jpg")).unwrap();
        assert_eq!((t.w, t.h), (1280, 720));
        let s = formats::load(&files[0]).unwrap();
        assert_eq!((s.w, s.h), (1080, 1920));
        export_for(&stack, "trip", dir.path(), &[story]).unwrap();
        assert!(dir.path().join("trip-story-or-reel (1).jpg").is_file());
        assert_eq!(slug("Passport photo, 2 × 2 in"), "passport-photo-2-2-in");
    }
}

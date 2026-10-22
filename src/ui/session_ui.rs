//! The session: the open images kept so a crash, a closed tab or a reload
//! loses nothing, and offered back at the next start
//! (docs/requirements/storage.md, ST-2, ST-7, ST-8).

use std::hash::{Hash, Hasher};

use eframe::egui;

use super::App;
use crate::formats;
use crate::storage::{self, Kept, Session};

/// Images whose layers together exceed this are not kept (ST-7); in the
/// browser far less: keeping one makes copies several times its
/// size, and the page's memory never shrinks back.
#[cfg(not(target_arch = "wasm32"))]
const MAX_PIXELS: usize = 400_000_000;
#[cfg(target_arch = "wasm32")]
const MAX_PIXELS: usize = 50_000_000;
/// Seconds after the last change before the session is kept.
const QUIET: f64 = 2.0;

/// The session's images as kept bytes.
fn encode(
    stacks: Vec<(String, Option<String>, crate::engine::layers::Stack)>,
    active: usize,
) -> Session {
    let images = stacks
        .into_iter()
        .filter_map(|(name, path, st)| {
            formats::ora::encode(&st)
                .ok()
                .map(|ora| Kept { name, path, ora })
        })
        .collect();
    Session { images, active }
}

#[derive(Default)]
pub struct Keeper {
    /// The kept session was read and offered (or there was none).
    resolved: bool,
    pub(super) offer: Option<Session>,
    /// What the last kept session showed.
    saved: Option<u64>,
    /// What the images show now, and since when.
    changed: Option<(u64, f64)>,
    /// Said once: storage failed, or an image was too large to keep.
    warned: bool,
    place: storage::Place,
    /// ST-7: what the page was last told about unkept work.
    flagged: bool,
    /// UX-115: the offer was on screen in an earlier frame, so its
    /// keys are answers to it (not the key that closed the welcome).
    offer_seen: bool,
}

/// ST-7: is there work that leaving the page now would lose? Open
/// images whose latest state is not saved, or whose save is still being
/// written.
pub fn unkept(resolved: bool, images: usize, saved: bool, writing: bool) -> bool {
    resolved && images > 0 && (!saved || writing)
}

impl Keeper {
    pub fn start() -> Keeper {
        Keeper {
            place: storage::request_session(),
            ..Keeper::default()
        }
    }
}

impl App {
    /// A fingerprint of what the session would hold.
    fn session_sig(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.active.hash(&mut h);
        for d in &self.docs {
            (d.id, d.version, &d.name, &d.path).hash(&mut h);
        }
        h.finish()
    }

    /// The open images' layers, with names and files (encoding is left to
    /// [`encode`], which may run on another thread).
    fn session_stacks(
        &mut self,
    ) -> (
        Vec<(String, Option<String>, crate::engine::layers::Stack)>,
        usize,
    ) {
        let mut out = Vec::new();
        let mut skipped = false;
        for d in &self.docs {
            let st = d.current_stack();
            if st.w * st.h * st.layers.len() > MAX_PIXELS {
                skipped = true;
                continue;
            }
            out.push((
                d.name.clone(),
                d.path.as_ref().map(|p| p.display().to_string()),
                st,
            ));
        }
        if skipped && !self.session.warned {
            self.session.warned = true;
            self.message = Some("Very large images are not kept for the next session.".into());
        }
        let active = self.active.min(out.len().saturating_sub(1));
        (out, active)
    }

    /// Keeps the session: in the background while editing, at once (`now`)
    /// on exit or when the page goes away.
    pub(super) fn keep_session_with(&mut self, now: bool) {
        if !self.session.resolved {
            return;
        }
        let sig = self.session_sig();
        if self.session.saved == Some(sig) {
            return;
        }
        let (stacks, active) = self.session_stacks();
        self.session.saved = Some(sig);
        // Saves are numbered: a slow background save never overwrites a
        // newer one.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        static WRITTEN: std::sync::Mutex<u64> = std::sync::Mutex::new(0);
        let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let place = self.session.place.clone();
        // W-24: in the browser the OpenRaster encoding (seconds for
        // a large photo, all on the page's one thread) runs in a worker.
        #[cfg(target_arch = "wasm32")]
        if !stacks.is_empty() {
            let _ = now;
            storage::session_encoding(1);
            let input = crate::engine::work::Input {
                task: crate::engine::work::Task::Session { stacks, active },
                img: crate::core::Image::new(1, 1, [0; 3]),
                alpha: None,
                sel: None,
                images: Default::default(),
                stack: None,
            };
            let _ = super::platform::run_task(
                input,
                super::platform::Lane::Keep,
                &self.egui,
                move |r| {
                    storage::session_encoding(-1);
                    match r {
                        // W-24: the worker stored it, or says why not.
                        Ok(crate::engine::work::Output::Stored(Some(why))) => {
                            storage::set_session_problem(why)
                        }
                        // Made on the page (no worker): written from here.
                        Ok(crate::engine::work::Output::Bytes(bytes)) => {
                            let mut last = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
                            if seq >= *last {
                                *last = seq;
                                storage::save_session_bytes(&bytes);
                            }
                        }
                        _ => {}
                    }
                },
            );
            return;
        }
        let work = move || {
            let s = encode(stacks, active);
            let mut last = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
            if seq < *last {
                return Ok(());
            }
            *last = seq;
            storage::save_session(&place, &s)
        };
        #[cfg(not(target_arch = "wasm32"))]
        if !now {
            std::thread::spawn(work);
            return;
        }
        let _ = now;
        if let Err(e) = work()
            && !self.session.warned
        {
            self.session.warned = true;
            self.message = Some(format!("Open images can't be kept here: {e}"));
        }
    }

    pub(super) fn keep_session(&mut self) {
        self.keep_session_with(true);
    }

    /// Each frame: offer the last session back; keep this one when it has
    /// been quiet for a moment.
    pub(super) fn session_frame(&mut self, ctx: &egui::Context) {
        if !self.session.resolved && self.session.offer.is_none() {
            match storage::loaded_session() {
                Some(Some(s)) if !s.images.is_empty() => self.session.offer = Some(s),
                Some(_) => self.session.resolved = true,
                None => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        // UX-115: the welcome comes first; two boxes over each other help
        // nobody. The offer waits for it to close.
        if self.onboarding.open {
            return;
        }
        if let Some(s) = self.session.offer.take() {
            let n = s.images.len();
            // UX-74: Enter and Esc restore, the choice that loses
            // nothing; Discard is the one that needs a click.
            // UX-115: not a key pressed before the offer was seen
            // (Esc or Enter closing the welcome in the same frame).
            let seen = std::mem::replace(&mut self.session.offer_seen, true);
            let mut choice = (seen
                && ctx.input(|i| {
                    i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter)
                }))
            .then_some(true);
            egui::Modal::new(egui::Id::new("restore-session")).show(ctx, |ui| {
                ui.heading("Welcome back");
                ui.label(format!(
                    "Restore {n} image{} from your last session?",
                    if n == 1 { "" } else { "s" }
                ));
                ui.horizontal(|ui| {
                    let restore = egui::Button::new(
                        egui::RichText::new("Restore")
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(super::widgets::ACCENT);
                    if ui.add(restore).clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Discard").clicked() {
                        choice = Some(false);
                    }
                });
            });
            match choice {
                Some(restore) => {
                    self.session.resolved = true;
                    if restore {
                        self.restore_session(s);
                    } else {
                        // Replaced by this session from now on.
                        let _ = storage::save_session(&self.session.place, &Session::default());
                        self.session.saved = None;
                    }
                }
                None => self.session.offer = Some(s),
            }
            return;
        }
        if !self.session.resolved {
            return;
        }
        // ST-8: storage that turned out to fail is said once.
        if !self.session.warned
            && !self.docs.is_empty()
            && let Some(why) = storage::session_problem()
        {
            self.session.warned = true;
            self.message = Some(format!("Open images can't be kept here: {why}."));
        }
        let sig = self.session_sig();
        let saved = self.session.saved == Some(sig);
        self.flag_unkept(unkept(true, self.docs.len(), saved, storage::writing()));
        if storage::writing() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if saved {
            self.session.changed = None;
            return;
        }
        let now = ctx.input(|i| i.time);
        let since = match self.session.changed {
            Some((s, t)) if s == sig => t,
            _ => {
                self.session.changed = Some((sig, now));
                now
            }
        };
        if now - since >= QUIET && self.job.is_none() {
            self.keep_session_with(false);
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(QUIET));
        }
    }

    /// ST-7: tells the page whether leaving would lose work, so it
    /// can ask first (web/recover.js, beforeunload).
    fn flag_unkept(&mut self, unkept: bool) {
        if unkept == self.session.flagged {
            return;
        }
        self.session.flagged = unkept;
        #[cfg(target_arch = "wasm32")]
        if let Some(w) = web_sys::window() {
            let _ = js_sys::Reflect::set(&w, &"__pixtoriumUnkept".into(), &unkept.into());
        }
    }

    fn restore_session(&mut self, s: Session) {
        let first = self.docs.len();
        let mut lost = 0;
        for k in s.images {
            match formats::ora::decode(&k.ora) {
                Ok(stack) => {
                    self.add_layered_doc(k.name, k.path.map(std::path::PathBuf::from), stack);
                    // What was kept may not be in its file.
                    if let Some(d) = self.docs.last_mut() {
                        d.mark_unsaved();
                    }
                }
                Err(_) => lost += 1,
            }
        }
        if self.docs.len() > first {
            self.active = (first + s.active).min(self.docs.len() - 1);
        }
        if lost > 0 {
            self.message = Some(format!(
                "{lost} image(s) of the last session could not be read."
            ));
        }
    }

    #[doc(hidden)]
    /// For tests: keep the session now.
    pub fn keep_session_for_test(&mut self) {
        self.keep_session();
    }

    #[doc(hidden)]
    /// For tests: whether the last session is being offered.
    pub fn session_offered_for_test(&self) -> bool {
        self.session.offer.is_some()
    }
}

#[cfg(test)]
mod unkept_tests {
    use super::unkept;

    /// ST-7: leaving asks only when open images have changes not yet
    /// saved or still being written.
    #[test]
    fn leaving_asks_only_for_unkept_work() {
        assert!(unkept(true, 1, false, false), "a change not saved yet");
        assert!(unkept(true, 2, true, true), "saved, still being written");
        assert!(!unkept(true, 1, true, false), "kept");
        assert!(!unkept(true, 0, false, false), "no images open");
        assert!(
            !unkept(false, 1, false, false),
            "before the last session was offered"
        );
    }
}

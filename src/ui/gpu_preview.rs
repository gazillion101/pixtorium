//! UX-319: the live preview of an operation computed on the graphics card
//! from a copy of the picture kept there, and drawn from a texture the card
//! writes, so a slider drag moves no pixels through the processor. Where
//! the card cannot compute, or the operation or the picture is one this
//! does not take, the processor makes the preview as before.

use crate::core::Image;
use crate::core::Mask;
use crate::engine::catalog::Operation;
use crate::gpu::compute::{Compute, GpuImage, Target};
use eframe::egui;
use eframe::egui_wgpu::{RenderState, wgpu};

/// What the card is asked to do.
pub enum Job {
    /// A Gaussian blur of this standard deviation.
    Blur(f32),
    /// Glow or halation: amount, spread, threshold (percent), and the
    /// tint in linear light for halation.
    Glow((f32, f32, f32), Option<[f32; 3]>),
    /// Motion blur: angle in degrees, distance in pixels.
    Motion(f32, u32),
    /// Unsharp mask: gain, blur radius, threshold.
    Unsharp(f32, f32, u8),
    /// Every color replaced by what an operation made of it (the operation
    /// run on the table of colors).
    Colors(Image),
    /// Deblur, with its settings.
    Deblur(crate::ops::sharpen_tools::DeblurParams),
    /// Radial blur, with its settings.
    Radial(crate::ops::blur_gallery::RadialParams),
    /// Tilt-shift, with its settings.
    Tilt(crate::ops::blur_gallery::TiltParams),
}

impl Job {
    /// Whether the job is laid out by the area it works on (its center, its
    /// edges): the card works on the whole picture, so with a selection,
    /// whose bounds are then the area, the processor makes the preview.
    pub fn whole_picture_only(&self) -> bool {
        matches!(self, Job::Deblur(_) | Job::Radial(_) | Job::Tilt(_))
    }
}

/// A number setting, as given or else at its default (whole or fractional).
fn number(
    op: &Operation,
    params: &serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Option<f64> {
    use crate::engine::catalog::Kind;
    if let Some(v) = params.get(name).and_then(|v| v.as_f64()) {
        return Some(v);
    }
    match op.params.iter().find(|p| p.name == name)?.kind {
        Kind::Int { default, .. } => Some(default as f64),
        Kind::Float { default, .. } => Some(default),
        _ => None,
    }
}

/// The blur's standard deviation when the operation is a Gaussian blur.
fn blur_sigma(op: &Operation, params: &serde_json::Map<String, serde_json::Value>) -> Option<f32> {
    (op.name == "blur" && params.get("method").and_then(|v| v.as_str()) == Some("gaussian"))
        .then(|| params.get("radius").and_then(|v| v.as_f64()).unwrap_or(2.0) as f32)
}

/// Whether the operation, with these settings, changes each color alone: no
/// neighbors, no place in the picture, nothing worked out from the
/// picture as a whole (a test runs every one of these to check it).
pub fn pointwise(op: &Operation, params: &serde_json::Map<String, serde_json::Value>) -> bool {
    let num = |k: &str| params.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
    match op.name {
        "brightness_contrast"
        | "curves"
        | "hue_saturation"
        | "colorize"
        | "levels"
        | "vibrance"
        | "color_mixer"
        | "black_and_white"
        | "invert"
        | "color_grade"
        | "dodge_burn"
        | "color_balance"
        | "channel_mixer"
        | "selective_color"
        | "gradient_map"
        | "threshold" => true,
        // Highlights and shadows look at the neighborhood.
        "light" => num("highlights") == 0.0 && num("shadows") == 0.0,
        // The automatic one looks at the whole picture.
        "white_balance" => params.get("method").and_then(|v| v.as_str()) != Some("auto"),
        _ => false,
    }
}

/// The copy of a picture on the card, and which picture it is.
struct Resident {
    doc: u64,
    version: u64,
    img: GpuImage,
}

/// The texture the window draws.
struct Shown {
    target: Target,
    id: egui::TextureId,
    filter: wgpu::FilterMode,
}

pub struct GpuPreview {
    compute: Compute,
    rs: RenderState,
    resident: Option<Resident>,
    shown: Option<Shown>,
}

impl GpuPreview {
    /// The preview on the window's own card, or `None` where it cannot
    /// compute.
    pub fn new(rs: &RenderState) -> Option<GpuPreview> {
        let compute = Compute::new(rs.device.clone(), rs.queue.clone(), &rs.adapter)?;
        Some(GpuPreview {
            compute,
            rs: rs.clone(),
            resident: None,
            shown: None,
        })
    }

    /// What the card does for this operation with these settings, if it
    /// does it.
    pub fn job(op: &Operation, params: &serde_json::Map<String, serde_json::Value>) -> Option<Job> {
        if let Some(sigma) = blur_sigma(op, params) {
            return Some(Job::Blur(sigma));
        }
        if op.name == "glow" || op.name == "halation" {
            let images = crate::engine::catalog::Images::new();
            let a = crate::engine::catalog::Args::new(op, params, &images).ok()?;
            let tint = if op.name == "halation" {
                let c = a.color("tint").ok()?;
                Some(c.map(|v| crate::ops::develop::color::srgb_to_linear(v as f32 / 255.0)))
            } else {
                None
            };
            return Some(Job::Glow(
                (
                    number(op, params, "amount")? as f32,
                    number(op, params, "spread")? as f32,
                    number(op, params, "threshold")? as f32,
                ),
                tint,
            ));
        }
        if op.name == "motion_blur" {
            return Some(Job::Motion(
                number(op, params, "angle")? as f32,
                number(op, params, "distance")?.max(1.0) as u32,
            ));
        }
        if op.name == "unsharp_mask"
            && params.get("preset").and_then(|v| v.as_str()) == Some("custom")
        {
            return Some(Job::Unsharp(
                number(op, params, "amount")? as f32 / 100.0,
                number(op, params, "radius")? as f32,
                number(op, params, "threshold")?.clamp(0.0, 255.0) as u8,
            ));
        }
        if matches!(op.name, "deblur" | "radial_blur" | "tilt_shift") {
            let images = crate::engine::catalog::Images::new();
            let a = crate::engine::catalog::Args::new(op, params, &images).ok()?;
            return match op.name {
                "deblur" => crate::engine::fx::deblur_settings(&a).ok().map(Job::Deblur),
                "radial_blur" => crate::engine::fx::radial_settings(&a).ok().map(Job::Radial),
                _ => crate::engine::fx::tilt_settings(&a).ok().map(Job::Tilt),
            };
        }
        if !pointwise(op, params) {
            return None;
        }
        // The operation run on the table of colors: it is small, and what
        // makes the card's result agree with the processor's.
        let colors = crate::engine::catalog::run(
            op,
            params,
            &crate::gpu::compute::lattice(),
            None,
            &crate::engine::catalog::Images::new(),
        )
        .ok()?;
        Some(Job::Colors(colors))
    }

    /// Does `job` to the picture of document `doc` (at `version`) and puts
    /// the result in the texture; the texture's id, or `None` when the
    /// picture is too large for the card.
    pub fn make(
        &mut self,
        (doc, version): (u64, u64),
        img: &Image,
        job: &Job,
        (opacity, mask): (u32, Option<&Mask>),
        smooth: bool,
    ) -> Option<egui::TextureId> {
        if !self.compute.fits(img.w, img.h) {
            return None;
        }
        if self.resident.as_ref().is_none_or(|r| {
            (r.doc, r.version) != (doc, version) || (r.img.w, r.img.h) != (img.w, img.h)
        }) {
            self.resident = Some(Resident {
                doc,
                version,
                img: self.compute.upload(img),
            });
        }
        let resident = self.resident.as_ref()?;
        let out = match job {
            Job::Blur(sigma) => self.compute.gaussian_blur(&resident.img, *sigma),
            Job::Glow(settings, tint) => self.compute.glow(&resident.img, *settings, *tint),
            Job::Motion(angle, distance) => {
                self.compute.motion_blur(&resident.img, *angle, *distance)
            }
            Job::Unsharp(gain, sigma, threshold) => {
                self.compute
                    .unsharp_mask(&resident.img, *gain, *sigma, *threshold)
            }
            Job::Colors(made) => {
                self.compute.set_colors(made);
                self.compute.apply_colors(&resident.img)
            }
            Job::Deblur(settings) => self.compute.deblur(&resident.img, settings),
            Job::Radial(settings) => self.compute.radial_blur(&resident.img, settings)?,
            Job::Tilt(settings) => self.compute.tilt_shift(&resident.img, settings),
        };
        // At an opacity, through the selection.
        if opacity < 100 || mask.is_some() {
            let mask = mask.map(|m| self.compute.upload_mask(m));
            self.compute
                .blend(&resident.img, &out, opacity, mask.as_ref());
        }
        let filter = if smooth {
            wgpu::FilterMode::Linear
        } else {
            wgpu::FilterMode::Nearest
        };
        let same_size = self
            .shown
            .as_ref()
            .is_some_and(|s| (s.target.w, s.target.h) == (img.w, img.h));
        if !same_size {
            self.forget();
            let target = self.compute.target(img.w, img.h);
            let id = self.rs.renderer.write().register_native_texture(
                &self.rs.device,
                &target.view,
                filter,
            );
            self.shown = Some(Shown { target, id, filter });
        }
        let shown = self.shown.as_mut()?;
        self.compute.show(&out, &shown.target);
        if shown.filter != filter {
            shown.filter = filter;
            self.rs
                .renderer
                .write()
                .update_egui_texture_from_wgpu_texture(
                    &self.rs.device,
                    &shown.target.view,
                    filter,
                    shown.id,
                );
        }
        Some(shown.id)
    }

    /// What the card complained of, if it did.
    pub fn trouble(&self) -> Option<String> {
        self.compute.trouble()
    }

    /// Lets go of the texture and the copy of the picture.
    pub fn forget(&mut self) {
        if let Some(s) = self.shown.take() {
            self.rs.renderer.write().free_texture(&s.id);
        }
    }

    /// Lets go of the picture's copy (it changed, or its panel closed).
    pub fn release(&mut self) {
        self.resident = None;
    }
}

impl super::App {
    /// Makes the open panel's preview on the graphics card when it can:
    /// true when it did (or already has) and nothing more is to be done,
    /// false when the processor must make it.
    pub(super) fn gpu_preview_step(&mut self, key: &str) -> bool {
        // A card that has complained is not used again: the processor makes
        // the previews, and the person is told once.
        if let Some(why) = self.gpu.as_ref().and_then(|g| g.trouble()) {
            self.gpu = None;
            self.preview.native = None;
            self.preview.key.clear();
            self.message = Some(crate::i18n::tr_args(
                "The graphics card could not be used for previews ({why}); the processor makes them.",
                &[("why", &why)],
            ));
            return false;
        }
        if self.gpu.is_none() {
            return false;
        }
        let mix = self.panel.mix;
        let plain = mix.mode == crate::engine::blend::BlendMode::Normal;
        let picture = self.docs.get(self.active).and_then(|d| {
            (plain
                && d.stack.is_simple()
                && d.stack.deep_mode() == Some(false)
                && d.stack.profile.is_none())
            .then_some((d.id, d.version, d.zoom < 1.0))
        });
        // The preview on the card is already what these settings make.
        if let Some((doc, version, smooth)) = picture
            && self.preview.native.is_some()
            && self.preview.key == key
            && (self.preview.doc, self.preview.version) == (doc, version)
            && self.preview.linear == smooth
        {
            return true;
        }
        let job = match (&self.dialog, picture) {
            (Some(super::Dialog::Catalog(op, params)), Some(_)) => GpuPreview::job(op, params),
            _ => None,
        };
        let mask = self
            .selection()
            .map(|s| s.coverage(super::edge(self.tools.edge)));
        let job = job.filter(|j| mask.is_none() || !j.whole_picture_only());
        let made = match (&job, picture, self.gpu.as_mut(), self.docs.get(self.active)) {
            (Some(job), Some((doc, version, smooth)), Some(gpu), Some(d)) => gpu
                .make(
                    (doc, version),
                    &d.img,
                    job,
                    (mix.opacity as u32, mask.as_ref()),
                    smooth,
                )
                .map(|id| (id, doc, version, smooth)),
            _ => None,
        };
        match made {
            Some((id, doc, version, smooth)) => {
                self.preview.native = Some(id);
                self.preview.key = key.to_string();
                self.preview.doc = doc;
                self.preview.version = version;
                self.preview.linear = smooth;
                self.preview.img = None;
                self.preview.proxy_of = None;
                self.preview.computing = None;
                self.preview.failed.clear();
                true
            }
            None => {
                if self.preview.native.take().is_some() {
                    self.preview.key.clear();
                    if let Some(g) = self.gpu.as_mut() {
                        g.release();
                        g.forget();
                    }
                }
                false
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::core::{Image, LcgRand};
    use crate::engine::catalog::{self, Images, Kind};
    use serde_json::{Map, Value, json};

    fn params(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    /// The settings at their defaults, or at 70 % of their ranges.
    fn settings(op: &Operation, stressed: bool) -> Map<String, Value> {
        let mut m = Map::new();
        for p in op.params {
            let v = match &p.kind {
                Kind::Int { default, min, max } => Value::from(if stressed {
                    min + (max - min) * 7 / 10
                } else {
                    *default
                }),
                Kind::Float { default, min, max } => Value::from(if stressed {
                    min + (max - min) * 0.7
                } else {
                    *default
                }),
                Kind::Choice { default, .. } => Value::from(*default),
                Kind::Bool { default } => Value::from(*default),
                _ => continue,
            };
            m.insert(p.name.to_string(), v);
        }
        m
    }

    /// Only a Gaussian blur is made on the card, with its own radius.
    #[test]
    fn only_a_gaussian_blur_is_taken() {
        let blur = catalog::find("blur").unwrap();
        let sigma = blur_sigma(blur, &params(json!({"method": "gaussian", "radius": 7.5})));
        assert_eq!(sigma, Some(7.5));
        assert_eq!(
            blur_sigma(blur, &params(json!({"method": "box", "size": 3}))),
            None
        );
        let other = catalog::find("unsharp_mask").unwrap();
        assert_eq!(
            blur_sigma(other, &params(json!({"method": "gaussian", "radius": 2.0}))),
            None
        );
    }

    /// Every operation the card takes as a table of colors really changes
    /// each color alone: the same pixels in another order come out in that
    /// order, and a picture's result does not depend on what is beside it
    /// (so not on its neighbors, its place or its statistics), at default
    /// settings and at stressed ones.
    #[test]
    fn what_is_called_pointwise_is_pointwise() {
        let (w, h) = (40, 30);
        let mut rng = LcgRand::new(5);
        let mut a = Image::new(w, h, [0; 3]);
        for p in a.px.iter_mut() {
            *p = [0; 3].map(|_| rng.rand().rem_euclid(256) as u8);
        }
        let mut order: Vec<usize> = (0..w * h).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, rng.rand().rem_euclid(i as i32 + 1) as usize);
        }
        let mut shuffled = a.clone();
        for (i, &j) in order.iter().enumerate() {
            shuffled.px[i] = a.px[j];
        }
        // The picture beside a very different one.
        let mut wide = Image::new(w * 2, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                wide.px[y * w * 2 + x] = a.px[y * w + x];
                wide.px[y * w * 2 + w + x] = a.px[y * w + x].map(|v| 255 - v / 3);
            }
        }
        let mut checked = 0;
        for op in catalog::all().filter(|o| o.reach == catalog::Reach::Pixels) {
            for stressed in [false, true] {
                let mut p = settings(op, stressed);
                if op.name == "white_balance" {
                    p.insert("method".into(), "manual".into());
                }
                // Highlights and shadows are the part that is not pointwise.
                if op.name == "light" {
                    p.insert("highlights".into(), 0.into());
                    p.insert("shadows".into(), 0.into());
                }
                if !pointwise(op, &p) {
                    continue;
                }
                let run = |img: &Image| catalog::run(op, &p, img, None, &Images::new());
                let (Ok(ra), Ok(rs), Ok(rw)) = (run(&a), run(&shuffled), run(&wide)) else {
                    continue;
                };
                assert!(
                    (0..w * h).all(|i| rs.px[i] == ra.px[order[i]]),
                    "{} (stressed {stressed}) depends on neighbors or place",
                    op.name
                );
                assert!(
                    (0..h).all(|y| (0..w).all(|x| rw.px[y * w * 2 + x] == ra.px[y * w + x])),
                    "{} (stressed {stressed}) depends on the whole picture",
                    op.name
                );
                checked += 1;
            }
        }
        assert!(checked >= 30, "only {checked} checked");
    }

    /// Unsharp mask is taken with its own amount, radius and threshold, but
    /// not as a preset.
    #[test]
    fn unsharp_mask_is_taken_as_custom_only() {
        let op = catalog::find("unsharp_mask").unwrap();
        let custom =
            params(json!({"preset": "custom", "amount": 150, "radius": 1.5, "threshold": 4}));
        match GpuPreview::job(op, &custom) {
            Some(Job::Unsharp(gain, sigma, threshold)) => {
                assert_eq!((gain, sigma, threshold), (1.5, 1.5, 4));
            }
            _ => panic!("not taken"),
        }
        assert!(GpuPreview::job(op, &params(json!({"preset": "mild"}))).is_none());
    }

    /// Glow and halation are taken with their settings; only halation is
    /// tinted.
    #[test]
    fn glow_and_halation_are_taken() {
        for (name, tinted) in [("glow", false), ("halation", true)] {
            let op = catalog::find(name).unwrap();
            match GpuPreview::job(op, &settings(op, false)) {
                Some(Job::Glow(_, tint)) => assert_eq!(tint.is_some(), tinted, "{name}"),
                _ => panic!("{name} not taken"),
            }
        }
    }

    /// Deblur, Radial blur and Tilt-shift are taken with their settings,
    /// and only for a whole picture.
    #[test]
    fn deblur_radial_blur_and_tilt_shift_are_taken() {
        let op = catalog::find("deblur").unwrap();
        match GpuPreview::job(op, &params(json!({"kind": "gaussian", "size": 5}))) {
            Some(Job::Deblur(p)) => {
                assert_eq!(p.kind, crate::ops::sharpen_tools::Blur::Gaussian);
                assert_eq!((p.size, p.strength), (5, 40));
            }
            _ => panic!("deblur not taken"),
        }
        let op = catalog::find("radial_blur").unwrap();
        match GpuPreview::job(op, &params(json!({"method": "zoom", "amount": 70}))) {
            Some(Job::Radial(p)) => {
                assert_eq!(p.method, crate::ops::blur_gallery::Radial::Zoom);
                assert_eq!((p.amount, p.center_x), (70, 50));
            }
            _ => panic!("radial blur not taken"),
        }
        let op = catalog::find("tilt_shift").unwrap();
        let job = GpuPreview::job(op, &params(json!({"angle": 20, "pop": 0})));
        match &job {
            Some(Job::Tilt(p)) => assert_eq!((p.angle, p.pop, p.amount), (20, 0, 24)),
            _ => panic!("tilt-shift not taken"),
        }
        assert!(job.unwrap().whole_picture_only());
        let blur = catalog::find("blur").unwrap();
        let job = GpuPreview::job(blur, &params(json!({"method": "gaussian"}))).unwrap();
        assert!(!job.whole_picture_only());
    }

    /// Motion blur is taken with its angle and distance.
    #[test]
    fn motion_blur_is_taken() {
        let op = catalog::find("motion_blur").unwrap();
        match GpuPreview::job(op, &params(json!({"angle": -30, "distance": 42}))) {
            Some(Job::Motion(angle, distance)) => assert_eq!((angle, distance), (-30.0, 42)),
            _ => panic!("not taken"),
        }
    }

    /// The ones that are not pointwise are left to the processor.
    #[test]
    fn the_others_are_left_to_the_processor() {
        let find = |n: &str| catalog::find(n).unwrap();
        assert!(!pointwise(find("clarity"), &Map::new()));
        assert!(!pointwise(find("auto_enhance"), &Map::new()));
        assert!(!pointwise(find("vignette"), &Map::new()));
        assert!(!pointwise(
            find("white_balance"),
            &params(json!({"method": "auto"}))
        ));
        assert!(pointwise(
            find("white_balance"),
            &params(json!({"method": "manual"}))
        ));
        assert!(!pointwise(
            find("light"),
            &params(json!({"highlights": 40}))
        ));
        assert!(pointwise(
            find("light"),
            &params(json!({"exposure": 0.5, "contrast": 20}))
        ));
    }
}

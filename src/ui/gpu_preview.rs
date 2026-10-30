//! UX-319: the live preview of an operation computed on the graphics card
//! from a copy of the picture kept there, and drawn from a texture the card
//! writes, so a slider drag moves no pixels through the processor. Where
//! the card cannot compute, or the operation or the picture is one this
//! does not take, the processor makes the preview as before.

use crate::core::Image;
use crate::engine::catalog::Operation;
use crate::gpu::compute::{Compute, GpuImage, Target};
use eframe::egui;
use eframe::egui_wgpu::{RenderState, wgpu};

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

    /// The blur's standard deviation when the card does this operation
    /// with these settings.
    pub fn blur_sigma(
        op: &Operation,
        params: &serde_json::Map<String, serde_json::Value>,
    ) -> Option<f32> {
        (op.name == "blur" && params.get("method").and_then(|v| v.as_str()) == Some("gaussian"))
            .then(|| params.get("radius").and_then(|v| v.as_f64()).unwrap_or(2.0) as f32)
    }

    /// Blurs the picture of document `doc` (at `version`) by `sigma` and
    /// puts it in the texture; the texture's id, or `None` when the
    /// picture is too large for the card.
    pub fn blur(
        &mut self,
        (doc, version): (u64, u64),
        img: &Image,
        sigma: f32,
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
        let out = self.compute.gaussian_blur(&resident.img, sigma);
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
        use crate::engine::blend::Mix;
        let usable =
            self.gpu.is_some() && self.panel.mix == Mix::default() && self.selection().is_none();
        let sigma = match (&self.dialog, usable) {
            (Some(super::Dialog::Catalog(op, params)), true) => GpuPreview::blur_sigma(op, params),
            _ => None,
        };
        let simple = self
            .docs
            .get(self.active)
            .is_some_and(|d| d.stack.is_simple());
        let (Some(sigma), true, Some(d)) = (sigma, simple, self.docs.get(self.active)) else {
            if self.preview.native.take().is_some() {
                self.preview.key.clear();
                if let Some(g) = self.gpu.as_mut() {
                    g.release();
                    g.forget();
                }
            }
            return false;
        };
        let smooth = d.zoom < 1.0;
        if self.preview.native.is_some()
            && self.preview.key == key
            && (self.preview.doc, self.preview.version) == (d.id, d.version)
            && self.preview.linear == smooth
        {
            return true;
        }
        let Some(gpu) = self.gpu.as_mut() else {
            return false;
        };
        match gpu.blur((d.id, d.version), &d.img, sigma, smooth) {
            Some(id) => {
                self.preview.native = Some(id);
                self.preview.key = key.to_string();
                self.preview.doc = d.id;
                self.preview.version = d.version;
                self.preview.linear = smooth;
                self.preview.img = None;
                self.preview.proxy_of = None;
                self.preview.computing = None;
                self.preview.failed.clear();
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::catalog;
    use serde_json::json;

    fn params(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        v.as_object().unwrap().clone()
    }

    /// Only a Gaussian blur is made on the card, with its own radius.
    #[test]
    fn only_a_gaussian_blur_is_taken() {
        let blur = catalog::find("blur").unwrap();
        let sigma =
            GpuPreview::blur_sigma(blur, &params(json!({"method": "gaussian", "radius": 7.5})));
        assert_eq!(sigma, Some(7.5));
        assert_eq!(
            GpuPreview::blur_sigma(blur, &params(json!({"method": "box", "size": 3}))),
            None
        );
        let other = catalog::find("unsharp_mask").unwrap();
        assert_eq!(
            GpuPreview::blur_sigma(other, &params(json!({"method": "gaussian", "radius": 2.0}))),
            None
        );
    }
}

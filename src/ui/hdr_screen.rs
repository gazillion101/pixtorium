//! UX-324: a picture's light shown on an HDR screen. Where the window draws
//! into a half-float, extended-range surface (macOS EDR), the canvas shows
//! a half-float texture of the light, so what is brighter than white is
//! brighter on the screen; elsewhere the ordinary texture shows it at white.

use super::doc::Doc;
use eframe::egui;
use std::collections::HashMap;

/// When a picture's texture was made: its revision, HDR view, reduction,
/// filtering and size.
type Key = (u64, i8, usize, bool, usize, usize);

struct Entry {
    tex: eframe::egui_wgpu::wgpu::Texture,
    id: egui::TextureId,
    key: Key,
}

pub struct HdrScreen {
    rs: eframe::egui_wgpu::RenderState,
    docs: HashMap<u64, Entry>,
}

impl HdrScreen {
    /// The HDR canvas, when the window's surface holds light above white.
    pub fn new(rs: &eframe::egui_wgpu::RenderState) -> Option<Self> {
        (rs.target_format == eframe::egui_wgpu::wgpu::TextureFormat::Rgba16Float).then(|| {
            HdrScreen {
                rs: rs.clone(),
                docs: HashMap::new(),
            }
        })
    }

    /// The texture of `d`'s light for the canvas, or `None` for the
    /// ordinary one: no light, a view of something else, or the picture
    /// changing under the pointer (the light is redone when it stops).
    pub fn texture(&mut self, d: &Doc, max_side: usize, busy: bool) -> Option<egui::TextureId> {
        let mip = d.texture_mip(max_side);
        let near = d.zoom >= 1.0;
        let current = self.docs.get(&d.id).map(|e| e.key);
        let fresh = |k: &Key| k.0 == d.rev() && k.1 == d.view_ev && k.2 == mip && k.3 == near;
        if let Some(k) = current
            && fresh(&k)
        {
            return self.docs.get(&d.id).map(|e| e.id);
        }
        if busy {
            return None;
        }
        let (w, h, px) = d.hdr_pixels(mip, max_side)?;
        let key = (d.rev(), d.view_ev, mip, near, w, h);
        use eframe::egui_wgpu::wgpu;
        let filter = if near {
            wgpu::FilterMode::Nearest
        } else {
            wgpu::FilterMode::Linear
        };
        let size = wgpu::Extent3d {
            width: w as u32,
            height: h as u32,
            depth_or_array_layers: 1,
        };
        let same_size = current.is_some_and(|k| (k.4, k.5) == (w, h));
        if !same_size {
            self.forget(d.id);
            let tex = self.rs.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("hdr canvas"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            let id =
                self.rs
                    .renderer
                    .write()
                    .register_native_texture(&self.rs.device, &view, filter);
            self.docs.insert(d.id, Entry { tex, id, key });
        }
        let e = self.docs.get_mut(&d.id)?;
        self.rs.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &e.tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&px),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w as u32 * 8),
                rows_per_image: Some(h as u32),
            },
            size,
        );
        if same_size && e.key.3 != near {
            let view = e.tex.create_view(&Default::default());
            self.rs
                .renderer
                .write()
                .update_egui_texture_from_wgpu_texture(&self.rs.device, &view, filter, e.id);
        }
        e.key = key;
        Some(e.id)
    }

    fn forget(&mut self, doc: u64) {
        if let Some(e) = self.docs.remove(&doc) {
            self.rs.renderer.write().free_texture(&e.id);
            e.tex.destroy();
        }
    }

    /// Lets go of the textures of pictures no longer open.
    pub fn keep_only(&mut self, open: &[u64]) {
        let gone: Vec<u64> = self
            .docs
            .keys()
            .filter(|k| !open.contains(k))
            .copied()
            .collect();
        for k in gone {
            self.forget(k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::layers::Stack;
    use eframe::egui_wgpu::{self, wgpu};

    /// A device of its own and egui's renderer for a half-float surface, or
    /// `None` without a card.
    fn hdr_state() -> Option<egui_wgpu::RenderState> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).ok()?;
        let format = wgpu::TextureFormat::Rgba16Float;
        let renderer = egui_wgpu::Renderer::new(
            &device,
            format,
            egui_wgpu::RendererOptions {
                dithering: false,
                ..Default::default()
            },
        );
        Some(egui_wgpu::RenderState {
            adapter,
            available_adapters: Vec::new(),
            device,
            queue,
            target_format: format,
            renderer: std::sync::Arc::new(egui::mutex::RwLock::new(renderer)),
            surface_config: egui_wgpu::WgpuConfiguration::default().surface,
        })
    }

    /// UX-324: a picture whose light is 4 times white, drawn by egui into a
    /// half-float surface, is above 1 there (the sRGB curve's value for 4),
    /// and a texture is made only for a picture with light, kept while the
    /// picture is unchanged, and let go when it closes.
    #[test]
    fn light_reaches_a_half_float_surface() {
        let Some(rs) = hdr_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let mut hdr = HdrScreen::new(&rs).expect("a half-float surface");
        let px = vec![[half::f16::from_f32(4.0); 3]; 8 * 8];
        let (img, light) = crate::depth::Light::from_samples(8, 8, px);
        let mut st = Stack::new(img.clone());
        st.layers[0].light = Some(light);
        let d = Doc::from_stack(7, "a.jpg".into(), None, st);
        let id = hdr.texture(&d, 8192, false).expect("a texture");
        assert_eq!(hdr.texture(&d, 8192, true), Some(id), "unchanged: the same");
        let plain = Doc::from_stack(8, "b.png".into(), None, Stack::new(img));
        assert_eq!(hdr.texture(&plain, 8192, false), None);

        // egui draws the texture over the whole target.
        let (w, h) = (16u32, 16u32);
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w as f32, h as f32),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            ui.painter().image(
                id,
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32)),
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        });
        let prims = ctx.tessellate(out.shapes, 1.0);
        let target = rs.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: 1.0,
        };
        let mut enc = rs.device.create_command_encoder(&Default::default());
        {
            let mut r = rs.renderer.write();
            for (tid, delta) in &out.textures_delta.set {
                r.update_texture(&rs.device, &rs.queue, *tid, delta);
            }
            r.update_buffers(&rs.device, &rs.queue, &mut enc, &prims, &screen);
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            r.render(&mut pass, &prims, &screen);
        }
        let row = 256u32;
        let read = rs.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        rs.queue.submit([enc.finish()]);
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range();
        let at = (8 * row + 8 * 8) as usize;
        let red: half::f16 = bytemuck::pod_read_unaligned(&data[at..at + 2]);
        let want = crate::depth::encode(4.0);
        assert!(
            (red.to_f32() - want).abs() < 0.02,
            "{} vs {want}",
            red.to_f32()
        );
        drop(data);

        hdr.keep_only(&[]);
        assert!(hdr.docs.is_empty());
    }
}

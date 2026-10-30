//! The graphics device the editor asks for (W-21): never more than the GPU
//! has, so a tablet whose textures stop at 4096 px still starts.

use eframe::egui_wgpu::wgpu;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
pub mod compute;

/// Textures this large where the GPU allows it (egui's own choice, for
/// 4K+ screens).
const WANTED_TEXTURE: u32 = 8192;

/// Buffers this large (1 GiB) where the GPU allows it.
const WANTED_BUFFER: u64 = 1 << 30;

/// The limits to request: the backend's base limits with the adapter's
/// texture sizes, 2D capped at 8192. When even the base asks for more than
/// the adapter has, the adapter's own limits (capped the same way).
pub fn limits(base: wgpu::Limits, adapter: &wgpu::Limits) -> wgpu::Limits {
    let cap = |l: wgpu::Limits| wgpu::Limits {
        max_texture_dimension_2d: WANTED_TEXTURE.min(adapter.max_texture_dimension_2d),
        // Room for a large picture's planes in one buffer (UX-319), where
        // the card has it.
        max_storage_buffer_binding_size: l
            .max_storage_buffer_binding_size
            .max(WANTED_BUFFER.min(adapter.max_storage_buffer_binding_size)),
        max_buffer_size: l
            .max_buffer_size
            .max(WANTED_BUFFER.min(adapter.max_buffer_size)),
        ..l
    };
    let wanted = cap(base
        .using_resolution(adapter.clone())
        .using_alignment(adapter.clone()));
    if wanted.check_limits(adapter) {
        wanted
    } else {
        cap(adapter.clone())
    }
}

/// egui-wgpu's device descriptor with [`limits`] in place of its fixed
/// 8192.
pub fn device_descriptor()
-> Arc<dyn Fn(&wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> + Send + Sync> {
    Arc::new(|adapter| {
        let base = if adapter.get_info().backend == wgpu::Backend::Gl {
            wgpu::Limits::downlevel_webgl2_defaults()
        } else {
            wgpu::Limits::default()
        };
        wgpu::DeviceDescriptor {
            label: Some("egui wgpu device"),
            required_limits: limits(base, &adapter.limits()),
            ..Default::default()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_4096_gpu_gets_4096_textures() {
        let adapter = wgpu::Limits {
            max_texture_dimension_2d: 4096,
            ..wgpu::Limits::downlevel_webgl2_defaults()
        };
        let l = limits(wgpu::Limits::downlevel_webgl2_defaults(), &adapter);
        assert_eq!(l.max_texture_dimension_2d, 4096);
        assert!(l.check_limits(&adapter), "asks for more than the GPU has");
    }

    #[test]
    fn a_large_gpu_gets_8192_not_more() {
        let adapter = wgpu::Limits {
            max_texture_dimension_2d: 16384,
            ..wgpu::Limits::default()
        };
        let l = limits(wgpu::Limits::default(), &adapter);
        assert_eq!(l.max_texture_dimension_2d, 8192);
        assert!(l.check_limits(&adapter));
    }

    #[test]
    fn every_limit_fits_a_weak_webgl_device() {
        let adapter = wgpu::Limits {
            max_texture_dimension_2d: 2048,
            max_texture_dimension_1d: 2048,
            ..wgpu::Limits::downlevel_webgl2_defaults()
        };
        let l = limits(wgpu::Limits::default(), &adapter);
        assert!(l.check_limits(&adapter));
    }
}

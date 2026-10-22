//! The application icon, as a texture for the interface (the About box)
//! and as the window icon.

use std::collections::HashMap;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

pub struct Assets {
    tex: HashMap<&'static str, TextureHandle>,
}

impl Assets {
    pub fn load(ctx: &egui::Context) -> Self {
        let mut tex = HashMap::new();
        let icon = Self::window_icon();
        let ci = ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        tex.insert(
            "app_icon",
            ctx.load_texture("app_icon", ci, TextureOptions::LINEAR),
        );
        Assets { tex }
    }

    pub fn get(&self, name: &str) -> &TextureHandle {
        &self.tex[name]
    }

    /// The application icon (assets/appicon, made by make_icon.py: a
    /// color sphere after a color-wheel monitor).
    pub fn window_icon() -> egui::IconData {
        let bytes: &[u8] = include_bytes!("../../assets/appicon/icon_256.png");
        let img = image::load_from_memory(bytes).unwrap().to_rgba8();
        egui::IconData {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        }
    }
}

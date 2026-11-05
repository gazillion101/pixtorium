//! Image operations. Each function takes the source
//! image and the region of interest and returns a full-size image whose
//! pixels inside the ROI are processed; the caller commits it through the
//! selection mask (`core::blend_through_mask`).

pub mod blur_gallery;
pub mod chalk;
pub mod chromatic;
pub mod control_points;
pub mod depth_blur;
pub mod develop;
pub mod effects;
pub mod engraving;
pub mod fill;
pub mod filters;
pub mod flat_color;
pub mod frame_materials;
pub mod frames;
pub mod frost;
pub mod fusion;
pub mod fx;
pub mod graduated;
pub mod hose;
pub mod light_effects;
pub mod nature;
pub mod oil_paint;
pub mod painting;
pub mod panorama;
pub mod path_blur;
pub mod pencil;
pub mod print_effects;
pub mod rain;
pub mod relight;
pub mod retro_effects;
pub mod rippled_glass;
pub mod ripples;
pub mod seam_carving;
pub mod shapes;
pub mod sharpen_tools;
pub mod sky_replace;
pub mod stroke_paint;
pub mod transform;
pub mod triangulate;
pub mod tune;
pub mod vectorize;
pub mod vitrage;
pub mod watercolor;

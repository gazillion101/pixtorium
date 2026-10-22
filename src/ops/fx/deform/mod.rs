//! The "Transformation" family: deformations, flip and rotate.
//!
//! Every effect is `fn(src, roi, params) -> Image`: a full-size copy of `src`
//! whose pixels inside `roi` are processed.

pub mod common;
pub mod custom;
pub mod distort;
pub mod flip;
pub mod pure;
pub mod random;
pub mod rotate;
pub mod rubber;
pub mod warp;

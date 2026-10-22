//! The "texture_fill" family: Texture, Fill area, the shared random
//! fields, Multi Layer, Stitch, and Split / Combine.
//!
//! Effects that use random numbers take a `seed`: the state of the
//! C runtime style `rand()` (MSVC LCG, `crate::core::LcgRand`) when the
//! effect starts.

pub mod bmp;
pub mod channels;
pub mod craquelure;
pub mod fill;
pub mod glass;
pub mod layer;
pub mod mosaic_tiles;
pub mod stitch;
pub mod strand;
pub mod texture;
mod util;

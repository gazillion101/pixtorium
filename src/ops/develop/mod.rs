//! Modern photo adjustments ("develop"), written for Pixtorium from the
//! published methods (see the open-source survey): a float, linear-light
//! working space, OKLab for color, the guided filter for local tone.

pub mod auto;
pub mod channels;
pub mod chroma;
pub mod color;
pub mod dehaze;
pub mod detail;
pub mod face;
pub mod film;
pub mod geometry;
pub mod grade;
pub mod guided;
pub mod hdr;
pub mod lens;
pub mod luts;
pub mod matching;
pub mod retouch;
pub mod sky;
pub mod suggest;
pub mod tone;

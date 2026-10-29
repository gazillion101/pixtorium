//! "Enhancement" filters.
//!
//! | Menu name (Enhancement →) | Rust fn                |
//! |---------------------------|------------------------|
//! | Harmonic smoothing        | [`harmonic_smoothing`] |
//! | True Despeckle            | [`true_despeckle`]     |
//! | Unsharp Mask              | [`unsharp_mask`]       |
//! | Local Decontrast          | [`local_decontrast`]   |
//! | Local Contrast            | [`local_contrast`]     |
//! | Custom filter             | [`custom_filter`]      |
//!
//! See `specs/enhance_a.md` for the algorithms.

mod common;
mod custom;
mod local;
mod smooth;

pub use common::MAX_CELL;
pub use custom::{
    CustomFilterParams, CustomFilterPreset, FIL_MAGIC, custom_filter, parse_fil, write_fil,
};
pub use local::{LocalContrastParams, LocalDecontrastParams, local_contrast, local_decontrast};
pub use smooth::{
    DESPECKLE_MAX_CELL, HarmonicSmoothingParams, TrueDespeckleParams, UnsharpMaskParams,
    harmonic_smoothing, true_despeckle, unsharp_gaussian, unsharp_mask,
};

#[cfg(test)]
#[path = "integration_test.rs"]
mod integration_test;

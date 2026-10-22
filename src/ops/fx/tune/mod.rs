//! The "tune" family of tone and color tools:
//!
//! * [`sttune`]   — TV control, RGB control, Equalize, Expand, Calibrate.
//! * [`colorize`] — Colorize.
//! * [`calc`]     — image Calculator.
//! * [`smart_tune`] — SmartTune: ten one-step corrections.
//! * [`linear`]   — neighborhood filters and effects.

pub mod calc;
pub mod colorize;
pub mod linear;
pub mod smart_tune;
pub mod sttune;

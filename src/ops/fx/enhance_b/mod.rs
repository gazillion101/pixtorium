//! Enhancement and effect filters. See `specs/enhance_b.md`.
//!
//! | Menu | Function |
//! |------|----------|
//! | Enhancement → Sharpsmooth   | [`sharpsmooth::sharpsmooth`] |
//! | Enhancement → Sigma Filter  | [`sigma_filter::sigma_filter`] |
//! | Enhancement → Smartsharp    | [`smartsharp::smartsharp`] |
//! | Enhancement → Demoire       | [`demoire::demoire`] |
//! | Enhancement → Shadows up    | [`shadows_up::shadows_up`] |
//! | Enhancement → De-interlace  | [`deinterlace::deinterlace`] |
//! | Enhancement → Remove reel scratches | [`reel_scratches::reel_scratches`] |
//! | Enhancement → Skin makeup   | [`skin_makeup::skin_makeup`] |
//! | Effects → Focus             | [`focus::focus`] |
//! | Effects → Soft focus        | [`soft_focus::soft_focus`] |
//! | Effects → Wind Out          | [`wind_out::wind_out`] |
//! | Effects → Strokes           | [`strokes::strokes`] |
//! | Effects → Engrave           | [`engrave::engrave`] |
//! | Effects → Note Paper        | [`note_paper::note_paper`] |

pub mod common;

pub mod deinterlace;
pub mod demoire;
pub mod dust;
pub mod engrave;
pub mod focus;
pub mod note_paper;
pub mod reel_scratches;
pub mod scratches;
pub mod shadows_up;
pub mod sharpsmooth;
pub mod sigma_common;
pub mod sigma_filter;
pub mod skin_makeup;
pub mod smartsharp;
pub mod soft_focus;
pub mod strokes;
pub mod teeth_eyes;
pub mod wind_out;

#[cfg(test)]
#[path = "extremes_test.rs"]
mod extremes_test;

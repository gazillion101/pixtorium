//! The "painterly" effects family. See `specs/painterly.md`.
//!
//! | Menu (Effects)    | Rust                                   |
//! |-------------------|----------------------------------------|
//! | Graphic pen       | [`graphic_pen::graphic_pen`]           |
//! | Automatic brush   | [`auto_brush::automatic_brush`]        |
//! | Oil paint         | [`auto_brush::oil_paint`]              |
//! | Manual painting   | [`manual::manual_painting`] / [`manual::ManualPainter`] |
//! | Advanced Painter  | [`manual::advanced_painter`] / [`manual::AdvancedPainter`] |
//! | Relief            | [`relief::relief`]                     |
//! | ColorRelief       | [`relief::color_relief`]               |
//! | Page Curl         | [`page_curl::page_curl`]               |
//! | Hot wax           | [`hot_wax::hot_wax`]                   |
//! | Buttonize         | [`buttonize::buttonize`]               |

pub mod auto_brush;
pub mod brush;
mod brush_bitmaps;
pub mod buttonize;
pub mod cutout;
pub mod graphic_pen;
pub mod hot_wax;
pub mod manual;
pub mod page_curl;
pub mod relief;

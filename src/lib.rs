//! Pixtorium — an approachable, AI-native image editor.
// The tool schemas in mcp.rs are large json! literals.
#![recursion_limit = "256"]

#[cfg(not(target_arch = "wasm32"))]
pub mod ai;
pub mod arabic;
pub mod assistant;
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;
#[cfg(not(target_arch = "wasm32"))]
pub mod connect;
pub mod core;
pub mod depth;
#[cfg(not(target_arch = "wasm32"))]
pub mod disk;
pub mod engine;
pub mod fonts;
pub mod formats;
pub mod gpu;
pub mod hardware;
pub mod help;
pub mod i18n;
pub mod mcp;
pub mod mem;
pub mod ops;
pub mod recovery;
pub mod resources;
pub mod selection;
pub mod storage;
pub mod text;
pub mod ui;
pub mod watermark;
pub mod web_start;

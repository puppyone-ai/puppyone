//! Themes for every PuppyOne platform: one token table, JSON theme files,
//! and their resolution into the colours the desktop (GPUI), web content
//! and the phone apps paint with. No GPUI here.
//!
//! ```text
//! theme file (JSON) ─ file ─▶ Family ─ registry + resolve + derive ─▶ Style
//!                                                     │
//!                         export: --po-* for web content, JSON Schema
//! ```
pub mod themes;

pub use themes::{color, derive, export, file, registry, resolve, tokens};
pub use themes::{
    color::Color,
    file::{Appearance, Diagnostic, Family, Problem},
    registry::{NEUTRAL, Registry},
    tokens::{STYLE_KEYS, Style},
};

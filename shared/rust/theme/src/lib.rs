//! Themes for every PuppyOne platform. Rust authors share typed fields
//! and resolve them into the colours the desktop (GPUI), web content
//! and the phone apps paint with. No GPUI here.
//!
//! ```text
//! Rust overrides ──────────▶ Family ─ registry + resolve ─▶ Resolved
//!                                                             style    (derive: colour rules)
//!                                                             markdown (section rules, text scale)
//!                                                             table
//!                         export: --po-* for web content
//! ```
pub mod themes;
pub mod visuals;
pub use themes::author::Overrides;

pub use themes::{
    color, derive, export, file, markdown, registry, resolve, section, table, tokens, value,
};
pub use themes::{
    color::Color,
    file::{Appearance, Diagnostic, Family, Problem},
    markdown::Markdown,
    registry::{NEUTRAL, Registry},
    resolve::Resolved,
    table::Table,
    tokens::{STYLE_KEYS, Style},
    value::{Edges, Kind, Length, Scale, Value},
};

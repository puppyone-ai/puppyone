//! Code-language, syntax roles (`--po-md-syntax-*`), passive decorations,
//! indent guides, folding, editing behaviours, and the unified [`CodeExtension`]
//! on [`crate::file_bench::engines::view::EditorView`] (`CE-01`–`CE-12`).
pub mod comments;
pub mod decorate;
pub mod editing;
pub mod extension;
pub mod folding;
pub mod highlight;
pub mod language;
pub mod lexical;
pub mod viewer;

pub use viewer::*;

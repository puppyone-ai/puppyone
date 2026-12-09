//! Editor interaction handlers (`engines/view/interaction/`):
//! - `commands.rs`: cursor motion, deletion, and selection commands
//! - `composition.rs`: IME marked-text composition state machine
//! - `find.rs`: find-match highlighting adapter
//! - `lines.rs`: line-wise commands (move, copy, delete, indent, select
//!   lines; matching bracket)
//! - `input.rs`: platform `NSTextInputClient` UTF-16 input bridge
//! - `pointer.rs`: click, double-click, drag selection, and link-press gestures
pub mod commands;
pub(in crate::file_bench::engines::view) mod composition;
pub mod find;
pub(in crate::file_bench::engines::view) mod input;
pub mod lines;
pub(in crate::file_bench::engines::view) mod pointer;

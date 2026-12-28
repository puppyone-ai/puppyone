//! Editor interaction handlers (`engines/view/interaction/`):
//! - `commands.rs`: cursor motion, deletion, and selection commands
//! - `composition.rs`: IME marked-text composition state machine
//! - `find.rs`: find-match highlighting adapter
//! - `input.rs`: platform `NSTextInputClient` UTF-16 input bridge
//! - `pointer.rs`: click, double-click, drag selection, and link-press gestures
//! - `selection_scroll.rs`: pointer capture and viewport tracking during selection
pub mod commands;
pub(in crate::file_bench::engines::view) mod composition;
pub mod find;
pub(in crate::file_bench::engines::view) mod input;
pub(in crate::file_bench::engines::view) mod pointer;
mod selection_scroll;

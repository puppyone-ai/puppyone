//! Shared low-level FileBench engines (`engines/`):
//! - `text/`: pure UTF-8 rope kernel, changes, anchors, transactions, history (zero `gpui`)
//! - `view/`: generic GPUI text canvas, synchronous `BlockLayout::{Fixed, Auto}` host, IME
//! - `table/`: shared editable-table layout and interaction primitive (used by CSV & Markdown)
//!
//! Engines must never import `viewers/` or outer FileBench host modules (`workbench`, `host`,
//! `registry`, `document_session`).
pub mod table;
pub mod text;
pub mod view;

//! FileBench (`file_bench/`): the multi-format file workbench (symmetric with `agent_bench`).
//!
//! - Outer host (`workbench/`, `host/`, `registry/`, `document_session/`, `navigation/`):
//!   pane layout, retained document lifecycle, format routing, autosave, and cross-file links.
//! - Format viewers (`viewers/`): one self-contained directory per file format (`markdown`,
//!   `code`, `csv`, `html`, `media`, `image`, `pdf`, `office`, `database`, `whiteboard`,
//!   `app_preview`, `structured`).
//! - Shared engines (`engines/`): low-level reusable kernels (`text`, `view`, `table`).
pub mod actions;
pub mod document_session;
pub mod engines;
pub mod frame;
pub mod host;
pub mod navigation;
pub mod question;
pub mod registry;
pub mod tokens;
pub mod viewers;
pub mod workbench;

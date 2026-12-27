//! FileBench (`po-file-bench`): multi-format file workbench, format viewers
//! (Markdown, code, CSV, HTML, media, image, PDF, Office, database, whiteboard),
//! shared text/view/table engines, document sessions, and web content host.
// Kit is the single public UI dependency, GPUI macros included.
extern crate gpui_kit as gpui;
#[cfg(all(test, target_os = "macos", feature = "perf-bench"))]
mod bench;
pub mod documents;
pub mod file_bench;
pub mod render_service;
pub mod web_host;

// The modules below this crate, under the names the sources use.
pub(crate) use po_contracts::{formats, model, wake};
pub(crate) use po_platform::{localization, platform};
pub(crate) use po_ui::{assets, theme, typography, ui};
pub(crate) use po_client::application::workspace;

//! Native CSV / TSV editor (product `editor/viewers/csv`): the structured
//! model owns the document while live; source mode edits the raw text.
mod cell;
pub mod diff;
pub mod document;
pub mod layout;
pub mod model;
pub mod operations;
#[cfg(all(test, target_os = "macos", feature = "perf-bench"))]
#[path = "../../../../../../tests/performance/editor/bench/po_file_bench/viewers/csv/bench.rs"]
mod perf_bench_tests;
pub mod preferences;
pub mod rows;
pub mod theme;
mod view;
pub mod viewer;

pub use view::{CsvEditor, CsvEvent, bind_keys};
pub use viewer::{CsvSurface, open};

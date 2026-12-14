//! The editor workbench (product `src/features/editor-workbench` and
//! shared-ui `editor/workbench`, `editor/find`): open references, placement,
//! retained Working Copy owners, metadata, pane chrome and find. Local host
//! integration is implemented; this is not the completed Cloud/TS migration.
pub mod catalog;
pub mod find;
#[cfg(test)]
#[path = "../../../../../tests/regression/editor/integration/po_file_bench/workbench/tests.rs"]
mod integration_tests;
pub mod layout;
pub mod pane;
pub mod pane_preview;
pub mod resource_operations;
pub mod retention;
pub mod runtime;
pub mod view_state;

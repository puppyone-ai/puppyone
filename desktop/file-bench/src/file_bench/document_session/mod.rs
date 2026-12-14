//! Counterpart of shared-ui/editor/document-session; no GPUI or filesystem.
pub mod document_editing_session;
pub mod models;
pub mod types;

#[cfg(test)]
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../tests/regression/editor/unit/po_file_bench/document_session/acceptance_tests.rs"]
    mod acceptance_tests;
    #[path = "../../../../../tests/regression/editor/unit/po_file_bench/document_session/tests.rs"]
    mod tests;
}

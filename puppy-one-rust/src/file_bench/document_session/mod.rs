//! Counterpart of shared-ui/editor/document-session; no GPUI or filesystem.
pub mod document_editing_session;
pub mod models;
pub mod types;

#[cfg(test)]
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    mod acceptance_tests;
    mod tests;
}

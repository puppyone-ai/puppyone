use super::*;
use crate::file_bench::registry::{EditorDocument, resolve};

#[test]
fn admission_respects_manifest_budgets_read_only_text_window_and_placeholder_source_none() {
    // Source::None placeholder has maxSourceBytes == 0 and must never be flagged Oversized.
    let zip = resolve(&EditorDocument::local("archive.zip"));
    assert_eq!(
        decide(&zip, 10 * 1024 * 1024 * 1024, None, true),
        Admission::Admit
    );

    // Code/text within 16 MiB admits normally; 24 MiB enters ReadOnlyText; 80 MiB is Oversized.
    let rs = resolve(&EditorDocument::local("src/big.rs"));
    let edit_budget = 16 * 1024 * 1024;
    assert_eq!(decide(&rs, edit_budget, None, true), Admission::Admit);
    assert_eq!(
        decide(&rs, 24 * 1024 * 1024, None, true),
        Admission::ReadOnlyText {
            size_bytes: 24 * 1024 * 1024,
            edit_limit_bytes: edit_budget,
        }
    );
    assert_eq!(
        decide(&rs, 80 * 1024 * 1024, None, true),
        Admission::Oversized {
            size_bytes: 80 * 1024 * 1024,
            limit_bytes: READ_ONLY_TEXT_MAX_BYTES,
        }
    );

    // Structured JSON exceeds 8 MiB -> Oversized (does not use raw text read-only mode).
    let json = resolve(&EditorDocument::local("data.json"));
    assert_eq!(
        decide(&json, 12 * 1024 * 1024, None, true),
        Admission::Oversized {
            size_bytes: 12 * 1024 * 1024,
            limit_bytes: 8 * 1024 * 1024,
        }
    );
}

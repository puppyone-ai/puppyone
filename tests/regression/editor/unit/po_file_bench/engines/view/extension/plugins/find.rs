use super::*;
use crate::file_bench::engines::text::{
    change::ChangeSet,
    state::{EditorState, Transaction, UserEvent},
};

#[test]
fn incremental_find_rescans_only_touched_lines_and_matches_full_scan() {
    let initial = (0..1_000)
        .map(|i| format!("Section {i}: alpha needle beta"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut state = EditorState::new(&initial);
    let mut marks = FindMarks::default();
    marks.set_query(&state.doc, "needle", 0);
    assert_eq!(marks.matches.len(), 1_000);
    assert!(!state.doc.has_materialized_flat());

    // Edit line 500: add a second "NEEDLE" on that line.
    let r500 = state.doc.line_range(500);
    let applied = state
        .apply(Transaction::edit(
            ChangeSet::replace(r500.end..r500.end, " extra NEEDLE!"),
            None,
            UserEvent::Input,
        ))
        .unwrap();
    marks.apply_changes(&applied, &state.doc);

    assert!(
        marks.last_rescan_bytes < 128,
        "rescanned {} bytes instead of only line 500",
        marks.last_rescan_bytes
    );
    assert!(!state.doc.has_materialized_flat());
    assert_eq!(marks.matches.len(), 1_001);
    assert_eq!(marks.matches, find_all(state.doc.as_str(), "needle"));
}

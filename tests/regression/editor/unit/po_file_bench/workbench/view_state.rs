use super::*;

#[test]
fn clamps_selection_and_folds_when_document_shrinks_or_has_multibyte_utf8() {
    let state = SurfaceViewState {
        selection: Some((2, 999)),
        scroll_y: f32::NAN,
        scroll_x: -15.0,
        mode: Some("source".into()),
        zoom: Some(1.5),
        folds: vec![(0, true), (2, true), (10, false)],
    };
    let text = "你a\n好b";
    // Byte 2 is inside 3-byte '你' (0..3), so it clamps down to boundary 0; 999 clamps to text.len().
    assert_eq!(state.clamped_selection(text), Some((0, text.len())));
    assert_eq!(state.clamped_folds(2), vec![(0, true)]);
    assert_eq!(state.clamped_scroll(Some(100.0), Some(200.0)), (0.0, 0.0));
}

#[test]
fn view_state_store_evicts_lru_at_entry_and_byte_bounds() {
    let mut store = ViewStateStore::new();
    for idx in 0..140 {
        store.insert(
            format!("local:///doc-{idx}.md"),
            SurfaceViewState {
                selection: Some((idx, idx + 1)),
                scroll_y: idx as f32,
                ..Default::default()
            },
        );
    }
    assert_eq!(store.len(), MAX_VIEW_STATE_ENTRIES);
    assert!(store.total_bytes() <= MAX_VIEW_STATE_BYTES);
    assert!(store.get("local:///doc-0.md").is_none());
    assert!(store.get("local:///doc-139.md").is_some());

    // Byte cap enforcement with smaller custom limit.
    let mut small = ViewStateStore::with_limits(128, 512);
    for idx in 0..20 {
        small.insert(
            format!("local:///file-{idx}.rs"),
            SurfaceViewState {
                selection: Some((10, 20)),
                scroll_y: 42.0,
                folds: vec![(1, true), (4, true), (8, false)],
                ..Default::default()
            },
        );
    }
    assert!(small.total_bytes() <= 512);
    assert!(small.get("local:///file-19.rs").is_some());
    assert!(small.get("local:///file-0.rs").is_none());
}

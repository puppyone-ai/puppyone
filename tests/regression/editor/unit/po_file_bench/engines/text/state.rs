use super::*;

#[derive(Debug, PartialEq, Eq)]
struct FoldEffect {
    line: usize,
    folded: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct OriginMeta(&'static str);

#[test]
fn hierarchical_annotations_and_typed_effects_round_trip_without_materialising_flat() {
    let initial = "line one 中文 😀\n".repeat(120); // > 2 KB multi-leaf rope
    let mut state = EditorState::new(&initial);
    assert!(!state.doc.has_materialized_flat());

    let t0 = Instant::now();
    let tr = Transaction::edit(
        ChangeSet::replace(0..4, "LINE"),
        Some(Selection::cursor(4)),
        UserEvent::Delete,
    )
    .with_annotation(Annotation::DELETE_BACKWARD)
    .with_annotation(t0)
    .with_annotation(Annotation::value(OriginMeta("keymap")))
    .with_effect(FoldEffect {
        line: 3,
        folded: true,
    })
    .with_effect(42u64);

    assert!(tr.is_annotation("delete"));
    assert!(tr.is_annotation("delete.backward"));
    assert!(!tr.is_annotation("delete.forward"));
    assert!(!tr.is_annotation("del"));
    assert_eq!(tr.timestamp(), Some(t0));
    assert_eq!(tr.annotation::<OriginMeta>(), Some(&OriginMeta("keymap")));

    let applied = state.apply(tr).expect("document modified");
    assert!(!state.doc.has_materialized_flat());
    assert!(!applied.before_doc.has_materialized_flat());
    assert!(applied.is_annotation("delete"));
    assert!(applied.is_annotation("delete.backward"));
    assert_eq!(applied.timestamp(), Some(t0));
    assert_eq!(
        applied.annotation::<OriginMeta>(),
        Some(&OriginMeta("keymap"))
    );

    let folds: Vec<&FoldEffect> = applied.effects::<FoldEffect>().collect();
    assert_eq!(
        folds,
        vec![&FoldEffect {
            line: 3,
            folded: true
        }]
    );
    let nums: Vec<u64> = applied.effects::<u64>().copied().collect();
    assert_eq!(nums, vec![42]);

    // Applying `applied.inverse` restores exact original document.
    let mut restored = state.doc.clone();
    applied.inverse.apply(&mut restored);
    assert_eq!(restored, applied.before_doc);
    assert!(!restored.has_materialized_flat());
}

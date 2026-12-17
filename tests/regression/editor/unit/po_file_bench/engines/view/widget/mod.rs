use super::{BlockId, BlockIdRegistry, WidgetState, WidgetStateStore};
use crate::file_bench::engines::text::{buffer::Buffer, change::ChangeSet};
use std::collections::HashSet;

#[test]
fn a_widget_is_block_selected_only_when_the_selection_covers_it() {
    let source = 10..20;
    assert!(WidgetState::of(&source, 5, 25, true, false).selected);
    assert!(WidgetState::of(&source, 10, 20, true, false).selected);
    assert!(!WidgetState::of(&source, 12, 25, true, false).selected);
    // A caret inside (or at an edge) is focus-within only when focused.
    let caret = WidgetState::of(&source, 15, 15, false, false);
    assert!(caret.caret_inside && !caret.selected && !caret.focus_within());
    assert!(WidgetState::of(&source, 20, 20, true, false).focus_within());
    assert!(!WidgetState::of(&source, 30, 30, true, false).caret_inside);
}

#[test]
fn block_id_preserves_identity_and_widget_state_across_edits_and_evicts_on_unmount() {
    let mut doc = Buffer::new("intro\n```rust\nfn main() {}\n```\n");
    let mut registry = BlockIdRegistry::default();
    let fence_start = 6;
    let id_before = registry.resolve_or_insert(fence_start, "code_block", 0);

    let mut store = WidgetStateStore::default();
    *store.get_or_default::<usize>(id_before) = 42;

    // Edit above the fenced block shifts its byte offset by +10 bytes.
    let cs = ChangeSet::replace(0..5, "longer heading!");
    cs.apply(&mut doc);
    registry.map(&cs, 1);

    let id_after = registry.resolve_or_insert(fence_start + 10, "code_block", 1);
    assert_eq!(id_before, id_after);
    assert_eq!(id_before.raw(), id_after.raw());
    assert_eq!(id_after.resolve(&doc), fence_start + 10);
    assert_eq!(store.get::<usize>(id_after), Some(&42));

    // Unmounting the block evicts its transient state from the store.
    let empty_live: HashSet<BlockId> = HashSet::new();
    registry.retain_live(&empty_live);
    store.retain_live(&empty_live);
    assert!(store.is_empty());
}

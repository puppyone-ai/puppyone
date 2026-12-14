use super::*;
use crate::file_bench::engines::text::change::Assoc;
use core::prelude::v1::test;
use std::cell::Cell;

const TABLE: &str = "markdown-table";

fn mapping<'a>(
    continuities: Vec<super::super::continuity::Continuity>,
    map_pos: &'a dyn Fn(usize, Assoc) -> usize,
    touches: &'a dyn Fn(&Range<usize>) -> bool,
) -> Mapping<'a> {
    Mapping {
        continuities,
        map_pos,
        touches,
        inside: &|_| false,
    }
}

/// `markdownInlineViewportSession.test.ts` #0.
#[test]
fn keeps_one_semantic_anchor_across_an_explicitly_continuous_replacement() {
    let mut store = Store::default();
    let first = store.acquire(TABLE, 10..30, 1);
    let anchored = Position::Anchored {
        item: 2,
        within: 7.,
        fallback: 247.,
    };
    store.capture(first.id, first.mount, anchored);
    store.map(&mapping(
        vec![super::super::continuity::Continuity {
            feature: TABLE,
            old: 10..30,
            new: 10..36,
            change: SequenceChange::Insert { index: 1, count: 1 },
        }],
        &|p, _| p,
        &|_| true,
    ));
    store.detach(first.id, first.mount);
    let replacement = store.acquire(TABLE, 10..36, 2);
    assert_eq!(replacement.id, first.id);
    assert_eq!(
        replacement.position,
        Position::Anchored {
            item: 3,
            within: 7.,
            fallback: 247.,
        }
    );
    assert_eq!(replacement.lifecycle, Lifecycle::Mounted);
    // The replaced widget's late disposal cannot detach the newer mount.
    store.detach(first.id, first.mount);
    assert_eq!(
        store.get(replacement.id).unwrap().lifecycle,
        Lifecycle::Mounted
    );
}

/// #1.
#[test]
fn maps_unrelated_edits_but_ends_on_a_touching_replacement_without_continuity() {
    let mut store = Store::default();
    let session = store.acquire(TABLE, 20..40, 1);
    store.map(&mapping(vec![], &|p, _| p + 5, &|_| false));
    assert_eq!(store.get(session.id).unwrap().range, 25..45);
    store.map(&mapping(vec![], &|p, _| p, &|_| true));
    assert_eq!(store.get(session.id), None);
    let recreated = store.acquire(TABLE, 25..45, 9);
    assert_ne!(recreated.id, session.id);
    assert_eq!(recreated.position, Position::Start);
}

/// #2.
#[test]
fn detached_sessions_expire_and_keep_a_bounded_least_recently_used_set() {
    let clock = Rc::new(Cell::new(0u64));
    let now = clock.clone();
    let mut store = Store::with(100, 2, Rc::new(move || now.get()));
    let mut detached = |index: usize| {
        clock.set(clock.get() + 1);
        let session = store.acquire(TABLE, index * 10..index * 10 + 5, index as u64);
        store.detach(session.id, session.mount);
        session
    };
    let first = detached(1);
    let second = detached(2);
    let third = detached(3);
    assert_eq!(store.get(first.id), None);
    assert_eq!(
        store.values().iter().map(|s| s.id).collect::<Vec<_>>(),
        [second.id, third.id]
    );
    clock.set(clock.get() + 101);
    assert!(store.values().is_empty());
}

/// #3.
#[test]
fn anchors_follow_inserted_deleted_and_moved_items_not_pixels() {
    let anchor = Position::Anchored {
        item: 3,
        within: 4.,
        fallback: 304.,
    };
    let item = |p: Position| match p {
        Position::Anchored { item, .. } => item,
        Position::Start => usize::MAX,
    };
    assert_eq!(
        item(map_position(
            anchor,
            SequenceChange::Insert { index: 1, count: 2 }
        )),
        5
    );
    assert_eq!(
        item(map_position(
            anchor,
            SequenceChange::Delete { index: 2, count: 2 }
        )),
        2
    );
    assert_eq!(
        item(map_position(
            anchor,
            SequenceChange::Move { from: 1, to: 4 }
        )),
        2
    );
    assert_eq!(
        SequenceChange::Move { from: 1, to: 4 }.invert(),
        SequenceChange::Move { from: 4, to: 1 }
    );
    // The offset inside the item is kept; the fallback is never identity.
    assert_eq!(map_position(anchor, SequenceChange::Preserve), anchor);
}

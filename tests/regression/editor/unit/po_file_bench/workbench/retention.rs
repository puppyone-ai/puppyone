use super::*;

fn clean_slot(id: u64, key: &str, visible: bool) -> SlotCandidate {
    SlotCandidate {
        id,
        key: key.into(),
        visible,
        admitted: true,
        closing: false,
        dirty: false,
        saving_or_busy: false,
        cloud_conflict: false,
        unflushable_draft: false,
        owned_by_mutation: false,
        composing: false,
        page_history: false,
    }
}

#[test]
fn hibernates_oldest_clean_hidden_slots_and_never_touches_pinned_states() {
    let mut dirty = clean_slot(2, "dirty.md", false);
    dirty.dirty = true;
    let mut composing = clean_slot(3, "ime.md", false);
    composing.composing = true;
    let candidates = vec![
        clean_slot(1, "oldest.md", false),
        dirty,
        composing,
        clean_slot(4, "recent.md", false),
        clean_slot(5, "active.md", true),
    ];
    // MRU: active.md (0), recent.md (1), ime.md (2), dirty.md (3), oldest.md (4).
    let mru = vec![
        "active.md".into(),
        "recent.md".into(),
        "ime.md".into(),
        "dirty.md".into(),
        "oldest.md".into(),
    ];
    // Cap = 3, live = 5 -> excess = 2. Only `oldest.md` (1) and `recent.md` (4)
    // are evictable because `dirty.md`, `ime.md`, and `active.md` are pinned!
    let evicted = select_slots_to_hibernate(&candidates, &mru, 3);
    assert_eq!(evicted, vec![1, 4]);
}

#[test]
fn a_page_holding_the_only_undo_history_is_never_hibernated() {
    let mut page = clean_slot(1, "map.contextmap", false);
    page.page_history = true;
    let candidates = vec![
        page,
        clean_slot(2, "notes.md", false),
        clean_slot(3, "active.md", true),
    ];
    let mru = vec![
        "active.md".into(),
        "notes.md".into(),
        "map.contextmap".into(),
    ];
    // The page is the oldest, but only the clean Markdown copy may go:
    // its history outlives its view, the page's would not.
    assert_eq!(select_slots_to_hibernate(&candidates, &mru, 1), vec![2]);
}

#[test]
fn unloads_oldest_clean_background_hosts_and_protects_dirty_or_active_hosts() {
    let candidates = vec![
        BackgroundHostCandidate {
            key: "ws-active".into(),
            active: true,
            loading_metadata: false,
            has_unsaved_or_busy_slots: false,
            has_pending_mutations: false,
        },
        BackgroundHostCandidate {
            key: "ws-dirty".into(),
            active: false,
            loading_metadata: false,
            has_unsaved_or_busy_slots: true,
            has_pending_mutations: false,
        },
        BackgroundHostCandidate {
            key: "ws-old-clean".into(),
            active: false,
            loading_metadata: false,
            has_unsaved_or_busy_slots: false,
            has_pending_mutations: false,
        },
        BackgroundHostCandidate {
            key: "ws-mid-clean".into(),
            active: false,
            loading_metadata: false,
            has_unsaved_or_busy_slots: false,
            has_pending_mutations: false,
        },
        BackgroundHostCandidate {
            key: "ws-new-clean".into(),
            active: false,
            loading_metadata: false,
            has_unsaved_or_busy_slots: false,
            has_pending_mutations: false,
        },
    ];
    let mru = vec![
        "ws-active".into(),
        "ws-new-clean".into(),
        "ws-mid-clean".into(),
        "ws-dirty".into(),
        "ws-old-clean".into(),
    ];
    // 4 background hosts, max = 2 -> excess = 2; `ws-dirty` is protected,
    // so `ws-old-clean` then `ws-mid-clean` are selected.
    let unloaded = select_background_hosts_to_unload(&candidates, &mru, 2);
    assert_eq!(unloaded, vec!["ws-old-clean", "ws-mid-clean"]);
}

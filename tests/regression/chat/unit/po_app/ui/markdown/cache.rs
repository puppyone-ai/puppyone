use super::{
    BoundedLru, Inline, PARSED_CACHE, PREPARED_CODE_CACHE, cached_parse_split,
    cached_prepared_code, cached_table_maxima, parsed_cache_key,
};
use core::prelude::v1::test;
use gpui::{Font, Rgba};
use std::cell::Cell;
use std::sync::Arc;

/// Chat code keeps 60% of each syntax colour and takes the rest from its
/// own ink, so no token shouts; comments, already quiet, keep theirs.
#[test]
fn chat_code_softens_syntax_colours_toward_its_ink() {
    use crate::file_bench::viewers::code::highlight::SyntaxColors;
    let palette = SyntaxColors::resolve(false, crate::theme::scale());
    let ink = crate::theme::pack_theme("default.neutral", false).text;
    let soft = super::soften_syntax(palette.clone(), ink);
    let expected = crate::theme::mix(palette.keyword, ink, super::CHAT_SYNTAX_STRENGTH);
    assert_eq!(soft.keyword, expected);
    assert_ne!(soft.keyword, palette.keyword);
    assert_eq!(soft.comment, palette.comment);
}

#[test]
fn bounded_lru_evicts_oldest_entries_without_clearing_hot_keys() {
    let mut lru = BoundedLru::new(4);
    lru.insert("a", 1);
    lru.insert("b", 2);
    lru.insert("c", 3);
    lru.insert("d", 4);
    // Touch "a" so "b" becomes the oldest entry.
    assert_eq!(lru.get(&"a"), Some(1));
    lru.insert("e", 5);
    assert_eq!(lru.get(&"a"), Some(1), "hot entry must survive eviction");
    assert_eq!(lru.get(&"b"), None, "oldest entry must be evicted");
    assert_eq!(lru.get(&"e"), Some(5));
}

#[test]
fn table_metrics_cache_avoids_repeat_measurement_and_invalidates_on_scale() {
    let head = vec![vec![Inline::Text("Column".into())]];
    let rows = vec![vec![vec![Inline::Text("42".into())]]];
    let calls = Cell::new(0usize);
    let first = cached_table_maxima(&head, &rows, 1, "Inter", 12., 14., 2.0, false, |_, _| {
        calls.set(calls.get() + 1);
        vec![88.0]
    });
    let second = cached_table_maxima(&head, &rows, 1, "Inter", 12., 14., 2.0, false, |_, _| {
        calls.set(calls.get() + 1);
        vec![999.0]
    });
    assert_eq!(calls.get(), 1);
    assert_eq!(first.as_ref(), &[88.0]);
    assert!(Arc::ptr_eq(&first, &second));

    // Different display scale factor invalidates cleanly.
    let third = cached_table_maxima(&head, &rows, 1, "Inter", 12., 14., 1.0, false, |_, _| {
        calls.set(calls.get() + 1);
        vec![90.0]
    });
    assert_eq!(calls.get(), 2);
    assert_eq!(third.as_ref(), &[90.0]);
}

#[test]
fn prepared_code_cache_reuses_expanded_source_and_runs_arc() {
    let font = Font::default();
    let ink = Rgba::default();
    let a = cached_prepared_code(
        "fn main() {\n\tprintln!(\"hi\");\n}",
        "rust",
        &font,
        ink,
        true,
        false,
    );
    let b = cached_prepared_code(
        "fn main() {\n\tprintln!(\"hi\");\n}",
        "rust",
        &font,
        ink,
        true,
        false,
    );
    assert_eq!(a.source.as_ref(), "fn main() {\n  println!(\"hi\");\n}");
    assert!(Arc::ptr_eq(&a.runs, &b.runs));
}

#[test]
fn streaming_tail_never_evicts_settled_entries_from_global_caches() {
    let settled_doc = "Historical settled message sentinel 94128.\n\nSecond paragraph.";
    let settled_key = parsed_cache_key(settled_doc);
    let _ = cached_parse_split(settled_doc, false);
    assert!(PARSED_CACHE.with_borrow(|c| c.contains_key(&settled_key)));

    let font = Font::default();
    let ink = Rgba::default();
    let settled_code = "fn sentinel_keep() -> i32 { 42 }";
    let _ = cached_prepared_code(settled_code, "rust", &font, ink, true, false);
    let code_entries_before = PREPARED_CODE_CACHE.with_borrow(|c| c.entries.len());

    // Simulate 650 streaming frames (well past PARSED_CACHE_CAP=512 and
    // PREPARED_CODE_CACHE_CAP=256) with an evolving tail paragraph & open fence.
    let stable_prefix = "Intro paragraph.\n\n";
    let mut live_code = String::from("fn live() {\n");
    for step in 0..650 {
        live_code.push_str(&format!("  let x{step} = {step};\n"));
        let live_doc = format!("{stable_prefix}```rust\n{live_code}");
        let split = cached_parse_split(&live_doc, true);
        assert_eq!(split.stable.len(), 1);
        assert!(split.open_fence);
        let _ = cached_prepared_code(&live_code, "rust", &font, ink, true, true);
    }

    assert!(
        PARSED_CACHE.with_borrow(|c| c.contains_key(&settled_key)),
        "650 streaming frames must not evict settled history from PARSED_CACHE"
    );
    assert_eq!(
        PREPARED_CODE_CACHE.with_borrow(|c| c.entries.len()),
        code_entries_before,
        "ephemeral streaming code must never write into global PREPARED_CODE_CACHE"
    );
}

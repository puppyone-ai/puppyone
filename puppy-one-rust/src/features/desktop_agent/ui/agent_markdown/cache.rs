//! Multi-tier bounded LRU caches for Agent Markdown rendering:
//! - L1: Parsed Markdown AST (`cached_parse`)
//! - L2: GFM table natural column widths (`cached_table_maxima`)
//! - L2: Tab-expanded & syntax-highlighted code runs (`cached_prepared_code`)
//!
//! All caches evict the oldest quarter on overflow rather than clearing the
//! entire map, preventing thrashing during long-session scrolling.
use super::ast::{Block, Inline, plain};
use super::highlight::highlight_code_runs_with_colors;
use super::inline::{Flattened, FlattenedChip, Palette, flatten};
use super::parse::parse;
use crate::features::desktop_agent::domain::agent_stream_presentation::{
    OpenMarkdownFence, advance_open_markdown_fence,
};
use crate::file_bench::viewers::code::highlight::SyntaxColors;
use gpui::{Font, FontWeight, Rgba, SharedString, TextRun};
use std::{borrow::Cow, cell::RefCell, collections::HashMap, hash::Hash, ops::Range, sync::Arc};

const PARSED_CACHE_CAP: usize = 512;
const TABLE_METRICS_CACHE_CAP: usize = 256;
const PREPARED_CODE_CACHE_CAP: usize = 256;
const PREPARED_INLINE_CACHE_CAP: usize = 1024;

/// Lightweight generation-stamped bounded LRU map for thread-local render caches.
pub(super) struct BoundedLru<K, V> {
    cap: usize,
    tick: u64,
    entries: HashMap<K, (u64, V)>,
}

impl<K: Eq + Hash + Clone, V: Clone> BoundedLru<K, V> {
    pub(super) fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(4),
            tick: 0,
            entries: HashMap::new(),
        }
    }

    pub(super) fn get(&mut self, key: &K) -> Option<V> {
        let entry = self.entries.get_mut(key)?;
        self.tick = self.tick.wrapping_add(1);
        entry.0 = self.tick;
        Some(entry.1.clone())
    }

    pub(super) fn insert(&mut self, key: K, value: V) {
        if self.entries.len() >= self.cap && !self.entries.contains_key(&key) {
            self.evict_oldest_quarter();
        }
        self.tick = self.tick.wrapping_add(1);
        self.entries.insert(key, (self.tick, value));
    }

    fn evict_oldest_quarter(&mut self) {
        let evict_count = (self.cap / 4).max(1);
        let mut by_age: Vec<(u64, K)> = self
            .entries
            .iter()
            .map(|(k, (stamp, _))| (*stamp, k.clone()))
            .collect();
        by_age.sort_unstable_by_key(|(stamp, _)| *stamp);
        for (_, key) in by_age.into_iter().take(evict_count) {
            self.entries.remove(&key);
        }
    }
}

#[derive(Clone)]
pub(super) struct CachedMarkdown {
    pub(super) blocks: Arc<Vec<Block>>,
    pub(super) open_fence: bool,
}

#[derive(Clone)]
pub(super) struct PreparedCode {
    pub(super) source: SharedString,
    pub(super) runs: Arc<Vec<TextRun>>,
    pub(super) fingerprint: u64,
}

#[derive(Clone)]
pub(super) struct PreparedInline {
    pub(super) text: SharedString,
    pub(super) runs: Arc<Vec<TextRun>>,
    pub(super) fingerprint: u64,
    pub(super) links: Vec<(Range<usize>, SharedString)>,
    pub(super) chips: Vec<FlattenedChip>,
    pub(super) code_pills: Vec<Range<usize>>,
}

thread_local! {
    static PARSED_CACHE: RefCell<BoundedLru<(blake3::Hash, usize), CachedMarkdown>> =
        RefCell::new(BoundedLru::new(PARSED_CACHE_CAP));
    static TABLE_METRICS_CACHE: RefCell<BoundedLru<blake3::Hash, Arc<[f32]>>> =
        RefCell::new(BoundedLru::new(TABLE_METRICS_CACHE_CAP));
    static PREPARED_CODE_CACHE: RefCell<BoundedLru<blake3::Hash, PreparedCode>> =
        RefCell::new(BoundedLru::new(PREPARED_CODE_CACHE_CAP));
    static PREPARED_INLINE_CACHE: RefCell<BoundedLru<blake3::Hash, Arc<PreparedInline>>> =
        RefCell::new(BoundedLru::new(PREPARED_INLINE_CACHE_CAP));
}

fn hash_u64_prefix(hash: &blake3::Hash) -> u64 {
    let b = hash.as_bytes();
    u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

fn hash_rgba(hasher: &mut blake3::Hasher, c: Rgba) {
    hasher.update(&c.r.to_bits().to_le_bytes());
    hasher.update(&c.g.to_bits().to_le_bytes());
    hasher.update(&c.b.to_bits().to_le_bytes());
    hasher.update(&c.a.to_bits().to_le_bytes());
}

fn hash_inlines(hasher: &mut blake3::Hasher, inlines: &[Inline]) {
    hasher.update(&(inlines.len() as u64).to_le_bytes());
    for inline in inlines {
        match inline {
            Inline::Text(s) => {
                hasher.update(&[1]);
                hasher.update(&(s.len() as u64).to_le_bytes());
                hasher.update(s.as_bytes());
            }
            Inline::Code(s) => {
                hasher.update(&[2]);
                hasher.update(&(s.len() as u64).to_le_bytes());
                hasher.update(s.as_bytes());
            }
            Inline::SoftBreak => {
                hasher.update(&[3]);
            }
            Inline::HardBreak => {
                hasher.update(&[4]);
            }
            Inline::Strong(children) => {
                hasher.update(&[5]);
                hash_inlines(hasher, children);
            }
            Inline::Emphasis(children) => {
                hasher.update(&[6]);
                hash_inlines(hasher, children);
            }
            Inline::Strike(children) => {
                hasher.update(&[7]);
                hash_inlines(hasher, children);
            }
            Inline::Link(url, children) => {
                hasher.update(&[8]);
                hasher.update(&(url.len() as u64).to_le_bytes());
                hasher.update(url.as_bytes());
                hash_inlines(hasher, children);
            }
            Inline::Image { src, alt } => {
                hasher.update(&[9]);
                hasher.update(&(alt.len() as u64).to_le_bytes());
                hasher.update(alt.as_bytes());
                hasher.update(&(src.len() as u64).to_le_bytes());
                hasher.update(src.as_bytes());
            }
            Inline::FootnoteRef(label) => {
                hasher.update(&[10]);
                hasher.update(&(label.len() as u64).to_le_bytes());
                hasher.update(label.as_bytes());
            }
        }
    }
}

/// Flattens an inline slice once per unique `(inlines, preserve, weight, palette, fonts)`
/// tuple, caching `SharedString`, `Arc<Vec<TextRun>>`, links, chips, and code pills.
pub(super) fn cached_prepared_inline(
    inlines: &[Inline],
    preserve: bool,
    palette: Palette,
    weight: FontWeight,
) -> Arc<PreparedInline> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[u8::from(preserve)]);
    hasher.update(&weight.0.to_bits().to_le_bytes());
    hash_rgba(&mut hasher, palette.text);
    hash_rgba(&mut hasher, palette.strong);
    hash_rgba(&mut hasher, palette.link);
    hasher.update(crate::theme::sans().as_bytes());
    hasher.update(&[0]);
    hasher.update(crate::theme::mono().as_bytes());
    hasher.update(&[0]);
    hash_inlines(&mut hasher, inlines);
    let key = hasher.finalize();
    if let Some(hit) = PREPARED_INLINE_CACHE.with_borrow_mut(|cache| cache.get(&key)) {
        return hit;
    }
    let mut out = Flattened::default();
    flatten(
        inlines,
        preserve,
        palette,
        &mut out,
        (weight, false, false, None),
    );
    let prepared = Arc::new(PreparedInline {
        text: SharedString::from(out.text),
        runs: Arc::new(out.runs),
        fingerprint: hash_u64_prefix(&key),
        links: out.links,
        chips: out.chips,
        code_pills: out.code_pills,
    });
    PREPARED_INLINE_CACHE.with_borrow_mut(|cache| cache.insert(key, prepared.clone()));
    prepared
}

fn is_partial_closing_fence(line: &str, open: &OpenMarkdownFence) -> bool {
    let trimmed = line.trim_end();
    let leading_spaces = trimmed.bytes().take_while(|b| *b == b' ').count();
    if leading_spaces > 3 {
        return false;
    }
    let rest = &trimmed[leading_spaces..];
    !rest.is_empty() && rest.len() < open.length && rest.chars().all(|c| c == open.marker)
}

/// Normalizes an in-flight streaming Markdown string so partial closing fences
/// at EOF (like a lone `` ` `` or `` `` ``) do not flash as extra code lines,
/// and reports whether the trailing fence is still unclosed.
fn prepare_streaming_source(text: &str) -> (Cow<'_, str>, bool) {
    let mut open: Option<OpenMarkdownFence> = None;
    for line in text.split('\n') {
        open = advance_open_markdown_fence(open, line);
    }
    let Some(open) = open else {
        return (Cow::Borrowed(text), false);
    };
    if let Some((prefix, last)) = text.rsplit_once('\n') {
        if is_partial_closing_fence(last, &open) {
            return (Cow::Borrowed(prefix), true);
        }
    } else if is_partial_closing_fence(text, &open) {
        return (Cow::Borrowed(""), true);
    }
    (Cow::Borrowed(text), true)
}

/// Parses `text` once per unique `(streaming, content)` pair, reusing cached
/// AST blocks across scroll, selection, and unrelated redraws.
pub(super) fn cached_parse(text: &str, streaming: bool) -> CachedMarkdown {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[u8::from(streaming)]);
    hasher.update(text.as_bytes());
    let key = (hasher.finalize(), text.len());
    PARSED_CACHE.with_borrow_mut(|cache| {
        if let Some(entry) = cache.get(&key) {
            return entry;
        }
        let (source, open_fence) = if streaming {
            prepare_streaming_source(text)
        } else {
            (Cow::Borrowed(text), false)
        };
        let entry = CachedMarkdown {
            blocks: Arc::new(parse(&source)),
            open_fence,
        };
        cache.insert(key, entry.clone());
        entry
    })
}

/// Computes and caches natural GFM table column widths so scrolling and redraws
/// never re-run CoreText `shape_line` on every cell.
pub(super) fn cached_table_maxima(
    head: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    columns: usize,
    font_family: &str,
    header_size: f32,
    body_size: f32,
    scale_factor: f32,
    measure: impl FnOnce(&[String], &[Vec<String>]) -> Vec<f32>,
) -> Arc<[f32]> {
    let head_plain: Vec<String> = head.iter().map(|cell| plain(cell)).collect();
    let rows_plain: Vec<Vec<String>> = rows
        .iter()
        .map(|row| row.iter().map(|cell| plain(cell)).collect())
        .collect();
    let mut hasher = blake3::Hasher::new();
    hasher.update(&(columns as u64).to_le_bytes());
    hasher.update(font_family.as_bytes());
    hasher.update(&[0]);
    hasher.update(&header_size.to_bits().to_le_bytes());
    hasher.update(&body_size.to_bits().to_le_bytes());
    hasher.update(&scale_factor.to_bits().to_le_bytes());
    for cell in &head_plain {
        hasher.update(cell.as_bytes());
        hasher.update(&[0x1f]);
    }
    hasher.update(&[0x1e]);
    for row in &rows_plain {
        for cell in row {
            hasher.update(cell.as_bytes());
            hasher.update(&[0x1f]);
        }
        hasher.update(&[0x1e]);
    }
    let key = hasher.finalize();
    if let Some(hit) = TABLE_METRICS_CACHE.with_borrow_mut(|cache| cache.get(&key)) {
        return hit;
    }
    let measured: Arc<[f32]> = Arc::from(measure(&head_plain, &rows_plain));
    TABLE_METRICS_CACHE.with_borrow_mut(|cache| cache.insert(key, measured.clone()));
    measured
}

/// Prepares and caches tab-expanded source text and syntax-highlighted
/// `TextRun`s for a fenced code block.
pub(super) fn cached_prepared_code(
    raw_text: &str,
    language: &str,
    font: &Font,
    base_ink: Rgba,
    dark: bool,
) -> PreparedCode {
    let colors = SyntaxColors::resolve(dark, crate::theme::scale());
    let mut hasher = blake3::Hasher::new();
    hasher.update(language.as_bytes());
    hasher.update(&[0]);
    hasher.update(font.family.as_bytes());
    hasher.update(&[0, u8::from(dark)]);
    for c in [
        base_ink,
        colors.keyword,
        colors.string,
        colors.comment,
        colors.function,
        colors.type_name,
        colors.constant,
    ] {
        hasher.update(&c.r.to_bits().to_le_bytes());
        hasher.update(&c.g.to_bits().to_le_bytes());
        hasher.update(&c.b.to_bits().to_le_bytes());
        hasher.update(&c.a.to_bits().to_le_bytes());
    }
    hasher.update(raw_text.as_bytes());
    let key = hasher.finalize();
    if let Some(hit) = PREPARED_CODE_CACHE.with_borrow_mut(|cache| cache.get(&key)) {
        return hit;
    }
    let expanded = if raw_text.as_bytes().contains(&b'\t') {
        raw_text.replace('\t', "  ")
    } else {
        raw_text.to_owned()
    };
    let runs = highlight_code_runs_with_colors(&expanded, language, font, base_ink, &colors);
    let prepared = PreparedCode {
        source: SharedString::from(expanded),
        runs: Arc::new(runs),
        fingerprint: hash_u64_prefix(&key),
    };
    PREPARED_CODE_CACHE.with_borrow_mut(|cache| cache.insert(key, prepared.clone()));
    prepared
}

#[cfg(test)]
mod tests {
    use super::{BoundedLru, Inline, cached_prepared_code, cached_table_maxima};
    use core::prelude::v1::test;
    use gpui::{Font, Rgba};
    use std::cell::Cell;
    use std::sync::Arc;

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
        let first = cached_table_maxima(&head, &rows, 1, "Inter", 12., 14., 2.0, |_, _| {
            calls.set(calls.get() + 1);
            vec![88.0]
        });
        let second = cached_table_maxima(&head, &rows, 1, "Inter", 12., 14., 2.0, |_, _| {
            calls.set(calls.get() + 1);
            vec![999.0]
        });
        assert_eq!(calls.get(), 1);
        assert_eq!(first.as_ref(), &[88.0]);
        assert!(Arc::ptr_eq(&first, &second));

        // Different display scale factor invalidates cleanly.
        let third = cached_table_maxima(&head, &rows, 1, "Inter", 12., 14., 1.0, |_, _| {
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
        );
        let b = cached_prepared_code(
            "fn main() {\n\tprintln!(\"hi\");\n}",
            "rust",
            &font,
            ink,
            true,
        );
        assert_eq!(a.source.as_ref(), "fn main() {\n  println!(\"hi\");\n}");
        assert!(Arc::ptr_eq(&a.runs, &b.runs));
    }
}

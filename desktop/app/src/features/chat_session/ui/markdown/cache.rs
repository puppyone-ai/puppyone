//! Multi-tier bounded LRU caches for Agent Markdown rendering with strict
//! cold/hot isolation during streaming:
//! - L1: Parsed Markdown AST (`PARSED_CACHE`, settled + frozen streaming `stable` blocks only)
//! - L2: GFM table natural column widths (`TABLE_METRICS_CACHE`)
//! - L2: Tab-expanded & syntax-highlighted code runs (`PREPARED_CODE_CACHE`)
//! - L2: Flattened inline runs/chips/pills (`PREPARED_INLINE_CACHE`)
//!
//! Streaming `tail` blocks use tiny ephemeral scratch slots so 60Hz intermediate
//! deltas and pure fade-in frames hit locally without ever evicting settled
//! historical entries from the global LRUs.
use super::ast::{Block, Inline, plain};
use super::highlight::highlight_code_runs_with_colors_mode;
use super::inline::{Flattened, FlattenedChip, Palette, flatten};
use super::parse::parse;
use crate::features::chat_session::domain::stream_presentation::{
    heal_streaming_markdown_tail, split_streaming_blocks,
};
use crate::file_bench::viewers::code::highlight::SyntaxColors;
use gpui::{Font, FontWeight, Rgba, SharedString, TextRun};
use std::{cell::RefCell, collections::HashMap, hash::Hash, ops::Range, sync::Arc};

/// Parsed blocks by (source hash, width bucket).
type ParsedCache = BoundedLru<(blake3::Hash, usize), Arc<Vec<Block>>>;

const PARSED_CACHE_CAP: usize = 512;
const TABLE_METRICS_CACHE_CAP: usize = 256;
const PREPARED_CODE_CACHE_CAP: usize = 256;
const PREPARED_INLINE_CACHE_CAP: usize = 1024;
const STREAMING_INLINE_SCRATCH_CAP: usize = 16;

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

    #[cfg(test)]
    pub(super) fn contains_key(&self, key: &K) -> bool {
        self.entries.contains_key(key)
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
pub(super) struct SplitCachedMarkdown {
    pub(super) stable: Arc<Vec<Block>>,
    pub(super) tail: Arc<Vec<Block>>,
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
    pub(super) math: Vec<(Range<usize>, bool)>,
}

thread_local! {
    static PARSED_CACHE: RefCell<ParsedCache> =
        RefCell::new(BoundedLru::new(PARSED_CACHE_CAP));
    static STREAMING_TAIL_PARSE_SLOT: RefCell<Option<((blake3::Hash, usize), CachedMarkdown)>> =
        const { RefCell::new(None) };
    static TABLE_METRICS_CACHE: RefCell<BoundedLru<blake3::Hash, Arc<[f32]>>> =
        RefCell::new(BoundedLru::new(TABLE_METRICS_CACHE_CAP));
    static STREAMING_TABLE_METRICS_SLOT: RefCell<Option<(blake3::Hash, Arc<[f32]>)>> =
        const { RefCell::new(None) };
    static PREPARED_CODE_CACHE: RefCell<BoundedLru<blake3::Hash, PreparedCode>> =
        RefCell::new(BoundedLru::new(PREPARED_CODE_CACHE_CAP));
    static STREAMING_CODE_SLOT: RefCell<Option<(blake3::Hash, PreparedCode)>> =
        const { RefCell::new(None) };
    static PREPARED_INLINE_CACHE: RefCell<BoundedLru<blake3::Hash, Arc<PreparedInline>>> =
        RefCell::new(BoundedLru::new(PREPARED_INLINE_CACHE_CAP));
    static STREAMING_INLINE_SCRATCH: RefCell<BoundedLru<blake3::Hash, Arc<PreparedInline>>> =
        RefCell::new(BoundedLru::new(STREAMING_INLINE_SCRATCH_CAP));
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
            Inline::Math { raw, display } => {
                hasher.update(&[11, u8::from(*display)]);
                hasher.update(&(raw.len() as u64).to_le_bytes());
                hasher.update(raw.as_bytes());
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
/// When `ephemeral` is true (streaming `tail` block), routes through a small
/// scratch buffer so 60Hz intermediate text never evicts settled entries.
pub(super) fn cached_prepared_inline(
    inlines: &[Inline],
    preserve: bool,
    palette: Palette,
    weight: FontWeight,
    face: &super::Face,
    ephemeral: bool,
) -> Arc<PreparedInline> {
    let body = face
        .family
        .as_deref()
        .unwrap_or_else(|| crate::theme::sans());
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[u8::from(preserve), u8::from(face.italic)]);
    hasher.update(body.as_bytes());
    hasher.update(&[0]);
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

    if ephemeral {
        if let Some(hit) = STREAMING_INLINE_SCRATCH.with_borrow_mut(|cache| cache.get(&key)) {
            return hit;
        }
    } else if let Some(hit) = PREPARED_INLINE_CACHE.with_borrow_mut(|cache| cache.get(&key)) {
        return hit;
    }

    let mut out = Flattened::default();
    flatten(
        inlines,
        preserve,
        palette,
        &mut out,
        (weight, face.italic, false, None),
        body,
    );
    let prepared = Arc::new(PreparedInline {
        text: SharedString::from(out.text),
        runs: Arc::new(out.runs),
        fingerprint: hash_u64_prefix(&key),
        links: out.links,
        chips: out.chips,
        code_pills: out.code_pills,
        math: out.math,
    });
    if ephemeral {
        STREAMING_INLINE_SCRATCH.with_borrow_mut(|cache| cache.insert(key, prepared.clone()));
    } else {
        PREPARED_INLINE_CACHE.with_borrow_mut(|cache| cache.insert(key, prepared.clone()));
    }
    prepared
}

fn parsed_cache_key(text: &str) -> (blake3::Hash, usize) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(text.as_bytes());
    (hasher.finalize(), text.len())
}

fn cached_parse_settled(text: &str) -> Arc<Vec<Block>> {
    if text.is_empty() {
        return Arc::new(Vec::new());
    }
    let key = parsed_cache_key(text);
    PARSED_CACHE.with_borrow_mut(|cache| {
        if let Some(entry) = cache.get(&key) {
            return entry;
        }
        let blocks = Arc::new(parse(text));
        cache.insert(key, blocks.clone());
        blocks
    })
}

/// Parses settled Markdown through the global L1 AST cache (`plain_text` and
/// non-streaming paths).
pub(super) fn cached_parse(text: &str, streaming: bool) -> CachedMarkdown {
    if !streaming {
        return CachedMarkdown {
            blocks: cached_parse_settled(text),
            open_fence: false,
        };
    }
    let split = cached_parse_split(text, true);
    let mut merged = Vec::with_capacity(split.stable.len() + split.tail.len());
    merged.extend(split.stable.iter().cloned());
    merged.extend(split.tail.iter().cloned());
    CachedMarkdown {
        blocks: Arc::new(merged),
        open_fence: split.open_fence,
    }
}

/// Two-zone streaming Markdown parser:
/// - `streaming == false`: returns the whole settled document in `stable`
///   backed by the global L1 `PARSED_CACHE`.
/// - `streaming == true`: splits into `(stable_src, tail_src)` via
///   [`split_streaming_blocks`]. `stable_src` hits/populates the global L1
///   `PARSED_CACHE` (only changing at completed block boundaries), while
///   `tail_src` is auto-healed via [`heal_streaming_markdown_tail`] and parsed
///   into a 1-slot ephemeral scratch buffer so 60Hz deltas never evict history.
pub(super) fn cached_parse_split(text: &str, streaming: bool) -> SplitCachedMarkdown {
    if !streaming {
        return SplitCachedMarkdown {
            stable: cached_parse_settled(text),
            tail: Arc::new(Vec::new()),
            open_fence: false,
        };
    }

    let (stable_src, tail_src) = split_streaming_blocks(text);
    let stable = cached_parse_settled(stable_src);
    if tail_src.is_empty() {
        return SplitCachedMarkdown {
            stable,
            tail: Arc::new(Vec::new()),
            open_fence: false,
        };
    }

    let (healed_tail, open_fence) = heal_streaming_markdown_tail(tail_src);
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[u8::from(open_fence)]);
    hasher.update(healed_tail.as_bytes());
    let tail_key = (hasher.finalize(), healed_tail.len());

    let cached_tail = STREAMING_TAIL_PARSE_SLOT.with_borrow_mut(|slot| {
        if let Some((key, entry)) = slot.as_ref()
            && *key == tail_key
        {
            return entry.clone();
        }
        let entry = CachedMarkdown {
            blocks: Arc::new(parse(&healed_tail)),
            open_fence,
        };
        *slot = Some((tail_key, entry.clone()));
        entry
    });

    SplitCachedMarkdown {
        stable,
        tail: cached_tail.blocks,
        open_fence: cached_tail.open_fence,
    }
}

/// Computes and caches natural GFM table column widths so scrolling and redraws
/// never re-run CoreText `shape_line` on every cell. When `ephemeral` is true,
/// uses a 1-slot streaming buffer so in-flight tables never evict settled ones.
#[allow(clippy::too_many_arguments)]
pub(super) fn cached_table_maxima(
    head: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    columns: usize,
    font_family: &str,
    header_size: f32,
    body_size: f32,
    scale_factor: f32,
    ephemeral: bool,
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
    if ephemeral {
        if let Some(hit) = STREAMING_TABLE_METRICS_SLOT.with_borrow(|slot| {
            slot.as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        }) {
            return hit;
        }
        let measured: Arc<[f32]> = Arc::from(measure(&head_plain, &rows_plain));
        STREAMING_TABLE_METRICS_SLOT.with_borrow_mut(|slot| {
            *slot = Some((key, measured.clone()));
        });
        return measured;
    }
    if let Some(hit) = TABLE_METRICS_CACHE.with_borrow_mut(|cache| cache.get(&key)) {
        return hit;
    }
    let measured: Arc<[f32]> = Arc::from(measure(&head_plain, &rows_plain));
    TABLE_METRICS_CACHE.with_borrow_mut(|cache| cache.insert(key, measured.clone()));
    measured
}

/// Prepares and caches tab-expanded source text and syntax-highlighted
/// `TextRun`s for a fenced code block. When `ephemeral` is true (an open
/// streaming code block in `tail`), uses a 1-slot streaming buffer and skips
/// both `PREPARED_CODE_CACHE` and `HIGHLIGHT_CACHE` so 60Hz snapshots never
/// pollute settled history caches.
/// How much of each syntax colour chat code keeps; the rest is the code's own
/// ink. Code in a reply reads as quoted text first, so no single token (a
/// purple `python3`) shouts. Comments are already quiet and keep theirs.
const CHAT_SYNTAX_STRENGTH: f32 = 0.6;

fn soften_syntax(c: SyntaxColors, ink: Rgba) -> SyntaxColors {
    let ink = Rgba { a: 1., ..ink };
    let soft = |x: Rgba| crate::theme::mix(x, ink, CHAT_SYNTAX_STRENGTH);
    SyntaxColors {
        keyword: soft(c.keyword),
        string: soft(c.string),
        constant: soft(c.constant),
        special: soft(c.special),
        type_name: soft(c.type_name),
        function: soft(c.function),
        property: soft(c.property),
        operator: soft(c.operator),
        meta: soft(c.meta),
        ..c
    }
}

pub(super) fn cached_prepared_code(
    raw_text: &str,
    language: &str,
    font: &Font,
    base_ink: Rgba,
    dark: bool,
    ephemeral: bool,
) -> PreparedCode {
    let colors = soften_syntax(SyntaxColors::resolve(dark, crate::theme::scale()), base_ink);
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

    if ephemeral {
        if let Some(hit) = STREAMING_CODE_SLOT.with_borrow(|slot| {
            slot.as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        }) {
            return hit;
        }
    } else if let Some(hit) = PREPARED_CODE_CACHE.with_borrow_mut(|cache| cache.get(&key)) {
        return hit;
    }

    let expanded = if raw_text.as_bytes().contains(&b'\t') {
        raw_text.replace('\t', "  ")
    } else {
        raw_text.to_owned()
    };
    let runs = highlight_code_runs_with_colors_mode(
        &expanded, language, font, base_ink, &colors, ephemeral,
    );
    let prepared = PreparedCode {
        source: SharedString::from(expanded),
        runs: Arc::new(runs),
        fingerprint: hash_u64_prefix(&key),
    };
    if ephemeral {
        STREAMING_CODE_SLOT.with_borrow_mut(|slot| {
            *slot = Some((key, prepared.clone()));
        });
    } else {
        PREPARED_CODE_CACHE.with_borrow_mut(|cache| cache.insert(key, prepared.clone()));
    }
    prepared
}

#[cfg(test)]
mod unit_tests {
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
}

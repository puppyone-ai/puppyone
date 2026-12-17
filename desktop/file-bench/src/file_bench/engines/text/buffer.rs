//! Document text backed by an `Arc`-shared balanced B-tree `Rope` (`TA-01`,
//! `TA-04`). Offsets are UTF-8 byte positions; lines are separated by `\n`
//! (the document session normalises line endings on read and restores them on
//! save).
//!
//! - `Buffer::clone` is `O(1)` (`Arc::clone` of the rope root and lazy cache).
//! - Line and UTF-16 queries (`line_index`, `line_range`, `byte_to_utf16`,
//!   `utf16_to_byte`) run in `O(log n)` directly on rope summaries without
//!   materialising a contiguous string.
//! - All offset, range and line queries are total functions: out-of-bounds,
//!   inverted or mid-codepoint inputs clamp safely without panicking.
//! - Legacy `&str` accessors (`as_str`, cross-chunk `slice`) populate a lazy
//!   `OnceLock<String>` on demand and reset it on `replace`.
use super::rope::{Chunks, Rope, TextSummary};
use std::{
    borrow::Cow,
    fmt,
    ops::Range,
    sync::{Arc, OnceLock},
};

#[derive(Clone)]
pub struct Buffer {
    rope: Rope,
    flat: Arc<OnceLock<String>>,
}

impl Default for Buffer {
    fn default() -> Self {
        Self {
            rope: Rope::empty(),
            flat: Arc::new(OnceLock::new()),
        }
    }
}

impl fmt::Debug for Buffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Buffer")
            .field("summary", &self.rope.summary())
            .finish()
    }
}

impl PartialEq for Buffer {
    fn eq(&self, other: &Self) -> bool {
        self.rope == other.rope
    }
}

impl Eq for Buffer {}

impl Buffer {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            rope: Rope::from_owned(text),
            flat: Arc::new(OnceLock::new()),
        }
    }

    pub fn from_rope(rope: Rope) -> Self {
        Self {
            rope,
            flat: Arc::new(OnceLock::new()),
        }
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn summary(&self) -> TextSummary {
        self.rope.summary()
    }

    /// Contiguous `&str` view of the whole buffer. Single-leaf buffers borrow
    /// directly from the leaf; multi-leaf buffers lazily populate `OnceLock`.
    pub fn as_str(&self) -> &str {
        if let Some(single) = self.rope.try_slice_single_leaf(0..self.rope.len()) {
            return single;
        }
        self.flat
            .get_or_init(|| self.rope.to_string_flat())
            .as_str()
    }

    pub fn eq_str(&self, other: &str) -> bool {
        self.rope.eq_str(other)
    }

    pub fn len(&self) -> usize {
        self.rope.len()
    }

    pub fn len_utf16(&self) -> usize {
        self.rope.len_utf16()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.is_empty()
    }

    /// Snap `offset` backward to the nearest valid UTF-8 character boundary at
    /// or before `offset.min(self.len())` in `O(log n)`.
    pub fn clamp(&self, offset: usize) -> usize {
        self.rope.clamp(offset)
    }

    /// Clamp both endpoints of `range` to valid UTF-8 character boundaries and
    /// enforce `start <= end` in `O(log n)`.
    pub fn clamp_range(&self, range: Range<usize>) -> Range<usize> {
        self.rope.clamp_range(range)
    }

    /// Total slice borrowing from a single rope leaf when possible, and falling
    /// back to the lazy contiguous buffer only when `range` spans a chunk seam.
    pub fn slice(&self, range: Range<usize>) -> &str {
        let range = self.clamp_range(range);
        if let Some(leaf) = self.rope.try_slice_single_leaf(range.clone()) {
            return leaf;
        }
        &self.as_str()[range]
    }

    /// Total slice that borrows `&str` when `range` fits in a single rope leaf
    /// and allocates only `range.len()` bytes when spanning multiple leaves
    /// (never materialising the whole-document `flat` cache).
    pub fn slice_cow(&self, range: Range<usize>) -> Cow<'_, str> {
        self.rope.slice_cow(range)
    }

    /// Stream `&str` leaf slices intersecting `range` (clamped).
    pub fn chunks_in(&self, range: Range<usize>) -> Chunks<'_> {
        self.rope.chunks_in(range)
    }

    pub fn line_count(&self) -> usize {
        self.rope.line_count()
    }

    /// Byte range of 0-based line `index`, excluding its trailing `\n`. Total:
    /// `index >= self.line_count()` returns `self.len()..self.len()`.
    pub fn line_range(&self, index: usize) -> Range<usize> {
        self.rope.line_range(index)
    }

    pub fn line(&self, index: usize) -> &str {
        self.slice(self.line_range(index))
    }

    pub fn line_cow(&self, index: usize) -> Cow<'_, str> {
        self.slice_cow(self.line_range(index))
    }

    /// 0-based index of the line containing `offset` (a line break belongs to
    /// its line; out-of-bounds offsets clamp to `self.len()`).
    pub fn line_index(&self, offset: usize) -> usize {
        self.rope.line_index(offset)
    }

    /// Convert a UTF-8 byte offset to a UTF-16 code-unit offset in `O(log n)`,
    /// clamping out-of-bounds or mid-codepoint offsets backward first.
    pub fn byte_to_utf16(&self, offset: usize) -> usize {
        self.rope.byte_to_utf16(offset)
    }

    /// Convert a UTF-16 code-unit offset to a UTF-8 byte offset in `O(log n)`.
    /// Mid-surrogate offsets advance to the end of their scalar.
    pub fn utf16_to_byte(&self, offset16: usize) -> usize {
        self.rope.utf16_to_byte(offset16)
    }

    /// Replace `range` (clamped) with `insert` in `O(log n + insert.len())`.
    pub fn replace(&mut self, range: Range<usize>, insert: &str) {
        let range = self.clamp_range(range);
        if range.is_empty() && insert.is_empty() {
            return;
        }
        self.rope.replace(range, insert);
        if self.flat.get().is_some() || Arc::strong_count(&self.flat) > 1 {
            self.flat = Arc::new(OnceLock::new());
        }
    }

    #[cfg(test)]
    pub(crate) fn has_materialized_flat(&self) -> bool {
        self.flat.get().is_some()
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/unit/po_file_bench/engines/text/buffer.rs"]
mod unit_tests;

//! Revision-stamped document positions that survive edits (`TA-03`): widget
//! identities, panel state, search matches, link presses and async completions
//! attach to `Anchor` / `AnchorRange` rather than raw byte offsets.
use super::{
    buffer::Buffer,
    change::{Assoc, ChangeSet},
};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Anchor {
    pub offset: usize,
    pub assoc: Assoc,
    pub revision: u64,
}

impl Anchor {
    pub const fn new(offset: usize, assoc: Assoc, revision: u64) -> Self {
        Self {
            offset,
            assoc,
            revision,
        }
    }

    pub const fn before(offset: usize, revision: u64) -> Self {
        Self::new(offset, Assoc::Before, revision)
    }

    pub const fn after(offset: usize, revision: u64) -> Self {
        Self::new(offset, Assoc::After, revision)
    }

    /// Translate `self` across `changes` and advance its `revision`.
    pub fn map(&mut self, changes: &ChangeSet, new_revision: u64) {
        self.offset = changes.map(self.offset, self.assoc);
        self.revision = new_revision;
    }

    pub fn mapped(mut self, changes: &ChangeSet, new_revision: u64) -> Self {
        self.map(changes, new_revision);
        self
    }

    /// Resolve to a valid character boundary in `doc` (`TA-04` total clamping).
    pub fn resolve(&self, doc: &Buffer) -> usize {
        doc.clamp(self.offset)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnchorRange {
    pub start: Anchor,
    pub end: Anchor,
}

impl AnchorRange {
    pub const fn new(start: Anchor, end: Anchor) -> Self {
        Self { start, end }
    }

    /// Range whose endpoints stick outward (`Before..After`), expanding when
    /// insertions happen right on its boundaries.
    pub const fn covering(range: Range<usize>, revision: u64) -> Self {
        Self {
            start: Anchor::before(range.start, revision),
            end: Anchor::after(range.end, revision),
        }
    }

    /// Range whose endpoints stick inward (`After..Before`), staying strictly
    /// inside edits placed on its boundaries.
    pub const fn inside(range: Range<usize>, revision: u64) -> Self {
        Self {
            start: Anchor::after(range.start, revision),
            end: Anchor::before(range.end, revision),
        }
    }

    pub fn map(&mut self, changes: &ChangeSet, new_revision: u64) {
        self.start.map(changes, new_revision);
        self.end.map(changes, new_revision);
    }

    pub fn mapped(mut self, changes: &ChangeSet, new_revision: u64) -> Self {
        self.map(changes, new_revision);
        self
    }

    /// Resolve to a valid clamped `start..end` (`start <= end`) in `doc`.
    pub fn resolve(&self, doc: &Buffer) -> Range<usize> {
        let s = self.start.resolve(doc);
        let e = self.end.resolve(doc).max(s);
        s..e
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/unit/po_file_bench/engines/text/anchor.rs"]
mod unit_tests;

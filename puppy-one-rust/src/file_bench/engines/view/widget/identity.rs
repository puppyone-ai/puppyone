//! Anchor-tracked semantic block identity (`BlockId`, `BlockIdRegistry`, `TA-03`, `TA-14`).
use crate::file_bench::engines::text::{
    anchor::Anchor,
    buffer::Buffer,
    change::{Assoc, ChangeSet},
};
use std::{
    collections::HashSet,
    hash::{Hash, Hasher},
};

/// view/extension-assigned ID and an [`Anchor`] tracking its start offset
/// across document edits.
///
/// Equality and hashing compare the stable `id` so `ElementId`s and
/// [`WidgetStateStore`] entries survive edits above the block.
#[derive(Clone, Copy, Debug)]
pub struct BlockId {
    id: u64,
    anchor: Anchor,
}

impl PartialEq for BlockId {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for BlockId {}

impl Hash for BlockId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl BlockId {
    const LINE_EMBED_TAG: u64 = 1u64 << 63;

    pub const fn new(id: u64, anchor: Anchor) -> Self {
        Self { id, anchor }
    }

    /// Ephemeral fallback ID for a line-level embed when no block registry ID
    /// was assigned.
    pub const fn for_line_embed(offset: usize, revision: u64) -> Self {
        Self {
            id: Self::LINE_EMBED_TAG | (offset as u64),
            anchor: Anchor::new(offset, Assoc::After, revision),
        }
    }

    pub const fn raw(&self) -> u64 {
        self.id
    }

    pub const fn anchor(&self) -> Anchor {
        self.anchor
    }

    pub fn map(&mut self, changes: &ChangeSet, new_revision: u64) {
        // Pure insertions right at the block's start push the block down
        // (`Assoc::After`), while an in-place replacement starting at the
        // block's start (such as a table structure rewrite) keeps the block
        // anchored at its start offset (`Assoc::Before`).
        let starts_replaced = changes
            .changes()
            .iter()
            .any(|c| c.range.start == self.anchor.offset && !c.range.is_empty());
        if starts_replaced {
            self.anchor.offset = changes.map(self.anchor.offset, Assoc::Before);
            self.anchor.revision = new_revision;
        } else {
            self.anchor.map(changes, new_revision);
        }
    }

    pub fn shift(&mut self, byte_delta: isize, new_revision: u64) {
        self.anchor.offset = ((self.anchor.offset as isize) + byte_delta) as usize;
        self.anchor.revision = new_revision;
    }

    pub fn mapped(mut self, changes: &ChangeSet, new_revision: u64) -> Self {
        self.map(changes, new_revision);
        self
    }

    pub fn resolve(&self, doc: &Buffer) -> usize {
        self.anchor.resolve(doc)
    }
}

/// Tracks active [`BlockId`]s across revisions via [`Anchor`] mapping (`TA-14`).
#[derive(Clone, Debug)]
pub struct BlockIdRegistry {
    next_id: u64,
    entries: Vec<(BlockId, &'static str)>,
}

impl Default for BlockIdRegistry {
    fn default() -> Self {
        Self {
            next_id: 1,
            entries: Vec::new(),
        }
    }
}

impl BlockIdRegistry {
    pub fn map(&mut self, changes: &ChangeSet, new_revision: u64) {
        for (id, _) in &mut self.entries {
            id.map(changes, new_revision);
        }
    }

    /// Reuse the existing [`BlockId`] whose mapped anchor sits at `offset`
    /// with matching `kind`, or mint a new stable ID.
    pub fn resolve_or_insert(
        &mut self,
        offset: usize,
        kind: &'static str,
        revision: u64,
    ) -> BlockId {
        if let Some((existing, _)) = self
            .entries
            .iter_mut()
            .find(|(id, k)| *k == kind && id.anchor.offset == offset)
        {
            existing.anchor.revision = revision;
            return *existing;
        }
        let id = BlockId::new(self.next_id, Anchor::after(offset, revision));
        self.next_id += 1;
        self.entries.push((id, kind));
        id
    }

    pub fn retain_live(&mut self, live: &HashSet<BlockId>) {
        self.entries.retain(|(id, _)| live.contains(id));
    }

    pub fn remove_ids(&mut self, dead: &[BlockId]) {
        if !dead.is_empty() {
            self.entries.retain(|(id, _)| !dead.contains(id));
        }
    }
}


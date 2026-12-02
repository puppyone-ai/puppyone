//! Two-layer decoration composition: Document Layer + Reveal Layer (`TA-11`).
use super::{
    Block, Decorations, DeferredByteShift, InlineWidget, Mark, Surface, Underline,
    next_decorations_id, shift_range_signed,
};
use std::{borrow::Cow, ops::Range, rc::Rc};


/// Contiguous source-line override produced by the Reveal Layer (`TA-11`).
#[derive(Clone, Default)]
pub struct RevealPatch {
    pub lines: Range<usize>,
    pub byte_range: Range<usize>,
    pub blocks: Vec<Block>,
    pub marks: Vec<Mark>,
    pub hidden: Vec<Range<usize>>,
    pub atomic: Vec<Range<usize>>,
    pub inline_widgets: Vec<InlineWidget>,
    pub underlines: Vec<Underline>,
}

/// Cursor/focus-dependent Reveal Layer (`TA-11`), containing 0..k small
/// non-overlapping [`RevealPatch`]es in ascending source order.
#[derive(Clone, Default)]
pub struct RevealLayer {
    pub patches: Vec<RevealPatch>,
}

impl RevealLayer {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn from_patches(patches: Vec<RevealPatch>) -> Self {
        Self { patches }
    }

    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }

    pub fn patch_overlapping_bytes(&self, range: &Range<usize>) -> Option<&RevealPatch> {
        let i = self
            .patches
            .partition_point(|p| p.byte_range.end < range.start);
        let patch = self.patches.get(i)?;
        (patch.byte_range.start <= range.end && patch.byte_range.end >= range.start)
            .then_some(patch)
    }
}

/// Maps one [`RevealPatch`] onto the replaced index slice of `doc.blocks` in
/// `O(log N)` without cloning untouched document blocks (`TA-11`, `TA-13`).
#[derive(Clone, Debug)]
pub struct BlockPatchSpan {
    pub doc_blocks: Range<usize>,
    pub effective_range: Range<usize>,
    pub patch_idx: usize,
}

/// Effective decoration view combining the `Rc`-shared Document Layer and
/// `Rc`-shared Reveal Layer (`TA-11`) in `O(|patches| log N)` without cloning
/// the document's blocks on cursor motion.
#[derive(Clone, Default)]
pub struct LayeredDecorations {
    pub doc: Rc<Decorations>,
    pub reveal: Rc<RevealLayer>,
    spans: Vec<BlockPatchSpan>,
    effective_len: usize,
}

impl LayeredDecorations {
    pub fn new(doc: Rc<Decorations>, reveal: Rc<RevealLayer>) -> Self {
        if reveal.is_empty() {
            let effective_len = doc.blocks.len();
            return Self {
                doc,
                reveal,
                spans: Vec::new(),
                effective_len,
            };
        }
        let mut spans = Vec::with_capacity(reveal.patches.len());
        let mut doc_cursor = 0usize;
        let mut eff_cursor = 0usize;
        for (patch_idx, patch) in reveal.patches.iter().enumerate() {
            let start = doc.blocks[doc_cursor..]
                .partition_point(|b| b.lines().end <= patch.lines.start)
                + doc_cursor;
            let end =
                doc.blocks[start..].partition_point(|b| b.lines().start < patch.lines.end) + start;
            eff_cursor += start - doc_cursor;
            let eff_end = eff_cursor + patch.blocks.len();
            spans.push(BlockPatchSpan {
                doc_blocks: start..end,
                effective_range: eff_cursor..eff_end,
                patch_idx,
            });
            doc_cursor = end;
            eff_cursor = eff_end;
        }
        eff_cursor += doc.blocks.len() - doc_cursor;
        Self {
            doc,
            reveal,
            spans,
            effective_len: eff_cursor,
        }
    }

    pub fn surface(&self) -> &Surface {
        &self.doc.surface
    }

    pub fn block_len(&self) -> usize {
        self.effective_len
    }

    pub fn patch_spans(&self) -> &[BlockPatchSpan] {
        &self.spans
    }

    /// Resolve block `index` in `O(|patches|)` (typically `0..=3` comparisons)
    /// without allocating or cloning `doc.blocks`.
    pub fn block(&self, index: usize) -> &Block {
        if self.spans.is_empty() {
            return &self.doc.blocks[index];
        }
        let mut delta: isize = 0;
        for span in &self.spans {
            if index < span.effective_range.start {
                let doc_idx = (index as isize - delta) as usize;
                return &self.doc.blocks[doc_idx];
            }
            if index < span.effective_range.end {
                let local = index - span.effective_range.start;
                return &self.reveal.patches[span.patch_idx].blocks[local];
            }
            delta += span.effective_range.len() as isize - span.doc_blocks.len() as isize;
        }
        let doc_idx = (index as isize - delta) as usize;
        &self.doc.blocks[doc_idx]
    }

    /// Binary-search the effective block containing source `line` in `O(log N)`.
    pub fn block_index_for_line(&self, line: usize) -> usize {
        let mut lo = 0usize;
        let mut hi = self.effective_len;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.block(mid).lines().end <= line {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    pub fn marks_in<'a>(&'a self, range: &Range<usize>) -> Cow<'a, [Mark]> {
        if self.reveal.is_empty() {
            return self.doc.marks_in_cow(range);
        }
        let overlaps = self
            .reveal
            .patches
            .iter()
            .any(|p| p.byte_range.start < range.end && p.byte_range.end > range.start);
        if !overlaps {
            return self.doc.marks_in_cow(range);
        }
        let mut out: Vec<Mark> =
            self.doc
                .marks_in_cow(range)
                .iter()
                .filter(|m| {
                    !self.reveal.patches.iter().any(|p| {
                        m.range.start < p.byte_range.end && m.range.end > p.byte_range.start
                    })
                })
                .cloned()
                .collect();
        for p in &self.reveal.patches {
            if p.byte_range.start < range.end && p.byte_range.end > range.start {
                out.extend(
                    p.marks
                        .iter()
                        .filter(|m| m.range.end > range.start && m.range.start < range.end)
                        .cloned(),
                );
            }
        }
        out.sort_by_key(|m| (m.range.start, m.range.end));
        Cow::Owned(out)
    }

    pub fn hidden_in<'a>(&'a self, range: &Range<usize>) -> Cow<'a, [Range<usize>]> {
        if self.reveal.is_empty() {
            return self.doc.hidden_in_cow(range);
        }
        let overlaps = self
            .reveal
            .patches
            .iter()
            .any(|p| p.byte_range.start <= range.end && p.byte_range.end >= range.start);
        if !overlaps {
            return self.doc.hidden_in_cow(range);
        }
        let mut out: Vec<Range<usize>> = self
            .doc
            .hidden_in_cow(range)
            .iter()
            .filter(|r| {
                !self
                    .reveal
                    .patches
                    .iter()
                    .any(|p| r.start <= p.byte_range.end && r.end >= p.byte_range.start)
            })
            .cloned()
            .collect();
        for p in &self.reveal.patches {
            if p.byte_range.start <= range.end && p.byte_range.end >= range.start {
                out.extend(
                    p.hidden
                        .iter()
                        .filter(|r| r.end >= range.start && r.start <= range.end)
                        .cloned(),
                );
            }
        }
        out.sort_by_key(|r| (r.start, r.end));
        Cow::Owned(out)
    }

    pub fn inline_widgets_in<'a>(&'a self, range: &Range<usize>) -> Cow<'a, [InlineWidget]> {
        if self.reveal.is_empty() {
            return self.doc.inline_widgets_in_cow(range);
        }
        let overlaps = self
            .reveal
            .patches
            .iter()
            .any(|p| p.byte_range.start < range.end && p.byte_range.end > range.start);
        if !overlaps {
            return self.doc.inline_widgets_in_cow(range);
        }
        let mut out: Vec<InlineWidget> =
            self.doc
                .inline_widgets_in_cow(range)
                .iter()
                .filter(|w| {
                    !self.reveal.patches.iter().any(|p| {
                        w.range.start < p.byte_range.end && w.range.end > p.byte_range.start
                    })
                })
                .cloned()
                .collect();
        for p in &self.reveal.patches {
            if p.byte_range.start < range.end && p.byte_range.end > range.start {
                out.extend(
                    p.inline_widgets
                        .iter()
                        .filter(|w| w.range.end > range.start && w.range.start < range.end)
                        .cloned(),
                );
            }
        }
        out.sort_by_key(|w| (w.range.start, w.range.end));
        Cow::Owned(out)
    }

    pub fn for_each_underline_in(&self, range: &Range<usize>, mut f: impl FnMut(&Underline)) {
        if self.reveal.is_empty() {
            self.doc.for_each_underline_in(range, f);
            return;
        }
        self.doc.for_each_underline_in(range, |u| {
            let overridden = self
                .reveal
                .patches
                .iter()
                .any(|p| u.range.start < p.byte_range.end && u.range.end > p.byte_range.start);
            if !overridden {
                f(u);
            }
        });
        for p in &self.reveal.patches {
            if p.byte_range.start < range.end && p.byte_range.end > range.start {
                for u in &p.underlines {
                    if u.range.end > range.start && u.range.start < range.end {
                        f(u);
                    }
                }
            }
        }
    }

    pub fn atomic_containing(&self, pos: usize) -> Option<Range<usize>> {
        if !self.reveal.is_empty() {
            for p in &self.reveal.patches {
                if p.byte_range.start <= pos && pos <= p.byte_range.end {
                    return p
                        .atomic
                        .iter()
                        .find(|r| r.start < pos && pos < r.end)
                        .cloned();
                }
            }
        }
        self.doc.atomic_containing_owned(pos)
    }

    /// Materialise a flat `Cow<Decorations>` (zero-cost borrow when `reveal` is
    /// empty and no deferred shift is pending; merged materialized copy
    /// otherwise for tests and legacy callers).
    pub fn as_decorations(&self) -> Cow<'_, Decorations> {
        if self.reveal.is_empty() {
            if !self.doc.has_deferred_shift() {
                return Cow::Borrowed(&self.doc);
            }
            let mut owned = (*self.doc).clone();
            owned.materialize();
            owned.splice = None;
            return Cow::Owned(owned);
        }
        let full = 0..usize::MAX;
        let mut underlines = Vec::new();
        self.for_each_underline_in(&full, |u| underlines.push(u.clone()));
        let delta = self.doc.deferred.delta;
        let atomic_split = self.doc.deferred.atomic_split.min(self.doc.atomic.len());
        let mut atomic: Vec<Range<usize>> = self
            .doc
            .atomic
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if delta == 0 || i < atomic_split {
                    r.clone()
                } else {
                    shift_range_signed(r, delta)
                }
            })
            .filter(|r| {
                !self
                    .reveal
                    .patches
                    .iter()
                    .any(|p| r.start < p.byte_range.end && r.end > p.byte_range.start)
            })
            .collect();
        for p in &self.reveal.patches {
            atomic.extend(p.atomic.iter().cloned());
        }
        atomic.sort_by_key(|r| (r.start, r.end));
        let mut blocks: Vec<Block> = (0..self.block_len())
            .map(|i| self.block(i).clone())
            .collect();
        if self.doc.deferred.blocks_delta != 0 {
            let b_delta = self.doc.deferred.blocks_delta;
            let b_rev = self.doc.deferred.blocks_revision;
            let b_split = self.doc.deferred.blocks_split;
            for (eff_idx, block) in blocks.iter_mut().enumerate() {
                // Only shift doc-layer widgets originating at/after `blocks_split`.
                let mut is_patch = false;
                let mut delta_idx: isize = 0;
                for span in &self.spans {
                    if eff_idx < span.effective_range.start {
                        break;
                    }
                    if eff_idx < span.effective_range.end {
                        is_patch = true;
                        break;
                    }
                    delta_idx +=
                        span.effective_range.len() as isize - span.doc_blocks.len() as isize;
                }
                if !is_patch {
                    let doc_idx = (eff_idx as isize - delta_idx) as usize;
                    if doc_idx >= b_split {
                        block.shift_block_id(b_delta, b_rev);
                    }
                }
            }
        }
        Cow::Owned(Decorations {
            id: next_decorations_id(),
            blocks,
            marks: self.marks_in(&full).into_owned(),
            hidden: self.hidden_in(&full).into_owned(),
            atomic,
            inline_widgets: self.inline_widgets_in(&full).into_owned(),
            underlines,
            surface: self.doc.surface.clone(),
            splice: None,
            deferred: DeferredByteShift::default(),
            lazy_wrapped_from: usize::MAX,
        })
    }
}

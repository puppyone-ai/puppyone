//! Enter on a selected widget shows its source (product
//! `markdownEditingKeymap.ts` `expandSelectedInlineAtom`, the shortcut
//! reference's "revealSource"): a selected image reveals its line's source
//! with the caret in its alt text; a selected formula puts the caret in its
//! TeX. Without this, Enter would replace the widget's source with a line
//! break.
use super::{
    core::{
        plans::Plan,
        state::PreviewState,
        syntax::{Kind, Syntax},
    },
    features,
};
use crate::file_bench::engines::text::{
    selection::Selection,
    state::{EditorState, Transaction},
};

/// The transaction Enter runs on the widget the selection covers exactly
/// (surrounding whitespace aside), if any.
pub(super) fn reveal_selected(
    preview: &mut PreviewState,
    state: &EditorState,
    syntax: &Syntax,
    plans: &[Plan],
) -> Option<Transaction> {
    let doc = &state.doc;
    let s = state.selection;
    if s.is_empty() {
        return None;
    }
    let selected = doc.slice_cow(s.as_range());
    let from = s.from() + (selected.len() - selected.trim_start().len());
    let to = s.to() - (selected.len() - selected.trim_end().len());
    if from >= to {
        return None;
    }
    if let Some(image) = syntax
        .elements_in(from..to)
        .find(|e| e.kind == Kind::Image && e.range == (from..to))
    {
        let first = doc.line_range(doc.line_index(image.range.start)).start;
        let last = doc.line_range(doc.line_index(image.range.end)).end;
        preview.revealed_source = Some(first..last);
        let alt = image.range.start + 2;
        return Some(Transaction::select(Selection::cursor(alt.min(to))));
    }
    if let Some(formula) = syntax
        .elements_in(from..to)
        .find(|e| e.kind == Kind::FeatureInline(features::math::ID) && e.range == (from..to))
    {
        let tex = formula.content.as_ref().map_or(from + 1, |c| c.start);
        return Some(Transaction::select(Selection::cursor(tex)));
    }
    plans.iter().find_map(|plan| {
        let block = plan
            .embed()
            .filter(|e| e.feature == features::math::ID)?
            .model::<features::math::MathBlock>()?;
        (block.range == (from..to))
            .then(|| Transaction::select(Selection::cursor(block.content.start)))
    })
}

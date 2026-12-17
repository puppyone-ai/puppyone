//! End-to-end Markdown pipeline acceptance (`TA-11`, `TA-13`, `TA-14`, `TA-31`,
//! `TA-32`, `TA-33`, `TA-81`, T7): full vs incremental syntax/plans/decorations
//! equivalence, deferred tail splitting & byte shifting, paragraph cache & BlockId
//! stability, feature panic isolation, and seeded random layout invariants.
use super::{blocks, setup};
use crate::{
    file_bench::{
        engines::text::selection::Selection,
        engines::view::{EditorView, bind_keys, extension::config_transaction},
        viewers::markdown::{MarkdownExtension, features::task},
    },
    typography::Scale,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

/// `sections` repetitions of a heading, a paragraph with inline marks, a list,
/// a fenced block and a table: long enough for the pipeline to detach its tail.
fn sectioned_document(sections: usize) -> String {
    (0..sections)
        .map(|i| {
            format!(
                "## Section {i}\n\nParagraph {i} with **bold**, *italic*, `code`, and [link](https://example.com/{i}) text.\n\n- item one {i}\n- [x] task {i}\n\n```rust\nfn s_{i}() {{}}\n```\n\n| A | B |\n| - | - |\n| {i} | val |\n"
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The incremental pipeline (detached tail, deferred byte shift) decorates a
/// document exactly as a fresh parse, compile and decorate of the same text.
fn assert_matches_full_pipeline(
    ext: &MarkdownExtension,
    state: &crate::file_bench::engines::text::state::EditorState,
    label: &str,
) {
    use crate::file_bench::engines::view::{
        decoration::{Block, LayeredDecorations},
        extension::{DecorateInput, EditorExtension},
    };
    use crate::file_bench::viewers::markdown::{
        composition::FEATURES,
        core::{
            decorations::{self, DecorateCx},
            plans,
            presentation::block_rhythm,
            state::PreviewState,
            syntax::Syntax,
        },
        style::MarkdownTheme,
    };
    let theme = MarkdownTheme::resolve(true, Scale::Medium);
    let doc_rc = ext.decorate_document(state, true);
    let rev_rc = ext.decorate_reveal(
        &DecorateInput {
            state,
            focused: true,
            pointer_selecting: false,
            dark: true,
        },
        &doc_rc,
    );
    let layered = LayeredDecorations::new(doc_rc, rev_rc);

    // Fresh ground-truth full parse -> compile -> decorate.
    let full_syntax = Syntax::parse_with(&state.doc, FEATURES);
    let full_plans = plans::compile(&state.doc, &full_syntax, &ext.preview.features, FEATURES);
    let full_rhythm = block_rhythm(&state.doc, &full_syntax, None);
    let full_doc = decorations::decorate(&DecorateCx {
        doc: &state.doc,
        syntax: &full_syntax,
        plans: &full_plans,
        rhythm: &full_rhythm,
        theme: &theme,
        preview: &PreviewState::document_only(ext.preview.features.clone()),
        live: true,
        features: FEATURES,
        assets: None,
        references: None,
        inline_preview: Some(&crate::file_bench::viewers::markdown::composition::preview::PREVIEW),
    });
    let full_rev = decorations::decorate_reveal(
        &full_doc,
        &DecorateCx {
            doc: &state.doc,
            syntax: &full_syntax,
            plans: &full_plans,
            rhythm: &[],
            theme: &theme,
            preview: &ext.preview,
            live: true,
            features: FEATURES,
            assets: None,
            references: None,
            inline_preview: Some(
                &crate::file_bench::viewers::markdown::composition::preview::PREVIEW,
            ),
        },
        state.revision,
    );
    let full_layered =
        LayeredDecorations::new(std::rc::Rc::new(full_doc), std::rc::Rc::new(full_rev));

    // Check viewport-style range queries spanning prefix, edited window, and shifted suffix.
    for probe_line in [
        0,
        5,
        100,
        200,
        state.doc.line_count() / 2,
        state.doc.line_count() - 2,
    ] {
        let r = state
            .doc
            .line_range(probe_line.min(state.doc.line_count() - 1));
        assert_eq!(
            layered.marks_in(&r).as_ref(),
            full_layered.marks_in(&r).as_ref(),
            "{label}: marks_in mismatch at line {probe_line}"
        );
        assert_eq!(
            layered.hidden_in(&r).as_ref(),
            full_layered.hidden_in(&r).as_ref(),
            "{label}: hidden_in mismatch at line {probe_line}"
        );
        let a_iw: Vec<_> = layered
            .inline_widgets_in(&r)
            .iter()
            .map(|w| (w.range.clone(), w.display_text().clone()))
            .collect();
        let b_iw: Vec<_> = full_layered
            .inline_widgets_in(&r)
            .iter()
            .map(|w| (w.range.clone(), w.display_text().clone()))
            .collect();
        assert_eq!(
            a_iw, b_iw,
            "{label}: inline_widgets_in mismatch at line {probe_line}"
        );
        let mid_pos = (r.start + r.end) / 2;
        assert_eq!(
            layered.atomic_containing(mid_pos),
            full_layered.atomic_containing(mid_pos),
            "{label}: atomic_containing mismatch at line {probe_line}"
        );
    }

    // Check full materialised decorations match ground truth 100%.
    let mat = layered.as_decorations();
    let exp = full_layered.as_decorations();
    assert_eq!(mat.blocks.len(), exp.blocks.len(), "{label}: block count");
    for (i, (a, b)) in mat.blocks.iter().zip(&exp.blocks).enumerate() {
        assert_eq!(a.lines(), b.lines(), "{label}: block[{i}] lines");
        assert_eq!(
            matches!(a, Block::Widget { .. }),
            matches!(b, Block::Widget { .. }),
            "{label}: block[{i}] kind"
        );
    }
    assert_same_items(&mat.marks, &exp.marks, &format!("{label}: full marks"));
    assert_same_items(&mat.hidden, &exp.hidden, &format!("{label}: full hidden"));
    assert_same_items(&mat.atomic, &exp.atomic, &format!("{label}: full atomic"));
    assert_eq!(mat.underlines, exp.underlines, "{label}: full underlines");
}

/// One edit through the same path the editor view takes.
/// Fails at the first item where `incremental` and `full` differ, showing
/// only the neighbourhood instead of both whole lists.
fn assert_same_items<T: PartialEq + std::fmt::Debug>(incremental: &[T], full: &[T], label: &str) {
    let Some(at) =
        (0..incremental.len().max(full.len())).find(|&i| incremental.get(i) != full.get(i))
    else {
        return;
    };
    let near = |items: &[T]| {
        let from = at.saturating_sub(2);
        format!(
            "{:?}",
            &items[from.min(items.len())..(at + 3).min(items.len())]
        )
    };
    panic!(
        "{label}: first difference at index {at} (incremental {} items, full {})\n incremental: {}\n        full: {}",
        incremental.len(),
        full.len(),
        near(incremental),
        near(full)
    );
}

fn apply_markdown_edit(
    ext: &mut MarkdownExtension,
    state: &mut crate::file_bench::engines::text::state::EditorState,
    range: std::ops::Range<usize>,
    insert: &str,
    event: crate::file_bench::engines::text::state::UserEvent,
) {
    use crate::file_bench::{
        engines::text::{change::ChangeSet, state::Transaction},
        engines::view::extension::EditorExtension,
    };
    let caret = range.start + insert.len();
    let applied = state
        .apply(Transaction::edit(
            ChangeSet::replace(range, insert),
            Some(Selection::cursor(caret)),
            event,
        ))
        .unwrap();
    ext.prepare_applied(&applied, state);
    let _ = ext.normalize_selection(state);
    ext.applied(&applied, state, true);
}

#[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/pipeline_acceptance.rs"]
mod component_tests;

#[path = "../../../../../../../tests/performance/editor/fuzz/po_file_bench/viewers/markdown/tests/pipeline_acceptance.rs"]
mod perf_fuzz_tests;

//! Markdown in a live `EditorView` (GPUI test platform): typing, two-layer
//! reveal (`TA-11`), first-class `InlineWidget`s (`TA-12`), incremental
//! `HeightMap` & `ParagraphCache` (`TA-13`), stable `BlockId` (`TA-14`),
//! incremental `Syntax` & `Plans` (`TA-31`, `TA-32`), full panic isolation
//! (`TA-33`), per-feature state across undo/redo (`TA-06`, `TA-40`), and
//! read-only transaction filtering (`TA-07`).
#[allow(unused_imports)]
use super::MarkdownExtension;
use crate::{
    file_bench::engines::view::{EditorView, bind_keys},
    typography::Scale,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/tests/math_acceptance.rs"]
    mod math_acceptance;
}

#[path = "."]
mod component_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/block_acceptance.rs"]
    mod block_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/block_move_acceptance.rs"]
    mod block_move_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/clipboard_acceptance.rs"]
    mod clipboard_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/code_isolation_acceptance.rs"]
    mod code_isolation_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/composition_acceptance.rs"]
    mod composition_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/concurrent_edit_acceptance.rs"]
    mod concurrent_edit_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/core_interaction_acceptance.rs"]
    mod core_interaction_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/document_scope_acceptance.rs"]
    mod document_scope_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/editor_view_acceptance.rs"]
    mod editor_view_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/embed_runtime_acceptance.rs"]
    mod embed_runtime_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/hosted_asset_acceptance.rs"]
    mod hosted_asset_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/html_acceptance.rs"]
    mod html_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/html_fragment_targets_acceptance.rs"]
    mod html_fragment_targets_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/html_policy_acceptance.rs"]
    mod html_policy_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/html_presentation_acceptance.rs"]
    mod html_presentation_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/html_run_acceptance.rs"]
    mod html_run_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/inline_acceptance.rs"]
    mod inline_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/inline_html_acceptance.rs"]
    mod inline_html_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/inline_html_break_acceptance.rs"]
    mod inline_html_break_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/linked_image_acceptance.rs"]
    mod linked_image_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/mdx_acceptance.rs"]
    mod mdx_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/media_isolation_acceptance.rs"]
    mod media_isolation_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/projection_acceptance.rs"]
    mod projection_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/reference_refresh_acceptance.rs"]
    mod reference_refresh_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/render_budget_acceptance.rs"]
    mod render_budget_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/scale_and_resize_acceptance.rs"]
    mod scale_and_resize_acceptance;
    mod style_contracts;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/table_inline_acceptance.rs"]
    mod table_inline_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/table_interaction_acceptance.rs"]
    mod table_interaction_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/table_media_acceptance.rs"]
    mod table_media_acceptance;
    #[path = "../../../../../../../tests/regression/editor/component/po_file_bench/viewers/markdown/tests/table_viewport_acceptance.rs"]
    mod table_viewport_acceptance;
    mod viewport_stability;
}

#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../../tests/regression/editor/integration/po_file_bench/viewers/markdown/tests/remote_image_proxy_acceptance.rs"]
    mod remote_image_proxy_acceptance;
    #[path = "../../../../../../../tests/regression/editor/integration/po_file_bench/viewers/markdown/tests/svg_isolation_acceptance.rs"]
    mod svg_isolation_acceptance;
}

mod pipeline_acceptance;

fn setup<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<EditorView>, &'a mut VisualTestContext) {
    setup_with_focus(cx, text, true)
}

fn setup_with_focus<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    focused: bool,
) -> (Entity<EditorView>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
        bind_keys(cx);
    });
    let text = text.to_owned();
    let (view, cx) = cx.add_window_view(move |_, cx| {
        EditorView::new(
            &text,
            Box::new(MarkdownExtension::new(true, Scale::Medium)),
            cx,
        )
    });
    if focused {
        view.update_in(cx, |v, w, cx| v.focus(w, cx));
    }
    cx.run_until_parked();
    (view, cx)
}

fn hidden(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<std::ops::Range<usize>> {
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update(cx, |v, _| v.decorations().hidden.clone())
}

/// The lines each block of the frame shows, widgets as their line ranges.
fn blocks(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Vec<std::ops::Range<usize>> {
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update(cx, |v, _| {
        v.decorations()
            .blocks
            .iter()
            .map(|b| match b {
                crate::file_bench::engines::view::decoration::Block::Line { line, .. } => {
                    *line..*line + 1
                }
                crate::file_bench::engines::view::decoration::Block::Widget { lines, .. } => {
                    lines.clone()
                }
            })
            .collect()
    })
}

//! HTML blocks and inline HTML (product `features/html`): tokenization lives in
//! [`tokenizer`], strict authored nesting in [`structure`], profile sanitization
//! in [`sanitize`], block model/plan/widget in [`block`], inline HTML in [`inline`],
//! and GPUI surface rendering in [`render`].
pub mod block;
pub mod inline;
pub mod render;
pub mod run;
pub mod sanitize;
pub mod structure;
pub mod tokenizer;

pub use block::{HtmlBlock, HtmlState, RenderDeferred, ShowSource};

use crate::file_bench::{
    viewers::markdown::core::{
        decorations::{BlockDecoration, InlineDecoration, LineDecoration},
        features::{CompileCx, MarkdownFeature, WidgetFactoryCx},
        plans::{BlockEmbed, Plan},
        state::PreviewState,
        syntax::{Element, Kind, Syntax},
    },
    engines::text::{
        buffer::Buffer,
        selection::Selection,
        state::{EditorState, Transaction},
    },
    engines::view::{command::Command, widget::BlockWidget},
};
use block::HtmlBlockWidget;
use std::{ops::Range, rc::Rc};

pub struct HtmlFeature;
pub static FEATURE: HtmlFeature = HtmlFeature;
pub const ID: &str = "html";

impl MarkdownFeature for HtmlFeature {
    fn id(&self) -> &'static str {
        ID
    }

    fn collect_range(
        &self,
        doc: &Buffer,
        syntax: &Syntax,
        window: Range<usize>,
        out: &mut Vec<Element>,
    ) {
        inline::collect_range(doc, syntax, window, out);
    }

    fn compile_blocks(&self, cx: &CompileCx, out: &mut Vec<Plan>) {
        block::compile_blocks(cx, out);
    }

    fn semantic_kinds(&self) -> &'static [Kind] {
        &[Kind::HtmlRun]
    }

    fn compile_element(&self, index: usize, element: &Element, cx: &CompileCx) -> Option<Plan> {
        run::compile(index, element, cx)
    }

    fn decorate_line(&self, cx: &mut LineDecoration) {
        run::decorate_line(cx);
    }

    fn decorate_inline_content(&self, cx: &mut InlineDecoration) {
        run::decorate_inline(cx);
    }

    fn block_widget(
        &self,
        embed: &BlockEmbed,
        cx: &WidgetFactoryCx,
    ) -> Option<Rc<dyn BlockWidget>> {
        let block = embed.model::<HtmlBlock>()?;
        let deferred = block.deferred
            && !cx
                .state
                .get::<HtmlState>(ID)
                .is_some_and(|s| s.activated(block.range.start));
        let nodes = match &block.embed {
            Some(_) => Vec::new(),
            None => match structure::parse(&block.html) {
                structure::Parsed::Complete(nodes) => nodes,
                _ => return None,
            },
        };
        Some(Rc::new(HtmlBlockWidget {
            range: block.range.clone(),
            nodes,
            embed: block.embed.clone(),
            theme: cx.theme.clone(),
            assets: cx.assets.cloned(),
            deferred,
        }))
    }

    /// The block is one caret position while it renders.
    fn decorate_block(&self, embed: &BlockEmbed, cx: &mut BlockDecoration) {
        if let Some(block) = embed.model::<HtmlBlock>() {
            cx.atomic(block.range.clone());
        }
    }

    fn view_command(
        &self,
        command: &Command,
        preview: &mut PreviewState,
        state: &EditorState,
    ) -> Option<Transaction> {
        if let Some(RenderDeferred(at)) = command.payload::<RenderDeferred>() {
            preview
                .state_mut::<HtmlState>(ID)
                .activate(*at, state.revision);
            return Some(Transaction::select(state.selection));
        }
        let ShowSource(range) = command.payload::<ShowSource>()?;
        let range = state.doc.clamp_range(range.clone());
        let caret = state
            .doc
            .clamp(range.start.saturating_add(1).min(range.end));
        preview.revealed_source = Some(range);
        Some(Transaction::select(Selection::cursor(caret)))
    }
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/features/html/mod.rs"]
mod unit_tests;

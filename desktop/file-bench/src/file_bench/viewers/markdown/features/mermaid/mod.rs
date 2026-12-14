//! Mermaid (product `features/mermaid`, `TA-40`): a fence labelled `mermaid` or
//! `mmd` shows its diagram, drawn through [`crate::file_bench::viewers::markdown::platform::brokers::render`].
//! Model & budget classification live in [`model`], plan compilation in [`plan`],
//! pane state in [`state`], viewport scaling in [`viewport`], and UI in [`controls`]/[`widget`].
mod controls;
pub mod model;
pub mod plan;
pub mod state;
pub mod viewport;
#[cfg(test)]
pub(crate) mod widget;
#[cfg(not(test))]
mod widget;

pub use model::{MermaidBlock, is_mermaid};
pub use state::{DiagramView, MermaidState};

use crate::file_bench::{
    viewers::markdown::{
        core::{
            decorations::BlockDecoration,
            features::{CommandCx, CompileCx, MarkdownFeature, WidgetFactoryCx},
            plans::{BlockEmbed, Plan},
            state::PreviewState,
        },
        shared::fence::fence_delimiter_ranges,
    },
    engines::text::{
        selection::Selection,
        state::{EditorState, Transaction},
    },
    engines::view::{command::Command, widget::BlockWidget},
};
use std::rc::Rc;
use widget::MermaidBlockWidget;

pub struct MermaidFeature;
pub static FEATURE: MermaidFeature = MermaidFeature;
pub const ID: &str = "mermaid";

/// The widget's commands: zoom, Render, and ShowSource change the pane's view;
/// Edit and Done move the caret into and out of the block.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Action {
    Zoom {
        at: usize,
        percent: u16,
    },
    Activate {
        at: usize,
    },
    ShowSource {
        start: usize,
        end: usize,
        caret: usize,
    },
    Edit {
        at: usize,
    },
    Done {
        at: usize,
    },
}

impl MarkdownFeature for MermaidFeature {
    fn id(&self) -> &'static str {
        ID
    }

    fn compile_blocks(&self, cx: &CompileCx, out: &mut Vec<Plan>) {
        plan::compile_blocks(cx, out);
    }

    fn block_widget(
        &self,
        embed: &BlockEmbed,
        cx: &WidgetFactoryCx,
    ) -> Option<Rc<dyn BlockWidget>> {
        let block = embed.model::<MermaidBlock>()?;
        let view = cx
            .feature_state::<MermaidState>(ID)
            .map_or_else(DiagramView::default, |s| s.get(block.range.start));
        Some(Rc::new(MermaidBlockWidget::new(block, cx.theme, view)))
    }

    fn decorate_block(&self, embed: &BlockEmbed, cx: &mut BlockDecoration) {
        if let Some(block) = embed.model::<MermaidBlock>() {
            let (open, close) = fence_delimiter_ranges(&block.range, &block.code);
            cx.atomic(open);
            cx.atomic(close);
        }
    }

    fn command(&self, command: &Command, cx: &CommandCx) -> Option<Transaction> {
        match command.payload::<Action>()? {
            Action::Edit { at } => {
                let block = plan::block_at(cx, *at)?;
                Some(Transaction::select(Selection::cursor(block.code.end)))
            }
            Action::Done { at } => {
                let block = plan::block_at(cx, *at)?;
                let doc_len = cx.state.doc.len();
                let target = if block.range.end < doc_len {
                    (block.range.end + 1).min(doc_len)
                } else if block.range.start > 0 {
                    block.range.start - 1
                } else {
                    block.range.end
                };
                Some(Transaction::select(Selection::cursor(target)))
            }
            _ => None,
        }
    }

    fn view_command(
        &self,
        command: &Command,
        preview: &mut PreviewState,
        state: &EditorState,
    ) -> Option<Transaction> {
        let rev = state.revision;
        match *command.payload::<Action>()? {
            Action::Zoom { at, percent } => {
                preview
                    .state_mut::<MermaidState>(ID)
                    .update(at, rev, |v| v.zoom = Some(percent));
                Some(Transaction::select(state.selection))
            }
            Action::Activate { at } => {
                preview
                    .state_mut::<MermaidState>(ID)
                    .update(at, rev, |v| v.activated = true);
                Some(Transaction::select(state.selection))
            }
            Action::ShowSource { start, end, caret } => {
                let len = state.doc.len();
                preview.revealed_source = Some(start.min(len)..end.min(len));
                Some(Transaction::select(Selection::cursor(caret.min(len))))
            }
            Action::Edit { .. } | Action::Done { .. } => None,
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/features/mermaid/mod.rs"]
mod unit_tests;

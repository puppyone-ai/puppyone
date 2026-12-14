//! Video (product `features/video`): an Obsidian `![[clip.mp4]]` embed alone
//! on its line is a player, its alias the title or `640x360` its size. Model
//! lives in [`model`], plan compilation in [`plan`], widget in [`widget`], and
//! `WebHost` media pooling in [`crate::file_bench::viewers::markdown::platform::brokers::embed`].
pub mod model;
pub mod plan;
mod widget;

pub use model::{ShowSource, VideoBlock};

use crate::file_bench::{
    viewers::markdown::core::{
        decorations::BlockDecoration,
        features::{CompileCx, MarkdownFeature, WidgetFactoryCx},
        plans::{BlockEmbed, Plan},
        state::PreviewState,
    },
    engines::text::{
        selection::Selection,
        state::{EditorState, Transaction},
    },
    engines::view::{command::Command, widget::BlockWidget},
};
use std::{path::Path, rc::Rc};
use widget::VideoBlockWidget;

pub struct VideoFeature;
pub static FEATURE: VideoFeature = VideoFeature;
pub const ID: &str = "video";

impl MarkdownFeature for VideoFeature {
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
        let block = embed.model::<VideoBlock>()?;
        let document = cx.assets.map(|a| a.document.clone()).unwrap_or_default();
        // Workspace files only: the engine never reaches past the project.
        let path = model::resolve_workspace_video(Path::new(&document), &block.href, cx.references);
        Some(Rc::new(VideoBlockWidget::new(
            block.clone(),
            path,
            cx.assets.cloned(),
            cx.theme,
        )))
    }

    /// The embed is one caret stop while the player shows.
    fn decorate_block(&self, embed: &BlockEmbed, cx: &mut BlockDecoration) {
        if let Some(block) = embed.model::<VideoBlock>() {
            cx.atomic(block.range.clone());
        }
    }

    fn view_command(
        &self,
        command: &Command,
        preview: &mut PreviewState,
        state: &EditorState,
    ) -> Option<Transaction> {
        let ShowSource(range) = command.payload::<ShowSource>()?;
        let len = state.doc.len();
        preview.revealed_source = Some(range.start.min(len)..range.end.min(len));
        Some(Transaction::select(Selection::cursor(range.start.min(len))))
    }
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/features/video/mod.rs"]
mod unit_tests;

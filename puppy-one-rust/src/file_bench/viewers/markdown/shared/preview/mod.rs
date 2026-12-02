//! Isolated Markdown / HTML fragment preview port (`shared/preview`, `MA-07`,
//! `MA-12`, `R6`, `R13`).
//!
//! Implemented in `composition::preview` so features such as MDX `<Tabs>` can
//! render nested Markdown panels without importing `features::html::render`
//! directly. Panel height is measured synchronously by `EditorElement` via
//! `BlockLayout::Auto` (`layout_as_root`), so this port stays purely declarative.
use crate::file_bench::{
    viewers::markdown::style::MarkdownTheme,
    registry::DocumentAssets,
    engines::view::{render::RenderCx, widget::BlockId},
};
use gpui::AnyElement;
use std::path::Path;

/// Renders an isolated Markdown fragment into a GPUI element.
pub trait InlinePreview: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    fn render_markdown(
        &self,
        source: &str,
        width: f32,
        document: &Path,
        block_id: BlockId,
        block_offset: usize,
        theme: &MarkdownTheme,
        assets: Option<&DocumentAssets>,
        render: &mut RenderCx,
    ) -> AnyElement;
}

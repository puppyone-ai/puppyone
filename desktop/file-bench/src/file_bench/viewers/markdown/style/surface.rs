//! The editor surface (`.markdown-codemirror-editor`, `.cm-content`): the
//! reading rail, its gutter, selection and caret.
use crate::file_bench::{
    tokens::{Tokens, over},
    engines::view::style::Edges,
};
use gpui::{Rgba, SharedString};

#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceStyle {
    /// `--po-md-surface-background`.
    pub background: Rgba,
    /// `--po-markdown-editor-text-width`: the reading rail.
    pub text_width: f32,
    /// `--po-markdown-editor-gutter-min`: the rail's minimum inset.
    pub gutter: f32,
    /// `.cm-scroller { scrollbar-gutter: stable both-edges }`, measured by
    /// Chromium on the reference platform (not part of the block inset).
    pub scrollbar_gutter: f32,
    /// Optional vertical insets for narrow-drawer presentation; when `None`,
    /// top and bottom follow `gutter`.
    pub top_inset: Option<f32>,
    pub bottom_inset: Option<f32>,
    /// `text-selection.css`: the Markdown selection tints pre-composited
    /// over `--po-canvas`, so overlapping line fragments paint no seams.
    pub selection: Rgba,
    pub selection_inactive: Rgba,
    /// `.cm-content { caret-color: var(--po-text) }`.
    pub caret: Rgba,
    /// The document's language (`lang`), once the editor resolved it.
    pub language: Option<SharedString>,
}

impl SurfaceStyle {
    pub fn resolve(t: &Tokens, _size: f32) -> Self {
        Self {
            background: t.md.surface_background,
            text_width: t.text_width,
            gutter: t.gutter_min,
            scrollbar_gutter: t.scrollbar_gutter,
            top_inset: None,
            bottom_inset: None,
            selection: over(t.md.selection_bg, t.style.canvas),
            selection_inactive: over(
                t.md.selection_inactive_bg,
                t.style.canvas,
            ),
            caret: t.style.text,
            language: None,
        }
    }

    /// `.cm-content` insets.
    pub fn insets(&self) -> Edges {
        Edges::new(
            self.top_inset.unwrap_or(self.gutter),
            self.gutter + self.scrollbar_gutter,
            self.bottom_inset.unwrap_or(self.gutter),
            self.gutter + self.scrollbar_gutter,
        )
    }
}

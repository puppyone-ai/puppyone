//! The Markdown document as a drop target (`MarkdownCodeMirrorEditor`'s
//! `dropRegistration`): a dragged image goes in at a block boundary; any
//! other workspace file goes in as a link where the pointer is.
use super::{
    features::image::drop,
    image_drop::{self, Insert},
};
use crate::file_bench::{
    engines::view::EditorView,
    registry::{DocumentDrop, DropKind},
};
use gpui::{App, Entity, Pixels, Point};

/// `dropRegistration`: the editor viewport of an editable Markdown document.
pub(super) struct ImageDropTarget {
    pub(super) editor: Entity<EditorView>,
}

fn insert(kind: DropKind) -> Insert {
    match kind {
        DropKind::Image => Insert::Block,
        DropKind::Link => Insert::Inline,
    }
}

impl DocumentDrop for ImageDropTarget {
    fn contains(&self, at: Point<Pixels>, cx: &App) -> bool {
        let view = self.editor.read(cx);
        !view.read_only() && view.layout().is_some_and(|l| l.bounds.contains(&at))
    }

    fn preview_insert(&self, at: Point<Pixels>, kind: DropKind, cx: &mut App) -> bool {
        self.editor.update(cx, |view, cx| {
            image_drop::preview(view, at, insert(kind), cx)
        })
    }

    fn clear_insert_preview(&self, cx: &mut App) {
        self.editor.update(cx, image_drop::clear);
    }

    fn capture_insert(&self, at: Point<Pixels>, kind: DropKind, cx: &mut App) -> Option<usize> {
        self.editor.update(cx, |view, cx| {
            image_drop::capture(view, at, insert(kind), cx)
        })
    }

    fn insert_image(
        &self,
        position: usize,
        document: &str,
        image: &str,
        name: &str,
        cx: &mut App,
    ) -> bool {
        let Some(destination) = drop::relative_destination(document, image) else {
            return false;
        };
        let snippet = drop::image_snippet(&drop::escape_destination(&destination), name);
        self.editor.update(cx, |view, cx| {
            image_drop::insert(view, position, &snippet, cx)
        })
    }

    fn insert_link(&self, position: usize, document: &str, target: &str, cx: &mut App) -> bool {
        self.editor.update(cx, |view, cx| {
            image_drop::insert_link(view, position, document, target, cx)
        })
    }
}

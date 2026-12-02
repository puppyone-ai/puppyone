//! A run filling its lines, drawn by the HTML surface in place of their text.
use super::super::{render::Surface, sanitize::Node};
use crate::file_bench::{
    viewers::markdown::style::MarkdownTheme,
    registry::DocumentAssets,
    engines::view::widget::{BlockLayout, LineEmbed, WidgetCx},
};
use gpui::{prelude::*, *};
use std::{ops::Range, path::Path};

/// A run filling its lines, drawn by the HTML surface in place of their
/// text; a click outside its links and controls puts the caret on its edge,
/// which reveals its source.
pub(super) struct RunEmbed {
    pub range: Range<usize>,
    pub nodes: Vec<Node>,
    pub theme: MarkdownTheme,
    pub assets: Option<DocumentAssets>,
}

impl LineEmbed for RunEmbed {
    fn render(&self, cx: &mut WidgetCx) -> BlockLayout {
        let width = cx.width;
        let block_id = cx.block_id;
        let document = self
            .assets
            .as_ref()
            .map(|a| a.document.clone())
            .unwrap_or_default();
        let view = cx.render.view.clone();
        let content = Surface::new(
            &self.theme,
            Path::new(&document),
            self.assets.as_ref(),
            view.clone(),
            block_id,
            self.range.start,
            cx.render,
        )
        .render(&self.nodes, width);
        let caret = self.range.start;
        let element = div()
            .id(cx.id("md-html-run"))
            .debug_selector(|| "md-html-run".into())
            .relative()
            .w(px(width))
            .child(content)
            .on_mouse_down(MouseButton::Left, move |_, window, app| {
                let _ = view.update(app, |v, app| {
                    v.focus(window, app);
                    v.set_selection(
                        crate::file_bench::engines::text::selection::Selection::cursor(caret),
                        app,
                    );
                });
            })
            .into_any_element();
        BlockLayout::auto(element)
    }
}

/// A continuation line of a run drawn on its first line: it takes no room.
pub(super) struct Collapsed;

impl LineEmbed for Collapsed {
    fn render(&self, _: &mut WidgetCx) -> BlockLayout {
        BlockLayout::fixed(div().into_any_element(), 0.)
    }
}

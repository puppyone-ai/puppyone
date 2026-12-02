//! `.cm-md-html-widget`: the rendered surface in `.cm-md-html-widget-content`
//! (the block radius and rings) with the toolbar's source toggle. Uses
//! `features::html::render::Surface` and shared widget chrome (`ring`,
//! `source_toggle`).
use super::{
    super::{ID, render::Surface, sanitize},
    model::{RenderDeferred, ShowSource},
};
use crate::file_bench::{
    viewers::markdown::{
        platform::brokers::embed as embed_broker,
        shared::widgets::{ring, source_toggle::source_toggle},
        style::MarkdownTheme,
    },
    registry::DocumentAssets,
    engines::view::{
        command::Command,
        widget::{BlockLayout, BlockWidget, WidgetCx},
    },
};
use gpui::{prelude::*, *};
use std::{ops::Range, path::Path};

pub struct HtmlBlockWidget {
    pub range: Range<usize>,
    pub nodes: Vec<sanitize::Node>,
    pub theme: MarkdownTheme,
    pub assets: Option<DocumentAssets>,
    /// A web embed's page, in place of the surface.
    pub embed: Option<String>,
    /// A card asks before the surface renders (a block over the rich budget).
    pub deferred: bool,
}

impl BlockWidget for HtmlBlockWidget {
    fn render(&self, cx: &mut WidgetCx) -> BlockLayout {
        let width = cx.width;
        let block_id = cx.block_id;
        let document = self
            .assets
            .as_ref()
            .map(|a| a.document.clone())
            .unwrap_or_default();
        let view = cx.render.view.clone();
        let content = match &self.embed {
            None if self.deferred => deferred_card(
                cx.id("md-html-render"),
                self.range.start,
                self.theme.dark,
                cx.sender(),
            ),
            Some(href) => embed_broker::render_web_embed(
                &view,
                self.range.start,
                href,
                width,
                &self.theme,
                cx.render.window,
                cx.render.app,
            ),
            None => Surface::new(
                &self.theme,
                Path::new(&document),
                self.assets.as_ref(),
                view,
                block_id,
                self.range.start,
                cx.render,
            )
            .render(&self.nodes, width),
        };
        let b = &self.theme.block;
        let state = cx.state;
        let frame = if state.selected {
            ring::fill_ring(b.radius, b.ring_width, b.selected_ring)
        } else if state.focus_within() {
            ring::fill_ring(b.radius, b.ring_width, b.hover_ring)
        } else {
            let hover = b.hover_ring;
            ring::fill_outline(b.radius, b.ring_width)
                .group_hover("md-html-widget", move |s| s.border_color(hover))
        };
        let hovered =
            cx.render
                .window
                .use_keyed_state(cx.id("md-html-hovered"), cx.render.app, |_, _| false);
        let is_hovered = *hovered.read(cx.render.app);
        let visible = state.focus_within() || state.selected || is_hovered;
        let toggle = source_toggle(
            cx.id("md-html-source"),
            "md-html-widget",
            width,
            self.theme.dark,
            visible,
            cx.sender(),
            Command::new(ID, ShowSource(self.range.clone())),
        );
        let owner_view = cx.render.view.clone();
        let widget = div()
            .id(cx.id("md-html-box"))
            .relative()
            .w(px(width))
            .group("md-html-widget")
            .rounded(px(b.radius))
            .on_hover(move |&now, _, app| {
                let changed = hovered.update(app, |h, _| {
                    if *h != now {
                        *h = now;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    let _ = owner_view.update(app, |_, cx| cx.notify());
                }
            })
            .child(div().w_full().child(content))
            .child(frame)
            .child(toggle);
        BlockLayout::auto(widget.into_any_element())
    }
}

/// `createDeferredHtmlPlaceholder`: the paused preview's card and its
/// `Render preview` button.
fn deferred_card(
    id: ElementId,
    at: usize,
    dark: bool,
    send: crate::file_bench::engines::view::widget::CommandSender,
) -> AnyElement {
    let app = crate::theme::Theme::new(dark);
    let ty = crate::theme::ty().ui;
    div()
        .debug_selector(|| "md-html-deferred".into())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .px(px(12.))
        .py(px(10.))
        .text_size(px(ty.meta))
        .text_color(app.muted)
        .child("Large HTML preview is paused.")
        .child(
            div()
                .id(id)
                .debug_selector(|| "md-html-deferred-load".into())
                .h(px(24.))
                .px(px(9.))
                .rounded(px(5.))
                .border_1()
                .border_color(crate::theme::mix(app.divider, app.muted, 0.96))
                .text_size(px(ty.caption))
                .font_weight(FontWeight(650.))
                .line_height(px(22.))
                .cursor(crate::theme::clickable_cursor())
                .hover(|d| d.bg(app.control_hover).text_color(app.text))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    send(Command::new(ID, RenderDeferred(at)), window, cx);
                })
                .child("Render preview"),
        )
        .into_any_element()
}

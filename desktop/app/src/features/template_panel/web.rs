//! The consent and stop controls belong to the application. A package supplies
//! only a URL. Neither the grant nor the browser is part of a restored tab.
use super::*;
use crate::{
    file_bench::viewers::web::WebFrame,
    platform::webview::Content,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, tooltip},
    },
};
use gpui_kit::base::{h_flex, v_flex};
use po_ui_templates::surface::{Node, Slot};
use url::Url;

pub(super) struct Page {
    url: Url,
    frame: Entity<WebFrame>,
}

impl PanelView {
    fn current_url(&self, cx: &App) -> Option<Url> {
        let skin = self.catalog.read(cx).panel(&self.package, &self.panel)?;
        skin.panels
            .get(&self.panel)?
            .root
            .find(Slot::WebView)?
            .webview_url()
    }

    pub(super) fn reconcile_page(&mut self, cx: &App) {
        if let Some(page) = &self.page
            && self.current_url(cx).as_ref() != Some(&page.url)
        {
            self.page = None;
        }
    }

    fn open_page(&mut self, url: &Url, cx: &mut Context<Self>) {
        // A click may arrive after an appearance change or a hot reload.
        if !self.presented || self.current_url(cx).as_ref() != Some(url) {
            return;
        }
        let dark = cx.palette().dark;
        let frame = cx.new(|_| WebFrame::new(Some(Content::same_origin_page(url)), dark));
        self.page = Some(Page {
            url: url.clone(),
            frame,
        });
        cx.notify();
    }

    pub(super) fn web_view(&self, n: &Node, cx: &mut Context<Self>) -> AnyElement {
        let Some(url) = n.webview_url() else {
            return div().into_any_element();
        };
        let palette = cx.palette();
        let origin = url.origin().ascii_serialization();
        let body = n
            .paint
            .apply(
                v_flex().flex_1().min_h_0().min_w_0().overflow_hidden(),
                false,
            )
            .debug_selector(|| "panel-webview".into());
        let label = div()
            .id("webview-origin")
            .text_color(palette.text)
            .tooltip(tooltip(url.to_string()))
            .child(origin);
        let Some(page) = self
            .page
            .as_ref()
            .filter(|p| self.presented && p.url == url)
        else {
            return body
                .child(
                    v_flex()
                        .size_full()
                        .bg(palette.canvas)
                        .items_center()
                        .justify_center()
                        .p_3()
                        .gap_2()
                        .child(label.text_center().max_w_full())
                        .child(
                            Button::new("panel-web-load")
                                .debug_selector(|| "panel-web-load".into())
                                .variant(ButtonVariant::FilledPrimary)
                                .label(t("workbench.panel.loadWebsite"))
                                .on_click(cx.listener(move |s, _, _, cx| s.open_page(&url, cx))),
                        ),
                )
                .into_any_element();
        };
        body.child(
            h_flex()
                .w_full()
                .flex_shrink_0()
                .px_2()
                .py_1()
                .gap_1()
                .bg(palette.canvas)
                .child(label.min_w_0().flex_1().truncate())
                .child(
                    Button::new("panel-web-reload")
                        .debug_selector(|| "panel-web-reload".into())
                        .variant(ButtonVariant::Ghost)
                        .icon("refresh-cw")
                        .tooltip(t("fileMode.html.reload"))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(page) = s.page.as_ref().filter(|p| p.url == url) {
                                page.frame.update(cx, |frame, cx| {
                                    if frame.is_resident() {
                                        frame.reload();
                                    } else {
                                        frame
                                            .set_content(Some(Content::same_origin_page(&url)), cx);
                                    }
                                });
                            }
                        })),
                )
                .child(
                    Button::new("panel-web-stop")
                        .debug_selector(|| "panel-web-stop".into())
                        .variant(ButtonVariant::Ghost)
                        .icon("x")
                        .tooltip(t("workbench.panel.stopWebsite"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.page = None;
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .debug_selector(|| "panel-web-frame".into())
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(page.frame.clone()),
        )
        .into_any_element()
    }
}

//! Embedded Right Sidebar web preview pane (`Surface::Browser`) for ADE View:
//! clicking any `http://` or `https://` link chip in Chat opens the page right
//! inside the Right Sidebar using the shared native `WebFrame` engine, with a
//! clean 40px toolbar (`Back`, URL pill with full-URL tooltip, `Reload`, and
//! `Open in external browser`).
use crate::theme::visuals;
use crate::{
    file_bench::viewers::web::{WebFallbackAction, WebFrame},
    localization::t as tr,
    platform::webview::Content,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Icon, tooltip},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

/// Events emitted by [`BrowserPane`] to its hosting [`super::ContextDrawer`].
pub(super) enum BrowserPaneEvent {
    Close,
}

/// Live web preview pane hosted inside ADE View's Right Sidebar.
pub(super) struct BrowserPane {
    pub(super) skin: std::sync::Arc<crate::features::ui_templates::Skin>,
    url: Option<String>,
    frame: Entity<WebFrame>,
}

impl EventEmitter<BrowserPaneEvent> for BrowserPane {}

impl BrowserPane {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let dark = cx.palette().dark;
        let frame = cx.new(|_| WebFrame::new(None, dark));
        Self {
            url: None,
            frame,
            skin: crate::features::ui_templates::official(),
        }
    }

    /// Loads `url` (`http://` or `https://`) in the embedded WebView.
    pub fn open(&mut self, url: String, cx: &mut Context<Self>) {
        let open_external_url = url.clone();
        let content = Content::live_url(url.clone());
        self.frame.update(cx, |frame, cx| {
            frame.set_fallback_actions(vec![WebFallbackAction::custom(
                "browser-pane-open-external",
                "native.web.openInBrowser",
                move |_, cx| cx.open_url(&open_external_url),
            )]);
            frame.set_content(Some(content), cx);
        });
        self.url = Some(url);
        cx.notify();
    }

    #[cfg(test)]
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    fn display_url(url: &str) -> String {
        let Ok(parsed) = url::Url::parse(url) else {
            return url.to_owned();
        };
        let host = parsed.host_str().unwrap_or(url);
        let host = host.strip_prefix("www.").unwrap_or(host);
        let authority = match parsed.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        };
        let path = parsed.path().trim_end_matches('/');
        if path.is_empty() {
            authority
        } else {
            format!("{authority}{path}")
        }
    }
}

impl Render for BrowserPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawer_metrics = visuals::drawer();
        let t = cx.palette();
        let colors = t.drawer_colors();
        let hover_bg = colors.browser_hover;
        let back_fg = colors.browser_back;
        let url_str = self.url.clone().unwrap_or_default();
        let display = Self::display_url(&url_str);
        let external_url = url_str.clone();
        let icon_btn = |id: &'static str, icon: &'static str, tip: Option<SharedString>| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .size(px(drawer_metrics.controls.button))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(visuals::corners().button))
                .text_color(t.muted)
                .cursor(theme::navigation_cursor())
                .hover(move |s| s.bg(hover_bg).text_color(t.text))
                .when_some(tip, |d, tip| d.tooltip(tooltip(tip)))
                .child(
                    Icon::new(icon)
                        .with_size(px(drawer_metrics.controls.small_icon))
                        .stroke(drawer_metrics.lines.emphasis),
                )
        };

        use po_ui_templates::surface::{Region, Slot};
        let buttons = [
            (
                Slot::Back,
                (h_flex()
                    .id("context-browser-back")
                    .debug_selector(|| "context-browser-back".into())
                    .flex_shrink_0()
                    .h(px(drawer_metrics.controls.button))
                    .px(px(visuals::spacing().inline))
                    .gap(px(visuals::spacing().tight))
                    .items_center()
                    .rounded(px(visuals::corners().button))
                    .text_color(back_fg)
                    .cursor(theme::navigation_cursor())
                    .hover(move |s| s.bg(hover_bg).text_color(t.text))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(BrowserPaneEvent::Close)))
                    .child(
                        Icon::new("arrow-left")
                            .with_size(px(drawer_metrics.controls.secondary_icon))
                            .stroke(drawer_metrics.lines.back),
                    )
                    .child(
                        div()
                            .text_size(px(theme::ty().left.meta))
                            .line_height(px(theme::ty().right.caption_line_height))
                            .font_weight(FontWeight::MEDIUM)
                            .child(tr("puppytwo.inspector.files")),
                    ))
                .into_any_element(),
            ),
            (
                Slot::UrlLabel,
                (h_flex()
                    .id("context-browser-url")
                    .debug_selector(|| "context-browser-url".into())
                    .flex_1()
                    .min_w_0()
                    .h(px(drawer_metrics.controls.button))
                    .px(px(visuals::spacing().normal))
                    .gap(px(visuals::spacing().inline))
                    .items_center()
                    .rounded(px(visuals::corners().button))
                    .bg(t.sidebar)
                    .tooltip(tooltip(url_str.clone()))
                    .child(
                        Icon::new("globe-2")
                            .with_size(px(drawer_metrics.controls.browser_link))
                            .stroke(drawer_metrics.lines.emphasis)
                            .color(t.subtle),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::ty().right.code))
                            .line_height(px(theme::ty().left.line_height))
                            .text_color(t.muted)
                            .child(display),
                    ))
                .into_any_element(),
            ),
            (
                Slot::Reload,
                (icon_btn("context-browser-reload", "refresh-cw", None).on_click(cx.listener(
                    |s, _, _, cx| {
                        s.frame.update(cx, |frame, _| frame.reload());
                    },
                )))
                .into_any_element(),
            ),
            (
                Slot::OpenExternal,
                (icon_btn(
                    "context-browser-open-external",
                    "external-link",
                    Some(tr("native.web.openInBrowser").into()),
                )
                .on_click(move |_, _, cx| {
                    if !external_url.is_empty() {
                        cx.open_url(&external_url);
                    }
                }))
                .into_any_element(),
            ),
        ];
        if self.skin.custom(Region::Browser).is_some() {
            return self
                .skin
                .page(
                    Region::Browser,
                    buttons
                        .into_iter()
                        .chain([(Slot::BrowserViewport, self.frame.clone().into_any_element())]),
                )
                .id("context-browser-pane")
                .debug_selector(|| "context-browser-pane".into());
        }
        let toolbar = h_flex()
            .id("context-browser-bar")
            .debug_selector(|| "context-browser-bar".into())
            .w_full()
            .h(px(drawer_metrics.controls.browser_bar))
            .flex_shrink_0()
            .px(px(visuals::spacing().normal))
            .gap(px(visuals::spacing().inline))
            .items_center()
            .bg(t.canvas)
            .border_b_1()
            .border_color(t.divider)
            .children(buttons.into_iter().map(|(_, e)| e));

        v_flex()
            .id("context-browser-pane")
            .debug_selector(|| "context-browser-pane".into())
            .size_full()
            .bg(t.canvas)
            .child(toolbar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.frame.clone()),
            )
    }
}

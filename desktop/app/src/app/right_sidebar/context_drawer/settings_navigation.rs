//! Shared, fixed return bar for the computer overview and its Appearance page.
use super::{ContextDrawer, ContextDrawerEvent, SettingsPage, Surface};
use crate::{
    localization::t as tr,
    theme::{self, visuals},
    ui::{appearance::ActiveAppearance, components::Icon},
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

impl ContextDrawer {
    /// Keep the return control visible while either settings page scrolls,
    /// including when a template supplies its own drawer header.
    pub(super) fn render_computer_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let (page, target) = self.settings_navigation.expect("settings navigation");
        let appearance = page != SettingsPage::Overview;
        let body = if appearance {
            self.render_computer_appearance(&self.resolve_computer(cx), cx)
        } else {
            self.render_settings_overview(cx)
        };
        v_flex()
            .size_full()
            .child(self.settings_navigation_bar(appearance, target, cx))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn settings_navigation_bar(
        &self,
        appearance: bool,
        target: Option<Surface>,
        cx: &mut Context<Self>,
    ) -> Div {
        let drawer_metrics = visuals::drawer();
        let t = cx.palette();
        let ty = theme::ty();
        let colors = t.drawer_colors();
        let (bar_id, back_id, title) = if appearance {
            (
                "inspector-appearance-bar",
                "inspector-appearance-back",
                tr("settings.appearance.title"),
            )
        } else {
            (
                "inspector-settings-bar",
                "inspector-settings-back",
                tr("puppytwo.computer.openSettings"),
            )
        };
        let back_label = match target {
            Some(Surface::ComputerSettings) => tr("puppytwo.inspector.settings"),
            Some(Surface::Files) => tr("puppytwo.inspector.files"),
            None => tr("puppytwo.inspector.chat"),
            Some(Surface::Browser) => tr("puppytwo.inspector.browser"),
            Some(Surface::Preview) => tr("puppytwo.inspector.preview"),
            Some(Surface::Screen) => tr("puppytwo.inspector.screen"),
            Some(Surface::Git) => tr("puppytwo.inspector.changes"),
            Some(Surface::CloudHistory) => tr("puppytwo.inspector.history"),
            _ => tr("ade.files.back"),
        };
        let back_fg = t.muted;
        let tint = t.hover;
        let sep_color = colors.preview_separator;
        h_flex()
            .debug_selector(move || bar_id.into())
            .w_full()
            .h(px(drawer_metrics.settings.preview))
            .flex_shrink_0()
            .px(px(visuals::spacing().normal))
            .gap(px(visuals::spacing().inline))
            .items_center()
            .bg(t.auxiliary())
            .border_b_1()
            .border_color(t.divider)
            .child(
                h_flex()
                    .id(back_id)
                    .debug_selector(move || back_id.into())
                    .flex_shrink_0()
                    .h(px(drawer_metrics.controls.button))
                    .pl(px(visuals::spacing().tight))
                    .pr(px(visuals::spacing().normal))
                    .gap(px(visuals::spacing().tight))
                    .items_center()
                    .rounded(px(visuals::corners().field))
                    .text_size(px(ty.left.content))
                    .line_height(px(ty.left.line_height))
                    .text_color(back_fg)
                    .cursor(theme::navigation_cursor())
                    .hover(move |s| s.bg(tint).text_color(t.text))
                    .on_click(
                        cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::BackFromSettings)),
                    )
                    .child(
                        Icon::new("chevron-left")
                            .with_size(px(drawer_metrics.controls.small_icon))
                            .stroke(drawer_metrics.lines.settings)
                            .color(back_fg),
                    )
                    .child(back_label),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(ty.left.content))
                    .line_height(px(ty.left.line_height))
                    .text_color(sep_color)
                    .child("/"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(ty.left.content))
                    .line_height(px(ty.left.line_height))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(title),
            )
    }
}

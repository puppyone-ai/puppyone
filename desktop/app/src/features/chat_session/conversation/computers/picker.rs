//! Both composers open the same resource menu. Keep the popup out of the
//! layout so typing @ doesn't move the input or reflow the transcript.
use super::{DraftComputer, Pick, mention, rows};
use crate::agent::contract::dto::PromptMention;
use crate::features::chat_session::AgentTheme;
use crate::features::{flags, hosts};
use crate::localization::t;
use crate::theme;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::base::{POPUP_PRIORITY, h_flex, v_flex};
use gpui_kit::component::Sizable as _;

fn empty_message(local: bool, filtered: bool, cx: &App) -> &'static str {
    if !local || !flags::host_devices_available(cx) {
        t("agent.computer.localOnly")
    } else if let Some(key) = hosts::catalog_notice(cx) {
        t(key)
    } else if filtered {
        t("agent.computer.noMatch")
    } else {
        t("agent.computer.empty")
    }
}

impl DraftComputer {
    pub(crate) fn wrap(
        &self,
        editor: AnyElement,
        picker: Option<AnyElement>,
        below: bool,
    ) -> AnyElement {
        let Some(picker) = picker else {
            return editor;
        };
        if self.selected.is_some() && !self.menu {
            return v_flex()
                .w_full()
                .min_w_0()
                .gap(px(6.))
                .child(picker)
                .child(editor)
                .into_any_element();
        }
        let (corner, offset) = if below {
            (Anchor::TopLeft, 6.)
        } else {
            (Anchor::BottomLeft, -6.)
        };
        div()
            .w_full()
            .relative()
            .child(editor)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .when(below, |d| d.bottom_0())
                    .when(!below, |d| d.top_0())
                    .child(
                        deferred(
                            anchored()
                                .anchor(corner)
                                .offset(point(px(0.), px(offset)))
                                .snap_to_window_with_margin(px(8.))
                                .child(picker),
                        )
                        .with_priority(POPUP_PRIORITY),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn picker<V: 'static>(
        &self,
        text: &str,
        files: &[PromptMention],
        local: bool,
        a: &AgentTheme,
        cx: &mut Context<V>,
        action: impl Fn(&mut V, Pick, &mut Window, &mut Context<V>) + Clone + 'static,
    ) -> Option<AnyElement> {
        let range = mention(text, files);
        let typed = range.as_ref().map(|r| &text[r.start + 1..r.end]);
        let selected = !self.menu && self.selected.is_some();
        if !self.menu && !selected && (typed.is_none() || typed == self.text_only.as_deref()) {
            return None;
        }
        let mut options = if local { rows(cx) } else { Vec::new() };
        let filtered = !options.is_empty();
        if selected {
            options.retain(|r| r.choice() == self.selected);
        } else if !self.menu {
            let query = typed?.to_lowercase();
            let partial = range?.end == text.len();
            options.retain(|r| {
                r.alias.eq_ignore_ascii_case(&query)
                    || (partial && r.alias.to_lowercase().starts_with(&query))
            });
            if !partial && (query.is_empty() || options.is_empty()) {
                return None;
            }
        }
        let hover = a.row_hover;
        let menu = self.menu;
        let dismiss = action.clone();
        let title = if selected {
            if options.is_empty() {
                t("agent.computer.unavailable")
            } else {
                t("agent.computer.selected")
            }
        } else if options.is_empty() {
            t("puppytwo.sidebar.computers")
        } else {
            t("agent.computer.select")
        };
        let mut panel = v_flex()
            .id("computer-picker")
            .debug_selector(|| "computer-picker".into())
            .occlude()
            .when(selected, |p| p.w_full())
            .when(!selected, |p| p.w(px(352.)).shadow_md())
            .p(px(6.))
            .gap(px(2.))
            .rounded(px(8.))
            .border_1()
            .border_color(a.border_subtle)
            .bg(a.composer_surface)
            .text_size(px(theme::ty().left.meta))
            .text_color(a.text_muted);
        if menu {
            let attach = action.clone();
            panel = panel
                .child(
                    h_flex()
                        .id("computer-attach-files")
                        .debug_selector(|| "computer-attach-files".into())
                        .gap(px(8.))
                        .px(px(6.))
                        .py(px(6.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .text_color(a.text)
                        .child(
                            Icon::new("paperclip")
                                .with_size(px(15.))
                                .color(a.text_muted),
                        )
                        .child(t("agent.reference.addFromComputer"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            attach(this, Pick::Attach, window, cx)
                        })),
                )
                .child(div().h(px(1.)).mx(px(6.)).bg(a.border_subtle));
        }
        panel = panel.child(
            h_flex()
                .justify_between()
                .gap(px(6.))
                .pl(px(6.))
                .child(div().min_w_0().child(title))
                .child(
                    div()
                        .id("computer-as-text")
                        .debug_selector(|| "computer-as-text".into())
                        .flex_shrink_0()
                        .cursor_pointer()
                        .rounded(px(4.))
                        .px(px(6.))
                        .py(px(4.))
                        .hover(move |s| s.bg(hover))
                        .child(if menu {
                            t("native.window.close")
                        } else {
                            t("agent.computer.textOnly")
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            dismiss(this, Pick::Dismiss, window, cx)
                        })),
                ),
        );
        if !selected && options.is_empty() {
            panel = panel.child(
                div()
                    .px(px(6.))
                    .py(px(4.))
                    .whitespace_normal()
                    .debug_selector(|| "computer-empty".into())
                    .child(empty_message(local, filtered, cx)),
            );
        }
        let mut list = v_flex()
            .id("computer-choices")
            .max_h(px(164.))
            .overflow_y_scroll();
        for (index, row) in options.into_iter().enumerate() {
            let choice = row.choice();
            let label = h_flex()
                .min_w_0()
                .gap(px(8.))
                .px(px(6.))
                .py(px(5.))
                .child(Icon::new("monitor").with_size(px(15.)).color(a.text_muted))
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .child(div().truncate().text_color(a.text).child(row.label))
                        .when_some(row.target.err(), |d, reason| {
                            d.child(
                                div()
                                    .debug_selector(|| "computer-disabled".into())
                                    .whitespace_normal()
                                    .child(reason),
                            )
                        }),
                );
            list = if let Some(choice) = choice
                && !selected
            {
                let choose = action.clone();
                list.child(
                    label
                        .id(("select-computer", index))
                        .debug_selector(move || format!("select-computer-{index}"))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            choose(this, Pick::Choose(choice.clone()), window, cx)
                        })),
                )
            } else {
                list.child(label)
            };
        }
        Some(panel.child(list).into_any_element())
    }
}

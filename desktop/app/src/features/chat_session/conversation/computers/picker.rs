//! Both composers open the same resource menu. Keep the popup out of the
//! layout so typing @ doesn't move the input or reflow the transcript.
use super::{DraftComputer, Pick, mention, rows};
use crate::agent::contract::dto::PromptMention;
use crate::features::chat_session::AgentTheme;
use crate::features::{flags, hosts};
use crate::localization::t;
use crate::theme;
use crate::ui::components::{ComputerMark, Icon, peer_identity};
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
            options.retain(|r| self.selected.as_ref().is_some_and(|c| r.contains(c)));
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
        let close = action.clone();
        let dismiss = div()
            .id("close-computer-picker")
            .debug_selector(|| "computer-as-text".into())
            .cursor_pointer()
            .rounded(px(4.))
            .p(px(4.))
            .hover(move |s| s.bg(hover))
            .child(Icon::new("x").with_size(px(13.)).color(a.text_muted))
            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                cx.stop_propagation();
                close(this, Pick::Dismiss, w, cx)
            }));
        if let Some(choice) = self.selected.as_ref().filter(|_| selected) {
            let peer = options.first();
            return Some(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(7.))
                    .px(px(6.))
                    .text_color(a.text_muted)
                    .text_size(px(theme::ty().left.meta))
                    .when_some(peer, |d, p| d.child(mark(p)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(if peer.is_some() {
                                format!("{} · {}", choice.label, t("hosts.tools.terminal"))
                            } else {
                                t("agent.computer.unavailable").to_owned()
                            }),
                    )
                    .child(dismiss)
                    .into_any_element(),
            );
        }
        let mut panel = v_flex()
            .id("computer-picker")
            .debug_selector(|| "computer-picker".into())
            .occlude()
            .w(px(248.))
            .p(px(5.))
            .rounded(px(10.))
            .shadow_md()
            .border_1()
            .border_color(a.border_subtle)
            .bg(a.composer_surface)
            .text_size(px(theme::ty().left.content))
            .text_color(a.text);
        if let Some(browser) = &self.browser {
            let back = action.clone();
            let peer = self.peer.clone();
            let browser = browser.clone();
            let view = browser.read(cx);
            let header = view.title();
            return Some(
                panel
                    .child(
                        h_flex()
                            .w_full()
                            .child(
                                item()
                                    .flex_1()
                                    .min_w_0()
                                    .id("file-back")
                                    .debug_selector(|| "file-back".into())
                                    .cursor_pointer()
                                    .hover(move |d| d.bg(hover))
                                    .child(icon("chevron-left", a))
                                    .child(div().min_w_0().truncate().child(header))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        if !browser.update(cx, |b, cx| b.up(cx)) {
                                            back(this, Pick::Peer(peer.clone()), w, cx)
                                        }
                                    })),
                            )
                            .child(dismiss),
                    )
                    .child(divider(a))
                    .child(self.browser.as_ref()?.clone())
                    .into_any_element(),
            );
        }
        let mut list = v_flex()
            .w_full()
            .id("computer-choices")
            .max_h(px(222.))
            .overflow_y_scroll();
        if let Some(peer) = self
            .peer
            .as_ref()
            .and_then(|id| options.iter().find(|p| p.id == *id))
        {
            let back = action.clone();
            panel = panel
                .child(
                    h_flex()
                        .w_full()
                        .child(
                            item()
                                .id("computer-back")
                                .debug_selector(|| "computer-back".into())
                                .cursor_pointer()
                                .hover(move |d| d.bg(hover))
                                .flex_1()
                                .min_w_0()
                                .child(icon("chevron-left", a))
                                .child(mark(peer))
                                .child(div().min_w_0().truncate().child(peer.label.clone()))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    back(this, Pick::Peer(None), w, cx)
                                })),
                        )
                        .child(dismiss),
                )
                .child(divider(a));
            if peer.folders.is_empty() {
                list = list.child(hint(
                    peer.status.unwrap_or_else(|| t("agent.computer.noFolders")),
                    a,
                ));
            }
            for (i, folder) in peer.folders.iter().enumerate() {
                if let Some(choice) = folder.command.clone() {
                    let choose = action.clone();
                    list = list.child(
                        item()
                            .id(("select-computer", i))
                            .debug_selector(move || format!("select-computer-{i}"))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .child(icon("terminal", a))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .child(folder.name.clone()),
                            )
                            .child(tag(t("hosts.tools.terminal"), a))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                choose(this, Pick::Choose(choice.clone()), w, cx)
                            })),
                    );
                }
                if let Some(root) = hosts::AttachmentRoot::capture(&peer.id, &folder.id, cx) {
                    let open = action.clone();
                    list = list.child(
                        item()
                            .id(("browse-computer", i))
                            .debug_selector(move || format!("browse-computer-{i}"))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .child(icon("folder-open", a))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .child(folder.name.clone()),
                            )
                            .child(tag(t("puppytwo.inspector.files"), a))
                            .child(icon("chevron-right", a))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                open(this, Pick::Browse(root.clone()), w, cx)
                            })),
                    );
                }
            }
        } else {
            if self.menu {
                let attach = action.clone();
                panel = panel.child(
                    h_flex()
                        .w_full()
                        .child(
                            item()
                                .id("computer-attach-files")
                                .debug_selector(|| "computer-attach-files".into())
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .hover(move |d| d.bg(hover))
                                .child(icon("paperclip", a))
                                .child(div().truncate().child(t("agent.computer.files")))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    attach(this, Pick::Attach, w, cx)
                                })),
                        )
                        .child(dismiss),
                );
                if !options.is_empty() {
                    panel = panel.child(divider(a));
                }
            } else {
                panel = panel.child(
                    h_flex()
                        .h(px(25.))
                        .pl(px(8.))
                        .justify_between()
                        .child(tag(t("puppytwo.sidebar.computers"), a))
                        .child(dismiss),
                );
            }
            if options.is_empty() && !self.menu {
                list = list.child(hint(empty_message(local, filtered, cx), a));
            }
            for (i, peer) in options.into_iter().enumerate() {
                let row = item()
                    .id(("computer-peer", i))
                    .debug_selector(move || format!("computer-peer-{i}"))
                    .child(mark(&peer))
                    .child(div().min_w_0().flex_1().truncate().child(peer.label));
                list = if let Some(status) = peer.status {
                    list.child(
                        row.opacity(0.65)
                            .child(tag(status, a).debug_selector(|| "computer-disabled".into())),
                    )
                } else {
                    let open = action.clone();
                    list.child(
                        row.cursor_pointer()
                            .hover(move |d| d.bg(hover))
                            .child(icon("chevron-right", a))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                open(this, Pick::Peer(Some(peer.id.clone())), w, cx)
                            })),
                    )
                };
            }
        }
        Some(panel.child(list).into_any_element())
    }
}

fn mark(peer: &super::Peer) -> ComputerMark {
    ComputerMark::from_identity(&peer_identity(&peer.platform, &peer.label)).size(16.)
}

pub(super) fn item() -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .h(px(32.))
        .px(px(8.))
        .gap(px(8.))
        .rounded(px(6.))
}
pub(super) fn icon(name: &'static str, a: &AgentTheme) -> Icon {
    Icon::new(name)
        .with_size(px(if name.starts_with("chevron-") {
            12.
        } else {
            16.
        }))
        .color(a.text_muted)
}
fn tag(text: &'static str, a: &AgentTheme) -> Div {
    div()
        .flex_shrink_0()
        .text_size(px(theme::ty().left.meta))
        .text_color(a.text_muted)
        .child(text)
}
fn divider(a: &AgentTheme) -> Div {
    div().h(px(1.)).my(px(4.)).mx(px(7.)).bg(a.border_subtle)
}
pub(super) fn hint(text: &'static str, a: &AgentTheme) -> Div {
    div()
        .debug_selector(|| "computer-empty".into())
        .p(px(8.))
        .text_size(px(theme::ty().left.meta))
        .text_color(a.text_muted)
        .whitespace_normal()
        .child(text)
}

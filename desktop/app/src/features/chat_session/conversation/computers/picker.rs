//! Both composers open the same resource menu. Keep the popup out of the
//! layout so typing @ doesn't move the input or reflow the transcript.
use super::{DraftComputer, Pick, rows};
use crate::features::chat_session::AgentTheme;
use crate::features::{flags, hosts};
use crate::localization::t;
use crate::theme;
use crate::ui::components::{ComputerMark, Icon, peer_identity};
use crate::ui::form_input::TextInput;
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

use gpui_kit::base::input::{Enter, Escape, IndentInline, MoveDown, MoveUp};
use std::rc::Rc;
enum MenuKey {
    Up,
    Down,
    Accept,
    Dismiss,
}
type KeyHandler = Rc<dyn Fn(&MenuKey, &mut Window, &mut App)>;
pub(crate) struct Popup {
    body: AnyElement,
    keys: KeyHandler,
}
impl super::Peer {
    fn pick(&self) -> Pick {
        let mut targets = self.folders.iter().filter_map(|f| f.command.as_ref());
        if let Some(one) = targets.next()
            && targets.next().is_none()
        {
            Pick::Choose(one.clone())
        } else {
            Pick::Peer(Some(self.id.clone()))
        }
    }
}
impl DraftComputer {
    pub(crate) fn wrap(
        &self,
        editor: AnyElement,
        picker: Option<Popup>,
        below: bool,
    ) -> AnyElement {
        let Some(picker) = picker else {
            return editor;
        };
        let (corner, offset) = if below {
            (Anchor::TopLeft, 6.)
        } else {
            (Anchor::BottomLeft, -6.)
        };
        let accept = picker.keys.clone();
        let indent = picker.keys.clone();
        let up = picker.keys.clone();
        let down = picker.keys.clone();
        let dismiss = picker.keys;
        div()
            .w_full()
            .relative()
            .capture_action(move |e: &Enter, w, cx| {
                if !e.shift && !e.secondary {
                    accept(&MenuKey::Accept, w, cx)
                }
            })
            .capture_action(move |_: &IndentInline, w, cx| indent(&MenuKey::Accept, w, cx))
            .capture_action(move |_: &MoveUp, w, cx| up(&MenuKey::Up, w, cx))
            .capture_action(move |_: &MoveDown, w, cx| down(&MenuKey::Down, w, cx))
            .capture_action(move |_: &Escape, w, cx| dismiss(&MenuKey::Dismiss, w, cx))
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
                                .child(picker.body),
                        )
                        .with_priority(POPUP_PRIORITY),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn picker<V: 'static>(
        &self,
        text: &str,
        input: Entity<TextInput>,
        local: bool,
        a: &AgentTheme,
        cx: &mut Context<V>,
        action: impl Fn(&mut V, Pick, &mut Window, &mut Context<V>) + Clone + 'static,
    ) -> Option<Popup> {
        if !self.changing && self.query.is_none() {
            return None;
        }
        let mut options = if local { rows(cx) } else { Vec::new() };
        let filtered = !options.is_empty();
        if let Some(range) = self.query.clone() {
            let query = text.get(range)?.strip_prefix('@')?.to_lowercase();
            options.retain(|r| r.alias.to_lowercase().starts_with(&query));
        }
        let entries: Vec<_> = options
            .iter()
            .enumerate()
            .filter(|(_, p)| p.status.is_none() && self.peer.is_none())
            .map(|(i, p)| (i, p.pick()))
            .collect();
        let cursor = self.highlighted.min(entries.len().saturating_sub(1));
        let active = entries.get(cursor).map(|(i, _)| *i);
        let handle = action.clone();
        let keys: KeyHandler = Rc::new(cx.listener(move |this, key: &MenuKey, w, cx| {
            if input.update(cx, |i, cx| i.composing(w, cx)) {
                return;
            }
            let count = entries.len();
            let choice = match key {
                MenuKey::Dismiss => Pick::Dismiss,
                MenuKey::Up if count > 0 => Pick::Highlight((cursor + count - 1) % count),
                MenuKey::Down if count > 0 => Pick::Highlight((cursor + 1) % count),
                MenuKey::Accept if count > 0 => entries[cursor].1.clone(),
                _ => return,
            };
            w.prevent_default();
            cx.stop_propagation();
            handle(this, choice, w, cx);
        }));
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
        let mut panel = v_flex()
            .id("computer-picker")
            .debug_selector(|| "computer-picker".into())
            .on_mouse_down_out(cx.listener({
                let dismiss = action.clone();
                move |this, _, w, cx| dismiss(this, Pick::Dismiss, w, cx)
            }))
            .occlude()
            .w(px(228.))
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
            return Some(Popup {
                keys,
                body: panel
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
            });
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
            if options.is_empty() {
                list = list.child(hint(empty_message(local, filtered, cx), a));
            }
            for (i, peer) in options.into_iter().enumerate() {
                let pick = peer.pick();
                let row = item()
                    .id(("computer-peer", i))
                    .debug_selector(move || format!("computer-peer-{i}"))
                    .when(active == Some(i), |r| r.bg(hover))
                    .child(mark(&peer))
                    .child(div().min_w_0().flex_1().truncate().child(peer.label));
                list = if let Some(status) = peer.status {
                    list.child(
                        row.opacity(0.65)
                            .child(tag(status, a).debug_selector(|| "computer-disabled".into())),
                    )
                } else {
                    let open = action.clone();
                    let more = action.clone();
                    let id = peer.id.clone();
                    list.child(
                        row.cursor_pointer()
                            .hover(move |d| d.bg(hover))
                            .child(
                                div()
                                    .id(("computer-folders", i))
                                    .debug_selector(move || format!("computer-folders-{i}"))
                                    .size(px(22.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .hover(move |s| s.bg(hover))
                                    .child(icon("chevron-right", a))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        cx.stop_propagation();
                                        more(this, Pick::Peer(Some(id.clone())), w, cx)
                                    })),
                            )
                            .on_click(
                                cx.listener(move |this, _, w, cx| open(this, pick.clone(), w, cx)),
                            ),
                    )
                };
            }
        }
        Some(Popup {
            keys,
            body: panel.child(list).into_any_element(),
        })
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

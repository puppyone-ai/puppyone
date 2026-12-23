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

use gpui_kit::base::input::{Enter, Escape, IndentInline, MoveDown, MoveLeft, MoveRight, MoveUp};
use std::{cell::Cell, rc::Rc};
pub(super) enum MenuKey {
    Up,
    Down,
    Accept,
    Dismiss,
    Back,
    Expand,
}
type KeyHandler = Rc<dyn Fn(&MenuKey, &mut Window, &mut App)>;
pub(crate) struct Popup {
    body: AnyElement,
    keys: KeyHandler,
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
        let back = picker.keys.clone();
        let expand = picker.keys.clone();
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
            .capture_action(move |_: &MoveLeft, w, cx| back(&MenuKey::Back, w, cx))
            .capture_action(move |_: &MoveRight, w, cx| expand(&MenuKey::Expand, w, cx))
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
        if !self.menu_open() {
            return None;
        }
        let mut options = if local { rows(cx) } else { Vec::new() };
        let filtered = !options.is_empty();
        if let Some(range) = self.query.clone() {
            let query = text.get(range)?.strip_prefix('@')?.to_lowercase();
            options.retain(|r| {
                r.alias.to_lowercase().contains(&query) || r.label.to_lowercase().contains(&query)
            });
        }
        let peer = self
            .peer
            .as_ref()
            .and_then(|id| options.iter().find(|p| p.id == *id));
        // Keyboard and mouse consume the exact same actions. Disabled rows
        // keep their visual position but never take keyboard focus.
        let mut entries = Vec::new();
        let mut folders = Vec::new();
        if let Some(peer) = peer {
            for (i, folder) in peer.folders.iter().enumerate() {
                if let Some(target) = &folder.command {
                    entries.push((folders.len(), Pick::Choose(peer.choice(Some(target)))));
                    folders.push((i, folder));
                }
                if !folder.id.starts_with("device:")
                    && let Some(root) = hosts::AttachmentRoot::capture(&peer.id, &folder.id, cx)
                {
                    entries.push((folders.len(), Pick::Browse(root)));
                    folders.push((i, folder));
                }
            }
        } else {
            for (i, p) in options
                .iter()
                .enumerate()
                .filter(|(_, p)| p.status.is_none())
            {
                entries.push((i, Pick::Choose(p.choice(None))));
            }
        }
        let cursor = self.highlighted.min(entries.len().saturating_sub(1));
        let active = entries.get(cursor).map(|(i, _)| *i);
        let cursor = Cell::new(cursor);
        let scroll = self.scroll.clone();
        let nested = peer.is_some();
        let browser = self.browser.clone();
        let parent = self.peer.clone();
        let handle = action.clone();
        let actions = entries.clone();
        let keys: KeyHandler = Rc::new(cx.listener(move |this, key: &MenuKey, w, cx| {
            if input.update(cx, |i, cx| i.composing(w, cx)) {
                return;
            }
            if matches!(key, MenuKey::Back) && !nested {
                handle(this, Pick::Dismiss, w, cx);
                return;
            }
            w.prevent_default();
            cx.stop_propagation();
            if let Some(browser) = &browser
                && !matches!(key, MenuKey::Dismiss)
            {
                if !browser.update(cx, |view, cx| view.navigate(key, cx)) {
                    handle(this, Pick::Peer(parent.clone()), w, cx);
                }
                return;
            }
            let count = actions.len();
            let choice = match key {
                MenuKey::Dismiss => Pick::Dismiss,
                MenuKey::Back => Pick::Peer(None),
                _ if count == 0 => return,
                MenuKey::Up | MenuKey::Down => {
                    // Several physical key events can land before a paint.
                    let step = if matches!(key, MenuKey::Up) {
                        count - 1
                    } else {
                        1
                    };
                    let to = (cursor.get() + step) % count;
                    cursor.set(to);
                    scroll.scroll_to_item(actions[to].0);
                    Pick::Highlight(to)
                }
                MenuKey::Accept => actions[cursor.get()].1.clone(),
                MenuKey::Expand => match &actions[cursor.get()].1 {
                    Pick::Choose(choice) if !nested => Pick::Peer(Some(choice.device.clone())),
                    Pick::Browse(root) => Pick::Browse(root.clone()),
                    _ => return,
                },
            };
            handle(this, choice, w, cx);
        }));
        let selected = highlight(a);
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
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        if let Some(peer) = peer {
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
            for ((i, folder), (index, pick)) in folders.into_iter().zip(entries) {
                let shell = matches!(&pick, Pick::Choose(_));
                let kind = if shell {
                    "select-computer"
                } else {
                    "browse-computer"
                };
                let choose = action.clone();
                list = list.child(
                    item()
                        .id((kind, i))
                        .debug_selector(move || format!("{kind}-{i}"))
                        .cursor_pointer()
                        .when(active == Some(index), |r| r.bg(selected))
                        .when(active != Some(index), |r| r.hover(move |s| s.bg(hover)))
                        .child(icon(if shell { "terminal" } else { "folder-open" }, a))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(folder.name.clone()),
                        )
                        .child(tag(
                            t(if shell {
                                "hosts.tools.terminal"
                            } else {
                                "puppytwo.inspector.files"
                            }),
                            a,
                        ))
                        .when(!shell, |r| r.child(icon("chevron-right", a)))
                        .on_click(
                            cx.listener(move |this, _, w, cx| choose(this, pick.clone(), w, cx)),
                        ),
                );
            }
        } else {
            if options.is_empty() {
                list = list.child(hint(empty_message(local, filtered, cx), a));
            }
            let mut choices = entries.into_iter();
            for (i, peer) in options.into_iter().enumerate() {
                let row = item()
                    .id(("computer-peer", i))
                    .debug_selector(move || format!("computer-peer-{i}"))
                    .when(active == Some(i), |r| r.bg(selected))
                    .child(mark(&peer))
                    .child(div().min_w_0().flex_1().truncate().child(peer.label));
                list = if let Some(status) = peer.status {
                    list.child(
                        row.opacity(0.65)
                            .child(tag(status, a).debug_selector(|| "computer-disabled".into())),
                    )
                } else {
                    let (_, pick) = choices.next()?;
                    let open = action.clone();
                    let more = action.clone();
                    let id = peer.id.clone();
                    list.child(
                        row.cursor_pointer()
                            .when(peer.folders.iter().all(|f| f.command.is_none()), |r| {
                                r.child(tag(t("agent.computer.textOnly"), a))
                            })
                            .when(
                                peer.folders.iter().any(|f| f.id.starts_with("device:")),
                                |r| r.child(tag(t("hosts.exec.computer"), a)),
                            )
                            .when(active != Some(i), |r| r.hover(move |d| d.bg(hover)))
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

pub(super) fn highlight(a: &AgentTheme) -> Rgba {
    theme::alpha(a.accent, theme::visuals::tints().mention_selected)
}

impl super::UnifiedChatConversation {
    pub(in crate::features::chat_session::conversation) fn computer_footer(
        &self,
        editor: AnyElement,
        state: &super::UnifiedSessionState,
        a: &AgentTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.computer.selected.is_some() || !super::local(state) {
            return editor;
        }
        let mut chip = h_flex()
            .id("chat-computer")
            .debug_selector(|| "chat-computer".into())
            .gap(px(5.))
            .px(px(7.))
            .h(px(24.))
            .rounded(px(6.))
            .bg(a.row_hover)
            .text_color(a.text_muted)
            .max_w_full()
            .text_size(px(12.));
        if state.computer_failed {
            chip = chip
                .child(t("agent.computer.unavailable"))
                .child(t("ade.newMachine.retry"))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, _| this.session.reload_chat_computer()));
        } else if let Some(saved) = &state.chat_computer {
            let same_account = hosts::saved_account_key(cx).as_ref() == Some(&saved.account);
            let peer = rows(cx).into_iter().find(|p| {
                p.account == saved.account
                    && p.id == saved.device
                    && p.registration == saved.registration
            });
            if let Some(p) = &peer {
                chip = chip.child(mark(p));
            }
            let label = if same_account {
                format!("@{}", saved.alias)
            } else {
                t("agent.computer.unavailable").into()
            };
            chip = chip.child(div().min_w_0().truncate().child(label));
            if same_account && peer.as_ref().and_then(|p| p.restore(saved)).is_none() {
                chip = chip.child(
                    peer.and_then(|p| p.status)
                        .unwrap_or_else(|| t("agent.computer.unavailable")),
                );
            }
            if !state.running() && !state.submitting && !state.computer_pending {
                let expected = saved.clone();
                chip = chip.child(
                    div()
                        .id("remove-chat-computer")
                        .debug_selector(|| "remove-chat-computer".into())
                        .aria_label(t("native.chatApps.remove"))
                        .cursor_pointer()
                        .p(px(3.))
                        .child(Icon::new("x").with_size(px(12.)).color(a.text_muted))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.session.remove_chat_computer(&expected);
                        })),
                );
            }
        } else {
            return editor;
        }
        v_flex()
            .w_full()
            .min_w_0()
            .gap(px(5.))
            .items_start()
            .child(chip)
            .child(editor)
            .into_any_element()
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

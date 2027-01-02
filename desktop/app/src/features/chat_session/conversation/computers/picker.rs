//! Both composers open the same resource menu. Keep the popup out of the
//! layout so typing @ doesn't move the input or reflow the transcript.
use super::{DraftComputer, Pick, rows};
use crate::agent::contract::session_port::ChatComputer;
use crate::features::chat_session::AgentTheme;
use crate::features::{computers, flags};
use crate::localization::t;
use crate::theme;
use crate::ui::components::{ComputerMark, Icon, peer_identity};
use crate::ui::form_input::TextInput;
use gpui::{prelude::*, *};
use gpui_kit::base::{POPUP_PRIORITY, h_flex, v_flex};
use gpui_kit::component::Sizable as _;

fn empty_message(local: bool, filtered: bool, cx: &App) -> &'static str {
    if !local || !flags::personal_computers_available(cx) {
        t("agent.computer.localOnly")
    } else if let Some(key) = computers::catalog_notice(cx) {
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
        (text, saved): (&str, &[ChatComputer]),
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
        let added = |p: &super::Peer| {
            saved.iter().any(|s| p.restore(s).is_some())
                || self.selected.iter().any(|c| p.contains(c))
        };
        options.sort_by_key(|peer| {
            (
                peer.status.is_some(),
                added(peer) || peer.folders.iter().all(|f| f.apps.is_none()),
            )
        });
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
                if folder.apps.is_some() {
                    entries.push((folders.len(), Pick::Choose(peer.choice())));
                    folders.push((i, folder));
                } else if let Some(root) = computers::AttachmentRoot::capture(&peer.id, &folder.id, cx)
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
                let choice = p.choice();
                let pick = if choice.targets.is_empty() || added(p) {
                    Pick::Peer(Some(p.id.clone()))
                } else {
                    Pick::Choose(choice)
                };
                entries.push((i, pick));
            }
        }
        let entries_were_empty = entries.is_empty();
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
                    Pick::Peer(peer) => Pick::Peer(peer.clone()),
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
            .w(px(286.))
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
            if peer.status.is_none() && peer.folders.iter().all(|f| f.apps.is_none()) {
                list = list.child(hint(t("agent.computer.needsApps"), a));
            } else if peer.folders.is_empty() {
                list = list.child(hint(
                    peer.status.unwrap_or_else(|| t("agent.computer.noFolders")),
                    a,
                ));
            }
            for ((i, folder), (index, pick)) in folders.into_iter().zip(entries) {
                let apps = matches!(&pick, Pick::Choose(_));
                let kind = if apps {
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
                        .child(icon(if apps { "layers" } else { "folder-open" }, a))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(folder.name.clone()),
                        )
                        .when(!apps, |r| {
                            r.child(tag(t("puppytwo.inspector.files"), a))
                                .child(icon("chevron-right", a))
                        })
                        .on_click(
                            cx.listener(move |this, _, w, cx| choose(this, pick.clone(), w, cx)),
                        ),
                );
            }
        } else {
            if options.is_empty() {
                list = list.child(hint(empty_message(local, filtered, cx), a));
            }
            for (i, peer) in options.into_iter().enumerate() {
                let attached = added(&peer);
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
                    let (_, pick) = entries.iter().find(|(idx, _)| *idx == i)?.clone();
                    let open = action.clone();
                    let more = action.clone();
                    let id = peer.id.clone();
                    list.child(
                        row.cursor_pointer()
                            .when(attached, |r| r.child(tag(t("agent.computer.added"), a)))
                            .when(
                                !attached && peer.folders.iter().all(|f| f.apps.is_none()),
                                |r| r.child(tag(t("agent.computer.denied"), a)),
                            )
                            .when(
                                !attached
                                    && peer.folders.iter().any(|f| f.apps.is_some()),
                                |r| r.child(tag(t("agent.computer.apps"), a)),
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
            body: panel
                .child(list)
                .when(local && !entries_were_empty, |p| {
                    p.child(divider(a))
                        .child(hint(t("agent.computer.explain"), a))
                })
                .into_any_element(),
        })
    }
}

pub(super) fn highlight(a: &AgentTheme) -> Rgba {
    theme::alpha(a.accent, theme::visuals::tints().mention_selected)
}

/// Only explicit selections take up space beside the permission picker.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ComputerBar {
    automatic: Option<bool>,
    selections: Vec<(ChatComputer, bool)>,
    busy: bool,
    failed: bool,
}

#[derive(Debug)]
pub enum ComputerAction {
    Open(String),
    Remove(ChatComputer),
    ToggleScope,
    Retry,
}

impl DraftComputer {
    pub(crate) fn bar(&self, state: Option<&super::UnifiedSessionState>) -> ComputerBar {
        if state.is_some_and(|s| !super::local(s)) {
            return ComputerBar::default();
        }
        let saved = state
            .map(|s| s.chat_computers.as_slice())
            .unwrap_or_default();
        let selections = saved
            .iter()
            .cloned()
            .chain(self.selected.iter().map(super::Choice::snapshot))
            .map(|c| {
                let next =
                    state.is_some_and(|s| s.running() && !s.active_computers.contains(&c.device));
                (c, next)
            })
            .collect();
        ComputerBar {
            automatic: state
                .filter(|s| super::local(s) && s.capabilities.supports_chat_directory())
                .map(|_| !self.local_only),
            selections,
            busy: state.is_some_and(|s| s.submitting || s.computer_pending),
            failed: state.is_some_and(|s| s.computer_failed),
        }
    }
}

impl ComputerBar {
    pub(crate) fn render<V: 'static>(
        &self,
        a: &AgentTheme,
        cx: &mut Context<V>,
        action: impl Fn(&mut V, ComputerAction, &mut Window, &mut Context<V>) + Clone + 'static,
    ) -> Option<AnyElement> {
        if self.failed {
            return Some(
                h_flex()
                    .id("retry-computers")
                    .cursor_pointer()
                    .min_w_0()
                    .gap(px(4.))
                    .text_size(px(theme::ty().left.meta))
                    .text_color(a.text_muted)
                    .aria_label(t("agent.computer.unavailable"))
                    .child(icon("monitor", a))
                    .child(t("ade.newMachine.retry"))
                    .on_click(
                        cx.listener(move |this, _, w, cx| {
                            action(this, ComputerAction::Retry, w, cx)
                        }),
                    )
                    .into_any_element(),
            );
        }
        if self.selections.is_empty() {
            let automatic = self.automatic?;
            if computers::current(cx).is_none() && automatic {
                return None;
            }
            let label = if automatic {
                t("agent.computer.auto")
            } else {
                t("agent.computer.thisOnly")
            };
            let busy = self.busy;
            return Some(
                h_flex()
                    .id("chat-computer-scope")
                    .debug_selector(|| "chat-computer-scope".into())
                    .min_w_0()
                    .gap(px(4.))
                    .text_size(px(theme::ty().left.meta))
                    .text_color(a.text_muted)
                    .aria_label(label)
                    .child(icon("monitor", a))
                    .child(label)
                    .when(!busy, |el| {
                        el.cursor_pointer()
                            .on_click(cx.listener(move |this, _, w, cx| {
                                action(this, ComputerAction::ToggleScope, w, cx)
                            }))
                    })
                    .into_any_element(),
            );
        }
        let peers = rows(cx);
        let account = computers::saved_account_key(cx);
        // Keep the prompt, permission and model in place even with many computers.
        let mut bar = h_flex()
            .id("chat-computers")
            .debug_selector(|| "chat-computers".into())
            .min_w_0()
            .max_w(px(300.))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .gap(px(4.));
        let busy = self.busy;
        for (index, (c, next)) in self.selections.iter().enumerate() {
            let peer = peers.iter().find(|p| {
                p.account == c.account && p.id == c.device && p.registration == c.registration
            });
            let name = if account.as_ref() == Some(&c.account) {
                format!("@{}", c.alias)
            } else {
                t("agent.computer.unavailable").to_owned()
            };
            let status = match peer {
                None => Some(t("agent.computer.unavailable")),
                Some(p) if p.status.is_some() => p.status,
                Some(p) if p.folders.iter().all(|f| f.apps.is_none()) => {
                    Some(t("agent.computer.denied"))
                }
                Some(p) if p.restore(c).is_none() => Some(t("agent.computer.confirm")),
                _ if *next => Some(t("agent.computer.next")),
                _ => None,
            };
            let mut label = h_flex()
                .id(("chat-computer", index))
                .min_w_0()
                .debug_selector(move || {
                    if index == 0 {
                        "chat-computer".to_owned()
                    } else {
                        format!("chat-computer-{index}")
                    }
                })
                .h_full()
                .gap(px(5.))
                .when_some(peer, |d, p| d.child(mark(p)))
                .child(div().min_w_0().truncate().child(name))
                .when(status.is_none(), |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .size(px(5.))
                            .rounded_full()
                            .bg(if busy {
                                a.text_subtle
                            } else {
                                a.diff_added_text
                            }),
                    )
                })
                .when_some(status, |d, s| {
                    d.child(div().text_color(a.text_muted).truncate().child(s))
                });
            if !busy && peer.is_some_and(|p| p.status.is_none()) {
                let open = action.clone();
                let id = c.device.clone();
                label = label
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, w, cx| {
                        open(this, ComputerAction::Open(id.clone()), w, cx)
                    }));
            }
            let mut chip = h_flex()
                .flex_shrink_0()
                .h(px(22.))
                .gap(px(4.))
                .px(px(6.))
                .rounded(px(6.))
                .bg(a.row_hover)
                .text_color(a.text_muted)
                .max_w(px(if status.is_some() { 194. } else { 144. }))
                .text_size(px(theme::ty().left.meta))
                .child(label);
            if busy {
                chip = chip.child(div().size(px(18.)));
            } else {
                let remove = action.clone();
                let selected = c.clone();
                chip = chip.child(
                    div()
                        .id(("remove-chat-computer", index))
                        .debug_selector(move || {
                            if index == 0 {
                                "remove-chat-computer".to_owned()
                            } else {
                                format!("remove-chat-computer-{index}")
                            }
                        })
                        .aria_label(t("native.chatApps.remove"))
                        .cursor_pointer()
                        .p(px(3.))
                        .rounded(px(4.))
                        .hover({
                            let color = a.border_subtle;
                            move |d| d.bg(color)
                        })
                        .child(Icon::new("x").with_size(px(12.)).color(a.text_muted))
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            remove(this, ComputerAction::Remove(selected.clone()), w, cx)
                        })),
                );
            }
            bar = bar.child(chip);
        }
        Some(bar.into_any_element())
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

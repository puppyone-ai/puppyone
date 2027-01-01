//! Puppy Two's panes: the window's global tabs show one card at a time,
//! each of its chats in a group of its own, side by side, under a name bar
//! (its Agent's mark and its name) like a terminal's pane title. Its bar
//! offers quiet, low-contrast controls, right to left, to close the pane,
//! open a new chat under it and one beside it (only showing split directions
//! that currently fit). Only the mark moves the pane: hovered, the 22px mark
//! turns into a grip, and dragged by it the pane drops on another pane's half
//! to move there, or on the sidebar to leave the card. The rest of the name
//! bar is the window's title bar. A sidebar card dropped on a pane brings its
//! chats in beside it. The shell's sidebar keeps the order: the workbench only
//! reports what was dropped where.
use super::header::window_drag_area;
use super::*;
use crate::theme::visuals;
use crate::ui::agent_brand_mark::{LauncherIdentity, navigation_mark, navigation_mark_with_ink};
use crate::ui::components::{Icon, IconButton};
use gpui_kit::component::Sizable as _;

/// A pane picked up by its grip.
#[derive(Clone)]
pub struct PaneDrag {
    pub tab: Id,
    pub title: SharedString,
    pub icon: Option<String>,
    pub grab: Point<Pixels>,
}
impl Render for PaneDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mark = drag_mark(self.icon.as_deref(), cx);
        drag_pill(Some(mark), self.title.clone(), self.grab, cx)
    }
}

/// A sidebar card being dragged; dropped on a pane, its chats join the
/// card shown beside it.
#[derive(Clone)]
pub struct CardDrag {
    pub card: String,
    pub title: SharedString,
    pub icon: Option<String>,
    pub grab: Point<Pixels>,
}
impl Render for CardDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mark = self.icon.as_deref().map(|key| drag_mark(Some(key), cx));
        drag_pill(mark, self.title.clone(), self.grab, cx)
    }
}

fn drag_mark(key: Option<&str>, cx: &App) -> AnyElement {
    let t = cx.palette();
    agent_mark(
        key,
        t.text,
        &t,
        visuals::components().pane_header.mark,
        None,
    )
}

/// The pill under the pointer while a pane or a card is dragged.
fn drag_pill(mark: Option<AnyElement>, title: SharedString, grab: Point<Pixels>, cx: &App) -> Div {
    let t = cx.palette();
    h_flex()
        .ml(grab.x - px(18.))
        .mt(grab.y + px(10.))
        .max_w(px(240.))
        .gap(px(visuals::spacing().control))
        .px(px(visuals::spacing().field))
        .py(px(visuals::spacing().compact))
        .rounded(px(theme::metric::SIDEBAR_ROW_RADIUS))
        .bg(t.panel_raised)
        .shadow(vec![theme::elevation_low(&t)])
        .opacity(0.95)
        .text_size(px(theme::ty().left.content))
        .text_color(t.text)
        .children(mark)
        .child(div().min_w_0().truncate().child(title))
}

/// A plain shell terminal's mark (not an Agent's `icon_key`).
pub const SHELL_MARK: &str = "shell";

/// The side of a pane's grip: its Agent's mark, a grip on hover.
const GRIP: f32 = 22.;

/// Panes one card shows at most.
pub const MAX_PANES: usize = 6;

/// Quiet icon stroke weight for secondary pane header controls so they stay
/// visually subordinate to the pane title and the top-right Computer trigger.
const PANE_ACTION_STROKE: f32 = 1.4;
/// Quiet icon size for secondary pane header controls (`22×22px` button).
const PANE_ACTION_ICON: f32 = 13.;

/// Provider marks share their ink with sidebar rows. Shell and placeholder
/// symbols keep the pane's own foreground.
fn agent_mark(
    icon_key: Option<&str>,
    color: Rgba,
    t: &Theme,
    edge: f32,
    tint: Option<Rgba>,
) -> AnyElement {
    let color = tint.unwrap_or(color);
    match icon_key.map(LauncherIdentity::brand) {
        Some(LauncherIdentity::Brand(runtime)) => match tint {
            Some(ink) => navigation_mark_with_ink(runtime, edge, t, ink),
            None => navigation_mark(runtime, edge, t),
        }
        .into_any_element(),
        Some(LauncherIdentity::Shell) => Icon::new("square-terminal")
            .with_size(px(edge))
            .stroke(1.6)
            .color(color)
            .into_any_element(),
        None => Icon::new("message-square")
            .small()
            .stroke(1.7)
            .color(color)
            .into_any_element(),
    }
}

/// Secondary actions offered at the end of a pane's name bar.
#[derive(Clone, Copy)]
enum PaneAction {
    SplitRight,
    SplitDown,
    Close,
}
impl PaneAction {
    /// Its name in ids and debug selectors, its icon and its default label key.
    fn parts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::SplitRight => ("split-right", "columns-2", "puppytwo.pane.splitRight"),
            Self::SplitDown => ("split-down", "rows-2", "puppytwo.pane.splitDown"),
            Self::Close => ("close", "x", "puppytwo.pane.close"),
        }
    }
}

/// Quiet `22×22px` pane header action (`13px` icon at `1.4` stroke).
fn pane_action(
    group: Id,
    action: PaneAction,
    event: AgentBenchEvent,
    label_override: Option<&'static str>,
    color: Rgba,
    cx: &mut Context<AgentBench>,
) -> IconButton {
    let (name, icon, default_label) = action.parts();
    let label = label_override.unwrap_or(default_label);
    IconButton::new(
        (name, group),
        Icon::new(icon)
            .with_size(px(PANE_ACTION_ICON))
            .stroke(PANE_ACTION_STROKE),
    )
    .xsmall()
    .color(color)
    .debug_selector(move || format!("workbench-pane-{name}-{group}"))
    .label(crate::localization::t(label))
    .on_click(cx.listener(move |_, _, _, cx| {
        cx.emit(event.clone());
    }))
}

struct PaneIdentity {
    icon: Option<String>,
    title: SharedString,
    session_id: Option<String>,
}

impl AgentBench {
    #[cfg(test)]
    pub(crate) fn pane_title_for_test(&self, tab: Id, cx: &App) -> SharedString {
        self.pane_identity(tab, cx).title
    }

    /// A pane's mark and name: its item's, or for a new chat the Agent its
    /// prompt starts on.
    fn pane_identity(&self, tab: Id, cx: &App) -> PaneIdentity {
        let new_chat = || SharedString::from(crate::localization::t("puppytwo.sidebar.newChat"));
        match self.project().and_then(|p| p.content.get(&tab)) {
            Some(content @ Content::Item { item, .. }) => {
                let snapshot = item.snapshot(cx);
                // A saved chat is already a real pane (keep split / close),
                // but it has no display identity until the Server answers.
                let pending_identity = item.kind() == ItemKind::Chat
                    && matches!(snapshot.status, ItemStatus::Starting | ItemStatus::Error)
                    && !snapshot.own_title
                    && snapshot.icon_key.is_none();
                let session_id = if item.kind() == ItemKind::Chat {
                    snapshot.resource_id.or_else(|| match item.retained(cx) {
                        RetainedItem::Chat { thread, .. } => thread,
                        _ => None,
                    })
                } else {
                    None
                };
                let icon = snapshot.icon_key.or_else(|| {
                    (item.kind() == ItemKind::Terminal).then(|| {
                        item.retained(cx)
                            .provider_icon_key()
                            .unwrap_or_else(|| SHELL_MARK.to_owned())
                    })
                });
                PaneIdentity {
                    icon,
                    title: self
                        .chat_title(tab, content, cx)
                        .unwrap_or_else(|| {
                            if pending_identity {
                                String::new()
                            } else {
                                snapshot.title
                            }
                        })
                        .into(),
                    session_id,
                }
            }
            Some(content @ Content::Retained(item)) => {
                let icon = match item {
                    RetainedItem::Chat { .. } => item.provider_icon_key(),
                    RetainedItem::Terminal { .. } => Some(
                        item.provider_icon_key()
                            .unwrap_or_else(|| SHELL_MARK.to_owned()),
                    ),
                    RetainedItem::Launcher | RetainedItem::Panel { .. } => None,
                };
                PaneIdentity {
                    icon,
                    title: self.tab_title(tab, content, cx).into(),
                    session_id: match item {
                        RetainedItem::Chat { thread, .. } => thread.clone(),
                        _ => None,
                    },
                }
            }
            _ => PaneIdentity {
                icon: self.host.as_ref().and_then(|h| h.draft_icon_key(tab, cx)),
                title: new_chat(),
                session_id: None,
            },
        }
    }

    fn copy_chat_id(&mut self, tab: Id, id: &str, cx: &mut Context<Self>) {
        // A tab may have been replaced between the last frame and the click.
        if self.pane_identity(tab, cx).session_id.as_deref() != Some(id) {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(id.to_owned()));
        let reset = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1600))
                .await;
            let _ = this.update(cx, |s, cx| {
                s.copied_chat = None;
                cx.notify();
            });
        });
        self.copied_chat = Some((id.to_owned(), reset));
        cx.notify();
    }

    /// Whether pane `group` has room for a new chat on `edge`: the card is
    /// not full and both halves keep their minimum size. Uses the current
    /// frame's `content_size` from `with_bounds` so resize / drawer-toggle /
    /// split updates take effect on frame 0 without waiting on cached bounds.
    fn can_split_pane(&self, group: Id, edge: Edge, content_size: (f32, f32)) -> bool {
        let panes = self.project().map_or(0, |p| p.layout.groups.len());
        if panes >= MAX_PANES {
            return false;
        }
        let (axis, _) = edge.split();
        let size = if content_size.0 > 0. && content_size.1 > 0. {
            Some(content_size)
        } else {
            self.bounds
                .get(&group)
                .map(|b| (f32::from(b.size.width), f32::from(b.size.height)))
        };
        size.is_none_or(|size| {
            let chat = ItemKind::Chat.minimum_size();
            Layout::fits(axis, size, chat, self.group_minimum(group))
        })
    }

    /// The name bar over pane `group` (showing `tab`): isolated window-level
    /// `leading` / `trailing` chrome around the pane's own grip, title drag
    /// area, and quiet, non-flickering pane actions.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_pane_bar(
        &mut self,
        group: Id,
        tab: Option<Id>,
        content_size: (f32, f32),
        metrics: crate::features::ui_templates::PaneHeaderStyle,
        window_top: bool,
        leading: Option<AnyElement>,
        trailing: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let panes = self.project().map_or(0, |p| p.layout.groups.len());
        let active = self
            .project()
            .is_some_and(|p| p.layout.active_group == group && panes > 1);
        let skin = self.active_skin();
        let header = skin.compact_header().filter(|_| panes == 1);
        let compact = header.is_some();
        let ink = header.and_then(|s| s.ink).map(theme::template_color);
        let has_leading = leading.is_some();
        let has_trailing = trailing.is_some();
        let hover_group = SharedString::from(format!("workbench-pane-bar-{group}"));
        let mut bar = h_flex()
            .id(("pane-bar", group))
            .group(hover_group.clone())
            .when_some(header.and_then(|s| s.bg), |bar, bg| {
                bar.bg(theme::template_color(bg))
            })
            .debug_selector(move || format!("workbench-pane-bar-{group}"))
            .h(px(metrics.header_height))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .items_center()
            .children(leading);
        let mut has_pane_actions = false;
        let mut reveal_actions = false;
        if let Some(tab) = tab {
            let content = self.project().and_then(|p| p.content.get(&tab));
            // An empty, unsent launcher page carries no provider logo or title
            // in the pane header bar; those only appear once the session starts
            // (a message is sent or a terminal launches). It has nothing to
            // move either.
            let started = !matches!(
                content,
                Some(Content::Launcher) | Some(Content::Retained(RetainedItem::Launcher)) | None
            );
            let is_terminal = matches!(
                content,
                Some(Content::Item { item, .. }) if item.kind() == ItemKind::Terminal
            ) || matches!(
                content,
                Some(Content::Retained(RetainedItem::Terminal { .. }))
            );
            let chat_header = !compact && content.and_then(Content::kind) == Some(ItemKind::Chat);
            let action_color = if let Some(ink) = ink {
                ink
            } else if active || panes <= 1 {
                t.ink_tertiary()
            } else {
                t.ink_faint()
            };
            let title_bar = if window_top {
                window_drag_area(("pane-name", group))
            } else {
                div().id(("pane-name", group)).h_full()
            };
            let mut pane_bar = h_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .pl(px(if has_leading || compact {
                    0.
                } else {
                    metrics.header_leading
                }))
                .pr(px(if has_trailing {
                    0.
                } else {
                    metrics.header_trailing
                }))
                .gap(px(visuals::spacing().micro))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, _, cx| s.activate_group(group, cx)),
                );
            let mut native_header = None;
            if started {
                let PaneIdentity {
                    icon,
                    title,
                    session_id,
                } = self.pane_identity(tab, cx);
                let show_mark =
                    icon.is_some() || content.and_then(Content::kind) != Some(ItemKind::Chat);
                let header_color = if let Some(ink) = ink {
                    ink
                } else if active || panes <= 1 {
                    if metrics.header_secondary {
                        t.sidebar_text
                    } else {
                        t.text
                    }
                } else {
                    t.muted
                };
                // Only the 22px grip itself swaps from the Agent's mark into a
                // drag handle on hover, so hovering the window title drag strip
                // or the top-right Computer trigger never disturbs the mark.
                let drag_title = title.clone();
                let mark_key = icon.clone();
                let grip = move |tint: Option<Rgba>| {
                    // Reserve the grip while waiting so the title stays put
                    // and a pane can still be dragged by its hover handle.
                    let mark = show_mark.then(|| {
                        agent_mark(
                            mark_key.as_deref(),
                            header_color,
                            &t,
                            metrics.header_mark,
                            tint,
                        )
                    });
                    let drag = PaneDrag {
                        tab,
                        title: drag_title,
                        icon: mark_key,
                        grab: Point::default(),
                    };
                    let grip_hover = SharedString::from(format!("workbench-pane-grip-{group}"));
                    let handle = div()
                        .id(("pane-grip", group))
                        .group(grip_hover.clone())
                        .debug_selector(move || format!("workbench-pane-grip-{group}"))
                        .relative()
                        .flex_shrink_0()
                        .size(px(GRIP))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
                        .cursor(CursorStyle::OpenHand)
                        .hover(|s| s.bg(t.hover))
                        .tooltip(crate::ui::components::tooltip(crate::localization::t(
                            "puppytwo.pane.dragToMove",
                        )))
                        .child(
                            div()
                                .group_hover(grip_hover.clone(), |s| s.invisible())
                                .children(mark),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .invisible()
                                .group_hover(grip_hover, |s| s.visible())
                                .child(
                                    Icon::new("grip-vertical")
                                        .with_size(px(PANE_ACTION_ICON))
                                        .stroke(PANE_ACTION_STROKE)
                                        .color(tint.unwrap_or(header_color)),
                                ),
                        )
                        .on_drag(drag, |drag, grab, _, cx| {
                            cx.new(|_| PaneDrag {
                                grab,
                                ..drag.clone()
                            })
                        });
                    handle.into_any_element()
                };
                // The chat's own type size: the name reads as the chat's line.
                let name_text = if compact && !is_terminal {
                    icon.as_deref()
                        .and_then(crate::agent::contract::provider_catalog::canonical_display_name)
                        .map(SharedString::from)
                        .unwrap_or(title)
                } else {
                    title
                };
                let location = self
                    .host
                    .as_ref()
                    .filter(|_| metrics.location == po_theme::visuals::Location::Pane)
                    .and_then(|host| host.pane_location(tab, cx));
                let name = if is_terminal {
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(theme::ty().left.content))
                } else {
                    crate::features::ui_templates::pane_title(&t)
                }
                .text_color(header_color)
                .when(chat_header, |d| d.font_weight(FontWeight::MEDIUM));
                let name = if let Some(id) =
                    session_id.filter(|id| chat_header && !id.trim().is_empty())
                {
                    let copied = self
                        .copied_chat
                        .as_ref()
                        .is_some_and(|(last, _)| *last == id);
                    let copy = IconButton::new(
                        ("pane-copy-chat-id", group),
                        Icon::new(if copied { "check" } else { "copy" })
                            .with_size(px(PANE_ACTION_ICON))
                            .stroke(PANE_ACTION_STROKE),
                    )
                    .xsmall()
                    .color(action_color)
                    .debug_selector(move || format!("workbench-pane-copy-chat-id-{group}"))
                    .label(crate::localization::t(if copied {
                        "agent.message.copied"
                    } else {
                        "puppytwo.pane.copyChatId"
                    }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.copy_chat_id(tab, &id, cx);
                    }));
                    // Reserve the button so hovering never changes where the title truncates.
                    name.flex()
                        .flex_row()
                        .items_center()
                        .gap(px(visuals::spacing().tight))
                        .child(div().min_w_0().truncate().child(name_text.clone()))
                        .child(
                            div()
                                .flex_none()
                                .when(!copied, |d| {
                                    d.invisible().group_hover(hover_group.clone(), |d| d.visible())
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(copy),
                        )
                } else {
                    name.child(name_text.clone())
                };
                let location = location.map(|place| {
                    // A narrow pane can fit a machine name, but not a string of
                    // individually ellipsized path segments. Keep a single label.
                    let narrow = content_size.0 < 520. * theme::ty().left.content / 14.;
                    let show = place.opens.then(|| {
                        crate::localization::tf(
                            "ade.computers.show",
                            &[("name", place.machine.clone().into())],
                        )
                    });
                    let hover = t.hover;
                    let mut label = place.machine;
                    if !narrow {
                        for segment in place.segments {
                            label.push_str(" › ");
                            label.push_str(&segment);
                        }
                    }
                    h_flex()
                        .id(("pane-location", group))
                        .debug_selector(move || format!("workbench-pane-location-{group}"))
                        .min_w_0()
                        .overflow_hidden()
                        .items_center()
                        .ml(px(if narrow { 12. } else { 24. }))
                        .gap(px(visuals::spacing().inline))
                        .text_size(px((theme::ty().left.content - 1.).max(11.)))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(ink.unwrap_or_else(|| theme::location_ink(&t)))
                        .cursor(CursorStyle::Arrow)
                        .when_some(show, |d, show| {
                            d.px(px(visuals::spacing().compact))
                                .py(px(visuals::spacing().micro))
                                .rounded(px(visuals::corners().button))
                                .aria_label(show.clone())
                                .tooltip(crate::ui::components::tooltip(show))
                                .cursor(theme::clickable_cursor())
                                .hover(move |d| d.bg(hover))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(AgentBenchEvent::ShowComputer)
                                }))
                        })
                        .child(
                            crate::ui::components::ComputerMark::from_identity(&place.identity)
                                .size(14.)
                                .ink(ink.unwrap_or(t.ink_tertiary()), t.dark),
                        )
                        .child(div().min_w_0().truncate().child(label))
                });
                let caption = title_bar
                    .debug_selector(move || format!("workbench-pane-name-{group}"))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            s.open_context_menu(
                                super::menus::ContextMenu::Tab {
                                    tab,
                                    at: event.position,
                                    previous_focus: window.focused(cx),
                                },
                                cx,
                            );
                        }),
                    );
                native_header = Some(po_ui_templates::native::PaneHeaderUi {
                    inks: crate::features::ui_templates::inks(&t),
                    ink: header_color,
                    active: active || panes <= 1,
                    terminal: is_terminal,
                    compact,
                    width: content_size.0,
                    height: metrics.header_height,
                    gap: metrics.header_title_gap,
                    control_gap: visuals::spacing().micro,
                    mark_inset: visuals::spacing().mark,
                    title: name_text,
                    title_view: Some(name),
                    location,
                    grip: Some(Box::new(grip)),
                    caption: Some(caption),
                    actions: None,
                });
            } else {
                pane_bar = pane_bar.child(
                    title_bar
                        .debug_selector(move || format!("workbench-pane-name-{group}"))
                        .flex_1()
                        .min_w(px(8.)),
                );
            }
            let restartable = match content {
                Some(Content::Item { item, .. }) => item.restartable(cx),
                _ => false,
            };
            // An ended terminal offers to start again.
            let restart = if restartable {
                has_pane_actions = true;
                Some(
                    IconButton::new(
                        ("pane-restart", group),
                        Icon::new("rotate-ccw")
                            .with_size(px(PANE_ACTION_ICON))
                            .stroke(PANE_ACTION_STROKE),
                    )
                    .xsmall()
                    .color(action_color)
                    .debug_selector(move || format!("workbench-pane-restart-{group}"))
                    .label(crate::localization::t("puppytwo.pane.restartTerminal"))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let item = match s.project().and_then(|p| p.content.get(&tab)) {
                            Some(Content::Item { item, .. }) => item.clone(),
                            _ => return,
                        };
                        item.restart(cx);
                    })),
                )
            } else {
                None
            };
            // A new chat not sent offers only its launcher's own action
            // (Switch to terminal); standalone empty chats show no pane chrome
            // (`split` / `close`) in the header.
            if !started {
                let tab_root = self.tab_root(tab).cloned().or_else(|| self.root().cloned());
                let can_terminal = tab_root.as_deref().map_or_else(
                    || self.can_create(ItemKind::Terminal),
                    |r| self.can_create_for(r, ItemKind::Terminal),
                );
                if let Some(action) = self
                    .host
                    .as_ref()
                    .and_then(|h| h.launcher_bar_action(group, tab, can_terminal, cx))
                {
                    pane_bar = pane_bar.child(
                        div()
                            .flex_shrink_0()
                            .when(has_trailing && panes <= 1, |d| {
                                d.mr(px(visuals::spacing().tight))
                            })
                            .child(action),
                    );
                }
                if panes > 1 {
                    has_pane_actions = true;
                    pane_bar = pane_bar.child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(visuals::spacing().stroke))
                            .child(pane_action(
                                group,
                                PaneAction::Close,
                                AgentBenchEvent::Close(tab),
                                None,
                                action_color,
                                cx,
                            )),
                    );
                }
            } else {
                // Keep the title's available width stable while revealing the
                // split and close controls. Multi-pane controls stay visible.
                reveal_actions = chat_header && panes == 1;
                has_pane_actions = true;
                let beside = self
                    .can_split_pane(group, Edge::Right, content_size)
                    .then_some(AgentBenchEvent::Split {
                        tab,
                        edge: Edge::Right,
                    });
                let under = self
                    .can_split_pane(group, Edge::Bottom, content_size)
                    .then_some(AgentBenchEvent::Split {
                        tab,
                        edge: Edge::Bottom,
                    });
                let close_label = is_terminal.then_some("puppytwo.pane.closeTerminal");
                use po_ui_templates::surface::{Region, Slot};
                let skin = self.active_skin();
                let header = skin.root(Region::PaneHeader);
                let mut actions = header.paint.apply(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(f32::from(header.gap_px()).min(6.))),
                    false,
                );
                for node in &header.children {
                    let (action, event, label) = match node.slot {
                        Slot::SplitRight => (PaneAction::SplitRight, beside.clone(), None),
                        Slot::SplitDown => (PaneAction::SplitDown, under.clone(), None),
                        Slot::Close => (
                            PaneAction::Close,
                            Some(AgentBenchEvent::Close(tab)),
                            close_label,
                        ),
                        _ => continue,
                    };
                    if let Some(event) = event {
                        actions = actions.child(pane_action(
                            group,
                            action,
                            event,
                            label,
                            action_color,
                            cx,
                        ));
                    }
                }
                let mut ui = native_header.expect("started pane has a header");
                ui.actions = Some(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(ui.control_gap))
                        .when(reveal_actions, |row| {
                            row.opacity(0.)
                                .group_hover(hover_group.clone(), |row| row.opacity(1.))
                        })
                        .children(restart)
                        .child(actions)
                        .into_any_element(),
                );
                let render = skin
                    .regions
                    .pane_header
                    .expect("Default supplies the pane header");
                let custom = render(&mut ui);
                // If omitted, retain the drag handles and the bound action group.
                pane_bar = pane_bar
                    .children(ui.mark())
                    .child(custom)
                    .children(ui.caption.take())
                    .children(ui.actions.take());
            }
            bar = bar.child(pane_bar);
        } else if window_top {
            bar = bar.child(
                window_drag_area(("pane-bar-drag", group))
                    .flex_1()
                    .min_w(px(8.)),
            );
        }
        // Short vertical divider separating secondary pane controls from the
        // primary top-right Computer drawer trigger.
        if has_trailing && has_pane_actions {
            bar = bar.child(
                div()
                    .debug_selector(move || format!("workbench-pane-trailing-divider-{group}"))
                    .when(reveal_actions, |d| {
                        d.opacity(0.).group_hover(hover_group, |d| d.opacity(1.))
                    })
                    .flex_none()
                    .w(px(1.))
                    .h(px(14.))
                    .mx(px(visuals::spacing().inline))
                    .bg(t.shell_divider),
            );
        }
        bar.children(trailing).into_any_element()
    }

    /// Where a pane or a card dragged over pane `group` would land: the
    /// edge nearest the pointer, the half it would take, and whether both
    /// halves keep their minimum size there (`source` is the newcomer's, and
    /// `adding_pane` is true when the dragged item is not already in this card).
    fn pane_target(
        &mut self,
        group: Id,
        bounds: Bounds<Pixels>,
        at: Point<Pixels>,
        source: (f32, f32),
        adding_pane: bool,
        cx: &mut Context<Self>,
    ) {
        let here = self.pane_drop.is_some_and(|(g, ..)| g == group);
        if !bounds.contains(&at) {
            if here {
                self.pane_drop = None;
                cx.notify();
            }
            return;
        }
        let panes = self.project().map_or(0, |p| p.layout.groups.len());
        let (left, top) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let edge = drag::closest_edge(left, top, width, height, f32::from(at.x), f32::from(at.y));
        let (axis, _) = edge.split();
        let room = !adding_pane || panes < MAX_PANES;
        let allowed =
            room && Layout::fits(axis, (width, height), source, self.group_minimum(group));
        if self.pane_drop != Some((group, edge, allowed)) {
            self.pane_drop = Some((group, edge, allowed));
            cx.notify();
        }
    }

    /// The tab shown in `group`.
    fn group_tab(&self, group: Id) -> Option<Id> {
        self.project()?.layout.groups.get(&group)?.active
    }

    /// The edge of pane `group` a drop lands on, when it may.
    fn take_pane_drop(&mut self, group: Id) -> Option<(Id, Edge)> {
        let (_, edge, allowed) = self.pane_drop.take().filter(|(g, ..)| *g == group)?;
        let target = self.group_tab(group)?;
        allowed.then_some((target, edge))
    }

    /// Pane `group` takes dragged panes and cards on any of its four edges
    /// (the group draws the half they would take); a split that would leave
    /// either half below its minimum takes nothing.
    pub(super) fn pane_drop_zone(
        &self,
        group: Id,
        element: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        element
            .on_drag_move::<PaneDrag>(cx.listener(move |s, e: &DragMoveEvent<PaneDrag>, _, cx| {
                let dragged_tab = e.drag(cx).tab;
                let (source, adding_pane) =
                    s.project()
                        .map_or((ItemKind::Chat.minimum_size(), true), |p| {
                            let min = p
                                .content
                                .get(&dragged_tab)
                                .map_or(ItemKind::Chat.minimum_size(), Content::minimum_size);
                            let already_shown = p
                                .layout
                                .groups
                                .values()
                                .any(|g| g.active == Some(dragged_tab));
                            (min, !already_shown)
                        });
                s.pane_target(group, e.bounds, e.event.position, source, adding_pane, cx);
            }))
            .on_drag_move::<CardDrag>(cx.listener(move |s, e: &DragMoveEvent<CardDrag>, _, cx| {
                let source = ItemKind::Chat.minimum_size();
                s.pane_target(group, e.bounds, e.event.position, source, true, cx);
            }))
            .on_drop(cx.listener(move |s, drag: &PaneDrag, _, cx| {
                if let Some((target, edge)) = s.take_pane_drop(group)
                    && target != drag.tab
                {
                    cx.emit(AgentBenchEvent::PaneDropped {
                        tab: drag.tab,
                        target,
                        edge,
                    });
                }
                cx.notify();
            }))
            .on_drop(cx.listener(move |s, drag: &CardDrag, _, cx| {
                if let Some((target, edge)) = s.take_pane_drop(group) {
                    cx.emit(AgentBenchEvent::CardDropped {
                        card: drag.card.clone(),
                        target,
                        edge,
                    });
                }
                cx.notify();
            }))
    }
}

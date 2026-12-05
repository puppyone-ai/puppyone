//! Puppy Two's panes: the window's global tabs show one card at a time,
//! each of its chats in a group of its own, side by side, under a name bar
//! (its Agent's mark and its name) like a terminal's pane title. With the
//! pointer in a pane, its bar offers, right to left, to close it, to open a
//! new chat under it and one beside it. Only the mark moves the pane: with
//! the pointer on the bar it turns into a grip, and dragged by it the pane
//! drops on another pane's half to move there, or on the sidebar to leave
//! the card. The rest of the name bar is the window's title bar. A sidebar
//! card dropped on a pane brings its chats in beside it. The shell's sidebar
//! keeps the order: the workbench only reports what was dropped where.
use super::header::window_drag_area;
use super::*;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::ui::agent_brand_mark::{LauncherIdentity, monochrome_mark};
use crate::ui::components::{Icon, IconButton};
use gpui_kit::base::Disableable as _;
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
        drag_pill(self.icon.as_deref(), self.title.clone(), self.grab, cx)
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
        drag_pill(self.icon.as_deref(), self.title.clone(), self.grab, cx)
    }
}

/// The pill under the pointer while a pane or a card is dragged.
fn drag_pill(icon: Option<&str>, title: SharedString, grab: Point<Pixels>, cx: &App) -> Div {
    let t = cx.palette();
    h_flex()
        .ml(grab.x - px(18.))
        .mt(grab.y + px(10.))
        .max_w(px(240.))
        .gap(px(7.))
        .px(px(9.))
        .py(px(5.))
        .rounded(px(theme::metric::SIDEBAR_ROW_RADIUS))
        .bg(t.panel_raised)
        .shadow(vec![theme::elevation_low(&t)])
        .opacity(0.95)
        .text_size(px(theme::ty().left.content))
        .text_color(t.text)
        .child(agent_mark(icon, t.text, &t))
        .child(div().min_w_0().truncate().child(title))
}

/// A plain shell terminal's mark (not an Agent's `icon_key`).
pub const SHELL_MARK: &str = "shell";

/// The side of a pane's grip: its Agent's mark, a grip on hover.
const GRIP: f32 = 22.;

/// Panes one card shows at most.
pub const MAX_PANES: usize = 6;

/// The hover group of pane `group`, name bar and content alike: its
/// actions show while the pointer is anywhere in it.
pub(super) fn pane_hover(group: Id) -> SharedString {
    format!("workbench-pane-{group}").into()
}

/// An Agent's monochrome product mark, the shell's (`LauncherIdentity::brand`
/// reads any other key as the shell), or a chat bubble for none: tinted to the
/// exact `color` of the chat header title so logo and title share one quiet tone.
pub fn agent_mark(icon_key: Option<&str>, color: Rgba, t: &Theme) -> AnyElement {
    match icon_key.map(LauncherIdentity::brand) {
        Some(LauncherIdentity::Brand(runtime)) => {
            monochrome_mark(runtime, t.dark, 14., color, t.agent()).into_any_element()
        }
        Some(LauncherIdentity::Shell) => Icon::new("square-terminal")
            .with_size(px(14.))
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

/// What a pane's name bar offers while the pointer is in the pane.
#[derive(Clone, Copy)]
enum PaneAction {
    SplitRight,
    SplitDown,
    Close,
}
impl PaneAction {
    /// Its name in ids and debug selectors, its icon and its label.
    fn parts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::SplitRight => ("split-right", "columns-2", "puppytwo.pane.splitRight"),
            Self::SplitDown => ("split-down", "rows-2", "puppytwo.pane.splitDown"),
            Self::Close => ("close", "x", "puppytwo.pane.close"),
        }
    }
}

/// Pane `group`'s `action`, asking `event` (dimmed while it can't: the
/// card is full, or the pane too small to halve).
fn pane_action(
    group: Id,
    action: PaneAction,
    event: Option<AgentBenchEvent>,
    cx: &mut Context<AgentBench>,
) -> IconButton {
    let (name, icon, label) = action.parts();
    IconButton::new((name, group), icon)
        .debug_selector(move || format!("workbench-pane-{name}-{group}"))
        .label(crate::localization::t(label))
        .when(matches!(action, PaneAction::Close), |b| b.no_tooltip())
        .disabled(event.is_none())
        .on_click(cx.listener(move |_, _, _, cx| {
            if let Some(event) = event.clone() {
                cx.emit(event);
            }
        }))
}

impl AgentBench {
    /// A pane's mark and name: its item's, or for a new chat the Agent its
    /// prompt starts on.
    fn pane_identity(&self, tab: Id, cx: &App) -> (Option<String>, SharedString) {
        let new_chat = || SharedString::from(crate::localization::t("puppytwo.sidebar.newChat"));
        match self.project().and_then(|p| p.content.get(&tab)) {
            Some(Content::Item { item, .. }) => {
                let snapshot = item.snapshot(cx);
                let icon = snapshot.icon_key.or_else(|| match item.retained(cx) {
                    RetainedItem::Terminal { runtime, .. } => {
                        Some(runtime.map_or(SHELL_MARK, Runtime::icon_key).to_owned())
                    }
                    _ => None,
                });
                (icon, snapshot.title.into())
            }
            Some(Content::Retained(item)) => {
                let icon = match item {
                    RetainedItem::Chat { runtime, .. } => Some(runtime.icon_key().to_owned()),
                    RetainedItem::Terminal { runtime, .. } => {
                        Some(runtime.map_or(SHELL_MARK, |r| r.icon_key()).to_owned())
                    }
                    RetainedItem::Launcher => None,
                };
                (icon, item.title().into())
            }
            _ => (
                self.host.as_ref().and_then(|h| h.draft_icon_key(cx)),
                new_chat(),
            ),
        }
    }

    /// Whether pane `group` has room for a new chat on `edge`: the card is
    /// not full and both halves keep their minimum size.
    fn can_split_pane(&self, group: Id, edge: Edge) -> bool {
        let panes = self.project().map_or(0, |p| p.layout.groups.len());
        let (axis, _) = edge.split();
        panes < MAX_PANES
            && self.bounds.get(&group).is_none_or(|b| {
                let size = (f32::from(b.size.width), f32::from(b.size.height));
                let chat = ItemKind::Chat.minimum_size();
                Layout::fits(axis, size, chat, self.group_minimum(group))
            })
    }

    /// The name bar over pane `group` (showing `tab`): its grip, then its
    /// name over window drag space and, while the pointer is in the pane,
    /// its actions.
    pub(super) fn render_pane_bar(
        &mut self,
        group: Id,
        tab: Option<Id>,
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
        let hover = SharedString::from(format!("workbench-pane-bar-{group}"));
        let has_trailing = trailing.is_some();
        let mut bar = h_flex()
            .id(("pane-bar", group))
            .debug_selector(move || format!("workbench-pane-bar-{group}"))
            .group(hover.clone())
            .h(px(theme::HEADER))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .items_center()
            .pl(px(if leading.is_some() { 0. } else { 8. }))
            .pr(px(if has_trailing { 0. } else { 10. }))
            .gap(px(2.))
            .children(leading);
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
            let title_bar = if window_top {
                window_drag_area(("pane-name", group))
            } else {
                div().id(("pane-name", group)).h_full()
            };
            bar = bar.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, cx| s.activate_group(group, cx)),
            );
            if started {
                let (icon, title) = self.pane_identity(tab, cx);
                // Match left-sidebar card ink (`t.sidebar_text`) for both the
                // chat title and its monochrome Agent logo so the pane header
                // feels calm and unified with the sidebar.
                let header_color = if active || panes <= 1 {
                    t.sidebar_text
                } else {
                    t.muted
                };
                // Only the grip moves the pane, as in a terminal's pane title:
                // with the pointer on the bar the Agent's mark turns into a
                // grip to drag. The rest of the bar is the window's title bar
                // (dragged, it moves the window; double-clicked, it zooms it),
                // so a press there never picks the pane up.
                let mark = agent_mark(icon.as_deref(), header_color, &t);
                let drag = PaneDrag {
                    tab,
                    title: title.clone(),
                    icon: icon.clone(),
                    grab: Point::default(),
                };
                let handle = div()
                    .id(("pane-grip", group))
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
                            .group_hover(hover.clone(), |s| s.invisible())
                            .child(mark),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .invisible()
                            .group_hover(hover.clone(), |s| s.visible())
                            .child(
                                Icon::new("grip-vertical")
                                    .with_size(px(14.))
                                    .stroke(1.8)
                                    .color(header_color),
                            ),
                    )
                    .on_drag(drag, |drag, grab, _, cx| {
                        cx.new(|_| PaneDrag {
                            grab,
                            ..drag.clone()
                        })
                    });
                // The chat's own type size: the name reads as the chat's line.
                let name = div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(theme::ty().left.content))
                    .text_color(header_color)
                    .child(title);
                bar = bar.child(div().pl(px(3.)).child(handle)).child(
                    title_bar
                        .debug_selector(move || format!("workbench-pane-name-{group}"))
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .pl(px(4.))
                        .child(name),
                );
            } else {
                bar = bar.child(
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
            // An ended terminal offers to start again, without hovering.
            if restartable {
                bar = bar.child(
                    IconButton::new(("pane-restart", group), "rotate-ccw")
                        .debug_selector(move || format!("workbench-pane-restart-{group}"))
                        .label(crate::localization::t("puppytwo.pane.restartTerminal"))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let item = match s.project().and_then(|p| p.content.get(&tab)) {
                                Some(Content::Item { item, .. }) => item.clone(),
                                _ => return,
                            };
                            item.restart(cx);
                        })),
                );
            }
            // A new chat not sent offers only its launcher's own action
            // (Switch to terminal), without hovering; standalone empty chats
            // show no pane chrome (`+` / split / close) in the header.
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
                    bar = bar.child(
                        div()
                            .flex_shrink_0()
                            .when(has_trailing && panes <= 1, |d| d.mr(px(4.)))
                            .child(action),
                    );
                }
                if panes > 1 {
                    let close = h_flex()
                        .flex_shrink_0()
                        .gap(px(2.))
                        .invisible()
                        .group_hover(pane_hover(group), |s| s.visible())
                        .when(has_trailing, |a| a.mr(px(6.)))
                        .child(pane_action(
                            group,
                            PaneAction::Close,
                            Some(AgentBenchEvent::Close(tab)),
                            cx,
                        ));
                    bar = bar.child(close);
                }
            } else {
                // Right to left: close the pane, a new chat under it, one beside
                // it.
                let split = |edge| {
                    self.can_split_pane(group, edge)
                        .then_some(AgentBenchEvent::Split { tab, edge })
                };
                let (beside, under) = (split(Edge::Right), split(Edge::Bottom));
                let actions = h_flex()
                    .flex_shrink_0()
                    .gap(px(2.))
                    .invisible()
                    .group_hover(pane_hover(group), |s| s.visible())
                    // Apart from the window's own controls after them.
                    .when(has_trailing, |a| a.mr(px(6.)))
                    .child(pane_action(group, PaneAction::SplitRight, beside, cx))
                    .child(pane_action(group, PaneAction::SplitDown, under, cx))
                    .child(pane_action(
                        group,
                        PaneAction::Close,
                        Some(AgentBenchEvent::Close(tab)),
                        cx,
                    ));
                bar = bar.child(actions);
            }
        } else if window_top {
            bar = bar.child(
                window_drag_area(("pane-bar-drag", group))
                    .flex_1()
                    .min_w(px(8.)),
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

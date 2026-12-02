//! Puppy Two's panes: the window's global tabs show one card at a time,
//! each of its chats in a group of its own, side by side, under a name bar
//! (its Agent's mark and its name) like a terminal's pane title. Only the
//! mark moves the pane: hovered, it turns into a grip, and dragged by it the
//! pane drops on another pane's half to move there, or on the sidebar to
//! leave the card. The rest of the name bar is the window's title bar. A sidebar card
//! dropped on a pane brings its chats in beside it. The shell's sidebar
//! keeps the order: the workbench only reports what was dropped where.
use super::header::window_drag_area;
use super::*;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::ui::agent_brand_mark::{LauncherIdentity, launcher_icon};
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
        .bg(t.sidebar)
        .border_1()
        .border_color(theme::alpha(t.border, 0.8))
        .opacity(0.94)
        .text_size(px(theme::ty().left.content))
        .text_color(t.text)
        .child(agent_mark(icon, &t))
        .child(div().min_w_0().truncate().child(title))
}

/// A plain shell terminal's mark (not an Agent's `icon_key`).
pub const SHELL_MARK: &str = "shell";

/// The side of a pane's grip: its Agent's mark, a grip on hover.
const GRIP: f32 = 22.;

/// An Agent's product mark, the shell's (`LauncherIdentity::brand` reads
/// any other key as the shell), or a chat bubble for none: the compact mark,
/// the size the composer's model button shows, so a pane's name bar and
/// its composer name the Agent alike.
pub fn agent_mark(icon_key: Option<&str>, t: &Theme) -> AnyElement {
    match icon_key {
        Some(key) => {
            launcher_icon(LauncherIdentity::brand(key), true, t.dark, t.muted).into_any_element()
        }
        None => Icon::new("message-square")
            .small()
            .stroke(1.7)
            .color(t.muted)
            .into_any_element(),
    }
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

    /// The name bar over pane `group` (showing `tab`): its grip, then its
    /// name over window drag space and, on hover, a new chat beside it and
    /// (in a card of several) taking it out.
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
            .pr(px(if trailing.is_some() { 0. } else { 6. }))
            .gap(px(2.))
            .children(leading);
        if let Some(tab) = tab {
            let (icon, title) = self.pane_identity(tab, cx);
            let content = self.project().and_then(|p| p.content.get(&tab));
            // A new chat not started has nothing to move or take out.
            let started = !matches!(content, Some(Content::Launcher) | None);
            // Only the grip moves the pane, as in a terminal's pane title:
            // hovering the Agent's mark turns it into a grip to drag. The
            // rest of the bar is the window's title bar (dragged, it moves
            // the window; double-clicked, it zooms it), so a press there
            // never picks the pane up.
            let mark = agent_mark(icon.as_deref(), &t);
            let handle = if started {
                let drag = PaneDrag {
                    tab,
                    title: title.clone(),
                    icon: icon.clone(),
                    grab: Point::default(),
                };
                let grip = SharedString::from(format!("workbench-pane-grip-{group}"));
                div()
                    .id(("pane-grip", group))
                    .debug_selector(move || format!("workbench-pane-grip-{group}"))
                    .group(grip.clone())
                    .relative()
                    .flex_shrink_0()
                    .size(px(GRIP))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
                    .cursor(CursorStyle::OpenHand)
                    .hover(|s| s.bg(t.hover))
                    .tooltip(crate::ui::components::tooltip(
                        crate::localization::t("puppytwo.pane.dragToMove"),
                    ))
                    .child(div().group_hover(grip.clone(), |s| s.invisible()).child(mark))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .invisible()
                            .group_hover(grip, |s| s.visible())
                            .child(
                                Icon::new("grip-vertical")
                                    .with_size(px(14.))
                                    .stroke(1.8)
                                    .color(t.muted),
                            ),
                    )
                    .on_drag(drag, |drag, grab, _, cx| {
                        cx.new(|_| PaneDrag {
                            grab,
                            ..drag.clone()
                        })
                    })
                    .into_any_element()
            } else {
                div()
                    .flex_shrink_0()
                    .size(px(GRIP))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(mark)
                    .into_any_element()
            };
            // The chat's own type size: the name reads as the chat's line.
            let name = div()
                .min_w_0()
                .truncate()
                .text_size(px(theme::ty().left.content))
                .text_color(if active || panes <= 1 { t.text } else { t.muted })
                .child(title);
            let title_bar = if window_top {
                window_drag_area(("pane-name", group))
            } else {
                div().id(("pane-name", group)).h_full()
            };
            bar = bar
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, _, cx| s.activate_group(group, cx)),
                )
                .child(div().pl(px(3.)).child(handle))
                .child(
                    title_bar
                        .debug_selector(move || format!("workbench-pane-name-{group}"))
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .pl(px(4.))
                        .child(name),
                );
            let terminal = content.and_then(Content::kind) == Some(ItemKind::Terminal);
            // An ended terminal offers to start again, without hovering.
            let restartable = match content {
                Some(Content::Item { item, .. }) => item.restartable(cx),
                _ => false,
            };
            let mut actions = h_flex()
                .flex_shrink_0()
                .gap(px(2.))
                .invisible()
                .group_hover(hover, |s| s.visible())
                .child(
                    IconButton::new(("pane-new-beside", group), "plus")
                        .debug_selector(move || format!("workbench-pane-new-{group}"))
                        .label(crate::localization::t("puppytwo.pane.newBeside"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(AgentBenchEvent::NewBeside(tab));
                        })),
                );
            if panes > 1 && started {
                actions = actions.child(
                    IconButton::new(("pane-take-out", group), "arrow-up-right")
                        .debug_selector(move || format!("workbench-pane-take-out-{group}"))
                        .label(crate::localization::t("puppytwo.pane.takeOut"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(AgentBenchEvent::TakeOut(tab));
                        })),
                );
            }
            // A terminal is a process, not a conversation: it closes (asking
            // first while a command runs) instead of being archived.
            if terminal {
                actions = actions.child(
                    IconButton::new(("pane-close", group), "x")
                        .debug_selector(move || format!("workbench-pane-close-{group}"))
                        .label(crate::localization::t("puppytwo.pane.closeTerminal"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(AgentBenchEvent::CloseTerminal(tab));
                        })),
                );
            }
            bar = bar.child(actions);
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
    /// halves keep their minimum size there (`source` is the newcomer's).
    fn pane_target(
        &mut self,
        group: Id,
        bounds: Bounds<Pixels>,
        at: Point<Pixels>,
        source: (f32, f32),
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
        let (left, top) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let edge = drag::closest_edge(left, top, width, height, f32::from(at.x), f32::from(at.y));
        let (axis, _) = edge.split();
        let allowed = Layout::fits(axis, (width, height), source, self.group_minimum(group));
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
                let source = s
                    .project()
                    .and_then(|p| p.content.get(&e.drag(cx).tab))
                    .map_or(ItemKind::Chat.minimum_size(), Content::minimum_size);
                s.pane_target(group, e.bounds, e.event.position, source, cx);
            }))
            .on_drag_move::<CardDrag>(cx.listener(move |s, e: &DragMoveEvent<CardDrag>, _, cx| {
                let source = ItemKind::Chat.minimum_size();
                s.pane_target(group, e.bounds, e.event.position, source, cx);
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

//! Port of `AuxiliaryWorkbenchHeader`, `AuxiliaryWorkbenchTab`,
//! `AuxiliaryWorkbenchStatus` and `AuxiliaryWorkbenchOverflowMenu` with
//! `auxiliary-workbench-header.css`. Geometry comes from `header_layout`.
use super::drag::{self, DropIntent};
use super::header_layout::{self as metrics, Mode};
use super::*;
use crate::agent::contract::runtime::Runtime;
use crate::theme::visuals;
use crate::ui::agent_brand_mark::{LauncherIdentity, launcher_icon};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use crate::ui::motion::{Loop, LoopExt};
use gpui_kit::component::Sizable as _;

/// `--desktop-toolbar-action-radius`.
const RADIUS: f32 = theme::metric::TOOLBAR_ACTION_RADIUS;
/// `.desktop-terminal-tab-close`: 22px menu icon button, 1px from the tab end.
const CLOSE: f32 = 22.;
/// Layout key of the insertion slot while a tab is dragged over the bar.
const SLOT: Id = Id::MAX;

impl AgentBench {
    /// `AuxiliaryWorkbenchStatus`: the item's mark in a 14px slot (or the
    /// contribution's own status); a running item adds the pulsing 5px
    /// accent dot at its corner.
    pub(super) fn tab_status(&self, tab: Id, content: &Content, fg: Rgba, cx: &App) -> AnyElement {
        let t = cx.palette();
        let identity = |runtime: Option<Runtime>| {
            runtime.map_or(LauncherIdentity::Shell, |r| {
                LauncherIdentity::brand(&r.icon_key())
            })
        };
        let launcher_mark = matches!(content, Content::Launcher)
            .then(|| self.host.as_ref()?.launcher_mark(tab, fg, cx))
            .flatten();
        if let Some(mark) = launcher_mark {
            return mark;
        }
        match content {
            Content::Launcher | Content::Retained(RetainedItem::Launcher) => {
                Icon::new("square-dashed")
                    .small()
                    .stroke(2.)
                    .color(fg)
                    .into_any_element()
            }
            Content::Retained(RetainedItem::Panel { .. }) => Icon::new("layout-grid")
                .small()
                .color(fg)
                .into_any_element(),
            Content::Item { item, .. } if item.kind() == ItemKind::Panel => {
                Icon::new("layout-grid")
                    .small()
                    .color(fg)
                    .into_any_element()
            }
            Content::Retained(item @ RetainedItem::Chat { .. }) => {
                let mark = item
                    .provider_icon_key()
                    .as_deref()
                    .map(LauncherIdentity::brand)
                    .unwrap_or(LauncherIdentity::Shell);
                launcher_icon(mark, true, t.dark, t.muted).into_any_element()
            }
            Content::Retained(item @ RetainedItem::Terminal { .. }) => {
                let mark = item
                    .provider_icon_key()
                    .as_deref()
                    .map(LauncherIdentity::brand)
                    .unwrap_or(LauncherIdentity::Shell);
                launcher_icon(mark, true, t.dark, t.muted).into_any_element()
            }
            Content::Item { item, .. } => item.status_mark(tab, fg, cx).unwrap_or_else(|| {
                let snapshot = item.snapshot(cx);
                let runtime = snapshot
                    .icon_key
                    .as_deref()
                    .and_then(Runtime::from_icon_key);
                div()
                    .relative()
                    .size(px(14.))
                    .child(launcher_icon(identity(runtime), true, t.dark, t.muted))
                    .when(snapshot.running, |d| d.child(running_dot(tab, t)))
                    .into_any_element()
            }),
        }
    }

    pub(super) fn render_header(
        &mut self,
        group: Id,
        width: f32,
        window_top: bool,
        leading: Option<AnyElement>,
        trailing: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = cx.palette();
        let root = self.root.clone().unwrap();
        let focus = self
            .header_focus
            .entry((root, group))
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let rail_slot: AnyElement = if leading.is_none() && trailing.is_none() {
            self.render_header_rail(group, width, window_top, cx)
        } else {
            let entity = cx.entity();
            crate::ui::layout::with_bounds(
                ("workbench-header-rail", group),
                move |bounds, _, cx| {
                    let rail_width = f32::from(bounds.size.width);
                    entity.update(cx, |s, cx| {
                        s.render_header_rail(group, rail_width, window_top, cx)
                    })
                },
            )
            .flex_1()
            .min_w_0()
            .h_full()
            .into_any_element()
        };
        div()
            .id(("workbench-header", group))
            .debug_selector(move || format!("workbench-header-{group}"))
            .track_focus(&focus)
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                // `moveEdgeFromKeyboard`: Alt+Shift+Arrow splits the active tab
                // to that edge of its group when the split fits.
                let m = e.keystroke.modifiers;
                if m.alt && m.shift && !m.control && !m.platform {
                    let edge = match e.keystroke.key.as_str() {
                        "left" => Some(drag::Edge::Left),
                        "right" => Some(drag::Edge::Right),
                        "up" => Some(drag::Edge::Top),
                        "down" => Some(drag::Edge::Bottom),
                        _ => None,
                    };
                    if let Some(edge) = edge {
                        s.move_active_to_edge(group, edge, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                if ["left", "right", "home", "end"].contains(&e.keystroke.key.as_str()) {
                    if let Some(p) = s.project_mut() {
                        p.layout.navigate(group, &e.keystroke.key);
                    }
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .h(px(metrics::HEADER_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .flex_shrink_0()
            .bg(t.agent())
            .border_b_1()
            .border_color(if window_top {
                t.sidebar_divider
            } else {
                theme::alpha(t.divider, 0.6)
            })
            .text_color(t.muted)
            .children(leading)
            .child(rail_slot)
            .children(trailing)
    }

    fn render_header_rail(
        &mut self,
        group: Id,
        width: f32,
        window_top: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let Some(root) = self.root.clone() else {
            return div().flex_1().h_full().into_any_element();
        };
        let Some(g) = self
            .project()
            .and_then(|p| p.layout.groups.get(&group))
            .cloned()
        else {
            return div().flex_1().h_full().into_any_element();
        };
        let focus = self
            .header_focus
            .entry((root.clone(), group))
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let key = (root.clone(), group);
        let preferred = self.header_windows.get(&key).cloned().unwrap_or_default();
        let available = metrics::available_width(width);
        // `projectWorkbenchTabInsertionPreview`: the dragged tab leaves its
        // place and a slot (laid out as the active tab) opens at the target.
        let source = self.dragging;
        let insert = match self.drop_intent {
            Some(DropIntent::Insert {
                group: target,
                index,
                allowed,
            }) if target == group => Some((index, allowed)),
            _ => None,
        };
        let layout = match insert {
            Some((index, _)) => {
                let mut ids: Vec<Id> = g
                    .tabs
                    .iter()
                    .copied()
                    .filter(|t| Some(*t) != source)
                    .collect();
                ids.insert(index.min(ids.len()), SLOT);
                metrics::resolve(&ids, Some(SLOT), available, &[])
            }
            None => {
                let layout = metrics::resolve(&g.tabs, g.active, available, &preferred);
                if layout.visible != preferred {
                    self.header_windows.insert(key, layout.visible.clone());
                }
                layout
            }
        };
        if layout.hidden.is_empty() && self.overflow == Some(group) {
            self.overflow = None;
        }
        self.overflow_hidden.insert(group, layout.hidden.clone());
        // `useWorkbenchSessionHeaderMotion`: off while a tab is dragged or an
        // insertion slot shows, and with reduced motion.
        let overflow_start = layout.tabs_width + metrics::GAP;
        let target_create = if layout.hidden.is_empty() {
            overflow_start
        } else {
            overflow_start + metrics::OVERFLOW_CONTROL + metrics::GAP
        };
        let mut targets: Vec<(metrics::Part, metrics::Span)> = layout
            .tabs
            .iter()
            .map(|b| {
                (
                    metrics::Part::Tab(b.id),
                    metrics::Span {
                        x: b.inline_start,
                        width: b.width,
                    },
                )
            })
            .collect();
        if !layout.hidden.is_empty() {
            targets.push((
                metrics::Part::Overflow,
                metrics::Span {
                    x: overflow_start,
                    width: metrics::OVERFLOW_CONTROL,
                },
            ));
        }
        targets.push((
            metrics::Part::Create,
            metrics::Span {
                x: target_create,
                width: metrics::CREATE_CONTROL,
            },
        ));
        // The lab captures at rest, as the reference finishes its animations.
        #[cfg(feature = "dev-capture")]
        let at_rest = crate::lab::settled();
        #[cfg(not(feature = "dev-capture"))]
        let at_rest = false;
        let motion = self.header_motion.entry((root.clone(), group)).or_default();
        // A resized rail fits at once.
        let resized = motion.resized(available);
        let enabled =
            source.is_none() && insert.is_none() && !resized && !cx.reduce_motion() && !at_rest;
        let (spans, moving) = motion.frame(&targets, enabled, std::time::Instant::now());
        if moving && !self.motion_frame {
            self.motion_frame = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                let _ = this.update(cx, |s, cx| {
                    s.motion_frame = false;
                    cx.notify();
                });
            })
            .detach();
        }
        let span = |part: metrics::Part| {
            spans
                .iter()
                .find(|(p, _)| *p == part)
                .map(|(_, s)| *s)
                .unwrap_or(metrics::Span { x: 0., width: 0. })
        };
        let m = theme::ty();
        let control = theme::control_compact();
        let mut rail = div().relative().w_full().h(px(control));
        for bounds in &layout.tabs {
            let tab = bounds.id;
            let drawn = span(metrics::Part::Tab(tab));
            if tab == SLOT {
                // `.desktop-terminal-tab-drop-slot`.
                let allowed = insert.is_some_and(|(_, allowed)| allowed);
                let tone = if allowed { t.accent } else { t.danger };
                rail = rail.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(drawn.x))
                        .w(px(drawn.width))
                        .h(px(control))
                        .rounded(px(RADIUS))
                        .border_1()
                        .border_dashed()
                        .border_color(theme::alpha(tone, 0.76))
                        .bg(theme::alpha(tone, 0.09)),
                );
                continue;
            }
            let moving = source == Some(tab);
            let project = self.project().unwrap();
            let Some(content) = project.content.get(&tab) else {
                continue;
            };
            let label: SharedString = self.tab_title(tab, content, cx).into();
            // `aria-label={item.snapshot.accessibleLabel}`.
            let accessible: SharedString = content.item().map_or_else(
                || label.clone(),
                |item| item.snapshot(cx).accessible_label.into(),
            );
            let active = g.active == Some(tab);
            let compact = !active && layout.mode != Mode::Full;
            let project_tooltip: Option<SharedString> = if self.is_showing_global() {
                let unique_projects: std::collections::HashSet<&std::path::Path> =
                    project.tab_roots.values().map(PathBuf::as_path).collect();
                (unique_projects.len() > 1)
                    .then(|| {
                        self.tab_root(tab)
                            .and_then(|r| r.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                            .filter(|n| !n.is_empty())
                            .map(|proj| SharedString::from(format!("{label} · {proj}")))
                    })
                    .flatten()
            } else {
                None
            };
            let fg = if active { t.text } else { t.muted };
            let status = self.tab_status(tab, content, fg, cx);
            let group_name = SharedString::from(format!("workbench-tab-{tab}"));
            let drag = DragTab {
                root: root.clone(),
                tab,
                title: label.to_string(),
                grab: Point::default(),
            };
            let close_label: SharedString = crate::localization::tf(
                "terminal.closeSession",
                &[("title", label.to_string().into())],
            )
            .into();
            let focus = focus.clone();
            let select = gpui_kit::base::Tab::new(("tab", tab))
                .selected(active)
                .accessibility_label(accessible.clone())
                .size_full()
                .flex()
                .items_center()
                .justify_start()
                .rounded(px(RADIUS))
                .overflow_hidden()
                .text_size(px(m.header.content))
                .line_height(px(m.header.line_height))
                .text_color(fg)
                .cursor(theme::navigation_cursor())
                .when(active, |d| d.bg(t.hover))
                .when(!active, |d| {
                    d.group_hover(group_name.clone(), |s| s.bg(t.hover).text_color(t.text))
                })
                .when_some(
                    project_tooltip.or_else(|| compact.then(|| accessible.clone())),
                    |d, tip| d.tooltip(crate::ui::components::tooltip(tip)),
                )
                .child(if compact {
                    div()
                        .w(px(metrics::COMPACT))
                        .h_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(status)
                } else {
                    // Aligns the first tab's 14px mark onto the sidebar's 16pt
                    // left grid (`HEADER_PADDING_INLINE` 6 + 10 = 16).
                    div()
                        .h_full()
                        .pl(px(visuals::spacing().content))
                        .pr(px(visuals::spacing().control))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(status)
                })
                .when(!compact, |d| {
                    d.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pr(px(visuals::spacing().outer))
                            .truncate()
                            .child(label.clone()),
                    )
                })
                .on_click(cx.listener(move |s, _, w, cx| {
                    if let Some(p) = s.project_mut() {
                        p.layout.activate(group, tab);
                    }
                    focus.focus(w, cx);
                    cx.notify();
                }))
                .on_drag(drag, |drag, grab, _, cx| {
                    cx.new(|_| DragTab {
                        grab,
                        ..drag.clone()
                    })
                })
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        s.open_context_menu(
                            super::menus::ContextMenu::Tab {
                                tab,
                                at: e.position,
                                previous_focus: window.focused(cx),
                            },
                            cx,
                        );
                    }),
                );
            let close = (!compact).then(|| {
                gpui_kit::base::Button::new(("close-tab", tab))
                    .debug_selector(move || format!("workbench-close-{tab}"))
                    .accessibility_label(close_label)
                    .absolute()
                    .right(px(2.))
                    .top(px((control - CLOSE) / 2.))
                    .size(px(CLOSE))
                    .rounded(px(RADIUS))
                    .text_color(t.subtle)
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(t.hover).text_color(t.text))
                    .when(!active, |b| {
                        b.invisible()
                            .group_hover(group_name.clone(), |s| s.visible())
                    })
                    .child(Icon::new("x").xsmall().stroke(1.8).color(t.subtle))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.close(tab, false, cx);
                    }))
            });
            rail = rail.child(
                div()
                    .id(("tab-frame", tab))
                    .debug_selector(move || format!("workbench-tab-{tab}"))
                    .group(group_name.clone())
                    .absolute()
                    .left(px(drawn.x))
                    .top_0()
                    .w(px(drawn.width))
                    .h(px(control))
                    .overflow_hidden()
                    // `[data-move-source="true"]`.
                    .when(moving, |d| d.opacity(0.56))
                    .child(select)
                    .children(close),
            );
        }
        let square = |id: ElementId, name: &'static str, label: SharedString, open: bool| {
            gpui_kit::base::Button::new(id)
                .accessibility_label(label)
                .absolute()
                .top_0()
                .w(px(metrics::COMPACT))
                .h(px(control))
                .rounded(px(RADIUS))
                .when(open, |b| b.bg(t.selected))
                .text_color(t.muted)
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(t.hover).text_color(t.text))
                .child(Icon::new(name).small().stroke(1.9).color(if open {
                    t.text
                } else {
                    t.muted
                }))
        };
        let create_start = span(metrics::Part::Create).x;
        if !layout.hidden.is_empty() {
            let overflow = span(metrics::Part::Overflow);
            let label: SharedString = crate::localization::tf(
                "terminal.tabs.more",
                &[("count", layout.hidden.len().into())],
            )
            .into();
            rail = rail.child(
                self.overflow_menu(group, label, width, cx)
                    .absolute()
                    .top_0()
                    .left(px(overflow.x))
                    .w(px(overflow.width))
                    .overflow_hidden(),
            );
        }
        rail = rail.child(
            square(
                ElementId::NamedInteger("new-tab".into(), group),
                "plus",
                crate::localization::t("workspace.workbench.newTab").into(),
                false,
            )
            .left(px(create_start))
            .debug_selector(move || format!("workbench-new-tab-{group}"))
            .on_click(cx.listener(move |s, _, w, cx| {
                s.add(group, cx);
                s.focus_active(w, cx);
            })),
        );
        if g.tabs.is_empty() && self.project().unwrap().layout.groups.len() > 1 {
            rail = rail.child(
                square(
                    ElementId::NamedInteger("close-group".into(), group),
                    "x",
                    crate::localization::t("common.action.close").into(),
                    false,
                )
                .left(px(create_start + metrics::CREATE_CONTROL + metrics::GAP))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(p) = s.project_mut() {
                        p.layout.remove_empty_group(group);
                    }
                    cx.notify();
                })),
            );
        }
        // The bar is an insertion target (`resolveWorkbenchTabBarDropTarget`).
        let base: Vec<(f32, f32)> = {
            let ids: Vec<Id> = g
                .tabs
                .iter()
                .copied()
                .filter(|t| Some(*t) != source)
                .collect();
            let active = g
                .active
                .filter(|a| Some(*a) != source)
                .or(ids.first().copied());
            metrics::resolve(&ids, active, available, &[])
                .tabs
                .iter()
                .map(|b| (b.inline_start, b.width))
                .collect()
        };
        let original = g.tabs.clone();
        rail = rail
            .on_drag_move::<DragTab>(cx.listener(move |s, e: &DragMoveEvent<DragTab>, _, cx| {
                let drag = e.drag(cx).clone();
                if s.root.as_ref() != Some(&drag.root) {
                    return;
                }
                let here = matches!(
                    s.drop_intent,
                    Some(DropIntent::Insert { group: target, .. }) if target == group
                );
                if !e.bounds.contains(&e.event.position) {
                    if here {
                        s.drop_intent = None;
                        cx.notify();
                    }
                    return;
                }
                let x = f32::from(e.event.position.x - e.bounds.origin.x);
                let index = drag::insertion_index(&base, x);
                // `canInsertAuxiliaryWorkbenchItem`: a no-op move is refused.
                let unchanged = original.iter().position(|t| *t == drag.tab) == Some(index);
                let next = Some(DropIntent::Insert {
                    group,
                    index,
                    allowed: !unchanged,
                });
                s.dragging = Some(drag.tab);
                if s.drop_intent != next {
                    s.drop_intent = next;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |s, drag: &DragTab, _, cx| {
                if s.root.as_ref() == Some(&drag.root)
                    && let Some(DropIntent::Insert {
                        group: target,
                        index,
                        allowed: true,
                    }) = s.drop_intent
                    && target == group
                    && let Some(p) = s.project_mut()
                {
                    p.layout.move_tab(drag.tab, group, index);
                }
                s.drop_intent = None;
                s.dragging = None;
                cx.notify();
            }));
        let show_close_group =
            g.tabs.is_empty() && self.project().is_some_and(|p| p.layout.groups.len() > 1);
        let controls_end = if show_close_group {
            create_start + metrics::CREATE_CONTROL + metrics::GAP + metrics::CREATE_CONTROL
        } else {
            create_start + metrics::CREATE_CONTROL
        };
        let drag_left = metrics::HEADER_PADDING_INLINE + controls_end;
        let drag_width = (width - drag_left).max(0.);
        div()
            .relative()
            .size_full()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .px(px(metrics::HEADER_PADDING_INLINE))
            .child(rail)
            .when(
                window_top && self.dragging.is_none() && drag_width > 0.,
                |d| {
                    d.child(
                        window_drag_area(("workbench-header-drag", group))
                            .debug_selector(move || format!("workbench-header-drag-{group}"))
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(drag_left))
                            .w(px(drag_width)),
                    )
                },
            )
            .into_any_element()
    }
}

/// Native window drag region for empty space in a Row-1 AgentBench header
/// (matches `app::chrome::window_frame::title_bar::drag_area`).
pub(super) fn window_drag_area(id: impl Into<ElementId>) -> Stateful<Div> {
    let conventions = crate::platform::conventions::Conventions::current();
    div()
        .id(id)
        .window_control_area(WindowControlArea::Drag)
        .cursor(CursorStyle::Arrow)
        .h_full()
        .when(!conventions.native_nonclient_window_controls, |d| {
            d.on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count == 2 {
                    window.zoom_window();
                } else {
                    start_window_move(window);
                }
            })
            .on_mouse_down(MouseButton::Right, |e, window, _| {
                window.show_window_menu(e.position);
            })
        })
}

/// The window follows the pointer. The test platform has no window to
/// move: tests count the requests instead.
fn start_window_move(window: &mut Window) {
    #[cfg(test)]
    {
        let _ = window;
        WINDOW_MOVES.with(|n| n.set(n.get() + 1));
    }
    #[cfg(not(test))]
    window.start_window_move();
}

#[cfg(test)]
thread_local! {
    /// Window moves asked for by a press on window drag space (tests).
    pub static WINDOW_MOVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `.desktop-terminal-chat-tab-status > i`: 5px accent dot, 1px surface ring,
/// pulsing between 48% and 100% opacity and 0.82–1 scale every 1.4s.
fn running_dot(tab: Id, t: Theme) -> AnyElement {
    div()
        .absolute()
        .right(px(-1.))
        .bottom(px(-1.))
        .size(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .size(px(5.))
                .rounded_full()
                .border_1()
                .border_color(t.agent())
                .bg(t.accent)
                .looping(
                    ElementId::NamedInteger("tab-running".into(), tab),
                    Loop::breathe(std::time::Duration::from_millis(1400)).with_easing(ease_in_out),
                    |dot, delta| {
                        let wave = 1. - (delta * 2. - 1.).abs();
                        dot.opacity(0.48 + 0.52 * wave)
                            .size(px(5. * (0.82 + 0.18 * wave)))
                    },
                ),
        )
        .into_any_element()
}

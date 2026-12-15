//! Computer Rail chrome for `LeftSidebarLayout::ComputerRail` (Scheme H):
//! a minimal vertical strip of bare [`ComputerMark`] logos on the left (`This Mac`,
//! subtle divider, Cloud Computers, quiet `+`), paired with the selected
//! computer's header and chat list on the right.
use super::model::MachineDescriptor;
use super::*;
use po_ui_templates::sidebar::{Button as HeaderButton, Header};

/// Width of the vertical computer rail strip in `ComputerRail` layout.
pub(super) const RAIL_WIDTH: f32 = 48.;
const RAIL_TILE_SIZE: f32 = 32.;
const RAIL_MARK_SIZE: f32 = 18.;
/// Fallback dimensions for skins without an explicit tile size.
const GRID_TILE_SIZE: f32 = 36.;
const GRID_MARK_SIZE: f32 = 21.;

impl AgentSidebar {
    /// Selects a computer in `ComputerRail` / `ComputerGrid` mode and atomically
    /// switches both the center Chat (`Sessions::open_machine`) and the right
    /// computer context (`ActiveContext` / `RightSidebar` / top-right badge).
    pub(super) fn select_rail_machine(
        &mut self,
        machine: Machine,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.customizing = None;
        if let Machine::Cloud(ref project_id) = machine {
            if project_id == "__creating__" || self.catalog.read(cx).is_creating(project_id) {
                return;
            }
            self.sync_cloud_sessions_if_needed(project_id, cx);
        } else if let Machine::Remote(ref device_id) = machine {
            self.choose_remote_project(device_id, at, cx);
            return;
        }
        if self.sessions.read(cx).active_machine() != machine
            || self.sessions.read(cx).shown().is_none()
        {
            self.sessions
                .update(cx, |s, cx| s.open_machine(machine, window, cx));
        }
    }

    /// Renders the minimal 48px vertical computer logo rail on the left side of
    /// the sidebar in `ComputerRail` mode: bare logos at rest, quiet selected
    /// background only (no box borders, shadows, or side indicator bars), and a
    /// subtle horizontal divider separating `This Mac` from Cloud Computers.
    pub(super) fn render_computer_rail(&self, t: &Theme, cx: &Context<Self>) -> AnyElement {
        let machines = &self.layout.rail_machines;
        let active_machine = self.sessions.read(cx).active_machine();

        let (_, mark_size) = self.tile_metrics(RAIL_TILE_SIZE, RAIL_MARK_SIZE);
        let build_tile = |m: &MachineDescriptor| -> AnyElement {
            if m.creating {
                let tip = format!("{} · {}", m.display_name, tr("ade.newMachine.creatingBadge"));
                let selector = format!("agent-sidebar-rail-machine-{}", m.key);
                let creating_sel = format!("agent-sidebar-rail-creating-{}", m.key);
                let tile_group: SharedString = format!("agent-sidebar-rail-creating-tile-{}", m.key).into();
                let mark = ComputerMark::from_identity(&m.identity)
                    .size(mark_size)
                    .still(true)
                    .into_any_element();
                return self
                    .tile_frame(
                        SharedString::from(format!("agent-sidebar-rail-machine-{}", m.key)),
                        selector,
                        RAIL_TILE_SIZE,
                        false,
                        t,
                    )
                    .group(tile_group.clone())
                    .tooltip(tooltip(tip))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.menu = None;
                        cx.emit(AgentSidebarEvent::ShowCreatingMachineStatus);
                    }))
                    .child(
                        div()
                            .debug_selector(move || creating_sel.clone())
                            .opacity(0.48)
                            .group_hover(tile_group, |s| s.opacity(0.78))
                            .child(mark),
                    )
                    .into_any_element();
            }
            let selected = active_machine == m.machine;
            let tip = m.display_name.to_string();
            let mark = ComputerMark::from_identity(&m.identity)
                .size(mark_size)
                .busy(m.connecting, format!("computer-busy-rail-{}", m.key))
                .into_any_element();
            let click_machine = m.machine.clone();
            let menu_target = match &m.machine {
                Machine::Cloud(pid) => MenuTarget::CloudMachine(pid.clone()),
                Machine::Remote(did) => MenuTarget::RemoteMachine(did.clone()),
                Machine::Local => MenuTarget::LocalMachine,
            };
            self.rail_tile(
                format!("agent-sidebar-rail-machine-{}", m.key),
                format!("agent-sidebar-rail-machine-{}", m.key),
                selected,
                tip,
                mark,
                Self::attention_dot(m, format!("rail-{}", m.key), t),
                t,
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, window, cx| {
                s.select_rail_machine(click_machine.clone(), e.position(), window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    s.open_menu(menu_target.clone(), e.position, cx);
                }),
            )
            .into_any_element()
        };

        let local_tiles: Vec<AnyElement> = machines
            .iter()
            .filter(|m| m.is_local())
            .map(build_tile)
            .collect();
        let cloud_tiles: Vec<AnyElement> = machines
            .iter()
            .filter(|m| !m.is_local())
            .map(build_tile)
            .collect();

        let add_tile = self.add_computer_tile("agent-sidebar-rail-add", RAIL_TILE_SIZE, t, cx);
        let show_divider = !local_tiles.is_empty();
        let divider = show_divider.then(|| {
            div()
                .debug_selector(|| "agent-sidebar-rail-divider".into())
                .w(px(20.))
                .h(px(1.))
                .my(px(2.))
                .flex_shrink_0()
                .bg(t.divider)
        });

        v_flex()
            .id("agent-sidebar-computer-rail")
            .debug_selector(|| "agent-sidebar-computer-rail".into())
            .w(px(RAIL_WIDTH))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(t.divider)
            .py(px(6.))
            .gap(px(4.))
            .items_center()
            .children(local_tiles)
            .children(divider)
            .child(
                v_flex()
                    .id("agent-sidebar-rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .gap(px(4.))
                    .items_center()
                    .children(cloud_tiles)
                    .child(add_tile),
            )
            .into_any_element()
    }

    /// Keep the entry point visible even before setup. The shell routes the
    /// click to sign-in, preferences or the creation dialog using live state.
    fn add_computer_tile(
        &self,
        id: &'static str,
        size: f32,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let group = SharedString::from(id);
        self.tile_frame(group.clone(), id.into(), size, false, t)
            .group(group.clone())
            .tooltip(tooltip(tr("puppytwo.place.newCloudMachine")))
            .on_click(cx.listener(|s, _, _, cx| {
                s.menu = None;
                cx.emit(AgentSidebarEvent::NewCloudMachine);
            }))
            .child(
                Icon::new("plus")
                    .with_size(px(15.))
                    .stroke(1.8)
                    .color(t.ink_tertiary())
                    .group_hover_color(group, t.text),
            )
    }

    /// A computer tile's side and its mark's: the skin's `computer_tile`
    /// template (the default skin's 40px card with a 22px mark), else the
    /// layout's own sizes.
    fn tile_metrics(&self, size: f32, mark: f32) -> (f32, f32) {
        use po_ui_templates::surface::{Region, Slot};
        let root = self.card_skin.root(Region::ComputerTile);
        let icon = root.find(Slot::ComputerIcon);
        (
            root.paint.width_px().map_or(size, f32::from),
            icon.and_then(|n| n.paint.width_px()).map_or(mark, f32::from),
        )
    }

    /// A computer tile: the skin's `computer_tile` geometry (and colours, if
    /// it names any). Natively a computer is selected and hovered the way a
    /// conversation row below it is, with the sidebar's one row material, not
    /// a deeper grey of its own.
    fn tile_frame(
        &self,
        id: SharedString,
        selector: String,
        fallback: f32,
        selected: bool,
        t: &Theme,
    ) -> Stateful<Div> {
        use po_ui_templates::surface::Region;
        let root = self.card_skin.root(Region::ComputerTile);
        let rest = selected.then(|| {
            root.states
                .selected
                .map(gpui::rgba)
                .unwrap_or_else(|| theme::sidebar_nav_row_bg(true, false, t))
        });
        let hover = root
            .states
            .hover
            .map(gpui::rgba)
            .unwrap_or_else(|| theme::sidebar_nav_row_bg(selected, true, t));
        let frame = div()
            .id(id)
            .debug_selector(move || selector.clone())
            .relative()
            .size(px(fallback))
            .flex_shrink_0()
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor());
        root.paint
            .apply(frame, false)
            .when_some(rest, |d, bg| d.bg(bg))
            .hover(move |s| s.bg(hover))
    }

    /// A computer's tile in the rail.
    #[allow(clippy::too_many_arguments)]
    fn rail_tile(
        &self,
        id: impl Into<SharedString>,
        selector: impl Into<String>,
        selected: bool,
        tip: String,
        content: AnyElement,
        status: Option<AnyElement>,
        t: &Theme,
    ) -> Stateful<Div> {
        let mut tile = self
            .tile_frame(id.into(), selector.into(), RAIL_TILE_SIZE, selected, t)
            .tooltip(tooltip(tip))
            .child(content);

        if let Some(status) = status {
            tile = tile.child(div().absolute().right(px(1.)).top(px(1.)).child(status));
        }
        tile
    }

    /// A blue dot means attention is needed. Progress and errors belong
    /// on the actual conversation, not in a second set of tile animations.
    fn attention_dot(m: &MachineDescriptor, id: String, t: &Theme) -> Option<AnyElement> {
        let summary = &m.summary;
        if m.remote_online == Some(false)
            || (summary.unread == 0 && summary.waiting == 0 && summary.failed == 0)
        {
            return None;
        }
        Some(
            div()
                .debug_selector(move || format!("agent-sidebar-attention-{id}"))
                .size(px(12.))
                .rounded_full()
                .bg(t.sidebar)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(8.))
                        .rounded_full()
                        .bg(theme::sidebar_unread()),
                )
                .into_any_element(),
        )
    }

    /// A wrapping strip of icon-only computers followed by the add button.
    pub(super) fn render_computer_grid(
        &self,
        t: &Theme,
        gap: Pixels,
        cx: &Context<Self>,
    ) -> AnyElement {
        let machines = &self.layout.rail_machines;
        let active_machine = self.sessions.read(cx).active_machine();

        let (tile_size, mark_size) = self.tile_metrics(GRID_TILE_SIZE, GRID_MARK_SIZE);
        let add_tile = self.add_computer_tile("agent-sidebar-grid-add", GRID_TILE_SIZE, t, cx);

        let build_grid_tile = |m: &MachineDescriptor| -> AnyElement {
            if m.creating {
                let badge = tr("ade.newMachine.creatingBadge");
                let tip = format!("{} · {}", m.display_name, badge);
                let selector = format!("agent-sidebar-grid-machine-{}", m.key);
                let creating_sel = format!("agent-sidebar-grid-creating-{}", m.key);
                let tile_group: SharedString =
                    format!("agent-sidebar-grid-creating-tile-{}", m.key).into();
                let mark = ComputerMark::from_identity(&m.identity)
                    .size(mark_size)
                    .still(true)
                    .into_any_element();
                return self
                    .tile_frame(
                        SharedString::from(format!("agent-sidebar-grid-machine-{}", m.key)),
                        selector,
                        GRID_TILE_SIZE,
                        false,
                        t,
                    )
                    .group(tile_group.clone())
                    .tooltip(tooltip(tip))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.menu = None;
                        cx.emit(AgentSidebarEvent::ShowCreatingMachineStatus);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .debug_selector(move || creating_sel.clone())
                            .opacity(0.48)
                            .group_hover(tile_group, |s| s.opacity(0.78))
                            .child(mark),
                    )
                    .into_any_element();
            }
            let selected = active_machine == m.machine;
            let led = Self::attention_dot(m, format!("grid-{}", m.key), t);
            let tip = m.display_name.to_string();
            let mark = ComputerMark::from_identity(&m.identity)
                .size(mark_size)
                .busy(m.connecting, format!("computer-busy-grid-{}", m.key))
                .into_any_element();
            let click_machine = m.machine.clone();
            let menu_target = match &m.machine {
                Machine::Cloud(pid) => MenuTarget::CloudMachine(pid.clone()),
                Machine::Remote(did) => MenuTarget::RemoteMachine(did.clone()),
                Machine::Local => MenuTarget::LocalMachine,
            };
            let tile_group: SharedString = format!("agent-sidebar-grid-tile-{}", m.key).into();
            let selector = format!("agent-sidebar-grid-machine-{}", m.key);
            self.tile_frame(
                SharedString::from(format!("agent-sidebar-grid-machine-{}", m.key)),
                selector,
                GRID_TILE_SIZE,
                selected,
                t,
            )
            .group(tile_group.clone())
            .tooltip(tooltip(tip))
            .on_click(cx.listener(move |s, e: &ClickEvent, window, cx| {
                s.select_rail_machine(click_machine.clone(), e.position(), window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    s.open_menu(menu_target.clone(), e.position, cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(m.remote_online == Some(false), |d| {
                        d.opacity(0.4).group_hover(tile_group, |s| s.opacity(0.58))
                    })
                    .child(mark),
            )
            .when_some(led, |d, led| {
                d.child(div().absolute().top(px(1.)).right(px(1.)).child(led))
            })
            .into_any_element()
        };

        let tiles: Vec<AnyElement> = machines.iter().map(build_grid_tile).collect();

        v_flex()
            .id("agent-sidebar-computer-grid")
            .debug_selector(|| "agent-sidebar-computer-grid".into())
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .child(
                v_flex()
                    .id("agent-sidebar-grid-scroll")
                    .w_full()
                    .min_w_0()
                    .max_h(px(124f32.max(3. * tile_size + 2. * f32::from(gap) + 12.)))
                    .overflow_y_scroll()
                    .px(px(12.))
                    .pt(px(2.))
                    .pb(px(12.))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .gap(gap)
                            .children(tiles)
                            .child(add_tile),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .px(px(14.))
                    .child(div().w_full().h(px(1.)).bg(t.sidebar_divider)),
            )
            .into_any_element()
    }

    /// Renders the focused computer header above the chat list in `ComputerRail`
    /// and `ComputerGrid` modes: the selected computer's name in its own soft
    /// tone + chat count + quiet adjacent `⋮` (brightening on row hover), and
    /// the primary `✎` New chat button on the far right aligned with the chat
    /// rows' hover `⋮` column (`ComputerRail` also keeps its search trigger;
    /// `ComputerGrid` relies on `⌘K` so the header stays focused on one primary action).
    pub(super) fn render_rail_list_header(
        &self,
        t: &Theme,
        header: &Header,
        cx: &Context<Self>,
    ) -> AnyElement {
        let machines = &self.layout.rail_machines;
        let active_machine = self.sessions.read(cx).active_machine();
        let selected_machine = machines.iter().find(|d| d.machine == active_machine);

        let Some(m) = selected_machine else {
            return div()
                .h(px(header.height_px as f32))
                .flex_shrink_0()
                .into_any_element();
        };

        let header_group: SharedString =
            format!("agent-sidebar-rail-header-group-{}", m.key).into();
        let search_btn = || {
            div()
                .flex_shrink_0()
                .debug_selector(|| "agent-sidebar-rail-search-wrap".into())
                .child(
                    RowActionButton::new(
                        "agent-sidebar-rail-search",
                        Icon::new("search").small().stroke(1.8),
                    )
                    .quiet()
                    .label(tr("puppytwo.sidebar.search"))
                    .no_tooltip()
                    .on_click(cx.listener(|s, _, window, cx| s.focus_search(window, cx))),
                )
        };

        let title = m.display_name.clone();
        let inspect_machine = m.machine.clone();
        let new_machine = m.machine.clone();
        let menu_target = match &m.machine {
            Machine::Cloud(pid) => MenuTarget::CloudMachine(pid.clone()),
            Machine::Remote(id) => MenuTarget::RemoteMachine(id.clone()),
            Machine::Local => MenuTarget::LocalMachine,
        };
        let offline = m.remote_online == Some(false);
        let platform = match &m.machine {
            Machine::Local => Some(crate::workspace::hosts::service::platform()),
            Machine::Remote(device) => crate::features::hosts::current(cx)
                .and_then(|c| c.other_device(device))
                .map(|d| d.platform.as_str()),
            Machine::Cloud(_) => None,
        };
        let os = match platform {
            Some("darwin" | "macos") => Some("os-apple"),
            Some("win32" | "windows") => Some("os-win"),
            _ => None,
        };
        let detail = match &m.machine {
            Machine::Remote(device) => crate::features::hosts::current(cx).and_then(|catalog| {
                let host = catalog.other_device(device)?;
                let summary = catalog.machine_detail(host, true);
                let state = tr(if offline {
                    "hosts.catalog.offline"
                } else {
                    "hosts.catalog.online"
                });
                Some(format!("{summary} · {state}"))
            }),
            _ => None,
        };
        let name_color = if offline { t.muted } else { t.text };
        let new_shortcut =
            crate::platform::conventions::Conventions::current().format_primary_shortcut("T");
        let new_btn_group: SharedString = format!("agent-sidebar-rail-new-btn-{}", m.key).into();
        let new_hover_bg = t.hover;
        let new_sel = format!("agent-sidebar-rail-new-wrap-{}", m.key);
        let new_btn = div()
            .id(SharedString::from(format!(
                "agent-sidebar-rail-new-{}",
                m.key
            )))
            .debug_selector(move || new_sel.clone())
            .group(new_btn_group.clone())
            .flex_shrink_0()
            .size(px(metric::TREE_ROW_ACTION_SIZE))
            .rounded(px(metric::CONTROL_RADIUS))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(new_hover_bg))
            .tooltip(crate::ui::components::tooltip_with_shortcut(
                tr("puppytwo.sidebar.newChat"),
                new_shortcut,
            ))
            .on_click(cx.listener(move |s, _, window, cx| match &new_machine {
                Machine::Cloud(pid) => s.new_cloud_chat(pid.clone(), window, cx),
                Machine::Remote(did) => s.new_remote_chat(did.clone(), window, cx),
                Machine::Local => s.new_local_chat(window, cx),
            }))
            .child(
                Icon::new("square-pen")
                    .with_size(px(15.))
                    .stroke(1.8)
                    .color(t.sidebar_text)
                    .group_hover_color(new_btn_group, t.text),
            );

        let more_sel = format!("agent-sidebar-rail-more-wrap-{}", m.key);
        let more_btn = div()
            .flex_shrink_0()
            .debug_selector(move || more_sel.clone())
            .child(
                RowActionButton::more(SharedString::from(format!(
                    "agent-sidebar-rail-more-{}",
                    m.key
                )))
                .quiet()
                .label(tr("puppytwo.sidebar.more"))
                .no_tooltip()
                .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    s.open_menu(menu_target.clone(), e.position(), cx);
                })),
            );
        let count_el = (!offline && m.summary.count > 0).then(|| {
            let count_sel = format!("agent-sidebar-rail-header-count-{}", m.key);
            div()
                .debug_selector(move || count_sel.clone())
                .flex_shrink_0()
                .text_size(px(theme::ty().left.content))
                .text_color(theme::location_ink(t))
                .child(m.summary.count.to_string())
        });
        // Each slot takes its existing bound element at most once. No event
        // handler or machine id ever comes from the template.
        let inactive = |icon: &'static str| {
            div()
                .size(px(metric::TREE_ROW_ACTION_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.45)
                .child(Icon::new(icon).with_size(px(15.)).color(t.muted))
                .into_any_element()
        };
        let mut more = Some(if offline {
            inactive("ellipsis")
        } else {
            more_btn.into_any_element()
        });
        let mut new_chat = if offline {
            Some(inactive("square-pen"))
        } else {
            (!m.is_remote() || m.remote_can_chat).then(|| new_btn.into_any_element())
        };
        let mut button = |id: &HeaderButton| match id {
            HeaderButton::More => more.take(),
            HeaderButton::NewChat => new_chat.take(),
            HeaderButton::Search => Some(search_btn().into_any_element()),
        };
        let after_title: Vec<_> = header.after_title.iter().filter_map(&mut button).collect();
        let trailing: Vec<_> = header.trailing.iter().filter_map(&mut button).collect();
        let header_pl = 16.;
        let selector = format!("agent-sidebar-rail-header-{}", m.key);
        let heading = h_flex()
            .id("agent-sidebar-rail-header")
            .group(header_group)
            .debug_selector(move || selector.clone())
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .h(px(header.height_px as f32))
            .mb(px(2.))
            .pl(px(header_pl))
            .pr(px(
                metric::SIDEBAR_ROW_RIGHT_GAP + metric::TREE_ROW_ACTION_INSET
            ))
            .gap(px(6.))
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(7.))
                    .child(
                        div()
                            .id("agent-sidebar-rail-header-inspect")
                            .debug_selector(|| "agent-sidebar-rail-header-title".into())
                            .when_some(detail, |d, text| d.tooltip(tooltip(text)))
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::ty().left.content))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(name_color)
                            .cursor(theme::clickable_cursor())
                            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                                s.menu = None;
                                s.customizing = None;
                                if let Machine::Remote(device) = &inspect_machine {
                                    s.choose_remote_project(device, e.position(), cx);
                                    return;
                                }
                                cx.emit(AgentSidebarEvent::InspectComputer {
                                    machine: inspect_machine.clone(),
                                    surface: InspectComputerSurface::Files,
                                });
                            }))
                            .child(title),
                    )
                    .when_some(os, |row, icon| {
                        row.child(
                            div()
                                .flex_none()
                                .opacity(if offline { 0.5 } else { 1. })
                                .child(
                                    Icon::new(icon)
                                        .with_size(px(12.))
                                        .color(theme::location_ink(t)),
                                ),
                        )
                    })
                    .children(count_el)
                    .children(after_title),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(header.trailing_gap_px as f32))
                    .children(trailing),
            )
            .into_any_element();
        heading
    }
}

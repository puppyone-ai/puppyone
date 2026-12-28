//! Computer Rail chrome for `LeftSidebarLayout::ComputerRail` (Scheme H):
//! a minimal vertical strip of bare [`ComputerMark`] logos on the left (`This Mac`,
//! subtle divider, Cloud Computers, quiet `+`), paired with the selected
//! computer's header and chat list on the right.
use super::model::MachineDescriptor;
use super::*;
use crate::app::chrome::window_frame::title_bar;
use crate::theme::visuals;
use crate::ui::motion::{Loop, LoopExt};
use po_ui_templates::sidebar::{Button as HeaderButton, Header};

pub(super) fn system_icon(platform: Option<&str>) -> &'static str {
    match platform {
        Some("darwin" | "macos") => "os-apple",
        Some("win32" | "windows") => "os-win",
        Some("linux") => "os-linux",
        _ => "monitor",
    }
}

/// Hardware-inspired status indicator LED ("小灯") tucked on the corner of a
/// `32×32` computer tile (`ComputerGrid` & `ComputerRail`), replacing cramped
/// corner spinners with a quiet, color-coded dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TileLed {
    /// New Cloud Machine is being created & provisioned (breathing blue LED).
    Creating,
    /// Existing Cloud Machine is waking / connecting (breathing blue LED).
    Connecting,
    /// A conversation on this machine awaits user attention (steady amber LED).
    Waiting,
    /// A conversation on this machine failed (steady red LED).
    Failed,
    /// An agent on this machine is actively working (breathing green LED).
    Running,
}

impl TileLed {
    fn color(self, t: &Theme) -> Rgba {
        match self {
            Self::Creating | Self::Connecting => t.accent,
            Self::Running => t.success,
            Self::Waiting => theme::sidebar_status_waiting(t.dark),
            Self::Failed => theme::sidebar_status_failed(t.dark),
        }
    }

    const fn pulses(self) -> bool {
        matches!(self, Self::Creating | Self::Connecting | Self::Running)
    }

    const fn slug(self) -> &'static str {
        match self {
            Self::Creating => "creating",
            Self::Connecting => "connecting",
            Self::Waiting => "waiting",
            Self::Failed => "failed",
            Self::Running => "running",
        }
    }
}

/// Whole-tile breakpoints for the standard first row and the Arc dock. The sidebar can keep its
/// cached list while the right edge moves between these breakpoints.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct PickerSlots {
    capacity: usize,
    pub(super) in_titlebar: bool,
}

impl PickerSlots {
    const GAP: f32 = 4.;

    pub(super) fn leading() -> f32 {
        title_bar::leading_inset(0.) + metric::TITLEBAR_CONTENT_START
    }

    pub(super) fn edge() -> f32 {
        theme::control_compact().min(28.)
    }

    pub(super) fn titlebar(width: f32) -> Self {
        Self::fit(
            width - Self::leading() - metric::TITLEBAR_CONTENT_END,
            Self::edge(),
            true,
        )
    }

    pub(super) fn dock(width: f32, edge: f32, padding: f32) -> Self {
        Self::fit(width - padding * 2., edge, false)
    }

    fn fit(room: f32, edge: f32, in_titlebar: bool) -> Self {
        Self {
            capacity: ((room + Self::GAP) / (edge + Self::GAP)).floor() as usize,
            in_titlebar,
        }
    }
}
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
        if self.overview {
            cx.emit(AgentSidebarEvent::EnterComputer(machine));
            return;
        }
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

        let tile = self.card_skin.resolve_computer_tile();
        let build_tile = |m: &MachineDescriptor| -> AnyElement {
            if m.creating {
                let tip = format!(
                    "{} · {}",
                    m.display_name,
                    tr("ade.newMachine.creatingBadge")
                );
                let selector = format!("agent-sidebar-rail-machine-{}", m.key);
                let creating_sel = format!("agent-sidebar-rail-creating-{}", m.key);
                let tile_group: SharedString =
                    format!("agent-sidebar-rail-creating-tile-{}", m.key).into();
                let mark = ComputerMark::from_identity(&m.identity)
                    .size(tile.mark)
                    .still(true)
                    .into_any_element();
                return self
                    .tile_frame(
                        SharedString::from(format!("agent-sidebar-rail-machine-{}", m.key)),
                        selector,
                        tile.edge,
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
                            .opacity(0.48)
                            .group_hover(tile_group, |s| s.opacity(0.78))
                            .child(self.tile_content(m, false, tile.edge, mark, t)),
                    )
                    .child(
                        div()
                            .debug_selector(move || creating_sel.clone())
                            .absolute()
                            .right(px(1.))
                            .bottom(px(1.))
                            .child(Self::tile_led_disc(
                                TileLed::Creating,
                                &format!("rail-{}", m.key),
                                t,
                                cx.reduce_motion(),
                            )),
                    )
                    .into_any_element();
            }
            let selected = !self.overview && active_machine == m.machine;
            let led = Self::tile_led(m);
            let tip = m.display_name.to_string();
            let mark = ComputerMark::from_identity(&m.identity)
                .attached_phone(self.local_phone && m.is_local())
                .size(tile.mark)
                .busy(m.working(), format!("computer-busy-rail-{}", m.key))
                .into_any_element();
            let click_machine = m.machine.clone();
            let menu_target = match &m.machine {
                Machine::Cloud(pid) => MenuTarget::CloudMachine(pid.clone()),
                Machine::Remote(did) => MenuTarget::RemoteMachine(did.clone()),
                Machine::Local => MenuTarget::LocalMachine,
            };
            self.rail_tile(
                tile.edge,
                format!("agent-sidebar-rail-machine-{}", m.key),
                format!("agent-sidebar-rail-machine-{}", m.key),
                selected,
                tip,
                self.tile_content(m, selected, tile.edge, mark, t),
                led.map(|led| {
                    Self::tile_led_disc(led, &format!("rail-{}", m.key), t, cx.reduce_motion())
                }),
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

        let add_tile = self.add_computer_tile("agent-sidebar-rail-add", tile.edge, t, cx);
        let show_divider = !local_tiles.is_empty();
        let divider = show_divider.then(|| {
            div()
                .debug_selector(|| "agent-sidebar-rail-divider".into())
                .w(px(20.))
                .h(px(1.))
                .my(px(visuals::spacing().micro))
                .flex_shrink_0()
                .bg(t.divider)
        });

        v_flex()
            .id("agent-sidebar-computer-rail")
            .debug_selector(|| "agent-sidebar-computer-rail".into())
            .w(px(visuals::sidebar().rail_width))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(t.divider)
            .py(px(visuals::spacing().inline))
            .gap(px(visuals::spacing().tight))
            .items_center()
            .children(self.overview_tile(tile.edge, t, cx))
            .children(local_tiles)
            .children(divider)
            .child(
                v_flex()
                    .id("agent-sidebar-rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .gap(px(visuals::spacing().tight))
                    .items_center()
                    .children(cloud_tiles)
                    .children(self.catalog_retry_tile(tile.edge, t, cx))
                    .child(add_tile),
            )
            .into_any_element()
    }

    /// Keep the entry point visible even before setup. The shell routes the
    /// click to sign-in, preferences or the creation dialog using live state.
    pub(super) fn add_computer_tile(
        &self,
        id: &'static str,
        size: f32,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if !crate::features::flags::cloud_setup_visible(cx) {
            return div().id(id).hidden();
        }
        let group = SharedString::from(id);
        self.tile_frame(group.clone(), id.into(), size, false, t)
            .group(group.clone())
            .tooltip(tooltip(tr("puppytwo.place.newCloudMachine")))
            .on_click(cx.listener(|s, _, _, cx| {
                s.menu = None;
                cx.emit(AgentSidebarEvent::NewCloudMachine);
                cx.notify();
            }))
            .child(
                Icon::product(ProductIcon::Add)
                    .with_size(px(visuals::sidebar().rail_icon))
                    .stroke(visuals::sidebar().action_stroke)
                    .color(t.subtle)
                    .group_hover_color(group, t.text),
            )
    }

    pub(super) fn catalog_retry_tile(
        &self,
        edge: f32,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.catalog.read(cx).refresh_failed
            || !crate::features::flags::cloud_enabled(&self.preferences, cx)
            || !crate::features::cloud::account::has_account(cx)
        {
            return None;
        }
        let label = format!(
            "{} · {}",
            tr("cloud.catalog.loadFailed"),
            tr("common.action.retry")
        );
        let id = "agent-sidebar-cloud-retry";
        Some(
            self.tile_frame(id.into(), id.into(), edge, false, t)
                .aria_label(label.clone())
                .tooltip(tooltip(label))
                .on_click(
                    cx.listener(|_, _, _, cx| cx.emit(AgentSidebarEvent::RefreshCloudCatalog)),
                )
                .child(
                    Icon::product(ProductIcon::CloudOff)
                        .with_size(px(visuals::sidebar().rail_icon))
                        .color(t.ink_secondary()),
                ),
        )
    }

    pub(super) fn overview_tile(
        &self,
        edge: f32,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !crate::features::flags::ade_overview_enabled(&self.preferences, cx) {
            return None;
        }
        let tile = self.tile_frame(
            "agent-sidebar-overview".into(),
            "agent-sidebar-overview".into(),
            edge,
            self.overview,
            t,
        )
        .tooltip(tooltip(tr("ade.overview.title")))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(AgentSidebarEvent::ToggleOverview)))
        .child(
            Icon::product(ProductIcon::Computers)
                .with_size(px(visuals::sidebar().rail_icon))
                .color(if self.overview {
                    t.text
                } else {
                    t.ink_secondary()
                }),
        );
        Some(tile)
    }

    fn tile_content(
        &self,
        m: &MachineDescriptor,
        selected: bool,
        edge: f32,
        mark: AnyElement,
        t: &Theme,
    ) -> AnyElement {
        let Some(render) = self.card_skin.regions.computer_tile else {
            return mark;
        };
        let mut ui = po_ui_templates::native::ComputerTileUi {
            inks: crate::features::ui_templates::inks(t),
            name: m.display_name.clone(),
            selected,
            creating: m.creating,
            connecting: m.connecting,
            offline: m.remote_online == Some(false),
            running: m.working(),
            edge,
            mark: Some(mark),
        };
        div()
            .size(px(edge))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .child(render(&mut ui))
            .into_any_element()
    }

    /// A computer tile: the skin's `computer_tile` geometry (and colours, if
    /// it names any). The active computer keeps its selection on hover.
    fn tile_frame(
        &self,
        id: SharedString,
        selector: String,
        edge: f32,
        selected: bool,
        t: &Theme,
    ) -> Stateful<Div> {
        use po_ui_templates::surface::Region;
        let root = self.card_skin.root(Region::ComputerTile);
        let rest = (selected && self.dock.is_none())
            .then(|| root.states.selected.map(gpui::rgba).unwrap_or(t.selected));
        let hover = root
            .states
            .hover
            .map(gpui::rgba)
            .or(rest)
            .unwrap_or(t.hover);
        let frame = div()
            .id(id)
            .debug_selector(move || selector.clone())
            .relative()
            .size(px(edge))
            .flex_shrink_0()
            .rounded(px(self.card_skin.visuals.corners.card))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor());
        root.paint
            .without_size()
            .apply(frame, false)
            .when_some(rest, |d, bg| d.bg(bg))
            .hover(move |s| s.bg(hover))
    }

    /// A computer's tile in the rail.
    #[allow(clippy::too_many_arguments)]
    fn rail_tile(
        &self,
        edge: f32,
        id: impl Into<SharedString>,
        selector: impl Into<String>,
        selected: bool,
        tip: String,
        content: AnyElement,
        status: Option<AnyElement>,
        t: &Theme,
    ) -> Stateful<Div> {
        let mut tile = self
            .tile_frame(id.into(), selector.into(), edge, selected, t)
            .tooltip(tooltip(tip))
            .child(content);

        if let Some(status) = status {
            tile = tile.child(div().absolute().right(px(1.)).bottom(px(1.)).child(status));
        }
        tile
    }

    /// The most pressing state for a computer tile's corner indicator LED:
    /// creating before waiting before failed before running before connecting;
    /// idle machines stay quiet.
    fn tile_led(m: &MachineDescriptor) -> Option<TileLed> {
        if m.creating {
            Some(TileLed::Creating)
        } else if m.remote_online == Some(false) {
            None
        } else if m.summary.waiting > 0 {
            Some(TileLed::Waiting)
        } else if m.summary.failed > 0 {
            Some(TileLed::Failed)
        } else if m.working() {
            Some(TileLed::Running)
        } else if m.connecting {
            Some(TileLed::Connecting)
        } else {
            None
        }
    }

    /// A crisp colored status LED dot on a sidebar-colored cutout disc (never a
    /// cramped corner spinner). Active states (`Creating`, `Connecting`,
    /// `Running`) breathe gently unless reduced motion is enabled.
    fn tile_led_disc(led: TileLed, id: &str, t: &Theme, reduce_motion: bool) -> AnyElement {
        let color = led.color(t);
        let led_sel = format!("agent-sidebar-tile-led-{}-{id}", led.slug());
        let style = visuals::sidebar();
        let halo = (style.led_outer - visuals::spacing().stroke).max(style.led_core);
        let core = div().size(px(style.led_core)).rounded_full().bg(color);
        let lamp: AnyElement = if led.pulses() && !reduce_motion {
            div()
                .size(px(halo))
                .rounded_full()
                .bg(theme::alpha(color, visuals::tints().led_pulse))
                .flex()
                .items_center()
                .justify_center()
                .child(core)
                .looping(
                    ElementId::Name(SharedString::from(format!(
                        "agent-sidebar-tile-led-pulse-{}-{id}",
                        led.slug()
                    ))),
                    Loop::breathe(std::time::Duration::from_millis(1400)),
                    |el, delta| {
                        let wave = 0.5 - 0.5 * (delta * std::f32::consts::TAU).cos();
                        el.opacity(0.42 + 0.58 * wave)
                    },
                )
                .into_any_element()
        } else if led == TileLed::Waiting || led.pulses() {
            div()
                .size(px(halo))
                .rounded_full()
                .bg(theme::alpha(color, visuals::tints().led_waiting))
                .flex()
                .items_center()
                .justify_center()
                .child(core)
                .into_any_element()
        } else {
            core.into_any_element()
        };
        div()
            .debug_selector(move || led_sel.clone())
            .size(px(style.led_outer))
            .rounded_full()
            .bg(t.sidebar)
            .flex()
            .items_center()
            .justify_center()
            .child(lamp)
            .into_any_element()
    }

    /// A blue dot means attention is needed. Progress and errors belong
    /// on the actual conversation, not in a second set of tile animations.
    fn attention_dot(m: &MachineDescriptor, id: String, t: &Theme) -> Option<AnyElement> {
        if !m.needs_attention() {
            return None;
        }
        Some(
            div()
                .debug_selector(move || format!("agent-sidebar-attention-{id}"))
                .size(px(visuals::sidebar().attention_outer))
                .rounded_full()
                .bg(t.sidebar)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(visuals::sidebar().attention_dot))
                        .rounded_full()
                        .bg(theme::sidebar_unread()),
                )
                .into_any_element(),
        )
    }

    pub(super) fn computer_overflow_menu(
        &self,
        mut menu: Menu,
        hidden: &[Machine],
        retry: bool,
        at: Point<Pixels>,
        cx: &Context<Self>,
    ) -> Menu {
        let mark = self.card_skin.resolve_computer_tile().mark;
        for m in &self.layout.rail_machines {
            if !hidden.contains(&m.machine) {
                continue;
            }
            let this = cx.weak_entity();
            let machine = m.machine.clone();
            let creating = m.creating;
            let mut item = MenuItem::new(m.display_name.clone())
                .selector(format!("agent-sidebar-overflow-{}", m.key))
                .icon_element(ComputerMark::from_identity(&m.identity).size(mark))
                .on_click(move |window, cx| {
                    let _ = this.update(cx, |s, cx| {
                        s.menu = None;
                        if creating {
                            cx.emit(AgentSidebarEvent::ShowCreatingMachineStatus);
                        } else {
                            s.select_rail_machine(machine.clone(), at, window, cx);
                        }
                        cx.notify();
                    });
                });
            if creating {
                item = item.detail_below(tr("ade.newMachine.creatingBadge"));
            } else if let Some(dot) =
                Self::attention_dot(m, format!("overflow-{}", m.key), &cx.palette())
            {
                item = item.trailing(dot);
            }
            menu = menu.item(item);
        }
        if retry {
            let this = cx.weak_entity();
            menu = menu.item(
                MenuItem::new(tr("common.action.retry"))
                    .icon("refresh-cw")
                    .on_click(move |_, cx| {
                        let _ = this.update(cx, |s, cx| {
                            s.menu = None;
                            cx.emit(AgentSidebarEvent::RefreshCloudCatalog);
                            cx.notify();
                        });
                    }),
            );
        }
        menu
    }
    fn render_dock(
        &self,
        buttons: Vec<AnyElement>,
        padding: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let dock = self.dock.as_ref().expect("Arc dock");
        h_flex()
            .id("agent-sidebar-arc-dock")
            .debug_selector(|| "agent-sidebar-arc-dock".into())
            .w_full()
            .flex_shrink_0()
            .items_center()
            .gap(px(PickerSlots::GAP))
            .px(px(padding))
            .pb(px(visuals::spacing().normal))
            .focusable()
            .tab_stop(true)
            .on_key_down(cx.listener(Self::on_dock_key))
            .track_scroll(&dock.scroll)
            .children(buttons)
            .into_any_element()
    }

    pub(super) fn render_computer_grid(
        &self,
        t: &Theme,
        gap: Pixels,
        cx: &Context<Self>,
    ) -> AnyElement {
        let machines = &self.layout.rail_machines;
        let active_machine = self.sessions.read(cx).active_machine();

        let badges = self.card_skin.visuals.components.computer_tile.badges;
        let mut tile = self.card_skin.resolve_computer_tile();
        if self
            .picker_slots
            .get()
            .is_some_and(|slots| slots.in_titlebar)
        {
            tile.edge = PickerSlots::edge();
        }
        let add_tile = self.add_computer_tile("agent-sidebar-grid-add", tile.edge, t, cx);

        let build_grid_tile = |m: &MachineDescriptor| -> AnyElement {
            if m.creating {
                let badge = tr("ade.newMachine.creatingBadge");
                let tip = format!("{} · {}", m.display_name, badge);
                let selector = format!("agent-sidebar-grid-machine-{}", m.key);
                let creating_sel = format!("agent-sidebar-grid-creating-{}", m.key);
                let tile_group: SharedString =
                    format!("agent-sidebar-grid-creating-tile-{}", m.key).into();
                let mark = ComputerMark::from_identity(&m.identity)
                    .size(tile.mark)
                    .still(true)
                    .into_any_element();
                return self
                    .tile_frame(
                        SharedString::from(format!("agent-sidebar-grid-machine-{}", m.key)),
                        selector,
                        tile.edge,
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
                            .child(self.tile_content(m, false, tile.edge, mark, t)),
                    )
                    .when(badges, |tile| {
                        tile.child(div().absolute().top(px(1.)).right(px(1.)).child(
                            Self::tile_led_disc(
                                TileLed::Creating,
                                &format!("grid-{}", m.key),
                                t,
                                cx.reduce_motion(),
                            ),
                        ))
                    })
                    .into_any_element();
            }
            let selected = !self.overview && active_machine == m.machine;
            // Badges change the level of detail, never what the cursor means.
            // A connection still needs feedback in the compact presentation.
            let indicator = Self::tile_led(m);
            let led = if !badges && indicator != Some(TileLed::Connecting) {
                Self::attention_dot(m, format!("grid-{}", m.key), t)
            } else {
                indicator.map(|led| {
                    Self::tile_led_disc(led, &format!("grid-{}", m.key), t, cx.reduce_motion())
                })
            };
            let tip = m.display_name.to_string();
            let quiet = !selected && m.remote_online != Some(false);
            let mark = ComputerMark::from_identity(&m.identity)
                .attached_phone(self.local_phone && m.is_local());
            let mark = match (self.dock.is_some(), selected) {
                (true, true) => mark.size(tile.mark + 2.),
                (true, false) => mark.size(tile.mark).ink(t.ink_tertiary(), t.dark),
                (false, _) => mark.size(tile.mark),
            };
            let mark = mark
                .busy(m.working(), format!("computer-busy-grid-{}", m.key))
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
                tile.edge,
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
                    .when(quiet, |d| {
                        d.opacity(0.8)
                            .group_hover(tile_group.clone(), |s| s.opacity(1.))
                    })
                    .when(m.remote_online == Some(false), |d| {
                        d.opacity(0.4).group_hover(tile_group, |s| s.opacity(0.58))
                    })
                    .child(self.tile_content(m, selected, tile.edge, mark, t)),
            )
            .when_some(led, |d, led| {
                d.child(div().absolute().top(px(1.)).right(px(1.)).child(led))
            })
            .into_any_element()
        };

        let retry = self.catalog_retry_tile(tile.edge, t, cx);
        let overview = self.overview_tile(tile.edge, t, cx);
        if let Some(slots) = self.picker_slots.get() {
            let fixed = 1 + usize::from(overview.is_some()); // Add and optional Home
            let total = fixed + machines.len() + usize::from(retry.is_some());
            let overflow = total > slots.capacity;
            let mut buttons = Vec::new();
            // A closing pane can be narrower than its minimum. Never draw
            // part of a control while it crosses that range.
            if slots.capacity >= total.min(fixed + 2) {
                buttons.extend(overview.map(|d| d.into_any_element()));
                let room = slots.capacity.saturating_sub(fixed + usize::from(overflow));
                let active = machines.iter().position(|m| m.machine == active_machine);
                let keep_active = active.is_some_and(|i| i >= room);
                let leading = room.saturating_sub(usize::from(keep_active));
                let mut hidden = Vec::new();
                let mut attention = false;
                for (i, m) in machines.iter().enumerate() {
                    if i < leading || Some(i) == active {
                        buttons.push(build_grid_tile(m));
                    } else {
                        hidden.push(m.machine.clone());
                        attention |= m.needs_attention();
                    }
                }
                if overflow {
                    let id = "agent-sidebar-grid-more";
                    let target = MenuTarget::MoreComputers {
                        hidden,
                        retry: retry.is_some(),
                    };
                    let label = tr("puppytwo.sidebar.more");
                    let more = self
                        .tile_frame(id.into(), id.into(), tile.edge, false, t)
                        .aria_label(label)
                        .tooltip(tooltip(label))
                        .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                            s.open_menu(target.clone(), e.position(), cx);
                        }))
                        .child(
                            Icon::new("ellipsis")
                                .with_size(px(visuals::sidebar().rail_icon))
                                .color(t.ink_secondary()),
                        )
                        .when(attention, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(2.))
                                    .right(px(2.))
                                    .size(px(visuals::sidebar().attention_dot))
                                    .rounded_full()
                                    .bg(theme::sidebar_unread()),
                            )
                        });
                    buttons.push(more.into_any_element());
                } else {
                    buttons.extend(retry.map(|d| d.into_any_element()));
                }
                // The cached pane can be wider than the visible sidebar during
                // a drag. Keep Add in the row, never at the cached right edge.
                buttons.push(add_tile.into_any_element());
                if self.dock.is_some() {
                    return self.render_dock(buttons, tile.left, cx);
                }
            }
            if !slots.in_titlebar {
                return div()
                    .h(px(tile.edge + visuals::spacing().normal))
                    .flex_shrink_0()
                    .into_any_element();
            }
            let inset = px(self.card_skin.visuals.components.sidebar.divider);
            return h_flex()
                .id("agent-sidebar-computer-grid")
                .debug_selector(|| "agent-sidebar-computer-grid".into())
                .relative()
                .w_full()
                .h(px(self.card_skin.visuals.components.pane_header.height))
                .flex_shrink_0()
                .items_center()
                .child(
                    title_bar::drag_area("header-drag-sidebar-leading")
                        .w(px(PickerSlots::leading()))
                        .flex_shrink_0(),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(PickerSlots::GAP))
                        .children(buttons),
                )
                .child(
                    title_bar::drag_area("header-drag-sidebar")
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(inset)
                        .right(inset)
                        .h(px(visuals::spacing().stroke))
                        .bg(t.sidebar_divider),
                )
                .into_any_element();
        }
        let mut tiles: Vec<AnyElement> = machines.iter().map(build_grid_tile).collect();
        if let Some(retry) = retry {
            tiles.push(retry.into_any_element());
        }
        if self.dock.is_some() {
            let buttons = overview
                .into_iter()
                .map(IntoElement::into_any_element)
                .chain(tiles)
                .chain([add_tile.into_any_element()])
                .collect();
            return self.render_dock(buttons, tile.left, cx);
        }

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
                    .max_h(px(124f32.max(3. * tile.edge + 2. * f32::from(gap) + 12.)))
                    .overflow_y_scroll()
                    // Keep the tile centred over the chat mark even when
                    // the template changes its size.
                    .pl(px(tile.left))
                    .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
                    .pt(px(visuals::spacing().micro))
                    .pb(px(visuals::spacing().section))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .gap(gap)
                            .children(overview)
                            .children(tiles)
                            .child(add_tile),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .px(px(self.card_skin.visuals.components.sidebar.divider))
                    .child(div().w_full().h(px(1.)).bg(t.sidebar_divider)),
            )
            .into_any_element()
    }

    // Follow the leading mark of the chat rows even when a style changes
    // the outer selection margin or the padding inside that selection.
    pub(super) fn machine_mark_left(&self) -> f32 {
        if self.view.groups_by_path() {
            visuals::spacing().normal + visuals::sidebar().row_inset
        } else {
            let left = metric::SIDEBAR_ROW_LEFT_GAP + metric::SIDEBAR_ROW_CONTENT_LEFT;
            if self.layout.mode.rail {
                left
            } else {
                left + SECTION_ICON_ALIGN_INSET
            }
        }
    }

    /// Align the computer, disclosure and chat title to the same columns.
    pub(super) fn identity_gap(&self) -> f32 {
        if self.view.groups_by_path() {
            self.card_skin
                .root(po_ui_templates::surface::Region::ChatCard)
                .gap_px()
                .into()
        } else {
            visuals::spacing().inline
        }
    }

    pub(super) fn machine_name_left(&self) -> f32 {
        self.machine_mark_left() + ROW_MARK + self.identity_gap()
    }

    pub(super) fn machine_title_size(title_size_half_px: Option<u8>) -> f32 {
        // Author at Medium; follow each ADE type role's own scale steps.
        let left = &theme::ty().left;
        let medium = &crate::typography::Scale::Medium.agent_metrics().left;
        left.content + title_size_half_px.map_or(-0.5, |v| f32::from(v) / 2. - medium.content)
    }

    pub(super) fn machine_new_chat_button(
        &self,
        new_machine: Machine,
        key: &str,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let new_shortcut =
            crate::platform::conventions::Conventions::current().format_primary_shortcut("T");
        let new_btn_group: SharedString = format!("agent-sidebar-rail-new-btn-{}", key).into();
        let new_hover_bg = t.hover;
        let new_sel = format!("agent-sidebar-rail-new-wrap-{}", key);
        div()
            .id(SharedString::from(format!(
                "agent-sidebar-rail-new-{}",
                key
            )))
            .debug_selector(move || new_sel.clone())
            .group(new_btn_group.clone())
            .aria_label(tr("puppytwo.sidebar.newChat"))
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
            .on_click(cx.listener(move |s, _, window, cx| {
                if s.sidebar_computers(cx) {
                    if s.search_open {
                        s.clear_search(window, cx);
                    }
                    s.list_state.scroll_to(ListOffset::default());
                }
                s.new_chat_on_machine(new_machine.clone(), window, cx);
            }))
            .child(
                Icon::new("square-pen")
                    .with_size(px(visuals::sidebar().rail_icon))
                    .color(t.sidebar_text)
                    .group_hover_color(new_btn_group, t.text),
            )
    }

    /// The system mark and name share one inspection target. Header actions
    /// remain separate so a truncated name cannot displace New chat.
    pub(super) fn render_rail_list_header(
        &self,
        t: &Theme,
        header: &Header,
        cx: &Context<Self>,
    ) -> AnyElement {
        let machines = &self.layout.rail_machines;
        let active_machine = self.sessions.read(cx).active_machine();
        if self.overview {
            return h_flex()
                .h(px(header.height_px as f32))
                .flex_none()
                .items_center()
                .pl(px(visuals::spacing().panel))
                .mt(px(visuals::spacing().tight))
                .text_size(px(theme::ty().left.content))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child(tr("ade.overview.title"))
                .into_any_element();
        }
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
                        Icon::new("search")
                            .small()
                            .stroke(visuals::sidebar().action_stroke),
                    )
                    .color(t.ink_secondary())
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
        let details = self.card_skin.visuals.components.sidebar.machine_details;
        let offline = m.remote_online == Some(false);
        let platform = match &m.machine {
            Machine::Local => Some(po_client::server_access::local::platform()),
            Machine::Remote(device) => crate::features::computers::current(cx)
                .and_then(|c| c.other_device(device))
                .map(|d| d.platform.as_str()),
            Machine::Cloud(_) => Some("linux"),
        };
        let os = system_icon(platform);
        let detail = match &m.machine {
            Machine::Remote(device) => crate::features::computers::current(cx).and_then(|catalog| {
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
        let name_color = if offline {
            t.muted
        } else if self.view.groups_by_path() {
            t.text
        } else {
            t.ink_secondary()
        };
        let title_size = Self::machine_title_size(header.title_size_half_px);
        let new_btn = self.machine_new_chat_button(new_machine, &m.key, t, cx);

        let more_sel = format!("agent-sidebar-rail-more-wrap-{}", m.key);
        let more_btn = div()
            .flex_shrink_0()
            .debug_selector(move || more_sel.clone())
            .child(
                RowActionButton::more(SharedString::from(format!(
                    "agent-sidebar-rail-more-{}",
                    m.key
                )))
                .color(t.ink_secondary())
                .label(tr("puppytwo.sidebar.more"))
                .no_tooltip()
                .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    s.open_menu(menu_target.clone(), e.position(), cx);
                })),
            );
        // Each slot takes its existing bound element at most once. No event
        // handler or machine id ever comes from the template.
        let inactive = |icon: &'static str| {
            div()
                .size(px(metric::TREE_ROW_ACTION_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.45)
                .child(
                    Icon::new(icon)
                        .with_size(px(visuals::sidebar().rail_icon))
                        .color(t.muted),
                )
                .into_any_element()
        };
        // Settings, notification preferences and hiding are available offline.
        let mut more = Some(more_btn.into_any_element());
        let mut new_chat = if offline {
            Some(inactive("square-pen"))
        } else {
            (!m.is_remote() || m.remote_can_chat).then(|| new_btn.into_any_element())
        };
        let header_pl = self.machine_mark_left();
        let selector = format!("agent-sidebar-rail-header-{}", m.key);
        let heading = h_flex()
            .id("agent-sidebar-rail-header")
            .group(header_group)
            .debug_selector(move || selector.clone())
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .h(px(header.height_px as f32))
            .mt(px(visuals::spacing().normal))
            .mb(px(visuals::spacing().micro))
            .pl(px(header_pl))
            .pr(px(if self.view.groups_by_path() {
                metric::SIDEBAR_ROW_RIGHT_GAP
            } else {
                metric::SIDEBAR_ROW_RIGHT_GAP + metric::TREE_ROW_ACTION_INSET
            }))
            .gap(px(visuals::spacing().inline))
            .items_center()
            .justify_between();
        let os_sel = format!("agent-sidebar-rail-header-os-{}", m.key);
        let identity = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(visuals::spacing().micro))
            .child(
                h_flex()
                    .id("agent-sidebar-rail-header-inspect")
                    .when_some(detail.filter(|_| details), |d, text| {
                        d.tooltip(tooltip(text))
                    })
                    .min_w_0()
                    .items_center()
                    .gap(px(self.identity_gap()))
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
                            surface: InspectComputerSurface::Switch,
                        });
                    }))
                    .child(
                        div()
                            .debug_selector(move || os_sel.clone())
                            .flex_none()
                            .size(px(ROW_MARK))
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(if offline { 0.5 } else { 1. })
                            .child(
                                Icon::new(os)
                                    .with_size(px(visuals::sidebar().rail_icon))
                                    .color(t.ink_secondary()),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "agent-sidebar-rail-header-title".into())
                            .min_w_0()
                            .truncate()
                            .text_size(px(title_size))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(name_color)
                            .child(title),
                    ),
            );
        let heading = if let Some(render) = self.card_skin.regions.machine_header {
            let mut ui = po_ui_templates::native::MachineHeaderUi {
                inks: crate::features::ui_templates::inks(t),
                name: m.display_name.clone(),
                running: m.working(),
                offline,
                identity: Some(identity.into_any_element()),
                more,
                new_chat,
                search: Some(search_btn().into_any_element()),
            };
            let content = render(&mut ui);
            heading
                .child(content)
                .children(ui.more)
                .children(ui.new_chat)
                .into_any_element()
        } else {
            let mut button = |id: &HeaderButton| match id {
                HeaderButton::More => more.take(),
                HeaderButton::NewChat => new_chat.take(),
                HeaderButton::Search => Some(search_btn().into_any_element()),
            };
            let after_title: Vec<_> = header.after_title.iter().filter_map(&mut button).collect();
            let trailing: Vec<_> = header.trailing.iter().filter_map(&mut button).collect();
            heading
                .child(identity.children(after_title))
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(header.trailing_gap_px as f32))
                        .children(trailing),
                )
                .into_any_element()
        };
        if details {
            return heading;
        }
        let Some(detail) = m.remote_online.and_then(|online| {
            let catalog = crate::features::computers::current(cx)?;
            Some(catalog.machine_detail(catalog.other_device(&m.key)?, online))
        }) else {
            return heading;
        };
        v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .child(heading)
            .child(
                div()
                    .debug_selector(|| "agent-sidebar-machine-scope".into())
                    .pl(px(self.machine_name_left()))
                    .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
                    .text_size(px(theme::ty().left.meta))
                    .text_color(t.muted)
                    .truncate()
                    .child(detail),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/agent_sidebar/rail.rs"]
mod unit_tests;

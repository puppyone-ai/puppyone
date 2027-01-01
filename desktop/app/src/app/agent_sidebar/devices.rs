//! Device home experiment. A heading selects a computer, so expansion follows
//! the active session instead of changing the user's saved section folds.
use super::layout::{CardRowStyle, LayoutBuilder, SidebarLayout, SidebarRowKind};
use super::model::MachineDescriptor;
use super::*;
use crate::app::chrome::window_frame::title_bar;

pub(in crate::app) fn device_icon(machine: &Machine, cx: &App) -> &'static str {
    match machine {
        Machine::Cloud(_) => "cloud",
        Machine::Local => rail::system_icon(Some(po_client::server_access::local::platform())),
        Machine::Remote(id) => rail::system_icon(
            crate::features::computers::current(cx)
                .and_then(|c| c.other_device(id))
                .map(|d| d.platform.as_str()),
        ),
    }
}

impl AgentSidebar {
    pub(in crate::app) fn sidebar_computers(&self, cx: &App) -> bool {
        self.preferences
            .read(cx)
            .state
            .experimental
            .sidebar_computers
    }

    /// How the page with every device looks on the right side.
    pub(in crate::app) fn device_wall(&self, cx: &App) -> crate::features::settings::DeviceWall {
        self.preferences.read(cx).state.experimental.device_wall
    }

    pub(in crate::app) fn browsing_device(&self, generation: u64) -> bool {
        self.devices.browsing_generation == Some(generation)
    }

    /// Keep the list's measured height and scroll offset in chat coordinates.
    /// A long history must never move another computer off screen.
    pub(super) fn device_chats(
        &self,
        builder: LayoutBuilder,
        s: &Sessions,
        machines: &[MachineDescriptor],
        query: Option<&str>,
        stride: f32,
        cx: &App,
    ) -> Option<SidebarLayout> {
        let mut builder = builder;
        let active = s.active_machine();
        let mut index = 0;
        for m in machines {
            if m.creating || (query.is_none() && m.machine != active) {
                continue;
            }
            let cards = self.overview_cards(s, &m.machine, cx);
            if query.is_none() {
                Self::append_directory_issue(&mut builder, s, m, cx);
                let draft = Self::device_draft(s, m)
                    && (self.devices.composing.as_ref() == Some(&active)
                        || s.has_composer_content(cx));
                // Titles, run state and selection are resolved when a visible row
                // paints. Changing only those needs no new row model or scroll work.
                if !draft && builder.cursor_y() == 0. && !cards.is_empty()
                    && self.layout.mode == builder.mode && self.layout.row_stride == stride
                    && self.devices.showing(&active)
                    && self.layout.rows.len() == cards.len()
                    && self.layout.rows.iter().zip(&cards).all(|(row, card)| {
                        matches!(&row.kind, SidebarRowKind::Card { card_id, place, .. }
                            if *card_id == card.id && place.machine == card.machine && place.space == card.space)
                    })
                    && self.layout.rail_machines.iter().map(|m| &m.machine)
                        .eq(machines.iter().map(|m| &m.machine))
                {
                    return None;
                }
                if draft {
                    builder.push_row(
                        format!("device-draft:{}", m.key),
                        stride,
                        SidebarRowKind::DeviceDraft,
                    );
                } else if cards.is_empty() && builder.cursor_y() == 0. {
                    builder.push_row(
                        format!("device-empty:{}", m.key),
                        stride,
                        SidebarRowKind::DeviceEmpty,
                    );
                }
            }
            let mut first = true;
            for card in cards {
                if let Some(q) = query {
                    if !Self::card_matches(s, card, q) {
                        continue;
                    }
                    if first {
                        builder.push_row(
                            format!("device-results:{}", m.key),
                            SEARCH_HEIGHT,
                            SidebarRowKind::DeviceSearchGroup(m.display_name.clone()),
                        );
                        first = false;
                    }
                }
                builder.push_row(
                    format!("card:{}", card.id),
                    stride,
                    SidebarRowKind::Card {
                        card_id: card.id.clone(),
                        place: card.place(),
                        display_index: index,
                        style: CardRowStyle::Standard,
                        indent: 0.,
                        subtitle: None,
                    },
                );
                index += 1;
            }
        }
        if query.is_some() && index == 0 {
            builder.push_row(
                "search:no-matches".into(),
                SEARCH_HEIGHT,
                SidebarRowKind::NoMatches,
            );
        }
        Some(builder.finish())
    }

    pub(super) fn device_sidebar(
        &self,
        list: Option<AnyElement>,
        t: &Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let edge = rail::PickerSlots::edge();
        let titlebar = self.picker_slots.get().is_some_and(|slot| slot.in_titlebar);
        let header = self.card_skin.visuals.components.pane_header.height;
        let machines = &self.layout.rail_machines;
        let active = self.sessions.read(cx).active_machine();
        let current = machines.iter().position(|m| m.machine == active);
        let can_chat = current
            .map(|i| &machines[i])
            .filter(|m| !m.creating && (!m.is_remote() || m.remote_can_chat));
        let top = h_flex()
            .h(px(header))
            .flex_none()
            .items_center()
            .gap(px(visuals::spacing().tight))
            .pr(px(metric::SIDEBAR_ROW_RIGHT_GAP))
            .when(titlebar, |d| {
                d.child(
                    title_bar::drag_area("header-drag-sidebar-leading")
                        .w(px(rail::PickerSlots::leading()))
                        .flex_none(),
                )
            })
            .when(!titlebar, |d| d.pl(px(metric::SIDEBAR_ROW_LEFT_GAP)))
            .child(
                title_bar::drag_area("header-drag-sidebar")
                    .flex_1()
                    .min_w_0(),
            )
            .children(self.catalog_retry_tile(edge, t, cx))
            .when_some(can_chat, |d, m| {
                d.child(
                    div()
                        .debug_selector(|| "agent-sidebar-device-new-chat".into())
                        .child(self.machine_new_chat_button(m.machine.clone(), &m.key, t, cx)),
                )
            });

        // Fit short histories to their content. For long histories the
        // computer rows take precedence and the list gets the remainder.
        let searching = self.query(cx).is_some();
        let (before, rest) = machines.split_at(current.unwrap_or(machines.len()));
        let (selected, after) = rest.split_at(usize::from(current.is_some()));
        let space = visuals::spacing();
        let stride = theme::sidebar_stride();
        let reserve = header * (if titlebar { 1. } else { 2. })
            + stride * 2.
            + if self.search_open {
                SEARCH_HEIGHT + space.inline
            } else {
                0.
            }
            + self.layout.total_height.min(stride)
            + space.tight;
        let room = (f32::from(window.viewport_size().height) - reserve).max(stride);
        let count = machines.len().max(1);
        let min_row = metric::TREE_ROW_ACTION_SIZE;
        // Keep the active name. Only if a single column of minimum-size
        // targets no longer fits, pack neighbours on either side as icons.
        // Allow an extra row for the two partial chunks around the active one.
        let max_rows = ((room / min_row).floor() as usize).max(3);
        let columns = if count > max_rows {
            (count - 1).div_ceil(max_rows - 2)
        } else {
            1
        };
        let height = (room / count as f32).clamp(min_row, stride);
        let mut stack = v_flex()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .pt(px(space.tight));
        let mut list = list;
        let mut add_group = |mut stack: Div, group: &[MachineDescriptor]| {
            for chunk in group.chunks(columns) {
                let mut row = h_flex()
                    .flex_none()
                    .h(px(height))
                    .px(px(visuals::spacing().normal))
                    .items_center()
                    .w_full();
                for m in chunk {
                    row = row.child(self.device_heading(
                        m,
                        m.machine == active,
                        chunk.len() > 1,
                        t,
                        cx,
                    ));
                }
                stack = stack.child(row);
                if !searching {
                    for m in chunk {
                        let live = if m.machine == active && !self.devices.folded {
                            list.take()
                        } else {
                            None
                        };
                        stack = stack.children(self.device_body(m, live, t, cx));
                    }
                }
            }
            stack
        };
        stack = add_group(stack, before);
        stack = add_group(stack, selected);
        stack = add_group(stack, after);
        if searching {
            stack = stack.child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .max_h(px(self.layout.total_height))
                    .overflow_hidden()
                    .children(list),
            );
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .child(top)
            .when(self.search_open, |d| d.child(self.render_search(t, cx)))
            .child(stack)
            .child(self.render_account_footer(t, cx))
            .into_any_element()
    }

    pub(super) fn device_draft(s: &Sessions, m: &MachineDescriptor) -> bool {
        (!m.is_remote() || m.remote_can_chat)
            && !s.has_pending_card()
            && s.shown()
                .and_then(|id| s.library().card(id))
                .is_none_or(|c| !s.listed(c))
    }

    pub(super) fn device_draft_row(
        &self,
        height: f32,
        closing: bool,
        t: &Theme,
        cx: &App,
    ) -> AnyElement {
        let margin = visuals::spacing().normal;
        let show_icon = self.show_session_icons(cx);
        let left = if show_icon {
            self.machine_mark_left()
        } else {
            self.machine_name_left()
        };
        h_flex()
            .when(!closing, |d| {
                d.debug_selector(|| "agent-sidebar-device-draft".into())
            })
            .h(px(height))
            .mx(px(margin))
            .items_center()
            .pl(px(left - margin))
            .gap(px(self.identity_gap()))
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .bg(t.selected)
            .text_size(px(theme::conversation_size()))
            .text_color(t.text)
            .children(show_icon.then(|| {
                Icon::new("message-square")
                    .with_size(px(ROW_MARK))
                    .color(t.muted)
            }))
            .child(tr("puppytwo.sidebar.newChat"))
            .into_any_element()
    }

    fn device_heading(
        &self,
        m: &MachineDescriptor,
        active: bool,
        compact: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let key = &m.key;
        let selector = format!("agent-sidebar-device-{key}");
        let group = SharedString::from(selector.clone());
        let menu = match &m.machine {
            Machine::Local => MenuTarget::LocalMachine,
            Machine::Cloud(id) => MenuTarget::CloudMachine(id.clone()),
            Machine::Remote(id) => MenuTarget::RemoteMachine(id.clone()),
        };
        let more = menu.clone();
        let machine = m.machine.clone();
        let presence = m.presence(self.sessions.read(cx), cx);
        let label = format!("{} · {}", m.display_name, presence.label());
        let offline = m.remote_online == Some(false);
        let creating = m.creating;
        // Running chats already animate the computer mark. Keep attention
        // beside the name, separate from the computer's connection light.
        let attention = m
            .summary
            .mark
            .filter(|mark| !active && !creating && !offline && *mark != Mark::Running);
        let mark_id = format!("agent-sidebar-device-mark-{key}");
        let title_id = format!("agent-sidebar-device-title-{key}");
        let toggle = !compact && !creating && !m.is_remote() && !self.search_open;
        let chevron_id = format!("agent-sidebar-device-chevron-{key}");
        let size = Self::machine_title_size(
            self.view
                .machine_header
                .as_ref()
                .and_then(|h| h.title_size_half_px),
        );
        let text = if offline {
            t.ink_tertiary()
        } else if active {
            t.text
        } else {
            t.ink_secondary()
        };
        h_flex()
            .id(group.clone())
            .debug_selector(move || selector.clone())
            .group(group.clone())
            .h_full()
            .flex_1()
            .min_w_0()
            .when(!compact, |d| {
                d.pl(px(self.machine_mark_left() - visuals::spacing().normal))
                    .pr(px(metric::TREE_ROW_ACTION_INSET))
                    .gap(px(self.identity_gap()))
            })
            .when(compact, |d| {
                d.justify_center().when(active, |d| d.bg(t.selected))
            })
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .items_center()
            .hover(move |d| d.bg(t.hover))
            .cursor(theme::clickable_cursor())
            .aria_label(label.clone())
            .tooltip(tooltip(label))
            .on_click(cx.listener(move |side, e: &ClickEvent, w, cx| {
                if creating {
                    cx.emit(AgentSidebarEvent::ShowCreatingMachineStatus);
                    return;
                }
                if side.search_open {
                    side.clear_search(w, cx);
                } else if active && !machine.is_remote() {
                    side.devices.folded = !side.devices.folded;
                    side.mark_dirty(cx);
                    return;
                }
                side.select_rail_machine(machine.clone(), e.position(), w, cx);
                // Opening an empty computer mounts a blank launcher. It does
                // not by itself express an intent to start cloud compute.
                if let Machine::Cloud(project) = &machine {
                    let context = side.sessions.read(cx).context();
                    if context.matches_cloud(project) {
                        side.devices.browsing_generation = Some(context.generation());
                    }
                }
            }))
            .when(!creating, |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |side, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        side.open_menu(menu.clone(), e.position, cx);
                    }),
                )
            })
            .child(
                div()
                    .debug_selector(move || mark_id.clone())
                    .flex_none()
                    .size(px(ROW_MARK))
                    .relative()
                    .child(
                        div()
                            .size_full()
                            .when(offline, |d| d.opacity(0.5))
                            .when(toggle, |d| d.group_hover(group.clone(), |d| d.invisible()))
                            .child(
                                ComputerMark::from_identity(&m.identity)
                                    .size(ROW_MARK)
                                    .attached_phone(self.local_phone && m.is_local())
                                    .busy(m.working(), format!("device-busy-{key}")),
                            ),
                    )
                    .when(compact, |d| {
                        d.child(
                            h_flex()
                                .absolute()
                                .right(px(-3.))
                                .bottom(px(-3.))
                                .size(px(visuals::sidebar().led_outer))
                                .rounded_full()
                                .bg(t.sidebar)
                                .items_center()
                                .justify_center()
                                .child(presence.light(key, t)),
                        )
                    })
                    .when(toggle, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .debug_selector(move || chevron_id.clone())
                                .invisible()
                                .group_hover(group.clone(), |d| d.visible())
                                .child(
                                    Icon::new("chevron-right")
                                        .rotate(
                                            self.devices.openness(&m.machine)
                                                * std::f32::consts::FRAC_PI_2,
                                        )
                                        .small()
                                        .stroke(visuals::sidebar().action_stroke)
                                        .color(t.text),
                                ),
                        )
                    }),
            )
            .when(!compact, |d| {
                d.child(
                    h_flex()
                        .debug_selector(move || title_id.clone())
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(visuals::spacing().mark))
                        .text_color(text)
                        .text_size(px(size))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().min_w_0().truncate().child(m.display_name.clone()))
                        .when_some(attention, |d, mark| {
                            d.child(Self::status_mark(mark, key, visuals::sidebar().rail_icon))
                        }),
                )
            })
            .when(!compact, |d| {
                d.child(self.device_trailing(m, presence.light(key, t), group, more, cx))
            })
    }

    /// Status and More share the rightmost slot. Hover and opening the menu
    /// change only what is painted, never the space available to the title.
    fn device_trailing(
        &self,
        m: &MachineDescriptor,
        light: Div,
        group: SharedString,
        menu: MenuTarget,
        cx: &Context<Self>,
    ) -> Div {
        let key = &m.key;
        let open = self.menu.as_ref().is_some_and(|item| item.target == menu);
        let edge = px(metric::TREE_ROW_ACTION_SIZE);
        h_flex()
            .relative()
            .flex_none()
            .size(edge)
            .items_center()
            .justify_center()
            .child(
                div()
                    .when(open, |d| d.invisible())
                    .when(!m.creating, |d| {
                        d.group_hover(group.clone(), |d| d.invisible())
                    })
                    .child(light),
            )
            .when(!m.creating, |d| {
                let selector = format!("agent-sidebar-device-more-{key}");
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .debug_selector(move || selector.clone())
                        .when(!open, |d| d.invisible().group_hover(group, |d| d.visible()))
                        .child(
                            RowActionButton::more(SharedString::from(format!("device-more-{key}")))
                                .label(tr("puppytwo.sidebar.more"))
                                .open(open)
                                .on_click(cx.listener(move |side, e: &ClickEvent, _, cx| {
                                    cx.stop_propagation();
                                    side.open_menu(menu.clone(), e.position(), cx);
                                })),
                        ),
                )
            })
    }
}

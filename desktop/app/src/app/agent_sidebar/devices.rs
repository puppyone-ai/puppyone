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
    ) -> SidebarLayout {
        let mut builder = builder.with_rail_machines(machines.to_vec());
        let active = s.active_machine();
        let mut index = 0;
        for m in machines {
            if m.creating || (query.is_none() && m.machine != active) {
                continue;
            }
            if query.is_none() {
                Self::append_directory_issue(&mut builder, s, m, cx);
                if Self::device_draft(s, m) {
                    builder.push_row(
                        format!("device-draft:{}", m.key),
                        stride,
                        SidebarRowKind::DeviceDraft,
                    );
                }
            }
            let mut first = true;
            for card in self.overview_cards(s, &m.machine, cx) {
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
        builder.finish()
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
            .filter(|m| !m.creating && !m.connecting && (!m.is_remote() || m.remote_can_chat));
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
            .children(self.overview_tile(edge, t, cx))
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
        let add_group = |mut stack: Div, group: &[MachineDescriptor]| {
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
            }
            stack
        };
        stack = add_group(stack, before);
        stack = add_group(stack, selected);
        if searching {
            stack = add_group(stack, after);
        }
        stack = stack.child(
            v_flex()
                .flex_1()
                .min_h_0()
                .max_h(px(self.layout.total_height))
                .overflow_hidden()
                .children(list),
        );
        if !searching {
            stack = add_group(stack, after);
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
            && !m.connecting
            && !s.has_pending_card()
            && s.shown()
                .and_then(|id| s.library().card(id))
                .is_none_or(|c| !s.listed(c))
    }

    pub(super) fn device_draft_row(&self, height: f32, t: &Theme) -> AnyElement {
        let margin = visuals::spacing().normal;
        h_flex()
            .debug_selector(|| "agent-sidebar-device-draft".into())
            .h(px(height))
            .mx(px(margin))
            .items_center()
            .pl(px(self.machine_mark_left() - margin))
            .gap(px(self.identity_gap()))
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .bg(t.selected)
            .text_size(px(theme::conversation_size()))
            .text_color(t.text)
            .child(
                Icon::new("message-square")
                    .with_size(px(ROW_MARK))
                    .color(t.muted),
            )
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
        let offline = m.remote_online == Some(false);
        let creating = m.creating;
        let busy = creating || m.connecting;
        let mark_id = format!("agent-sidebar-device-mark-{key}");
        let title_id = format!("agent-sidebar-device-title-{key}");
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
                d.justify_center()
                    .tooltip(tooltip(m.display_name.to_string()))
                    .when(active, |d| d.bg(t.selected))
            })
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .items_center()
            .hover(move |d| d.bg(t.hover))
            .cursor(theme::clickable_cursor())
            .aria_label(m.display_name.clone())
            .on_click(cx.listener(move |side, e: &ClickEvent, w, cx| {
                if creating {
                    cx.emit(AgentSidebarEvent::ShowCreatingMachineStatus);
                    return;
                }
                if side.search_open {
                    side.clear_search(w, cx);
                }
                side.select_rail_machine(machine.clone(), e.position(), w, cx);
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
                    .when(offline, |d| d.opacity(0.5))
                    .child(
                        ComputerMark::from_identity(&m.identity)
                            .size(ROW_MARK)
                            .attached_phone(self.local_phone && m.is_local())
                            .busy(m.working(), format!("device-busy-{key}")),
                    ),
            )
            .when(!compact, |d| {
                d.child(
                    div()
                        .debug_selector(move || title_id.clone())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(text)
                        .text_size(px(size))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(m.display_name.clone()),
                )
            })
            .when(!compact && offline, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(visuals::labels().small))
                        .text_color(t.muted)
                        .child(tr("hosts.catalog.offline")),
                )
            })
            .when(!compact && busy, |d| {
                d.child(Spinner::new(
                    SharedString::from(format!("device-opening-{key}")),
                    t.hover,
                    t.muted,
                ))
            })
            .when(!compact && !active && !offline && !busy, |d| {
                d.when_some(m.summary.mark, |d, mark| {
                    d.child(Self::status_mark(mark, key, visuals::sidebar().rail_icon))
                })
            })
            .when(!compact && !creating, |d| {
                d.child(
                    div().invisible().group_hover(group, |d| d.visible()).child(
                        RowActionButton::more(SharedString::from(format!("device-more-{key}")))
                            .label(tr("puppytwo.sidebar.more"))
                            .on_click(cx.listener(move |side, e: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                side.open_menu(more.clone(), e.position(), cx);
                            })),
                    ),
                )
            })
    }
}

//! Device home experiment. A heading selects a computer, so expansion follows
//! the active session instead of changing the user's saved section folds.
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

    pub(super) fn device_sidebar(
        &self,
        list: Option<AnyElement>,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let edge = rail::PickerSlots::edge();
        let titlebar = self.picker_slots.get().is_some_and(|slot| slot.in_titlebar);
        let top = h_flex()
            .h(px(self.card_skin.visuals.components.pane_header.height))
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
            .child(self.add_computer_tile("agent-sidebar-device-add", edge, t, cx));
        v_flex()
            .flex_1()
            .min_h_0()
            .child(top)
            .when(self.search_open, |d| d.child(self.render_search(t, cx)))
            .children(list)
            .child(self.render_account_footer(t, cx))
            .into_any_element()
    }

    pub(super) fn device_heading_height() -> f32 {
        theme::control() + visuals::spacing().inline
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
        h_flex()
            .debug_selector(|| "agent-sidebar-device-draft".into())
            .h(px(height))
            .items_center()
            .pl(px(visuals::sidebar().row_inset + BODY_INSET))
            .gap(px(visuals::spacing().normal))
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .bg(t.selected)
            .text_size(px(theme::conversation_size()))
            .text_color(t.text)
            .child(Icon::new("plus").small().color(t.muted))
            .child(tr("puppytwo.sidebar.newChat"))
            .into_any_element()
    }

    pub(super) fn device_heading(
        &self,
        s: &Sessions,
        m: &MachineDescriptor,
        pinned: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = s.active_machine() == m.machine;
        let offline = m.remote_online == Some(false);
        let key = if pinned {
            format!("pinned-{}", m.key)
        } else {
            m.key.clone()
        };
        let selector = format!("agent-sidebar-device-{key}");
        let group = SharedString::from(selector.clone());
        let menu = match &m.machine {
            Machine::Local => MenuTarget::LocalMachine,
            Machine::Cloud(id) => MenuTarget::CloudMachine(id.clone()),
            Machine::Remote(id) => MenuTarget::RemoteMachine(id.clone()),
        };
        let more = menu.clone();
        let machine = m.machine.clone();
        let new_chat = active
            && !m.connecting
            && (!m.is_remote() || m.remote_can_chat)
            && !Self::device_draft(s, m);
        let ink = if offline {
            t.ink_tertiary()
        } else if active {
            t.text
        } else {
            t.ink_secondary()
        };
        let new_id = format!("agent-sidebar-device-new-{key}");
        h_flex()
            .id(group.clone())
            .debug_selector(move || selector.clone())
            .group(group.clone())
            .h(px(Self::device_heading_height()))
            .w_full()
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(visuals::spacing().inline))
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .items_center()
            .hover(move |d| d.bg(t.hover))
            .cursor(theme::clickable_cursor())
            .aria_label(m.display_name.clone())
            .on_click(cx.listener(move |side, e: &ClickEvent, w, cx| {
                side.select_rail_machine(machine.clone(), e.position(), w, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |side, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    side.open_menu(menu.clone(), e.position, cx);
                }),
            )
            .child(
                ComputerMark::from_identity(&m.identity)
                    .size(AVATAR)
                    .attached_phone(self.local_phone && m.is_local())
                    .busy(m.working(), format!("device-busy-{key}")),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(visuals::spacing().inline))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(ink)
                            .text_size(px(theme::ty().left.content))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .child(m.display_name.clone()),
                    )
                    .child(
                        Icon::new(device_icon(&m.machine, cx))
                            .with_size(px(visuals::labels().meta))
                            .color(t.ink_tertiary()),
                    ),
            )
            .when(offline, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(visuals::labels().small))
                        .text_color(t.muted)
                        .child(tr("hosts.catalog.offline")),
                )
            })
            .when(m.connecting, |d| {
                d.child(Spinner::new(
                    SharedString::from(format!("device-opening-{key}")),
                    t.hover,
                    t.muted,
                ))
            })
            .when(!active && !offline && !m.connecting, |d| {
                d.when_some(m.summary.mark, |d, mark| {
                    d.child(Self::status_mark(mark, &key, visuals::sidebar().rail_icon))
                })
            })
            .child(
                div().invisible().group_hover(group, |d| d.visible()).child(
                    RowActionButton::more(SharedString::from(format!("device-more-{key}")))
                        .label(tr("puppytwo.sidebar.more"))
                        .on_click(cx.listener(move |side, e: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            side.open_menu(more.clone(), e.position(), cx);
                        })),
                ),
            )
            .when(new_chat, |d| {
                d.child(
                    div().debug_selector(move || new_id.clone()).child(
                        RowActionButton::new(
                            SharedString::from(format!("device-plus-{key}")),
                            Icon::new("plus").small(),
                        )
                        .label(tr("puppytwo.sidebar.newChat"))
                        .on_click(cx.listener(|side, _, w, cx| {
                            cx.stop_propagation();
                            side.new_chat_in_active_machine(w, cx);
                        })),
                    ),
                )
            })
    }
}

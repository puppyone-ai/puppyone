//! Every computer on the right side of the window, while the left sidebar
//! lists them (`sidebar_computers`). The chat stays in the middle: nothing here
//! selects a chat except the button that says so.
//!
//! One page keeps a large picture of one device above small ones of the others.
//! Two levels start with all of them and go inside one.
use super::device_wall::phone_picture;
use super::grid::activate;
use super::*;
use crate::{
    app::right_sidebar::{Look, PanelHeader, collapse_button, panel_button, panel_tab},
    features::{
        flags,
        settings::{ComputersPanel, Page},
    },
    ui::components::{Button, ButtonVariant, MenuItem, MenuVariant, PopoverMenu},
};
use gpui_kit::component::Sizable as _;
use std::time::Instant;

/// A row or a wall of small devices.
#[derive(Clone, Copy)]
struct Tiles {
    columns: usize,
    width: f32,
    gap: f32,
}

impl Tiles {
    /// The others under the one in view: small enough to all stay on the page.
    fn others(count: usize, room: f32, crowded: bool) -> Self {
        let wide = room > 400.;
        let columns = match (wide, count) {
            (true, 4..) => 4,
            (true, _) => 3,
            (false, 5..) => 3,
            (false, _) if crowded => 3,
            _ => 2,
        };
        let gap = if columns > 2 && !wide { 10. } else { 16. };
        Self::fit(columns, room, gap)
    }

    /// Reserve the same tracks while computers are still being discovered.
    /// A new column needs a little spare room. Keep it until it no longer fits.
    fn wall(room: f32, previous: usize) -> Self {
        const MIN_CARD: f32 = 132.;
        const BUFFER: f32 = 10.;
        let gap = visuals::spacing().panel;
        let fit = |space: f32| ((space + gap) / (MIN_CARD + gap)).floor() as usize;
        let columns = fit(room - BUFFER).max(previous.min(fit(room))).max(1);
        Self::fit(columns, room, gap)
    }

    fn fit(columns: usize, room: f32, gap: f32) -> Self {
        Self {
            columns,
            width: ((room + gap) / columns as f32 - gap).max(1.),
            gap,
        }
    }

    fn lay(
        self,
        mut cards: Vec<AnyElement>,
        phone: Option<AnyElement>,
        add: Option<AnyElement>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        // A phone starts a new row. Add device always takes the next free cell.
        if let Some(phone) = phone {
            self.append_rows(&mut rows, cards);
            cards = vec![phone];
        }
        cards.extend(add);
        self.append_rows(&mut rows, cards);
        rows
    }

    fn append_rows(self, rows: &mut Vec<AnyElement>, cards: Vec<AnyElement>) {
        let mut cards = cards.into_iter().peekable();
        while cards.peek().is_some() {
            rows.push(
                h_flex()
                    .flex_none()
                    .items_start()
                    .gap(px(self.gap))
                    .children(cards.by_ref().take(self.columns))
                    .into_any_element(),
            );
        }
    }
}

/// Interpolate the actual buttons, so their hit areas and measured pictures
/// stay together. Only a change of tracks starts a transition, never each
/// pixel of a drag. Reversing starts at the last frame on screen.
#[derive(Default)]
pub(super) struct WallGrid {
    columns: usize,
    displayed: Vec<Rect>,
    transition: Option<(Instant, Vec<Rect>)>,
}

impl WallGrid {
    fn layout(
        &mut self,
        room: f32,
        computers: usize,
        phone: bool,
        add: bool,
        window: &Window,
        cx: &App,
    ) {
        let tiles = Tiles::wall(room, self.columns);
        let count = computers + usize::from(phone) + usize::from(add);
        let now = cx.background_executor().now();
        if cx.reduce_motion() || self.displayed.len() != count {
            self.transition = None;
        } else if self.columns != tiles.columns {
            self.transition = Some((now, std::mem::take(&mut self.displayed)));
        }
        self.columns = tiles.columns;
        let progress = self.transition.as_ref().map_or(1., |(start, _)| {
            now.saturating_duration_since(*start).as_secs_f32() / 0.18
        });
        if progress >= 1. {
            self.transition = None;
        } else {
            window.request_animation_frame();
        }

        let space = visuals::spacing();
        let height = (tiles.width / ASPECT).round() + space.tight + visuals::lines().heading;
        // The phone begins a fresh row. Add device takes the next free cell.
        let extra = if phone {
            computers.next_multiple_of(self.columns)
        } else {
            computers
        };
        self.displayed.clear();
        for i in 0..count {
            let slot = if i < computers {
                i
            } else {
                extra + i - computers
            };
            let x = (slot % self.columns) as f32 * (tiles.width + tiles.gap);
            let y = (slot / self.columns) as f32 * (height + space.panel);
            let target = Rect::new(x, y, tiles.width, height);
            let rect = match &self.transition {
                Some((_, from)) => motion::interpolate(from[i], target, progress),
                None => target,
            };
            self.displayed.push(rect);
        }
    }
}

impl Scene<'_> {
    /// The right side, while it looks at the computers instead of following
    /// the chat. `None` leaves the ordinary drawer in place.
    pub(super) fn computers_panel(
        &mut self,
        frame: &views::ViewFrame<'_>,
        window: &Window,
        cx: &Context<Shell>,
    ) -> Option<EndSurface> {
        let side = self.sidebar.read(cx);
        let look = frame.panes.end.as_ref().and_then(|_| side.look(cx));
        if frame.opening || look != Some(Look::Wall) {
            self.agent.overview.wall_grid = WallGrid::default();
        }
        let look = look?;
        let style = side.computers_panel()?;
        let one_page = style == ComputersPanel::OnePage;
        let space = visuals::spacing();
        let pad = space.group;
        let room = (frame.layout.auxiliary.w - theme::metric::DRAWER_CONTENT_INSET - 2. * pad)
            .floor()
            .max(1.);
        let computers = self.agent.sidebar.read(cx).computers(cx);
        let moving = self.panel_reflow(&computers, window, cx);
        if moving.is_none() {
            self.agent.overview.tiles.borrow_mut().clear();
        }
        let phone = self.sidebar.read(cx).has_local_phone(cx);
        let others = one_page.then(|| self.others(&computers, &look, phone, room, cx));
        let current = look
            .machine()
            .and_then(|m| computers.iter().find(|c| &c.machine == m));
        let drawer = matches!(look, Look::Drawer(_));
        let body = if drawer {
            v_flex()
                .child(div().flex_1().min_h_0().child(if frame.opening {
                    chrome::seam::waiting_end(false, cx)
                } else {
                    self.sidebar.clone().into_any_element()
                }))
                .children(others.flatten().map(|others| {
                    others
                        .flex_none()
                        .max_h(relative(0.45))
                        .overflow_y_scroll()
                        .pl(px(theme::metric::DRAWER_CONTENT_INSET + pad))
                        .pr(px(pad))
                        .border_t_1()
                        .border_color(cx.palette().sidebar_divider)
                }))
        } else {
            let header = self.panel_header(&look, current, style, cx);
            let page = match (&look, current) {
                (Look::Phone, _) => v_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .children(self.sidebar.read(cx).phone_view(cx)),
                    )
                    .children(others.flatten().map(|others| {
                        others
                            .flex_none()
                            .max_h(relative(0.45))
                            .overflow_y_scroll()
                            .px(px(pad))
                    }))
                    .into_any_element(),
                (Look::Screen(_), Some(m)) => v_flex()
                    .id("computers-panel-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(pad))
                    .pt(px(pad))
                    .child(self.large_screen(m, room, cx))
                    .children(others.flatten().map(|others| others.flex_none()))
                    .into_any_element(),
                _ => self
                    .wall(&computers, phone, room, window, cx)
                    .into_any_element(),
            };
            v_flex()
                .pl(px(theme::metric::DRAWER_CONTENT_INSET))
                .child(header)
                .child(page)
        };
        let content = body
            .id("computers-panel")
            .debug_selector(|| "computers-panel".into())
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(cx.palette().auxiliary())
            .children(moving)
            .into_any_element();
        Some(EndSurface {
            content,
            home: false,
            drawer,
        })
    }

    /// The computer that takes the large place grows from its small picture.
    fn panel_reflow(
        &mut self,
        computers: &[Computer],
        window: &Window,
        cx: &Context<Shell>,
    ) -> Option<AnyElement> {
        self.agent.overview.reflow.as_ref()?;
        let sizes = self.agent.overview.tiles.clone();
        self.screen_reflow(
            computers,
            cx.palette().auxiliary(),
            crate::app::right_sidebar::inspector_header_height(),
            |scene, m, _, cx| {
                let width = sizes.borrow().get(&m.machine).map_or(110., |r| r.w);
                scene.device_picture(m, width, false, cx)
            },
            window,
            cx,
        )
    }

    fn panel_header(
        &self,
        look: &Look,
        current: Option<&Computer>,
        style: ComputersPanel,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let t = cx.palette();
        let mark = visuals::drawer().controls.mark;
        let mut header = PanelHeader::default();
        let title = || PanelHeader::overview_title(self.sidebar.read(cx).has_local_phone(cx));
        if style == ComputersPanel::TwoLevels && *look != Look::Wall {
            header.back = Some(
                panel_button("computers-panel-back", "chevron-left", title(), cx)
                    .on_click(activate(cx, |s, _, w, cx| s.show_all_computers(w, cx)))
                    .into_any_element(),
            );
        }
        match (look, current) {
            (Look::Phone, _) => {
                header.mark = Some(crate::app::right_sidebar::phone_mark(t.muted, mark, false));
                header.title = "iPhone".into();
                header.note = Some(tr("ade.computers.phoneNote").to_owned());
                let shell = cx.weak_entity();
                header.end.push(
                    PopoverMenu::new("computers-panel-phone-menu")
                        .anchor(Anchor::TopRight)
                        .offset(px(visuals::spacing().tight))
                        .trigger(panel_button(
                            "computers-panel-phone-more",
                            "ellipsis",
                            tr("puppytwo.sidebar.more").into(),
                            cx,
                        ))
                        .menu(move |menu, _, _| {
                            menu.variant(MenuVariant::SidebarAction)
                                .keyboard_navigation()
                                .item(
                                    MenuItem::new(tr("ade.iphone.disconnect"))
                                        .selector("computers-panel-disconnect")
                                        .icon("x")
                                        .on_click(move |_, cx| {
                                            let _ = shell.update(cx, |s, cx| {
                                                s.sidebar.update(cx, |side, cx| {
                                                    side.disconnect_phone(cx)
                                                });
                                            });
                                        }),
                                )
                        })
                        .into_any_element(),
                );
            }
            (Look::Screen(machine), Some(m)) => {
                header.mark = Some(
                    ComputerMark::from_identity(&m.identity)
                        .size(mark)
                        .still(true)
                        .into_any_element(),
                );
                header.title = m.title.to_string();
                let target = machine.clone();
                header.tabs.push(
                    panel_tab(
                        "inspector-tab-screen",
                        true,
                        tr("puppytwo.inspector.screen").to_owned(),
                        cx,
                    )
                    .on_click(activate(cx, move |s, _, w, cx| {
                        s.look_at_computer(&target, w, cx)
                    }))
                    .into_any_element(),
                );
                let target = machine.clone();
                header.tabs.push(
                    panel_tab(
                        "inspector-tab-files",
                        false,
                        tr("puppytwo.inspector.files").to_owned(),
                        cx,
                    )
                    .on_click(activate(cx, move |s, _, _, cx| {
                        s.sidebar
                            .update(cx, |side, cx| side.look_at_files(target.clone(), cx));
                    }))
                    .into_any_element(),
                );
                let wide = self.sidebar.read(cx).wide();
                let (icon, label) = if wide {
                    ("minimize-2", "ade.computers.narrow")
                } else {
                    ("maximize-2", "ade.computers.widen")
                };
                header.end.push(
                    panel_button("computers-panel-widen", icon, tr(label).to_owned(), cx)
                        .on_click(activate(cx, move |s, _, w, cx| {
                            s.widen_computer(!wide, w, cx)
                        }))
                        .into_any_element(),
                );
            }
            _ => {
                header.title = title();
                if !self.sidebar.read(cx).supports_local_phone(cx) {
                    header.end.extend(self.add_computer(cx));
                }
            }
        }
        header.end.push(
            collapse_button(tr("puppytwo.inspector.collapse"), &t)
                .on_click(activate(cx, |s, _, w, cx| {
                    s.close_workspace_sidebars(w, cx)
                }))
                .into_any_element(),
        );
        self.sidebar.read(cx).panel_header(header, cx)
    }

    /// The picture is a way in: narrow, it widens; wide, it is the computer.
    fn large_screen(&self, m: &Computer, room: f32, cx: &Context<Shell>) -> AnyElement {
        let wide = self.sidebar.read(cx).wide();
        let stage = self.monitor_stage(m, room, wide, true, cx);
        v_flex()
            .flex_none()
            .child(
                stage
                    .debug_selector(|| "computers-panel-screen".into())
                    .when(!wide && !m.offline && !m.creating, |d| {
                        d.cursor(theme::clickable_cursor())
                            .on_click(activate(cx, |s, _, w, cx| s.widen_computer(true, w, cx)))
                    }),
            )
            .child(self.status_line(m, cx))
            .into_any_element()
    }

    /// What happens on the computer in view, and the one thing to do about it.
    fn status_line(&self, m: &Computer, cx: &Context<Shell>) -> AnyElement {
        let t = cx.palette();
        let space = visuals::spacing();
        let state = self.device_state(m, cx);
        let busy = m
            .activities
            .iter()
            .find(|a| a.mark.is_some())
            .filter(|_| !m.offline);
        let waiting = busy.is_some_and(|a| a.mark == Some(Mark::Waiting));
        let asleep = state == Some("ade.overview.glass.asleep");
        let text: SharedString = match (busy, state) {
            (Some(a), _) => a.title.clone(),
            (None, Some(state)) => tr(state).into(),
            (None, None) => match &m.last_active {
                Some(when) => format!("{} · {when}", tr("ade.computers.idle")).into(),
                None => tr("ade.computers.idle").into(),
            },
        };
        let shown = self.agent.sessions.read(cx).shown();
        let action = if let Some(a) = busy.filter(|a| shown != Some(a.card.as_str())) {
            let (machine, card) = (m.machine.clone(), a.card.clone());
            Some(
                Button::new("computers-panel-chat")
                    .debug_selector(|| "computers-panel-chat".into())
                    .line_height(relative(1.4))
                    .small()
                    .when(waiting, |b| b.variant(ButtonVariant::Solid))
                    .label(tr("ade.computers.view"))
                    .on_click(activate(cx, move |s, _, w, cx| {
                        s.open_computer_chat(&machine, &card, w, cx)
                    })),
            )
        } else if asleep && let Machine::Cloud(project) = &m.machine {
            let project = project.clone();
            Some(
                Button::new("computers-panel-wake")
                    .debug_selector(|| "computers-panel-wake".into())
                    .line_height(relative(1.4))
                    .small()
                    .label(tr("ade.computers.wake"))
                    .on_click(activate(cx, move |s, _, _, cx| {
                        s.wake_computer(&project, cx)
                    })),
            )
        } else {
            None
        };
        h_flex()
            .debug_selector(|| "computers-panel-status".into())
            .h(px(theme::control() + space.normal))
            .flex_none()
            .items_center()
            .gap(px(space.inline))
            .pl(px(space.micro))
            .text_size(px(theme::ty().left.meta))
            .text_color(if waiting {
                theme::sidebar_status_waiting(t.dark)
            } else {
                t.muted
            })
            .children(busy.map(|a| AgentSidebar::overview_glyph(a.icon.as_deref(), &t)))
            .child(div().flex_1().min_w_0().truncate().child(text))
            .children(action)
            .into_any_element()
    }

    /// Every device that is not the large one, each once and always in the
    /// same order.
    fn others(
        &self,
        computers: &[Computer],
        look: &Look,
        phone: bool,
        room: f32,
        cx: &Context<Shell>,
    ) -> Option<Stateful<Div>> {
        let space = visuals::spacing();
        let on_phone = *look == Look::Phone;
        let rest = computers
            .iter()
            .filter(|c| Some(&c.machine) != look.machine());
        let count = rest.clone().count();
        let setup = self.sidebar.read(cx).supports_local_phone(cx);
        let menu = (!setup).then(|| self.add_computer(cx)).flatten();
        if count == 0 && !phone && menu.is_none() && !setup {
            return None;
        }
        let tiles = Tiles::others(count, room, on_phone);
        let cards = rest
            .map(|m| self.computer_tile(m, tiles.width, cx))
            .collect();
        let phone = (phone && !on_phone).then(|| self.phone_tile(tiles.width, cx));
        let add = setup.then(|| self.add_device_tile(tiles.width, cx));
        Some(
            v_flex()
                .id("computers-panel-others")
                .debug_selector(|| "computers-panel-others".into())
                .pb(px(space.panel))
                .gap(px(space.content))
                .child(
                    h_flex()
                        .flex_none()
                        .h(px(theme::control() + space.normal))
                        .items_center()
                        .justify_between()
                        .text_size(px(theme::ty().left.meta))
                        .text_color(cx.palette().muted)
                        .child(tr("ade.computers.others"))
                        .children(menu),
                )
                .children(tiles.lay(cards, phone, add)),
        )
    }

    fn wall(
        &mut self,
        computers: &[Computer],
        phone: bool,
        room: f32,
        window: &Window,
        cx: &Context<Shell>,
    ) -> Stateful<Div> {
        let space = visuals::spacing();
        let add = self.sidebar.read(cx).supports_local_phone(cx);
        let grid = &mut self.agent.overview.wall_grid;
        grid.layout(room, computers.len(), phone, add, window, cx);
        let cells = &self.agent.overview.wall_grid.displayed;
        let height = cells.iter().map(|r| r.bottom()).fold(0., f32::max);
        let cards = cells.iter().enumerate().map(|(i, &rect)| {
            let card = match computers.get(i) {
                Some(m) => self.computer_tile(m, rect.w, cx),
                None if phone && i == computers.len() => self.phone_tile(rect.w, cx),
                None => self.add_device_tile(rect.w, cx),
            };
            at(rect).child(card)
        });
        v_flex()
            .id("computers-panel-wall")
            .debug_selector(|| "computers-panel-wall".into())
            .flex_1()
            .min_h_0()
            .track_scroll(&self.agent.overview.panel_scroll)
            .overflow_y_scroll()
            .items_center()
            .py(px(space.group))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(room))
                    .h(px(height))
                    .children(cards),
            )
    }

    fn computer_tile(&self, m: &Computer, width: f32, cx: &Context<Shell>) -> AnyElement {
        let id = format!("computers-panel-tile-{}", m.key);
        let machine = m.machine.clone();
        let waiting = m.waiting && !m.offline;
        let picture = div()
            .relative()
            .w_full()
            .h(px((width / ASPECT).round()))
            .flex_none()
            .when(m.offline, |d| d.opacity(0.45))
            .child(self.device_picture(m, width, true, cx))
            .child(self.agent.overview.measure_tile(&m.machine, None));
        let mark = waiting.then(|| {
            AgentSidebar::status_mark(
                Mark::Waiting,
                &format!("computers-panel-{}", m.key),
                visuals::sidebar().rail_icon,
            )
        });
        self.tile(id, m.title.clone(), width, picture, mark, cx)
            .on_click(activate(cx, move |s, _, w, cx| {
                s.look_at_computer(&machine, w, cx)
            }))
            .into_any_element()
    }

    fn phone_tile(&self, width: f32, cx: &Context<Shell>) -> AnyElement {
        let picture = phone_picture(width, true, cx)
            .h(px((width / ASPECT).round()))
            .flex_none();
        self.tile(
            "computers-panel-phone".into(),
            "iPhone".into(),
            width,
            picture,
            None,
            cx,
        )
        .on_click(activate(cx, |s, _, w, cx| s.look_at_phone(w, cx)))
        .into_any_element()
    }

    /// A picture with its name under it.
    fn tile(
        &self,
        id: String,
        name: SharedString,
        width: f32,
        picture: Div,
        mark: Option<AnyElement>,
        cx: &Context<Shell>,
    ) -> gpui_kit::base::Button {
        let t = cx.palette();
        let space = visuals::spacing();
        let selector = id.clone();
        gpui_kit::base::Button::new(SharedString::from(id))
            .flex_col()
            .items_start()
            .debug_selector(move || selector.clone())
            .w(px(width))
            .flex_none()
            .gap(px(space.tight))
            .accessibility_label(name.clone())
            .cursor(theme::clickable_cursor())
            .text_color(t.text)
            .child(picture)
            .child(
                h_flex()
                    .w_full()
                    .h(px(visuals::lines().heading))
                    .flex_none()
                    .items_center()
                    .gap(px(space.tight))
                    .px(px(space.micro))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::ty().left.meta))
                            .child(name),
                    )
                    .children(mark),
            )
    }

    fn add_device_tile(&self, width: f32, cx: &Context<Shell>) -> AnyElement {
        let t = cx.palette();
        let id = "computers-panel-add";
        let picture = h_flex()
            .w_full()
            .h(px((width / ASPECT).round()))
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(visuals::corners().dialog))
            .bg(t.hover)
            .group_hover(id, move |d| d.bg(t.selected))
            .child(Icon::new("plus").with_size(px((width * 0.2).clamp(18., 32.))));
        self.tile(
            id.into(),
            tr("ade.setup.add").into(),
            width,
            picture,
            None,
            cx,
        )
        .group(id)
        .text_color(t.muted)
        .hover(move |d| d.text_color(t.text))
        .on_click(activate(cx, |s, _, w, cx| s.add_device(w, cx)))
        .into_any_element()
    }

    /// Preserve the computer-only menu when mirroring is off.
    fn add_computer(&self, cx: &Context<Shell>) -> Option<AnyElement> {
        type Add = fn(&mut Shell, &mut Window, &mut Context<Shell>);
        let ways: Vec<(&'static str, &'static str, Add)> = [
            (
                flags::cloud_setup_visible(cx),
                "cloud",
                "ade.newMachine.title",
                Shell::open_new_cloud_machine as Add,
            ),
            (
                flags::personal_computers_available(cx),
                "monitor",
                "hosts.settings.add",
                |s, w, cx| s.open_settings(Page::OtherComputers, w, cx),
            ),
        ]
        .into_iter()
        .filter(|(visible, ..)| *visible)
        .map(|(_, icon, label, open)| (icon, label, open))
        .collect();
        if ways.is_empty() {
            return None;
        }
        let shell = cx.weak_entity();
        Some(
            PopoverMenu::new("computers-panel-add-menu")
                .anchor(Anchor::TopRight)
                .offset(px(visuals::spacing().tight))
                .trigger(panel_button(
                    "computers-panel-add",
                    "plus",
                    tr("hosts.settings.add").to_owned(),
                    cx,
                ))
                .menu(move |menu, _, _| {
                    let menu = menu
                        .variant(MenuVariant::SidebarAction)
                        .keyboard_navigation();
                    ways.into_iter().fold(menu, |menu, (icon, label, open)| {
                        let shell = shell.clone();
                        menu.item(
                            MenuItem::new(tr(label))
                                .selector(format!("computers-panel-add-{icon}"))
                                .icon(icon)
                                .on_click(move |window, cx| {
                                    let shell = shell.clone();
                                    window.defer(cx, move |w, cx| {
                                        let _ = shell.update(cx, |s, cx| open(s, w, cx));
                                    });
                                }),
                        )
                    })
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/overview_panel.rs"]
mod unit_tests;

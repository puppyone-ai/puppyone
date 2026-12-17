//! A grid of real computers, not a second list of projects. The window's
//! authorized screen may be shown here, but the grid never starts a stream.
use super::*;
use crate::ui::{components::ComputerBanner, livery::LiverySurface};
use crate::workspace::cloud::livery::LiverySpec;
use gpui_kit::component::Sizable as _;

// Dispatch after the pointer event: navigation swaps both sides of the window
// and may be triggered by a synthetic click during a window update.
fn activate(
    cx: &Context<Shell>,
    action: impl Fn(&mut Shell, Point<Pixels>, &mut Window, &mut Context<Shell>) + Clone + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let shell = cx.weak_entity();
    move |e, window, cx| {
        let (shell, action, position) = (shell.clone(), action.clone(), e.position());
        window.defer(cx, move |w, cx| {
            let _ = shell.update(cx, |s, cx| {
                if s.agent.overview.open() && !s.modal(cx) {
                    action(s, position, w, cx);
                }
            });
        });
    }
}

pub(in crate::app) fn glass(
    identity: &ComputerIdentity,
    key: &str,
    hosted: bool,
    offline: bool,
    picture: Option<AnyElement>,
    face: Option<AnyElement>,
    cx: &App,
) -> Div {
    let t = cx.palette();
    let radius = visuals::corners().dialog;
    let frame = div()
        .relative()
        .size_full()
        .rounded(px(radius))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();
    if let Some(picture) = picture {
        return frame.bg(theme::screen_surface()).child(picture);
    }
    let base = theme::mix(t.text, t.canvas, visuals::tints().grid);
    let frame = match identity.resolved_banner(key, hosted) {
        ComputerBanner::Livery { family, seed } if !offline => frame.bg(base).child(
            div()
                .absolute()
                .inset_0()
                .opacity(visuals::tints().overview_livery)
                .child(
                    LiverySurface::new(LiverySpec { family, seed })
                        .rounded(radius)
                        .preview_mode(true),
                ),
        ),
        ComputerBanner::Color { color } if !offline => {
            frame.bg(theme::computer_banner_surface(color, t.canvas, t.text, t.dark).bg)
        }
        _ => frame.bg(base),
    };
    if let Some(face) = face {
        return frame.child(face);
    }
    frame.child(
        div().opacity(if offline { 0.38 } else { 1. }).child(
            ComputerMark::from_identity(identity)
                .size(visuals::sidebar().rail_width)
                .still(true),
        ),
    )
}

impl Scene<'_> {
    /// Only the stream this window already shows, for the machine it is bound to.
    fn picture(&self, m: &Computer, cx: &App) -> Option<AnyElement> {
        if m.offline || m.creating {
            return None;
        }
        self.cloud.read(cx).screen.read(cx).overview_picture(
            &m.machine,
            visuals::corners().dialog,
            cx,
        )
    }

    pub(super) fn computer_glass(&self, m: &Computer, cx: &App) -> Div {
        glass(
            &m.identity,
            &m.key,
            matches!(m.machine, Machine::Cloud(_)),
            m.offline,
            self.picture(m, cx),
            None,
            cx,
        )
    }

    fn open_card(
        machine: &Machine,
        card: &str,
        cx: &Context<Shell>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let (machine, card) = (machine.clone(), card.to_owned());
        activate(cx, move |s, _, window, cx| {
            if !s
                .agent
                .sidebar
                .read(cx)
                .overview_cards(s.agent.sessions.read(cx), &machine, cx)
                .iter()
                .any(|c| c.id == card)
            {
                return;
            }
            s.enter_computer(&machine, window, cx);
            if s.agent.sessions.read(cx).active_machine() == machine && !s.agent.overview.open() {
                s.agent
                    .sidebar
                    .update(cx, |side, cx| side.show_card(&card, None, window, cx));
            }
        })
    }

    fn mark_color(mark: Option<Mark>, t: &theme::Theme) -> Option<Rgba> {
        match mark {
            Some(Mark::Waiting) => Some(theme::sidebar_status_waiting(t.dark)),
            Some(Mark::Failed) => Some(theme::sidebar_status_failed(t.dark)),
            Some(Mark::Running) => Some(t.muted),
            _ => None,
        }
    }

    /// No picture to show: the computer's kind, when it last worked, and its
    /// latest conversations, each one click away. Never a simulated desktop.
    fn info_face(&self, m: &Computer, cx: &Context<Shell>) -> AnyElement {
        let t = cx.palette();
        let spacing = visuals::spacing();
        let ty = theme::ty().left;
        let header = h_flex()
            .w_full()
            .items_center()
            .gap(px(spacing.inline))
            .child(
                ComputerMark::from_identity(&m.identity)
                    .size(visuals::sidebar().rail_icon)
                    .still(true),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(ty.meta))
                    .text_color(t.muted)
                    .child(m.kind.clone()),
            )
            .child(div().flex_1())
            .when_some(m.last_active.clone(), |d, time| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(ty.meta))
                        .text_color(t.ink_tertiary())
                        .child(time),
                )
            });
        let rows = m.recent.iter().map(|a| {
            let id = format!("ade-overview-chat-{}", a.card);
            h_flex()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .w_full()
                .h(px(ty.line_height + spacing.compact))
                .px(px(spacing.compact))
                .gap(px(spacing.inline))
                .items_center()
                .rounded(px(visuals::corners().control))
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(t.hover))
                .on_click(Self::open_card(&m.machine, &a.card, cx))
                .child(AgentSidebar::overview_glyph(a.icon.as_deref(), &t))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(ty.content))
                        .text_color(t.text)
                        .child(a.title.clone()),
                )
                .when_some(Self::mark_color(a.mark, &t), |d, color| {
                    d.child(
                        div()
                            .flex_none()
                            .rounded_full()
                            .size(px(visuals::sidebar().led_core))
                            .bg(color),
                    )
                })
        });
        let body = if m.recent.is_empty() {
            div()
                .px(px(spacing.compact))
                .text_size(px(ty.meta))
                .text_color(t.muted)
                .child(tr("ade.overview.noChats"))
                .into_any_element()
        } else {
            v_flex().w_full().children(rows).into_any_element()
        };
        let face = format!("ade-overview-face-{}", m.key);
        v_flex()
            .debug_selector(move || face.clone())
            .absolute()
            .inset_0()
            .p(px(spacing.content))
            .justify_between()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn activity_button(&self, machine: &Machine, a: Activity, cx: &Context<Shell>) -> AnyElement {
        let t = cx.palette();
        let dot = Self::mark_color(a.mark, &t);
        let card = a.card;
        let label = a.title.to_string();
        let id = format!("ade-overview-agent-{card}");
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .relative()
            .flex_none()
            .size(px(visuals::spacing().outer))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(visuals::corners().control))
            .hover(move |s| s.bg(t.hover))
            .cursor(theme::clickable_cursor())
            .tooltip(tooltip(label))
            .child(AgentSidebar::overview_glyph(a.icon.as_deref(), &t))
            .when_some(dot, |d, color| {
                d.child(
                    div()
                        .absolute()
                        .right_0()
                        .top_0()
                        .rounded_full()
                        .size(px(visuals::sidebar().led_core))
                        .bg(color),
                )
            })
            .on_click(Self::open_card(machine, &card, cx))
            .into_any_element()
    }

    fn computer_card(&self, m: Computer, width: f32, cx: &Context<Shell>) -> AnyElement {
        let t = cx.palette();
        let spacing = visuals::spacing();
        let selected = self.agent.overview.selected.as_ref() == Some(&m.machine);
        let current = self.agent.sessions.read(cx).active_machine() == m.machine;
        let hidden = self
            .agent
            .overview
            .flight
            .as_ref()
            .is_some_and(|f| f.computer.machine == m.machine);
        let machine = m.machine.clone();
        let tiles = self.agent.overview.tiles.clone();
        let measure = canvas(
            move |b, _, _| {
                tiles.borrow_mut().insert(
                    machine,
                    Rect::new(
                        b.origin.x.into(),
                        b.origin.y.into(),
                        b.size.width.into(),
                        b.size.height.into(),
                    ),
                );
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let machine = m.machine.clone();
        let picture = self.picture(&m, cx);
        let live = picture.is_some();
        let id = format!("ade-overview-screen-{}", m.key);
        let radius = visuals::corners().dialog;
        let ring = spacing.inline;
        let thumb = div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .relative()
            .w_full()
            .h(px(width / ASPECT))
            .flex_none()
            .when(!m.offline, |d| {
                d.cursor(theme::clickable_cursor())
                    .on_click(activate(cx, move |s, _, w, cx| {
                        s.enter_computer(&machine, w, cx)
                    }))
            })
            .child(measure)
            .child(
                div()
                    .id("outline")
                    .absolute()
                    .inset(px(-ring))
                    .rounded(px(radius + ring))
                    .border_2()
                    .border_color(if selected {
                        t.ink_faint()
                    } else {
                        theme::fade(t.text, 0.)
                    })
                    .when(!selected && !m.offline, |d| {
                        d.hover(move |s| s.border_color(t.sidebar_divider))
                    }),
            )
            .when(!hidden, |d| {
                let face = (picture.is_none() && !m.offline && !m.creating)
                    .then(|| self.info_face(&m, cx));
                d.child(glass(
                    &m.identity,
                    &m.key,
                    matches!(m.machine, Machine::Cloud(_)),
                    m.offline,
                    picture,
                    face,
                    cx,
                ))
            });
        let status = if m.offline {
            Some("hosts.paths.offline")
        } else if m.creating {
            Some("ade.newMachine.creatingBadge")
        } else if m.waiting {
            Some("puppytwo.sidebar.statusWaiting")
        } else if current {
            Some("ade.overview.current")
        } else {
            None
        };
        let waiting = m.waiting && !m.offline;
        let caption = h_flex()
            .w_full()
            .h(px(visuals::sidebar().overview_caption))
            .items_center()
            .px(px(spacing.tight))
            .gap(px(spacing.inline))
            .when_some(status, |row, label| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(px(visuals::labels().small))
                        .rounded(px(visuals::corners().chip))
                        .bg(t.hover)
                        .text_color(if waiting {
                            theme::sidebar_status_waiting(t.dark)
                        } else {
                            t.muted
                        })
                        .px(px(spacing.compact))
                        .py(px(spacing.micro))
                        .child(tr(label)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if m.offline { t.ink_tertiary() } else { t.text })
                    .text_size(px(theme::ty().left.content))
                    .child(m.title),
            )
            .when(live, |row| {
                row.child(
                    h_flex().children(
                        m.activities
                            .into_iter()
                            .map(|a| self.activity_button(&m.machine, a, cx)),
                    ),
                )
            });
        v_flex()
            .w(px(width))
            .flex_none()
            .child(thumb)
            .child(caption)
            .into_any_element()
    }

    pub(in crate::app) fn overview_page(
        &mut self,
        frame: &views::ViewFrame<'_>,
        window: &Window,
        cx: &Context<Shell>,
    ) -> Option<AnyElement> {
        if !self.agent.overview.open() {
            return None;
        }
        let t = cx.palette();
        let metrics = visuals::sidebar();
        let computers = self.agent.sidebar.read(cx).computers(cx);
        let count = computers.len();
        let gap = metrics.overview_gap;
        let room = (frame.layout.editor.w - metrics.overview_inset * 2.).max(1.);
        let cols = (((room + gap) / (metrics.overview_min_width + gap).max(1.)).floor() as usize)
            .clamp(1, count + 1);
        self.agent.overview.columns = cols;
        if self.agent.overview.reveal {
            if let Some(index) = computers
                .iter()
                .position(|m| Some(&m.machine) == self.agent.overview.selected.as_ref())
            {
                self.agent.overview.scroll.scroll_to_item(index / cols);
            }
            self.agent.overview.reveal = false;
        }
        let width =
            ((room + gap) / cols as f32 - gap).clamp(1., metrics.overview_max_width.max(1.));
        let mut tiles: Vec<_> = computers
            .into_iter()
            .map(|m| self.computer_card(m, width, cx))
            .collect();
        tiles.push(
            div()
                .id("ade-overview-add")
                .debug_selector(|| "ade-overview-add".into())
                .flex_none()
                .w(px(width))
                .h(px(width / ASPECT))
                .rounded(px(visuals::corners().dialog))
                .bg(t.sidebar)
                .flex()
                .items_center()
                .justify_center()
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(t.hover))
                .tooltip(tooltip(tr("hosts.settings.add")))
                .on_click(activate(cx, |s, at, _, cx| {
                    if !s.panes.read(cx).explorer().open {
                        s.panes.update(cx, |p, cx| p.toggle_explorer(cx));
                    }
                    s.agent
                        .sidebar
                        .update(cx, |side, cx| side.add_computer(at, cx));
                }))
                .child(
                    Icon::product(ProductIcon::Add)
                        .with_size(px(visuals::spacing().rail))
                        .stroke(visuals::sidebar().detail_stroke)
                        .color(t.ink_faint()),
                )
                .into_any_element(),
        );
        let scroll = &self.agent.overview.scroll;
        let mut grid = v_flex()
            .id("ade-overview-grid")
            .debug_selector(|| "ade-overview-grid".into())
            .w_full()
            .flex_1()
            .min_h_0()
            .items_center()
            .py(px(visuals::spacing().outer))
            .gap(px(visuals::spacing().outer))
            .track_scroll(scroll)
            .overflow_y_scroll();
        let mut tiles = tiles.into_iter().peekable();
        while tiles.peek().is_some() {
            grid = grid.child(
                h_flex()
                    .flex_none()
                    .items_start()
                    .gap(px(gap))
                    .w(px((width + gap) * cols as f32 - gap))
                    .children(tiles.by_ref().take(cols)),
            );
        }
        let key = crate::platform::conventions::Conventions::current().alt_modifier_symbol;
        let hint = tf("ade.overview.hint", &[("key", key.into())]);
        let heading = tf("ade.overview.count", &[("count", count.to_string().into())]);
        let header = h_flex()
            .h(px(theme::HEADER))
            .flex_none()
            .w_full()
            .relative()
            .items_center()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.ink_tertiary())
                    .text_size(px(theme::ty().left.meta))
                    .child(heading),
            )
            .when(frame.headerless, |d| {
                d.when(frame.plane.is_none(), |d| {
                    d.child(self.chrome.read(cx).ade().main_leading(cx))
                })
                .child(
                    chrome::window_frame::title_bar::drag_area("ade-overview-drag")
                        .flex_1()
                        .h_full(),
                )
                .children(chrome::window_frame::window_controls::render(window, cx))
            });
        Some(
            v_flex()
                .size_full()
                .relative()
                .bg(t.canvas)
                .child(header)
                .child(grid)
                .when(count > 1, |d| {
                    d.child(
                        h_flex()
                            .w_full()
                            .flex_none()
                            .justify_center()
                            .pb(px(visuals::spacing().panel))
                            .child(
                                div()
                                    .rounded(px(visuals::corners().panel))
                                    .border_1()
                                    .border_color(t.divider)
                                    .px(px(visuals::spacing().panel))
                                    .py(px(visuals::spacing().content))
                                    .text_size(px(theme::ty().left.meta))
                                    .text_color(t.muted)
                                    .child(hint),
                            ),
                    )
                })
                .into_any_element(),
        )
    }
}

//! A grid of real computers, not a second list of projects. The window's
//! authorized screen may be shown here, but the grid never starts a stream.
//! Clicking a screen zooms only this surface into that computer; clicking an
//! Agent activity opens that conversation beside the computers without leaving
//! Home.
use super::*;
use crate::{features::screen::Glance, ui::components::Spinner};
use gpui_kit::component::Sizable as _;

// Dispatch after the pointer event: navigation may swap panes or focus and may
// be triggered by a synthetic click during a window update.
pub(super) fn activate(
    cx: &Context<Shell>,
    action: impl Fn(&mut Shell, Point<Pixels>, &mut Window, &mut Context<Shell>) + Clone + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let shell = cx.weak_entity();
    move |e, window, cx| {
        let (shell, action, position) = (shell.clone(), action.clone(), e.position());
        window.defer(cx, move |w, cx| {
            let _ = shell.update(cx, |s, cx| {
                let shown = s.agent.overview.open() || s.sidebar.read(cx).computers_panel().is_some();
                if shown && !s.modal(cx) {
                    action(s, position, w, cx);
                }
            });
        });
    }
}

/// One screen, as dark as a monitor that is off unless it has a picture.
/// The words match the drawer's monitor. Identity lives in the caption.
pub(super) enum GlassView {
    Here,
    Picture(AnyElement),
    /// What it showed before, a few words, and whether it is on its way back.
    Last(AnyElement, String, bool),
    Says {
        text: &'static str,
        hint: Option<&'static str>,
        lit: bool,
    },
}

pub(super) fn glass(view: GlassView) -> Div {
    glass_styled(view, false)
}

/// States that end by themselves. Their words come with a ring that turns, so
/// that waiting never looks like a computer that hangs.
pub(super) fn under_way(state: &str) -> bool {
    use po_client::application::computers::cloud::Presence;
    matches!(
        state,
        "ade.overview.glass.connecting"
            | "ade.overview.glass.starting"
            | "ade.newMachine.creatingBadge"
    ) || [Presence::Starting, Presence::Connecting, Presence::Creating]
        .into_iter()
        .any(|presence| DevicePresence(presence).key() == state)
}

/// A few words on a picture, on a dark label that keeps them readable.
/// `busy` says that something is under way, so it turns.
pub(super) fn stamp(words: SharedString, busy: bool) -> Div {
    let spacing = visuals::spacing();
    let ink = theme::screen_overlay_ink();
    h_flex()
        .absolute()
        .left(px(spacing.compact))
        .bottom(px(spacing.compact))
        .max_w(relative(0.9))
        .items_center()
        .gap(px(spacing.inline))
        .px(px(spacing.compact))
        .py(px(spacing.stroke))
        .rounded(px(visuals::corners().chip))
        .bg(theme::alpha(
            theme::screen_bezel_surface(),
            visuals::tints().overview_stamp,
        ))
        .text_size(px(visuals::labels().small))
        .text_color(ink)
        .when(busy, |d| {
            d.child(Spinner::new("stamp-busy", theme::screen_overlay_border(), ink))
        })
        .child(div().min_w_0().truncate().child(words))
}

fn glass_styled(view: GlassView, mini: bool) -> Div {
    let spacing = visuals::spacing();
    let radius = if mini {
        visuals::corners().control
    } else {
        visuals::corners().dialog
    };
    let frame = div()
        .relative()
        .size_full()
        .rounded(px(radius))
        .overflow_hidden()
        .bg(theme::screen_sleep_glass());
    match view {
        // A location cue, not an off monitor. It never follows the active chat.
        GlassView::Here => frame
            .when(!mini, |d| d.debug_selector(|| "ade-overview-here".into()))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(spacing.inline))
            .px(px(spacing.content))
            .child(
                Icon::new("mouse-pointer-2")
                    .with_size(px(if mini {
                        visuals::sidebar().rail_icon
                    } else {
                        spacing.wide
                    }))
                    .stroke(visuals::sidebar().detail_stroke)
                    .color(theme::screen_overlay_muted()),
            )
            .when(!mini, |d| {
                d.child(
                    div()
                        .text_size(px(visuals::labels().meta))
                        .text_color(theme::screen_overlay_muted())
                        .child(tr("ade.overview.glass.here")),
                )
            }),
        GlassView::Picture(picture) => frame.bg(theme::screen_surface()).child(picture),
        GlassView::Last(picture, label, busy) => frame
            .bg(theme::screen_surface())
            .child(picture)
            // A local timestamp or clock marks a still without tinting its pixels
            // when it grows into the live monitor.
            .when(mini, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(spacing.tight))
                        .bottom(px(spacing.tight))
                        .p(px(spacing.stroke))
                        .rounded_full()
                        .bg(theme::screen_overlay_surface())
                        .child(
                            Icon::new("clock")
                                .with_size(px(visuals::labels().small))
                                .color(theme::screen_overlay_ink()),
                        ),
                )
            })
            .when(!mini, |d| {
                d.child(stamp(label.into(), busy))
            }),
        GlassView::Says { text, hint, lit } => frame
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(spacing.inline))
            .px(px(if mini { spacing.tight } else { spacing.content }))
            .when(lit, |d| {
                d.child(
                    div()
                        .size(px(visuals::sidebar().led_core))
                        .rounded_full()
                        .bg(theme::screen_led_sleep()),
                )
            })
            .when(!mini, |d| {
                d.child(
                    div()
                        .text_size(px(visuals::labels().meta))
                        .text_color(theme::screen_overlay_muted())
                        .child(tr(text)),
                )
                .when_some(hint, |d, hint| {
                    d.child(
                        div()
                            .text_size(px(visuals::labels().small))
                            .text_color(theme::screen_hint())
                            .child(tr(hint)),
                    )
                })
            }),
    }
}

/// Continuous, monotonic column geometry for the All Computers grid.
/// Smoothly eases insets, gaps and minimum card width from compact narrow panes
/// to full-canvas metrics (normally 460–960px) so widening the window or
/// split sash never drops column count or shrinks cards mid-band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OverviewGridMetrics {
    pub left_inset: f32,
    pub inset: f32,
    pub gap: f32,
    pub row_gap: f32,
    pub cols: usize,
    pub card_width: f32,
}

impl OverviewGridMetrics {
    const COMPACT_WIDTH: f32 = 460.;
    const EXPAND_SPAN: f32 = 500.;

    pub(super) fn resolve(
        panel_w: f32,
        count: usize,
        in_end_pane: bool,
        stack: bool,
        metrics: po_theme::visuals::Sidebar,
        spacing: po_theme::visuals::Spacing,
    ) -> Self {
        let left_inset = if in_end_pane {
            theme::metric::PEER_DIVIDER_WIDTH
        } else {
            0.
        };
        let compact_inset = spacing.outer.min(metrics.overview_inset);
        let compact_gap = spacing.panel.min(metrics.overview_gap);
        let compact_row_gap = spacing.panel.min(spacing.outer);
        // A style can request a smaller card than the normal compact target.
        let compact_min_w = (metrics.overview_min_width * 0.82)
            .round()
            .max(160.)
            .min(metrics.overview_min_width);
        let inset_delta = metrics.overview_inset - compact_inset;
        let gap_delta = metrics.overview_gap - compact_gap;
        let width_delta = metrics.overview_min_width - compact_min_w;
        // During interpolation both available width and column pitch are linear.
        // Budget at least the extra space needed by the initial columns, so a
        // growing inset or gap can never squeeze one out. Extend only for
        // unusually large custom values. The extra pixel avoids a rounding tie.
        let max_cols = if stack { 1 } else { count.max(1) };
        let initial_room = (Self::COMPACT_WIDTH - left_inset - compact_inset * 2.).max(1.);
        let initial_cols = ((initial_room + compact_gap) / (compact_min_w + compact_gap).max(1.))
            .ceil()
            .clamp(1., max_cols as f32);
        let budget =
            2. * inset_delta + (initial_cols - 1.) * gap_delta + initial_cols * width_delta;
        let span = Self::EXPAND_SPAN.max(budget + 1.);
        let t = ((panel_w - Self::COMPACT_WIDTH) / span).clamp(0., 1.);
        let inset = compact_inset + inset_delta * t;
        let gap = compact_gap + gap_delta * t;
        let row_gap = compact_row_gap + (spacing.outer - compact_row_gap) * t;
        let min_width = compact_min_w + width_delta * t;
        let room = (panel_w - left_inset - inset * 2.).max(1.);
        let cols = (((room + gap) / (min_width + gap).max(1.)).floor() as usize).clamp(1, max_cols);
        let max_width = if stack {
            room.min(metrics.overview_max_width * 1.55)
        } else {
            metrics.overview_max_width
        };
        let card_width = ((room + gap) / cols as f32 - gap).clamp(1., max_width.max(1.));
        Self {
            left_inset,
            inset,
            gap,
            row_gap,
            cols,
            card_width,
        }
    }
}

impl Scene<'_> {
    /// Only what this window already has: the bound stream, its state, or
    /// the last still it saw. Never a stream started for the grid.
    pub(super) fn glass_view(&self, m: &Computer, radius: f32, cx: &App) -> GlassView {
        let says = |text, hint, lit| GlassView::Says { text, hint, lit };
        if m.offline {
            return says("hosts.paths.offline", None, false);
        }
        if m.creating {
            return says("ade.newMachine.creatingBadge", None, false);
        }
        let focused = self.agent.overview.focused_machine() == Some(&m.machine);
        if focused && let Some(error) = self.agent.overview.lookup_error {
            use po_client::cloud_access::computers::sandbox::SandboxError;
            return says(
                match error {
                    SandboxError::HoursExhausted => "cloud.device.restricted",
                    SandboxError::PlanRequired => "cloud.settings.computer.planRequired",
                    SandboxError::Busy => "cloud.message.workspace-start-conflict",
                    SandboxError::Failed => "native.screen.disconnected",
                },
                None,
                false,
            );
        }
        let connecting = m.connecting || (focused && self.agent.overview.lookup.is_some());
        let screen = self.cloud.read(cx).screen.read(cx);
        let glance = screen.glance(&m.machine, radius, cx);
        match glance {
            Glance::Here => GlassView::Here,
            Glance::Live(picture) => GlassView::Picture(picture),
            Glance::Connecting(picture) => {
                GlassView::Last(picture, tr("ade.overview.glass.connecting").into(), true)
            }
            Glance::Last(picture, at_ms) => GlassView::Last(
                picture,
                tf(
                    "ade.overview.glass.lastSeen",
                    &[(
                        "time",
                        AgentSidebar::compact_time(at_ms).unwrap_or_default().into(),
                    )],
                ),
                false,
            ),
            _ if connecting => says("ade.overview.glass.connecting", None, false),
            Glance::Asleep => says("ade.overview.glass.asleep", None, true),
            Glance::Starting => says("ade.overview.glass.starting", None, false),
            Glance::NoScreen => says(
                "ade.overview.glass.none",
                Some("ade.overview.glass.noneHint"),
                false,
            ),
            Glance::Off => says("ade.overview.glass.off", None, true),
        }
    }

    /// When this computer was last used from here: its newest chat or the last
    /// look at its screen, whichever came later. A live picture is of now.
    pub(super) fn last_used(&self, m: &Computer, cx: &App) -> Option<i64> {
        let screen = self.cloud.read(cx).screen.read(cx);
        let seen = screen
            .last_picture(&m.machine, 0., false, cx)
            .map(|(_, at_ms)| at_ms.unwrap_or_else(crate::clock::now_ms));
        m.last_active.max(seen)
    }

    pub(super) fn computer_glass(&self, m: &Computer, cx: &App) -> Div {
        glass(self.glass_view(m, visuals::corners().dialog, cx))
    }

    pub(super) fn mini_glass(&self, m: &Computer, cx: &App) -> Div {
        glass_styled(self.glass_view(m, visuals::corners().control, cx), true)
    }

    /// Fade the scene and placeholders, not two copies of the same desktop.
    /// CPU images and native video surfaces then hand off at full brightness.
    pub(super) fn transition_glass(&self, m: &Computer, mini: bool, fade: f32, cx: &App) -> Div {
        let radius = if mini {
            visuals::corners().control
        } else {
            visuals::corners().dialog
        };
        let view = self.glass_view(m, radius, cx);
        let placeholder = !matches!(view, GlassView::Picture(_) | GlassView::Last(..));
        glass_styled(view, mini).when(placeholder, |d| d.opacity(fade))
    }

    fn open_card(
        machine: &Machine,
        card: &str,
        cx: &Context<Shell>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let (machine, card) = (machine.clone(), card.to_owned());
        activate(cx, move |s, _, window, cx| {
            s.open_overview_card(&machine, &card, window, cx);
        })
    }

    pub(super) fn mark_color(mark: Option<Mark>, t: &theme::Theme) -> Option<Rgba> {
        match mark {
            Some(Mark::Waiting) => Some(theme::sidebar_status_waiting(t.dark)),
            Some(Mark::Failed) => Some(theme::sidebar_status_failed(t.dark)),
            Some(Mark::Running) => Some(t.muted),
            _ => None,
        }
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

    fn computer_card(
        &self,
        m: Computer,
        width: f32,
        in_end_pane: bool,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let t = cx.palette();
        let spacing = visuals::spacing();
        let chat_open = self.agent.overview.showing_chat();
        let current = self.agent.sessions.read(cx).active_machine() == m.machine;
        let selected = if chat_open {
            current
        } else {
            self.agent.overview.selected.as_ref() == Some(&m.machine)
        };
        let hidden = self
            .agent
            .overview
            .flight
            .as_ref()
            .is_some_and(|f| f.computer.machine == m.machine);
        let measure = self.agent.overview.measure_tile(&m.machine, None);
        let machine_click = m.machine.clone();
        let machine_caption = m.machine.clone();
        let view = self.glass_view(&m, visuals::corners().dialog, cx);
        let id = format!("ade-overview-screen-{}", m.key);
        let tile_group: SharedString = format!("ade-overview-tile-group-{}", m.key).into();
        let radius = visuals::corners().dialog;
        let ring = spacing.inline;
        let can_zoom = !m.offline;
        let focus_handler = |machine: Machine| {
            activate(cx, move |s, _, w, cx| {
                s.focus_overview_computer(&machine, w, cx);
            })
        };
        let thumb = div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .group(tile_group.clone())
            .relative()
            .w_full()
            .h(px(width / ASPECT))
            .flex_none()
            .when(can_zoom, |d| {
                d.cursor(theme::clickable_cursor())
                    .on_click(focus_handler(machine_click))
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
                        if chat_open { t.accent } else { t.ink_faint() }
                    } else {
                        theme::fade(t.text, 0.)
                    })
                    .when(!selected && can_zoom, |d| {
                        d.hover(move |s| s.border_color(t.sidebar_divider))
                    }),
            )
            .when(!hidden, |d| {
                d.child(glass(view)).when(can_zoom && !m.creating, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(spacing.compact))
                            .right(px(spacing.compact))
                            .size(px(visuals::spacing().outer + spacing.tight))
                            .rounded(px(visuals::corners().chip))
                            .bg(theme::alpha(
                                theme::screen_bezel_surface(),
                                visuals::tints().overview_stamp,
                            ))
                            .flex()
                            .items_center()
                            .justify_center()
                            .invisible()
                            .group_hover(tile_group, |s| s.visible())
                            .child(
                                Icon::new("maximize-2")
                                    .with_size(px(visuals::sidebar().muted_icon))
                                    .stroke(visuals::sidebar().detail_stroke)
                                    .color(theme::screen_overlay_ink()),
                            ),
                    )
                })
            });
        // The machine is named once, below its screen. Waiting outranks everything.
        let waiting = m.waiting && !m.offline;
        let status = if m.offline {
            Some("hosts.paths.offline")
        } else if m.creating {
            Some("ade.newMachine.creatingBadge")
        } else if waiting {
            Some("puppytwo.sidebar.statusWaiting")
        } else {
            None
        };
        let narrow_card = in_end_pane && width < 220.;
        let used = self.last_used(&m, cx);
        // Waiting names only the Agents that wait, so the name stays readable.
        let activities: Vec<_> = if waiting {
            m.activities
                .into_iter()
                .filter(|a| a.mark == Some(Mark::Waiting))
                .take(if narrow_card { 1 } else { 2 })
                .collect()
        } else if narrow_card {
            m.activities.into_iter().take(2).collect()
        } else {
            m.activities
        };
        let idle = activities.is_empty();
        let when = used
            .filter(|_| idle && !current && !narrow_card)
            .and_then(AgentSidebar::compact_time);
        let caption_title = h_flex()
            .id(SharedString::from(format!("ade-overview-name-{}", m.key)))
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(spacing.inline))
            .when(can_zoom, |d| {
                d.cursor(theme::clickable_cursor())
                    .on_click(focus_handler(machine_caption))
            })
            .child(
                div().flex_none().child(
                    ComputerMark::from_identity(&m.identity)
                        .size(visuals::sidebar().rail_icon)
                        .still(true),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .min_w(px(visuals::sidebar().overview_name))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if m.offline {
                        t.ink_tertiary()
                    } else if current && chat_open {
                        t.accent_text
                    } else {
                        t.text
                    })
                    .text_size(px(theme::ty().left.content))
                    .child(m.title),
            );
        let caption = h_flex()
            .w_full()
            .h(px(visuals::sidebar().overview_caption))
            .items_center()
            .px(px(spacing.tight))
            .gap(px(spacing.inline))
            .child(caption_title)
            .when(matches!(m.machine, Machine::Cloud(_)), |row| {
                row.child(presence_dot(
                    format!("overview-status-{}", m.key),
                    m.presence,
                    cx,
                ))
            })
            .when_some(status, |row, label| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(px(visuals::labels().small))
                        .rounded(px(visuals::corners().chip))
                        .bg(if waiting {
                            theme::alpha(
                                theme::sidebar_status_waiting(t.dark),
                                visuals::tints().overview_waiting,
                            )
                        } else {
                            t.hover
                        })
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
                h_flex().flex_none().children(
                    activities
                        .into_iter()
                        .map(|a| self.activity_button(&m.machine, a, cx)),
                ),
            )
            .when_some(when, |row, when| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(px(visuals::labels().small))
                        .text_color(t.ink_tertiary())
                        .child(when),
                )
            });
        v_flex()
            .w(px(width))
            .flex_none()
            .child(thumb)
            .child(caption)
            .into_any_element()
    }

    fn layout_toggle(&self, cx: &Context<Shell>) -> AnyElement {
        let t = cx.palette();
        let spacing = visuals::spacing();
        let mode = self.agent.overview.layout_mode;
        let btn = |id: &'static str,
                   icon: Icon,
                   label: &'static str,
                   target: GridLayout,
                   active: bool| {
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .size(px(theme::control_compact()))
                .items_center()
                .justify_center()
                .rounded(px(visuals::corners().control))
                .cursor(theme::clickable_cursor())
                .when(active, |d| d.bg(t.selected))
                .when(!active, |d| d.hover(move |s| s.bg(t.hover)))
                .tooltip(tooltip(tr(label)))
                .on_click(activate(cx, move |s, _, _, cx| {
                    s.agent.overview.set_layout_mode(target);
                    cx.notify();
                }))
                .child(icon.color(if active { t.text } else { t.muted }))
        };
        h_flex()
            .flex_none()
            .items_center()
            .gap(px(spacing.micro))
            .child(btn(
                "ade-overview-layout-grid",
                Icon::product(ProductIcon::Computers).with_size(px(visuals::sidebar().footer_icon)),
                "ade.overview.layoutGrid",
                GridLayout::Auto,
                mode == GridLayout::Auto,
            ))
            .child(btn(
                "ade-overview-layout-stack",
                Icon::new("list")
                    .with_size(px(visuals::sidebar().footer_icon))
                    .stroke(visuals::sidebar().detail_stroke),
                "ade.overview.layoutStack",
                GridLayout::Stack,
                mode == GridLayout::Stack,
            ))
            .into_any_element()
    }

    pub(super) fn overview_grid(
        &mut self,
        computers: Vec<Computer>,
        panel: Rect,
        in_end_pane: bool,
        frame: &views::ViewFrame<'_>,
        window: &Window,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let t = cx.palette();
        let spacing = visuals::spacing();
        let metrics = visuals::sidebar();
        let count = computers.len();
        let stack = self.agent.overview.layout_mode == GridLayout::Stack;
        let layout =
            OverviewGridMetrics::resolve(panel.w, count, in_end_pane, stack, metrics, spacing);
        let cols = layout.cols;
        let gap = layout.gap;
        let left_inset = layout.left_inset;
        let width = layout.card_width;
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
        let tiles: Vec<_> = computers
            .into_iter()
            .map(|m| self.computer_card(m, width, in_end_pane, cx))
            .collect();
        let scroll = &self.agent.overview.scroll;
        let mut grid = v_flex()
            .id("ade-overview-grid")
            .debug_selector(|| "ade-overview-grid".into())
            .w_full()
            .flex_1()
            .min_h_0()
            .items_center()
            .py(px(spacing.outer))
            .gap(px(layout.row_gap))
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
        let heading = tr("ade.overview.title");
        let show_add_label = !in_end_pane || panel.w >= 430.;
        let header = h_flex()
            .h(px(theme::HEADER))
            .flex_none()
            .w_full()
            .relative()
            .items_center()
            .when(!in_end_pane, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(crate::features::ui_templates::pane_title(&t).child(heading)),
                )
            })
            .when(in_end_pane, |d| {
                d.child(
                    crate::features::ui_templates::pane_title(&t)
                        .pl(px(spacing.panel))
                        .child(heading),
                )
            })
            .when(!in_end_pane && frame.headerless, |d| {
                d.when(frame.plane.is_none(), |d| {
                    d.child(self.chrome.read(cx).ade().main_leading(cx))
                })
                .child(
                    chrome::window_frame::title_bar::drag_area("ade-overview-drag")
                        .flex_1()
                        .h_full(),
                )
            })
            .when(in_end_pane && frame.headerless, |d| {
                d.child(
                    chrome::window_frame::title_bar::drag_area("ade-overview-drag")
                        .flex_1()
                        .h_full(),
                )
            })
            .when(!frame.headerless, |d| d.child(div().flex_1()))
            // Adding is an action, not a computer: it stays out of the grid.
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap(px(spacing.tight))
                    .mr(px(spacing.content))
                    .child(
                        h_flex()
                            .id("ade-overview-add")
                            .when(!crate::features::flags::cloud_setup_visible(cx), |d| {
                                d.hidden()
                            })
                            .debug_selector(|| "ade-overview-add".into())
                            .flex_none()
                            .h(px(theme::control_compact()))
                            .px(px(if show_add_label {
                                spacing.normal
                            } else {
                                spacing.compact
                            }))
                            .gap(px(spacing.inline))
                            .items_center()
                            .rounded(px(visuals::corners().button))
                            .text_size(px(theme::ty().left.meta))
                            .text_color(t.muted)
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(t.hover).text_color(t.text))
                            .when(!show_add_label, |d| {
                                d.tooltip(tooltip(tr("puppytwo.place.newCloudMachine")))
                            })
                            .on_click(activate(cx, |s, _, window, cx| {
                                s.open_new_cloud_machine(window, cx);
                            }))
                            .child(
                                Icon::product(ProductIcon::Add)
                                    .with_size(px(visuals::sidebar().rail_icon))
                                    .stroke(visuals::sidebar().detail_stroke)
                                    .color(t.muted),
                            )
                            .when(show_add_label, |d| d.child(tr("puppytwo.place.newCloudMachine"))),
                    )
                    .when(count > 1, |d| d.child(self.layout_toggle(cx))),
            )
            .when(frame.headerless, |d| {
                d.children(chrome::window_frame::window_controls::render(window, cx))
            });
        v_flex()
            .size_full()
            .relative()
            .bg(if in_end_pane { t.auxiliary() } else { t.canvas })
            .when(in_end_pane, |d| d.pl(px(left_inset)))
            .child(header)
            .child(grid)
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/overview_grid.rs"]
mod unit_tests;

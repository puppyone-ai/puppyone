//! Zoomed single-computer view inside Home (`All computers`).
//!
//! Only the computers surface zooms into the selected machine: the active Chat
//! on the left (and `ActiveContext`) stays untouched. One centered viewport
//! contains both the glance and the inline interactive MachineScreen. Transport
//! changes swap the content, not the monitor, action row or ribbon.
use super::grid::{activate, glass_styled};
use super::*;
use crate::ui::components::{Button, ButtonVariant};
use crate::workspace::cloud::sandbox::SandboxError;
use gpui_kit::component::{Disableable as _, Sizable as _};

pub(super) const SUBLINE_HEIGHT: f32 = 34.;
pub(super) const RIBBON_HEIGHT: f32 = 86.;
pub(super) const STAGE_PAD_X: f32 = 18.;
pub(super) const STAGE_PAD_Y: f32 = 10.;

impl Scene<'_> {
    pub(super) fn overview_focus(
        &mut self,
        target: Machine,
        panel: Rect,
        in_end_pane: bool,
        frame: &views::ViewFrame<'_>,
        window: &Window,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let computers = self.agent.sidebar.read(cx).computers(cx);
        let Some(index) = computers.iter().position(|c| c.machine == target) else {
            // The catalog observer owns invalidation and release, not paint.
            return self.overview_grid(panel, in_end_pane, frame, window, cx);
        };
        let t = cx.palette();
        let spacing = visuals::spacing();
        let left_inset = if in_end_pane {
            theme::metric::PEER_DIVIDER_WIDTH
        } else {
            0.
        };
        let focused = &computers[index];
        let count = computers.len();
        let active_machine = self.agent.sessions.read(cx).active_machine();
        let is_chat_origin =
            self.agent.overview.showing_chat() && active_machine == focused.machine;
        let is_current = active_machine == focused.machine;

        // Top breadcrumb bar: [All computers] › [ComputerMark] [Name]   [‹] [›]
        let compact_crumb = in_end_pane && panel.w < 430.;
        let header = h_flex()
            .h(px(theme::HEADER))
            .flex_none()
            .w_full()
            .items_center()
            .gap(px(spacing.tight))
            .when(
                !in_end_pane && frame.headerless && frame.plane.is_none(),
                |d| d.child(self.chrome.read(cx).ade().main_leading(cx)),
            )
            .child(
                h_flex()
                    .id("ade-overview-back-grid")
                    .debug_selector(|| "ade-overview-back-grid".into())
                    .flex_none()
                    .ml(px(spacing.content))
                    .h(px(theme::control_compact()))
                    .px(px(spacing.compact))
                    .gap(px(spacing.inline))
                    .items_center()
                    .rounded(px(visuals::corners().button))
                    .text_size(px(theme::ty().left.meta))
                    .text_color(t.muted)
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(t.hover).text_color(t.text))
                    .when(compact_crumb, |d| {
                        d.tooltip(tooltip(tr("ade.overview.title")))
                    })
                    .on_click(activate(cx, |s, _, w, cx| {
                        s.clear_overview_focus(w, cx);
                    }))
                    .child(
                        Icon::product(ProductIcon::Computers)
                            .with_size(px(visuals::sidebar().footer_icon))
                            .color(t.muted),
                    )
                    .when(!compact_crumb, |d| d.child(tr("ade.overview.title"))),
            )
            .child(
                Icon::new("chevron-right")
                    .with_size(px(visuals::sidebar().muted_icon))
                    .stroke(visuals::sidebar().detail_stroke)
                    .color(t.ink_tertiary()),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .flex_shrink_1()
                    .items_center()
                    .gap(px(spacing.inline))
                    .child(
                        div().flex_none().child(
                            ComputerMark::from_identity(&focused.identity)
                                .size(visuals::sidebar().rail_icon)
                                .still(true),
                        ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(theme::ty().left.content))
                            .text_color(if focused.offline {
                                t.ink_tertiary()
                            } else {
                                t.text
                            })
                            .child(focused.title.clone()),
                    ),
            )
            .child(if frame.headerless {
                chrome::window_frame::title_bar::drag_area("ade-overview-drag")
                    .flex_1()
                    .min_w(px(spacing.content))
                    .h_full()
                    .into_any_element()
            } else {
                div().flex_1().min_w(px(spacing.tight)).into_any_element()
            })
            .when(count > 1, |d| {
                d.child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(spacing.micro))
                        .mr(px(spacing.content))
                        .child(Self::step_button(
                            "ade-overview-focus-prev",
                            "chevron-left",
                            "ade.overview.prevComputer",
                            -1,
                            cx,
                        ))
                        .child(Self::step_button(
                            "ade-overview-focus-next",
                            "chevron-right",
                            "ade.overview.nextComputer",
                            1,
                            cx,
                        )),
                )
            })
            .when(frame.headerless, |d| {
                d.children(chrome::window_frame::window_controls::render(window, cx))
            });

        let monitor = &self.cloud.read(cx).screen;
        let screen = monitor.read(cx);
        let bound_here = screen.bound_machine().as_ref() == Some(&focused.machine);
        let live_screen_mounted = bound_here
            && screen.home_monitor_ready(cx)
            && !self.agent.overview.lookup_failed
            && self.agent.overview.lookup.is_none()
            && !focused.offline
            && !focused.creating;

        let stage_w = (panel.w - left_inset - STAGE_PAD_X * 2.).max(1.);
        let stage_h =
            (panel.h - theme::HEADER - SUBLINE_HEIGHT - RIBBON_HEIGHT - STAGE_PAD_Y * 2.).max(1.);
        let fit_w = stage_w.min(stage_h * ASPECT).max(1.);
        let fit_h = (fit_w / ASPECT).max(1.);

        let cloud_install_cta = (!live_screen_mounted
            && bound_here
            && matches!(focused.machine, Machine::Cloud(_))
            && screen.has_target()
            && !screen.entry_available(cx))
        .then(|| {
            let activating = screen.is_installing_screen();
            let err = screen.last_install_error();
            let needs_plan =
                screen.screen_plan_required() || err == Some(SandboxError::PlanRequired);
            let exhausted = err == Some(SandboxError::HoursExhausted);
            if (needs_plan || exhausted) && !activating {
                Button::new("ade-overview-focus-plan")
                    .debug_selector(|| "ade-overview-focus-plan".into())
                    .variant(ButtonVariant::Solid)
                    .label(tr("native.billing.reviewPlanAction"))
                    .on_click(activate(cx, |s, _, w, cx| {
                        s.open_settings(crate::features::settings::Page::Plan, w, cx);
                    }))
                    .into_any_element()
            } else {
                Button::new("ade-overview-focus-activate")
                    .debug_selector(|| "ade-overview-focus-activate".into())
                    .variant(ButtonVariant::Solid)
                    .disabled(activating)
                    .icon(Icon::new("monitor").with_size(px(visuals::sidebar().footer_icon)))
                    .label(tr(if activating {
                        "puppytwo.inspector.activatingScreen"
                    } else {
                        "puppytwo.inspector.activateScreen"
                    }))
                    .on_click(activate(cx, |s, _, _, cx| {
                        s.cloud.update(cx, |cloud, cx| {
                            cloud.screen.update(cx, |screen, cx| {
                                screen.install_screen_now(cx);
                            });
                        });
                    }))
                    .into_any_element()
            }
        });

        let action = if self.agent.overview.lookup_failed
            && let Machine::Cloud(id) = &target
        {
            let project = id.clone();
            Some(
                Button::new("ade-home-retry-screen")
                    .label(tr("ade.newMachine.retry"))
                    .on_click(activate(cx, move |s, _, _, cx| {
                        s.agent
                            .overview
                            .lookup_screen(project.clone(), false, &s.prefs.store, cx)
                    }))
                    .into_any_element(),
            )
        } else {
            cloud_install_cta
        };
        let picture = if live_screen_mounted {
            monitor.clone().into_any_element()
        } else {
            let view = self.glass_view(focused, visuals::corners().dialog, cx);
            glass_styled(view, false, focused.machine.is_local()).into_any_element()
        };
        let stage = div()
            .id("ade-overview-focus-stage")
            .debug_selector(|| "ade-overview-focus-stage".into())
            .w(px(fit_w))
            .h(px(fit_h))
            .flex_none()
            .relative()
            .rounded(px(visuals::corners().dialog))
            .overflow_hidden()
            .bg(theme::screen_sleep_glass())
            .child(picture)
            .when_some(action, |d, cta| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(spacing.panel))
                        .flex()
                        .justify_center()
                        .child(cta),
                )
            });
        let stage = if cx.reduce_motion() {
            stage.into_any_element()
        } else {
            stage
                .with_animation(
                    SharedString::from(format!("home-monitor-{}", focused.key)),
                    Animation::new(std::time::Duration::from_millis(140)),
                    |el, p| el.opacity(0.65 + 0.35 * p),
                )
                .into_any_element()
        };

        // Status subline with quick "Open chat" action (stays inside Home).
        let open_chat_target = focused
            .activities
            .first()
            .map(|a| a.card.clone())
            .or_else(|| {
                self.agent
                    .sidebar
                    .read(cx)
                    .overview_cards(self.agent.sessions.read(cx), &focused.machine, cx)
                    .first()
                    .map(|c| c.id.clone())
            });
        let status_text: Option<SharedString> = if focused.offline {
            Some(tr("hosts.paths.offline").into())
        } else if focused.creating {
            Some(tr("ade.newMachine.creatingBadge").into())
        } else if focused.waiting {
            Some(tr("puppytwo.sidebar.statusWaiting").into())
        } else if is_chat_origin {
            Some(tr("ade.overview.activeChat").into())
        } else if live_screen_mounted {
            Some(screen.status_line(cx))
        } else if is_current {
            Some(tr("ade.overview.current").into())
        } else {
            focused.last_active.clone().map(Into::into)
        };
        let focused_machine_for_chat = focused.machine.clone();
        let compact_actions = fit_w < 370.;
        let subline = h_flex()
            .debug_selector(|| "ade-home-screen-actions".into())
            .h(px(SUBLINE_HEIGHT))
            .flex_none()
            .w(px(fit_w))
            .items_center()
            .gap(px(spacing.inline))
            .when_some(status_text, |d, label| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(visuals::labels().small))
                        .text_color(if focused.waiting {
                            theme::sidebar_status_waiting(t.dark)
                        } else if is_chat_origin {
                            t.accent_text
                        } else {
                            t.muted
                        })
                        .child(label),
                )
            })
            .child(div().flex_1())
            .when(live_screen_mounted && !screen.is_expanded(), |d| {
                d.child(screen.home_controls(monitor, cx))
            })
            .when_some(
                open_chat_target.filter(|_| !focused.offline && !focused.creating),
                |d, card_id| {
                    d.child(
                        h_flex()
                            .id("ade-overview-focus-chat")
                            .debug_selector(|| "ade-overview-focus-chat".into())
                            .flex_none()
                            .h(px(theme::control_compact()))
                            .px(px(spacing.compact))
                            .gap(px(spacing.inline))
                            .items_center()
                            .rounded(px(visuals::corners().button))
                            .text_size(px(visuals::labels().small))
                            .text_color(t.muted)
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(t.hover).text_color(t.text))
                            .on_click(activate(cx, move |s, _, w, cx| {
                                s.open_overview_card(&focused_machine_for_chat, &card_id, w, cx);
                            }))
                            .child(
                                Icon::new("message-square")
                                    .with_size(px(visuals::sidebar().footer_icon))
                                    .stroke(visuals::sidebar().detail_stroke)
                                    .color(t.muted),
                            )
                            .when(compact_actions, |d| {
                                d.tooltip(tooltip(tr("ade.overview.openChat")))
                            })
                            .when(!compact_actions, |d| d.child(tr("ade.overview.openChat"))),
                    )
                },
            );

        // Bottom thumbnail ribbon: all computers stay one click away on the right.
        let ribbon_avail = (panel.w - left_inset - STAGE_PAD_X * 2.).max(1.);
        let mini_gap = spacing.inline;
        let mini_w = if count == 0 {
            88.
        } else {
            let ideal = (ribbon_avail - mini_gap * (count.saturating_sub(1) as f32)) / count as f32;
            ideal.clamp(68., 104.)
        };
        let mini_h = (mini_w / ASPECT).round();
        let mini_items: Vec<AnyElement> = computers
            .iter()
            .map(|c| {
                let is_focused = c.machine == target;
                let machine_click = c.machine.clone();
                let id = format!("ade-overview-mini-{}", c.key);
                let ring = spacing.stroke;
                let can_click = !c.offline;
                v_flex()
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .w(px(mini_w))
                    .flex_none()
                    .items_center()
                    .gap(px(spacing.tight))
                    .when(can_click, |d| {
                        d.cursor(theme::clickable_cursor()).on_click(activate(
                            cx,
                            move |s, _, w, cx| {
                                s.focus_overview_computer(&machine_click, w, cx);
                            },
                        ))
                    })
                    .tooltip(tooltip(c.title.clone()))
                    .child(
                        div()
                            .relative()
                            .w(px(mini_w))
                            .h(px(mini_h))
                            .flex_none()
                            .opacity(if is_focused {
                                1.
                            } else if c.offline {
                                0.45
                            } else {
                                0.75
                            })
                            .when(!is_focused && can_click, |d| d.hover(|s| s.opacity(1.)))
                            .child(
                                div()
                                    .absolute()
                                    .inset(px(-ring))
                                    .rounded(px(visuals::corners().control + ring))
                                    .border_2()
                                    .border_color(if is_focused {
                                        t.accent
                                    } else {
                                        theme::fade(t.text, 0.)
                                    }),
                            )
                            .child(self.mini_glass(c, cx)),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_center()
                            .text_size(px(visuals::labels().small))
                            .text_color(if is_focused {
                                t.accent_text
                            } else if c.offline {
                                t.ink_tertiary()
                            } else {
                                t.muted
                            })
                            .child(c.title.clone()),
                    )
                    .into_any_element()
            })
            .collect();

        let row_w = mini_w * count as f32 + mini_gap * count.saturating_sub(1) as f32;
        let centered = row_w <= ribbon_avail;
        let ribbon = h_flex()
            .id("ade-overview-ribbon")
            .debug_selector(|| "ade-overview-ribbon".into())
            .h(px(RIBBON_HEIGHT))
            .flex_none()
            .w_full()
            .px(px(STAGE_PAD_X))
            .pb(px(spacing.content))
            .items_center()
            .when(centered, |d| d.justify_center())
            .overflow_x_scroll()
            .child(
                h_flex()
                    .flex_none()
                    .items_start()
                    .gap(px(mini_gap))
                    .children(mini_items),
            );

        v_flex()
            .id("ade-overview-focus")
            .debug_selector(|| "ade-overview-focus".into())
            .size_full()
            .relative()
            .bg(if in_end_pane { t.auxiliary() } else { t.canvas })
            .when(in_end_pane, |d| d.pl(px(left_inset)))
            .child(header)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .child(stage)
                    .child(subline)
                    .child(ribbon),
            )
            .into_any_element()
    }

    fn step_button(
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        delta: isize,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let t = cx.palette();
        h_flex()
            .id(id)
            .debug_selector(move || id.into())
            .size(px(theme::control_compact()))
            .items_center()
            .justify_center()
            .rounded(px(visuals::corners().control))
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(t.hover))
            .tooltip(tooltip(tr(label)))
            .on_click(activate(cx, move |s, _, w, cx| {
                s.step_overview_focus(delta, w, cx);
            }))
            .child(
                Icon::new(icon)
                    .with_size(px(visuals::sidebar().rail_icon))
                    .stroke(visuals::sidebar().detail_stroke)
                    .color(t.muted),
            )
            .into_any_element()
    }
}

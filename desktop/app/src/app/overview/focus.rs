//! One screen per computer. The selected monitor occupies the lower stage;
//! all the others move into a horizontally scrollable strip above it.
use super::grid::activate;
use super::*;
use crate::{
    features::{screen::MachineScreen, ui_templates::pane_title},
    ui::components::{Button, ButtonVariant},
};
use gpui_kit::component::{Disableable as _, Sizable as _};
use po_client::cloud_access::computers::sandbox::SandboxError;

impl Scene<'_> {
    pub(super) fn overview_focus(
        &mut self,
        computers: Vec<Computer>,
        panel: Rect,
        in_end: bool,
        frame: &views::ViewFrame<'_>,
        window: &Window,
        cx: &Context<Shell>,
    ) -> AnyElement {
        let Some(focused) = computers
            .iter()
            .find(|c| Some(&c.machine) == self.agent.overview.focused_machine())
        else {
            // The catalog observer owns invalidation and release, not paint.
            return self.overview_grid(computers, panel, in_end, frame, window, cx);
        };
        let target = &focused.machine;
        let t = cx.palette();
        let spacing = visuals::spacing();
        let inset = if in_end {
            theme::metric::PEER_DIVIDER_WIDTH
        } else {
            0.
        };
        let padding = MachineScreen::monitor_padding();
        let available = (panel.w - inset - 2. * padding).max(1.);
        let others = computers.len() - 1;
        let header = h_flex()
            .h(px(theme::HEADER))
            .flex_none()
            .w_full()
            .items_center()
            .gap(px(spacing.inline))
            .when(!in_end && frame.headerless && frame.plane.is_none(), |d| {
                d.child(self.chrome.read(cx).ade().main_leading(cx))
            })
            .child(
                h_flex()
                    .id("ade-overview-back-grid")
                    .debug_selector(|| "ade-overview-back-grid".into())
                    .flex_none()
                    .ml(px(spacing.content))
                    .size(px(theme::control_compact()))
                    .items_center()
                    .justify_center()
                    .rounded(px(visuals::corners().button))
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(t.hover))
                    .tooltip(tooltip(tr("ade.overview.title")))
                    .on_click(activate(cx, |s, _, w, cx| s.clear_overview_focus(w, cx)))
                    .child(
                        Icon::new("chevron-left")
                            .with_size(px(visuals::sidebar().rail_icon))
                            .color(t.muted),
                    ),
            )
            .child(
                div().flex_none().child(
                    ComputerMark::from_identity(&focused.identity)
                        .size(visuals::sidebar().rail_icon)
                        .still(true),
                ),
            )
            .child(pane_title(&t).child(focused.title.clone()))
            .when(matches!(focused.machine, Machine::Cloud(_)), |h| {
                h.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(t.muted)
                        .text_size(px(visuals::labels().small))
                        .child(focused.presence.label()),
                )
            })
            .child(if frame.headerless {
                chrome::window_frame::title_bar::drag_area("ade-overview-drag")
                    .flex_1()
                    .min_w(px(spacing.content))
                    .h_full()
                    .into_any_element()
            } else {
                div().flex_1().into_any_element()
            })
            .when(others > 0, |d| {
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

        let (rail, rail_h) = if others > 0 {
            let (strip, height) = self.screen_strip(&computers, target, available, cx);
            (Some(strip), height)
        } else {
            (None, 0.)
        };
        // A change of transport must not move the strip. The stage always has
        // room for the same hardware controls that the workspace uses.
        let controls_h = MachineScreen::monitor_controls_height();
        let height = (panel.h - theme::HEADER - rail_h - 2. * padding - controls_h).max(1.);
        let width = available.min(height * ASPECT);
        let stage = self
            .monitor_stage(focused, width, true, false, cx)
            .debug_selector(|| "ade-overview-focus-stage".into());
        v_flex()
            .id("ade-overview-focus")
            .debug_selector(|| "ade-overview-focus".into())
            .size_full()
            .relative()
            .bg(if in_end { t.auxiliary() } else { t.canvas })
            .when(in_end, |d| d.pl(px(inset)))
            .child(header)
            .children(rail)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .child(stage),
            )
            .into_any_element()
    }

    /// The selected computer: with `live`, its monitor as soon as it is
    /// connected, otherwise a picture and what can be done about it. `plate`
    /// shows the computer's mark in place of a dark glass.
    /// Whether the monitor itself can stand here. It says its own state.
    pub(super) fn monitor_ready(&self, m: &Computer, cx: &App) -> bool {
        let screen = self.cloud.read(cx).screen.read(cx);
        screen.bound_machine().as_ref() == Some(&m.machine)
            && screen.home_monitor_ready(cx)
            && self.agent.overview.lookup_error.is_none()
            && self.agent.overview.lookup.is_none()
            && !m.offline
            && !m.creating
    }

    pub(super) fn monitor_stage(
        &self,
        m: &Computer,
        width: f32,
        live: bool,
        plate: bool,
        cx: &Context<Shell>,
    ) -> Stateful<Div> {
        let target = &m.machine;
        let monitor = &self.cloud.read(cx).screen;
        let screen = monitor.read(cx);
        let bound = screen.bound_machine().as_ref() == Some(target);
        let ready = self.monitor_ready(m, cx);
        let mounted = live && ready;
        let picture = if mounted {
            monitor.clone().into_any_element()
        } else if plate {
            self.device_picture(m, width, false, cx).into_any_element()
        } else {
            self.computer_glass(m, cx).into_any_element()
        };
        let action = if !ready && let Machine::Cloud(project) = target {
            self.cloud_action(project, screen, bound, cx)
        } else {
            None
        };
        let controls_h = MachineScreen::monitor_controls_height();
        div()
            .id("ade-overview-focus-stage")
            .w(px(width))
            .h(px(width / ASPECT + if mounted { controls_h } else { 0. }))
            .flex_none()
            .relative()
            .child(picture)
            .child(
                self.agent
                    .overview
                    .measure_tile(target, mounted.then(|| monitor.clone())),
            )
            .when_some(action, |d, action| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(visuals::spacing().panel))
                        .flex()
                        .justify_center()
                        .child(action),
                )
            })
    }

    /// The horizontal scroll viewport also clips vertically. The image, name
    /// and symmetric padding determine its height, never a fixed row height.
    fn screen_strip(
        &self,
        computers: &[Computer],
        target: &Machine,
        available: f32,
        cx: &Context<Shell>,
    ) -> (AnyElement, f32) {
        let spacing = visuals::spacing();
        let count = computers.len() - 1;
        let gaps = spacing.inline * (count - 1) as f32;
        let w = ((available - gaps) / count as f32).clamp(68., 104.);
        let h = (w / ASPECT).round();
        let caption = visuals::lines().dense;
        let height = h + spacing.tight + caption + 2. * spacing.inline;
        let t = cx.palette();
        let items = computers.iter().filter(|c| &c.machine != target).map(|c| {
            let machine = c.machine.clone();
            let id = format!("ade-overview-mini-{}", c.key);
            v_flex()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .w(px(w))
                .flex_none()
                .items_center()
                .gap(px(spacing.tight))
                .when(!c.offline, |d| {
                    d.cursor(theme::clickable_cursor())
                        .on_click(activate(cx, move |s, _, window, cx| {
                            s.focus_overview_computer(&machine, window, cx)
                        }))
                })
                .tooltip(tooltip(c.title.clone()))
                .child(
                    div()
                        .relative()
                        .w(px(w))
                        .h(px(h))
                        .flex_none()
                        .when(c.offline, |d| d.opacity(0.45))
                        .child(self.mini_glass(c, cx))
                        .child(self.agent.overview.measure_tile(&c.machine, None)),
                )
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_center()
                        .text_size(px(visuals::labels().small))
                        .line_height(px(caption))
                        .text_color(if c.offline { t.ink_tertiary() } else { t.muted })
                        .child(c.title.clone()),
                )
        });
        let strip = h_flex()
            .id("ade-overview-ribbon")
            .debug_selector(|| "ade-overview-ribbon".into())
            .h(px(height))
            .flex_none()
            .w_full()
            .px(px(MachineScreen::monitor_padding()))
            .py(px(spacing.inline))
            .items_center()
            .when(w * count as f32 + gaps <= available, |d| d.justify_center())
            .overflow_x_scroll()
            .child(
                h_flex()
                    .flex_none()
                    .items_start()
                    .gap(px(spacing.inline))
                    .children(items),
            );
        (strip.into_any_element(), height)
    }

    fn cloud_action(
        &self,
        project: &str,
        screen: &MachineScreen,
        bound: bool,
        cx: &Context<Shell>,
    ) -> Option<AnyElement> {
        let project = project.to_owned();
        if self.agent.overview.lookup_error.is_some() {
            return Some(
                Button::new("ade-home-retry-screen")
                    .label(tr("ade.newMachine.retry"))
                    .on_click(activate(cx, move |s, _, _, cx| {
                        s.agent
                            .overview
                            .lookup_screen(project.clone(), false, &s.prefs.store, cx)
                    }))
                    .into_any_element(),
            );
        }
        if !bound || !screen.has_target() || screen.entry_available(cx) {
            return None;
        }
        let activating = screen.is_installing_screen();
        let err = screen.last_install_error();
        if !activating
            && (screen.screen_plan_required()
                || matches!(
                    err,
                    Some(SandboxError::PlanRequired | SandboxError::HoursExhausted)
                ))
        {
            return Some(
                Button::new("ade-overview-focus-plan")
                    .debug_selector(|| "ade-overview-focus-plan".into())
                    .variant(ButtonVariant::Solid)
                    .label(tr("native.billing.reviewPlanAction"))
                    .on_click(activate(cx, |s, _, w, cx| {
                        s.open_settings(crate::features::settings::Page::Plan, w, cx)
                    }))
                    .into_any_element(),
            );
        }
        Some(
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
                .on_click(activate(cx, move |s, _, _, cx| {
                    let target = Machine::Cloud(project.clone());
                    if s.agent.overview.focused_machine() == Some(&target) {
                        s.cloud.read(cx).screen.clone().update(cx, |screen, cx| {
                            if screen.bound_machine().as_ref() == Some(&target) {
                                screen.install_screen_now(cx);
                            }
                        });
                    }
                }))
                .into_any_element(),
        )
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
                s.step_overview_focus(delta, w, cx)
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

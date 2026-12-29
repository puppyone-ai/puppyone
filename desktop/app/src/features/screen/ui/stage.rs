//! What the screen says about itself (its [`ScreenState`] and status line,
//! which the Header's Computer button and its hover preview read), the
//! live screen over the main area (`.shell`) as it grows in or fades out,
//! and the main area's `Take control` / `Release control`, for
//! [`super::super::MachineScreen`].
use super::motion::{Place, bezel_rect, modal_bezel_rect};
use crate::geometry::Rect;
use crate::theme::visuals;
use crate::{
    features::{
        computer_mode,
        screen::{MachineScreen, ScreenLayout, StreamPhase},
    },
    localization::{t as tr, tf},
    theme::{self, metric},
    ui::components::{Icon, Spinner},
};
use gpui::{prelude::*, *};
use gpui_kit::{base::h_flex, component::Sizable as _};
use po_client::cloud_access::computers::sandbox::{SandboxSettings, ScreenAvailability};
use std::time::Instant;

/// A stage button: label key, icon, primary, and what it does.
type StageAction = (&'static str, &'static str, bool, Box<dyn Fn(&mut App)>);

/// Where the computer stands, as its status line says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenState {
    Running,
    Provisioning,
    Asleep,
    Disconnected,
    Off,
}

impl MachineScreen {
    /// Where the computer stands now.
    pub fn state(&self, cx: &App) -> ScreenState {
        if self.personal.is_some() {
            return if self.phase == StreamPhase::Failed {
                ScreenState::Disconnected
            } else {
                ScreenState::Running
            };
        }
        if let Some(screen) = self.local_screen(cx) {
            use crate::features::computer_mode::Screen;
            return match screen {
                Screen::Asleep => ScreenState::Asleep,
                Screen::Starting => ScreenState::Provisioning,
                Screen::Workspace { .. } => ScreenState::Running,
                Screen::Desktop { .. } if self.phase == StreamPhase::Failed => {
                    ScreenState::Disconnected
                }
                Screen::Desktop { .. } => ScreenState::Running,
            };
        }
        if self.is_connecting_cloud(cx) {
            return ScreenState::Provisioning;
        }
        match self.sandbox.availability() {
            ScreenAvailability::Stream { .. } => match self.phase {
                StreamPhase::Asleep => ScreenState::Asleep,
                StreamPhase::Failed => ScreenState::Disconnected,
                StreamPhase::Idle | StreamPhase::Connecting | StreamPhase::Connected => {
                    ScreenState::Running
                }
            },
            ScreenAvailability::Preview | ScreenAvailability::Install { pending: true } => {
                ScreenState::Provisioning
            }
            ScreenAvailability::PlanRequired
            | ScreenAvailability::Install { pending: false }
            | ScreenAvailability::StreamOff
            | ScreenAvailability::Unavailable => ScreenState::Off,
        }
    }

    /// The status line under the computer's name: who works there, else
    /// where it stands.
    pub fn status_line(&self, cx: &App) -> SharedString {
        match self.state(cx) {
            ScreenState::Running => match &self.operator {
                Some(name) => tf(
                    "native.screen.operating",
                    &[("name", name.to_string().into())],
                )
                .into(),
                None => tr(if self.is_local() || self.personal.is_some() {
                    "cloud.sandbox.screen.status.running-device"
                } else {
                    "cloud.sandbox.screen.status.running-cloud"
                })
                .into(),
            },
            ScreenState::Provisioning => tr("cloud.sandbox.screen.status.provisioning").into(),
            ScreenState::Asleep => tr("cloud.sandbox.screen.status.asleep").into(),
            ScreenState::Disconnected => tr("native.screen.disconnected").into(),
            ScreenState::Off => tr("cloud.sandbox.screen.status.desktop-off").into(),
        }
    }

    /// The Agent at work in this computer now, by name.
    pub fn operator(&self) -> Option<&SharedString> {
        self.operator.as_ref()
    }

    /// The latest picture of the desktop, whole and centred in its box, while
    /// it streams.
    pub fn preview_picture(&self, radius: f32, cx: &App) -> Option<AnyElement> {
        if !self.live(cx) {
            return None;
        }
        let surface = self.surface.as_ref()?;
        Some(surface.paint_contained(radius).into_any_element())
    }

    /// The live screen (or powered-off sleeping monitor) where it is this frame:
    /// over the main area, or growing in or fading out there.
    pub fn render_live(
        &self,
        entity: &Entity<Self>,
        layout: &ScreenLayout,
        cx: &App,
    ) -> Option<AnyElement> {
        let shown = layout.shown?;
        if !self.surface_ready(cx) {
            return None;
        }
        if shown.place == Place::Away && !shown.moving {
            return None;
        }
        let pose = shown.pose;
        let clip = layout.stage;
        let stage = self.primary_stage(clip);
        if clip.w <= 0. {
            return None;
        }
        let on_stage = shown.place == Place::Stage && !shown.moving;
        let (rect, radius) = (pose.rect, pose.radius);
        self.live_display_rect.set(Some(rect));
        let inline = self.inline() && !self.expanded;
        let custom = inline && self.template_controls();
        let bezel = if self.expanded || custom {
            modal_bezel_rect(rect)
        } else if inline {
            pose.drawer_bezel(stage)
        } else {
            bezel_rect(stage, rect)
        };
        let now = Instant::now();
        let shutter_alpha = self.shutter_opacity(now);
        let (veil_alpha, scanline_alpha) = self.display_transition_visual(now);
        let local_screen = self.local_screen(cx);
        let stream_off = self.personal.is_none()
            && local_screen.is_none()
            && self.sandbox.availability() == ScreenAvailability::StreamOff;
        let machine_asleep = matches!(local_screen, Some(computer_mode::Screen::Asleep))
            || (local_screen.is_none() && !stream_off && self.phase == StreamPhase::Asleep);
        let local_starting = matches!(local_screen, Some(computer_mode::Screen::Starting));
        let failed =
            !stream_off && !machine_asleep && !local_starting && self.phase == StreamPhase::Failed;
        // A reconnect may paint the last authorized frame, but it never makes
        // the screen interactive. Only a new decoded frame can do that.
        let picture = self.display_surface(cx);
        let off_glass =
            stream_off || machine_asleep || (self.display_sleeping && picture.is_none());
        let mut live_viewport = div()
            .id("cloud-screen-live")
            .debug_selector(|| "cloud-screen-live".into())
            .group("cloud-screen-live")
            .absolute()
            .left(px(rect.x - bezel.x))
            .top(px(rect.y - bezel.y))
            .w(px(rect.w))
            .h(px(rect.h))
            .bg(if off_glass {
                theme::screen_sleep_glass()
            } else {
                theme::screen_surface()
            });

        if !stream_off
            && !machine_asleep
            && !local_starting
            && !failed
            && let Some(surface) = picture
            && let (fw, fh) = surface.dims()
            && let Some(shot) = pose.picture(fw, fh)
        {
            live_viewport = live_viewport
                .child(
                    surface
                        .paint(
                            rect,
                            shot,
                            radius,
                            self.screen_trace
                                .as_ref()
                                .map(|t| t.sample(self.stream_stats, (fw, fh))),
                        )
                        .absolute()
                        .inset_0(),
                )
                .when(shutter_alpha > 0.005, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(theme::alpha(theme::screen_flash(), shutter_alpha)),
                    )
                })
                .when(veil_alpha > 0.005, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(theme::alpha(theme::screen_curtain(), veil_alpha)),
                    )
                })
                .when(scanline_alpha > 0.005, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .w_full()
                                    .h(px(2.))
                                    .bg(theme::alpha(theme::screen_flash(), scanline_alpha)),
                            ),
                    )
                })
                .when(
                    (on_stage || self.phase == StreamPhase::Connecting) && !self.display_sleeping,
                    |d| d.children(self.stage_controls(entity, rect, shot)),
                );
        } else if stream_off {
            let enable = entity.clone();
            let saving = self.saving;
            live_viewport = live_viewport.child(monitor_notice(
                "cloud-screen-stream-off-surface",
                tr("cloud.sandbox.screen.stream-off").into(),
                Some((
                    "cloud-screen-stream-on",
                    tr("cloud.sandbox.screen.stream-on"),
                    saving,
                    Box::new(move |cx| {
                        enable.update(cx, |s, cx| {
                            s.apply_setting(
                                SandboxSettings {
                                    screen_stream: Some(true),
                                    ..Default::default()
                                },
                                cx,
                            );
                        });
                    }),
                )),
            ));
        } else if matches!(local_screen, Some(computer_mode::Screen::Asleep)) {
            let wake = entity.clone();
            live_viewport = live_viewport.child(monitor_notice(
                "local-screen-asleep-surface",
                tr("onboarding.computerMode.screen.asleepNote").into(),
                Some((
                    "local-screen-wake",
                    tr("onboarding.computerMode.screen.wakeAction"),
                    false,
                    Box::new(move |cx| wake.update(cx, |s, cx| s.wake(cx))),
                )),
            ));
        } else if local_starting {
            live_viewport = live_viewport.child(monitor_busy(
                "local-screen-starting-surface",
                tr("onboarding.computerMode.screen.provisioningNote").into(),
            ));
        } else if machine_asleep {
            let wake = entity.clone();
            live_viewport = live_viewport.child(monitor_notice(
                "cloud-screen-asleep-surface",
                tr("cloud.sandbox.screen.asleep").into(),
                Some((
                    "cloud-screen-wake",
                    tr("cloud.sandbox.screen.wake"),
                    false,
                    Box::new(move |cx| wake.update(cx, |s, cx| s.wake(cx))),
                )),
            ));
        } else if failed {
            let retry = entity.clone();
            let billing = matches!(
                self.failure,
                Some(
                    po_client::application::screen::ScreenFailure::PlanRequired
                        | po_client::application::screen::ScreenFailure::HoursExhausted
                )
            ) && crate::features::flags::payments_enabled(&self.preferences, cx);
            live_viewport = live_viewport.child(monitor_notice(
                "cloud-screen-failed-surface",
                tr(match self.failure {
                    Some(po_client::application::screen::ScreenFailure::PlanRequired) => {
                        "hosts.screen.planRequired"
                    }
                    Some(po_client::application::screen::ScreenFailure::HoursExhausted) => {
                        "cloud.message.workspace-hours-exhausted"
                    }
                    Some(po_client::application::screen::ScreenFailure::Disabled) => {
                        "hosts.screen.disabled"
                    }
                    Some(po_client::application::screen::ScreenFailure::NoDesktop) => {
                        if self
                            .capabilities
                            .as_ref()
                            .is_some_and(|caps| !caps.displays.is_empty())
                        {
                            "native.screen.chooseAnother"
                        } else {
                            "hosts.screen.noDesktop"
                        }
                    }
                    Some(po_client::application::screen::ScreenFailure::Busy) => {
                        "hosts.screen.busy"
                    }
                    Some(po_client::application::screen::ScreenFailure::Caller(error)) => {
                        use po_client::{
                            cloud_access::authorization::caller_failure,
                            server_access::files::Availability,
                        };
                        Availability::of(&caller_failure(error))
                            .access_key()
                            .unwrap_or("hosts.access.registration")
                    }
                    Some(po_client::application::screen::ScreenFailure::Signaling(error)) => {
                        use po_client::{
                            cloud_access::authorization::auth_failure,
                            server_access::files::Availability,
                        };
                        let failure = auth_failure(&error);
                        Availability::of(&failure)
                            .access_key()
                            .unwrap_or(match failure.status {
                                401 => "hosts.access.session",
                                403 => "hosts.screen.denied",
                                _ => "hosts.access.network",
                            })
                    }
                    Some(po_client::application::screen::ScreenFailure::Offline) => {
                        "hosts.screen.offline"
                    }
                    _ => "cloud.sandbox.screen.disconnected",
                })
                .into(),
                Some((
                    "cloud-screen-retry",
                    tr(if billing {
                        "native.billing.reviewPlanAction"
                    } else {
                        "cloud.sandbox.screen.retry"
                    }),
                    false,
                    Box::new(move |cx| {
                        retry.update(cx, |s, cx| {
                            if billing {
                                cx.emit(crate::features::screen::ScreenEvent::Billing)
                            } else {
                                s.retry(cx)
                            }
                        })
                    }),
                )),
            ));
        } else if self.display_sleeping {
            let wake_entity = entity.clone();
            let caption: SharedString = match &self.operator {
                Some(name) => tf(
                    "cloud.sandbox.screen.asleepWorking",
                    &[("name", name.to_string().into())],
                )
                .into(),
                None => tr("cloud.sandbox.screen.displayAsleep").into(),
            };
            live_viewport = live_viewport.child(
                div()
                    .id("cloud-screen-sleep-surface")
                    .debug_selector(|| "cloud-screen-sleep-surface".into())
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(theme::clickable_cursor())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        wake_entity.update(cx, |s, cx| s.wake_display(cx));
                    })
                    .child(
                        div()
                            .text_size(px(visuals::labels().meta))
                            .text_color(theme::screen_hint())
                            .group_hover("cloud-screen-live", |s| {
                                s.text_color(theme::screen_hint_hover())
                            })
                            .child(caption),
                    ),
            );
        } else {
            live_viewport = live_viewport.child(monitor_busy(
                "cloud-screen-connecting",
                tr("puppytwo.inspector.connectingThisComputer").into(),
            ));
        }

        // ADE's rounded bezel sits inside the padded viewport. Keep the actual
        // desktop square-cornered so the frame never clips remote pixels.
        let mut screen = div()
            .id("cloud-screen-bezel")
            .debug_selector(|| "cloud-screen-bezel".into())
            .absolute()
            .left(px(bezel.x - clip.x))
            .top(px(bezel.y - clip.y))
            .w(px(bezel.w))
            .h(px(bezel.h))
            .opacity(pose.opacity)
            .bg(theme::screen_bezel_surface())
            .when(inline && !custom, |d| {
                d.rounded(px(visuals::corners().dialog))
            })
            .when(self.expanded, |d| {
                let down_l = entity.clone();
                let down_r = entity.clone();
                let down_m = entity.clone();
                let up_l = entity.clone();
                let up_r = entity.clone();
                let up_m = entity.clone();
                let mv = entity.clone();
                let sc = entity.clone();
                let kd = entity.clone();
                let ku = entity.clone();
                let md = entity.clone();
                d.track_focus(&self.focus)
                    .rounded(px(visuals::corners().button))
                    .border_1()
                    .border_color(theme::screen_frame_border())
                    .shadow(vec![BoxShadow {
                        color: theme::screen_modal_shadow().into(),
                        offset: point(px(0.), px(20.)),
                        blur_radius: px(48.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                        cx.stop_propagation();
                        down_l.update(cx, |s, cx| s.on_mouse_down(e, w, cx));
                    })
                    .on_mouse_down(MouseButton::Right, move |e, w, cx| {
                        cx.stop_propagation();
                        down_r.update(cx, |s, cx| s.on_mouse_down(e, w, cx));
                    })
                    .on_mouse_down(MouseButton::Middle, move |e, w, cx| {
                        cx.stop_propagation();
                        down_m.update(cx, |s, cx| s.on_mouse_down(e, w, cx));
                    })
                    .on_mouse_up(MouseButton::Left, move |e, w, cx| {
                        up_l.update(cx, |s, cx| s.on_mouse_up(e, w, cx));
                    })
                    .on_mouse_up(MouseButton::Right, move |e, w, cx| {
                        up_r.update(cx, |s, cx| s.on_mouse_up(e, w, cx));
                    })
                    .on_mouse_up(MouseButton::Middle, move |e, w, cx| {
                        up_m.update(cx, |s, cx| s.on_mouse_up(e, w, cx));
                    })
                    .on_mouse_move(move |e, w, cx| {
                        mv.update(cx, |s, cx| s.on_mouse_move(e, w, cx));
                    })
                    .on_scroll_wheel(move |e, w, cx| {
                        sc.update(cx, |s, cx| s.on_scroll(e, w, cx));
                    })
                    .on_key_down(move |e, w, cx| {
                        kd.update(cx, |s, cx| s.on_key_down(e, w, cx));
                    })
                    .on_key_up(move |e, w, cx| {
                        ku.update(cx, |s, cx| s.on_key_up(e, w, cx));
                    })
                    .on_modifiers_changed(move |e, w, cx| {
                        md.update(cx, |s, cx| s.on_modifiers(e, w, cx));
                    })
            });
        screen = screen.child(live_viewport);
        // Physical monitor controls stay mounted whenever the monitor chassis is
        // visible — never disappearing while sleeping, off, waking, or connecting.
        let toolbar =
            (!custom).then(|| self.screen_toolbar(entity, bezel, clip, pose.opacity, now, cx));
        let container = div()
            .absolute()
            .left(px(if inline { 0. } else { clip.x }))
            .top(px(if inline { 0. } else { clip.y }))
            .w(px(clip.w))
            .h(px(clip.h))
            .when(shown.moving || inline, |d| d.overflow_hidden())
            .when(on_stage, |d| {
                d.children(self.preview_strip(entity, clip, cx))
            });
        if self.expanded {
            let dismiss_bg = entity.clone();
            let dismiss_btn = entity.clone();
            Some(
                container
                    .id("cloud-screen-modal-backdrop")
                    .debug_selector(|| "cloud-screen-modal-backdrop".into())
                    .bg(theme::alpha(theme::screen_backdrop(), pose.opacity))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        dismiss_bg.update(cx, |s, cx| s.set_expanded(false, cx));
                    })
                    .child(
                        div()
                            .id("cloud-screen-fullscreen-close")
                            .debug_selector(|| "cloud-screen-fullscreen-close".into())
                            .absolute()
                            .top(px(16.))
                            .right(px(20.))
                            .size(px(34.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(theme::screen_close_fill())
                            .border_1()
                            .border_color(theme::screen_action_border())
                            .cursor(theme::clickable_cursor())
                            .hover(|s| {
                                s.bg(theme::screen_action_border())
                                    .border_color(theme::screen_close_border_hover())
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                dismiss_btn.update(cx, |s, cx| s.set_expanded(false, cx));
                            })
                            .child(
                                Icon::new("x")
                                    .with_size(px(16.))
                                    .stroke(2.)
                                    .color(theme::screen_close_ink()),
                            ),
                    )
                    .child(screen)
                    .children(toolbar)
                    .into_any_element(),
            )
        } else {
            Some(container.child(screen).children(toolbar).into_any_element())
        }
    }

    /// The picture itself is the control target, not the surrounding bezel or
    /// any letterboxing. Release stays in the toolbar and on Escape.
    fn stage_controls(&self, entity: &Entity<Self>, rect: Rect, shot: Rect) -> Option<AnyElement> {
        let ty = theme::ty().ui;
        if self.phase != StreamPhase::Connected {
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        pill()
                            .debug_selector(|| "cloud-screen-reconnecting".into())
                            .h(px(30.))
                            .px(px(visuals::spacing().section))
                            .text_size(px(ty.meta))
                            .gap(px(visuals::spacing().normal))
                            .child(turning(theme::screen_overlay_ink()))
                            .child(tr("puppytwo.inspector.connectingThisComputer")),
                    )
                    .into_any_element(),
            );
        }

        if self.interactive || !self.can_control() {
            return None;
        }
        // Keep viewing and control on the very same unmodified video surface.
        // The transparent hit target consumes the first click locally.
        let picture = div()
            .absolute()
            .left(px(shot.x - rect.x))
            .top(px(shot.y - rect.y))
            .w(px(shot.w))
            .h(px(shot.h))
            .overflow_hidden();

        let take = entity.clone();
        let generation = self.generation;
        let hint = tr("cloud.sandbox.screen.controlHint");
        let target = div()
            .id("cloud-screen-take-control")
            .debug_selector(|| "cloud-screen-take-control".into())
            .role(Role::Button)
            .aria_label(hint)
            .test_support()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                if matches!(event, ClickEvent::Mouse(e) if e.down.button != MouseButton::Left) {
                    return;
                }
                take.update(cx, |s, cx| {
                    if s.generation == generation {
                        s.take_control(window, cx);
                    }
                });
            })
            .child(
                pill()
                    .debug_selector(|| "cloud-screen-control-hint".into())
                    .min_w_0()
                    .px(px(visuals::spacing().section))
                    .py(px(visuals::spacing().inline))
                    .text_size(px(ty.meta))
                    .opacity(0.)
                    .group_hover("cloud-screen-live", |d| d.opacity(1.))
                    .child(div().truncate().child(hint)),
            );
        Some(
            picture
                .child(target)
                .when(self.is_local(), |d| {
                    let sleep = entity.clone();
                    d.child(
                        pill()
                            .id("local-screen-sleep")
                            .debug_selector(|| "local-screen-sleep".into())
                            .absolute()
                            .top(px(12.))
                            .right(px(12.))
                            .h(px(30.))
                            .px(px(visuals::spacing().section))
                            .gap(px(visuals::spacing().inline))
                            .text_size(px(ty.meta))
                            .opacity(0.)
                            .group_hover("cloud-screen-live", |s| s.opacity(1.))
                            .hover(|s| s.bg(theme::screen_overlay_hover()))
                            .cursor(theme::clickable_cursor())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                sleep.update(cx, |s, cx| s.sleep_local(cx));
                            })
                            .child(Icon::new("moon").with_size(px(13.)).stroke(2.))
                            .child(tr("onboarding.computerMode.screen.sleepAction")),
                    )
                })
                .into_any_element(),
        )
    }
}

/// What the glass says while something is under way. The ring turns, so that
/// waiting never looks like a computer that hangs.
fn monitor_busy(id: &'static str, message: SharedString) -> AnyElement {
    monitor_glass(id)
        .child(
            h_flex()
                .items_center()
                .gap(px(visuals::spacing().normal))
                .child(turning(theme::screen_caption()))
                .child(monitor_words(message)),
        )
        .into_any_element()
}

fn turning(ink: Rgba) -> Div {
    div()
        .flex_none()
        .debug_selector(|| "cloud-screen-turning".into())
        .child(Spinner::new(
            "cloud-screen-turning",
            theme::screen_overlay_border(),
            ink,
        ))
}

fn monitor_words(message: SharedString) -> Div {
    div()
        .max_w(px(300.))
        .text_size(px(visuals::labels().tag))
        .line_height(relative(1.45))
        .text_color(theme::screen_caption())
        .text_center()
        .child(message)
}

fn monitor_glass(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .absolute()
        .inset_0()
        .p(px(visuals::spacing().wide))
        .flex()
        .flex_col()
        .gap(px(visuals::spacing().section))
        .items_center()
        .justify_center()
}

/// Centered quiet status message (+ optional action button) rendered inside
/// the dark monitor glass when the screen is off, asleep, or disconnected.
fn monitor_notice(
    id: &'static str,
    message: SharedString,
    action: Option<StageAction>,
) -> AnyElement {
    let mut inner = monitor_glass(id).child(monitor_words(message));
    if let Some((btn_id, btn_label, disabled, on_click)) = action {
        inner = inner.child(
            div()
                .id(btn_id)
                .debug_selector(move || btn_id.to_string())
                .px(px(visuals::spacing().section))
                .py(px(visuals::spacing().tight))
                .rounded(px(metric::CONTROL_RADIUS))
                .border_1()
                .border_color(theme::screen_action_border())
                .bg(theme::screen_action_fill())
                .text_size(px(visuals::labels().meta))
                .text_color(if disabled {
                    theme::screen_action_disabled()
                } else {
                    theme::screen_action_ink()
                })
                .when(!disabled, |d| {
                    d.cursor(theme::clickable_cursor())
                        .hover(|s| s.bg(theme::screen_frame_border()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            on_click(cx);
                        })
                })
                .child(btn_label),
        );
    }
    inner.into_any_element()
}

/// `.pill`: a dark glass capsule over the live picture in either theme.
fn pill() -> Div {
    h_flex()
        .items_center()
        .rounded_full()
        .bg(theme::screen_overlay_surface())
        .border_1()
        .border_color(theme::screen_overlay_border())
        .shadow(vec![BoxShadow {
            color: theme::screen_pill_shadow().into(),
            offset: point(px(0.), px(10.)),
            blur_radius: px(30.),
            spread_radius: px(0.),
            inset: false,
        }])
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::screen_overlay_ink())
}

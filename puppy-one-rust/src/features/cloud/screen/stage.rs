//! What the screen says about itself (its [`ScreenState`] and status line,
//! which the Header's Computer button and its hover preview read), the
//! live screen over the main area (`.shell`) as it grows in or fades out,
//! and the main area's `Take control` / `Release control`, for
//! [`super::CloudScreen`].
use super::{
    CloudScreen, ScreenLayout, StreamPhase, glyph,
    motion::{DESKTOP, Place, RESOLUTION_PRESETS, STAGE_BEZEL, STAGE_RADIUS, bezel_rect},
};
use crate::{
    features::computer_mode,
    geometry::Rect,
    localization::{t as tr, tf},
    theme::{self, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{
            Button, ButtonVariant, Icon, IconButton, MenuItem, MenuVariant, PopoverMenu, tooltip,
        },
    },
    workspace::cloud::sandbox::{SandboxSettings, ScreenAvailability},
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Disableable as _, h_flex},
    component::Sizable as _,
};
use std::{sync::Arc, time::Instant};

/// Where the computer stands, as its status line says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenState {
    Running,
    Provisioning,
    Asleep,
    Disconnected,
    Off,
}

impl CloudScreen {
    /// Where the computer stands now.
    pub fn state(&self, cx: &App) -> ScreenState {
        // The computer on this computer runs whether or not it has a
        // desktop yet; its display can still drop.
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
                None => tr(if self.is_local() {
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

    /// The latest picture of the desktop and its size, while it streams.
    pub fn preview_frame(&self, cx: &App) -> Option<(Arc<RenderImage>, (u32, u32))> {
        if !self.live(cx) {
            return None;
        }
        Some((self.frame_image.clone()?, self.frame_dims?))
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
        let stage = layout.stage;
        // It never leaves the main area, which clips it while it grows in or
        // fades out.
        let clip = stage;
        if clip.w <= 0. {
            return None;
        }
        let on_stage = shown.place == Place::Stage && !shown.moving;
        let (rect, radius) = (pose.rect, pose.radius);
        let bezel = bezel_rect(stage, rect);
        let now = Instant::now();
        let shutter_alpha = self.shutter_opacity(now);
        let (veil_alpha, scanline_alpha) = self.display_transition_visual(now);
        let local_screen = self.local_screen(cx);
        let stream_off =
            local_screen.is_none() && self.sandbox.availability() == ScreenAvailability::StreamOff;
        let machine_asleep = matches!(local_screen, Some(computer_mode::Screen::Asleep))
            || (local_screen.is_none() && !stream_off && self.phase == StreamPhase::Asleep);
        let local_starting = matches!(local_screen, Some(computer_mode::Screen::Starting));
        let failed = !stream_off && !machine_asleep && !local_starting && self.phase == StreamPhase::Failed;
        let has_live_picture = !stream_off
            && !machine_asleep
            && !local_starting
            && !failed
            && self.frame_image.is_some()
            && self.frame_dims.is_some();

        let off_glass = stream_off || machine_asleep || (self.display_sleeping && !has_live_picture);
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

        if has_live_picture
            && let (Some(image), Some((fw, fh))) = (self.frame_image.clone(), self.frame_dims)
            && let Some(shot) = pose.picture(fw, fh)
        {
            live_viewport = live_viewport
                .child(picture(image, rect, shot, radius).absolute().inset_0())
                .when(shutter_alpha > 0.005, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(theme::alpha(rgb(0xffffff), shutter_alpha)),
                    )
                })
                .when(veil_alpha > 0.005, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(theme::alpha(rgb(0x000000), veil_alpha)),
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
                                    .bg(theme::alpha(rgb(0xffffff), scanline_alpha)),
                            ),
                    )
                })
                .when(on_stage && !self.display_sleeping, |d| {
                    d.children(self.stage_controls(entity))
                });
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
            live_viewport = live_viewport.child(monitor_notice(
                "local-screen-starting-surface",
                tr("onboarding.computerMode.screen.provisioningNote").into(),
                None,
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
            live_viewport = live_viewport.child(monitor_notice(
                "cloud-screen-failed-surface",
                tr("cloud.sandbox.screen.disconnected").into(),
                Some((
                    "cloud-screen-retry",
                    tr("cloud.sandbox.screen.retry"),
                    false,
                    Box::new(move |cx| retry.update(cx, |s, cx| s.retry(cx))),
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
                            .text_size(px(12.))
                            .text_color(theme::alpha(rgb(0xffffff), 0.34))
                            .group_hover("cloud-screen-live", |s| {
                                s.text_color(theme::alpha(rgb(0xffffff), 0.62))
                            })
                            .child(caption),
                    ),
            );
        } else {
            live_viewport = live_viewport.child(monitor_notice(
                "cloud-screen-connecting",
                tr("cloud.sandbox.screen.connecting").into(),
                None,
            ));
        }

        // Flush pure-black padding band directly from the sidebar edges around the
        // remote screen (no floating rounded border, no shadow, 0px content loss).
        let screen = div()
            .id("cloud-screen-bezel")
            .debug_selector(|| "cloud-screen-bezel".into())
            .absolute()
            .left(px(bezel.x - clip.x))
            .top(px(bezel.y - clip.y))
            .w(px(bezel.w))
            .h(px(bezel.h))
            .opacity(pose.opacity)
            .bg(theme::screen_bezel_surface())
            .child(live_viewport);
        // Physical monitor controls stay mounted whenever the monitor chassis is
        // visible — never disappearing while sleeping, off, waking, or connecting.
        let toolbar = self.screen_toolbar(entity, bezel, clip, pose.opacity, now, cx);
        Some(
            div()
                .absolute()
                .left(px(clip.x))
                .top(px(clip.y))
                .w(px(clip.w))
                .h(px(clip.h))
                .when(shown.moving, |d| d.overflow_hidden())
                .child(screen)
                .child(toolbar)
                .into_any_element(),
        )
    }

    /// Tactile desktop-monitor control strip sitting below the pure-black bezel:
    /// - Left (high-frequency): Take/Release control + Screenshot
    /// - Right (low-frequency + hardware): `⋯` display menu (resolution & reconnect)
    ///   plus a breathing status LED and hardware power switch (sleep/wake display).
    /// All buttons remain physically mounted across off/sleep/connecting states —
    /// unavailable buttons simply dim and become non-clickable.
    fn screen_toolbar(
        &self,
        entity: &Entity<Self>,
        bezel: Rect,
        clip: Rect,
        opacity: f32,
        now: Instant,
        cx: &App,
    ) -> AnyElement {
        let t = cx.palette();
        let (cur_w, cur_h) = self.current_resolution();
        let active_req = self.requested_resolution;
        let local_screen = self.local_screen(cx);
        let stream_off =
            local_screen.is_none() && self.sandbox.availability() == ScreenAvailability::StreamOff;
        let machine_asleep = matches!(local_screen, Some(computer_mode::Screen::Asleep))
            || (local_screen.is_none() && !stream_off && self.phase == StreamPhase::Asleep);
        let local_starting = matches!(local_screen, Some(computer_mode::Screen::Starting));
        let failed = !stream_off && !machine_asleep && !local_starting && self.phase == StreamPhase::Failed;
        let powered_off = stream_off || machine_asleep || self.display_sleeping;
        let live_connected =
            !powered_off && !local_starting && !failed && self.phase == StreamPhase::Connected;
        let can_control = live_connected && self.frame_image.is_some();
        let can_screenshot = !powered_off && !local_starting && !failed && self.frame_image.is_some();
        let can_display_menu = !powered_off && !local_starting;

        // Left: high-frequency controls (Take/Release control + Screenshot).
        let control_btn = if self.interactive {
            let release = entity.clone();
            let accent = if t.dark { t.accent } else { t.brand_blue };
            h_flex()
                .id("cloud-screen-release-control")
                .debug_selector(|| "cloud-screen-release-control".into())
                .h(px(24.))
                .pl(px(8.))
                .pr(px(6.))
                .gap(px(6.))
                .items_center()
                .rounded(px(metric::CONTROL_RADIUS))
                .bg(theme::alpha(accent, 0.12))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(accent)
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(theme::alpha(accent, 0.18)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    release.update(cx, |s, cx| s.release_control(cx));
                })
                .child(
                    Icon::new("mouse-pointer-2")
                        .with_size(px(12.5))
                        .stroke(1.85)
                        .color(accent),
                )
                .child(tr("cloud.sandbox.screen.release-control"))
                .child(
                    div()
                        .px(px(4.))
                        .py(px(1.))
                        .rounded(px(3.))
                        .bg(theme::alpha(accent, 0.14))
                        .font_family(theme::mono())
                        .text_size(px(10.5))
                        .text_color(theme::alpha(accent, 0.85))
                        .child(tr("cloud.sandbox.screen.release-shortcut")),
                )
                .into_any_element()
        } else {
            let take = entity.clone();
            let ink = if can_control { t.muted } else { t.subtle };
            Button::new("cloud-screen-toolbar-control")
                .debug_selector(|| "cloud-screen-toolbar-control".into())
                .variant(ButtonVariant::Ghost)
                .h(px(24.))
                .px(px(7.))
                .text_size(px(12.))
                .text_color(ink)
                .disabled(!can_control)
                .leading(
                    Icon::new("mouse-pointer-2")
                        .with_size(px(12.5))
                        .stroke(1.75)
                        .color(ink),
                )
                .label(tr("cloud.sandbox.screen.take-control"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    take.update(cx, |s, cx| s.take_control(window, cx));
                })
                .into_any_element()
        };

        let shot_entity = entity.clone();
        let shot_color = if self.screenshot_copied {
            t.success
        } else if can_screenshot {
            t.muted
        } else {
            t.subtle
        };
        let screenshot_btn = Button::new("cloud-screen-screenshot")
            .debug_selector(|| "cloud-screen-screenshot".into())
            .variant(ButtonVariant::Ghost)
            .h(px(24.))
            .px(px(7.))
            .text_size(px(12.))
            .text_color(shot_color)
            .disabled(!can_screenshot)
            .leading(
                Icon::new(if self.screenshot_copied {
                    "check"
                } else {
                    "scissors"
                })
                .with_size(px(12.5))
                .stroke(1.75)
                .color(shot_color),
            )
            .label(tr(if self.screenshot_copied {
                "cloud.sandbox.screen.screenshotCopied"
            } else {
                "cloud.sandbox.screen.screenshot"
            }))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                shot_entity.update(cx, |s, cx| s.copy_screenshot(cx));
            });

        // Right: low-frequency `⋯` menu (resolution presets + reconnect) + hardware power switch.
        let more_trigger = IconButton::new(
            "cloud-screen-more-trigger",
            Icon::new("ellipsis").with_size(px(14.)).stroke(1.8),
        )
        .debug_selector(|| "cloud-screen-more-trigger".into())
        .small()
        .color(if can_display_menu { t.muted } else { t.subtle })
        .disabled(!can_display_menu)
        .label(tr("cloud.sandbox.screen.displayOptions"))
        .no_tooltip();
        let toggle_entity = entity.clone();
        let menu_entity = entity.clone();
        let reconnect_entity = entity.clone();
        let res_heading = format!("{} · {cur_w} × {cur_h}", tr("cloud.sandbox.screen.resolution"));
        let display_menu: AnyElement = if can_display_menu {
            PopoverMenu::new("cloud-screen-display-popover")
                .anchor(Anchor::TopRight)
                .offset(px(4.))
                .open(self.resolution_menu_open)
                .on_open_change(move |open, _, cx| {
                    toggle_entity.update(cx, |s, cx| s.set_resolution_menu_open(*open, cx));
                })
                .trigger(more_trigger)
                .menu(move |mut menu, _, cx| {
                    let mt = cx.palette();
                    menu = menu
                        .variant(MenuVariant::SidebarAction)
                        .w(px(208.))
                        .child_element(
                            div()
                                .px(px(8.))
                                .pt(px(4.))
                                .pb(px(3.))
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(mt.subtle)
                                .child(res_heading.clone()),
                        );
                    for &(w, h, ratio) in RESOLUTION_PRESETS {
                        let selected = active_req == (w, h);
                        let suffix = if (w, h) == DESKTOP {
                            format!("{ratio} · {}", tr("cloud.sandbox.screen.resolutionDefault"))
                        } else if h > w {
                            format!("{ratio} · {}", tr("cloud.sandbox.screen.resolutionTall"))
                        } else {
                            ratio.to_owned()
                        };
                        let set_entity = menu_entity.clone();
                        menu = menu.item(
                            MenuItem::new(format!("{w} × {h}"))
                                .selector(format!("cloud-screen-resolution-{w}x{h}"))
                                .checked(selected)
                                .shortcut(suffix)
                                .on_click(move |_, cx| {
                                    set_entity.update(cx, |s, cx| s.set_resolution(w, h, cx));
                                }),
                        );
                    }
                    let reconnect = reconnect_entity.clone();
                    menu.separator().item(
                        MenuItem::new(tr("cloud.sandbox.screen.reconnect"))
                            .selector("cloud-screen-reconnect")
                            .icon("refresh-cw")
                            .on_click(move |_, cx| {
                                reconnect.update(cx, |s, cx| s.retry(cx));
                            }),
                    )
                })
                .into_any_element()
        } else {
            more_trigger.into_any_element()
        };

        // Hardware monitor status LED + circular recessed power button.
        let elapsed = now.saturating_duration_since(self.led_epoch).as_secs_f32();
        let reduced = cfg!(test) || cx.reduce_motion();
        let (led_base, led_alpha) = if stream_off || failed {
            (t.text, 0.18)
        } else if self.display_sleeping || machine_asleep {
            let alpha = if reduced {
                0.78
            } else {
                0.28 + 0.67 * (0.5 + 0.5 * (elapsed * 1.75).sin())
            };
            (theme::screen_led_sleep(), alpha)
        } else if live_connected {
            let alpha = if self.operator.is_some() && !reduced {
                0.48 + 0.52 * (0.5 + 0.5 * (elapsed * 3.4).sin())
            } else {
                0.90
            };
            (theme::screen_led_on(), alpha)
        } else {
            let alpha = if reduced {
                0.70
            } else {
                0.42 + 0.53 * (0.5 + 0.5 * (elapsed * 3.8).sin())
            };
            (theme::screen_led_sleep(), alpha)
        };
        let status_led = div()
            .id("cloud-screen-led")
            .debug_selector(|| "cloud-screen-led".into())
            .size(px(5.5))
            .rounded_full()
            .bg(theme::alpha(led_base, led_alpha));

        let power_entity = entity.clone();
        let power_disabled = self.saving || local_starting;
        let power_tip = tr(if powered_off || failed {
            "cloud.sandbox.screen.powerWake"
        } else {
            "cloud.sandbox.screen.powerSleep"
        });
        let (power_bg, power_hover_bg, power_border, power_fg) = if powered_off {
            let amber = theme::screen_led_sleep();
            (
                theme::alpha(amber, 0.14),
                theme::alpha(amber, 0.24),
                theme::alpha(amber, 0.34),
                amber,
            )
        } else {
            (
                theme::alpha(t.text, 0.04),
                t.hover,
                t.border_subtle,
                if power_disabled { t.subtle } else { t.muted },
            )
        };
        let power_btn = div()
            .id("cloud-screen-power")
            .debug_selector(|| "cloud-screen-power".into())
            .size(px(24.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(power_bg)
            .border_1()
            .border_color(power_border)
            .when(power_disabled, |d| d.opacity(0.55))
            .when(!power_disabled, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(power_hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        power_entity.update(cx, |s, cx| s.press_power(cx));
                    })
            })
            .tooltip(tooltip(power_tip))
            .child(glyph::power_glyph(12.5, power_fg));

        h_flex()
            .id("cloud-screen-toolbar")
            .debug_selector(|| "cloud-screen-toolbar".into())
            .absolute()
            .left(px(bezel.x - clip.x))
            .top(px((bezel.bottom() - clip.y) + 8.))
            .w(px(bezel.w))
            .h(px(28.))
            .px(px(STAGE_BEZEL))
            .opacity(opacity)
            .items_center()
            .justify_between()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .items_center()
                    .gap(px(4.))
                    .child(control_btn)
                    .child(screenshot_btn),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(4.))
                    .child(display_menu)
                    .child(div().w(px(1.)).h(px(12.)).mx(px(2.)).bg(t.border_subtle))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.))
                            .child(status_led)
                            .child(power_btn),
                    ),
            )
            .into_any_element()
    }

    /// Over the open screen: `Take control` on hover while view-only, or
    /// Connecting while the stream comes back. Active control stays unobstructed
    /// (`Release control` lives in the bottom toolbar).
    fn stage_controls(&self, entity: &Entity<Self>) -> Option<AnyElement> {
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
                            .h(px(30.))
                            .px(px(12.))
                            .text_size(px(ty.meta))
                            .child(tr("cloud.sandbox.screen.connecting")),
                    )
                    .into_any_element(),
            );
        }

        if self.interactive {
            return None;
        }

        let take = entity.clone();
        Some(
            div()
                .absolute()
                .inset_0()
                .rounded(px(STAGE_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .group_hover("cloud-screen-live", |s| s.bg(theme::screen_veil()))
                .child(
                    pill()
                        .id("cloud-screen-take-control")
                        .debug_selector(|| "cloud-screen-take-control".into())
                        .h(px(36.))
                        .px(px(16.))
                        .gap(px(7.))
                        .text_size(px(ty.control))
                        .opacity(0.)
                        .group_hover("cloud-screen-live", |s| s.opacity(1.))
                        .hover(|s| s.bg(theme::screen_overlay_hover()))
                        .cursor(theme::clickable_cursor())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            take.update(cx, |s, cx| s.take_control(window, cx));
                        })
                        .child(Icon::new("mouse-pointer-2").with_size(px(14.)).stroke(2.))
                        .child(tr("cloud.sandbox.screen.take-control")),
                )
                // A computer on this computer can be put to sleep from its screen.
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
                            .px(px(12.))
                            .gap(px(6.))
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

/// The frame painted as `picture` (window coordinates) inside the element
/// at `rect`, its corners rounded where it shows.
fn picture(image: Arc<RenderImage>, rect: Rect, picture: Rect, radius: f32) -> Canvas<()> {
    let offset = point(px(picture.x - rect.x), px(picture.y - rect.y));
    let extent = size(px(picture.w), px(picture.h));
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let picture = Bounds {
                origin: bounds.origin + offset,
                size: extent,
            };
            let _ = window.paint_image(bounds, picture, Corners::all(px(radius)), image, 0, false);
        },
    )
}

/// Centered quiet status message (+ optional action button) rendered inside
/// the dark monitor glass when the screen is off, asleep, connecting, or disconnected.
fn monitor_notice(
    id: &'static str,
    message: SharedString,
    action: Option<(&'static str, &'static str, bool, Box<dyn Fn(&mut App)>)>,
) -> AnyElement {
    let mut inner = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .absolute()
        .inset_0()
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .items_center()
        .justify_center()
        .child(
            div()
                .max_w(px(300.))
                .text_size(px(12.5))
                .line_height(relative(1.45))
                .text_color(theme::alpha(rgb(0xffffff), 0.48))
                .text_center()
                .child(message),
        );
    if let Some((btn_id, btn_label, disabled, on_click)) = action {
        inner = inner.child(
            div()
                .id(btn_id)
                .debug_selector(move || btn_id.to_string())
                .px(px(12.))
                .py(px(4.))
                .rounded(px(metric::CONTROL_RADIUS))
                .border_1()
                .border_color(theme::alpha(rgb(0xffffff), 0.16))
                .bg(theme::alpha(rgb(0xffffff), 0.06))
                .text_size(px(12.))
                .text_color(if disabled {
                    theme::alpha(rgb(0xffffff), 0.35)
                } else {
                    theme::alpha(rgb(0xffffff), 0.88)
                })
                .when(!disabled, |d| {
                    d.cursor(theme::clickable_cursor())
                        .hover(|s| s.bg(theme::alpha(rgb(0xffffff), 0.12)))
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

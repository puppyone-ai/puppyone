//! Tactile desktop-monitor control strip sitting below the pure-black bezel.
use super::{
    glyph,
    motion::{DESKTOP, RESOLUTION_PRESETS, STAGE_BEZEL},
};
use crate::theme::visuals;
use crate::{
    features::{
        cloud::screen::{ActiveTransport, CloudScreen, StreamPhase},
        computer_mode,
    },
    geometry::Rect,
    localization::t as tr,
    theme::{self, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{
            Button, ButtonVariant, Icon, IconButton, MenuItem, MenuVariant, PopoverMenu, tooltip,
        },
    },
    workspace::cloud::sandbox::ScreenAvailability,
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Disableable as _, h_flex},
    component::Sizable as _,
};
use std::time::Instant;

/// Reuse one set of callbacks, enabled states and menu entities in both layouts.
struct Controls {
    control_btn: AnyElement,
    screenshot_btn: AnyElement,
    expand_btn: AnyElement,
    display_menu: AnyElement,
    status_led: AnyElement,
    power_btn: AnyElement,
    divider_color: Rgba,
    can_display_menu: bool,
}
impl CloudScreen {
    pub(in crate::features::cloud::screen) fn drawer_page(
        &self,
        entity: &Entity<Self>,
        stage: AnyElement,
        cx: &App,
    ) -> AnyElement {
        use po_ui_templates::surface::{Region, Slot};
        let Some(skin) = self
            .drawer_skin
            .as_ref()
            .filter(|s| s.custom(Region::Screen).is_some())
        else {
            return stage;
        };
        let controls = self.controls(entity, Instant::now(), cx);
        let reconnect = entity.clone();
        let retry = IconButton::new(
            "cloud-screen-retry-button",
            Icon::new("refresh-cw").with_size(px(13.)),
        )
        .debug_selector(|| "cloud-screen-retry-button".into())
        .small()
        .disabled(!controls.can_display_menu)
        .label(tr("cloud.sandbox.screen.reconnect"))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            reconnect.update(cx, |s, cx| s.retry(cx));
        });
        let status = div()
            .truncate()
            .child(self.status_line(cx))
            .into_any_element();
        skin.page(
            Region::Screen,
            [
                (Slot::ScreenViewport, stage),
                (Slot::ConnectionStatus, status),
                (Slot::ControlButton, controls.control_btn),
                (Slot::Screenshot, controls.screenshot_btn),
                (Slot::ScreenExpand, controls.expand_btn),
                (Slot::DisplayOptions, controls.display_menu),
                (Slot::StatusLed, controls.status_led),
                (Slot::PowerButton, controls.power_btn),
                (Slot::Reconnect, retry.into_any_element()),
            ],
        )
        .debug_selector(|| "drawer-screen-page".into())
        .into_any_element()
    }

    /// Tactile desktop-monitor control strip sitting below the pure-black bezel:
    /// - Left (high-frequency): Take/Release control + Screenshot
    /// - Right (low-frequency + hardware): `⋯` display menu (resolution & reconnect)
    ///   plus a breathing status LED and hardware power switch (sleep/wake display).
    ///
    /// All buttons remain physically mounted across off/sleep/connecting states —
    /// unavailable buttons simply dim and become non-clickable.
    pub(super) fn screen_toolbar(
        &self,
        entity: &Entity<Self>,
        bezel: Rect,
        clip: Rect,
        opacity: f32,
        now: Instant,
        cx: &App,
    ) -> AnyElement {
        let Controls {
            control_btn,
            screenshot_btn,
            expand_btn,
            display_menu,
            status_led,
            power_btn,
            divider_color,
            ..
        } = self.controls(entity, now, cx);
        let in_modal = self.expanded;
        h_flex()
            .id("cloud-screen-toolbar")
            .debug_selector(|| "cloud-screen-toolbar".into())
            .absolute()
            .left(px(bezel.x - clip.x))
            .top(px(
                (bezel.bottom() - clip.y) + if in_modal { 10. } else { 8. }
            ))
            .w(px(bezel.w))
            .h(px(if in_modal {
                visuals::controls().screen_modal
            } else {
                visuals::controls().screen_bar
            }))
            .px(px(STAGE_BEZEL))
            .opacity(opacity)
            .when(in_modal, |d| {
                d.rounded(px(visuals::corners().card))
                    .bg(rgba(visuals::screen().toolbar))
                    .border_1()
                    .border_color(rgba(visuals::screen().toolbar_border))
            })
            .items_center()
            .justify_between()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .items_center()
                    .gap(px(visuals::spacing().tight))
                    .child(control_btn)
                    .child(screenshot_btn),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(visuals::spacing().tight))
                    .child(expand_btn)
                    .child(display_menu)
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(12.))
                            .mx(px(visuals::spacing().micro))
                            .bg(divider_color),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(visuals::spacing().inline))
                            .child(status_led)
                            .child(power_btn),
                    ),
            )
            .into_any_element()
    }
    /// Same actions and permission gates, without the workspace hardware bezel.
    pub(crate) fn home_controls(&self, entity: &Entity<Self>, cx: &App) -> AnyElement {
        let c = self.controls(entity, Instant::now(), cx);
        h_flex()
            .debug_selector(|| "ade-home-monitor-controls".into())
            .flex_none()
            .items_center()
            .gap(px(visuals::spacing().tight))
            .child(c.control_btn)
            .child(c.screenshot_btn)
            .child(c.expand_btn)
            .child(c.display_menu)
            .child(c.power_btn)
            .into_any_element()
    }

    fn controls(&self, entity: &Entity<Self>, now: Instant, cx: &App) -> Controls {
        let compact = self.presentation == super::super::Presentation::Home && !self.expanded;
        let t = cx.palette();
        let (cur_w, cur_h) = self.current_resolution();
        let active_req = self.requested_resolution;
        let local_screen = self.local_screen(cx);
        let stream_off = self.personal.is_none()
            && local_screen.is_none()
            && self.sandbox.availability() == ScreenAvailability::StreamOff;
        let machine_asleep = matches!(local_screen, Some(computer_mode::Screen::Asleep))
            || (local_screen.is_none() && !stream_off && self.phase == StreamPhase::Asleep);
        let local_starting = matches!(local_screen, Some(computer_mode::Screen::Starting));
        let connecting_cloud = self.is_connecting_cloud(cx);
        let failed = !stream_off
            && !machine_asleep
            && !local_starting
            && !connecting_cloud
            && self.phase == StreamPhase::Failed;
        let powered_off = stream_off || machine_asleep || self.display_sleeping;
        let live_connected = !powered_off
            && !local_starting
            && !connecting_cloud
            && !failed
            && self.phase == StreamPhase::Connected;
        let can_control = self.can_control() && live_connected && self.surface.is_some();
        let can_screenshot = !powered_off
            && !local_starting
            && !connecting_cloud
            && !failed
            && self.surface.is_some();
        let can_display_menu = !powered_off && !local_starting && !connecting_cloud;
        let in_modal = self.expanded;
        let muted_ink = if in_modal {
            rgba(visuals::screen().toolbar_text)
        } else {
            t.muted
        };
        let subtle_ink = if in_modal {
            rgba(visuals::screen().toolbar_disabled)
        } else {
            t.subtle
        };
        let divider_color = if in_modal {
            rgba(visuals::screen().toolbar_divider)
        } else {
            t.border_subtle
        };

        // Home keeps the same actions and accessible names in an icon-only row.
        let action = |button: Button, label: &'static str| {
            if compact {
                button
                    .px(px(visuals::spacing().tight))
                    .tooltip(label)
                    .accessibility_label(label)
            } else {
                button.label(label)
            }
        };
        let control_btn = if self.interactive {
            let release = entity.clone();
            let accent = if t.dark { t.accent } else { t.brand_blue };
            h_flex()
                .id("cloud-screen-release-control")
                .debug_selector(|| "cloud-screen-release-control".into())
                .h(px(visuals::controls().screen_button))
                .pl(px(visuals::spacing().normal))
                .pr(px(visuals::spacing().inline))
                .gap(px(visuals::spacing().inline))
                .items_center()
                .rounded(px(metric::CONTROL_RADIUS))
                .bg(theme::alpha(accent, 0.12))
                .text_size(px(visuals::labels().meta))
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
                .when(compact, |d| {
                    d.tooltip(tooltip(tr("cloud.sandbox.screen.release-control")))
                })
                .when(!compact, |d| {
                    d.child(tr("cloud.sandbox.screen.release-control")).child(
                        div()
                            .px(px(visuals::spacing().tight))
                            .py(px(visuals::spacing().stroke))
                            .rounded(px(visuals::corners().small))
                            .bg(theme::alpha(accent, 0.14))
                            .font_family(theme::mono())
                            .text_size(px(visuals::labels().detail))
                            .text_color(theme::alpha(accent, 0.85))
                            .child(tr("cloud.sandbox.screen.release-shortcut")),
                    )
                })
                .into_any_element()
        } else {
            let take = entity.clone();
            let ink = if can_control { muted_ink } else { subtle_ink };
            Button::new("cloud-screen-toolbar-control")
                .debug_selector(|| "cloud-screen-toolbar-control".into())
                .variant(ButtonVariant::Ghost)
                .h(px(visuals::controls().screen_button))
                .px(px(visuals::spacing().control))
                .text_size(px(visuals::labels().meta))
                .text_color(ink)
                .disabled(!can_control)
                .leading(
                    Icon::new("mouse-pointer-2")
                        .with_size(px(12.5))
                        .stroke(1.75)
                        .color(ink),
                )
                .map(|button| action(button, tr("cloud.sandbox.screen.take-control")))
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
            muted_ink
        } else {
            subtle_ink
        };
        let screenshot_btn = Button::new("cloud-screen-screenshot")
            .debug_selector(|| "cloud-screen-screenshot".into())
            .variant(ButtonVariant::Ghost)
            .h(px(visuals::controls().screen_button))
            .px(px(visuals::spacing().control))
            .text_size(px(visuals::labels().meta))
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
            .map(|button| {
                let label = tr(if self.screenshot_copied {
                    "cloud.sandbox.screen.screenshotCopied"
                } else {
                    "cloud.sandbox.screen.screenshot"
                });
                action(button, label)
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                shot_entity.update(cx, |s, cx| s.copy_screenshot(cx));
            });

        // Fullscreen lightbox modal toggle button (always physically mounted).
        let expand_entity = entity.clone();
        let expand_color = if in_modal {
            rgba(visuals::screen().toolbar_ink)
        } else if can_display_menu {
            muted_ink
        } else {
            subtle_ink
        };
        let expand_btn = IconButton::new(
            "cloud-screen-expand",
            Icon::new(if in_modal { "x" } else { "maximize-2" })
                .with_size(px(13.))
                .stroke(1.8),
        )
        .debug_selector(|| "cloud-screen-expand".into())
        .small()
        .color(expand_color)
        .disabled(!in_modal && !can_display_menu)
        .label(if in_modal {
            "Exit fullscreen"
        } else {
            "Expand screen"
        })
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            expand_entity.update(cx, |s, cx| s.toggle_expanded(cx));
        });

        // Right: low-frequency `⋯` menu (telemetry + resolution presets + reconnect) + hardware power switch.
        let more_trigger = IconButton::new(
            "cloud-screen-more-trigger",
            Icon::new("ellipsis").with_size(px(14.)).stroke(1.8),
        )
        .debug_selector(|| "cloud-screen-more-trigger".into())
        .small()
        .color(if can_display_menu {
            muted_ink
        } else {
            subtle_ink
        })
        .disabled(!can_display_menu)
        .label(tr("cloud.sandbox.screen.displayOptions"))
        .no_tooltip();
        let toggle_entity = entity.clone();
        let menu_entity = entity.clone();
        let reconnect_entity = entity.clone();
        let transport_line = self.transport_status_line();
        let transport_is_webrtc = self.transport == Some(ActiveTransport::WebRtc);
        let fallback_note = self.fallback_note;
        let res_heading = format!(
            "{} · {cur_w} × {cur_h}",
            tr("cloud.sandbox.screen.resolution")
        );
        // Owned displays choose a monitor; a Cloud Computer chooses a size.
        let personal = self.personal.is_some();
        let displays = self.capabilities.clone().unwrap_or_default().displays;
        let selected_display = self.display_id.clone();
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
                    let status_color = if transport_is_webrtc {
                        mt.success
                    } else {
                        mt.muted
                    };
                    menu = menu
                        .variant(MenuVariant::SidebarAction)
                        .w(px(visuals::controls().screen_menu))
                        .child_element(
                            div()
                                .px(px(visuals::spacing().normal))
                                .pt(px(visuals::spacing().compact))
                                .pb(px(visuals::spacing().compact))
                                .flex()
                                .flex_col()
                                .gap(px(visuals::spacing().micro))
                                .child(
                                    div()
                                        .font_family(theme::mono())
                                        .text_size(px(visuals::labels().detail))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(status_color)
                                        .child(transport_line.clone()),
                                )
                                .when_some(fallback_note, |d, note| {
                                    d.child(
                                        div()
                                            .font_family(theme::mono())
                                            .text_size(px(visuals::labels().micro))
                                            .text_color(mt.subtle)
                                            .child(note),
                                    )
                                }),
                        )
                        .separator()
                        .child_element(
                            div()
                                .px(px(visuals::spacing().normal))
                                .pt(px(visuals::spacing().tight))
                                .pb(px(visuals::spacing().mark))
                                .text_size(px(visuals::labels().small))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(mt.subtle)
                                .child(res_heading.clone()),
                        );
                    if personal {
                        for (index, display) in displays.iter().enumerate() {
                            let id = display.id.clone();
                            let screen = menu_entity.clone();
                            menu = menu.item(
                                MenuItem::new(format!(
                                    "{} {}",
                                    tr("puppytwo.inspector.screen"),
                                    index + 1
                                ))
                                .checked(selected_display.as_ref() == Some(&id))
                                .on_click(move |_, cx| {
                                    screen.update(cx, |s, cx| {
                                        if s.personal.is_some()
                                            && s.display_id.as_ref() != Some(&id)
                                        {
                                            s.display_id = Some(id.clone());
                                            s.retry(cx);
                                        }
                                    })
                                }),
                            );
                        }
                    } else {
                        for &(w, h, ratio) in RESOLUTION_PRESETS {
                            let selected = active_req == (w, h);
                            let suffix = if (w, h) == DESKTOP {
                                format!(
                                    "{ratio} · {}",
                                    tr("cloud.sandbox.screen.resolutionDefault")
                                )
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
        let power_disabled = self.saving || local_starting || connecting_cloud;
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
        } else if in_modal {
            (
                rgba(visuals::screen().toolbar_button),
                rgba(visuals::screen().toolbar_hover),
                rgba(visuals::screen().toolbar_hover),
                if power_disabled {
                    subtle_ink
                } else {
                    muted_ink
                },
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

        Controls {
            control_btn,
            screenshot_btn: screenshot_btn.into_any_element(),
            expand_btn: expand_btn.into_any_element(),
            display_menu,
            status_led: status_led.into_any_element(),
            power_btn: power_btn.into_any_element(),
            divider_color,
            can_display_menu,
        }
    }
}

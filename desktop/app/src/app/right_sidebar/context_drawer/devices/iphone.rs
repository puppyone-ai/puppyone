//! Initial setup waits for both grants before starting a local capture.
//! Apple owns pairing. Only the open drawer can deliver gestures.
use crate::{
    app::dialogs::phone_setup::Stage,
    localization::t as tr,
    platform::iphone::{self, Capture, Frame, Permissions, State},
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Icon, IconButton, Spinner},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(in crate::app) struct Preview {
    guided: bool,
    state: State,
    frame: Option<Frame>,
    capture: Option<Capture>,
    pump: Option<Task<()>>,
    pointer: iphone::Pointer,
    input_issue: Option<iphone::Delivery>,
    navigation_unavailable: bool,
    grants: Permissions,
    checked: Option<Instant>,
    activation: Option<Subscription>,
    probe: Option<Task<()>>,
    restart: bool,
}

impl Preview {
    pub(in crate::app) fn guided(cx: &mut Context<Self>) -> Self {
        let mut preview = Self {
            guided: true,
            ..Self::default()
        };
        preview.start(cx);
        preview
    }

    pub(in crate::app) fn setup_state(&self) -> Stage {
        match self.state {
            State::Busy => Stage::Busy,
            State::Interrupted => Stage::Interrupted,
            State::Unavailable => Stage::Lost,
            _ if self.restart => Stage::Restart,
            _ if !self.grants.control => Stage::Control,
            _ if !self.grants.screen || self.state == State::Permission => Stage::Screen,
            State::Waiting => Stage::Waiting,
            State::Ambiguous => Stage::Ambiguous,
            State::Streaming if self.has_picture() => {
                // A system setup window may also produce frames. Never infer
                // that pairing succeeded from a rectangular dialog.
                if !self.frame.as_ref().is_some_and(iphone::phone_shaped) {
                    return Stage::Verify;
                }
                Stage::Ready
            }
            _ => Stage::Finding,
        }
    }

    pub(in crate::app) fn finish_setup(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.guided || !self.has_picture() || !self.grants.ready() {
            return false;
        }
        self.guided = false;
        self.pointer = iphone::Pointer::default();
        cx.notify();
        true
    }

    pub(in crate::app) fn setup_action(&mut self, step: Stage, cx: &mut Context<Self>) {
        if !self.guided || step != self.setup_state() {
            return;
        }
        match step {
            Stage::Lost | Stage::Busy | Stage::Interrupted | Stage::Waiting => self.start(cx),
            Stage::Restart | Stage::Control | Stage::Screen if iphone::available() => {
                self.refresh(cx);
                if step != self.setup_state() {
                    return;
                }
                if self.restart {
                    crate::app::windows::restart_for_phone(cx);
                } else {
                    iphone::request_grant(step == Stage::Control);
                    self.checked = None;
                }
            }
            _ => {}
        }
    }

    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let mut preview = Self::default();
        preview.start(cx);
        preview
    }

    pub(in crate::app) fn stop(&mut self, cx: &mut Context<Self>) {
        self.pump = None;
        self.probe = None;
        self.checked = None;
        self.restart = false;
        self.grants = Permissions::default();
        self.pointer = iphone::Pointer::default();
        self.input_issue = None;
        self.navigation_unavailable = false;
        self.capture = None;
        self.frame = None;
        self.state = State::Finding;
        cx.notify();
    }

    /// What it shows now, small, to remember it by.
    pub(super) fn still(&self) -> Option<crate::platform::views::screen::ScreenSurface> {
        self.frame.as_ref().and_then(iphone::still)
    }

    pub(super) fn has_picture(&self) -> bool {
        self.state == State::Streaming && self.frame.is_some()
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.stop(cx);
        if iphone::available() {
            self.grants = iphone::permissions();
            if !self.guided || self.grants.ready() {
                self.capture = Some(Capture::start());
            }
            self.check_fresh(cx);
        }
        self.pump = Some(cx.spawn(async move |this, cx| {
            while let Ok(Some(delay)) = this.update(cx, |preview, cx| preview.poll(cx)) {
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
            }
        }));
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.checked = Some(Instant::now());
        let live = iphone::permissions();
        if live != self.grants {
            self.grants = live;
            self.pointer = iphone::Pointer::default();
            self.input_issue = None;
            self.restart = false;
            self.probe = None;
            cx.notify();
        }
    }

    fn check_fresh(&mut self, cx: &mut Context<Self>) {
        if !iphone::available() || self.grants.ready() || self.probe.is_some() {
            return;
        }
        self.probe = Some(cx.spawn(async move |this, cx| {
            let ready = cx
                .background_executor()
                .spawn(async { iphone::ready_after_restart() })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.probe = None;
                s.refresh(cx);
                s.restart = ready && !s.grants.ready();
                cx.notify();
            });
        }));
    }

    fn next_step(&self) -> &'static str {
        if self.restart {
            "ade.iphone.restart"
        } else if !self.grants.control {
            "ade.iphone.controlSettings"
        } else {
            "ade.iphone.settings"
        }
    }

    fn settings(&mut self, cx: &mut Context<Self>) {
        if self.capture.is_none() {
            return;
        }
        self.refresh(cx);
        if self.restart {
            crate::app::windows::restart_for_phone(cx);
        } else if let Some(cap) = &self.capture {
            if !self.grants.control {
                cap.control_settings();
            } else if !self.grants.screen {
                cap.open_settings();
            }
        }
    }

    fn accepts_input(&self) -> bool {
        self.has_picture()
            && !self.guided
            && !self.restart
            && self.grants.ready()
            && self.input_issue.is_none()
            && self.frame.as_ref().is_some_and(iphone::phone_shaped)
    }

    fn dispatch(&mut self, command: Option<iphone::Command>, cx: &mut Context<Self>) {
        if !self.accepts_input() {
            return;
        }
        #[cfg(test)]
        if let Some(command) = command
            && cx.has_global::<iphone::TestPhone>()
            && self.has_picture()
        {
            command.record(cx);
            cx.stop_propagation();
            return;
        }
        let (Some(command), Some(capture)) = (command, &self.capture) else {
            return;
        };
        if self.has_picture() {
            let result = command.send(capture);
            let unavailable = result == iphone::Delivery::NavigationUnavailable;
            if unavailable != self.navigation_unavailable {
                self.navigation_unavailable = unavailable;
                cx.notify();
            }
            let issue = match result {
                iphone::Delivery::NavigationUnavailable => None,
                iphone::Delivery::Sent => None,
                problem => Some(problem),
            };
            if self.input_issue != issue {
                self.input_issue = issue;
                self.checked = None;
                self.pointer = iphone::Pointer::default();
                cx.notify();
            }
            cx.stop_propagation();
        }
    }

    fn navigation(&self, cx: &mut Context<Self>) -> AnyElement {
        use iphone::Navigation::{Home, Search, Switcher};
        let dims = theme::visuals::drawer();
        let color = cx.palette().muted;
        let mut buttons = v_flex()
            .items_center()
            .flex_none()
            .gap(px(theme::visuals::spacing().normal));
        for (id, icon, label, action) in [
            ("iphone-home", "house", "ade.iphone.home", Home),
            ("iphone-switcher", "layers", "ade.iphone.switcher", Switcher),
            ("iphone-search", "search", "ade.iphone.search", Search),
        ] {
            buttons = buttons.child(
                IconButton::new(
                    id,
                    Icon::new(icon)
                        .with_size(px(dims.controls.icon))
                        .stroke(dims.lines.icon),
                )
                .debug_selector(move || id.into())
                .small()
                .color(color)
                .label(tr(label))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if s.accepts_input() {
                        let cmd = s.pointer.navigate(action);
                        s.dispatch(cmd, cx);
                    }
                })),
            );
        }
        buttons
            .when(self.pointer.zoomed(), |buttons| {
                buttons.child(
                    IconButton::new(
                        "iphone-reset-zoom",
                        Icon::new("minimize-2").with_size(px(dims.controls.icon)),
                    )
                    .debug_selector(|| "iphone-reset-zoom".into())
                    .small()
                    .color(color)
                    .label(tr("ade.iphone.fit"))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.pointer.reset_zoom();
                        cx.notify();
                    })),
                )
            })
            .into_any_element()
    }

    fn poll(&mut self, cx: &mut Context<Self>) -> Option<u64> {
        // Setup observes grants without launching the Apple app or asking
        // for a second permission. A tap on the current step owns its prompt.
        if self.guided && iphone::available() && self.capture.is_none() {
            self.refresh(cx);
            if !self.grants.ready() {
                self.state = State::Permission;
                return Some(450);
            }
            self.capture = Some(Capture::start());
        }
        let sample = || {
            self.capture
                .as_ref()
                .map(Capture::poll)
                .unwrap_or((State::Unavailable, None))
        };
        #[cfg(any(test, feature = "dev-capture"))]
        let (state, frame) = match cx.try_global::<iphone::TestPhone>() {
            Some(stub) => (stub.0, stub.1.clone()),
            None => sample(),
        };
        #[cfg(not(any(test, feature = "dev-capture")))]
        let (state, frame) = sample();
        if state != State::Streaming && self.state == State::Streaming {
            self.pointer = iphone::Pointer::default();
            self.input_issue = None;
            self.navigation_unavailable = false;
        }
        #[cfg(any(test, feature = "dev-capture"))]
        if cx.has_global::<iphone::TestPhone>() {
            self.grants = cx
                .try_global::<iphone::TestGrants>()
                .map(|g| g.0)
                .unwrap_or(Permissions {
                    screen: state != State::Permission,
                    control: state != State::Permission,
                });
            self.restart = cx.try_global::<iphone::TestGrants>().is_some_and(|g| g.1);
            cx.notify();
        }
        // The permission observer is independent of the frame rate.
        if self.capture.is_some()
            && self
                .checked
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(800))
        {
            self.refresh(cx);
            if self.guided && !self.grants.ready() {
                self.capture = None;
                self.frame = None;
                self.state = State::Permission;
                cx.notify();
                return Some(450);
            }
        }
        // A transport failure may arrive from a delayed release, even if
        // the phone has not produced another frame.
        if state == State::Streaming
            && !self.guided
            && self
                .capture
                .as_ref()
                .is_some_and(|cap| !cap.input_available())
            && self.input_issue != Some(iphone::Delivery::PreviewOnly)
        {
            self.pointer = iphone::Pointer::default();
            self.input_issue = Some(iphone::Delivery::PreviewOnly);
            cx.notify();
        }
        if self.state != state || frame.is_some() {
            self.frame = if state == State::Streaming {
                frame
            } else {
                None
            };
            self.state = state;
            cx.notify();
        }
        // Permission and window discovery continue in the same session.
        if let Some(swipe) = self.capture.as_ref().and_then(Capture::take_swipe)
            && self.accepts_input()
        {
            let command = self.pointer.swipe(swipe);
            self.dispatch(command, cx);
        }
        // No polling after an explicit stop, denial of the stream, or exit.
        match state {
            State::Streaming => Some(16),
            State::Finding | State::Opening => Some(140),
            State::Permission | State::Waiting | State::Ambiguous => Some(800),
            _ => None,
        }
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.activation.is_none() {
            self.activation = Some(cx.observe_window_activation(window, |s, window, cx| {
                if (s.capture.is_some() || s.guided)
                    && iphone::available()
                    && window.is_window_active()
                {
                    s.refresh(cx);
                    s.check_fresh(cx);
                }
            }));
        }
        let t = cx.palette();
        if let Some(capture) = &self.capture {
            capture.watch_swipes(window, self.accepts_input());
        }
        if self.guided {
            // Just the thumbnail repaints at the frame rate. It accepts no input.
            return div()
                .size_full()
                .when_some(self.frame.as_ref(), |d, frame| {
                    d.child(iphone::surface(frame, &self.pointer, t.auxiliary()))
                })
                .into_any_element();
        }
        let ty = theme::ty().right;
        let spacing = theme::visuals::spacing();
        let column = v_flex()
            .id("iphone-panel")
            .debug_selector(|| "iphone-panel".into())
            .size_full()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(spacing.section))
            .text_color(t.text)
            .bg(t.auxiliary());
        if let Some(frame) = &self.frame {
            let issue = if !self.grants.ready() || self.restart {
                Some(iphone::Delivery::Permission)
            } else if !iphone::phone_shaped(frame) {
                Some(iphone::Delivery::PreviewOnly)
            } else {
                self.input_issue
            };
            let preview = div()
                .id("iphone-preview")
                .debug_selector(|| "iphone-preview".into())
                .flex_initial()
                .min_w_0()
                .h_full()
                .aspect_ratio(iphone::aspect_ratio(frame))
                .overflow_hidden()
                .when(issue.is_none(), |d| d.cursor(theme::clickable_cursor()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, e: &MouseDownEvent, _, cx| {
                        if s.accepts_input() && s.pointer.down(e.position, e.click_count) {
                            cx.stop_propagation();
                        }
                    }),
                )
                .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                    let cmd = if e.pressed_button == Some(MouseButton::Left) {
                        s.pointer.motion(e.position)
                    } else {
                        s.pointer.up(None)
                    };
                    s.dispatch(cmd, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|s, e: &MouseUpEvent, _, cx| {
                        let cmd = s.pointer.up(Some(e.position));
                        s.dispatch(cmd, cx);
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        let cmd = s.pointer.up(None);
                        s.dispatch(cmd, cx);
                    }),
                )
                .on_pinch(cx.listener(|s, e: &PinchEvent, _, cx| {
                    if s.accepts_input() && s.pointer.pinch(e) {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .on_scroll_wheel(cx.listener(|s, e: &ScrollWheelEvent, _, cx| {
                    if !s.accepts_input() {
                        return;
                    }
                    let cmd = s.pointer.scroll(e);
                    s.dispatch(cmd, cx);
                }))
                .child(iphone::surface(frame, &self.pointer, t.auxiliary()));
            return column
                .px(px(spacing.normal))
                .py(px(spacing.tight))
                .gap(px(spacing.tight))
                .child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .items_center()
                        .justify_center()
                        .gap(px(spacing.normal))
                        .child(preview)
                        .when(issue.is_none(), |d| d.child(self.navigation(cx))),
                )
                .when(issue.is_none() && self.navigation_unavailable, |d| {
                    d.child(
                        Button::new("iphone-navigation-fallback")
                            .label(tr("ade.iphone.showMirror"))
                            .on_click(cx.listener(|s, _, _, _| {
                                if let Some(cap) = &s.capture {
                                    cap.show_mirror();
                                }
                            })),
                    )
                })
                .when_some(issue, |d, issue| {
                    let permission = issue == iphone::Delivery::Permission;
                    let preview = issue == iphone::Delivery::PreviewOnly;
                    d.child(
                        h_flex()
                            .w_full()
                            .gap(px(spacing.normal))
                            .pb(px(spacing.tight))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(ty.content))
                                    .text_color(t.muted)
                                    .child(tr(if self.restart {
                                        "ade.iphone.restartHint"
                                    } else if permission {
                                        "ade.iphone.control"
                                    } else if preview {
                                        "ade.iphone.previewOnly"
                                    } else {
                                        "ade.iphone.unavailable"
                                    })),
                            )
                            .child(
                                Button::new("iphone-control-settings")
                                    .debug_selector(|| "iphone-control-settings".into())
                                    .variant(ButtonVariant::Solid)
                                    .label(tr(if permission {
                                        self.next_step()
                                    } else if preview {
                                        "ade.iphone.showMirror"
                                    } else {
                                        "ade.iphone.retry"
                                    }))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if !s.has_picture() {
                                            return;
                                        }
                                        if permission {
                                            s.settings(cx);
                                        } else if preview {
                                            if let Some(cap) = &s.capture {
                                                cap.show_mirror();
                                            }
                                        } else if s.input_issue == Some(issue) {
                                            s.start(cx);
                                        }
                                    })),
                            ),
                    )
                })
                .into_any_element();
        }

        let permission = self.state == State::Permission
            || (!self.grants.control
                && matches!(
                    self.state,
                    State::Opening | State::Finding | State::Waiting | State::Ambiguous
                ));
        let (title, detail, action) = match self.state {
            _ if permission => (
                "ade.iphone.accessTitle",
                if self.restart {
                    "ade.iphone.restartHint"
                } else {
                    "ade.iphone.permission"
                },
                Some(self.next_step()),
            ),
            State::Busy => (
                "ade.iphone.inUse",
                "ade.iphone.busy",
                Some("ade.iphone.retry"),
            ),
            State::Interrupted => (
                "ade.iphone.interrupted",
                "ade.iphone.nearby",
                Some("ade.iphone.retry"),
            ),
            State::Unavailable => (
                "ade.iphone.unavailable",
                "ade.iphone.nearby",
                Some("ade.iphone.retry"),
            ),
            State::Ambiguous => ("ade.iphone.finding", "ade.iphone.ambiguous", None),
            State::Waiting => ("ade.iphone.finding", "ade.iphone.waiting", None),
            State::Permission | State::Opening | State::Finding | State::Streaming => {
                ("ade.iphone.finding", "ade.iphone.nearby", None)
            }
        };

        column
            .p(px(spacing.outer))
            .overflow_y_scroll()
            .child(super::phone_mark(
                t.muted,
                theme::visuals::drawer().files.empty_icon,
                false,
            ))
            .child(
                h_flex()
                    .max_w_full()
                    .justify_center()
                    .gap(px(spacing.normal))
                    .when(action.is_none(), |row| {
                        row.child(
                            div()
                                .debug_selector(|| "iphone-connecting".into())
                                .child(Spinner::new("iphone-progress", t.divider, t.muted)),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(ty.content))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_center()
                            .child(tr(title)),
                    ),
            )
            .child(
                div()
                    .max_w(px(theme::visuals::drawer().widths.preview_hint))
                    .text_center()
                    .text_size(px(ty.content))
                    .line_height(px(ty.control_line_height))
                    .text_color(t.muted)
                    .child(tr(detail)),
            )
            .when(permission, |d| {
                d.child(
                    v_flex()
                        .w_full()
                        .max_w(px(theme::visuals::drawer().widths.preview_hint))
                        .gap(px(spacing.normal))
                        .text_size(px(ty.content))
                        .children(
                            [
                                ("iphone-view-grant", "ade.iphone.view", self.grants.screen),
                                (
                                    "iphone-control-grant",
                                    "ade.iphone.operate",
                                    self.grants.control,
                                ),
                            ]
                            .map(|(id, label, granted)| {
                                let allowed = granted || self.restart;
                                h_flex()
                                    .debug_selector(move || id.into())
                                    .w_full()
                                    .gap(px(spacing.normal))
                                    .child(if allowed { "✓" } else { "○" })
                                    .child(div().flex_1().child(tr(label)))
                                    .child(div().text_color(t.muted).child(tr(if allowed {
                                        "ade.iphone.allowed"
                                    } else {
                                        "ade.iphone.needed"
                                    })))
                            }),
                        ),
                )
            })
            .when_some(action, |d, action| {
                let id = if permission {
                    "iphone-settings"
                } else {
                    "iphone-reconnect"
                };
                d.child(
                    Button::new(id)
                        .debug_selector(move || id.into())
                        .variant(ButtonVariant::Solid)
                        .label(tr(action))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if permission && !s.has_picture() {
                                s.settings(cx);
                                return;
                            }
                            // A stale control must never replace a live session.
                            match s.state {
                                State::Busy | State::Interrupted | State::Unavailable => {
                                    s.start(cx)
                                }
                                _ => (),
                            }
                        })),
                )
            })
            .into_any_element()
    }
}

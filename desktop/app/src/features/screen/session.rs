//! Session lifecycle, 3× auto-reconnect, GPU surface swapping, and input
//! forwarding for [`super::MachineScreen`].
use super::{ActiveTransport, MachineScreen, ScreenCommand, StreamPhase, input::button_bit};
use crate::platform::{
    screen::{FramePayload, FrameSlot},
    views::screen::ScreenSurface,
};
use gpui::{
    Bounds, ClipboardItem, Context, KeyDownEvent, KeyUpEvent, ModifiersChangedEvent,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollWheelEvent, Window, px,
};
use po_client::server_access::screen::stream::{TransportError, rfb, webrtc};
use po_client::{
    application::screen::{
        ConnectedScreen, ScreenFailure as ScreenConnectError, ScreenPort, ScreenRecovery,
        ScreenRejection, ScreenTarget,
    },
    cloud_access::{account::Cancellation, computers::sandbox::SandboxSettings},
    server_access::screen::ScreenClient,
};
use std::time::{Duration, Instant};

/// Asleep, switched off or in use: nothing was refused.
fn out_of_reach(failure: ScreenConnectError) -> bool {
    matches!(
        failure,
        ScreenConnectError::Offline | ScreenConnectError::Asleep | ScreenConnectError::Busy
    )
}

impl MachineScreen {
    pub(super) fn apply_setting(&mut self, patch: SandboxSettings, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        if self.saving {
            return;
        }
        self.saving = true;
        self.last_error = None;
        cx.notify();
        let project = target.project_id().to_owned();
        let expected = target.clone();
        let requested_stream = patch.screen_stream == Some(true) || patch.desktop == Some(true);
        let cancel = Cancellation::default();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { target.update(patch, &cancel) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.personal.is_some()
                    || s.local.is_some()
                    || !s
                        .target
                        .as_ref()
                        .is_some_and(|t| t.same_instance(&expected))
                {
                    return;
                }
                s.saving = false;
                let auto_open = std::mem::take(&mut s.open_after_install);
                match result {
                    Ok(updated) => {
                        s.last_error = None;
                        s.sync_sandbox(&project, updated, cx);
                        if auto_open && s.entry_available(cx) {
                            s.show(cx);
                        }
                    }
                    Err(err) => {
                        s.last_error = Some(err);
                        if requested_stream
                            && matches!(
                                err,
                                super::SandboxError::PlanRequired
                                    | super::SandboxError::HoursExhausted
                            )
                        {
                            s.request_screen_access(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_stream(&mut self, cx: &mut Context<Self>) {
        let mut target = if let Some((device, expected)) = &self.personal {
            let Some((broker, binding)) = crate::features::cloud::account::broker_and_binding(cx)
                .filter(|(_, b)| b == expected)
            else {
                return;
            };
            let Some(peer) =
                crate::features::computers::current(cx).and_then(|c| c.other_device(device))
            else {
                return;
            };
            let Some(client) = ScreenClient::for_device(peer) else {
                let failure =
                    match peer.availability(po_client::application::computers::Operation::View) {
                        po_client::application::computers::Availability::Offline => {
                            ScreenConnectError::Offline
                        }
                        _ => ScreenConnectError::Disabled,
                    };
                self.teardown_session(cx);
                if !out_of_reach(failure) {
                    self.forget_bound_frame(cx);
                }
                self.capabilities = None;
                self.failure = Some(failure);
                self.phase = StreamPhase::Failed;
                cx.notify();
                return;
            };
            ScreenTarget::personal(&client, broker, binding, self.display_id.clone())
        } else {
            match (self.local_port(cx), self.target.clone()) {
                // Computer Mode's virtual desktop, not the user's own display.
                (Some(port), _) => ScreenTarget::local(port),
                (None, Some(target)) if !self.is_local() => ScreenTarget::cloud(target),
                _ => return,
            }
        };
        // Owned displays keep their size and select a display; they never fall back.
        let personal = target.is_personal();
        self.failure = None;
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.phase = StreamPhase::Connecting;
        if self.last_frame_dims.is_none() {
            self.last_frame_dims = self.display_surface(cx).map(ScreenSurface::dims);
        }
        let delay = self.reconnect_delay;

        self.session_task = Some(cx.spawn(async move |this, cx| {
            let mut recovery = ScreenRecovery::default();
            loop {
                let stream_cancel = Cancellation::default();
                let current = this
                    .update(cx, |s, _| {
                        if s.generation != generation {
                            return false;
                        }
                        if let Some(prev) = s.stream_cancel.replace(stream_cancel.clone()) {
                            prev.cancel();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !current {
                    return;
                }
                let connect_target = target.clone();
                let connect_cancel = stream_cancel.clone();
                let try_webrtc = recovery.prefer_webrtc();
                let opened = cx
                    .background_executor()
                    .spawn(async move { connect_target.connect_with_inventory(try_webrtc, &connect_cancel) })
                    .await;
                let (connected_screen, cloud_plan) = match opened {
                    Ok(session) => {
                        target.pin_display(&session);
                        let active = this
                            .update(cx, |s, cx| {
                                if s.generation != generation || !s.authorized(cx) {
                                    return false;
                                }
                                s.billing_requested = false;
                                s.previews.targets = session.previews;
                                if let Some(caps) = session.capabilities {
                                    s.display_id = session.selected_display;
                                    s.capabilities = Some(caps);
                                }
                                true
                            })
                            .unwrap_or(false);
                        if !active {
                            stream_cancel.cancel();
                            return;
                        }
                        (session.transport, session.cloud_plan)
                    }
                    Err(ScreenRejection { reason: ScreenConnectError::PlanRequired, .. }) if !personal => {
                        let _ = this.update(cx, |s, cx| {
                            if s.generation == generation {
                                let was_shown = s.is_shown(cx);
                                s.teardown_active_handles(false, cx);
                                s.sandbox.desktop_entitled = Some(false);
                                s.last_error = Some(
                                    po_client::cloud_access::computers::sandbox::SandboxError::PlanRequired,
                                );
                                s.phase = StreamPhase::Idle;
                                s.check_requested_billing(cx);
                                s.settle_visibility(was_shown, cx);
                                cx.notify();
                            }
                        });
                        return;
                    }
                    Err(ScreenRejection { reason: ScreenConnectError::Asleep, .. }) => {
                        let _ = this.update(cx, |s, cx| {
                            if s.generation == generation {
                                s.teardown_active_handles(true, cx);
                                s.phase = StreamPhase::Asleep;
                                s.billing_requested = false;
                                cx.notify();
                            }
                        });
                        return;
                    }
                    Err(ScreenRejection { reason: error, alternatives }) => {
                        let _ = this.update(cx, |s, cx| {
                            if s.generation == generation {
                                s.teardown_active_handles(out_of_reach(error), cx);
                                if !alternatives.is_empty() && s.authorized(cx) {
                                    s.capabilities = Some(po_client::application::screen::ScreenCapabilities {
                                        displays: alternatives,
                                        control: false,
                                    });
                                }
                                s.failure = Some(error);
                                s.phase = StreamPhase::Failed;
                                s.check_requested_billing(cx);
                                cx.notify();
                            }
                        });
                        return;
                    }
                };

                let (cmd_tx, cmd_rx) = async_channel::bounded::<ScreenCommand>(256);
                let (slot, wake_rx) = FrameSlot::pair();
                let initial_size = this
                    .update(cx, |s, _| {
                        if s.generation != generation {
                            return None;
                        }
                        s.command_tx = Some(cmd_tx.clone());
                        s.phase = StreamPhase::Connecting;
                        // Fixed until the user manually picks another preset.
                        Some(s.requested_resolution)
                    })
                    .ok()
                    .flatten();
                if !personal && let Some((w, h)) = initial_size {
                    let _ = cmd_tx.try_send(ScreenCommand::Resize {
                        width: w,
                        height: h,
                    });
                }

                let is_local = target.is_local();
                let is_webrtc = matches!(connected_screen, ConnectedScreen::WebRtc { .. });
                let active_transport = if is_local {
                    ActiveTransport::LocalVnc
                } else if is_webrtc {
                    ActiveTransport::WebRtc
                } else {
                    ActiveTransport::Rfb
                };
                if !is_local && try_webrtc && !is_webrtc {
                    crate::platform::diagnostics::note(
                        "[cloud-screen] webrtc unavailable, using rfb",
                        &[],
                    );
                    let _ = this.update(cx, |s, cx| {
                        if s.generation == generation {
                            s.fallback_note = Some("Signal unavailable → RFB");
                            cx.notify();
                        }
                    });
                }
                let _ = this.update(cx, |s, cx| {
                    if s.generation == generation {
                        s.transport = Some(active_transport);
                        s.stream_stats = Default::default();
                        s.screen_trace = if is_webrtc {
                            crate::platform::screen::trace::Trace::start()
                        } else {
                            None
                        };
                        if is_webrtc {
                            s.fallback_note = None;
                        }
                        cx.notify();
                    }
                });
                let transport_slot = slot.clone();
                let session_target = target.clone();
                let playback = async move {
                    match connected_screen {
                        ConnectedScreen::Vnc(socket) => {
                            rfb::run_session(
                                socket,
                                cmd_rx,
                                move || {
                                    crate::platform::diagnostics::note(
                                        "[cloud-screen] stream connected",
                                        &[(
                                            "transport",
                                            if is_local { "local-vnc" } else { "rfb" },
                                        )],
                                    );
                                },
                                transport_slot,
                            )
                            .await
                        }
                        ConnectedScreen::WebRtc {
                            signal,
                            ice_servers,
                            region,
                        } => {
                            let ice_count = ice_servers.len().to_string();
                            let has_turn = ice_servers.iter().any(|s| {
                                s.urls
                                    .iter()
                                    .any(|u| u.starts_with("turn:") || u.starts_with("turns:"))
                            });
                            crate::platform::diagnostics::note(
                                "[cloud-screen] starting webrtc h264",
                                &[
                                    ("region", region.as_deref().unwrap_or("unknown")),
                                    ("ice_servers", &ice_count),
                                    ("has_turn", if has_turn { "true" } else { "false" }),
                                ],
                            );
                            webrtc::run_session(
                                signal,
                                ice_servers,
                                cmd_rx,
                                move || {
                                    crate::platform::diagnostics::note(
                                        "[cloud-screen] stream connected",
                                        &[("transport", "webrtc-h264")],
                                    );
                                },
                                transport_slot,
                            )
                            .await
                        }
                    }
                };
                let transport_job = cx.background_executor().spawn(async move {
                    session_target.run_stream(&stream_cancel, playback).await
                });

                let ui_this = this.clone();
                let pump = cx.spawn(async move |cx| {
                    while wake_rx.recv().await.is_ok() {
                        let Some(payload) = slot.take() else {
                            continue;
                        };
                        let stats = slot.stats();
                        let ok = ui_this.update(cx, |s, cx| {
                            if s.generation == generation && s.authorized(cx) {
                                s.stream_stats = stats;
                                s.present_payload(payload, cx);
                            }
                        });
                        if ok.is_err() {
                            break;
                        }
                    }
                });

                let outcome = transport_job.await;
                drop(pump);

                // Retire input before waiting or falling back. A retained surface
                // is not proof that this transport ever produced a valid frame.
                let Ok(Some(presented)) = this.update(cx, |s, cx| {
                    if s.generation != generation {
                        return None;
                    }
                    if outcome == Err(TransportError::Auth) || !s.authorized(cx) {
                        s.teardown_active_handles(false, cx);
                        s.phase = StreamPhase::Failed;
                        cx.notify();
                        return None;
                    }
                    let presented = s.phase == StreamPhase::Connected;
                    s.begin_reconnect(cx);
                    Some(presented)
                }) else {
                    return;
                };
                crate::platform::diagnostics::note(
                    "[cloud-screen] transport ended",
                    &[
                        ("transport", &format!("{active_transport:?}")),
                        ("presented", if presented { "yes" } else { "no" }),
                        ("result", &format!("{outcome:?}")),
                    ],
                );
                let retry = recovery.after_loss(presented, cloud_plan);
                if retry == Some(0) {
                    // WebRTC failed before first frame (e.g. legacy image or blocked UDP
                    // without TURN): seamlessly fall back to accelerated RFB immediately.
                    crate::platform::diagnostics::note(
                        "[cloud-screen] webrtc fallback to rfb",
                        &[("reason", "no_first_frame")],
                    );
                    let _ = this.update(cx, |s, cx| {
                        if s.generation == generation {
                            s.fallback_note = Some("WebRTC timeout → RFB");
                            cx.notify();
                        }
                    });
                    continue;
                }
                if retry.is_some() {
                    cx.background_executor().timer(delay).await;
                    let alive = this
                        .update(cx, |s, _| s.generation == generation)
                        .unwrap_or(false);
                    if !alive {
                        return;
                    }
                    continue;
                }

                let _ = this.update(cx, |s, cx| {
                    if s.generation == generation {
                        s.teardown_active_handles(true, cx);
                        s.phase = StreamPhase::Failed;
                        cx.notify();
                    }
                });
                return;
            }
        }));
    }

    pub(super) fn present_payload(&mut self, payload: FramePayload, cx: &mut Context<Self>) {
        let Some(surface) = ScreenSurface::from_payload(payload) else {
            return;
        };
        if let Some(trace) = self.screen_trace.as_mut() {
            trace.received();
        }
        self.fps_frames = self.fps_frames.saturating_add(1);
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.fps_window_start);
        if elapsed >= Duration::from_secs(1) {
            self.fps = ((self.fps_frames as f32) / elapsed.as_secs_f32()).round() as u32;
            self.fps_frames = 0;
            self.fps_window_start = now;
        }
        // VideoToolbox publishes the frame before the transport calls
        // on_connected. A static desktop may not send a second frame.
        let first_frame = self.phase == StreamPhase::Connecting;
        if first_frame {
            self.phase = StreamPhase::Connected;
            // The file stays until this session leaves a newer picture.
            if let Some(key) = self.bound_machine() {
                self.drop_still(&key, cx);
            }
            crate::platform::diagnostics::note("[cloud-screen] first frame presented", &[]);
        }
        self.present_surface(surface, cx);
        if first_frame {
            self.start_previews(cx);
        }
    }

    pub(super) fn present_surface(&mut self, surface: ScreenSurface, cx: &mut Context<Self>) {
        let dims = surface.dims();
        let old = self.surface.replace(surface);
        self.last_frame_dims = Some(dims);
        if let Some(old) = old {
            old.drop_gpu_resources(cx);
        }
        cx.notify();
    }

    /// Encodes the latest live desktop frame into a standard RGBA PNG and copies
    /// it to the system clipboard with a brief camera shutter flash and inline
    /// confirmation.
    pub fn copy_screenshot(&mut self, cx: &mut Context<Self>) {
        if !self.live(cx) || !self.is_shown(cx) {
            return;
        }
        let Some(png) = self.surface.as_ref().and_then(ScreenSurface::encode_png) else {
            return;
        };
        let clip_img = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
        cx.write_to_clipboard(ClipboardItem::new_image(&clip_img));
        self.screenshot_copied = true;
        if !cfg!(test) && !cx.reduce_motion() {
            self.shutter_flash = Some(Instant::now());
        }
        self.screenshot_feedback_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1600))
                .await;
            let _ = this.update(cx, |s, cx| {
                s.screenshot_copied = false;
                s.shutter_flash = None;
                s.screenshot_feedback_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn detach_transport(&mut self, cx: &mut Context<Self>) {
        self.release_control(cx);
        self.previews.detach(cx);
        self.live_display_rect.set(None);
        self.command_tx = None;
        self.capabilities = None;
        self.transport = None;
        self.stream_stats = Default::default();
        self.screen_trace = None;
        self.fallback_note = None;
        self.fps = 0;
        self.fps_frames = 0;
        self.fps_window_start = Instant::now();
        if let Some(cancel) = self.stream_cancel.take() {
            cancel.cancel();
        }
    }

    /// Same target, same display. Hold just the existing texture; no extra
    /// decoder, thumbnail conversion or input lease during automatic retries.
    pub(super) fn begin_reconnect(&mut self, cx: &mut Context<Self>) {
        self.detach_transport(cx);
        self.phase = StreamPhase::Connecting;
        cx.notify();
    }

    /// Losing access must not leave even the wall thumbnail behind. With
    /// `keep`, the computer is only out of reach: what it last showed stays.
    fn teardown_active_handles(&mut self, keep: bool, cx: &mut Context<Self>) {
        self.previews.enabled = false;
        self.detach_transport(cx);
        if let Some(old) = self.surface.take() {
            if keep {
                self.remember_frame(&old, cx);
            }
            old.drop_gpu_resources(cx);
        }
        if keep {
            self.last_frame_dims = None;
        } else {
            self.forget_bound_frame(cx);
        }
    }

    pub(super) fn teardown_session(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.session_task = None;
        self.previews.enabled = false;
        self.detach_transport(cx);
        if let Some(old) = self.surface.take() {
            self.remember_frame(&old, cx);
            old.drop_gpu_resources(cx);
        }
        self.phase = StreamPhase::Idle;
    }

    pub(super) fn send_cmd(&mut self, cmd: ScreenCommand) {
        if self.personal.is_some() && matches!(cmd, ScreenCommand::Resize { .. }) {
            return;
        }
        let Some(tx) = &self.command_tx else {
            return;
        };
        if tx.try_send(cmd).is_err() && self.personal.is_some() {
            // Losing a key-up or release under backpressure could leave
            // the remote user with a stuck key. End the lease instead.
            if let Some(cancel) = &self.stream_cancel {
                cancel.cancel()
            }
            tx.close();
            self.interactive = false;
            self.input = Default::default();
        }
    }

    pub(super) fn release_inputs(&mut self) {
        for cmd in self.input.release_all() {
            self.send_cmd(cmd);
        }
    }

    /// Where the main area is, so the pointer lands on the right desktop
    /// pixel. The desktop never follows it: its size is [`ui::motion::DESKTOP`].
    pub(super) fn update_viewport_bounds(&mut self, bounds: Bounds<Pixels>, _: &mut Context<Self>) {
        self.viewport_bounds = Some(bounds);
    }

    pub(super) fn on_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_interactive(cx) {
            return;
        }
        self.focus.focus(w, cx);
        if let Some((x, y)) = self.pointer_at(e.position)
            && let Some(bit) = button_bit(e.button)
        {
            self.input.buttons |= bit;
            self.input.pointer_sent((x, y), Instant::now());
            self.send_cmd(ScreenCommand::Pointer {
                mask: self.input.buttons,
                x,
                y,
            });
        }
        cx.stop_propagation();
    }

    pub(super) fn on_mouse_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.is_interactive(cx) {
            return;
        }
        // Only a press the desktop saw is released there (not one in the
        // margin around it).
        if let Some(bit) = button_bit(e.button)
            && self.input.buttons & bit != 0
        {
            self.input.buttons &= !bit;
            let (x, y) = self
                .pointer_at(e.position)
                .unwrap_or_else(|| self.input.latest_pos());
            self.input.pointer_sent((x, y), Instant::now());
            self.send_cmd(ScreenCommand::Pointer {
                mask: self.input.buttons,
                x,
                y,
            });
        }
        cx.stop_propagation();
    }

    pub(super) fn on_mouse_move(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_interactive(cx) {
            return;
        }
        let Some(pos) = self.pointer_at(e.position) else {
            return;
        };
        let now = Instant::now();
        let Some(delay) = self.input.queue_move(pos, now) else {
            return;
        };
        if delay.is_zero() {
            if let Some(cmd) = self.input.take_move(now) {
                self.send_cmd(cmd);
            }
        } else if self.input.move_timer.is_none() {
            let timer = cx.background_executor().timer(delay);
            self.input.move_timer = Some(cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |s, cx| {
                    if !s.is_interactive(cx) {
                        s.input.cancel_move();
                    } else if let Some(cmd) = s.input.take_move(Instant::now()) {
                        s.send_cmd(cmd);
                    }
                });
            }));
        }
    }

    pub(super) fn on_scroll(
        &mut self,
        e: &ScrollWheelEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_interactive(cx) {
            return;
        }
        if let Some((x, y)) = self.pointer_at(e.position) {
            let delta = e.delta.pixel_delta(px(24.));
            self.input.scroll_accum_y += f32::from(delta.y);
            self.input.scroll_accum_x += f32::from(delta.x);
            let steps_y = (self.input.scroll_accum_y / 24.).trunc().clamp(-16., 16.) as i32;
            self.input.scroll_accum_y -= (steps_y as f32) * 24.;
            let steps_x = (self.input.scroll_accum_x / 24.).trunc().clamp(-16., 16.) as i32;
            self.input.scroll_accum_x -= (steps_x as f32) * 24.;
            if steps_x != 0 || steps_y != 0 {
                self.input.pointer_sent((x, y), Instant::now());
            }
            let bit_y = if steps_y > 0 { 1 << 3 } else { 1 << 4 };
            for _ in 0..steps_y.unsigned_abs() {
                self.send_cmd(ScreenCommand::Pointer {
                    mask: self.input.buttons | bit_y,
                    x,
                    y,
                });
                self.send_cmd(ScreenCommand::Pointer {
                    mask: self.input.buttons,
                    x,
                    y,
                });
            }
            let bit_x = if steps_x > 0 { 1 << 5 } else { 1 << 6 };
            for _ in 0..steps_x.unsigned_abs() {
                self.send_cmd(ScreenCommand::Pointer {
                    mask: self.input.buttons | bit_x,
                    x,
                    y,
                });
                self.send_cmd(ScreenCommand::Pointer {
                    mask: self.input.buttons,
                    x,
                    y,
                });
            }
        }
        cx.stop_propagation();
    }

    pub(super) fn on_key_down(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.is_interactive(cx) || e.keystroke.modifiers.platform {
            return;
        }
        if e.keystroke.key.eq_ignore_ascii_case("escape")
            && !e.keystroke.modifiers.control
            && !e.keystroke.modifiers.alt
            && !e.keystroke.modifiers.shift
        {
            self.release_control(cx);
            cx.stop_propagation();
            return;
        }
        for cmd in self.input.key_down(&e.keystroke) {
            self.send_cmd(cmd);
        }
        cx.stop_propagation();
    }

    pub(super) fn on_key_up(&mut self, e: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.is_interactive(cx) || e.keystroke.modifiers.platform {
            return;
        }
        for cmd in self.input.key_up(&e.keystroke) {
            self.send_cmd(cmd);
        }
        cx.stop_propagation();
    }

    pub(super) fn on_modifiers(
        &mut self,
        e: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_interactive(cx) {
            return;
        }
        let mut cmds = Vec::new();
        self.input.sync_modifiers(e.modifiers, &mut cmds);
        for cmd in cmds {
            self.send_cmd(cmd);
        }
    }
}

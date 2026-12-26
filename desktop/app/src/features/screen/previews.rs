//! Each secondary has one replaceable frame and a child cancellation token.
//! Only the primary owns input, history, billing prompts or a reconnect loop.
use super::{MachineScreen, Rect, ScreenSurface, tr};
use crate::{
    platform::screen::{FramePayload, FrameSlot},
    theme::{self, visuals},
};
use gpui::{prelude::*, *};
use po_client::{cloud_access::account::Cancellation, server_access::screen::ScreenPreview};

#[derive(Default)]
pub(super) struct Previews {
    pub(super) enabled: bool,
    pub(super) targets: Vec<ScreenPreview>,
    views: Vec<Preview>,
}

struct Preview {
    display: String,
    number: usize,
    surface: Option<ScreenSurface>,
    ended: bool,
    stop: Cancellation,
    _task: Task<()>,
}

impl Preview {
    fn replace(&mut self, next: Option<ScreenSurface>, cx: &mut App) {
        if let Some(old) = std::mem::replace(&mut self.surface, next) {
            old.drop_gpu_resources(cx);
        }
    }
}

impl Previews {
    pub(super) fn stop(&mut self, cx: &mut App) {
        for mut preview in self.views.drain(..) {
            preview.stop.cancel();
            preview.replace(None, cx);
        }
    }

    pub(super) fn detach(&mut self, cx: &mut App) {
        self.stop(cx);
        self.targets.clear();
    }
}

impl MachineScreen {
    pub(super) fn can_preview_displays(&self, cx: &App) -> bool {
        self.personal.is_some()
            && !self.previews.targets.is_empty()
            && self
                .stream_cancel
                .as_ref()
                .is_some_and(|stop| !stop.is_cancelled())
            && self.is_shown(cx)
            && self.live(cx)
    }

    pub(super) fn toggle_previews(&mut self, cx: &mut Context<Self>) {
        if self.previews.enabled {
            self.previews.enabled = false;
            self.previews.stop(cx);
        } else if self.can_preview_displays(cx) {
            self.previews.enabled = true;
            self.start_previews(cx);
        }
        self.live_display_rect.set(None);
        cx.notify();
    }

    /// Start only after the primary has actually displayed a picture. A
    /// disabled toggle or an old single-stream server opens no extra sockets.
    pub(super) fn start_previews(&mut self, cx: &mut Context<Self>) {
        if !self.previews.enabled
            || !self.previews.views.is_empty()
            || !self.can_preview_displays(cx)
        {
            return;
        }
        let (Some(parent), Some(caps)) = (&self.stream_cancel, &self.capabilities) else {
            return;
        };
        let generation = self.generation;
        for target in self.previews.targets.iter().cloned() {
            let display = target.display().to_owned();
            let Some(ordinal) = caps.displays.iter().position(|d| d.id == display) else {
                continue;
            };
            let index = self.previews.views.len();
            let stop = parent.child();
            let cancel = stop.clone();
            let task = cx.spawn(async move |this, cx| {
                let (slot, wake) = FrameSlot::pair();
                let job = cx
                    .background_executor()
                    .spawn(target.stream(slot.clone(), cancel.clone()));
                let view = this.clone();
                let current = cancel.clone();
                let pump = cx.spawn(async move |cx| {
                    while wake.recv().await.is_ok() {
                        if current.is_cancelled() {
                            return;
                        }
                        let Some(payload) = slot.take() else { continue };
                        if view
                            .update(cx, |s, cx| {
                                s.preview_frame(generation, index, Some(payload), cx);
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                });
                let _ = job.await;
                drop(pump);
                if !cancel.is_cancelled() {
                    let _ = this.update(cx, |s, cx| s.preview_frame(generation, index, None, cx));
                }
            });
            self.previews.views.push(Preview {
                display,
                number: ordinal + 1,
                surface: None,
                ended: false,
                stop,
                _task: task,
            });
        }
        self.live_display_rect.set(None);
    }

    fn preview_frame(
        &mut self,
        generation: u64,
        index: usize,
        payload: Option<FramePayload>,
        cx: &mut Context<Self>,
    ) {
        if self.generation != generation || !self.previews.enabled || !self.live(cx) {
            return;
        }
        let Some(view) = self.previews.views.get_mut(index) else {
            return;
        };
        if view.stop.is_cancelled() || view.ended {
            return;
        }
        let next = if let Some(frame) = payload {
            let Some(surface) = ScreenSurface::from_payload(frame) else {
                return;
            };
            Some(surface)
        } else {
            view.ended = true;
            None
        };
        view.replace(next, cx);
        cx.notify();
    }

    /// Reserve space independently of the received frame sizes so switches,
    /// letterboxing and pointer mapping always use the same primary viewport.
    pub(super) fn primary_stage(&self, stage: Rect) -> Rect {
        if self.previews.views.is_empty() {
            return stage;
        }
        let strip = (stage.h * 0.20).clamp(0., 120.).round();
        Rect::new(stage.x, stage.y + strip, stage.w, stage.h - strip)
    }

    pub(super) fn preview_strip(
        &self,
        entity: &Entity<Self>,
        stage: Rect,
        cx: &App,
    ) -> Option<AnyElement> {
        let views = &self.previews.views;
        if views.is_empty() || !self.is_shown(cx) || !self.live(cx) {
            return None;
        }
        let gap = visuals::spacing().compact;
        let height = self.primary_stage(stage).y - stage.y;
        let side = if self.expanded { 64. } else { gap };
        let width = ((stage.w - 2. * side + gap) / views.len() as f32 - gap).min(height * 1.8);
        if width <= 0. || height <= gap {
            return None;
        }
        let radius = visuals::corners().control;
        let generation = self.generation;
        let strip = div()
            .id("screen-preview-strip")
            .debug_selector(|| "screen-preview-strip".into())
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(height))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(gap))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        Some(
            strip
                .children(views.iter().enumerate().map(|(index, view)| {
                    let screen = entity.clone();
                    let display = view.display.clone();
                    let label = if width >= 132. {
                        format!(
                            "{} {} · {}",
                            tr("puppytwo.inspector.screen"),
                            view.number,
                            tr("native.screen.viewOnly")
                        )
                    } else {
                        format!("{} {}", tr("puppytwo.inspector.screen"), view.number)
                    };
                    let tile = div()
                        .id(("screen-display-preview", index))
                        .debug_selector(move || format!("screen-display-preview-{index}"))
                        .relative()
                        .w(px(width))
                        .h(px(height - gap))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme::screen_bezel_surface())
                        .rounded(px(radius))
                        .border_1()
                        .border_color(theme::screen_frame_border())
                        .hover(|s| s.border_color(theme::screen_close_border_hover()))
                        .text_size(px(visuals::labels().detail))
                        .text_color(theme::screen_overlay_ink())
                        .cursor(theme::clickable_cursor())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            screen.update(cx, |s, cx| {
                                if s.generation == generation
                                    && s.previews.enabled
                                    && s.can_preview_displays(cx)
                                {
                                    s.select_display(&display, cx);
                                }
                            });
                        });
                    let tile = if let Some(surface) = &view.surface {
                        tile.child(surface.paint_contained(radius).size_full())
                    } else if view.ended {
                        tile.child(tr("native.screen.disconnected"))
                    } else {
                        tile.child(tr("ade.overview.glass.connecting"))
                    };
                    tile.child(
                        div()
                            .absolute()
                            .bottom(px(gap))
                            .left(px(gap))
                            .bg(theme::screen_overlay_surface())
                            .rounded(px(radius))
                            .px(px(gap))
                            .py(px(visuals::spacing().micro))
                            .child(label),
                    )
                }))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/screen/component/po_app/screen/previews.rs"]
mod component_tests;

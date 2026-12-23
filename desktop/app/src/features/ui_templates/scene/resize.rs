//! Resize a mount inside any custom row. The standard shell still remembers
//! its own pane preferences. A custom drag never overwrites those preferences.
use crate::{theme::metric::PANE_SASH, ui::components::ResizeHandle};
use gpui::{prelude::*, *};

#[derive(Default)]
struct Width {
    chosen: Option<f32>,
    drag: Option<(Pixels, f32)>,
}

#[derive(IntoElement)]
pub(super) struct Mount {
    pub content: Div,
    pub name: String,
    pub width: f32,
    pub left: bool,
    pub max: Option<f32>,
}

impl RenderOnce for Mount {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let name = SharedString::from(format!("template-resize-{}", self.name));
        let state =
            window.use_keyed_state(SharedString::from(format!("{name}-width")), cx, |_, _| {
                Width::default()
            });
        let limit = f32::from(window.viewport_size().width).min(self.max.unwrap_or(f32::MAX));
        let clamp = move |value: f32| value.max(PANE_SASH).min(limit);
        let width = clamp(state.read(cx).chosen.unwrap_or(self.width));
        let dragging = state.read(cx).drag.is_some();
        let start = state.clone();
        let handle = ResizeHandle::new(name.clone(), Axis::Horizontal)
            .debug_selector(move || name.to_string())
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(PANE_SASH))
            .when(self.left, |d| d.left_0())
            .when(!self.left, |d| d.right_0().stroke_at(PANE_SASH - 1.))
            .resizing(dragging)
            .on_drag_start(move |event, _, cx| {
                cx.stop_propagation();
                start.update(cx, |state, cx| {
                    if event.click_count >= 2 {
                        *state = Width::default();
                    } else {
                        state.drag = Some((event.position.x, width));
                    }
                    cx.notify();
                });
            });
        self.content
            .relative()
            .w(px(width))
            .child(handle)
            .when(dragging, |d| {
                let sign = if self.left { -1. } else { 1. };
                d.child(
                    canvas(
                        |_, _, _| {},
                        move |_, _, window, _| {
                            let moves = state.clone();
                            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture {
                                    moves.update(cx, |s, cx| {
                                        if let Some((x, original)) = s.drag {
                                            if e.pressed_button == Some(MouseButton::Left) {
                                                s.chosen = Some(clamp(
                                                    original + sign * f32::from(e.position.x - x),
                                                ));
                                            } else {
                                                s.drag = None;
                                            }
                                            cx.notify();
                                        }
                                    });
                                }
                            });
                            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture && e.button == MouseButton::Left
                                {
                                    state.update(cx, |s, cx| {
                                        s.drag = None;
                                        cx.notify();
                                    });
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_0(),
                )
            })
    }
}

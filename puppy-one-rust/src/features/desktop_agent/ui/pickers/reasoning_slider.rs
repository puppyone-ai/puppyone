//! Discrete reasoning-effort slider footer for [`super::session_menu::SessionMenu`]
//! following `ade-empty-chat-picker/v2.2.html`:
//! - One continuous 6px rail, themed accent fill up to the knob (unfilled when
//!   positioned on `none`), upright 10×20 white block knob, and short tick marks
//!   under each stop (2..=6 stops depending on the chosen model).
//! - Click anywhere on the track, drag smoothly with live readout and snap on
//!   release, hover to preview a stop name without committing, or step with
//!   `ArrowLeft`/`ArrowRight`/`ArrowUp`/`ArrowDown`/`Home`/`End`.
//! - Shows a compact `↺` reset button in the header whenever the selected stop
//!   differs from the model's default effort.
use super::super::elements::effort_label;
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, tooltip};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

/// Horizontal inset from track edge to the center of the first/last stop
/// (`KNOB_WIDTH / 2`).
pub(super) const TRACK_PAD: f32 = 5.0;
const KNOB_WIDTH: f32 = 10.0;
const KNOB_HEIGHT: f32 = 20.0;
const RAIL_HEIGHT: f32 = 6.0;
const RAIL_TOP: f32 = 8.0;
const TICK_TOP: f32 = 25.0;
const TRACK_HEIGHT: f32 = 30.0;

pub(super) type ChooseEffort = Rc<dyn Fn(String, &mut Window, &mut App)>;

#[inline]
pub(super) fn stop_fraction(idx: usize, count: usize) -> f32 {
    if count > 1 {
        (idx.min(count - 1) as f32) / ((count - 1) as f32)
    } else {
        0.0
    }
}

#[inline]
pub(super) fn pointer_fraction(left: f32, width: f32, pointer_x: f32) -> f32 {
    let span = (width - KNOB_WIDTH).max(1.0);
    ((pointer_x - left - TRACK_PAD) / span).clamp(0.0, 1.0)
}

#[inline]
pub(super) fn nearest_stop(frac: f32, count: usize) -> usize {
    if count > 1 {
        (frac.clamp(0.0, 1.0) * (count - 1) as f32).round() as usize
    } else {
        0
    }
}

#[inline]
pub(super) fn fill_is_off(efforts: &[String], active_idx: usize, frac: f32) -> bool {
    efforts.get(active_idx).is_some_and(|k| k == "none")
        && frac < 0.5 / (efforts.len().saturating_sub(1).max(1) as f32)
}

struct SliderState {
    bounds: Bounds<Pixels>,
    dragging: bool,
    drag_frac: f32,
    drag_idx: usize,
    hover_idx: Option<usize>,
    focus: FocusHandle,
}

impl SliderState {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            bounds: Bounds::default(),
            dragging: false,
            drag_frac: 0.0,
            drag_idx: 0,
            hover_idx: None,
            focus: cx.focus_handle().tab_stop(true),
        }
    }
}

/// Footer band beneath the model list showing the selected model's Reasoning
/// effort slider (or an empty note when the model has no reasoning setting).
#[derive(IntoElement)]
pub(super) struct ReasoningFooter {
    pub prefix: &'static str,
    pub model_label: String,
    pub efforts: Vec<String>,
    pub current: Option<String>,
    pub default_effort: Option<String>,
    pub fallback_track_width: f32,
    pub disabled: bool,
    pub on_select: ChooseEffort,
}

impl RenderOnce for ReasoningFooter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = cx.palette();
        let prefix = self.prefix;
        let footer_selector = format!("{prefix}-reasoning-footer");

        if self.efforts.is_empty() {
            let note = tf(
                "puppytwo.picker.noReasoning",
                &[("model", Arg::Text(self.model_label))],
            );
            return v_flex()
                .id(SharedString::from(footer_selector.clone()))
                .debug_selector(move || footer_selector.clone())
                .w_full()
                .flex_shrink_0()
                .border_t_1()
                .border_color(pal.divider)
                .pt(px(12.))
                .px(px(16.))
                .pb(px(16.))
                .child(
                    h_flex()
                        .h(px(20.))
                        .items_center()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(pal.subtle)
                                .child(t("puppytwo.picker.reasoning")),
                        ),
                )
                .child(
                    div()
                        .pt(px(4.))
                        .pb(px(2.))
                        .text_size(px(13.))
                        .text_color(pal.subtle)
                        .child(note),
                )
                .into_any_element();
        }

        let state_id = SharedString::from(format!("{prefix}-reasoning-slider-state"));
        let state = window.use_keyed_state(state_id, cx, |_, cx| SliderState::new(cx));
        let count = self.efforts.len();
        let current_idx = self
            .current
            .as_deref()
            .and_then(|val| self.efforts.iter().position(|e| e == val))
            .or_else(|| {
                self.default_effort
                    .as_deref()
                    .and_then(|def| self.efforts.iter().position(|e| e == def))
            })
            .unwrap_or(0);
        let current_key = self.efforts[current_idx].clone();

        let (dragging, drag_frac, drag_idx, hover_idx, measured_w, focus) = {
            let s = state.read(cx);
            (
                s.dragging,
                s.drag_frac,
                s.drag_idx.min(count - 1),
                s.hover_idx.filter(|&i| i < count),
                f32::from(s.bounds.size.width),
                s.focus.clone(),
            )
        };

        let track_w = if measured_w > KNOB_WIDTH {
            measured_w
        } else {
            self.fallback_track_width.max(60.0)
        };
        let active_idx = if dragging { drag_idx } else { current_idx };
        let knob_frac = if dragging {
            drag_frac
        } else {
            stop_fraction(current_idx, count)
        };
        let is_off = fill_is_off(&self.efforts, active_idx, knob_frac);
        let knob_center = TRACK_PAD + knob_frac * (track_w - KNOB_WIDTH);
        let fill_w = if is_off { 0.0 } else { knob_center };

        let previewing = !dragging && hover_idx.is_some_and(|h| h != current_idx);
        let display_idx = if dragging {
            drag_idx
        } else {
            hover_idx.unwrap_or(current_idx)
        };
        let display_name = effort_label(&self.efforts[display_idx]);

        let reset_target = (!self.disabled)
            .then(|| self.default_effort.as_ref())
            .flatten()
            .filter(|def| *def != &current_key && self.efforts.iter().any(|e| e == *def))
            .cloned();

        let focused = focus.is_focused(window);
        let parent_view_id = window.current_view();

        let mut header = h_flex()
            .h(px(20.))
            .mb(px(10.))
            .items_center()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(pal.subtle)
                    .child(t("puppytwo.picker.reasoning")),
            )
            .child(div().flex_1())
            .child({
                let value_selector = format!("{prefix}-reasoning-value");
                div()
                    .debug_selector(move || value_selector.clone())
                    .text_size(px(13.))
                    .text_color(if previewing { pal.muted } else { pal.text })
                    .child(display_name)
            });

        if let Some(def_key) = reset_target {
            let def_label = effort_label(&def_key);
            let reset_tip = tf(
                "puppytwo.picker.resetReasoning",
                &[("effort", Arg::Text(def_label))],
            );
            let reset_selector = format!("{prefix}-reasoning-reset");
            let on_select = self.on_select.clone();
            let hover_bg = pal.hover;
            header = header.child(
                gpui_kit::base::Button::new(SharedString::from(reset_selector.clone()))
                    .debug_selector(move || reset_selector.clone())
                    .accessibility_label(reset_tip.clone())
                    .size(px(20.))
                    .ml(px(6.))
                    .mr(px(-4.))
                    .rounded(px(5.))
                    .flex_shrink_0()
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg))
                    .tooltip(tooltip(reset_tip))
                    .on_click(move |_, window, cx| {
                        on_select(def_key.clone(), window, cx);
                    })
                    .child(
                        Icon::new("rotate-ccw")
                            .with_size(px(13.))
                            .stroke(1.6)
                            .color(pal.muted),
                    ),
            );
        }

        let rail_bg = theme::alpha(pal.text, 0.13);
        let tick_bg = theme::alpha(pal.text, 0.30);
        let knob_shadow = if focused {
            vec![
                BoxShadow {
                    color: theme::alpha(pal.accent, 0.60).into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: false,
                },
                BoxShadow {
                    color: hsla(0., 0., 0., 0.30),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(3.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ]
        } else {
            vec![
                BoxShadow {
                    color: hsla(0., 0., 0., 0.28),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.5),
                    inset: false,
                },
                BoxShadow {
                    color: hsla(0., 0., 0., 0.30),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(3.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ]
        };

        let track_selector = format!("{prefix}-reasoning-track");
        let disabled = self.disabled;

        // Prepaint bounds capture + window-level pointer move/up listeners so
        // dragging past the track ends follows smoothly and snaps on release.
        let state_bounds = state.clone();
        let state_events = state.clone();
        let efforts_events = self.efforts.clone();
        let on_select_up = self.on_select.clone();
        let tracker = canvas(
            move |bounds, _, cx| {
                let changed = state_bounds.read(cx).bounds != bounds;
                if changed {
                    state_bounds.update(cx, |s, _| {
                        s.bounds = bounds;
                    });
                }
            },
            move |_, _, window, _| {
                if disabled {
                    return;
                }
                let state_move = state_events.clone();
                let count_move = efforts_events.len();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let mut notify = false;
                    state_move.update(cx, |s, _| {
                        let w = f32::from(s.bounds.size.width);
                        if w <= KNOB_WIDTH {
                            return;
                        }
                        if s.dragging {
                            let k = pointer_fraction(
                                f32::from(s.bounds.origin.x),
                                w,
                                f32::from(e.position.x),
                            );
                            let idx = nearest_stop(k, count_move);
                            if (s.drag_frac - k).abs() > 1e-4 || s.drag_idx != idx {
                                s.drag_frac = k;
                                s.drag_idx = idx;
                                notify = true;
                            }
                        } else if s.bounds.contains(&e.position) {
                            let k = pointer_fraction(
                                f32::from(s.bounds.origin.x),
                                w,
                                f32::from(e.position.x),
                            );
                            let idx = Some(nearest_stop(k, count_move));
                            if s.hover_idx != idx {
                                s.hover_idx = idx;
                                notify = true;
                            }
                        } else if s.hover_idx.is_some() {
                            s.hover_idx = None;
                            notify = true;
                        }
                    });
                    if notify {
                        cx.notify(parent_view_id);
                    }
                });

                let state_up = state_events.clone();
                let efforts_up = efforts_events.clone();
                let on_select_up = on_select_up.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                        return;
                    }
                    let committed = state_up.update(cx, |s, _| {
                        if !s.dragging {
                            return None;
                        }
                        let w = f32::from(s.bounds.size.width);
                        if w > KNOB_WIDTH {
                            let k = pointer_fraction(
                                f32::from(s.bounds.origin.x),
                                w,
                                f32::from(e.position.x),
                            );
                            s.drag_frac = k;
                            s.drag_idx = nearest_stop(k, efforts_up.len());
                        }
                        s.dragging = false;
                        s.hover_idx = None;
                        efforts_up.get(s.drag_idx).cloned()
                    });
                    if let Some(value) = committed {
                        on_select_up(value, window, cx);
                        cx.notify(parent_view_id);
                    }
                });
            },
        )
        .absolute()
        .inset_0();

        let state_down = state.clone();
        let count_down = count;
        let focus_down = focus.clone();
        let on_select_key = self.on_select.clone();
        let efforts_key = self.efforts.clone();

        let mut track = div()
            .id(SharedString::from(track_selector.clone()))
            .debug_selector(move || track_selector.clone())
            .track_focus(&focus)
            .relative()
            .w_full()
            .h(px(TRACK_HEIGHT))
            .when(disabled, |d| d.opacity(0.45))
            .when(!disabled, |d| {
                d.cursor(theme::clickable_cursor())
                    .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                        cx.stop_propagation();
                        window.focus(&focus_down, cx);
                        state_down.update(cx, |s, _| {
                            let w = f32::from(s.bounds.size.width);
                            let k = if w > KNOB_WIDTH {
                                pointer_fraction(
                                    f32::from(s.bounds.origin.x),
                                    w,
                                    f32::from(e.position.x),
                                )
                            } else {
                                stop_fraction(current_idx, count_down)
                            };
                            s.dragging = true;
                            s.drag_frac = k;
                            s.drag_idx = nearest_stop(k, count_down);
                            s.hover_idx = None;
                        });
                        cx.notify(parent_view_id);
                    })
                    .on_key_down(move |e: &KeyDownEvent, window, cx| {
                        let next_idx = match e.keystroke.key.as_str() {
                            "right" | "up" => Some((current_idx + 1).min(efforts_key.len() - 1)),
                            "left" | "down" => Some(current_idx.saturating_sub(1)),
                            "home" => Some(0),
                            "end" => Some(efforts_key.len().saturating_sub(1)),
                            _ => None,
                        };
                        if let Some(idx) = next_idx {
                            cx.stop_propagation();
                            if let Some(val) = efforts_key.get(idx) {
                                on_select_key(val.clone(), window, cx);
                                cx.notify(parent_view_id);
                            }
                        }
                    })
            })
            // Base rail
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(RAIL_TOP))
                    .h(px(RAIL_HEIGHT))
                    .rounded(px(3.))
                    .bg(rail_bg),
            )
            // Accent fill up to knob center (0 when `none`)
            .when(fill_w > 0.5, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(RAIL_TOP))
                        .h(px(RAIL_HEIGHT))
                        .w(px(fill_w))
                        .rounded(px(3.))
                        .bg(pal.accent),
                )
            });

        // Short vertical stop ticks below the rail
        for j in 0..count {
            let q = stop_fraction(j, count);
            let tick_x = TRACK_PAD + q * (track_w - KNOB_WIDTH);
            let tick_selector = format!("{prefix}-effort-{j}");
            track = track.child(
                div()
                    .debug_selector(move || tick_selector.clone())
                    .absolute()
                    .top(px(TICK_TOP))
                    .left(px(tick_x - 0.75))
                    .w(px(1.5))
                    .h(px(4.))
                    .rounded(px(1.))
                    .bg(tick_bg),
            );
        }

        // Upright white block knob
        track = track
            .child(
                div()
                    .absolute()
                    .top(px(1.))
                    .left(px(knob_center - TRACK_PAD))
                    .w(px(KNOB_WIDTH))
                    .h(px(KNOB_HEIGHT))
                    .rounded(px(3.))
                    .bg(rgb(0xFFFFFF))
                    .shadow(knob_shadow),
            )
            .child(tracker);

        v_flex()
            .id(SharedString::from(footer_selector.clone()))
            .debug_selector(move || footer_selector.clone())
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(pal.divider)
            .pt(px(12.))
            .px(px(16.))
            .pb(px(16.))
            .child(header)
            .child(track)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn slider_math_maps_stops_gaps_and_clamped_ends() {
        // 5 Claude stops: 0.0, 0.25, 0.5, 0.75, 1.0
        for j in 0..5 {
            let q = stop_fraction(j, 5);
            assert_eq!(nearest_stop(q, 5), j);
        }
        // Gap 40% between stop 2 (0.5) and stop 3 (0.75) -> snaps to 2; 60% -> snaps to 3
        assert_eq!(nearest_stop(0.5 + 0.25 * 0.4, 5), 2);
        assert_eq!(nearest_stop(0.5 + 0.25 * 0.6, 5), 3);

        // Pointer past left / right ends clamps cleanly to 0.0 and 1.0
        assert_eq!(pointer_fraction(100.0, 276.0, 40.0), 0.0);
        assert_eq!(pointer_fraction(100.0, 276.0, 500.0), 1.0);
        // Exact center of track (100 + 138 = 238) -> 0.5
        assert!((pointer_fraction(100.0, 276.0, 238.0) - 0.5).abs() < 1e-4);

        // `none` at stop 0 suppresses accent fill; stop 1 (`minimal`) shows fill
        let codex: Vec<String> = ["none", "minimal", "low", "medium", "high", "xhigh"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert!(fill_is_off(&codex, 0, 0.0));
        assert!(!fill_is_off(&codex, 1, stop_fraction(1, 6)));
    }
}

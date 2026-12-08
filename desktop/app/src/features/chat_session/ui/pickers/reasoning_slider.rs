//! The reasoning bar at the foot of [`super::session_menu::SessionMenu`]
//! (`ade-empty-chat-picker/v2.8.html`): a quiet 6px line cut into one segment
//! per stop of the chosen model, accent up to the chosen stop.
//! - Each segment is a 20px-tall target; clicking it chooses that stop. There
//!   is nothing to drag.
//! - The chosen stop's name sits above its segment (flush left over the
//!   first, flush right over the last). Hovering a segment moves the name over
//!   it in grey, and shades only that segment.
//! - A leading `none` fills nothing. Arrow keys, Home and End step the stops.
//! - No caption and no reset; a model without efforts has no bar at all.
use super::super::elements::effort_label;
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use std::rc::Rc;

const LINE_TOP: f32 = 7.;
const LINE_HEIGHT: f32 = 6.;
const SEGMENT_HEIGHT: f32 = 20.;
const SEGMENT_GAP: f32 = 2.;
const LABEL_HEIGHT: f32 = 16.;

pub(super) type ChooseEffort = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Whether segment `j` is filled while `chosen` is the stop: every segment up
/// to the chosen one, except that choosing a leading `none` fills nothing.
pub(super) fn segment_lit(efforts: &[String], chosen: usize, j: usize) -> bool {
    j <= chosen && efforts.get(chosen).is_some_and(|k| k != "none")
}

/// Where a stop's name sits over its segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LabelAlign {
    Start,
    Center,
    End,
}

pub(super) fn label_align(j: usize, count: usize) -> LabelAlign {
    if j == 0 {
        LabelAlign::Start
    } else if j + 1 >= count {
        LabelAlign::End
    } else {
        LabelAlign::Center
    }
}

struct BarState {
    hover: Option<usize>,
    focus: FocusHandle,
}

/// The foot of the model column: the chosen model's reasoning bar.
#[derive(IntoElement)]
pub(super) struct ReasoningFooter {
    pub prefix: &'static str,
    pub efforts: Vec<String>,
    pub current: Option<String>,
    pub default_effort: Option<String>,
    pub disabled: bool,
    pub on_select: ChooseEffort,
}

impl RenderOnce for ReasoningFooter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = cx.palette();
        let prefix = self.prefix;
        let count = self.efforts.len();
        if count == 0 {
            return div().into_any_element();
        }
        let state = window.use_keyed_state(
            SharedString::from(format!("{prefix}-reasoning-bar")),
            cx,
            |_, cx| BarState {
                hover: None,
                focus: cx.focus_handle().tab_stop(true),
            },
        );
        let chosen = self
            .current
            .as_deref()
            .or(self.default_effort.as_deref())
            .and_then(|value| self.efforts.iter().position(|e| e == value))
            .unwrap_or(0);
        let (hover, focus) = {
            let s = state.read(cx);
            (s.hover.filter(|&j| j < count), s.focus.clone())
        };
        let focused = focus.is_focused(window);
        let parent = window.current_view();
        let disabled = self.disabled;

        // The name over its segment: the chosen stop's in text ink, or the
        // hovered one's in grey.
        let named = hover.unwrap_or(chosen);
        let grey = named != chosen || self.efforts[named] == "none";
        let label_selector = format!("{prefix}-reasoning-value");
        let label = h_flex()
            .h(px(LABEL_HEIGHT))
            .gap(px(SEGMENT_GAP))
            .children((0..count).map(|j| {
                let cell = h_flex().flex_1().min_w_0().h_full().items_center();
                if j != named {
                    return cell;
                }
                let cell = match label_align(j, count) {
                    LabelAlign::Start => cell.justify_start(),
                    LabelAlign::Center => cell.justify_center(),
                    LabelAlign::End => cell.justify_end(),
                };
                let selector = label_selector.clone();
                cell.child(
                    div()
                        .debug_selector(move || selector.clone())
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_size(px(theme::ty().ui.meta))
                        .line_height(px(LABEL_HEIGHT))
                        .text_color(if grey {
                            pal.subtle
                        } else {
                            theme::alpha(pal.text, 0.8)
                        })
                        .child(effort_label(&self.efforts[named])),
                )
            }));

        let rest = theme::alpha(pal.text, 0.12);
        let rest_hover = theme::alpha(pal.text, 0.24);
        let lit_hover = theme::mix(pal.accent, pal.accent_text, 0.6);
        let segments = (0..count).map(|j| {
            let lit = segment_lit(&self.efforts, chosen, j);
            let hovered = hover == Some(j);
            let ink = match (lit, hovered) {
                (true, false) => pal.accent,
                (true, true) => lit_hover,
                (false, false) => rest,
                (false, true) => rest_hover,
            };
            let (left_radius, right_radius) = (j == 0, j + 1 == count);
            let selector = format!("{prefix}-effort-{j}");
            let value = self.efforts[j].clone();
            let on_select = self.on_select.clone();
            let state_hover = state.clone();
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector.clone())
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(SEGMENT_HEIGHT))
                .when(!disabled, |d| {
                    d.cursor(theme::clickable_cursor())
                        // hover-state: moves the stop name over the hovered segment.
                        .on_hover(move |inside, _, cx| {
                            let next = if *inside { Some(j) } else { None };
                            let changed = state_hover.update(cx, |s, _| {
                                // Leaving one segment for the next must not
                                // blank the name in between.
                                if !*inside && s.hover != Some(j) {
                                    return false;
                                }
                                let changed = s.hover != next;
                                s.hover = next;
                                changed
                            });
                            if changed {
                                cx.notify(parent);
                            }
                        })
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_select(value.clone(), window, cx);
                            cx.notify(parent);
                        })
                })
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(LINE_TOP))
                        .h(px(LINE_HEIGHT))
                        .bg(ink)
                        .when(left_radius, |d| d.rounded_l(px(2.)))
                        .when(right_radius, |d| d.rounded_r(px(2.))),
                )
        });

        let on_key = self.on_select.clone();
        let efforts_key = self.efforts.clone();
        let bar = h_flex()
            .id(SharedString::from(format!("{prefix}-reasoning-track")))
            .debug_selector(move || format!("{prefix}-reasoning-track"))
            .track_focus(&focus)
            .w_full()
            .gap(px(SEGMENT_GAP))
            .when(disabled, |d| d.opacity(0.45))
            .when(focused, |d| {
                d.rounded(px(3.)).shadow(vec![BoxShadow {
                    color: theme::alpha(pal.accent, 0.45).into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: false,
                }])
            })
            .when(!disabled, |d| {
                d.on_key_down(move |e: &KeyDownEvent, window, cx| {
                    let next = match e.keystroke.key.as_str() {
                        "right" | "up" => Some((chosen + 1).min(count - 1)),
                        "left" | "down" => Some(chosen.saturating_sub(1)),
                        "home" => Some(0),
                        "end" => Some(count - 1),
                        _ => None,
                    };
                    if let Some(j) = next {
                        cx.stop_propagation();
                        on_key(efforts_key[j].clone(), window, cx);
                        cx.notify(parent);
                    }
                })
            })
            .children(segments);

        let footer_selector = format!("{prefix}-reasoning-footer");
        v_flex()
            .id(SharedString::from(footer_selector.clone()))
            .debug_selector(move || footer_selector.clone())
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(pal.divider)
            .pt(px(10.))
            .px(px(16.))
            .pb(px(12.))
            .child(label)
            .child(bar)
            .into_any_element()
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    fn stops(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|k| (*k).to_owned()).collect()
    }

    #[test]
    fn the_bar_fills_up_to_the_chosen_stop_and_none_fills_nothing() {
        let claude = stops(&["low", "medium", "high", "xhigh", "max"]);
        let lit: Vec<bool> = (0..5).map(|j| segment_lit(&claude, 2, j)).collect();
        assert_eq!(lit, [true, true, true, false, false]);
        assert!(
            segment_lit(&claude, 0, 0),
            "the lowest stop still fills its segment"
        );

        let codex = stops(&["none", "minimal", "low", "medium", "high", "xhigh"]);
        assert!((0..6).all(|j| !segment_lit(&codex, 0, j)));
        assert!(
            segment_lit(&codex, 1, 0) && segment_lit(&codex, 1, 1) && !segment_lit(&codex, 1, 2)
        );
    }

    #[test]
    fn a_stops_name_sits_flush_at_the_ends_and_centred_between() {
        assert_eq!(label_align(0, 5), LabelAlign::Start);
        assert_eq!(label_align(2, 5), LabelAlign::Center);
        assert_eq!(label_align(4, 5), LabelAlign::End);
        assert_eq!(label_align(0, 2), LabelAlign::Start);
        assert_eq!(label_align(1, 2), LabelAlign::End);
    }
}

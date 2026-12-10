//! The rail: one canvas of ticks in the reading gutter
//! (`.cm-md-heading-outline-rail`, `-tick`, `-tick::before`). The whole rail
//! is the ticks' target: the pointer previews the nearest tick and a press
//! jumps to it; the focused rail moves a keyboard cursor between ticks.
use super::{
    CloseOutline, FirstHeading, HeadingOutlineAddon, KEY_CONTEXT, LastHeading, NextHeading,
    OpenHeading, PreviousHeading, addon, jump, move_cursor, schedule_close,
};
use crate::{
    file_bench::{
        engines::view::{EditorView, layout::DocLayout},
        viewers::markdown::core::interaction::outline::{
            Outline,
            rail::{
                self as metrics, RAIL_WIDTH, Rail, Step, TICK_BAR_HEIGHT, TICK_BAR_LEFT,
                TICK_BAR_WIDTH, TICK_TARGET, tick_at, tick_top,
            },
        },
    },
    localization,
    theme::{self, Theme},
};
use gpui::{prelude::*, *};

/// Tick bar colours (`color-mix(in srgb, … N%, transparent)`).
const REST_ALPHA: f32 = 0.24;
const HOVER_ALPHA: f32 = 0.38;
const ACTIVE_ALPHA: f32 = 0.50;
/// `:focus-visible { outline: 1px solid text 34%; outline-offset: 1px }`.
const FOCUS_ALPHA: f32 = 0.34;
const TICK_RADIUS: f32 = 3.;

/// The rail in the editor box, and the editor box in the window.
#[derive(Clone, Copy, Debug)]
pub(super) struct Geometry {
    pub rail: Rail,
    pub viewport_height: f32,
    /// The editor box's window origin (pointer events are in window space).
    pub origin: Point<Pixels>,
    pub headings: usize,
}

impl Geometry {
    /// `None` before the reading column has been laid out.
    pub fn of(layout: &DocLayout, headings: usize) -> Option<Self> {
        let column = layout.blocks.first()?.bounds.left();
        let gutter = f32::from(column - layout.bounds.left());
        let viewport_height = f32::from(layout.bounds.size.height);
        Some(Self {
            rail: metrics::rail(gutter, viewport_height, headings),
            viewport_height,
            origin: layout.bounds.origin,
            headings,
        })
    }

    /// The tick nearest a window-space pointer.
    fn tick_at(&self, position: Point<Pixels>) -> usize {
        let y = f32::from(position.y - self.origin.y) - self.rail.top;
        tick_at(y, self.headings, self.rail.height)
    }
}

pub(super) struct RailInput<'a> {
    pub headings: &'a Outline,
    pub geometry: Geometry,
    pub active: Option<usize>,
    pub hovered: Option<usize>,
    pub cursor: Option<usize>,
    pub focus: &'a FocusHandle,
    pub focus_visible: bool,
    pub dark: bool,
}

pub(super) fn render(input: RailInput<'_>, cx: &mut Context<EditorView>) -> AnyElement {
    let RailInput {
        headings: outline_of,
        geometry,
        active,
        hovered,
        cursor,
        focus,
        focus_visible,
        dark,
    } = input;
    let t = Theme::new(dark);
    let rail = geometry.rail;
    let count = outline_of.headings.len();
    let lit = cursor.or(hovered);
    let ring = cursor.filter(|_| focus_visible);
    let ticks = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            for index in 0..count {
                let alpha = if Some(index) == active {
                    ACTIVE_ALPHA
                } else if Some(index) == lit {
                    HOVER_ALPHA
                } else {
                    0.
                };
                let color = if alpha > 0. {
                    theme::alpha(t.text, alpha)
                } else {
                    theme::alpha(t.muted, REST_ALPHA)
                };
                let center = bounds.top() + px(tick_top(index, count, rail.height));
                let bar = Bounds::new(
                    point(
                        bounds.left() + px(TICK_BAR_LEFT),
                        center - px(TICK_BAR_HEIGHT / 2.),
                    ),
                    size(px(TICK_BAR_WIDTH), px(TICK_BAR_HEIGHT)),
                );
                window.paint_quad(fill(bar, color).corner_radii(px(TICK_BAR_HEIGHT / 2.)));
                if ring == Some(index) {
                    let target = Bounds::new(
                        point(bounds.left() - px(1.), center - px(TICK_TARGET / 2. + 1.)),
                        size(px(TICK_TARGET + 2.), px(TICK_TARGET + 2.)),
                    );
                    window.paint_quad(
                        outline(
                            target,
                            theme::alpha(t.text, FOCUS_ALPHA),
                            BorderStyle::default(),
                        )
                        .corner_radii(px(TICK_RADIUS + 1.)),
                    );
                }
            }
        },
    )
    .size_full();

    let label = lit
        .or(active)
        .and_then(|i| outline_of.headings.get(i))
        .map(|h| h.title.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| t_untitled());
    let at = move |event_position: Point<Pixels>| geometry.tick_at(event_position);
    div()
        .id("md-heading-outline-rail")
        .debug_selector(|| "md-heading-outline-rail".into())
        .role(Role::Navigation)
        .aria_label(SharedString::from(localization::t("editor.outline.label")))
        .aria_description(SharedString::from(label.to_owned()))
        .aria_expanded(hovered.is_some() || cursor.is_some())
        .absolute()
        .left(px(rail.left))
        .top(px(rail.top))
        .w(px(RAIL_WIDTH))
        .h(px(rail.height))
        .track_focus(focus)
        .key_context(KEY_CONTEXT)
        // The rail takes the pointer from the text beneath, not the wheel.
        .block_mouse_except_scroll()
        .cursor(theme::navigation_cursor())
        .child(ticks)
        .on_action(cx.listener(|view, _: &NextHeading, _, cx| move_cursor(view, Step::Next, cx)))
        .on_action(
            cx.listener(|view, _: &PreviousHeading, _, cx| move_cursor(view, Step::Previous, cx)),
        )
        .on_action(cx.listener(|view, _: &FirstHeading, _, cx| move_cursor(view, Step::First, cx)))
        .on_action(cx.listener(|view, _: &LastHeading, _, cx| move_cursor(view, Step::Last, cx)))
        .on_action(cx.listener(|view, _: &OpenHeading, window, cx| {
            let target = view
                .plugin::<HeadingOutlineAddon>()
                .and_then(|a| a.cursor.or(a.previewed));
            if let Some(index) = target {
                jump(view, index, window, cx);
            }
        }))
        .on_action(cx.listener(|view, _: &CloseOutline, _, cx| {
            if let Some(addon) = addon(view)
                && addon.previewed.is_some()
            {
                addon.close_now();
                cx.notify();
            } else {
                cx.propagate();
            }
        }))
        .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
            let index = at(event.position);
            if let Some(addon) = addon(view)
                && (addon.hovered != Some(index) || addon.previewed != Some(index))
            {
                addon.hovered = Some(index);
                addon.preview(index);
                cx.notify();
            }
        }))
        // hover-state: leaving the rail starts the list's 140ms close grace.
        .on_hover(cx.listener(|view, hovered: &bool, window, cx| {
            if !*hovered {
                if let Some(addon) = addon(view) {
                    addon.hovered = None;
                }
                schedule_close(view, window, cx);
                cx.notify();
            }
        }))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            cx.stop_propagation();
            let index = match event.mouse_position() {
                Some(position) => at(position),
                // A keyboard click (`space`/`enter` on the focused rail).
                None => match view.plugin::<HeadingOutlineAddon>().and_then(|a| a.cursor) {
                    Some(index) => index,
                    None => return,
                },
            };
            jump(view, index, window, cx);
        }))
        .into_any_element()
}

/// An empty heading's name in the outline.
pub(super) fn t_untitled() -> &'static str {
    localization::t("editor.outline.untitled")
}

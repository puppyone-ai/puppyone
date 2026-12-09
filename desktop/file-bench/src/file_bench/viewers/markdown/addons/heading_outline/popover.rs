//! The heading list (`.cm-md-heading-outline-popover`, `-item`): centred
//! against the editor beside the rail, one row per heading indented by
//! level, the current heading marked, the previewed one lit. Only the rows
//! in view are built.
use super::{addon, jump, rail::Geometry, rail::t_untitled, schedule_close};
use crate::{
    file_bench::{
        engines::view::EditorView,
        viewers::markdown::core::interaction::outline::{
            Outline,
            rail::{
                ITEM_GAP, ITEM_HEIGHT, POPOVER_PADDING, POPOVER_RAIL_GAP, item_indent,
                popover_height, popover_width,
            },
        },
    },
    localization,
    theme::{self, Theme},
    ui::components::SurfaceFrame,
};
use gpui::{prelude::*, *};
use std::rc::Rc;

/// `.cm-md-heading-outline-popover { border-radius: 9px }`.
const RADIUS: f32 = 9.;
/// `border: 1px solid color-mix(border-subtle 72%)`.
const STROKE_ALPHA: f32 = 0.72;
/// `.cm-md-heading-outline-item { border-radius: 6px; padding-inline-end }`.
const ITEM_RADIUS: f32 = 6.;
const ITEM_END_PADDING: f32 = 8.;
/// Hovered / previewed and current item fills (`text 4%`, `text 5%`) and
/// the previewed ink (`color-mix(text 86%, muted)`).
const PREVIEW_FILL: f32 = 0.04;
const CURRENT_FILL: f32 = 0.05;
const PREVIEW_INK: f32 = 0.86;

pub(super) struct PopoverInput<'a> {
    pub outline: Rc<Outline>,
    pub geometry: Geometry,
    pub active: Option<usize>,
    pub marked: Option<usize>,
    pub window_width: f32,
    pub list: &'a UniformListScrollHandle,
    pub dark: bool,
}

pub(super) fn render(input: PopoverInput<'_>, cx: &mut Context<EditorView>) -> AnyElement {
    let PopoverInput {
        outline,
        geometry,
        active,
        marked,
        window_width,
        list,
        dark,
    } = input;
    let t = Theme::new(dark);
    let count = outline.headings.len();
    let height = popover_height(count, geometry.rail.popover_max_height);
    let top = (geometry.viewport_height - height) / 2.;
    let entity = cx.entity().downgrade();
    let rows_entity = entity.clone();
    let rows = uniform_list("md-heading-outline-list", count, move |range, _, _| {
        range
            .map(|index| {
                let heading = &outline.headings[index];
                let current = Some(index) == active;
                let previewed = Some(index) == marked;
                let title: SharedString = if heading.title.is_empty() {
                    t_untitled().into()
                } else {
                    heading.title.clone().into()
                };
                let hover_ink = theme::mix(t.text, t.muted, PREVIEW_INK);
                let (fill, ink) = if current {
                    (theme::alpha(t.text, CURRENT_FILL), t.text)
                } else if previewed {
                    (theme::alpha(t.text, PREVIEW_FILL), hover_ink)
                } else {
                    (theme::alpha(t.text, 0.), t.muted)
                };
                let entity = rows_entity.clone();
                div().h(px(ITEM_HEIGHT + ITEM_GAP)).pb(px(ITEM_GAP)).child(
                    div()
                        .id(("md-heading-outline-item", index))
                        .debug_selector(move || format!("md-heading-outline-item:{index}"))
                        .role(Role::Button)
                        .aria_label(title.clone())
                        .aria_level(usize::from(heading.level))
                        .aria_selected(current)
                        .h(px(ITEM_HEIGHT))
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .pl(px(item_indent(heading.level)))
                        .pr(px(ITEM_END_PADDING))
                        .rounded(px(ITEM_RADIUS))
                        .bg(fill)
                        .text_color(ink)
                        .text_size(px(theme::ty().ui.caption))
                        .when(current, |d| d.font_weight(FontWeight::MEDIUM))
                        .when(!current, |d| {
                            d.hover(move |s| {
                                s.bg(theme::alpha(t.text, PREVIEW_FILL))
                                    .text_color(hover_ink)
                            })
                        })
                        .cursor(theme::navigation_cursor())
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(title)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            let _ = entity.update(cx, |view, cx| jump(view, index, window, cx));
                        }),
                )
            })
            .collect::<Vec<_>>()
    })
    .track_scroll(list)
    .size_full();

    SurfaceFrame::menu("md-heading-outline-popover")
        .palette(t)
        .radius(RADIUS)
        .stroke(theme::alpha(t.border_subtle, STROKE_ALPHA))
        .debug_selector(|| "md-heading-outline-popover".into())
        // Presses inside never reach the text beneath.
        .absorb_mouse_down()
        // hover-state: the pointer inside holds the list open past the
        // rail's 140ms close grace (`pointerenter` → `cancelScheduledClose`).
        .on_hover(move |hovered, window, cx| {
            let _ = entity.update(cx, |view, cx| {
                if let Some(addon) = addon(view) {
                    addon.popover_hovered = hovered;
                    if hovered {
                        addon.close = None;
                    }
                }
                if !hovered {
                    schedule_close(view, window, cx);
                }
            });
        })
        .absolute()
        .left(px(geometry.rail.left + POPOVER_RAIL_GAP))
        .top(px(top))
        .w(px(popover_width(window_width)))
        .h(px(height))
        .p(px(POPOVER_PADDING))
        .child(
            div()
                .id("md-heading-outline-headings")
                .role(Role::Group)
                .aria_label(SharedString::from(localization::t(
                    "editor.outline.headings",
                )))
                .size_full()
                .child(rows),
        )
        .into_any_element()
}

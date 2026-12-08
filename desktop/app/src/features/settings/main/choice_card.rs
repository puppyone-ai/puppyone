//! `.desktop-theme-choice`: a setting chosen by a small picture over its
//! icon and name, as Appearance's colour modes and Experimental's views.
use crate::{
    theme::{self, Theme},
    ui::components::Icon,
};
use gpui::{prelude::*, *};
use gpui_kit::{base::h_flex, component::Sizable as _};

/// The picture's frame: `height` tall, the card's inset well.
pub(super) fn picture_frame(height: f32, t: Theme) -> Div {
    h_flex()
        .w_full()
        .h(px(height))
        .overflow_hidden()
        .rounded(px(5.))
        .border_1()
        .border_color(theme::alpha(t.border, 0.72))
        .bg(t.inset)
}

/// A choice card `width` wide: `picture` over its icon and name, lit when
/// `active`.
#[allow(clippy::too_many_arguments)]
pub(super) fn choice_card(
    id: impl Into<SharedString>,
    label: SharedString,
    icon: &'static str,
    active: bool,
    width: f32,
    picture: impl IntoElement,
    t: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui_kit::base::Button {
    let hover_border = theme::mix(t.accent, t.border, 0.42);
    let hover_bg = theme::mix(t.selected, t.panel, 0.72);
    // `.desktop-theme-choice.active`: `0 0 0 1px` accent ring at 26%, drawn
    // as an outline because a GPUI shadow would also show through the
    // card's translucent fill.
    let ring = div()
        .absolute()
        .top(px(-2.))
        .left(px(-2.))
        .right(px(-2.))
        .bottom(px(-2.))
        .rounded(px(9.))
        .border_1()
        .border_color(theme::alpha(t.accent, 0.26));
    let id: SharedString = id.into();
    let selector = id.clone();
    gpui_kit::base::Button::new(id)
        .debug_selector(move || selector.to_string())
        .accessibility_label(label.clone())
        .selected(active)
        .flex()
        .flex_col()
        .gap(px(5.))
        .w(px(width))
        .p(px(5.))
        .border_1()
        .rounded(px(8.))
        .cursor(theme::clickable_cursor())
        .text_size(px(theme::ty().ui.hint))
        .relative()
        .items_stretch()
        .when(active, |b| {
            b.border_color(hover_border)
                .bg(hover_bg)
                .child(ring)
                .text_color(t.text)
                .font_weight(FontWeight::MEDIUM)
        })
        .when(!active, |b| {
            b.border_color(t.border_subtle)
                .bg(theme::alpha(t.panel_raised, 0.82))
                .text_color(t.muted)
                .hover(move |s| s.border_color(hover_border).bg(hover_bg).text_color(t.text))
        })
        .child(picture)
        .child(
            // `.desktop-theme-choice-label`: 13px icon, 17px line.
            h_flex()
                .gap(px(5.))
                .px(px(2.))
                .h(px(17.))
                .line_height(px(17.))
                .child(
                    Icon::new(icon)
                        .with_size(px(13.))
                        .stroke(2.)
                        .color(if active { t.text } else { t.muted }),
                )
                .child(label),
        )
        .on_click(on_click)
}

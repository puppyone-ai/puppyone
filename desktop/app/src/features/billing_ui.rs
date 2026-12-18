//! Shared ADE billing surfaces. Dialog supplies scrolling, focus trap, backdrop,
//! overlay fill, border and shadow; don't recreate any of those in the caller.
use crate::{
    localization::t as tr,
    theme::{self, Theme},
    ui::components::{Button, ButtonVariant, Dialog, Icon},
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

pub(crate) fn sheet(
    id: &'static str,
    title: impl Into<SharedString>,
    icon: &'static str,
    ink: Rgba,
) -> Dialog {
    Dialog::new(id)
        .width(420.)
        .title(title)
        .center_header()
        .leading(Icon::new(icon).stroke(2.), ink)
        .body_padding(12., 18.)
        .wrap_footer()
}
pub(crate) fn text(label: impl Into<SharedString>, size: f32, line: f32, ink: Rgba) -> Div {
    div()
        .min_w_0()
        .text_size(px(theme::font_size(size)))
        .line_height(px(theme::font_size(line)))
        .text_color(ink)
        .child(label.into())
}
pub(crate) fn fine(label: impl Into<SharedString>, t: Theme) -> Div {
    text(label, 12., 18., t.subtle)
}
pub(crate) fn headline(label: impl Into<SharedString>, t: Theme) -> Div {
    text(label, 17., 24., t.text).font_weight(FontWeight::SEMIBOLD)
}
pub(crate) fn heads(
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    t: Theme,
) -> Div {
    v_flex()
        .gap(px(4.))
        .child(headline(title, t))
        .child(text(body, 13., 20., t.muted))
}
pub(crate) fn value(label: impl Into<SharedString>, emphasis: bool, t: Theme) -> Div {
    h_flex()
        .items_start()
        .gap(px(8.))
        .child(
            div().pt(px(3.)).child(
                Icon::new("check")
                    .with_size(px(14.))
                    .stroke(2.)
                    .color(if emphasis { t.success } else { t.subtle }),
            ),
        )
        .child(
            text(label, 13., 20., if emphasis { t.text } else { t.muted })
                .flex_1()
                .when(emphasis, |v| v.font_weight(FontWeight::MEDIUM)),
        )
}
pub(crate) fn box_frame(t: Theme) -> Div {
    v_flex()
        .gap(px(8.))
        .py(px(10.))
        .px(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.border_subtle)
        .bg(theme::alpha(t.panel_raised, 0.82))
}
pub(crate) fn quote(t: Theme) -> Div {
    v_flex()
        .gap(px(4.))
        .pt(px(10.))
        .border_t_1()
        .border_color(t.divider)
}
pub(crate) fn row(label: impl Into<SharedString>, value: impl IntoElement, t: Theme) -> Div {
    h_flex()
        .justify_between()
        .gap(px(12.))
        .min_h(px(28.))
        .child(text(label, 13., 20., t.muted))
        .child(value)
}
pub(crate) fn action(
    id: &'static str,
    label: impl Into<SharedString>,
    kind: ButtonVariant,
) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .variant(kind)
        .label(label)
}
pub(crate) fn secondary(id: &'static str, key: &'static str) -> Button {
    action(id, tr(key), ButtonVariant::Secondary)
}
pub(crate) fn choice(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on: bool,
    t: Theme,
) -> gpui_kit::base::Button {
    let id = id.into();
    let selector = id.clone();
    let edge = theme::mix(t.accent, t.border, 0.42);
    let fill = theme::mix(t.selected, t.panel, 0.72);
    gpui_kit::base::Button::new(id)
        .debug_selector(move || selector.to_string())
        .accessibility_label(label.into())
        .selected(on)
        .relative()
        .flex()
        .min_w_0()
        .flex_col()
        .items_stretch()
        .justify_start()
        .gap(px(2.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(8.))
        .border_1()
        .cursor(theme::clickable_cursor())
        .when(on, |b| {
            b.border_color(edge).bg(fill).child(
                div()
                    .absolute()
                    .top(px(-3.))
                    .bottom(px(-3.))
                    .left(px(-3.))
                    .right(px(-3.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(theme::alpha(t.accent, 0.26)),
            )
        })
        .when(!on, |b| {
            b.bg(theme::alpha(t.panel_raised, 0.82))
                .border_color(t.border_subtle)
                .hover(move |s| s.bg(fill).border_color(edge))
        })
}
pub(crate) fn radio(on: bool, t: Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(16.))
        .flex_none()
        .rounded_full()
        .border(px(1.5))
        .border_color(if on { t.accent } else { t.border_strong })
        .when(on, |d| {
            d.child(div().size(px(8.)).rounded_full().bg(t.accent))
        })
}
pub(crate) fn meter(used: f64, total: f64, compact: bool, t: Theme) -> Div {
    let fill = if total > 0. {
        (used / total).clamp(0., 1.)
    } else {
        0.
    };
    let ink = if fill >= 1. {
        t.danger
    } else if fill >= 0.8 {
        t.warning
    } else {
        t.text
    };
    h_flex().gap(px(2.)).children((0..40).map(|i| {
        div()
            .flex_none()
            .w(px(3.))
            .h(px(if compact { 8. } else { 14. }))
            .rounded(px(1.))
            .bg(if i < (fill * 40.).round() as usize {
                ink
            } else {
                t.divider
            })
    }))
}

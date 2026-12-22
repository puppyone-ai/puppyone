//! `.desktop-theme-choice`: a setting chosen by a small picture over its
//! name, as Appearance's styles, their sidebars and the workspace views.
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

/// A card's caption: an optional icon, the name, and an optional quiet tag
/// at the end ("Default", "Sidebar only").
pub(super) struct Caption {
    pub label: SharedString,
    pub icon: Option<&'static str>,
    pub tag: Option<SharedString>,
}
impl Caption {
    pub(super) fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            tag: None,
        }
    }
    pub(super) fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
    pub(super) fn tag(mut self, tag: Option<SharedString>) -> Self {
        self.tag = tag;
        self
    }
}

/// A choice card: `picture` over its caption, with a ring when `active`. Pass
/// `Some(width)` for a fixed width or `None` to fill a grid cell. The caller
/// adds the click, or hands the card to a menu as its trigger.
pub(super) fn choice_card(
    id: impl Into<SharedString>,
    caption: Caption,
    active: bool,
    width: Option<f32>,
    picture: impl IntoElement,
    t: Theme,
) -> gpui_kit::base::Button {
    let border = if active {
        t.accent
    } else {
        theme::alpha(t.border, 0.)
    };
    let id: SharedString = id.into();
    let selector = id.clone();
    let Caption { label, icon, tag } = caption;
    gpui_kit::base::Button::new(id)
        .debug_selector(move || selector.to_string())
        .accessibility_label(label.clone())
        .selected(active)
        .flex()
        .flex_col()
        .gap(px(5.))
        .when_some(width, |b, w| b.w(px(w)))
        .when(width.is_none(), |b| b.w_full().min_w_0())
        .cursor(theme::clickable_cursor())
        .text_size(px(theme::ty().ui.meta))
        .items_stretch()
        .text_color(if active { t.text } else { t.muted })
        .when(active, |b| b.font_weight(FontWeight::MEDIUM))
        .hover(move |s| s.text_color(t.text))
        .child(
            div()
                .w_full()
                .rounded(px(9.))
                .border_2()
                .border_color(border)
                .when(!active, |d| d.hover(move |h| h.border_color(t.border)))
                .p(px(2.))
                .child(picture),
        )
        .child(
            // `.desktop-theme-choice-label`: 13px icon, 17px line.
            h_flex()
                .justify_center()
                .gap(px(4.))
                .px(px(2.))
                .h(px(17.))
                .line_height(px(17.))
                .min_w_0()
                .children(icon.map(|icon| {
                    Icon::new(icon)
                        .with_size(px(13.))
                        .stroke(2.)
                        .color(if active { t.text } else { t.muted })
                }))
                // The name keeps its room; a tag gives way first.
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(tag.is_some(), |d| d.flex_shrink_0().max_w(relative(0.7)))
                        .child(label),
                )
                .when(active, |d| {
                    d.child(Icon::new("check").with_size(px(13.)).color(t.accent))
                })
                .children(tag.map(|tag| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_right()
                        .text_size(px(11.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.subtle)
                        .child(tag)
                })),
        )
}

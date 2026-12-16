//! The editor chrome is intentionally stable while the workspace changes.
use super::{
    super::AuthorStatus,
    draft::Draft,
    window::{Creative, Panel},
};
use crate::theme::creative as fixed;
use crate::theme::template_color;
use crate::{localization::t as tr, ui::components::Icon};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

const ROLES: [&str; 6] = ["canvas", "sidebar", "text", "accent", "bubble", "highlight"];
pub(super) fn label(key: &str) -> SharedString {
    tr(&format!("creative.{key}")).into()
}
pub(super) fn button(
    id: &'static str,
    caption: impl Into<SharedString>,
    primary: bool,
) -> Stateful<Div> {
    let caption = caption.into();
    h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(caption.clone())
        .justify_center()
        .h(px(26.))
        .px(px(9.))
        .flex_shrink_0()
        .rounded(px(7.))
        .text_size(px(12.))
        .cursor_pointer()
        .when(primary, |b| {
            b.bg(template_color(fixed::INK))
                .text_color(template_color(fixed::CARD))
        })
        .hover(move |b| {
            b.bg(template_color(if primary {
                fixed::PRESSED
            } else {
                fixed::HOVER
            }))
        })
        .child(caption)
}
fn dot() -> Div {
    div()
        .absolute()
        .top(px(-4.))
        .right(px(-4.))
        .size(px(11.))
        .rounded_full()
        .border_2()
        .border_color(template_color(fixed::BOARD))
        .bg(template_color(fixed::CHANGED))
}
fn tile() -> Div {
    v_flex()
        .relative()
        .min_w_0()
        .h(px(92.))
        .px(px(10.))
        .py(px(8.))
        .rounded(px(10.))
        .border_1()
        .border_color(template_color(fixed::TILE_EDGE))
        .bg(template_color(fixed::CARD))
        .text_color(template_color(fixed::MUTED))
        .text_size(px(11.))
}
fn shape(text: SharedString, ink: u32, background: u32, radius: f32) -> Div {
    h_flex()
        .min_w_0()
        .justify_center()
        .h(px(27.))
        .px(px(9.))
        .bg(template_color(background))
        .rounded(px(radius))
        .text_color(template_color(ink))
        .child(div().truncate().child(text))
}

impl Creative {
    fn title_bar(&self, cx: &Context<Self>) -> Div {
        let title = self
            .draft
            .as_ref()
            .filter(|d| !d.name.is_empty())
            .map(|d| format!("· {}", d.name));
        let leading = crate::platform::conventions::Conventions::current().window_controls_side
            == crate::platform::conventions::WindowControlsSide::Leading;
        let undo = self.draft.as_ref().is_some_and(|d| d.can_undo());
        h_flex()
            .w_full()
            .h(px(44.))
            .flex_shrink_0()
            .pl(px(if leading { 80. } else { 12. }))
            .pr(px(8.))
            .gap(px(3.))
            .border_b_1()
            .border_color(template_color(fixed::DIVIDER))
            .bg(template_color(fixed::CANVAS))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap(px(6.))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(label("title")),
                    )
                    .children(title.map(|name| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(template_color(fixed::MUTED))
                            .child(name)
                    })),
            )
            .when(self.draft.is_some(), |bar| {
                bar.child(
                    h_flex()
                        .id("creative-undo")
                        .debug_selector(|| "creative-undo".into())
                        .role(Role::Button)
                        .aria_label(label("undo"))
                        .size(px(26.))
                        .justify_center()
                        .rounded(px(6.))
                        .child(Icon::new("undo-2").with_size(px(15.)).color(template_color(
                            if undo { fixed::ACTION } else { fixed::DISABLED },
                        )))
                        .when(undo, |b| {
                            b.cursor_pointer()
                                .hover(|h| h.bg(template_color(fixed::HOVER)))
                                .on_click(cx.listener(|s, _, _, cx| s.edit(Draft::undo, cx)))
                        }),
                )
                .child(
                    button("creative-restore", label("reset"), false)
                        .on_click(cx.listener(|s, _, w, cx| s.show(Panel::Restore, w, cx))),
                )
                .child(
                    button("creative-done", label("done"), true)
                        .on_click(cx.listener(|s, _, w, cx| s.show(Panel::Save, w, cx))),
                )
            })
            .when(!leading, |bar| {
                bar.child(
                    button("creative-close", "×", false).on_click(|_, w, _| w.remove_window()),
                )
            })
    }

    fn board(&self, cx: &Context<Self>) -> Div {
        let colors = self.colors(cx);
        let switches = h_flex()
            .bg(template_color(fixed::DIVIDER))
            .p(px(2.))
            .rounded(px(7.))
            .children([false, true].into_iter().map(|dark| {
                let selected = self.dark == dark;
                let id = if dark {
                    "creative-dark"
                } else {
                    "creative-light"
                };
                button(id, label(if dark { "dark" } else { "light" }), false)
                    .h(px(20.))
                    .text_size(px(11.))
                    .rounded(px(5.))
                    .when(selected, |b| {
                        b.bg(template_color(fixed::CARD))
                            .text_color(template_color(fixed::INK))
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.dark = dark;
                        s.changes = [false; 6];
                        cx.notify()
                    }))
            }));
        let swatches = h_flex()
            .w_full()
            .gap(px(8.))
            .children(ROLES.iter().enumerate().map(|(i, role)| {
                let id = SharedString::from(format!("creative-color-{role}"));
                v_flex()
                    .id(id.clone())
                    .debug_selector(move || id.to_string())
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(label(role))
                    .gap(px(4.))
                    .on_click(cx.listener(move |s, _, w, cx| s.show(Panel::Colour(i), w, cx)))
                    .child(
                        div()
                            .w_full()
                            .h(px(40.))
                            .bg(template_color(colors[i]))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(template_color(fixed::SWATCH_EDGE)),
                    )
                    .child(
                        div()
                            .truncate()
                            .max_w_full()
                            .text_size(px(11.))
                            .text_color(template_color(fixed::CAPTION))
                            .child(label(role)),
                    )
                    .when(self.changes[i], |v| v.child(dot()))
            }));
        let sample = self.sample(cx);
        let face = sample.face[self.dark as usize].clone();
        let radius = sample.radius[self.dark as usize] as f32;
        let type_tile = tile()
            .w(relative(0.36))
            .child(label("typography"))
            .child(
                div()
                    .text_size(px(32.))
                    .line_height(px(40.))
                    .text_color(template_color(fixed::INK))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(!face.is_empty(), |e| {
                        e.font_family(SharedString::from(face.clone()))
                    })
                    .child("Aa 字"),
            )
            .child(div().truncate().child(if face.is_empty() {
                label("system")
            } else {
                face.into()
            }))
            .when(self.fonts_changed, |v| v.child(dot()));
        let [canvas, sidebar, ink, accent, bubble, _] = colors;
        let shapes = tile()
            .flex_1()
            .bg(template_color(canvas))
            .child(
                div()
                    .text_color(template_color(ink))
                    .opacity(0.65)
                    .child(label("shapes")),
            )
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .gap(px(8.))
                    .child(shape(label("sample"), ink, bubble, radius))
                    .child(
                        shape(label("row"), ink, sidebar, 7.)
                            .flex_1()
                            .border_1()
                            .border_color(template_color(ink).opacity(0.12)),
                    )
                    .child(
                        h_flex()
                            .size(px(27.))
                            .justify_center()
                            .rounded(px(7.))
                            .bg(template_color(accent))
                            .child(
                                Icon::new("arrow-up")
                                    .with_size(px(14.))
                                    .color(template_color(canvas)),
                            ),
                    ),
            )
            .when(self.shapes_changed, |v| v.child(dot()));
        v_flex()
            .w_full()
            .flex_shrink_0()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(14.))
            .bg(template_color(fixed::BOARD))
            .border_b_1()
            .border_color(template_color(fixed::DIVIDER))
            .child(
                h_flex()
                    .h(px(26.))
                    .mb(px(6.))
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(template_color(fixed::MUTED))
                    .child(label("palette"))
                    .child(switches),
            )
            .child(swatches)
            .child(
                h_flex()
                    .mt(px(12.))
                    .w_full()
                    .gap(px(8.))
                    .child(type_tile)
                    .child(shapes),
            )
    }
    fn notices(&self, cx: &Context<Self>) -> Div {
        let (status, error, running) = self.templates.read(cx).author_status();
        let native = self.draft.as_ref().is_some_and(|d| d.native());
        let message = self.error.clone().or_else(|| {
            self.owns_preview
                .then(|| error.map(str::to_owned))
                .flatten()
        });
        let mut group = v_flex().flex_shrink_0().w_full();
        if let Some(msg) = message {
            group =
                group.child(
                    h_flex()
                        .px(px(12.))
                        .py(px(5.))
                        .gap(px(6.))
                        .bg(template_color(fixed::ERROR_TINT))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(template_color(fixed::ERROR_TEXT))
                                .child(msg),
                        )
                        .child(button("creative-retry", label("retry"), false).on_click(
                            cx.listener(|s, _, w, cx| {
                                if s.draft.is_none() {
                                    s.load(false, w, cx)
                                } else if s.chat.is_none() {
                                    s.start_chat(w, cx)
                                } else {
                                    s.error = None;
                                    cx.notify();
                                }
                            }),
                        )),
                );
        }
        if native || self.owns_preview {
            let hint = match status {
                AuthorStatus::Building | AuthorStatus::Preparing => {
                    tr("settings.templates.building")
                }
                AuthorStatus::Installing => tr("settings.templates.installing"),
                AuthorStatus::Live => tr("creative.active"),
                _ => tr("creative.native"),
            };
            let action = if running {
                tr("settings.templates.stop")
            } else if status == AuthorStatus::Missing {
                tr("settings.templates.install")
            } else {
                tr("creative.preview")
            };
            group = group.child(
                h_flex()
                    .w_full()
                    .px(px(12.))
                    .py(px(5.))
                    .gap(px(5.))
                    .bg(template_color(fixed::NOTICE))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .child(hint),
                    )
                    .child(
                        button("creative-preview", action, false)
                            .on_click(cx.listener(|s, _, w, cx| s.open_preview(w, cx))),
                    ),
            );
        }
        group
    }
}
impl Render for Creative {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::ui::appearance::neutral(|| {
            v_flex()
                .id("creative-window")
                .debug_selector(|| "creative-window".into())
                .relative()
                .size_full()
                .overflow_hidden()
                .bg(template_color(fixed::CANVAS))
                .text_color(template_color(fixed::INK))
                .text_size(px(13.))
                .child(self.title_bar(cx))
                .when(self.draft.is_some(), |el| el.child(self.board(cx)))
                .child(self.notices(cx))
                .when(self.draft.is_none() && self.error.is_none(), |el| {
                    el.child(div().p(px(16.)).child(label("wait")))
                })
                .children(self.chat.as_ref().map(|item| {
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_hidden()
                        .child(item.conversation().clone())
                }))
                .when(self.panel != Panel::Board, |el| el.child(self.overlay(cx)))
        })
    }
}

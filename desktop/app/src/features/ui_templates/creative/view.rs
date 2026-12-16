//! The editor chrome is intentionally stable while the workspace changes.
use super::{
    super::AuthorStatus,
    draft::Draft,
    window::{Creative, Panel},
};
use crate::{localization::t as tr, ui::components::Icon};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

const ROLES: [&str; 6] = ["canvas", "sidebar", "text", "accent", "bubble", "highlight"];
fn label(key: &str) -> SharedString {
    tr(&format!("creative.{key}")).into()
}
fn button(id: &'static str, caption: impl Into<SharedString>, primary: bool) -> Stateful<Div> {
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
        .when(primary, |b| b.bg(rgb(0x1a1a1a)).text_color(rgb(0xffffff)))
        .hover(move |b| b.bg(rgb(if primary { 0x383838 } else { 0xe7e7e7 })))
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
        .border_color(rgb(0xf2f2f2))
        .bg(rgb(0x2563eb))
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
        .border_color(rgba(0x00000014))
        .bg(rgb(0xffffff))
        .text_color(rgb(0x777777))
        .text_size(px(11.))
}
fn shape(text: SharedString, ink: u32, background: u32, radius: f32) -> Div {
    h_flex()
        .min_w_0()
        .justify_center()
        .h(px(27.))
        .px(px(9.))
        .bg(rgba(background))
        .rounded(px(radius))
        .text_color(rgba(ink))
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
            .border_color(rgb(0xe3e3e3))
            .bg(rgb(0xfafafa))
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
                            .text_color(rgb(0x777777))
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
                        .child(Icon::new("undo-2").with_size(px(15.)).color(rgb(if undo {
                            0x494949
                        } else {
                            0xbababa
                        })))
                        .when(undo, |b| {
                            b.cursor_pointer()
                                .hover(|h| h.bg(rgb(0xe7e7e7)))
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
            .bg(rgb(0xe3e3e3))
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
                    .when(selected, |b| b.bg(rgb(0xffffff)).text_color(rgb(0x1a1a1a)))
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
                            .bg(rgba(colors[i]))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgba(0x0000001a)),
                    )
                    .child(
                        div()
                            .truncate()
                            .max_w_full()
                            .text_size(px(11.))
                            .text_color(rgb(0x555555))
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
                    .text_color(rgb(0x1a1a1a))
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
            .bg(rgba(canvas))
            .child(
                div()
                    .text_color(rgba(ink))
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
                            .border_color(rgba(ink).opacity(0.12)),
                    )
                    .child(
                        h_flex()
                            .size(px(27.))
                            .justify_center()
                            .rounded(px(7.))
                            .bg(rgba(accent))
                            .child(Icon::new("arrow-up").with_size(px(14.)).color(rgba(canvas))),
                    ),
            )
            .when(self.shapes_changed, |v| v.child(dot()));
        v_flex()
            .w_full()
            .flex_shrink_0()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(14.))
            .bg(rgb(0xf2f2f2))
            .border_b_1()
            .border_color(rgb(0xe3e3e3))
            .child(
                h_flex()
                    .h(px(26.))
                    .mb(px(6.))
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(rgb(0x777777))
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
    fn overlay(&self, cx: &Context<Self>) -> AnyElement {
        let (title, action) = match self.panel {
            Panel::Save => ("saveTitle", "save"),
            Panel::Colour(_) => ("hex", "apply"),
            Panel::Restore => ("reset", "reset"),
            Panel::Board => return div().into_any_element(),
        };
        let dismiss = |s: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
            s.panel = Panel::Board;
            s.error = None;
            cx.notify()
        };
        let popup = v_flex()
            .id("creative-popup")
            .occlude()
            .absolute()
            .right(px(12.))
            .top(px(43.))
            .w(px(260.))
            .shadow_lg()
            .rounded(px(12.))
            .bg(rgb(0xffffff))
            .border_1()
            .border_color(rgb(0xd8d8d8))
            .p(px(14.))
            .gap(px(10.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label(title)))
            .when(self.panel != Panel::Restore, |p| {
                p.child(
                    div()
                        .w_full()
                        .h(px(31.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(0xaaaaaa))
                        .child(self.input.clone()),
                )
            })
            .when(self.panel == Panel::Restore, |p| {
                p.child(div().text_size(px(12.)).child(tr("creative.confirmReset")))
            })
            .when_some(
                if let Panel::Colour(i) = self.panel {
                    Some(i)
                } else {
                    None
                },
                |p, i| {
                    let dark = self.dark;
                    p.child(
                        div().grid().grid_cols(6).gap(px(6.)).children(
                            [
                                0xfafafa, 0xe5e7eb, 0x64748b, 0x181818, 0x120c1e, 0x1e293b,
                                0xff4fa3, 0x8b5cf6, 0x2563eb, 0x5eead4, 0x16a34a, 0xf59e0b,
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(index, c)| {
                                div()
                                    .id(("creative-chip", index))
                                    .h(px(27.))
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(rgba(0x0000001c))
                                    .bg(rgb(c))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.edit(|d| d.paint(dark, i, Some(c << 8 | 255)), cx)
                                    }))
                            }),
                        ),
                    )
                    .child(
                        button("creative-clear", label("reset"), false).on_click(
                            cx.listener(move |s, _, _, cx| s.edit(|d| d.paint(dark, i, None), cx)),
                        ),
                    )
                },
            )
            .children(
                self.error
                    .as_ref()
                    .map(|e| div().truncate().text_color(rgb(0xb42318)).child(e.clone())),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap(px(6.))
                    .child(
                        button("creative-cancel", label("cancel"), false)
                            .on_click(cx.listener(dismiss)),
                    )
                    .child(
                        button("creative-accept", label(action), true)
                            .on_click(cx.listener(|s, _, w, cx| s.accept(w, cx))),
                    ),
            );
        deferred(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id("creative-back")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_click(cx.listener(dismiss)),
                )
                .child(popup),
        )
        .with_priority(3)
        .into_any_element()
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
                        .bg(rgb(0xffeee8))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(0xa03920))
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
                    .bg(rgb(0xeaf2ff))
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
        crate::ui::appearance::neutral(
            v_flex()
                .id("creative-window")
                .debug_selector(|| "creative-window".into())
                .relative()
                .size_full()
                .overflow_hidden()
                .bg(rgb(0xfafafa))
                .text_color(rgb(0x1a1a1a))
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
                .when(self.panel != Panel::Board, |el| el.child(self.overlay(cx))),
        )
    }
}

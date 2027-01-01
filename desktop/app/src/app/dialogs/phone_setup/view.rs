//! phone-control v1.1. One window-sized dialog, with the illustration
//! independent of the scrolling instructions and the current chat.
use super::*;
use crate::{
    theme::{self, Theme},
    ui::{
        appearance::ActiveAppearance,
        components::{
            Button, ButtonVariant, ComputerMark, Icon, IconButton, Spinner, SurfaceFrame,
        },
    },
};
use gpui::prelude::*;
use gpui_kit::base::Button as Choice;
use gpui_kit::{
    base::{Dialog, h_flex, v_flex},
    component::Sizable as _,
};

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        let size = window.viewport_size();
        let width = (size.width - px(32.)).clamp(px(1.), px(624.));
        let height = (size.height - px(32.)).clamp(px(1.), px(440.));
        let kinds = self.stage == Stage::Kinds;
        let title = tr(match self.stage {
            Stage::Kinds => "ade.setup.add",
            Stage::Android => "ade.setup.android",
            Stage::Ready => "ade.setup.ready",
            _ => "ade.setup.iphone",
        });
        let art = !kinds && self.stage != Stage::Android && width >= px(574.) && height >= px(280.);
        let back = !kinds && self.stage != Stage::Ready;
        let content = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                h_flex()
                    .h(px(56.))
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .pl(px(if back { 13. } else { 23. }))
                    .when(back, |row| {
                        row.child(
                            IconButton::new("setup-back", "chevron-left")
                                .label(tr("ade.files.back"))
                                .debug_selector(|| "setup-back".into())
                                .with_size(px(26.))
                                .color(t.muted)
                                .on_click(cx.listener(|s, _, _, cx| s.back_to(Stage::Kinds, cx))),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(15.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    ),
            )
            .child(
                v_flex()
                    .id("setup-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(23.))
                    .pb(px(23.))
                    .pt(px(if kinds { 3. } else { 5. }))
                    .child(if kinds {
                        self.kinds(t, cx)
                    } else if let Some(android) = &self.android {
                        android.view(cx)
                    } else {
                        self.steps(t, cx)
                    }),
            );
        let card = SurfaceFrame::dialog("add-device")
            .debug_selector(|| "add-device".into())
            .w(width)
            .h(height)
            .radius(14.)
            .clip(true)
            .fill(if t.dark { t.panel } else { t.canvas })
            .child(
                h_flex()
                    .size_full()
                    .relative()
                    .text_color(t.text)
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .child(content)
                    .when(art, |d| d.child(self.illustration(t)))
                    // Keep the activation observer mounted even in a small window.
                    .when(!art, |d| {
                        d.when_some(self.preview.clone(), |d, p| {
                            d.child(div().absolute().size_0().overflow_hidden().child(p))
                        })
                    })
                    .child(
                        div().absolute().right(px(11.)).top(px(11.)).child(
                            IconButton::new("setup-close", "x")
                                .label(tr("common.action.close"))
                                .no_tooltip()
                                .debug_selector(|| "setup-close".into())
                                .with_size(px(28.))
                                .color(t.muted)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Exit::Close))),
                        ),
                    ),
            );
        // Animate only the initial presentation. Settings activation and
        // changes to the current step keep the panel in place.
        let card = if cx.reduce_motion() {
            card.into_any_element()
        } else {
            div()
                .relative()
                .child(card)
                .with_animation(
                    "setup-enter",
                    Animation::new(std::time::Duration::from_millis(300))
                        .with_easing(|v| crate::ui::motion::cubic_bezier(0.3, 0., 0.1, 1., v)),
                    |d, v| d.top(px(8. * (1. - v))).opacity((v * 2.).min(1.)),
                )
                .into_any_element()
        };
        let owner = cx.weak_entity();
        div().child(
            Dialog::new(cx)
                .accessibility_label(title)
                .focus_handle(self.focus.clone())
                .close_on_escape(true)
                .close_on_backdrop_press(true)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| {
                    let _ = owner.update(cx, |_, cx| cx.emit(Exit::Close));
                    false
                })
                .backdrop(div().size_full().bg(t.backdrop))
                .popup(card),
        )
    }
}

impl Setup {
    fn kinds(&self, t: Theme, cx: &Context<Self>) -> AnyElement {
        let tile = |id: &'static str,
                    icon: &'static str,
                    size,
                    name: &'static str,
                    hint: &'static str,
                    enabled: bool| {
            Choice::new(id)
                .debug_selector(move || id.into())
                .accessibility_label(format!("{} · {}", name, tr(hint)))
                .disabled(!enabled)
                .line_height(px(20.))
                .flex_1()
                .min_w_0()
                .h(px(172.))
                .items_center()
                .bg(t.hover)
                .rounded(px(11.))
                .pt(px(12.))
                .pb(px(16.))
                .child(
                    v_flex()
                        .size_full()
                        .items_center()
                        .when(!enabled, |d| d.opacity(0.45))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_h_0()
                                .items_center()
                                .child(svg().path(icon).size(px(size)).text_color(t.text)),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(14.5))
                                .child(name),
                        )
                        .child(div().text_size(px(13.)).text_color(t.muted).child(tr(hint))),
                )
                .when(enabled, |d| {
                    d.cursor(theme::clickable_cursor())
                        .hover(move |d| d.bg(t.selected))
                        .on_click(cx.listener(move |s, _, w, cx| match id {
                            "setup-cloud" => cx.emit(Exit::Cloud),
                            "setup-own" => cx.emit(Exit::Own),
                            "setup-iphone" => s.choose_phone(cx),
                            "setup-android" => s.start_android(w, cx),
                            _ => {}
                        }))
                })
        };
        v_flex()
            .gap(px(12.))
            .flex_none()
            .child(
                h_flex()
                    .gap(px(12.))
                    .child(tile(
                        "setup-cloud",
                        "home/add-cloud.svg",
                        109.,
                        tr("ade.setup.cloud"),
                        "ade.setup.always",
                        flags::cloud_setup_visible(cx),
                    ))
                    .child(tile(
                        "setup-own",
                        "home/add-own.svg",
                        88.,
                        tr("ade.setup.own"),
                        "ade.setup.systems",
                        flags::personal_computers_available(cx),
                    )),
            )
            .child(
                h_flex()
                    .gap(px(12.))
                    .child(tile(
                        "setup-iphone",
                        "home/add-iphone.svg",
                        84.,
                        "iPhone",
                        if self.already_added {
                            "ade.setup.open"
                        } else {
                            "ade.setup.viaMac"
                        },
                        self.iphone,
                    ))
                    .child(tile(
                        "setup-android",
                        "home/add-android.svg",
                        84.,
                        tr("ade.setup.android"),
                        "ade.android.link",
                        self.allow_android && self.owner.is_some(),
                    )),
            )
            .into_any_element()
    }

    fn steps(&self, t: Theme, cx: &Context<Self>) -> AnyElement {
        let step = self.stage;
        let now = match step {
            Stage::Mac => 1,
            Stage::Control => 2,
            Stage::Screen | Stage::Restart => 3,
            Stage::Ready => 5,
            _ => 4,
        };
        let mut steps = v_flex().min_h_full().flex_none().items_start();
        if self.macs.first().is_none_or(|m| m.unavailable.is_some()) {
            return steps
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tr("ade.setup.noMac")),
                )
                .child(hint("ade.setup.onThatMac", t))
                .into_any_element();
        }
        for (n, label) in [
            (
                1,
                if now == 1 {
                    "ade.setup.host"
                } else {
                    "ade.setup.thisMac"
                },
            ),
            (2, "ade.setup.control"),
            (3, "ade.setup.screen"),
            (
                4,
                match step {
                    Stage::Lost | Stage::Waiting => "ade.setup.notFound",
                    Stage::Verify => "ade.setup.verify",
                    Stage::Busy => "ade.iphone.inUse",
                    Stage::Interrupted => "ade.iphone.interrupted",
                    Stage::Ambiguous => "ade.iphone.accessTitle",
                    _ => "ade.setup.lock",
                },
            ),
        ] {
            let done = n < now;
            let current = n == now;
            let color = if done {
                t.muted
            } else if current {
                t.text
            } else {
                t.subtle
            };
            let circle = h_flex()
                .size(px(22.))
                .flex_none()
                .rounded_full()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .line_height(px(16.))
                .when(done, |d| {
                    d.bg(theme::alpha(t.success, 0.15))
                        .child(Icon::new("check").color(t.success).with_size(px(13.)))
                })
                .when(!done, |d| d.child(n.to_string()))
                .when(current, |d| {
                    d.bg(t.text)
                        .text_color(t.text_inverse)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(n > now, |d| d.border_1().border_color(t.border_strong));
            let text = h_flex()
                .w_full()
                .items_start()
                .line_height(px(22.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(current, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(tr(label)),
                )
                .when(n == 1 && now > 1 && now < 5 && self.macs.len() > 1, |d| {
                    d.child(
                        Choice::new("setup-change")
                            .accessibility_label(tr("ade.setup.change"))
                            .line_height(px(22.))
                            .debug_selector(|| "setup-change".into())
                            .text_color(t.subtle)
                            .text_size(px(13.))
                            .cursor(theme::clickable_cursor())
                            .hover(move |d| d.text_color(t.text))
                            .child(tr("ade.setup.change"))
                            .on_click(cx.listener(|s, _, _, cx| s.back_to(Stage::Mac, cx))),
                    )
                });
            steps = steps.child(
                h_flex()
                    .w_full()
                    .flex_none()
                    .items_start()
                    .gap(px(12.))
                    .debug_selector(move || {
                        format!(
                            "setup-step-{n}-{}",
                            if done {
                                "done"
                            } else if current {
                                "now"
                            } else {
                                "later"
                            }
                        )
                    })
                    .when(n > 1, |d| d.mt(px(15.)))
                    .text_color(color)
                    .child(circle)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(text)
                            .when(current, |d| d.child(self.current(t, cx))),
                    ),
            );
        }
        if matches!(step, Stage::Ready | Stage::Verify) {
            steps = steps.child(div().flex_1().min_h(px(15.))).child(
                primary(
                    "setup-open",
                    if step == Stage::Ready {
                        "ade.setup.open"
                    } else {
                        "ade.setup.openMirror"
                    },
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Exit::Phone))),
            );
        }
        steps.into_any_element()
    }

    fn current(&self, t: Theme, cx: &Context<Self>) -> AnyElement {
        let stage = self.stage;
        let body = v_flex().w_full().items_start();
        if stage == Stage::Mac {
            return body
                .child(hint("ade.setup.usesMirror", t))
                .child(v_flex().w_full().mt(px(10.)).gap(px(2.)).children(
                    self.macs.iter().enumerate().map(|(i, m)| {
                        Choice::new(("mac", i))
                            .accessibility_label(m.unavailable.map_or_else(
                                || m.name.to_string(),
                                |reason| format!("{} · {}", m.name, tr(reason)),
                            ))
                            .disabled(m.unavailable.is_some())
                            .line_height(px(20.))
                            .debug_selector(move || format!("setup-mac-{i}"))
                            .h(px(38.))
                            .ml(px(-10.))
                            .px(px(10.))
                            .gap(px(10.))
                            .rounded(px(8.))
                            .child(
                                ComputerMark::from_identity(&m.identity)
                                    .size(20.)
                                    .still(true),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(m.name.clone()),
                            )
                            .when_some(m.unavailable, |d, why| {
                                d.text_color(t.subtle)
                                    .child(div().text_size(px(12.5)).child(tr(why)))
                            })
                            .when(m.unavailable.is_none(), |d| {
                                d.child(Icon::new("chevron-right").color(t.subtle))
                                    .cursor(theme::clickable_cursor())
                                    .hover(move |d| d.bg(t.selected))
                                    .on_click(cx.listener(|s, _, _, cx| s.connect(cx)))
                            })
                    }),
                ))
                .into_any_element();
        }
        let body = match stage {
            Stage::Control => body.child(hint("ade.setup.accessibility", t)),
            Stage::Screen => body.child(hint("ade.setup.recording", t)),
            Stage::Restart => body.child(hint("ade.setup.restartHint", t)),
            Stage::Verify => return body.child(hint("ade.setup.passcode", t)).into_any_element(),
            Stage::Ambiguous => {
                return body
                    .child(hint("ade.iphone.ambiguous", t))
                    .into_any_element();
            }
            Stage::Busy => body.child(hint("ade.iphone.busy", t)),
            Stage::Interrupted => body.child(hint("ade.iphone.nearby", t)),
            Stage::Waiting | Stage::Lost => body.children(
                ["ade.setup.account", "ade.setup.radios", "ade.setup.version"].map(|key| {
                    h_flex()
                        .w_full()
                        .items_start()
                        .mt(px(3.))
                        .gap(px(7.))
                        .text_color(t.muted)
                        .text_size(px(13.))
                        .child("·")
                        .child(div().flex_1().min_w_0().child(tr(key)))
                }),
            ),
            _ => {
                return body
                    .child(
                        h_flex()
                            .debug_selector(|| "setup-searching".into())
                            .mt(px(9.))
                            .gap(px(9.))
                            .text_size(px(13.))
                            .text_color(t.muted)
                            .child(Spinner::new("setup-lookup", t.border_strong, t.muted))
                            .child(tr("ade.setup.searching")),
                    )
                    .child(hint("ade.setup.passcode", t))
                    .into_any_element();
            }
        };
        let (id, action) = match stage {
            Stage::Control | Stage::Screen => ("setup-settings", "ade.setup.settings"),
            Stage::Restart => ("setup-restart", "ade.setup.restart"),
            _ => ("setup-retry", "ade.setup.retry"),
        };
        body.child(
            div()
                .mt(px(11.))
                .child(
                    primary(id, action).on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(p) = s.preview.as_ref() {
                            p.update(cx, |p, cx| p.setup_action(stage, cx));
                        }
                    })),
                ),
        )
        .into_any_element()
    }
}

fn primary(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .variant(ButtonVariant::Solid)
        .label(tr(label))
        .with_size(px(32.))
}

fn hint(key: &'static str, t: Theme) -> Div {
    div()
        .w_full()
        .mt(px(3.))
        .text_size(px(13.))
        .line_height(px(19.))
        .text_color(t.muted)
        .child(tr(key))
}

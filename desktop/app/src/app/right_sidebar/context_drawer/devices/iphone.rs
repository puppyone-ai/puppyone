//! Selecting the phone starts exactly one automatic local connection. Apple
//! owns pairing and input. A video frame only means the mirror window is ready.
use crate::{
    localization::t as tr,
    platform::iphone::{self, Capture, Frame, State},
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Spinner, tooltip},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use std::time::Duration;

pub(super) fn available(_cx: &App) -> bool {
    #[cfg(test)]
    if _cx
        .try_global::<crate::app::right_sidebar::TestPhone>()
        .is_some()
    {
        return true;
    }
    iphone::available()
}

pub(super) struct FirstFrame;
impl EventEmitter<FirstFrame> for Preview {}

#[derive(Default)]
pub(super) struct Preview {
    state: State,
    frame: Option<Frame>,
    capture: Option<Capture>,
    pump: Option<Task<()>>,
}

impl Preview {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let mut preview = Self::default();
        preview.start(cx);
        preview
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        self.pump = None;
        self.capture = None;
        self.frame = None;
        self.state = State::Finding;
        cx.notify();
    }

    pub(super) fn has_picture(&self) -> bool {
        self.state == State::Streaming && self.frame.is_some()
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.stop(cx);
        self.capture = iphone::available().then(Capture::start);
        self.pump = Some(cx.spawn(async move |this, cx| {
            while let Ok(Some(delay)) = this.update(cx, |preview, cx| preview.poll(cx)) {
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
            }
        }));
    }

    fn poll(&mut self, cx: &mut Context<Self>) -> Option<u64> {
        let sample = || {
            self.capture
                .as_ref()
                .map(Capture::poll)
                .unwrap_or((State::Unavailable, None))
        };
        #[cfg(test)]
        let (state, frame) = match cx.try_global::<crate::app::right_sidebar::TestPhone>() {
            Some(stub) => (stub.0, stub.1.clone()),
            None => sample(),
        };
        #[cfg(not(test))]
        let (state, frame) = sample();
        let first = state == State::Streaming && frame.is_some() && !self.has_picture();
        if self.state != state || frame.is_some() {
            self.frame = if state == State::Streaming {
                frame
            } else {
                None
            };
            self.state = state;
            if first {
                cx.emit(FirstFrame);
            }
            cx.notify();
        }
        // Permission and window discovery continue in the same session.
        // No polling after an explicit stop, denial of the stream, or exit.
        match state {
            State::Streaming => Some(33),
            State::Finding | State::Opening => Some(140),
            State::Permission | State::Waiting | State::Ambiguous => Some(800),
            _ => None,
        }
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        let ty = theme::ty().right;
        let spacing = theme::visuals::spacing();
        let column = v_flex()
            .id("iphone-panel")
            .debug_selector(|| "iphone-panel".into())
            .size_full()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(spacing.section))
            .text_color(t.text)
            .bg(t.auxiliary());
        if let Some(frame) = &self.frame {
            return column
                .px(px(spacing.normal))
                .pt(px(spacing.tight))
                .pb(px(spacing.normal))
                .child(
                    div()
                        .id("iphone-preview")
                        .debug_selector(|| "iphone-preview".into())
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_hidden()
                        .cursor(theme::clickable_cursor())
                        .tooltip(tooltip(tr("ade.iphone.operate")))
                        .on_click(|_, _, _| iphone::activate())
                        .child(iphone::surface(frame, t.auxiliary())),
                )
                .into_any_element();
        }

        let (title, detail, action) = match self.state {
            State::Permission => (
                "ade.iphone.accessTitle",
                "ade.iphone.permission",
                Some("ade.iphone.settings"),
            ),
            State::Busy => (
                "ade.iphone.inUse",
                "ade.iphone.busy",
                Some("ade.iphone.retry"),
            ),
            State::Interrupted => (
                "ade.iphone.interrupted",
                "ade.iphone.nearby",
                Some("ade.iphone.retry"),
            ),
            State::Unavailable => (
                "ade.iphone.unavailable",
                "ade.iphone.nearby",
                Some("ade.iphone.retry"),
            ),
            State::Ambiguous => ("ade.iphone.finding", "ade.iphone.ambiguous", None),
            State::Waiting => ("ade.iphone.finding", "ade.iphone.waiting", None),
            State::Opening | State::Finding | State::Streaming => {
                ("ade.iphone.finding", "ade.iphone.nearby", None)
            }
        };
        let permission = self.state == State::Permission;
        column
            .p(px(spacing.outer))
            .overflow_y_scroll()
            .child(super::phone_mark(
                t.muted,
                theme::visuals::drawer().files.empty_icon,
                false,
            ))
            .child(
                h_flex()
                    .max_w_full()
                    .justify_center()
                    .gap(px(spacing.normal))
                    .when(action.is_none(), |row| {
                        row.child(
                            div()
                                .debug_selector(|| "iphone-connecting".into())
                                .child(Spinner::new("iphone-progress", t.divider, t.muted)),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(ty.content))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_center()
                            .child(tr(title)),
                    ),
            )
            .child(
                div()
                    .max_w(px(theme::visuals::drawer().widths.preview_hint))
                    .text_center()
                    .text_size(px(ty.content))
                    .line_height(px(ty.control_line_height))
                    .text_color(t.muted)
                    .child(tr(detail)),
            )
            .when_some(action, |d, action| {
                let id = if permission {
                    "iphone-settings"
                } else {
                    "iphone-reconnect"
                };
                d.child(
                    Button::new(id)
                        .debug_selector(move || id.into())
                        .variant(ButtonVariant::Solid)
                        .label(tr(action))
                        .on_click(cx.listener(|s, _, _, cx| {
                            // A stale control must never replace a live session.
                            match s.state {
                                State::Permission => {
                                    if let Some(cap) = &s.capture {
                                        cap.open_settings();
                                    }
                                }
                                State::Busy | State::Interrupted | State::Unavailable => {
                                    s.start(cx)
                                }
                                _ => (),
                            }
                        })),
                )
            })
            .into_any_element()
    }
}

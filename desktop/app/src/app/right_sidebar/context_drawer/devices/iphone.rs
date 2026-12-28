//! Apple owns pairing and input. A complete frame may still show a login
//! prompt, so only the person looking at the preview can confirm the phone.
use crate::{
    localization::t as tr,
    platform::iphone::{self, Capture, Frame, State},
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, tooltip},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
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

pub(super) struct Confirmed;
impl EventEmitter<Confirmed> for Preview {}

pub(super) struct Preview {
    added: bool,
    state: Option<State>,
    frame: Option<Frame>,
    capture: Option<Capture>,
    pump: Option<Task<()>>,
}

impl Preview {
    pub(super) fn new(added: bool, cx: &mut Context<Self>) -> Self {
        let mut preview = Self {
            added,
            state: None,
            frame: None,
            capture: None,
            pump: None,
        };
        if added {
            preview.start(cx);
        }
        preview
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        self.pump = None;
        self.capture = None;
        self.frame = None;
        self.state = None;
        cx.notify();
    }

    pub(super) fn can_confirm(&self) -> bool {
        !self.added && self.state == Some(State::Streaming) && self.frame.is_some()
    }

    pub(super) fn confirm(&mut self, cx: &mut Context<Self>) {
        self.added = true;
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        // Release the old native lease before attempting to acquire a new one.
        self.stop(cx);
        self.capture = iphone::available().then(Capture::start);
        self.state = Some(State::Finding);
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
        if self.state != Some(state) || frame.is_some() {
            self.frame = frame;
            self.state = Some(state);
            cx.notify();
        }
        // A stationary screen is valid. Stop polling on terminal states.
        match state {
            State::Streaming => Some(33),
            State::Finding | State::Picking => Some(180),
            _ => None,
        }
    }

    fn open_button(&self) -> Button {
        Button::new("iphone-open")
            .debug_selector(|| "iphone-open".into())
            .variant(ButtonVariant::Outline)
            .label(tr("ade.iphone.open"))
            .on_click(|_, _, _| iphone::activate())
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        let ty = theme::ty().right;
        let text = |key: &'static str| {
            div()
                .max_w(px(theme::visuals::drawer().widths.preview_hint))
                .text_center()
                .text_size(px(ty.content))
                .line_height(px(ty.control_line_height))
                .text_color(t.muted)
                .child(tr(key))
        };
        let column = v_flex()
            .id("iphone-panel")
            .debug_selector(|| "iphone-panel".into())
            .size_full()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(theme::visuals::spacing().section))
            .p(px(theme::visuals::spacing().outer))
            .text_color(t.text)
            .bg(t.auxiliary());
        if let Some(frame) = &self.frame {
            return column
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
                        .child(iphone::surface(frame)),
                )
                .when(self.can_confirm(), |d| {
                    d.child(text("ade.iphone.check")).child(
                        Button::new("iphone-confirm")
                            .debug_selector(|| "iphone-confirm".into())
                            .variant(ButtonVariant::Solid)
                            .label(tr("ade.iphone.confirm"))
                            .on_click(cx.listener(|p, _, _, cx| {
                                // The native stream may have stopped since the last repaint.
                                p.poll(cx);
                                if p.can_confirm() {
                                    cx.emit(Confirmed);
                                }
                            })),
                    )
                })
                .when(self.added, |d| d.child(self.open_button()))
                .into_any_element();
        }

        let (message, action) = match self.state {
            None => ("ade.iphone.setup", Some("ade.iphone.preview")),
            Some(State::Permission) => ("ade.iphone.permission", Some("ade.iphone.allow")),
            Some(State::Waiting) => ("ade.iphone.waiting", Some("ade.iphone.retry")),
            Some(State::Picking) => ("ade.iphone.pick", None),
            Some(State::Busy) => ("ade.iphone.busy", Some("ade.iphone.retry")),
            Some(State::WrongWindow) => ("ade.iphone.wrong", Some("ade.iphone.retry")),
            Some(State::Interrupted) => ("ade.iphone.interrupted", Some("ade.iphone.retry")),
            Some(State::Unavailable) => ("ade.iphone.unavailable", Some("ade.iphone.retry")),
            _ => ("ade.iphone.finding", None),
        };
        column
            .overflow_y_scroll()
            .child(super::phone_mark(
                t.muted,
                theme::visuals::drawer().files.empty_icon,
                false,
            ))
            .child(
                div()
                    .text_size(px(ty.content))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ade.iphone.title")),
            )
            .child(text(message))
            .child(self.open_button())
            .when_some(action, |d, action| {
                d.child(
                    Button::new("iphone-start")
                        .debug_selector(|| "iphone-start".into())
                        .variant(ButtonVariant::Solid)
                        .label(tr(action))
                        .on_click(cx.listener(|s, _, _, cx| {
                            if s.state == Some(State::Permission)
                                && let Some(cap) = &s.capture
                            {
                                cap.authorize();
                            }
                            s.start(cx);
                        })),
                )
            })
            .into_any_element()
    }
}

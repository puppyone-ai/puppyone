//! Download consent and native source execution consent are independent. No
//! draft, watcher or local agent starts until this window finishes setup.
use super::{
    super::studio::workspace::cache_dir,
    view::{button, label},
    window::Creative,
};
use crate::{
    localization::t as tr,
    platform::template_tools::sdk::{Needs, Progress, Sdk},
    theme::{creative as fixed, template_color},
    ui::components::Icon,
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct Setup {
    fresh: bool,
    cancel: Arc<AtomicBool>,
    state: State,
}

enum State {
    Checking,
    Offer(Needs),
    Installing(Progress),
    Failed(String, bool),
}
impl Drop for Setup {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

pub(super) fn summary(need: Needs) -> String {
    let mut items = Vec::new();
    if need.bytes > 0 {
        items.push(format!(
            "Creative SDK · {:.1} MiB",
            need.bytes as f64 / 1048576.
        ));
    }
    if need.rust {
        items.push(tr("creative.rustDownload").to_string());
    }
    if items.is_empty() {
        return tr("creative.checkTools").to_string();
    }
    items.join("\n")
}

impl Creative {
    pub(super) fn enter(&mut self, fresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !Sdk::on_demand() {
            self.load(fresh, window, cx);
            return;
        }
        self.check_setup(fresh, false, window, cx);
    }

    fn check_setup(
        &mut self,
        fresh: bool,
        approved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.setup = Some(Setup {
            fresh,
            cancel: cancel.clone(),
            state: State::Checking,
        });
        let (tx, rx) = async_channel::unbounded();
        let work = cx.background_spawn(async move {
            let sdk = Sdk::current()?;
            let cache = cache_dir();
            if approved {
                sdk.prepare(&cache, &cancel, |status| {
                    let _ = tx.try_send(status);
                })?;
            } else {
                let needs = sdk.needs(&cache, &cancel)?;
                if needs.missing() {
                    return Ok::<_, String>(Some(needs));
                }
            }
            Ok(None)
        });
        self._watch = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(progress) = rx.recv().await {
                if this
                    .update(cx, |s, cx| {
                        if let Some(setup) = &mut s.setup {
                            setup.state = State::Installing(progress);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = work.await;
            let _ = this.update_in(cx, |s, window, cx| {
                let Some(setup) = &mut s.setup else { return };
                match result {
                    Ok(Some(needs)) => setup.state = State::Offer(needs),
                    Err(error) => setup.state = State::Failed(error, approved),
                    Ok(None) => {
                        s.setup = None;
                        s.load(fresh, window, cx);
                    }
                }
                #[cfg(feature = "dev-capture")]
                if s.setup.is_some()
                    && std::env::var("PUPPYONE_CAPTURE_CREATIVE").as_deref() == Ok("setup")
                    && let Some(path) = std::env::var_os("PUPPYONE_SCREENSHOT")
                {
                    use crate::platform::views::capture;
                    capture::send_to_back(window);
                    capture::pump_frames(window, cx);
                    let _ = capture::schedule(window, cx, path.into(), &"setup");
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Setup {
    pub(super) fn view(&self, cx: &Context<Creative>) -> Div {
        let mut fraction = None;
        let (text, action) = match &self.state {
            State::Checking => (tr("creative.wait").to_string(), None),
            State::Offer(need) => (summary(*need), Some(("enable", true))),
            State::Installing(p) => (
                match p {
                    Progress::Download(done, total) => {
                        fraction = Some(*done as f32 / *total as f32);
                        format!(
                            "Creative SDK · {:.1} / {:.1} MiB",
                            *done as f64 / 1048576.,
                            *total as f64 / 1048576.
                        )
                    }
                    Progress::Unpack => tr("creative.unpack").to_string(),
                    Progress::Rust => tr("settings.templates.installing").to_string(),
                    Progress::Verify => tr("creative.checkTools").to_string(),
                },
                None,
            ),
            State::Failed(e, retry) => (e.chars().take(320).collect(), Some(("retry", *retry))),
        };
        let fresh = self.fresh;
        v_flex()
            .flex_1()
            .min_h_0()
            .justify_center()
            .px(px(24.))
            .child(
                v_flex()
                    .w_full()
                    .p(px(20.))
                    .gap(px(14.))
                    .bg(template_color(fixed::CARD))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(template_color(fixed::DIVIDER))
                    .child(
                        Icon::new("download")
                            .with_size(px(22.))
                            .color(template_color(fixed::CHANGED)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(17.))
                            .child(label("setup")),
                    )
                    .child(
                        div()
                            .text_color(template_color(fixed::CAPTION))
                            .child(label("setupHint")),
                    )
                    .child(
                        div()
                            .text_color(template_color(
                                if matches!(self.state, State::Failed(..)) {
                                    fixed::ERROR_TEXT
                                } else {
                                    fixed::INK
                                },
                            ))
                            .child(text),
                    )
                    .when_some(fraction, |el, n| {
                        el.child(
                            div()
                                .h(px(4.))
                                .rounded_full()
                                .w_full()
                                .bg(template_color(fixed::BOARD))
                                .child(
                                    div()
                                        .rounded_full()
                                        .h_full()
                                        .w(relative(n))
                                        .bg(template_color(fixed::CHANGED)),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(6.))
                            .child(
                                button("creative-setup-cancel", label("cancel"), false)
                                    .on_click(|_, w, _| w.remove_window()),
                            )
                            .when_some(action, |el, (key, approved)| {
                                el.child(
                                    button("creative-setup-install", label(key), true).on_click(
                                        cx.listener(move |s, _, w, cx| {
                                            s.check_setup(fresh, approved, w, cx)
                                        }),
                                    ),
                                )
                            }),
                    ),
            )
    }
}

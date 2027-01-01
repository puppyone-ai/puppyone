//! Discovery is explicit and local. Navigating back cancels the pending
//! operation. Pairing alone never saves a card or starts screen capture.
use super::*;
use crate::{
    features::computers::{AttachmentOwner, android_error},
    platform::attached_devices::adb::{Bridge, Discovery},
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Spinner},
        form_input::TextInput,
    },
};
use gpui::prelude::*;
use gpui_kit::{
    base::{Disableable, h_flex, v_flex},
    component::Sizable as _,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct Android {
    address: Entity<TextInput>,
    code: Entity<TextInput>,
    cancel: Arc<AtomicBool>,
    task: Option<Task<()>>,
    found: Discovery,
    message: Option<&'static str>,
}

impl Drop for Android {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

#[derive(Copy, Clone)]
enum Operation {
    Scan,
    Pair,
    Connect,
}

impl Setup {
    pub(super) fn start_android(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.allow_android || self.owner.is_none() || self.owner != AttachmentOwner::current(cx)
        {
            return;
        }
        self.android = Some(Android {
            address: cx.new(|cx| TextInput::new(tr("ade.android.address"), false, 64, w, cx)),
            code: cx
                .new(|cx| TextInput::new(tr("ade.android.code"), false, 6, w, cx).masked(w, cx)),
            cancel: Arc::default(),
            task: None,
            found: Discovery::default(),
            message: None,
        });
        self.stage = Stage::Android;
        self.discover(Operation::Scan, cx);
    }
    fn discover(&mut self, operation: Operation, cx: &mut Context<Self>) {
        if self.owner.is_none() || self.owner != AttachmentOwner::current(cx) {
            cx.emit(Exit::Close);
            return;
        }
        let Some(state) = &mut self.android else {
            return;
        };
        if state.task.is_some() {
            return;
        }
        let addr = state.address.read(cx).current_text(cx);
        let code = if matches!(operation, Operation::Pair) {
            let code = state.code.read(cx).current_text(cx);
            state.code.update(cx, |i, cx| i.clear(cx));
            code
        } else {
            String::new()
        };
        state.message = None;
        state.found = Discovery::default();
        let cancel = state.cancel.clone();
        state.task = Some(cx.spawn(async move |this, cx| {
            let worker = cancel.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    #[cfg(test)]
                    if std::env::var("PUPPYONE_ADB_TEST_AVD").as_deref() != Ok("PuppyAttachments") {
                        return Err(crate::platform::attached_devices::adb::Error::MissingTools);
                    }
                    let bridge = Bridge::locate()?;
                    match operation {
                        Operation::Scan => {}
                        Operation::Pair => bridge.pair(&addr, code, &worker)?,
                        Operation::Connect => bridge.connect(&addr, &worker)?,
                    }
                    #[cfg(test)]
                    {
                        bridge.test_emulator(&worker)
                    }
                    #[cfg(not(test))]
                    {
                        bridge.discover(&worker)
                    }
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.owner != AttachmentOwner::current(cx) {
                    cx.emit(Exit::Close);
                    return;
                }
                let Some(state) = s
                    .android
                    .as_mut()
                    .filter(|a| Arc::ptr_eq(&a.cancel, &cancel))
                else {
                    return;
                };
                state.task = None;
                match result {
                    Ok(found) => {
                        if matches!(operation, Operation::Pair) {
                            state.address.update(cx, |i, cx| i.clear(cx));
                            state.message = Some("ade.android.paired");
                        }
                        state.found = found;
                    }
                    Err(e) => state.message = Some(android_error(e)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Android {
    pub(super) fn view(&self, cx: &Context<Setup>) -> AnyElement {
        let t = cx.palette();
        let busy = self.task.is_some();
        let hint = |key| div().text_size(px(13.)).text_color(t.muted).child(tr(key));
        let action = |id: &'static str, key, op| {
            Button::new(id)
                .debug_selector(move || id.into())
                .label(tr(key))
                .disabled(busy)
                .with_size(px(30.))
                .on_click(cx.listener(move |s, _, _, cx| s.discover(op, cx)))
        };
        let mut view = v_flex()
            .id("android-setup")
            .debug_selector(|| "android-setup".into())
            .flex_none()
            .gap(px(10.))
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(computers::this_machine_label()),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .items_center()
                            .when(busy, |d| {
                                d.child(Spinner::new("android-busy", t.border_strong, t.muted))
                            })
                            .child(action(
                                "android-refresh",
                                "ade.android.refresh",
                                Operation::Scan,
                            )),
                    ),
            )
            .child(hint("ade.android.usb"));
        if let Some(message) = self.message {
            view = view.child(hint(message));
            if message == "ade.android.missing" {
                view = view.child(
                    Button::new("android-tools")
                        .label("Android SDK Platform-Tools")
                        .on_click(|_, _, cx| {
                            cx.open_url(
                                "https://developer.android.com/tools/releases/platform-tools",
                            )
                        }),
                );
            }
        }
        if self.found.unauthorized > 0 {
            view = view.child(hint("ade.android.authorize"))
        }
        if self.found.unavailable > 0 {
            view = view.child(hint("ade.android.offline"))
        }
        if !busy
            && self.message.is_none()
            && self.found.devices.is_empty()
            && self.found.unauthorized == 0
            && self.found.unavailable == 0
        {
            view = view.child(hint("ade.android.none"))
        }
        for (index, device) in self.found.devices.iter().enumerate() {
            let link = match (device.usb, device.wifi) {
                (true, true) => "USB + Wi-Fi",
                (true, false) => "USB",
                _ => "Wi-Fi",
            };
            let mut row = h_flex()
                .items_center()
                .gap(px(8.))
                .p(px(9.))
                .bg(t.hover)
                .rounded(px(9.))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(device.name.clone()))
                        .child(div().text_size(px(12.)).text_color(t.muted).child(format!(
                            "{} · {}",
                            link,
                            &device.binding.simple().to_string()[..6]
                        ))),
                );
            if device.ambiguous {
                row = row.child(hint("ade.android.ambiguous"))
            } else {
                for tablet in [false, true] {
                    let mut selected = device.clone();
                    selected.tablet = tablet;
                    let (id, label) = if tablet {
                        ("android-tablet", "ade.android.tablet")
                    } else {
                        ("android-phone", "ade.android.phone")
                    };
                    row = row.child(
                        Button::new((id, index))
                            .debug_selector(move || format!("{id}-{index}"))
                            .label(tr(label))
                            .variant(if tablet == device.tablet {
                                ButtonVariant::Solid
                            } else {
                                ButtonVariant::Outline
                            })
                            .with_size(px(30.))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                if s.android.as_ref().is_some_and(|a| {
                                    a.task.is_none()
                                        && a.found
                                            .devices
                                            .iter()
                                            .any(|d| d.binding == selected.binding && !d.ambiguous)
                                }) {
                                    cx.emit(Exit::Android(selected.clone()));
                                }
                            })),
                    );
                }
            }
            view = view.child(row);
        }
        view.child(
            div()
                .mt(px(4.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Wi-Fi"),
        )
        .child(hint("ade.android.wireless"))
        .child(
            h_flex()
                .gap(px(8.))
                .items_center()
                .child(div().flex_1().min_w_0().child(self.address.clone()))
                .child(div().w(px(120.)).child(self.code.clone())),
        )
        .child(
            h_flex()
                .gap(px(8.))
                .child(action("android-pair", "ade.android.pair", Operation::Pair))
                .child(action(
                    "android-connect",
                    "ade.android.connect",
                    Operation::Connect,
                )),
        )
        .into_any_element()
    }
}

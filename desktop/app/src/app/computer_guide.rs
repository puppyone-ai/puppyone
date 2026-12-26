//! The same connection instructions are available during setup and after sign-in.
use crate::{
    features::{billing_ui::*, computers},
    localization::{bidi_isolate, t as tr, tf},
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Dialog, Icon},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

pub(super) fn render(
    dialog: Dialog,
    email: String,
    back: Button,
    copied: bool,
    on_copy: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let t = cx.palette();
    let steps = v_flex().gap(px(10.)).children(
        [
            "native.billing.install",
            "native.billing.allow",
            "native.billing.sidebar",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, key)| {
            h_flex()
                .gap(px(10.))
                .items_start()
                .child(
                    text((i + 1).to_string(), 11., 18., t.muted)
                        .size(px(20.))
                        .flex_none()
                        .rounded_full()
                        .text_center()
                        .border_1()
                        .border_color(t.border_strong),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(text(tr(key), 13., 20., t.text))
                        .when(i == 0 && !email.is_empty(), |d| {
                            d.child(
                                fine(
                                    tf(
                                        "native.billing.sameEmail",
                                        &[("email", email.clone().into())],
                                    ),
                                    t,
                                )
                                .truncate(),
                            )
                        }),
                )
        }),
    );
    let tag = |label: &'static str, ink: Rgba| {
        text(label, 11., 18., ink)
            .px(px(6.))
            .rounded(px(4.))
            .bg(theme::alpha(ink, 0.12))
    };
    let mut dialog = dialog
        .child(headline(tr("native.billing.addTitle"), t))
        .child(steps)
        .child(
            box_frame(t)
                .child(row(tr("native.billing.files"), tag("Free", t.success), t))
                .child(row(
                    tr("native.billing.screen"),
                    tag("Pro / Team", t.purple),
                    t,
                )),
        );
    if let Some(catalog) = computers::current(cx) {
        for peer in catalog
            .others()
            .filter(|peer| catalog.sidebar_hidden(&peer.id))
        {
            let id = peer.id.clone();
            let label = tf(
                "hosts.settings.showNamed",
                &[("host", bidi_isolate(&catalog.device_label(peer)).into())],
            );
            dialog = dialog.child(
                Button::new(SharedString::from(format!("restore-computer-{id}")))
                    .debug_selector(|| "agent-sidebar-restore-computer".into())
                    .variant(ButtonVariant::Ghost)
                    .icon(Icon::new("eye").small())
                    .label(label)
                    .on_click(move |_, _, cx| {
                        computers::global(cx).update(cx, |c, cx| c.set_sidebar_hidden(&id, false, cx));
                    }),
            );
        }
    }
    dialog
        .footer(back)
        .footer(
            action(
                "ade-add-copy",
                tr(if copied {
                    "native.billing.copied"
                } else {
                    "native.billing.copyDownload"
                }),
                ButtonVariant::Solid,
            )
            .icon(Icon::new("copy").small())
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    "https://www.puppyone.ai/download".into(),
                ));
                on_copy(cx);
            }),
        )
        .into_any_element()
}

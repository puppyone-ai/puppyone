//! Mac identity and an input-free illustration or live mirror thumbnail.
use super::*;
use crate::{theme::Theme, ui::components::ComputerMark};
use gpui::prelude::*;
use gpui_kit::base::{h_flex, v_flex};

impl Setup {
    pub(super) fn illustration(&self, t: Theme) -> impl IntoElement + use<> {
        let picked = self.preview.is_some();
        let ready = self.stage == Stage::Ready;
        let live = ready || self.stage == Stage::Verify;
        let empty = matches!(
            self.stage,
            Stage::Mac | Stage::Control | Stage::Screen | Stage::Restart
        );
        let mac = self.macs.first().filter(|_| picked);
        let caption = |name: SharedString| {
            div()
                .h(px(18.))
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(t.muted)
                .max_w(px(112.))
                .truncate()
                .child(name)
        };
        let phone = div()
            .relative()
            .w(px(81.))
            .h(px(172.))
            .when(empty, |d| {
                d.child(
                    svg()
                        .path("home/add-empty-phone.svg")
                        .size_full()
                        .text_color(t.muted),
                )
            })
            .when(!live && !empty, |d| {
                d.child(img("home/add-lock.svg").size_full()).child(
                    div()
                        .absolute()
                        .top(px(30.))
                        .w_full()
                        .text_center()
                        .text_color(white())
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(26.))
                        .text_size(px(22.))
                        .child("9:41"),
                )
            })
            .when_some(self.preview.clone(), |d, p| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .when(!live, |d| d.opacity(0.))
                        .child(p),
                )
            });
        h_flex()
            .rounded_r(px(13.))
            .debug_selector(|| "setup-art".into())
            .w(px(291.))
            .h_full()
            .items_center()
            .justify_center()
            .bg(t.hover)
            .border_l_1()
            .border_color(t.sidebar_divider)
            .child(
                v_flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        h_flex()
                            .w(px(112.))
                            .h(px(172.))
                            .items_center()
                            .when_some(mac, |d, m| {
                                d.child(
                                    ComputerMark::from_identity(&m.identity)
                                        .size(112.)
                                        .still(true),
                                )
                            })
                            .when(mac.is_none(), |d| {
                                d.child(
                                    svg()
                                        .path("home/add-empty-mac.svg")
                                        .size(px(112.))
                                        .text_color(t.muted),
                                )
                            }),
                    )
                    .child(caption(mac.map(|m| m.name.clone()).unwrap_or_default())),
            )
            .child(
                h_flex()
                    .w(px(40.))
                    .h(px(2.))
                    .mx(px(9.))
                    .mb(px(30.))
                    .justify_between()
                    .when(ready, |d| d.bg(t.success))
                    .when(!ready, |d| {
                        d.children((0..7).map(|_| div().w(px(3.5)).h_full().bg(t.text_disabled)))
                    }),
            )
            .child(
                v_flex()
                    .items_center()
                    .gap(px(12.))
                    .child(phone)
                    .child(caption("iPhone".into())),
            )
    }
}

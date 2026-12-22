use super::{
    view::{button, label},
    window::{Creative, Panel},
};
use crate::theme::template_color;
use crate::{localization::t as tr, theme::creative as fixed};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
impl Creative {
    pub(super) fn overlay(&self, cx: &Context<Self>) -> AnyElement {
        let native = self.panel == Panel::Save && self.draft.as_ref().is_some_and(|d| d.native());
        let (title, action) = match self.panel {
            Panel::Save if native => ("saveTitle", "saveUse"),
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
            .bg(template_color(fixed::CARD))
            .border_1()
            .border_color(template_color(fixed::POPUP_EDGE))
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
                        .border_color(template_color(fixed::FIELD_EDGE))
                        .child(self.input.clone()),
                )
            })
            .when(native, |p| {
                p.child(div().text_size(px(12.)).child(tr("creative.runNotice")))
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
                    p.child(div().grid().grid_cols(6).gap(px(6.)).children(
                        fixed::SWATCHES.into_iter().enumerate().map(|(index, c)| {
                            div()
                                .id(("creative-chip", index))
                                .h(px(27.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(template_color(fixed::CHIP_EDGE))
                                .bg(template_color(c))
                                .cursor_pointer()
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.edit(|d| d.paint(dark, i, Some(c)), cx)
                                }))
                        }),
                    ))
                    .child(
                        button("creative-clear", label("reset"), false).on_click(
                            cx.listener(move |s, _, _, cx| s.edit(|d| d.paint(dark, i, None), cx)),
                        ),
                    )
                },
            )
            .children(self.error.as_ref().map(|e| {
                div()
                    .truncate()
                    .text_color(template_color(fixed::INVALID))
                    .child(e.clone())
            }))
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
}

//! Cloud computer hours available for new work.
//! The menu, plan page and capacity prompts all show the same reading.
use super::format as f;
use crate::{
    localization::{format_decimal, t as tr, tf},
    theme::{self, Theme, visuals},
};
use po_client::cloud_access::{billing::Usage, pricing};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};

#[derive(Debug, PartialEq)]
pub(crate) struct HoursLeft {
    remaining: f64,
    total: f64,
    reset: Option<String>,
}

impl HoursLeft {
    pub(crate) fn read(usage: &Usage) -> Option<Self> {
        let hours = pricing::resolve_agent_hours(Some(usage));
        let total = hours.total.filter(|n| *n > 0.)?;
        Some(Self {
            remaining: hours.remaining?.clamp(0., total),
            total,
            reset: usage
                .runtime
                .allowance
                .as_ref()
                .and_then(|a| a.resets_at.clone()),
        })
    }

    pub(crate) fn low(&self) -> bool {
        f::low_hours(self.remaining / self.total * 100.)
    }

    pub(crate) fn view(&self, id: &'static str, compact: bool, t: Theme) -> Div {
        let ty = theme::ty();
        let spacing = visuals::spacing();
        let percent = self.remaining / self.total * 100.;
        let left = if self.remaining > 0. && self.remaining < 0.1 {
            format!("<{}", f::hours(0.1))
        } else {
            format_decimal(self.remaining, 1)
        };
        let reset = self
            .reset
            .as_deref()
            .map(f::short_date)
            .filter(|s| !s.is_empty())
            .map(|date| tf("native.plan.hoursReset", &[("date", date.into())]));
        let reading = v_flex()
            .w_full()
            .min_w_0()
            .line_height(px(ty.left.line_height));
        if compact {
            let exhausted = self.remaining == 0.;
            let description = if exhausted {
                tr("settings.menu.empty").to_owned()
            } else {
                tf(
                    "settings.menu.hours",
                    &[
                        ("left", left.into()),
                        ("total", format_decimal(self.total, 1).into()),
                    ],
                )
            };
            return reading
                .gap(px(8.))
                .text_size(px(ty.left.content))
                .font_weight(FontWeight::NORMAL)
                .text_color(t.muted)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .justify_between()
                        .gap_x(px(4.))
                        .child(
                            div()
                                .debug_selector(move || format!("{id}-left"))
                                .text_color(if self.low() { t.danger } else { t.text })
                                .child(description),
                        )
                        .children(reset.map(|s| div().text_size(px(ty.left.meta)).child(s))),
                )
                .child(cells(id, Some(percent), true, t))
                .when(exhausted, |d| {
                    d.child(
                        div()
                            .text_size(px(ty.left.meta))
                            .line_height(px(18.))
                            .child(tf(
                                "settings.menu.local",
                                &[(
                                    "local",
                                    crate::features::computers::this_machine_label().into(),
                                )],
                            )),
                    )
                });
        }
        let total = tf(
            "native.plan.hoursTotal",
            &[("hours", format_decimal(self.total, 1).into())],
        );
        let remaining = div()
            .debug_selector(move || format!("{id}-left"))
            .flex_shrink_0()
            .whitespace_nowrap()
            .child(tf(
                "settings.plan.hoursRemaining",
                &[("hours", left.into())],
            ));
        let color = if f::low_hours(percent) {
            t.danger
        } else {
            t.text
        };
        reading
            .gap(px(spacing.tight))
            .text_size(px(ty.ui.meta))
            .text_color(t.muted)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(spacing.normal))
                    .flex_wrap()
                    .child(
                        div()
                            .text_color(t.text)
                            .text_size(px(ty.ui.label))
                            .child(tr("native.plan.computerHours")),
                    )
                    .child(total),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(spacing.compact))
                    .child(div().flex_1().min_w_0().truncate().children(reset))
                    .child(remaining.font_family(theme::mono()).text_color(color)),
            )
            .child(cells(id, Some(percent), false, t))
    }
}

pub(super) fn cells(id: &'static str, percent: Option<f64>, compact: bool, t: Theme) -> AnyElement {
    let lit = f::remaining_cells(percent);
    let ink = if percent.is_some_and(f::low_hours) {
        t.danger
    } else {
        t.text
    };
    let spacing = visuals::spacing();
    div()
        .id(id)
        .debug_selector(move || id.into())
        .when_some(percent, |d, value| {
            d.role(Role::ProgressIndicator)
                .aria_label(tr("native.plan.computerHours"))
                .aria_numeric_value(value)
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(100.)
        })
        .flex()
        .w_full()
        .min_w_0()
        .h(px(if compact { 6. } else { spacing.block }))
        .gap(px(if compact { 2. } else { spacing.thin }))
        .children((0..f::CELLS).map(|i| {
            div()
                .debug_selector(move || format!("{id}-cell-{i}"))
                .when(i < lit, |d| {
                    d.debug_selector(move || format!("{id}-remaining-{i}"))
                })
                .flex_1()
                .min_w_0()
                .h_full()
                .rounded(px(spacing.stroke))
                .bg(if i < lit { ink } else { t.divider })
        }))
        .test_support()
        .into_any_element()
}

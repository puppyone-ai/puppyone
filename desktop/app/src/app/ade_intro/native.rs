//! First-run and replay for hosts without an embedded web engine. Keep all
//! actions in the same Shell and account broker as the web scene.
use super::{Intro, Shell};
use crate::{
    app::window_cloud::sign_in::MOMENTS,
    features::{cloud::account, flags, settings::Page},
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::{Disableable, h_flex, v_flex};

pub(super) fn page(
    step: usize,
    submitted: bool,
    window: &Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let t = cx.palette();
    let moment = &MOMENTS[step];
    let viewport = window.viewport_size();
    let narrow = f32::from(viewport.width) < 800.;
    let last = step + 1 == MOMENTS.len();
    let button = |id: &'static str, label: &'static str, variant| {
        Button::new(id)
            .debug_selector(move || id.into())
            .variant(variant)
            .label(tr(label))
            .h(px(40.))
            .rounded(px(9.))
    };

    let signed_in = account::has_account(cx);
    let mut actions = v_flex().w_full().gap(px(8.));
    if step == 0 {
        actions = actions.child(
            button(
                "intro-agents",
                "settings.localAgents.title",
                ButtonVariant::Outline,
            )
            .w_full()
            .on_click(cx.listener(|s, _, w, cx| {
                s.finish_intro(w, cx);
                s.open_settings(Page::LocalAgents, w, cx);
            })),
        );
    } else if !signed_in && flags::account_available(cx) {
        let snapshot = account::snapshot(cx);
        let waiting = account::signing_in(cx);
        let reopen = snapshot.as_ref().is_some_and(|s| s.can_reopen);
        let label = if reopen {
            "native.billing.reopenBrowser"
        } else if waiting {
            "cloud.auth.desktopWaiting"
        } else {
            "native.signIn.submit"
        };
        actions = actions.child(
            button("intro-sign-in", label, ButtonVariant::Outline)
                .w_full()
                .disabled(
                    (waiting && !reopen) || account::status(cx) == Some(account::Status::Restoring),
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    if let Intro::Native { submitted, .. } = &mut s.intro {
                        *submitted = true;
                        account::sign_in_or_reopen(cx);
                        cx.notify();
                    }
                })),
        );
        if submitted
            && !waiting
            && let Some(error) = super::board::login_error(cx)
        {
            actions = actions.child(
                div()
                    .debug_selector(|| "intro-sign-in-error".into())
                    .text_color(t.danger)
                    .text_size(px(theme::ty().ui.meta))
                    .child(error),
            );
        }
    } else if last && signed_in && flags::cloud_setup_visible(cx) {
        actions = actions.child(
            button(
                "intro-cloud",
                "ade.newMachine.title",
                ButtonVariant::Outline,
            )
            .w_full()
            .on_click(cx.listener(|s, _, w, cx| {
                s.finish_intro(w, cx);
                s.open_new_cloud_machine(w, cx);
            })),
        );
    }

    let next = if last {
        "ade.onboarding.getStarted"
    } else {
        "workspace.emptyOnboarding.continue"
    };
    let controls = h_flex()
        .w_full()
        .gap(px(8.))
        .when(step > 0, |d| {
            d.child(
                button(
                    "intro-back",
                    "shared-ui.navigation.back",
                    ButtonVariant::Ghost,
                )
                .on_click(cx.listener(|s, _, w, cx| s.navigate_intro(true, w, cx))),
            )
        })
        .child(
            button("intro-next", next, ButtonVariant::Solid)
                .flex_1()
                .on_click(cx.listener(|s, _, w, cx| s.navigate_intro(false, w, cx))),
        );
    let copy = v_flex()
        .w(px(340.))
        .max_w_full()
        .gap(px(14.))
        .child(
            div()
                .font_family(theme::mono())
                .text_color(t.muted)
                .text_size(px(12.))
                .child(moment.kicker),
        )
        .child(
            div()
                .text_color(t.text)
                .text_size(px(theme::font_size(28.)))
                .line_height(relative(1.2))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr(moment.title)),
        )
        .child(
            div()
                .text_color(t.muted)
                .text_size(px(theme::font_size(15.)))
                .line_height(relative(1.5))
                .mb(px(10.))
                .child(tr(moment.body)),
        )
        .child(actions.child(controls).when(!last, |d| {
            d.child(
                button("intro-skip", "agent.question.skip", ButtonVariant::Ghost)
                    .w_full()
                    .on_click(cx.listener(|s, _, w, cx| s.finish_intro(w, cx))),
            )
        }));

    // Keep navigation reachable in short windows and with longer translations.
    let scale = if narrow {
        ((f32::from(viewport.width) - 64.) / 380.).clamp(0.4, 0.66)
    } else {
        1.
    };
    div()
        .id("native-intro")
        .debug_selector(|| "native-intro".into())
        .size_full()
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .min_h_full()
                .w_full()
                .items_center()
                .justify_center()
                .p(px(24.))
                .gap(px(if narrow { 12. } else { 32. }))
                .when(narrow, |d| d.flex_col())
                .when(!narrow || f32::from(viewport.height) >= 680., |d| {
                    d.child(moment.illustration(scale, cx))
                })
                .child(copy),
        )
        .into_any_element()
}

//! Window-level update notice. Opening it is always safe; only an explicit
//! action inside the card may ask the existing service to download or quit.
use crate::{
    app::{header, windows},
    features::updates::{self, Status, UpdateState, words},
    localization::{t as tr, tf},
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{
            Button, ButtonVariant, Dismiss, Icon, IconButton, PopoverMenu, SurfaceFrame, tooltip,
        },
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

/// The IDE's offer policy plus the progress and retry states. Don't flash an
/// action on each background check or between auto-discovery and download.
pub(super) fn notice(compact: bool, cx: &App) -> Option<AnyElement> {
    let state = updates::state(cx)?;
    let text = match state.status {
        Status::Downloading if state.candidate_allowed() => tf(
            "updates.notice.downloading",
            &[("progress", words::progress(&state).into())],
        ),
        Status::Error => tr("updates.title.failed").to_owned(),
        _ => tr(match updates::titlebar(&state)? {
            updates::Titlebar::Available => "updates.notice.available",
            updates::Titlebar::Ready => "updates.notice.ready",
            updates::Titlebar::Installing => "updates.action.restarting",
        })
        .to_owned(),
    };
    let t = cx.palette();
    let accent = if state.status == Status::Error {
        t.warning
    } else {
        t.update_accent
    };
    let installing = state.status == Status::Installing;
    let glyph = if state.status == Status::Downloading {
        ring(fraction(&state), accent)
    } else {
        let icon = Icon::new(words::icon(state.status))
            .with_size(px(15.))
            .stroke(2.2)
            .color(accent);
        if installing {
            icon.spinning("ade-update-spin")
        } else {
            icon
        }
        .into_any_element()
    };
    let label = format!("{} · {text}", version(&state));
    let trigger = header::update_pill(
        label.clone(),
        (!compact).then(|| text.clone()),
        glyph,
        accent,
        !installing,
        cx,
    )
    .h(px(theme::control_compact()))
    .debug_selector(|| "ade-update".into())
    // Let the popover remember the editor, not the mouse-pressed button.
    // Keyboard navigation still focuses the trigger normally.
    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
    .tooltip(tooltip(label));
    if installing {
        return Some(trigger.into_any_element());
    }
    Some(
        PopoverMenu::new("ade-update-popover")
            .flex_none()
            .anchor(Anchor::TopRight)
            .offset(px(6.))
            .trigger(trigger)
            .content(move |dismiss, window, cx| details(state, text, dismiss, window, cx))
            .into_any_element(),
    )
}

fn version(state: &UpdateState) -> String {
    let version = if state.candidate_allowed() {
        words::version(state)
    } else {
        state.current_version.clone()
    };
    format!("{} {version}", tr("shell.brand.name"))
}

fn fraction(state: &UpdateState) -> f32 {
    state
        .progress
        .map_or(0., |p| (p.percent / 100.).clamp(0., 1.) as f32)
}

fn ring(progress: f32, ink: Rgba) -> AnyElement {
    use crate::ui::moments::paint::dashed_ring;
    let radius = 6.;
    let circumference = std::f32::consts::TAU * radius;
    div()
        .size(px(15.))
        .flex_none()
        .rounded_full()
        .border_2()
        .border_color(theme::alpha(ink, 0.24))
        .relative()
        .when(progress > 0., |d| {
            d.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        dashed_ring(
                            window,
                            bounds.center(),
                            radius,
                            [circumference * progress, circumference],
                            2.,
                            -std::f32::consts::FRAC_PI_2,
                            ink,
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
        .into_any_element()
}

fn details(
    state: UpdateState,
    title: String,
    dismiss: Dismiss,
    window: &Window,
    cx: &App,
) -> SurfaceFrame {
    let t = cx.palette();
    let running = state.status == Status::Downloaded && windows::has_running_sessions(cx);
    let close = dismiss.clone();
    let heading = h_flex()
        .w_full()
        .items_center()
        .gap(px(10.))
        .child(
            img(SharedString::from(if t.dark {
                "brand/puppy-dark-onboarding.svg"
            } else {
                "brand/puppy-lite.svg"
            }))
            .size(px(36.))
            .object_fit(ObjectFit::Contain),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .text_color(t.text)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(version(&state)),
                ),
        )
        .child(
            IconButton::new("ade-update-dismiss", "x")
                .label(tr("common.action.close"))
                .on_click(move |_, w, cx| close(w, cx)),
        );
    let card = SurfaceFrame::popover_card("ade-update-details")
        .debug_selector(|| "ade-update-details".into())
        .w(px(324.).min(window.viewport_size().width - px(20.)))
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(t.muted)
        .child(heading);
    if state.status == Status::Downloading {
        return card.child(
            div()
                .w_full()
                .h(px(4.))
                .rounded_full()
                .bg(theme::alpha(t.update_accent, 0.2))
                .child(
                    div()
                        .h_full()
                        .w(relative(fraction(&state)))
                        .rounded_full()
                        .bg(t.update_accent),
                ),
        );
    }
    let (id, message) = match state.status {
        Status::Available => ("ade-update-download", "updates.notice.download"),
        Status::Downloaded if running => ("ade-update-restart", "updates.notice.wait"),
        Status::Downloaded => ("ade-update-restart", "updates.notice.install"),
        Status::Error => ("ade-update-retry", "updates.notice.retry"),
        _ => return card,
    };
    let later = dismiss.clone();
    let defer = Button::new("ade-update-later")
        .debug_selector(|| "ade-update-later".into())
        .variant(if running {
            ButtonVariant::FilledPrimary
        } else {
            ButtonVariant::Secondary
        })
        .label(tr(if running {
            "updates.notice.continue"
        } else {
            "updates.notice.later"
        }))
        .on_click(move |_, w, cx| later(w, cx));
    let action = Button::new(id)
        .debug_selector(move || id.into())
        .variant(if running {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::FilledPrimary
        })
        .label(words::settings_action(&state).label)
        .on_click(move |_, w, cx| {
            if state.status != Status::Available {
                dismiss(w, cx);
            }
            if let Some(service) = updates::global(cx) {
                service.update(cx, |s, cx| s.update_if_current(&state, cx));
            }
        });
    let buttons = h_flex().w_full().justify_end().flex_wrap().gap(px(8.));
    card.when(running, |d| {
        d.child(
            h_flex()
                .debug_selector(|| "ade-update-running".into())
                .gap(px(6.))
                .text_color(t.warning)
                .child(
                    Icon::new("circle-alert")
                        .with_size(px(15.))
                        .color(t.warning),
                )
                .child(tr("updates.notice.running")),
        )
    })
    .child(div().w_full().child(tr(message)))
    .child(if running {
        buttons.child(action).child(defer)
    } else {
        buttons.child(defer).child(action)
    })
}

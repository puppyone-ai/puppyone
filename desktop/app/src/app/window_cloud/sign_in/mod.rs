//! Unified pre-sign-in dialog (`CloudSignInDialog`, Scheme A):
//! explains what signing in unlocks before opening the browser OAuth flow
//! through three animated monochrome line-art slides (`art.rs`):
//! 1. Manage all your devices (`devices`)
//! 2. Control any computer from your phone (`control`)
//! 3. A cloud computer for your team (`team`)
//!
//! Every pre-sign-in entry point across ADE View and IDE View opens this
//! single dialog while preserving post-sign-in continuations via [`Reason`].
mod ade;
mod art;

use super::WindowCloud;
use crate::app::dialogs::DialogKey;
use crate::features::cloud::account::{self, Status};
use crate::localization::t as tr;
use crate::theme;
use crate::ui::{
    appearance::ActiveAppearance as _,
    components::{Button, ButtonVariant, IconButton, SurfaceFrame},
    loading::{LoaderSize, LoadingMark, Tone},
    moments::Carousel,
    motion::frozen_time,
};
pub(in crate::app) use ade::Reason;
use art::{ART_H, ART_W, REST_MOMENT, SignInPalette, Slide};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Button as BaseButton, Dialog as BaseDialog, h_flex, v_flex},
    component::Sizable as _,
};
use std::time::Instant;

pub(in crate::app) struct Moment {
    id: &'static str,
    pub(in crate::app) kicker: &'static str,
    label: &'static str,
    pub(in crate::app) title: &'static str,
    pub(in crate::app) body: &'static str,
    slide: Slide,
}

impl Moment {
    pub(in crate::app) fn illustration(&self, scale: f32, cx: &App) -> AnyElement {
        art::render_slide(&cx.palette(), self.slide, scale, None, None)
    }
}

pub(in crate::app) const MOMENTS: [Moment; 3] = [
    Moment {
        id: "devices",
        kicker: "01 / 03",
        label: "native.signIn.devices.label",
        title: "native.signIn.devices.title",
        body: "native.signIn.devices.body",
        slide: Slide::Devices,
    },
    Moment {
        id: "control",
        kicker: "02 / 03",
        label: "native.signIn.control.label",
        title: "native.signIn.control.title",
        body: "native.signIn.control.body",
        slide: Slide::Control,
    },
    Moment {
        id: "team",
        kicker: "03 / 03",
        label: "native.signIn.team.label",
        title: "native.signIn.team.title",
        body: "native.signIn.team.body",
        slide: Slide::Team,
    },
];

/// How long each slide holds before advancing (`control` holds longer so the
/// synchronized phone/laptop pointer animation plays multiple legs).
const HOLDS: &[f32] = &[4.2, 6.0, 4.5];

const DIALOG_WIDTH: f32 = 820.;
const DIALOG_MIN_HEIGHT: f32 = 460.;
const FRAME_CORNER_RADIUS: f32 = 16.;
const RIGHT_COL_WIDTH: f32 = 330.;
const NARROW_BREAKPOINT: f32 = 760.;

fn at_rest(cx: &App) -> bool {
    #[cfg(feature = "dev-capture")]
    if crate::lab::settled() {
        return true;
    }
    cx.reduce_motion()
}

pub(in crate::app) struct SignInDialog {
    #[cfg(feature = "dev-capture")]
    lab: bool,
    reason: Option<Reason>,
    instructions: bool,
    copied: bool,
    carousel: Carousel,
    /// The pointer is over the carousel, which pauses auto-advance.
    hovered: bool,
    primary_focus: FocusHandle,
    focused_initial: bool,
    submitted: bool,
    submitted_epoch: Option<u64>,
    waiting_for: Option<po_client::cloud_access::account::model::Binding>,
}

impl SignInDialog {
    fn new(cx: &mut Context<WindowCloud>) -> Self {
        Self {
            #[cfg(feature = "dev-capture")]
            lab: false,
            reason: None,
            instructions: false,
            copied: false,
            carousel: Carousel::new(HOLDS),
            hovered: false,
            primary_focus: cx.focus_handle(),
            focused_initial: false,
            submitted: false,
            submitted_epoch: None,
            waiting_for: None,
        }
    }

    #[cfg(feature = "dev-capture")]
    pub(in crate::app) fn set_slide(&mut self, index: usize) {
        self.carousel.start_at(index);
    }

    #[cfg(test)]
    pub(in crate::app) fn active_moment(&self) -> &'static str {
        MOMENTS[self.carousel.index()].id
    }

    #[cfg(test)]
    pub(in crate::app) fn active_title(&self) -> &'static str {
        tr(MOMENTS[self.carousel.index()].title)
    }

    #[cfg(test)]
    pub(in crate::app) fn active_body(&self) -> &'static str {
        tr(MOMENTS[self.carousel.index()].body)
    }

    #[cfg(test)]
    pub(in crate::app) fn advance_for_test(&mut self, by: std::time::Duration) {
        let now = Instant::now();
        self.carousel.tick(now, self.hovered);
        self.carousel.tick(now + by, self.hovered);
    }

    #[cfg(test)]
    pub(in crate::app) fn primary_focused(&self, window: &Window) -> bool {
        self.primary_focus.is_focused(window)
    }
}

impl WindowCloud {
    /// Opens the unified pre-sign-in dialog before browser OAuth.
    /// Already-authenticated windows ignore it.
    pub(in crate::app) fn open_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if account::has_account(cx) {
            return;
        }
        self.show_popover(None, cx);
        let state = SignInDialog::new(cx);
        let primary = state.primary_focus.clone();
        self.sign_in = Some(state);
        self.open_dialog(DialogKey::SignIn, cx);
        self.dialog_focus.focus(window, cx);
        primary.focus(window, cx);
        cx.notify();
    }

    pub(in crate::app) fn close_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sign_in.take().is_some() {
            self.close_dialog(DialogKey::SignIn, cx);
            self.focus_window(window, cx);
            cx.notify();
        }
    }

    /// Closes the explainer automatically as soon as an account session lands
    /// (and runs any post-sign-in continuation attached to `state.reason`).
    pub(super) fn sync_sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.sign_in else {
            return;
        };
        #[cfg(feature = "dev-capture")]
        if state.lab {
            return;
        }
        if state.reason == Some(Reason::VerifyAccess)
            && account::snapshot(cx).is_some_and(|s| {
                s.status == Status::SigningIn
                    || (s.account.is_some()
                        && (!state.submitted
                            || s.status != Status::Authenticated
                            || s.error.is_some()
                            || state.submitted_epoch == Some(s.epoch)))
            })
        {
            return;
        }
        let login = account::broker_and_binding(cx).map(|(_, binding)| binding);
        if state.waiting_for.is_some() && state.waiting_for != login {
            self.sign_in = None;
            self.close_dialog(DialogKey::SignIn, cx);
            return;
        }
        if let Some(login) = login {
            if state.reason == Some(Reason::NewCloud) && account::deployment(cx).pending() {
                state.waiting_for = Some(login);
                return;
            }
            if state.reason == Some(Reason::AddComputer) {
                state.instructions = true;
                cx.notify();
                return;
            }
            let next = state.reason;
            self.sign_in = None;
            self.close_dialog(DialogKey::SignIn, cx);
            if next == Some(Reason::NewCloud) {
                if crate::features::flags::cloud_setup_visible(cx) {
                    cx.emit(super::CloudEvent::NewCloudMachine);
                } else {
                    cx.emit(super::CloudEvent::Error(tr("onboarding.error.cloudCreationUnavailable").into()));
                }
            }
            if next == Some(Reason::Account) {
                cx.emit(super::CloudEvent::OpenSettings(
                    crate::features::settings::Page::Account,
                ));
            }
        } else if state.instructions {
            self.sign_in = None;
            self.close_dialog(DialogKey::SignIn, cx);
        }
    }

    fn submit_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.sign_in.as_mut() {
            state.submitted = true;
            if !account::signing_in(cx) {
                state.submitted_epoch = account::snapshot(cx).map(|s| s.epoch);
            }
        }
        let verifying = self
            .sign_in
            .as_ref()
            .is_some_and(|s| s.reason == Some(Reason::VerifyAccess));
        let started = if verifying {
            (account::signing_in(cx) || crate::features::computers::read(cx).is_some_and(|c| c.reauth))
                && account::verify_access(cx)
        } else {
            account::sign_in_or_reopen(cx)
        };
        if !started {
            self.close_sign_in(window, cx);
            return;
        }
        cx.notify();
    }

    /// "Create account": the same browser sign-in, opened on the web's sign-up page.
    fn submit_sign_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.sign_in.as_mut() {
            state.submitted = true;
            if !account::signing_in(cx) {
                state.submitted_epoch = account::snapshot(cx).map(|s| s.epoch);
            }
        }
        if !account::sign_up(cx) {
            self.close_sign_in(window, cx);
            return;
        }
        cx.notify();
    }

    pub(super) fn sign_in_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Post-sign-in states (AddComputer pairing guide and already-signed-in
        // VerifyAccess re-auth) stay on their dedicated sheets. Every signed-out
        // pre-sign-in entry point renders the single unified Scheme A dialog.
        if let Some(state) = self.sign_in.as_ref()
            && (state.instructions || state.waiting_for.is_some() || state.reason == Some(Reason::VerifyAccess))
        {
            return self.ade_post_sign_in(cx);
        }
        #[cfg(feature = "dev-capture")]
        let lab = self.sign_in.as_ref().is_some_and(|s| s.lab);
        #[cfg(not(feature = "dev-capture"))]
        let lab = false;
        if account::has_account(cx) && !lab {
            return Empty.into_any_element();
        }

        let t = cx.palette();
        let p = SignInPalette::from_theme(&t);
        let frozen = frozen_time();
        let rest = at_rest(cx) || frozen.is_some();
        let now = Instant::now();

        let viewport = window.viewport_size();
        let viewport_w = f32::from(viewport.width);
        let narrow = viewport_w <= NARROW_BREAKPOINT;
        let stage_scale = if narrow {
            (((viewport_w - 32.).clamp(0., 396.) - 48.) / ART_W).clamp(0.55, 0.86)
        } else {
            1.0
        };

        let (
            shown_slides,
            active_index,
            opacities,
            motion,
            primary_focus,
            needs_focus,
            submitted,
            submitted_epoch,
        ) = {
            let Some(state) = self.sign_in.as_mut() else {
                return Empty.into_any_element();
            };
            if !rest {
                state.carousel.tick(now, state.hovered);
                window.request_animation_frame();
            }
            let needs_focus = !state.focused_initial;
            state.focused_initial = true;
            let carousel = &state.carousel;
            let motion = match frozen {
                Some(frac) => Some(frac * REST_MOMENT),
                None => carousel.motion(now, rest),
            };
            let shown = if let Some(frac) = frozen {
                vec![(carousel.index(), 1., Some(frac * REST_MOMENT))]
            } else {
                carousel.shown(now, rest)
            };
            (
                shown,
                carousel.index(),
                (0..MOMENTS.len())
                    .map(|index| carousel.opacity(index, now, rest))
                    .collect::<Vec<_>>(),
                motion,
                state.primary_focus.clone(),
                needs_focus,
                state.submitted,
                state.submitted_epoch,
            )
        };

        if needs_focus {
            let focus = primary_focus.clone();
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }

        let stage = shown_slides.into_iter().fold(
            div()
                .relative()
                .w(px(ART_W * stage_scale))
                .h(px(ART_H * stage_scale))
                .flex_none(),
            |container, (index, opacity, moment)| {
                let slide = art::render_slide(&t, MOMENTS[index].slide, stage_scale, moment, motion);
                container.child(div().absolute().inset_0().opacity(opacity).child(slide))
            },
        );

        let entity = cx.entity().downgrade();
        let pips = h_flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(2.))
            .children(MOMENTS.iter().enumerate().map(|(index, moment)| {
                let is_active = index == active_index;
                let name = SharedString::from(format!("cloud-sign-in-dot-{}", moment.id));
                let group = SharedString::from(format!("cloud-sign-in-dot-group-{}", moment.id));
                let entity = entity.clone();
                BaseButton::new(name.clone())
                    .debug_selector(move || name.to_string())
                    .accessibility_label(tr(moment.label))
                    .group(group.clone())
                    .w(px(22.))
                    .h(px(22.))
                    .rounded(px(6.))
                    .cursor(theme::clickable_cursor())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(18.))
                            .h(px(3.))
                            .rounded(px(2.))
                            .bg(if is_active { p.text } else { p.dlg_border })
                            .when(!is_active, |bar| {
                                bar.group_hover(group, |s| s.bg(theme::alpha(p.text, 0.45)))
                            }),
                    )
                    .on_click(move |_, _, cx| {
                        let _ = entity.update(cx, |s, cx| {
                            if let Some(state) = s.sign_in.as_mut() {
                                state.carousel.open(index, Instant::now());
                                cx.notify();
                            }
                        });
                    })
            }));

        let carousel = v_flex()
            .id("cloud-sign-in-carousel")
            .debug_selector(|| "cloud-sign-in-carousel".into())
            .flex_none()
            .items_center()
            .justify_between()
            .map(|d| {
                if narrow {
                    d.gap(px(12.))
                } else {
                    d.w(px(ART_W)).min_h(px(DIALOG_MIN_HEIGHT - 40. - 32.))
                }
            })
            .on_hover(cx.listener(|s, hovered: &bool, _, cx| {
                if let Some(state) = s.sign_in.as_mut()
                    && state.hovered != *hovered
                {
                    state.hovered = *hovered;
                    cx.notify();
                }
            }))
            .child(stage)
            .child(div().mb(px(4.)).child(pips));

        let moments_copy = div().w_full().grid().grid_cols(1).grid_rows(1).children(
            MOMENTS.iter().enumerate().map(|(index, moment)| {
                let opacity = opacities[index];
                v_flex()
                    .row_start(1)
                    .col_start(1)
                    .min_w_0()
                    .opacity(opacity)
                    .child(
                        div()
                            .font_family(theme::mono())
                            .text_color(p.muted)
                            .text_size(px(11.))
                            .line_height(px(14.))
                            .child(moment.kicker),
                    )
                    .child(
                        div()
                            .mt(px(14.))
                            .mb(px(12.))
                            .text_color(p.text)
                            .text_size(px(theme::font_size(27.)))
                            .line_height(relative(1.2))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr(moment.title)),
                    )
                    .child(
                        div()
                            .min_h(px(66.))
                            .text_color(p.muted)
                            .text_size(px(theme::font_size(14.5)))
                            .line_height(relative(1.55))
                            .child(tr(moment.body)),
                    )
            }),
        );

        let actions = v_flex()
            .w_full()
            .gap(px(8.))
            .child(
                Button::new("cloud-sign-in-primary")
                    .debug_selector(|| "cloud-sign-in-primary".into())
                    .variant(ButtonVariant::Solid)
                    .w_full()
                    .h(px(42.))
                    .rounded(px(10.))
                    .text_size(px(theme::font_size(14.)))
                    .line_height(px(theme::font_size(14.)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .track_focus(&primary_focus)
                    .label(tr("native.signIn.submit"))
                    .on_click(cx.listener(|s, _, window, cx| s.submit_sign_in(window, cx))),
            )
            .child(
                Button::new("cloud-sign-in-sign-up")
                    .debug_selector(|| "cloud-sign-in-sign-up".into())
                    .variant(ButtonVariant::Outline)
                    .w_full()
                    .h(px(42.))
                    .rounded(px(10.))
                    .border_color(p.dlg_border)
                    .text_color(p.text)
                    .text_size(px(theme::font_size(14.)))
                    .line_height(px(theme::font_size(14.)))
                    .font_weight(FontWeight::MEDIUM)
                    .label(tr("native.signIn.createAccount"))
                    .on_click(cx.listener(|s, _, window, cx| s.submit_sign_up(window, cx))),
            )
            .child(
                Button::new("cloud-sign-in-later")
                    .debug_selector(|| "cloud-sign-in-later".into())
                    .variant(ButtonVariant::Ghost)
                    .w_full()
                    .h(px(30.))
                    .rounded(px(8.))
                    .text_size(px(theme::font_size(14.)))
                    .line_height(px(theme::font_size(14.)))
                    .font_weight(FontWeight::MEDIUM)
                    .label(tr("native.signIn.later"))
                    .on_click(cx.listener(|s, _, window, cx| s.close_sign_in(window, cx))),
            );

        let snapshot = account::snapshot(cx);
        let signing_in = snapshot
            .as_ref()
            .is_some_and(|s| s.status == Status::SigningIn)
            || (lab && submitted);
        let auth_error = (!lab && submitted)
            .then(|| {
                account::unavailable(cx).or_else(|| {
                    let s = snapshot.as_ref()?;
                    (Some(s.epoch) != submitted_epoch
                        && s.status != Status::SigningIn
                        && s.account.is_none())
                    .then_some(s.error)
                    .flatten()
                })
            })
            .flatten()
            .map(|e| account::error_message(e, snapshot.as_ref().map(|s| s.status)));

        let status_rows = v_flex()
            .w_full()
            .when(signing_in, |d| {
                d.child(
                    h_flex()
                        .id("cloud-sign-in-status")
                        .debug_selector(|| "cloud-sign-in-status".into())
                        .mt(px(8.))
                        .justify_center()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(theme::ty().ui.meta))
                        .line_height(relative(1.5))
                        .text_color(p.muted)
                        .child(
                            LoadingMark::new("cloud-sign-in-loading")
                                .size(LoaderSize::Xs)
                                .tone(Tone::Neutral)
                                .beside(tr("cloud.home.waitingForSignIn")),
                        )
                        .child(tr("cloud.home.waitingForSignIn")),
                )
            })
            .when_some(auth_error, |d, message| {
                d.child(
                    div()
                        .id("cloud-sign-in-error")
                        .debug_selector(|| "cloud-sign-in-error".into())
                        .mt(px(8.))
                        .text_size(px(theme::ty().ui.meta))
                        .line_height(relative(1.5))
                        .text_color(t.danger)
                        .child(message),
                )
            });

        let copy = v_flex()
            .min_w_0()
            .justify_between()
            .map(|d| {
                if narrow {
                    d.w_full().gap(px(24.))
                } else {
                    d.w(px(RIGHT_COL_WIDTH))
                        .min_h(px(DIALOG_MIN_HEIGHT - 40. - 32.))
                        .pt(px(32.))
                }
            })
            .child(moments_copy)
            .child(v_flex().w_full().child(actions).child(status_rows));

        let close_button = div().absolute().top(px(14.)).right(px(16.)).child(
            IconButton::new("cloud-sign-in-close", "dialog-close")
                .debug_selector(|| "cloud-sign-in-close".into())
                .label(tr("cloud.common.close"))
                .no_tooltip()
                .with_size(px(24.))
                .color(p.muted)
                .on_click(cx.listener(|s, _, window, cx| s.close_sign_in(window, cx))),
        );

        let layout = if narrow {
            v_flex()
                .w(px((viewport_w - 32.).clamp(0., 396.)))
                .items_center()
                .gap(px(20.))
                .pt(px(32.))
                .px(px(24.))
                .pb(px(24.))
                .child(carousel)
                .child(copy)
        } else {
            h_flex()
                .w(px(DIALOG_WIDTH.min((viewport_w - 32.).max(0.))))
                .min_h(px(DIALOG_MIN_HEIGHT))
                .items_stretch()
                .gap(px(40.))
                .pt(px(40.))
                .pb(px(32.))
                .pl(px(30.))
                .pr(px(40.))
                .child(carousel)
                .child(copy)
        };

        let surface = SurfaceFrame::dialog("cloud-sign-in-dialog")
            .fill(p.dlg)
            .stroke(p.dlg_border)
            .radius(FRAME_CORNER_RADIUS)
            .clip(true)
            .debug_selector(|| "cloud-sign-in-dialog".into())
            .max_w(viewport.width - px(32.))
            .max_h(viewport.height - px(32.))
            .child(layout)
            .child(close_button);

        let host = self.weak.clone();
        BaseDialog::new(cx)
            .focus_handle(self.dialog_focus.clone())
            .close_on_escape(true)
            .close_on_backdrop_press(true)
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, window, cx| {
                let _ = host.update(cx, |s, cx| s.close_sign_in(window, cx));
                false
            })
            .backdrop(div().size_full().bg(t.backdrop))
            .popup(surface)
            .into_any_element()
    }
}

//! ADE's opening scene occupies the first application window. Its lifetime
//! does not follow the selected machine, draft, project or chat history.
mod board;
mod native;
mod wire;
pub(super) use board::{Draft, handle_message};

use super::{
    Shell,
    chrome::window_frame::{title_bar, window_controls},
    on_shell_actions,
};
use crate::file_bench::viewers::web::WebFrame;
use crate::{theme, ui::appearance::ActiveAppearance};
use gpui::{prelude::*, *};

// Both the native frame and the fitted 1180 × 760 scene reserve this space.
const TITLEBAR_INSET: f32 =
    if crate::platform::conventions::Conventions::current().uses_custom_titlebar_controls {
        theme::HEADER
    } else {
        0.
    };

pub(super) enum Intro {
    Waiting,
    Playing {
        board: Entity<WebFrame>,
        preview: bool,
        login: Option<(String, Entity<crate::features::terminal::TerminalView>)>,
    },
    Native {
        preview: bool,
        step: usize,
        submitted: bool,
    },
    Done,
}

impl Intro {
    pub(super) fn for_launch(restore_last: bool) -> Self {
        let capture = cfg!(feature = "dev-capture")
            && std::env::var("PUPPYONE_CAPTURE_SURFACE").as_deref() == Ok("ade-onboarding");
        if restore_last || capture {
            Self::Waiting
        } else {
            Self::Done
        }
    }

    pub(super) fn active(&self) -> bool {
        !matches!(self, Self::Done)
    }

    pub(super) fn previewing(&self) -> bool {
        matches!(
            self,
            Self::Playing { preview: true, .. } | Self::Native { preview: true, .. }
        )
    }
}

pub(super) fn replay_key(key: &Keystroke) -> bool {
    let mods = key.modifiers;
    key.key.eq_ignore_ascii_case("l") && mods.alt && mods.shift && !mods.platform && !mods.control
}

impl Intro {
    pub(super) fn play(&mut self, preview: bool, window: &mut Window, cx: &mut Context<Shell>) {
        let caps = crate::platform::capabilities::Capabilities::probe();
        self.play_with(preview, caps, window, cx);
    }

    pub(super) fn play_with(
        &mut self,
        preview: bool,
        caps: &crate::platform::capabilities::Capabilities,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        if !caps.embedded_web.is_available() {
            self.play_native(preview, cx);
            return;
        }
        let board = board::create(preview, window, cx);
        *self = Self::Playing {
            board,
            preview,
            login: None,
        };
        cx.notify();
    }

    fn play_native(&mut self, preview: bool, cx: &mut Context<Shell>) {
        *self = Self::Native {
            preview,
            step: 0,
            submitted: false,
        };
        cx.notify();
    }
}

/// Resolve once, after preferences load. While waiting we paint only the
/// window background, so restored content never flashes before the scene.
pub(super) fn page(
    owner: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    if matches!(owner.intro, Intro::Waiting) {
        let prefs = owner.prefs.store.read(cx);
        if prefs.loaded {
            let preview = cfg!(debug_assertions)
                && std::env::var("PUPPYONE_INTRO_REPLAY").as_deref() == Ok("1");
            if owner.is_agent_view(cx) && (preview || !prefs.state.ade_onboarding_completed) {
                owner.intro.play(preview, window, cx);
                owner.frame.focus.focus(window, cx);
            } else {
                owner.intro = Intro::Done;
            }
        }
    }
    let board = match &owner.intro {
        Intro::Done => return None,
        Intro::Waiting => None,
        Intro::Playing { board, .. } => Some(board.clone().into_any_element()),
        Intro::Native {
            step, submitted, ..
        } => Some(native::page(*step, *submitted, window, cx)),
    };
    let board = board.map(|content| {
        div()
            .size_full()
            .debug_selector(|| "ade-onboarding-board".into())
            .pt(px(TITLEBAR_INSET))
            .child(content)
    });
    let login = match &owner.intro {
        Intro::Playing {
            login: Some((_, term)),
            ..
        } => Some(term.clone()),
        _ => None,
    };
    let overlay = login.is_some();
    use crate::web_host::{self, Overlay};
    web_host::set_overlay(window, if overlay { Overlay::All } else { Overlay::None });
    web_host::frame_drawn(window);
    let shell = cx.weak_entity();
    Some(on_shell_actions(
        div()
            .id("ade-intro")
            .debug_selector(|| "ade-intro".into())
            .relative()
            .size_full()
            .bg(cx.palette().canvas)
            .font(crate::ui::fonts::font(
                crate::typography::fonts::Role::Ui,
                cx,
            ))
            .track_focus(&owner.frame.focus)
            .when(!overlay, |d| {
                d.capture_key_down(cx.listener(Shell::intro_key))
            })
            .children(board)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(theme::HEADER))
                    .flex()
                    .child(
                        canvas(
                            |_, _, _| {},
                            |bounds, _, window, _| {
                                crate::ui::native_surface::report_passthrough(window, bounds)
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(title_bar::drag_area("ade-intro-drag").flex_1())
                    .children(window_controls::render(window, cx)),
            )
            .when_some(login, |d, term| {
                use crate::ui::components::Button;
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .pt(px(theme::HEADER))
                        .flex()
                        .flex_col()
                        .bg(cx.palette().canvas)
                        .child(div().flex_1().min_h_0().child(term))
                        .child(
                            div().flex().justify_end().p_3().child(
                                Button::new("intro-check-login")
                                    .label(crate::localization::t("puppytwo.picker.checkAgain"))
                                    .on_click(
                                        cx.listener(|s, _, w, cx| s.close_intro_login(w, cx)),
                                    ),
                            ),
                        ),
                )
            }),
        move |command, w, cx| {
            let _ = shell.update(cx, |s, cx| s.command(command, w, cx));
        },
    ))
}

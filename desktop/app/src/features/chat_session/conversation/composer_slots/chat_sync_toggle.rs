//! Compact platform badge toggle rendered inside the composer toolbar leading
//! slot ONLY for Cloud Agent sessions linked to a chat thread (Slack /
//! Telegram / WeCom). Clicking toggles whether new PuppyOne turns are posted
//! back to that chat thread.
//!
//! Styled identically to [`super::VisibilityToggle`] and sized to
//! [`COMPOSER_ACTION`] so it blends into the composer toolbar without adding
//! clutter or ever appearing on local / Claude Code / Codex sessions.
use crate::features::chat_session::AgentTheme;
use crate::features::chat_session::session_menu::COMPOSER_ACTION;
use crate::localization::{Arg, t, tf};
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::tooltip;
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use std::rc::Rc;

type ToggleHandler = std::rc::Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Pure UI state describing a chat-linked session's thread sync status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatSyncState {
    /// A private follow-up must use the source's computer, not the focused one.
    pub project_id: String,
    pub platform_wire: String,
    pub app_name: String,
    pub logo_asset: &'static str,
    pub logo_fills: bool,
    pub chat_name: String,
    pub synced: bool,
    pub active: bool,
    pub can_toggle: bool,
    /// True when the signed-in user can also approve pending tool calls in the
    /// linked chat (Slack owner with a matched Slack account).
    pub can_approve_in_chat: bool,
}

/// Platform badge button for sources which support outbound sync.
#[derive(IntoElement)]
pub struct ChatSyncToggle {
    state: ChatSyncState,
    on_toggle: ToggleHandler,
}

impl ChatSyncToggle {
    pub fn new(
        state: ChatSyncState,
        on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            state,
            on_toggle: Rc::new(on_toggle),
        }
    }
}

/// The channel's name gives way past this, so the composer keeps its room.
const CHAT_NAME_MAX_W: f32 = 120.;

impl RenderOnce for ChatSyncToggle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t_pal = cx.palette();
        let a = AgentTheme::new(&t_pal);
        let m = theme::ty();
        let state = self.state;
        let interactive = state.can_toggle && state.active;
        let next_synced = !state.synced;
        let on_toggle = self.on_toggle;

        let tip = if !interactive {
            tf(
                "native.chatApps.threadPostReadOnly",
                &[
                    ("app", Arg::Text(state.app_name.clone())),
                    ("chat", Arg::Text(state.chat_name.clone())),
                ],
            )
        } else if state.synced {
            tf(
                "native.chatApps.threadPostOn",
                &[
                    ("app", Arg::Text(state.app_name.clone())),
                    ("chat", Arg::Text(state.chat_name.clone())),
                ],
            )
        } else {
            tf(
                "native.chatApps.threadPostOff",
                &[
                    ("app", Arg::Text(state.app_name.clone())),
                    ("chat", Arg::Text(state.chat_name.clone())),
                ],
            )
        };

        let logo_size = 14.;
        let logo_scale = if state.logo_fills { 1. } else { 0.78 };
        let state_sel = if state.synced {
            "chat-sync-toggle:on"
        } else {
            "chat-sync-toggle:off"
        };
        let platform_sel = format!("chat-sync-platform:{}", state.platform_wire);
        let bg = if state.synced && state.active {
            a.user_message_surface
        } else {
            a.control_surface
        };
        let fg = if state.synced && state.active {
            a.text
        } else {
            a.text_muted
        };

        let logo_el = div()
            .debug_selector(move || platform_sel.clone())
            .size(px(logo_size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .when(!state.logo_fills, |d| {
                d.bg(t_pal.panel_raised)
                    .border_1()
                    .border_color(theme::alpha(t_pal.text, 0.08))
            })
            .when(!state.synced || !state.active, |d| d.opacity(0.5))
            .child(
                img(state.logo_asset)
                    .size(px(logo_size * logo_scale))
                    .flex_none(),
            );

        let mut pill = h_flex()
            .id("chat-sync-toggle")
            .debug_selector(|| "chat-sync-toggle".into())
            .min_w_0()
            .flex_shrink(1.)
            .h(px(COMPOSER_ACTION))
            .px(px(7.))
            .gap(px(5.))
            .items_center()
            .rounded(px(metric::CONTROL_RADIUS))
            .border_1()
            .border_color(a.border_subtle)
            .bg(bg)
            .text_size(px(m.left.meta))
            .line_height(px(m.right.meta_line_height))
            .text_color(fg)
            .tooltip(tooltip(tip))
            .child(
                div()
                    .debug_selector(move || state_sel.into())
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(logo_el)
                    // Where this conversation goes: always show the channel name
                    // (both ON and OFF), truncating long names to keep toolbar room.
                    .when(!state.chat_name.is_empty(), |d| {
                        d.child(
                            div()
                                .debug_selector(|| "chat-sync-name".into())
                                .min_w_0()
                                .max_w(px(CHAT_NAME_MAX_W))
                                .truncate()
                                .child(state.chat_name.clone()),
                        )
                    })
                    .when(state.synced && state.active, |d| {
                        d.child(
                            div()
                                .size(px(5.))
                                .flex_none()
                                .rounded_full()
                                .bg(t_pal.accent),
                        )
                    })
                    .when(!state.synced, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .child(t("native.chatApps.threadPostOffBadge")),
                        )
                    }),
            );

        if interactive {
            pill = pill
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.border_color(a.text_muted))
                .on_click(move |_, window, cx| on_toggle(next_synced, window, cx));
        }

        pill
    }
}

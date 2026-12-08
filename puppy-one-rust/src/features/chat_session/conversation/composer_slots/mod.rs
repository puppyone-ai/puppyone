//! Shared composer toolbar primitives consumed identically by `ComposerView`
//! (Local + Cloud active chats) and `AgentBenchLauncher` (New Chat hero card).
mod chat_sync_toggle;
mod visibility_toggle;

pub use chat_sync_toggle::{ChatSyncState, ChatSyncToggle};
pub use visibility_toggle::VisibilityToggle;

use crate::features::chat_session::AgentTheme;
use crate::features::chat_session::{session_menu::{COMPOSER_ACTION, composer_action_well}};
use crate::theme::{self, metric};
use crate::ui::agent_brand_mark::{LauncherIdentity, launcher_icon};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use gpui_kit::component::Sizable as _;

/// Visual & interaction state of the composer's square primary action button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrimaryActionState {
    pub label: String,
    pub running: bool,
    pub stopping: bool,
    pub submitting: bool,
    pub submittable: bool,
}

impl PrimaryActionState {
    pub fn disabled(&self) -> bool {
        if self.running {
            self.stopping
        } else {
            !self.submittable
        }
    }

    pub fn busy(&self) -> bool {
        if self.running {
            self.stopping
        } else {
            self.submitting
        }
    }
}

/// Shared Send / Stop / Busy square well button used in every composer toolbar.
pub fn composer_primary_button(
    id: impl Into<ElementId>,
    selector: &'static str,
    state: &PrimaryActionState,
    a: &AgentTheme,
) -> gpui_kit::base::Button {
    let disabled = state.disabled();
    let busy = state.busy();
    let (surface, glyph_color) = if state.running || !disabled {
        (a.text, a.canvas)
    } else {
        (a.action_disabled_surface, a.action_disabled_text)
    };
    let glyph: AnyElement = if busy {
        Icon::new("loader-circle")
            .with_size(px(14.))
            .color(glyph_color)
            .into_any_element()
    } else if state.running {
        div()
            .size(px(10. * 18. / 24.))
            .rounded(px(10. * 2. / 24.))
            .bg(glyph_color)
            .into_any_element()
    } else {
        Icon::new("arrow-up")
            .with_size(px(14.))
            .stroke(2.)
            .color(glyph_color)
            .into_any_element()
    };

    gpui_kit::base::Button::new(id)
        .debug_selector(move || selector.into())
        .accessibility_label(state.label.clone())
        .disabled(disabled)
        .flex_none()
        .size(px(COMPOSER_ACTION))
        .opacity(if state.stopping { 0.52 } else { 1. })
        .child(composer_action_well(surface).child(glyph))
        .when(!disabled, |b| {
            b.cursor(theme::clickable_cursor())
                .hover(|s| s.opacity(0.86))
        })
}

/// Quiet non-interactive runtime badge (`[mark] Runtime`) shown beside the Send
/// button on fixed-runtime sessions (such as Cloud Agent) when no model/effort
/// picker is offered — keeping toolbar density and visual rhythm aligned with
/// Local chats and the Launcher.
pub fn composer_runtime_badge(
    icon_key: Option<&str>,
    label: &str,
    cx: &App,
) -> AnyElement {
    let t = cx.palette();
    let m = theme::ty();
    let ink = t.muted;
    h_flex()
        .debug_selector(|| "agent-runtime-badge".into())
        .h(px(COMPOSER_ACTION))
        .min_w_0()
        .flex_shrink_1()
        .px(px(metric::MENU_ITEM_PADDING_INLINE))
        .gap(px(6.))
        .items_center()
        .rounded(px(metric::CONTROL_RADIUS))
        .text_size(px(m.left.content))
        .line_height(px(m.left.line_height))
        .text_color(ink)
        .when_some(icon_key, |row, key| {
            row.child(launcher_icon(
                LauncherIdentity::brand(key),
                true,
                t.dark,
                ink,
            ))
        })
        .child(div().min_w_0().truncate().child(label.to_owned()))
        .into_any_element()
}

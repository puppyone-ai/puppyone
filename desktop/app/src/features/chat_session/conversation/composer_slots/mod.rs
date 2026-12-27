//! Shared composer toolbar primitives consumed identically by `ComposerView`
//! (Local + Cloud active chats) and `AgentBenchLauncher` (New Chat hero card).
mod chat_sync_toggle;
mod visibility_toggle;

pub use chat_sync_toggle::{ChatSyncState, ChatSyncToggle};
pub use visibility_toggle::VisibilityToggle;

use crate::features::chat_session::AgentTheme;
use crate::features::chat_session::session_menu::{
    COMPOSER_ACTION, REPLY_PICKER_HEIGHT, composer_action_well, composer_mark,
};
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use gpui_kit::component::Sizable as _;

/// Visual & interaction state of the composer's square primary action button.
#[derive(Clone, Debug, PartialEq)]
pub struct PrimaryActionState {
    pub label: String,
    pub running: bool,
    pub stopping: bool,
    pub submitting: bool,
    pub submittable: bool,
    pub reply_edge: Option<Rgba>,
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
    skin: &crate::features::ui_templates::Skin,
) -> gpui_kit::base::Button {
    let disabled = state.disabled();
    let busy = state.busy();
    let send_edge = state.reply_edge.filter(|_| !state.running && !busy);
    let can_send_reply = send_edge.is_some() && !disabled;
    let (surface, glyph_color) = if let Some(edge) = send_edge {
        (theme::alpha(a.composer_surface, 0.), edge)
    } else if state.running || !disabled {
        (a.text, a.canvas)
    } else {
        (a.action_disabled_surface, a.action_disabled_text)
    };
    use po_ui_templates::surface::{Region, Slot};
    let style = skin.root(Region::Composer).find(Slot::Primary);
    let glyph_color = style
        .and_then(|n| n.paint.ink())
        .map(rgba)
        .unwrap_or(glyph_color);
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
            .stroke(if can_send_reply { 2.5 } else { 2. })
            .color(glyph_color)
            .when(can_send_reply, |i| {
                i.group_hover_color("reply-send", a.text)
            })
            .into_any_element()
    };

    let mut well = composer_action_well(surface);
    if can_send_reply {
        let hover = a.row_hover;
        well = well.group("reply-send").hover(move |s| s.bg(hover));
    }
    let (mut width, mut height) = (COMPOSER_ACTION, COMPOSER_ACTION);
    if let Some(node) = style {
        width = node.paint.width_px().map(f32::from).unwrap_or(width);
        height = node.paint.height_px().map(f32::from).unwrap_or(height);
        well = node.paint.apply(well, false);
        let bg = if busy {
            node.states.busy
        } else if disabled {
            node.states.disabled
        } else if state.running {
            node.states.running
        } else {
            None
        };
        if let Some(bg) = bg.map(rgba) {
            well = well.bg(bg);
        }
    }
    gpui_kit::base::Button::new(id)
        .debug_selector(move || selector.into())
        .accessibility_label(state.label.clone())
        .disabled(disabled)
        .flex_none()
        .w(px(width))
        .h(px(height))
        .opacity(if state.stopping { 0.52 } else { 1. })
        .child(well.child(glyph))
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
    reply: bool,
    cx: &App,
) -> AnyElement {
    let t = cx.palette();
    let m = theme::ty();
    let ink = if reply { t.ink_tertiary() } else { t.muted };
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
        .when(reply, |row| {
            row.h(px(REPLY_PICKER_HEIGHT)).text_size(px(m.left.meta))
        })
        .when_some(icon_key, |row, key| {
            row.child(composer_mark(key, reply, &t, ink))
        })
        .child(div().min_w_0().truncate().child(label.to_owned()))
        .into_any_element()
}

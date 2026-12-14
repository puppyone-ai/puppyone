//! Native Agent chat colours, including the current style’s user bubble.
use crate::theme::{Theme, alpha, mix};
use gpui::{Rgba, rgb};

/// Colorblind-checked palette for the extensible per-turn timeline (`timeline-v2.html`).
#[derive(Clone, Copy)]
pub struct TurnTimelinePalette {
    pub surface: Rgba,
    pub lane_track: Rgba,
    pub grid: Rgba,
    pub think: Rgba,
    pub explore: Rgba,
    pub run: Rgba,
    pub edit: Rgba,
    pub waiting: Rgba,
    pub output: Rgba,
    pub critical: Rgba,
    pub now_line: Rgba,
}

#[derive(Clone, Copy)]
pub struct AgentTheme {
    pub dark: bool,
    pub canvas: Rgba,
    pub text: Rgba,
    /// `--agent-text-muted` (`--desktop-sidebar-text-color`): the secondary
    /// ink of names and controls ([`Theme::ink_secondary`]).
    pub text_muted: Rgba,
    pub text_subtle: Rgba,
    /// Quiet facts at rest: timestamps, captions, labels, chevrons
    /// ([`Theme::ink_tertiary`]).
    pub text_meta: Rgba,
    /// `--agent-border` (`--po-border-strong`).
    pub border: Rgba,
    /// `--agent-border-subtle` (`--po-divider`).
    pub border_subtle: Rgba,
    pub control_surface: Rgba,
    pub composer_surface: Rgba,
    pub composer_border: Rgba,
    pub composer_border_focus: Rgba,
    pub composer_placeholder: Rgba,
    pub user_message_surface: Rgba,
    pub inline_code_surface: Rgba,
    pub row_hover: Rgba,
    pub tool_action: Rgba,
    pub tool_active: Rgba,
    /// One resting step line (glyph, verb, subject, folder context, facts,
    /// chevron) shares this single quiet tone so the row never mixes grays.
    pub tool_step: Rgba,
    /// Readable object text inside expanded tool detail surfaces.
    pub tool_subject: Rgba,
    /// Borderless quiet detail surface & inline step status tones.
    pub tool_card_surface: Rgba,
    pub tool_ok: Rgba,
    pub tool_bad: Rgba,
    pub code_surface: Rgba,
    /// `--agent-code-header-surface`: 30% of the control surface.
    pub code_header_surface: Rgba,
    pub empty_brand: Rgba,
    pub diff_added_text: Rgba,
    pub diff_removed_text: Rgba,
    pub blocking_surface: Rgba,
    pub blocking_border: Rgba,
    pub blocking_icon_surface: Rgba,
    pub blocking_icon: Rgba,
    pub accent: Rgba,
    pub action_disabled_text: Rgba,
    pub action_disabled_surface: Rgba,
    pub primary_hover: Rgba,
    /// `DotsLoader tone="neutral"` (`--po-text-muted`).
    pub loader: Rgba,
    /// `--agent-launcher-*` (history browser search and permission button).
    pub launcher_placeholder_surface: Rgba,
    pub launcher_placeholder_text: Rgba,
    pub launcher_focus_border: Rgba,
    /// Per-turn 4-lane timeline (`timeline-v2.html`).
    pub timeline: TurnTimelinePalette,
}

impl AgentTheme {
    pub fn new(t: &Theme) -> Self {
        let canvas = t.agent();
        let text = t.text;
        let text_muted = t.ink_secondary();
        let border_subtle = t.divider;
        let control_surface = t.chat_control;
        Self {
            dark: t.dark,
            canvas,
            text,
            text_muted,
            text_subtle: t.subtle,
            text_meta: t.ink_tertiary(),
            border: t.border_strong,
            border_subtle,
            control_surface,
            code_header_surface: crate::theme::alpha(control_surface, 0.3),
            // The composer shares the chat session's own ground (`canvas`) inside
            // its border across both light and dark themes.
            composer_surface: canvas,
            composer_border: if t.agent_stage {
                t.composer_edge
            } else {
                t.border
            },
            composer_border_focus: if t.agent_stage {
                t.composer_focus
            } else {
                t.border_strong
            },
            // The faint ink ([`Theme::ink_faint`]): clearly softer than the
            // controls around it, so an empty prompt recedes calmly.
            composer_placeholder: t.chat_placeholder,
            // Distinct neutral pill for the person's own sent messages so
            // self-authored turns stand out immediately from assistant prose
            // and quieter code/tool blocks across light and dark themes.
            user_message_surface: Self::user_bubble_surface(t, canvas),
            inline_code_surface: Self::chat_tint(t, canvas, text),
            row_hover: t.chat_row_hover,
            // Tool steps are quiet process logs beneath the conversation:
            // one uniform quiet gray across icon, verb, subject, and context
            // on resting step lines, and contained mini-terminal cards for
            // expanded commands.
            tool_action: t.chat_tool_action,
            tool_active: t.chat_tool_active,
            tool_step: t.ink_tertiary(),
            tool_subject: t.chat_tool_subject,
            tool_card_surface: Self::chat_tint(t, canvas, text),
            tool_ok: t.chat_tool_ok,
            tool_bad: t.chat_tool_bad,
            code_surface: Self::chat_tint(t, canvas, text),
            empty_brand: t.ink_tertiary(),
            diff_added_text: mix(t.success, text, 0.74),
            diff_removed_text: mix(t.danger, text, 0.72),
            // Asks & approvals: the one cleanly framed surface in a conversation,
            // because it waits for the user's decision.
            blocking_surface: t.panel_raised,
            blocking_border: alpha(text, if t.dark { 0.16 } else { 0.13 }),
            blocking_icon_surface: alpha(t.warning, 0.1),
            blocking_icon: mix(t.warning, text_muted, 0.62),
            accent: t.accent,
            action_disabled_text: mix(text_muted, t.subtle, if t.dark { 0.55 } else { 0.58 }),
            action_disabled_surface: alpha(text, if t.dark { 0.13 } else { 0.12 }),
            primary_hover: mix(text, canvas, 0.88),
            loader: t.muted,
            launcher_placeholder_surface: alpha(control_surface, 0.64),
            launcher_placeholder_text: t.ink_faint(),
            launcher_focus_border: mix(t.focus_ring, border_subtle, 0.58),
            timeline: TurnTimelinePalette {
                surface: Self::chat_tint(t, canvas, text),
                lane_track: alpha(text, if t.dark { 0.055 } else { 0.045 }),
                grid: alpha(text, 0.065),
                think: rgb(if t.dark { 0x5E5D59 } else { 0xB9B7B2 }),
                explore: rgb(if t.dark { 0x3987E5 } else { 0x2A78D6 }),
                run: rgb(if t.dark { 0xD95926 } else { 0xEB6834 }),
                edit: rgb(if t.dark { 0x199E70 } else { 0x1BAF7A }),
                waiting: rgb(if t.dark { 0xE2A538 } else { 0xD9941E }),
                output: rgb(if t.dark { 0x9A7AE6 } else { 0x7E57C2 }),
                critical: rgb(if t.dark { 0xE66767 } else { 0xC9473F }),
                now_line: alpha(text, 0.50),
            },
        }
    }

    /// The person's own sent messages: the theme's user bubble tint over the
    /// chat surface. The official theme washes its text colour over it
    /// (~-17–18/255 in light, ~+19–23/255 in dark), so user turns never wash
    /// out into the background.
    fn user_bubble_surface(t: &Theme, canvas: Rgba) -> Rgba {
        // user bubble tint laid over the surface hosting the chat.
        let bubble = t.user_bubble;
        mix(Rgba { a: 1., ..bubble }, canvas, bubble.a)
    }

    /// Whisper-quiet neutral tint in the sidebar's exact hue family so code
    /// blocks, inline code, and tool cards sit gently on the chat canvas
    /// without jumping out.
    fn chat_tint(t: &Theme, canvas: Rgba, text: Rgba) -> Rgba {
        let sidebar_step = ((t.sidebar.r - canvas.r).abs()
            + (t.sidebar.g - canvas.g).abs()
            + (t.sidebar.b - canvas.b).abs())
            / 3.;
        if t.agent_stage && !t.dark && sidebar_step >= 0.016 {
            // Light ADE sidebar is already softened by `with_agent_stage`
            // (`#F4F4F4` on Neutral, 6/255 below `#FAFAFA`), so reusing
            // `t.sidebar` gives one cohesive whisper-soft gray across the
            // whole window with zero darker/muddier shades.
            t.sidebar
        } else if t.agent_stage && t.dark && sidebar_step >= 0.030 {
            // Dark ADE sidebar sits ~10/255 above canvas (`#202020` on
            // `#161616`); pull gently toward canvas (`#1D1D1D`) so chat
            // surfaces sit slightly quieter than the sidebar.
            mix(t.sidebar, canvas, 0.68)
        } else {
            // Flat themes (`github` light, `newspaper`, warm/graphite dark) and
            // IDE side-chat (where `canvas == sidebar`): derive the same
            // whisper-soft ~6/255 neutral step from canvas and text.
            mix(text, canvas, if t.dark { 0.032 } else { 0.028 })
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/chat/unit/po_app/ui/theme.rs"]
mod unit_tests;

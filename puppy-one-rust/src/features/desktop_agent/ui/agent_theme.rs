//! Agent Chat theme contract (`desktop-agent/ui/styles/theme.css`): semantic
//! roles derived from the product theme. Chat lives in the right sidebar, so
//! `--agent-canvas` is `--po-surface-auxiliary`.
use crate::theme::{Theme, alpha, mix};
use gpui::Rgba;

#[derive(Clone, Copy)]
pub struct AgentTheme {
    pub canvas: Rgba,
    pub text: Rgba,
    /// `--agent-text-muted` (`--desktop-sidebar-text-color`).
    pub text_muted: Rgba,
    pub text_subtle: Rgba,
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
    pub row_hover: Rgba,
    pub tool_action: Rgba,
    pub tool_active: Rgba,
    /// One step line: the quiet glyph and the readable object.
    pub tool_glyph: Rgba,
    pub tool_subject: Rgba,
    pub evidence_rail: Rgba,
    pub code_surface: Rgba,
    /// `--agent-code-header-surface`: 30% of the control surface.
    pub code_header_surface: Rgba,
    pub table_header_surface: Rgba,
    pub table_alternate_surface: Rgba,
    pub markdown_disclosure_surface: Rgba,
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
}

impl AgentTheme {
    pub fn new(t: &Theme) -> Self {
        let canvas = t.agent();
        let text = t.text;
        let text_muted = t.sidebar_text;
        let border_subtle = t.divider;
        let control_surface = mix(t.header, t.panel_raised, 0.82);
        let ade_composer_edge = alpha(text, if t.dark { 0.26 } else { 0.42 });
        Self {
            canvas,
            text,
            text_muted,
            text_subtle: t.subtle,
            border: t.border_strong,
            border_subtle,
            control_surface,
            code_header_surface: crate::theme::alpha(control_surface, 0.3),
            // The composer shares the chat session's own ground (`canvas`) inside
            // its border, stronger while focused; sent prompts are borderless.
            // In the ADE View the chat leads, so the eye goes to the composer
            // first, then the person's own messages, and only then the sidebar's
            // selection: the darker edge at rest as while focused (the strong
            // border read too faint), and prompts clearly filled, a step above
            // the sidebar's selected row. The IDE View's side chat stays quiet.
            composer_surface: canvas,
            composer_border: if t.agent_stage {
                ade_composer_edge
            } else {
                t.border
            },
            composer_border_focus: if t.agent_stage {
                ade_composer_edge
            } else {
                t.border_strong
            },
            composer_placeholder: mix(text_muted, t.subtle, 0.52),
            user_message_surface: match (t.agent_stage, t.dark) {
                (true, true) => alpha(text, 0.10),
                (true, false) => alpha(text, 0.09),
                (false, true) => alpha(text, 0.04),
                (false, false) => alpha(text, 0.045),
            },
            row_hover: alpha(t.hover, 0.86),
            // Tool steps are quiet process logs beneath the conversation:
            // quiet icon, softly muted verb, and an even lighter subtle
            // command/subject on the right (all sharpening on hover).
            tool_action: mix(text_muted, t.subtle, 0.45),
            tool_active: mix(text, text_muted, 0.65),
            tool_glyph: t.subtle,
            tool_subject: t.subtle,
            evidence_rail: t.border_strong,
            code_surface: mix(control_surface, canvas, 0.88),
            table_header_surface: mix(control_surface, canvas, 0.76),
            table_alternate_surface: alpha(control_surface, 0.28),
            markdown_disclosure_surface: alpha(control_surface, 0.36),
            empty_brand: mix(t.subtle, canvas, 0.64),
            diff_added_text: mix(t.success, text, 0.74),
            diff_removed_text: mix(t.danger, text, 0.72),
            blocking_surface: mix(control_surface, canvas, 0.52),
            blocking_border: border_subtle,
            blocking_icon_surface: alpha(t.warning, 0.1),
            blocking_icon: mix(t.warning, text_muted, 0.62),
            accent: t.accent,
            action_disabled_text: t.text_disabled,
            action_disabled_surface: alpha(text, if t.dark { 0.075 } else { 0.055 }),
            primary_hover: mix(text, canvas, 0.88),
            loader: t.muted,
            launcher_placeholder_surface: alpha(control_surface, 0.64),
            launcher_placeholder_text: alpha(t.subtle, 0.82),
            launcher_focus_border: mix(t.focus_ring, border_subtle, 0.58),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AgentTheme;
    use crate::theme::pack_theme;

    #[test]
    fn composer_surface_matches_chat_canvas_across_polarities_and_views() {
        for agent_stage in [false, true] {
            let dark = pack_theme("default-neutral", true).with_agent_stage(agent_stage);
            let dark_agent = AgentTheme::new(&dark);
            assert_eq!(
                dark_agent.composer_surface,
                dark.agent(),
                "dark composer surface must match chat canvas (agent_stage={agent_stage})"
            );
            let dark_lum = (dark_agent.composer_surface.r
                + dark_agent.composer_surface.g
                + dark_agent.composer_surface.b)
                / 3.;
            assert!(
                dark_lum < 0.25,
                "dark composer surface must stay dark, got {:?}",
                dark_agent.composer_surface
            );

            let light = pack_theme("default-neutral", false).with_agent_stage(agent_stage);
            let light_agent = AgentTheme::new(&light);
            assert_eq!(
                light_agent.composer_surface,
                light.agent(),
                "light composer surface must match chat canvas (agent_stage={agent_stage})"
            );
            let light_lum = (light_agent.composer_surface.r
                + light_agent.composer_surface.g
                + light_agent.composer_surface.b)
                / 3.;
            assert!(
                light_lum > 0.85,
                "light composer surface must stay light, got {:?}",
                light_agent.composer_surface
            );
        }
    }
}

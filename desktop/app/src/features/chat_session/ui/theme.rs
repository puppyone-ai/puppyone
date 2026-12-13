//! Agent Chat theme contract (`desktop-agent/ui/styles/theme.css`): semantic
//! roles derived from the product theme. Chat lives in the right sidebar, so
//! `--agent-canvas` is `--po-surface-auxiliary`.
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
        let control_surface = mix(t.header, t.panel_raised, 0.82);
        let ade_composer_edge = alpha(text, if t.dark { 0.26 } else { 0.42 });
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
                ade_composer_edge
            } else {
                t.border
            },
            composer_border_focus: if t.agent_stage {
                ade_composer_edge
            } else {
                t.border_strong
            },
            // The faint ink ([`Theme::ink_faint`]): clearly softer than the
            // controls around it, so an empty prompt recedes calmly.
            composer_placeholder: t.ink_faint(),
            // Distinct neutral pill for the person's own sent messages so
            // self-authored turns stand out immediately from assistant prose
            // and quieter code/tool blocks across light and dark themes.
            user_message_surface: Self::user_bubble_surface(t, canvas, text),
            inline_code_surface: Self::chat_tint(t, canvas, text),
            row_hover: alpha(t.hover, 0.86),
            // Tool steps are quiet process logs beneath the conversation:
            // one uniform quiet gray across icon, verb, subject, and context
            // on resting step lines, and contained mini-terminal cards for
            // expanded commands.
            tool_action: mix(text_muted, t.subtle, 0.22),
            tool_active: mix(text, text_muted, 0.65),
            tool_step: t.ink_tertiary(),
            tool_subject: mix(text_muted, t.subtle, 0.58),
            tool_card_surface: Self::chat_tint(t, canvas, text),
            tool_ok: mix(t.success, text, 0.78),
            tool_bad: mix(t.danger, text, 0.78),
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

    /// Clearly legible neutral pill fill for the person's own sent messages
    /// (~-17–18/255 in light, ~+19–23/255 in dark), derived directly from the
    /// active theme's `text`/`canvas` hue family so user turns never wash out
    /// into the background.
    fn user_bubble_surface(t: &Theme, canvas: Rgba, text: Rgba) -> Rgba {
        mix(text, canvas, if t.dark { 0.10 } else { 0.085 })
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
mod unit_tests {
    use super::AgentTheme;
    use crate::theme::pack_theme;

    #[test]
    fn chat_tint_is_unified_and_matches_whisper_soft_sidebar_family() {
        let lum = |c: gpui::Rgba| (c.r + c.g + c.b) / 3.;
        // Light ADE Neutral reuses the softened sidebar material directly
        // (`#F4F4F4` on `#FAFAFA`), never darker than the sidebar.
        let light = pack_theme("default.neutral", false).with_agent_stage(true);
        let light_a = AgentTheme::new(&light);
        assert_eq!(light_a.inline_code_surface, light_a.code_surface);
        assert_eq!(light_a.tool_card_surface, light_a.code_surface);
        assert_eq!(light_a.code_surface, light.sidebar);
        let light_step = (lum(light_a.code_surface) - lum(light_a.canvas)).abs();
        assert!(
            light_step > 0.015 && light_step <= 0.030,
            "light ADE chat tint must stay whisper-soft: step={light_step:.4}"
        );

        // Dark ADE Neutral sits in the sidebar family, slightly quieter than sidebar.
        let dark = pack_theme("default.neutral", true).with_agent_stage(true);
        let dark_a = AgentTheme::new(&dark);
        assert_eq!(dark_a.inline_code_surface, dark_a.code_surface);
        assert_eq!(dark_a.tool_card_surface, dark_a.code_surface);
        let dark_step = (lum(dark_a.code_surface) - lum(dark_a.canvas)).abs();
        let dark_sidebar_step = (lum(dark.sidebar) - lum(dark.canvas)).abs();
        assert!(
            dark_step > 0.015 && dark_step < dark_sidebar_step,
            "dark ADE chat tint must sit gently between canvas and sidebar: tint_step={dark_step:.4} sidebar_step={dark_sidebar_step:.4}"
        );

        // Across all built-in theme packs and both ADE/IDE views, code/tool
        // tint stays unified, gently visible, and never harsh.
        for pack in [
            "default.neutral",
            "default.warm",
            "default.graphite",
            "default.github",
            "default.newspaper",
        ] {
            for dark in [false, true] {
                for agent_stage in [false, true] {
                    let t = pack_theme(pack, dark).with_agent_stage(agent_stage);
                    let a = AgentTheme::new(&t);
                    assert_eq!(a.inline_code_surface, a.code_surface);
                    assert_eq!(a.tool_card_surface, a.code_surface);
                    let step = (lum(a.code_surface) - lum(a.canvas)).abs();
                    assert!(
                        step > 0.015 && step < 0.045,
                        "tint out of whisper-soft band ({pack}, dark={dark}, agent_stage={agent_stage}): step={step:.4}"
                    );
                }
            }
        }
    }

    /// The chat's quiet inks are the ladder's: names and controls take the
    /// secondary ink, step lines and other quiet facts the tertiary one,
    /// placeholders the faint one, never a private grey near them.
    #[test]
    fn chat_inks_are_the_quiet_ink_ladder() {
        for pack in [
            "default.neutral",
            "default.warm",
            "default.graphite",
            "default.github",
            "default.newspaper",
        ] {
            for dark in [false, true] {
                for agent_stage in [false, true] {
                    let t = pack_theme(pack, dark).with_agent_stage(agent_stage);
                    let a = AgentTheme::new(&t);
                    let case = format!("{pack}, dark={dark}, agent_stage={agent_stage}");
                    assert_eq!(a.text_muted, t.ink_secondary(), "{case}");
                    assert_eq!(a.text_meta, t.ink_tertiary(), "{case}");
                    assert_eq!(a.tool_step, a.text_meta, "{case}");
                    assert_eq!(a.composer_placeholder, t.ink_faint(), "{case}");
                    assert_eq!(a.launcher_placeholder_text, t.ink_faint(), "{case}");
                }
            }
        }
    }

    #[test]
    fn user_message_surface_stands_clearly_apart_from_canvas_and_code_blocks() {
        let lum = |c: gpui::Rgba| (c.r + c.g + c.b) / 3.;
        for pack in [
            "default.neutral",
            "default.warm",
            "default.graphite",
            "default.github",
            "default.newspaper",
        ] {
            for dark in [false, true] {
                for agent_stage in [false, true] {
                    let t = pack_theme(pack, dark).with_agent_stage(agent_stage);
                    let a = AgentTheme::new(&t);
                    let bubble_step = (lum(a.user_message_surface) - lum(a.canvas)).abs();
                    let code_step = (lum(a.code_surface) - lum(a.canvas)).abs();
                    assert!(
                        (0.060..=0.110).contains(&bubble_step),
                        "user bubble must read clearly on canvas ({pack}, dark={dark}, agent_stage={agent_stage}): step={bubble_step:.4}"
                    );
                    assert!(
                        bubble_step > code_step + 0.020,
                        "user bubble must stand out more clearly than quiet code blocks ({pack}, dark={dark}, agent_stage={agent_stage}): bubble={bubble_step:.4} code={code_step:.4}"
                    );
                }
            }
        }
    }

    #[test]
    fn composer_surface_matches_chat_canvas_across_polarities_and_views() {
        let lum = |c: gpui::Rgba| (c.r + c.g + c.b) / 3.;
        for pack in [
            "default.neutral",
            "default.warm",
            "default.graphite",
            "default.github",
            "default.newspaper",
        ] {
            for agent_stage in [false, true] {
                let dark = pack_theme(pack, true).with_agent_stage(agent_stage);
                let dark_agent = AgentTheme::new(&dark);
                assert_eq!(
                    dark_agent.composer_surface,
                    dark.agent(),
                    "dark composer surface must match chat canvas ({pack}, agent_stage={agent_stage})"
                );
                let dark_lum = lum(dark_agent.composer_surface);
                assert!(
                    dark_lum < 0.25,
                    "dark composer surface must stay dark ({pack}, agent_stage={agent_stage}): lum={dark_lum:.4}"
                );

                let light = pack_theme(pack, false).with_agent_stage(agent_stage);
                let light_agent = AgentTheme::new(&light);
                assert_eq!(
                    light_agent.composer_surface,
                    light.agent(),
                    "light composer surface must match chat canvas ({pack}, agent_stage={agent_stage})"
                );
                let light_lum = lum(light_agent.composer_surface);
                assert!(
                    light_lum > 0.85,
                    "light composer surface must stay light ({pack}, agent_stage={agent_stage}): lum={light_lum:.4}"
                );
            }
        }
    }

    #[test]
    fn composer_placeholder_recedes_clearly_below_muted_controls() {
        // Inks may be translucent: judge them as laid over the composer.
        let lum = |c: gpui::Rgba, ground: gpui::Rgba| {
            let over = |x: f32, y: f32| x * c.a + y * (1. - c.a);
            (over(c.r, ground.r) + over(c.g, ground.g) + over(c.b, ground.b)) / 3.
        };
        for pack in [
            "default.neutral",
            "default.warm",
            "default.graphite",
            "default.github",
            "default.newspaper",
        ] {
            for dark in [false, true] {
                let t = pack_theme(pack, dark).with_agent_stage(true);
                let a = AgentTheme::new(&t);
                let ground = a.composer_surface;
                let canvas_lum = lum(ground, ground);
                let muted_dist = (lum(a.text_muted, ground) - canvas_lum).abs();
                let subtle_dist = (lum(a.text_subtle, ground) - canvas_lum).abs();
                let placeholder_dist = (lum(a.composer_placeholder, ground) - canvas_lum).abs();
                assert!(
                    placeholder_dist < subtle_dist && placeholder_dist < muted_dist * 0.65,
                    "placeholder must sit noticeably quieter than muted controls ({pack}, dark={dark}): placeholder={placeholder_dist:.4}, subtle={subtle_dist:.4}, muted={muted_dist:.4}"
                );
                assert!(
                    placeholder_dist > 0.14,
                    "placeholder must stay legible ({pack}, dark={dark}): placeholder={placeholder_dist:.4}"
                );
            }
        }
    }
}

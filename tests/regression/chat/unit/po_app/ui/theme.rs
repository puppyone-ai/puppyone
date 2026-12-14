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

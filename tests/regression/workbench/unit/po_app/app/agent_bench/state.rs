use super::*;
use crate::agent::contract::runtime::Runtime;

fn inst(runtime: Runtime, id: &'static str, label: &str) -> Installation {
    Installation {
        runtime,
        id,
        label: label.into(),
        executable: PathBuf::from(format!("/fixture/{id}")),
        chat: true,
    }
}

#[test]
fn remembered_agent_does_not_flash_fallback_while_scanning() {
    let mut selection = AgentSelection::default();
    selection.sync_preferences(&AgentRoutingPreferences::default().select_runtime(Some("codex")));

    let claude = inst(Runtime::from_static("claude"), "claude", "Claude Code");
    let codex = inst(Runtime::from_static("codex"), "codex", "Codex");
    let built_in = inst(
        Runtime::PUPPYONE,
        agents::BUILT_IN_AGENT_ID,
        agents::BUILT_IN_AGENT_LABEL,
    );

    // Partial scan: only Claude & Built-in discovered so far — stay on Codex.
    let while_scanning = selection
        .resolve_active(&[claude.clone(), built_in.clone()], &[], true, false)
        .unwrap();
    assert_eq!(while_scanning.id, "codex");

    // Complete scan with Codex found — resolves to detected Codex with zero jump.
    let settled = selection
        .resolve_active(
            &[claude.clone(), codex, built_in.clone()],
            &[],
            false,
            false,
        )
        .unwrap();
    assert_eq!(settled.id, "codex");

    // Complete scan where Codex is uninstalled — falls back cleanly to Claude.
    let uninstalled = selection
        .resolve_active(&[claude, built_in], &[], false, false)
        .unwrap();
    assert_eq!(uninstalled.id, "claude");
}

#[test]
fn explicit_choice_before_store_load_survives_hydration_and_normalizes_opencode() {
    let mut selection = AgentSelection::default();
    let runtime = selection.select_explicit("opencode", false);
    assert_eq!(runtime, "opencode-native");

    // Late preferences load with old "codex" must not clobber explicit pick.
    assert!(
        !selection
            .sync_preferences(&AgentRoutingPreferences::default().select_runtime(Some("codex")))
    );
    assert_eq!(selection.desired_runtime_id(), Some("opencode-native"));
    assert_eq!(
        selection.take_pending_persist().as_deref(),
        Some("opencode-native")
    );

    let opencode = inst(Runtime::from_static("opencode"), "opencode", "OpenCode");
    let codex = inst(Runtime::from_static("codex"), "codex", "Codex");
    let resolved = selection
        .resolve_active(&[codex, opencode], &[], false, false)
        .unwrap();
    assert_eq!(resolved.id, "opencode");
}

#[test]
fn hidden_remembered_agent_falls_back_even_while_scanning() {
    let mut selection = AgentSelection::default();
    selection.sync_preferences(&AgentRoutingPreferences::default().select_runtime(Some("codex")));
    let claude = inst(Runtime::from_static("claude"), "claude", "Claude Code");
    let resolved = selection
        .resolve_active(&[claude], &["codex".into()], true, false)
        .unwrap();
    assert_eq!(resolved.id, "claude");
}

#[test]
fn resolve_runtime_controls_uses_route_or_defaults_and_resets_incompatible_effort_on_model_switch()
{
    use crate::agent::contract::dto::{Capabilities, Mode};

    let inspection = RuntimeInspection {
        selected_runtime_id: Some("codex".into()),
        capabilities: Some(Capabilities {
            model_selection: true,
            mode_selection: true,
            ..Default::default()
        }),
        models: vec![
            Model {
                id: "gpt-5.4".into(),
                model: "gpt-5.4".into(),
                display_name: "GPT-5.4".into(),
                description: String::new(),
                is_default: true,
                provider_id: Some("openai".into()),
                variants: Some(vec!["low".into(), "medium".into(), "high".into()]),
                default_variant: Some("medium".into()),
                ..Default::default()
            },
            Model {
                id: "o3".into(),
                model: "o3".into(),
                display_name: "o3".into(),
                description: String::new(),
                is_default: false,
                provider_id: Some("openai".into()),
                variants: Some(vec!["high".into(), "xhigh".into()]),
                default_variant: Some("xhigh".into()),
                ..Default::default()
            },
        ],
        modes: Some(vec![
            Mode {
                id: "agent".into(),
                display_name: "Agent".into(),
                description: String::new(),
                is_default: true,
            },
            Mode {
                id: "plan".into(),
                display_name: "Plan".into(),
                description: String::new(),
                is_default: false,
            },
        ]),
        ..Default::default()
    };

    // Defaults resolve cleanly when no route is saved yet.
    let defaults = resolve_runtime_controls(&inspection, &AgentRoutePreference::default());
    assert_eq!(defaults.len(), 3);
    assert_eq!(defaults[0].value.as_deref(), Some("gpt-5.4"));
    assert_eq!(defaults[1].value.as_deref(), Some("medium"));
    assert_eq!(defaults[2].value.as_deref(), Some("agent"));

    // Switching to a model that does not offer "low" resets effort to its default_variant ("xhigh").
    let current = AgentRoutePreference {
        model_id: Some("gpt-5.4".into()),
        effort: Some("low".into()),
        mode: Some("plan".into()),
        ..Default::default()
    };
    let patch = route_patch_for_control(&inspection, &current, AgentSessionControlId::Model, "o3");
    let next = current.merged(&patch);
    assert_eq!(next.model_id.as_deref(), Some("o3"));
    assert_eq!(next.provider_id.as_deref(), Some("openai"));
    assert_eq!(next.effort.as_deref(), Some("xhigh"));
    assert_eq!(next.mode.as_deref(), Some("plan"));

    let updated = resolve_runtime_controls(&inspection, &next);
    assert_eq!(updated[0].value.as_deref(), Some("o3"));
    assert_eq!(updated[1].value.as_deref(), Some("xhigh"));
    assert_eq!(updated[2].value.as_deref(), Some("plan"));
}

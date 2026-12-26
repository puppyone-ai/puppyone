//! Shared presentation-domain unit tests (prompt mentions & backend routing).
use super::prompt_mentions::{
    PromptPart, agent_prompt_mention_text, is_agent_media_reference,
    normalize_agent_prompt_mentions, split_agent_prompt_mentions,
};
use crate::text;
use serde_json::json;
use std::collections::HashSet;

/// A contract type from its transport form.
fn typed<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).expect("a well-formed fixture")
}

#[test]
fn keeps_utf16_ranges_stable_and_presents_a_file_as_one_segment() {
    let prompt = "看一下 @SECURITY.md 然后总结";
    let start = text::len16(&prompt[..prompt.find("@SECURITY.md").expect("mention")]);
    let mentions = normalize_agent_prompt_mentions(
        prompt,
        &[typed(
            json!({ "referenceId": "ref-security", "start": start, "end": start + "@SECURITY.md".len() }),
        )],
        None,
    );
    assert_eq!(
        split_agent_prompt_mentions(prompt, &mentions),
        vec![
            PromptPart::Text("看一下 ".into()),
            PromptPart::Mention {
                text: "@SECURITY.md".into(),
                mention: mentions[0].clone()
            },
            PromptPart::Text(" 然后总结".into()),
        ]
    );
}

#[test]
fn drops_stale_overlapping_and_out_of_range_decorations() {
    let ids: HashSet<String> = ["ref-a", "ref-b", "ref-oob"]
        .iter()
        .map(|id| id.to_string())
        .collect();
    assert_eq!(
        normalize_agent_prompt_mentions(
            "@a.md @b.md",
            &[
                typed(json!({ "referenceId": "ref-a", "start": 0, "end": 5 })),
                typed(json!({ "referenceId": "ref-b", "start": 3, "end": 11 })),
                typed(json!({ "referenceId": "ref-oob", "start": 12, "end": 99 })),
            ],
            Some(&ids),
        ),
        vec![typed::<crate::agent::contract::dto::PromptMention>(
            json!({ "referenceId": "ref-a", "start": 0, "end": 5 })
        )]
    );
}

#[test]
fn sanitizes_control_characters_while_preserving_file_names() {
    assert_eq!(
        agent_prompt_mention_text(&typed(json!({
            "id": "external-notes", "kind": "staged-attachment", "displayName": "release\nnotes.md",
            "mime": "text/markdown", "size": 1, "status": "ready",
        }))),
        "@release notes.md"
    );
}

#[test]
fn uses_the_portable_workspace_relative_identity() {
    assert_eq!(
        agent_prompt_mention_text(&typed(json!({
            "id": "workspace-guides-notes", "kind": "workspace-entry", "entryType": "file",
            "relativePath": "docs/guides/notes.md", "displayName": "notes.md", "mime": "text/markdown",
            "size": 1, "status": "ready",
        }))),
        "@docs/guides/notes.md"
    );
}

#[test]
fn reserves_visual_cards_for_raster_images() {
    assert!(is_agent_media_reference(&typed(
        json!({ "displayName": "capture.png", "mime": "image/png" })
    )));
    assert!(!is_agent_media_reference(&typed(
        json!({ "displayName": "diagram.svg", "mime": "image/svg+xml" })
    )));
    assert!(is_agent_media_reference(&typed(
        json!({ "displayName": "photo.webp" })
    )));
    assert!(!is_agent_media_reference(&typed(
        json!({ "displayName": "notes.md", "mime": "text/markdown" })
    )));
    assert!(!is_agent_media_reference(&typed(json!({
        "kind": "workspace-entry", "entryType": "directory", "displayName": "assets.png", "mime": "inode/directory",
    }))));
}

/// `preserves registry-provided Agent products without provider-specific UI
/// filtering`; `shows only locally selected and still-installed Coding
/// Agents`.
#[test]
fn runtime_lists_keep_the_registry_and_drop_uninstalled_or_hidden_agents() {
    use super::backend_routing::{
        list_agent_runtimes, list_enabled_agent_runtimes, list_visible_agent_runtimes,
    };
    use crate::agent::contract::dto::RuntimeInspection;
    let entry = |id: &str, name: &str, status: &str| {
        json!({
            "descriptor": { "id": id, "displayName": name },
            "readiness": { "runtimeId": id, "provider": id, "status": status, "code": "READY",
                "version": "1.0.0", "minimumVersion": null, "message": "Ready" },
        })
    };
    let inspection = |runtimes: Vec<serde_json::Value>| -> RuntimeInspection {
        typed(json!({
            "runtimes": runtimes, "readiness": null, "account": null, "models": [],
            "capabilities": null, "warnings": [],
        }))
    };
    let names = |entries: Vec<crate::agent::contract::dto::RuntimeCatalogEntry>| {
        entries
            .into_iter()
            .map(|e| e.descriptor.display_name)
            .collect::<Vec<_>>()
    };
    let registry = inspection(vec![
        entry("custom-agent", "Custom Agent", "ready"),
        entry("codex", "Codex", "ready"),
        entry("claude", "Claude Agent", "ready"),
        entry("opencode-native", "OpenCode", "ready"),
        entry("cursor", "Cursor Agent", "ready"),
    ]);
    assert_eq!(
        names(list_agent_runtimes(Some(&registry))),
        [
            "Custom Agent",
            "Codex",
            "Claude Agent",
            "OpenCode",
            "Cursor Agent"
        ]
    );
    let local = inspection(vec![
        entry("codex", "Codex", "ready"),
        entry("claude", "Claude Agent", "ready"),
        entry("opencode-native", "OpenCode", "ready"),
        entry("cursor", "Cursor Agent", "not-installed"),
    ]);
    let enabled = ["claude", "opencode-native", "cursor"].map(String::from);
    assert_eq!(
        names(list_enabled_agent_runtimes(Some(&local), Some(&enabled))),
        ["Claude Agent", "OpenCode"]
    );
    assert_eq!(
        names(list_visible_agent_runtimes(
            Some(&local),
            &["claude".to_string()]
        )),
        ["Codex", "OpenCode"]
    );
}

#[test]
fn a_failed_turn_gives_its_reason_on_any_computer() {
    use super::error_presentation::{TurnEndingPresentation, present_turn_ending};
    crate::localization::set_current("en");
    let failed = present_turn_ending(
        "failed",
        Some("Codex is disconnected."),
        Some("Unavailable"),
    );
    assert_eq!(
        failed,
        TurnEndingPresentation {
            heading: "This reply couldn't finish.".into(),
            description: Some("Codex is disconnected.".into()),
            diagnostics: vec!["Diagnostics: Unavailable".into()],
        }
    );
    assert_eq!(
        failed.line(),
        "This reply couldn't finish. Codex is disconnected."
    );
    let silent = present_turn_ending("failed", Some("  "), None);
    assert_eq!(silent.description.as_deref(), Some("No reason was given."));
    assert!(silent.diagnostics.is_empty());
    let unconfirmed = present_turn_ending("outcome_unknown", None, Some("outcome_unknown"));
    assert!(
        unconfirmed
            .heading
            .starts_with("The result needs confirmation")
    );
    assert_eq!(
        unconfirmed.description.as_deref(),
        Some("Diagnostics: outcome_unknown")
    );
    crate::localization::set_current("zh-Hans");
    let zh = present_turn_ending("failed", Some("Codex 已断开。"), Some("Unavailable"));
    assert_eq!(zh.line(), "这次回复没能完成。Codex 已断开。");
    assert_eq!(
        present_turn_ending("failed", None, None)
            .description
            .as_deref(),
        Some("没有给出原因。")
    );
    crate::localization::set_current("en");
}

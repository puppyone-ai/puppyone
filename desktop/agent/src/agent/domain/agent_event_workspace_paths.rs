//! `domain/agent-event-workspace-paths.mjs`: runtime harnesses may report
//! absolute host paths while the public Agent event contract is
//! workspace-relative. Normalize that protocol difference at the Main-owned
//! session boundary so Renderer projections and persisted replay records
//! never need to infer filesystem identity.
use crate::agent::contract::js;
use crate::agent::contract::types::AgentEventView;
use crate::platform::paths;
use crate::text;
use serde_json::{Map, Value};
use std::path::Path;

const ACTIVITY_EVENT_TYPES: &[&str] = &[
    "tool.started",
    "tool.progress",
    "tool.completed",
    "file.change.updated",
    "provider.activity",
];
const PATH_KEYS: &[&str] = &["path", "file", "filepath", "file_path", "filePath"];

/// `normalizeAgentEventWorkspacePaths(event, workspaceRoot)`.
pub fn normalize_agent_event_workspace_paths(event: &Value, workspace_root: &str) -> Value {
    if !ACTIVITY_EVENT_TYPES.contains(&event.event_type()) {
        return event.clone();
    }
    let Some(payload) = event.get("payload").filter(|p| p.is_object()) else {
        return event.clone();
    };
    if !paths::is_absolute(workspace_root) {
        return event.clone();
    }
    let mut replacements: Vec<(String, String)> = Vec::new();
    let mut payload = normalize_activity_payload(payload, workspace_root, &mut replacements);
    for key in ["label", "title", "summary"] {
        if let Some(Value::String(text)) = payload.get(key) {
            let replaced = replace_path_mentions(text, &replacements);
            payload[key] = Value::String(replaced);
        }
    }
    js::with(event, "payload", payload)
}

/// `normalizeAgentWorkspaceEventPath(workspaceRoot, candidate)`.
pub fn normalize_agent_workspace_event_path(
    workspace_root: &str,
    candidate: &str,
) -> Option<String> {
    if !paths::is_absolute(workspace_root)
        || text::trim(candidate).is_empty()
        || candidate.contains("://")
    {
        return None;
    }
    let root = paths::normalize(Path::new(workspace_root));
    let resolved = paths::resolve(&root, candidate);
    let relative = resolved.strip_prefix(&root).ok()?;
    if relative.as_os_str().is_empty() {
        return None;
    }
    Some(
        relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

fn normalize_activity_payload(
    payload: &Value,
    root: &str,
    replacements: &mut Vec<(String, String)>,
) -> Value {
    let mut next = normalize_path_fields(payload, root, replacements);
    if let Some(input) = next.get("input").filter(|v| v.is_object()).cloned() {
        let mut input = normalize_path_fields(&input, root, replacements);
        if let Some(changes) = input.get("changes").and_then(Value::as_array).cloned() {
            input["changes"] = Value::Array(normalize_changes(&changes, root, replacements));
        }
        next["input"] = input;
    }
    if let Some(changes) = next.get("changes").and_then(Value::as_array).cloned() {
        next["changes"] = Value::Array(normalize_changes(&changes, root, replacements));
    }
    if let Some(locations) = next.get("locations").and_then(Value::as_array).cloned() {
        next["locations"] = Value::Array(
            locations
                .iter()
                .filter(|l| l.is_object())
                .map(|location| normalize_path_fields(location, root, replacements))
                .filter(|normalized| normalized.get("path").is_some_and(Value::is_string))
                .collect(),
        );
    }
    // Query results name files as whole preview lines; only those inside the
    // workspace stay navigable, and their lines show the relative form.
    if let Some(output_paths) = next.get("outputPaths").and_then(Value::as_array).cloned() {
        next["outputPaths"] = Value::Array(
            output_paths
                .iter()
                .take(80)
                .filter_map(Value::as_str)
                .filter_map(|candidate| {
                    let normalized = normalize_agent_workspace_event_path(root, candidate)?;
                    set_replacement(replacements, candidate.to_string(), normalized.clone());
                    Some(Value::from(normalized))
                })
                .collect(),
        );
        if let Some(Value::String(preview)) = next.get("outputPreview") {
            let rewritten = preview
                .split('\n')
                .map(|line| {
                    replacements
                        .iter()
                        .find(|(original, _)| original == line)
                        .map_or(line, |(_, normalized)| normalized.as_str())
                })
                .collect::<Vec<_>>()
                .join("\n");
            next["outputPreview"] = Value::String(rewritten);
        }
    }
    next
}

fn normalize_changes(
    changes: &[Value],
    root: &str,
    replacements: &mut Vec<(String, String)>,
) -> Vec<Value> {
    changes
        .iter()
        .take(100)
        .filter(|c| c.is_object())
        .map(|change| normalize_path_fields(change, root, replacements))
        .filter(|normalized| {
            PATH_KEYS
                .iter()
                .any(|key| normalized.get(*key).is_some_and(Value::is_string))
        })
        .collect()
}

fn normalize_path_fields(
    value: &Value,
    root: &str,
    replacements: &mut Vec<(String, String)>,
) -> Value {
    let mut next: Map<String, Value> = value.as_object().cloned().unwrap_or_default();
    for key in PATH_KEYS {
        let Some(original) = next.get(*key).and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        match normalize_agent_workspace_event_path(root, &original) {
            None => {
                next.shift_remove(*key);
                let base = Path::new(&original)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "file".into());
                set_replacement(replacements, original, base);
            }
            Some(normalized) => {
                next.insert((*key).into(), Value::from(normalized.as_str()));
                if original != normalized {
                    set_replacement(replacements, original, normalized);
                }
            }
        }
    }
    Value::Object(next)
}

/// `replacements.set(original, normalized)` on an insertion-ordered map.
fn set_replacement(replacements: &mut Vec<(String, String)>, original: String, normalized: String) {
    match replacements.iter_mut().find(|(key, _)| *key == original) {
        Some(entry) => entry.1 = normalized,
        None => replacements.push((original, normalized)),
    }
}

fn replace_path_mentions(value: &str, replacements: &[(String, String)]) -> String {
    let mut next = value.to_string();
    for (original, normalized) in replacements {
        if !original.is_empty() {
            next = next.replace(original.as_str(), normalized);
        }
    }
    next
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;
    use serde_json::json;

    #[test]
    fn absolute_paths_become_workspace_relative() {
        assert_eq!(
            normalize_agent_workspace_event_path("/w", "/w/a/b.md").as_deref(),
            Some("a/b.md")
        );
        assert_eq!(
            normalize_agent_workspace_event_path("/w", "a/../b.md").as_deref(),
            Some("b.md")
        );
        assert_eq!(
            normalize_agent_workspace_event_path("/w", "/other/b.md"),
            None
        );
        assert_eq!(normalize_agent_workspace_event_path("/w", "/w"), None);
        let event = json!({"type": "tool.completed", "payload": {
            "path": "/w/a.md", "label": "Edit /w/a.md and /etc/passwd", "input": {"file_path": "/etc/passwd"},
        }});
        let normalized = normalize_agent_event_workspace_paths(&event, "/w");
        assert_eq!(normalized["payload"]["path"], "a.md");
        assert_eq!(normalized["payload"]["label"], "Edit a.md and passwd");
        assert!(normalized["payload"]["input"].get("file_path").is_none());
    }

    /// `normalizes reported query links and never grants navigation outside
    /// the workspace`.
    #[test]
    fn query_links_become_workspace_relative_and_outside_links_are_dropped() {
        let event = json!({"type": "tool.completed", "payload": {
            "outputPreview": "/project/src/a.ts\n/outside/private.ts\n[1 result limit reached]",
            "outputPaths": ["/project/src/a.ts", "/outside/private.ts", "../outside.ts", 7],
        }});
        assert_eq!(
            normalize_agent_event_workspace_paths(&event, "/project")["payload"],
            json!({
                "outputPreview": "src/a.ts\n/outside/private.ts\n[1 result limit reached]",
                "outputPaths": ["src/a.ts"],
            })
        );
        let relative = json!({"type": "tool.completed", "payload": {
            "outputPreview": "src/a.ts", "outputPaths": ["src/a.ts"],
        }});
        assert_eq!(
            normalize_agent_event_workspace_paths(&relative, "/project")["payload"],
            relative["payload"]
        );
        let many: Vec<String> = (0..120).map(|index| format!("f-{index}.ts")).collect();
        let bounded = json!({"type": "tool.completed", "payload": {"outputPaths": many}});
        assert_eq!(
            normalize_agent_event_workspace_paths(&bounded, "/project")["payload"]["outputPaths"]
                .as_array()
                .unwrap()
                .len(),
            80
        );
    }
}

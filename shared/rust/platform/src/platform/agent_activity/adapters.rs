//! Port of `terminal-agent/activity/adapters/*` and `normalize-tool-event.mjs`:
//! each provider's event names become phases, tool names become operations
//! and projected path fields become candidate targets.
use super::{Access, Operation, Phase, limits, projector::Projected};
use serde_json::Value;
use std::borrow::Cow;
use std::sync::{OnceLock, RwLock};

/// Provider-declared activity hook event mapping registered by the composition root.
#[derive(Clone, Copy, Debug)]
pub struct ActivityAdapterSpec {
    pub provider_id: &'static str,
    pub display_name: &'static str,
    /// Lowercased hook event names mapped to activity phases.
    pub phase_events: &'static [(&'static str, Phase)],
    /// Lowercased hook event names that terminate the provider's active session.
    pub session_end_events: &'static [&'static str],
}

static REGISTERED_ADAPTERS: RwLock<Vec<ActivityAdapterSpec>> = RwLock::new(Vec::new());
static DEFAULT_ADAPTER_LOADER: OnceLock<fn() -> Vec<ActivityAdapterSpec>> = OnceLock::new();

/// Installs the composition root's lazy loader for built-in activity adapters.
pub fn install_default_adapter_loader(loader: fn() -> Vec<ActivityAdapterSpec>) {
    let _ = DEFAULT_ADAPTER_LOADER.set(loader);
}

fn ensure_loaded() {
    let empty = REGISTERED_ADAPTERS
        .read()
        .map(|g| g.is_empty())
        .unwrap_or(true);
    if !empty {
        return;
    }
    if let Some(loader) = DEFAULT_ADAPTER_LOADER.get() {
        let specs = loader();
        if let Ok(mut guard) = REGISTERED_ADAPTERS.write()
            && guard.is_empty()
        {
            *guard = specs;
        }
    }
}

/// Replaces the registered activity adapters (called by the composition root or tests).
pub fn register_adapters(specs: Vec<ActivityAdapterSpec>) {
    if let Ok(mut guard) = REGISTERED_ADAPTERS.write() {
        *guard = specs;
    }
}

/// Returns all registered activity adapters in registration order.
pub fn adapters() -> Vec<ActivityAdapterSpec> {
    ensure_loaded();
    REGISTERED_ADAPTERS
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn known(provider: &str) -> bool {
    adapters().iter().any(|spec| spec.provider_id == provider)
}
/// `PROVIDER_LABELS` (`desktop-agent-presence/agentActivity.ts`).
pub fn label(provider: &str) -> Cow<'static, str> {
    adapters()
        .into_iter()
        .find(|spec| spec.provider_id == provider)
        .map(|spec| Cow::Borrowed(spec.display_name))
        .unwrap_or_else(|| Cow::Owned(provider.to_owned()))
}

/// A candidate target before workspace containment.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceTarget {
    pub path: String,
    pub access: Access,
}
/// `NormalizedAgentActivitySourceEvent`.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceEvent {
    pub provider_id: String,
    pub terminal_session_id: String,
    pub source_session_id: Option<String>,
    pub native_turn_id: Option<String>,
    pub native_tool_call_id: String,
    pub native_tool_name: String,
    pub phase: Phase,
    pub operation: Operation,
    pub cwd: String,
    pub targets: Vec<SourceTarget>,
    pub occurred_at: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Normalized {
    /// The provider's session ended: its open claims are cancelled.
    SessionEnded {
        source_session_id: Option<String>,
    },
    Event(SourceEvent),
}

fn phase(spec: &ActivityAdapterSpec, event: &str) -> Option<Phase> {
    let event = event.to_lowercase();
    spec.phase_events
        .iter()
        .find(|(name, _)| *name == event)
        .map(|(_, p)| *p)
}
fn session_end(spec: &ActivityAdapterSpec, event: &str) -> bool {
    let event = event.to_lowercase();
    spec.session_end_events.iter().any(|name| *name == event)
}

/// The adapter's `normalize(payload, context)`; `None` for an unknown
/// provider or an event that is not a tool phase.
pub fn normalize(
    provider: &str,
    payload: &Projected,
    terminal_session_id: &str,
    occurred_at: u64,
) -> Option<Normalized> {
    let spec = adapters()
        .into_iter()
        .find(|entry| entry.provider_id == provider)?;
    if session_end(&spec, &payload.event_name) {
        return Some(Normalized::SessionEnded {
            source_session_id: payload.session_id.clone(),
        });
    }
    let phase = phase(&spec, &payload.event_name)?;
    let classified = classify(&payload.tool_name);
    let operation = if classified == Operation::Command
        && matches!(payload.input.get("read_paths"), Some(Value::Array(_)))
    {
        Operation::Read
    } else {
        classified
    };
    let targets = match operation {
        Operation::Command | Operation::Subagent | Operation::Tool => vec![],
        _ => targets(payload, operation),
    };
    Some(Normalized::Event(SourceEvent {
        provider_id: provider.into(),
        terminal_session_id: terminal_session_id.into(),
        source_session_id: payload.session_id.clone(),
        native_turn_id: payload.turn_id.clone(),
        native_tool_call_id: payload.tool_call_id.clone(),
        native_tool_name: payload.tool_name.clone(),
        phase,
        operation,
        cwd: payload.cwd.clone(),
        targets,
        occurred_at,
    }))
}

/// `DEFAULT_TOOL_GROUPS`, first match wins; anything else is a plain tool.
pub fn classify(tool: &str) -> Operation {
    use std::sync::OnceLock;
    static GROUPS: OnceLock<Vec<(Operation, regex::Regex)>> = OnceLock::new();
    let groups = GROUPS.get_or_init(|| {
        [
            (
                Operation::Command,
                r"^(?:bash|shell|terminal|exec|exec_command)$",
            ),
            (
                Operation::Subagent,
                r"^(?:agent|task|delegate_task|spawn_agent)$",
            ),
            (
                Operation::Delete,
                r"(?:delete|remove|unlink).*(?:file|path)|^(?:delete_file|remove_file)$",
            ),
            (
                Operation::Move,
                r"(?:move|rename).*(?:file|path)|^(?:move_file|rename_file)$",
            ),
            (
                Operation::Write,
                r"(?:write|edit|patch|replace|create|save|apply_patch)",
            ),
            (Operation::Search, r"(?:grep|glob|search|find|list_files)"),
            (Operation::Read, r"(?:read|view|open|get).*(?:file|path)?"),
        ]
        .into_iter()
        .map(|(op, pattern)| (op, regex::Regex::new(pattern).unwrap()))
        .collect()
    });
    let name = tool.to_lowercase();
    groups
        .iter()
        .find(|(_, pattern)| pattern.is_match(&name))
        .map_or(Operation::Tool, |(op, _)| *op)
}

/// `createTargets`: every projected path, deduplicated by path and access.
fn targets(payload: &Projected, operation: Operation) -> Vec<SourceTarget> {
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for (key, item) in &payload.input {
        let candidates: Vec<&str> = match item {
            Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
            other => other.as_str().into_iter().collect(),
        };
        for path in candidates {
            let access = access(operation, key);
            if seen.insert((path.to_owned(), access)) {
                result.push(SourceTarget {
                    path: path.into(),
                    access,
                });
            }
        }
    }
    result.truncate(limits::TARGETS_PER_ACTIVITY);
    result
}
fn access(operation: Operation, key: &str) -> Access {
    match operation {
        Operation::Read => Access::Read,
        Operation::Search => Access::Search,
        Operation::Delete => Access::Delete,
        Operation::Move if matches!(key, "source_path" | "old_path" | "from") => Access::MoveFrom,
        Operation::Move => Access::MoveTo,
        _ => Access::Write,
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/unit/po_platform/agent_activity/adapters_tests.rs"]
pub(super) mod unit_tests;

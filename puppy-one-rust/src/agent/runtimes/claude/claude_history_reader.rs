//! `runtimes/claude/claude-history-reader.mjs`.
use super::claude_agent_sdk::{ClaudeSdk, SessionMessagesOptions};
use super::claude_events::normalize_claude_history_typed;
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::runtime::agent_history_read_result::{
    HistoryCoverageKind, HistoryCoverageReason, TypedHistoryReadResult,
};

/// Maximum number of native transcript messages retained when hydrating a
/// Claude Code session (newest tail is kept when a session exceeds this bound).
pub const CLAUDE_HISTORY_READ_LIMIT: usize = 1_000;

/// Typed native Claude history read returning [`TypedHistoryReadResult`].
pub async fn read_claude_history_typed(
    sdk: &dyn ClaudeSdk,
    workspace_root: &str,
    provider_session_id: Option<&str>,
) -> AgentResult<TypedHistoryReadResult> {
    let session_id = provider_session_id.unwrap_or("");
    let messages = sdk
        .get_session_messages(
            session_id,
            SessionMessagesOptions {
                dir: Some(workspace_root.to_string()),
                limit: None,
                offset: None,
                include_system_messages: false,
            },
        )
        .await?;
    let partial = messages.len() > CLAUDE_HISTORY_READ_LIMIT;
    let window = if partial {
        &messages[messages.len() - CLAUDE_HISTORY_READ_LIMIT..]
    } else {
        messages.as_slice()
    };
    TypedHistoryReadResult::new(
        provider_session_id,
        normalize_claude_history_typed(window, session_id),
        if partial {
            HistoryCoverageKind::Partial
        } else {
            HistoryCoverageKind::Complete
        },
        partial.then_some(HistoryCoverageReason::ReadLimit),
    )
}

/// `readClaudeHistory({ sdk, workspaceRoot, providerSessionId })`.
pub async fn read_claude_history(
    sdk: &dyn ClaudeSdk,
    workspace_root: &str,
    provider_session_id: Option<&str>,
) -> AgentResult<serde_json::Value> {
    Ok(
        read_claude_history_typed(sdk, workspace_root, provider_session_id)
            .await?
            .to_value(),
    )
}

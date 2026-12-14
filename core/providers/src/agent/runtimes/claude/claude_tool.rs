//! `connections/tools/claude-tool.mjs`.
use super::spec::DISPLAY_NAME as CLAUDE_DISPLAY_NAME;
use crate::agent::tooling::connections::probes::versioned_local_agent_probe::probe_versioned_local_agent;
use crate::agent::tooling::connections::tools::local_agent_tool_registry::LocalAgentToolDescriptor;
use std::rc::Rc;

/// `CLAUDE_LOCAL_TOOL`.
pub fn claude_local_tool() -> LocalAgentToolDescriptor {
    LocalAgentToolDescriptor {
        id: "claude".into(),
        installation_id: Some("claude".into()),
        display_name: CLAUDE_DISPLAY_NAME.into(),
        executable_names: None,
        probe: Some(Rc::new(|request| {
            Box::pin(async move {
                Ok(probe_versioned_local_agent(
                    request.candidate.as_ref(),
                    "claude",
                    CLAUDE_DISPLAY_NAME,
                    &request.env,
                    Some(request.signal),
                )
                .await)
            })
        })),
        unavailable_message:
            "Claude Code terminal sessions are launched only from a verified local installation."
                .into(),
    }
}

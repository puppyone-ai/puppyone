//! `ui/agentErrorPresentation.ts`.
use crate::agent::contract::session_port::ErrorDescriptor;
use crate::localization::{Arg, bidi_isolate, t, tf};

/// `AgentErrorPresentation`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentErrorPresentation {
    pub summary: String,
    pub detail: Option<String>,
}

/// `presentAgentError(error, t)`: an `AgentErrorDescriptor`.
pub fn present_agent_error(error: Option<&ErrorDescriptor>) -> Option<AgentErrorPresentation> {
    let error = error?;
    let code = if error.code.is_empty() {
        "unknown"
    } else {
        error.code.as_str()
    };
    let mut params: Vec<(String, Arg)> = error
        .params
        .iter()
        .map(|(key, value)| (key.clone(), Arg::Text(bidi_isolate(value))))
        .collect();
    if code == "runtime-exited" && !params.iter().any(|(key, _)| key == "runtime") {
        params.push(("runtime".into(), Arg::Text(bidi_isolate(t("agent.name")))));
    }
    let args: Vec<(&str, Arg)> = params
        .iter()
        .map(|(key, arg)| (key.as_str(), arg.clone()))
        .collect();
    Some(AgentErrorPresentation {
        summary: tf(&format!("agent.error.{code}"), &args),
        detail: error.detail.clone().filter(|d| !d.is_empty()),
    })
}

/// What a chat says about a last turn that ended `ending` (`failed`,
/// `conflict` or `outcome_unknown`; see `SessionStatus::exceptional_state`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnEndingPresentation {
    pub heading: String,
    pub description: Option<String>,
    /// Lines for whoever looks into it, behind a diagnostics toggle.
    pub diagnostics: Vec<String>,
}

impl TurnEndingPresentation {
    /// The heading and what went wrong as one line, for a screen with no
    /// diagnostics toggle (the phones).
    pub fn line(&self) -> String {
        match self.description.as_deref() {
            // Chinese and Japanese sentences run on without a space.
            Some(description) if self.heading.ends_with(['。', '！', '？']) => {
                format!("{}{description}", self.heading)
            }
            Some(description) => format!("{} {description}", self.heading),
            None => self.heading.clone(),
        }
    }
}

/// A failed turn says so in words true on any computer and gives its
/// `reason` (the Agent's own sentence, or the Server's when the turn never
/// reached the Agent); its `code` stays in the diagnostics, for whoever
/// looks into it. Other endings keep their own sentence and code.
pub fn present_turn_ending(
    ending: &str,
    reason: Option<&str>,
    code: Option<&str>,
) -> TurnEndingPresentation {
    let code_line = code.map(|code| format!("{}: {code}", t("agent.header.diagnostics")));
    if ending != "failed" {
        return TurnEndingPresentation {
            heading: t(&format!("cloud.agent.{ending}")).to_owned(),
            description: code_line,
            diagnostics: Vec::new(),
        };
    }
    let reason = reason.map(str::trim).filter(|reason| !reason.is_empty());
    TurnEndingPresentation {
        heading: t("agent.turn.failed").to_owned(),
        description: Some(
            reason
                .map(str::to_owned)
                .unwrap_or_else(|| t("agent.turn.failedNoReason").to_owned()),
        ),
        diagnostics: code_line.into_iter().collect(),
    }
}

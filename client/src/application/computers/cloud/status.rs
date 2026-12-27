//! The one line under a cloud chat's composer that says what the chosen CLI
//! waits on: the computer getting ready, its sign-in, or why it failed. It
//! disappears once the CLI runs on that computer. Desktop draws it under its
//! composer; the phone apps show the same words.
use super::agents::{ComputerAgents, Readiness};
use super::catalog::{account_name, agent_label};
use crate::localization::{Arg, t, tf};

/// How the row's leading mark reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    /// Something is running: a spinner.
    Busy,
    /// Waiting on the person: no mark.
    Waiting,
    /// It failed: a red dot.
    Failed,
}

/// A button at the row's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusAction {
    /// Open the CLI's sign-in in a terminal on the computer.
    SignIn {
        label: String,
    },
    /// Ask the computer's Server again (after signing in elsewhere).
    CheckAgain,
    Retry,
}

/// What the status row shows for one CLI on one cloud computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusRow {
    pub agent: String,
    pub tone: StatusTone,
    pub text: String,
    /// Quiet trailing note (`Your message sends when it's ready`).
    pub hint: Option<String>,
    pub actions: Vec<StatusAction>,
}

/// The row for `project_id`'s chosen CLI, or `None` for the hosted Agent.
/// `computer` names the cloud computer; `auto_send` says a sent message
/// waits for the CLI.
pub fn status_row(
    agents: &ComputerAgents,
    project_id: &str,
    computer: &str,
    auto_send: bool,
) -> Option<StatusRow> {
    let agent = agents.selected_agent(project_id)?;
    status_row_for(agents, project_id, &agent, computer, auto_send)
}

/// The row for `agent` (a chat of one CLI asks for its own, whichever the
/// computer's picker has chosen), or `None` when there is nothing to say.
pub fn status_row_for(
    agents: &ComputerAgents,
    project_id: &str,
    agent: &str,
    computer: &str,
    auto_send: bool,
) -> Option<StatusRow> {
    let agent = &super::catalog::cloud_agent(agent).unwrap_or_else(|| agent.to_owned());
    let args = |extra: Option<(&'static str, String)>| -> Vec<(&'static str, Arg)> {
        let mut args = vec![
            ("agent", Arg::Text(agent_label(agent))),
            ("computer", Arg::Text(computer.to_owned())),
            ("account", Arg::Text(account_name(agent))),
        ];
        args.extend(extra.map(|(k, v)| (k, Arg::Text(v))));
        args
    };
    let say = |key: &str| tf(key, &args(None));
    let row = |tone, text: String, actions| StatusRow {
        agent: agent.to_owned(),
        tone,
        text,
        hint: None,
        actions,
    };
    let sign_in = || StatusAction::SignIn {
        label: say("cloud.agentCompute.signIn"),
    };
    let requested = agents
        .project(project_id)
        .is_some_and(|p| p.sign_in_requested.as_deref() == Some(agent));
    Some(match agents.readiness(project_id, agent) {
        Readiness::Unknown | Readiness::Ready | Readiness::Unsupported => return None,
        Readiness::Preparing => StatusRow {
            hint: if requested {
                Some(t("cloud.computer.status.thenSignIn").to_owned())
            } else if auto_send {
                Some(t("cloud.agentCompute.status.thenSend").to_owned())
            } else {
                None
            },
            ..row(
                StatusTone::Busy,
                say("cloud.agentCompute.status.preparing"),
                vec![],
            )
        },
        Readiness::NeedsSignIn => row(
            StatusTone::Waiting,
            say("cloud.agentCompute.status.needsSignIn"),
            vec![sign_in(), StatusAction::CheckAgain],
        ),
        Readiness::SigningIn => row(
            StatusTone::Waiting,
            say("cloud.computer.status.signingIn"),
            vec![StatusAction::CheckAgain],
        ),
        Readiness::NoServer => row(
            StatusTone::Failed,
            t("cloud.computer.noHost").to_owned(),
            vec![StatusAction::CheckAgain],
        ),
        Readiness::Failed(reason) => row(
            StatusTone::Failed,
            tf(
                "cloud.agentCompute.status.failed",
                &args(Some(("reason", reason))),
            ),
            vec![StatusAction::Retry],
        ),
    })
}

//! The one line under a cloud chat's composer that says what the chosen CLI
//! is waiting on: getting ready, the sign-in code, or why it failed. It
//! disappears once the CLI is signed in on that computer. Desktop draws it
//! under its composer; the phone apps show the same words.

use super::super::cli::cli_label;
use super::PersonalAgents;
use super::readiness::{CloudCliReadiness, cli_account_name, cloud_cli_readiness};
use super::state::PersonalVmState;
use crate::localization::{Arg, t, tf};
use crate::workspace::cloud::agent_compute_api::CliAgentId;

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
    /// Wake, install and sign in (`登录 ChatGPT`).
    SignIn {
        label: String,
    },
    Copy,
    /// Open the waiting sign-in page again.
    Reopen,
    Retry,
}

/// What the status row shows for the selected Cloud CLI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudStatusRow {
    pub cli: CliAgentId,
    pub tone: StatusTone,
    pub text: String,
    /// Quiet trailing note (`好了会自动打开登录页`).
    pub hint: Option<String>,
    /// One-time device code to paste on the sign-in page.
    pub code: Option<String>,
    pub actions: Vec<StatusAction>,
}

/// The row for `project_id`'s selected CLI, or `None` for the hosted Agent,
/// an unsupported server, or a signed-in CLI. `computer` names the cloud
/// computer; `auto_send` says a sent message is waiting for readiness.
pub fn cloud_status_row_model(
    agents: &PersonalAgents,
    project_id: &str,
    computer: &str,
    auto_send: bool,
) -> Option<CloudStatusRow> {
    let cli = agents.selected_agent(project_id)?;
    cloud_status_row_for(agents, project_id, cli, computer, auto_send)
}

/// The row for a given `cli` (a conversation pinned to one CLI asks for its
/// own, whichever CLI the computer's picker has selected).
pub fn cloud_status_row_for(
    agents: &PersonalAgents,
    project_id: &str,
    cli: CliAgentId,
    computer: &str,
    auto_send: bool,
) -> Option<CloudStatusRow> {
    let default_project = Default::default();
    let project = agents.project(project_id).unwrap_or(&default_project);
    if matches!(project.vm_state, PersonalVmState::Unsupported) {
        return None;
    }
    let agent = cli_label(cli).to_owned();
    let account = cli_account_name(cli).to_owned();
    let args = |extra: &[(&'static str, String)]| -> Vec<(&'static str, Arg)> {
        let mut args = vec![
            ("agent", Arg::Text(agent.clone())),
            ("computer", Arg::Text(computer.to_owned())),
            ("account", Arg::Text(account.clone())),
        ];
        args.extend(extra.iter().map(|(k, v)| (*k, Arg::Text(v.clone()))));
        args
    };
    let say = |key: &str| tf(key, &args(&[]));
    let row = |tone, text: String, actions| CloudStatusRow {
        cli,
        tone,
        text,
        hint: None,
        code: None,
        actions,
    };
    Some(match cloud_cli_readiness(project, cli) {
        CloudCliReadiness::Ready => return None,
        CloudCliReadiness::Preparing => CloudStatusRow {
            hint: if project.sign_in_requested == Some(cli) {
                Some(t("cloud.agentCompute.status.thenSignIn").to_owned())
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
        CloudCliReadiness::NeedsSignIn { expired } => row(
            StatusTone::Waiting,
            say(if expired {
                "cloud.agentCompute.status.signedOut"
            } else {
                "cloud.agentCompute.status.needsSignIn"
            }),
            vec![StatusAction::SignIn {
                label: say(if expired {
                    "cloud.agentCompute.signInAgain"
                } else {
                    "cloud.agentCompute.signIn"
                }),
            }],
        ),
        CloudCliReadiness::SigningIn {
            code: Some(code),
            url,
        } => CloudStatusRow {
            code: Some(code),
            ..row(
                StatusTone::Busy,
                t("cloud.agentCompute.status.pasteCode").to_owned(),
                std::iter::once(StatusAction::Copy)
                    .chain(url.map(|_| StatusAction::Reopen))
                    .collect(),
            )
        },
        CloudCliReadiness::SigningIn {
            code: None,
            url: Some(_),
        } => row(
            StatusTone::Busy,
            t("cloud.agentCompute.status.authorize").to_owned(),
            vec![StatusAction::Reopen],
        ),
        CloudCliReadiness::SigningIn {
            code: None,
            url: None,
        } => row(
            StatusTone::Busy,
            say("cloud.agentCompute.status.openingSignIn"),
            vec![],
        ),
        CloudCliReadiness::CheckingSignIn => row(
            StatusTone::Busy,
            say("cloud.agentCompute.status.checkingSignIn"),
            vec![StatusAction::Retry],
        ),
        CloudCliReadiness::SigningOut => row(
            StatusTone::Busy,
            say("cloud.agentCompute.status.signingOut"),
            vec![],
        ),
        CloudCliReadiness::NoModels => row(
            StatusTone::Failed,
            say("cloud.agentCompute.status.noModels"),
            vec![StatusAction::Retry],
        ),
        CloudCliReadiness::Failed { message } => row(
            StatusTone::Failed,
            tf(
                "cloud.agentCompute.status.failed",
                &args(&[("reason", message)]),
            ),
            vec![StatusAction::Retry],
        ),
        CloudCliReadiness::NotOffered => row(
            StatusTone::Failed,
            say("cloud.agentCompute.status.notOffered"),
            vec![],
        ),
    })
}

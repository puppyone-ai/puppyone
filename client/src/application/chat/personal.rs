//! Actions available on an authenticated personal-computer session.
//! Use the same Agent DTOs and path rules over native and browser SSH.
use crate::server_access::session::SessionRequest;
use po_contracts::{
    agent::contract::session_port::{AgentCatalogMode, SessionControlAction, SubmitTurn},
    server::{
        agent_session::AgentSessionRequest as Agent,
        protocol::{Request, relative_path},
    },
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum PersonalAction {
    InspectAgent {
        runtime: Option<String>,
        #[serde(default)]
        refresh: bool,
    },
    ReadDirectory {
        revision: String,
        offset: usize,
    },
    ListLegacySessions,
    ReadHistory {
        session: String,
    },
    Submit {
        turn: SubmitTurn,
    },
    Receipt {
        request: String,
        session: Option<String>,
    },
    Poll {
        session: String,
        run: String,
        after: u64,
    },
    Watch {
        session: String,
        run: String,
        after: u64,
    },
    Unwatch {
        subscription: String,
        session: Option<String>,
    },
    Stop {
        session: String,
        run: String,
    },
    Decide {
        session: String,
        run: String,
        call: String,
        decision: String,
        allow: bool,
    },
    ListFiles {
        path: String,
    },
    ReadFile {
        path: String,
    },
}

fn key(value: String) -> Result<String, &'static str> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err("invalid_target");
    }
    Ok(value)
}

impl PersonalAction {
    /// A lost submit response may be followed by a receipt lookup, never by
    /// another submit. Subscription and control require a saved conversation.
    pub fn prepare(self) -> Result<SessionRequest, &'static str> {
        use PersonalAction::*;
        let (payload, target) = match self {
            InspectAgent { runtime, refresh } => (
                Agent::Capabilities {
                    catalog: runtime.is_none().then_some(AgentCatalogMode::Detailed),
                    runtime_id: runtime.map(key).transpose()?,
                    refresh,
                },
                None,
            ),
            ReadDirectory { revision, offset } => (
                Agent::ProjectDirectory {
                    edits: Vec::new(),
                    offset,
                    revision,
                },
                None,
            ),
            ListLegacySessions => (
                Agent::ListSessions {
                    limit: 500,
                    include_archived: false,
                },
                None,
            ),
            ReadHistory { session } => (
                Agent::GetRuns {
                    session_id: session.clone(),
                },
                Some(session),
            ),
            Submit { mut turn } => {
                turn.request_id = key(turn.request_id)?;
                let workspace = turn.session_id.clone();
                (Agent::Submit { turn }, workspace)
            }
            Receipt { request, session } => (
                Agent::Receipt {
                    request_id: key(request)?,
                },
                session,
            ),
            Poll {
                session,
                run,
                after,
            } => (
                Agent::PollEvents {
                    run_id: key(run)?,
                    after_seq: after,
                },
                Some(session),
            ),
            Watch {
                session,
                run,
                after,
            } => (
                Agent::SubscribeEvents {
                    run_id: Some(key(run)?),
                    session_id: None,
                    after_seq: after,
                    admissions_only: false,
                },
                Some(session),
            ),
            Unwatch {
                subscription,
                session,
            } => (
                Agent::UnsubscribeEvents {
                    subscription_id: key(subscription)?,
                },
                session,
            ),
            Stop { session, run } => (
                Agent::Control {
                    run_id: key(run)?,
                    action: SessionControlAction::Stop,
                },
                Some(session),
            ),
            Decide {
                session,
                run,
                call,
                decision,
                allow,
            } => (
                Agent::Control {
                    run_id: key(run)?,
                    action: SessionControlAction::ResolveApproval {
                        call_id: key(call)?,
                        decision_id: key(decision)?,
                        allow,
                        decision: None,
                    },
                },
                Some(session),
            ),
            ListFiles { path } => {
                return Ok(SessionRequest::Files {
                    request: Request::List {
                        path: relative_path(&path, true)?,
                    },
                });
            }
            ReadFile { path } => {
                return Ok(SessionRequest::Files {
                    request: Request::Read {
                        path: relative_path(&path, false)?,
                    },
                });
            }
        };
        SessionRequest::agent(payload, target.map(key).transpose()?)
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/chat/unit/po_client/application/chat/personal.rs"]
mod unit_tests;

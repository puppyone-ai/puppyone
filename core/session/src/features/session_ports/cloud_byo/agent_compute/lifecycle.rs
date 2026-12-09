//! Getting a cloud computer's CLIs ready and reaching them: waking the
//! computer and waiting until it runs, listing its CLIs with the models each
//! one reports live (po-agent's adapters over the computer's execd), the
//! execd ticket a turn opens its stream with, and the older HTTP runs.
//! Everything here blocks; hosts call it off their UI thread.

use super::super::cli::cloud_byo_agent_from_installation_id;
use super::errors::{
    WakeError, format_api_error, is_not_running_conflict, is_transient_open_error,
    log_personal_agent_error, should_fallback_to_legacy_http, wb_phase_tag,
};
use crate::agent::agent_error::AgentError;
use crate::agent::host::remote_byo::{
    RemoteByoInspection, RemoteExecConnector, RemoteExecTransport, RemoteProcessConfig,
    ScreenSocketExecTransport, inspect_remote_byo_local,
};
use crate::cloud::auth::{Broker, Cancellation, model::Binding};
use crate::localization::t;
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, Client, DiscoveredCloudCliAgent, PersonalAgentExecTicket, PersonalAgentRunRequest,
    PersonalAgentRunResult, PersonalAgentWorkbench,
};
use crate::workspace::cloud::services::Error as ServiceError;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the lifecycle waits between tries and for how long in all.
/// Tests run with [`Pace::FAST`]; the real waits are [`Pace::REAL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// Between retries of a request that failed for a moment (502–504).
    pub retry: Duration,
    /// Between status reads while the computer wakes.
    pub wake_poll: Duration,
    /// How long a wake may take.
    pub wake_timeout: Duration,
    /// Between reads of a device-code sign-in.
    pub device_poll: Duration,
    /// How long a device-code sign-in may wait for the person.
    pub device_timeout: Duration,
    /// How long a browser sign-in may wait for its redirect.
    pub oauth_timeout: Duration,
}

impl Pace {
    pub const REAL: Self = Self {
        retry: Duration::from_secs(2),
        wake_poll: Duration::from_secs(2),
        wake_timeout: Duration::from_secs(180),
        device_poll: Duration::from_secs(2),
        device_timeout: Duration::from_secs(900),
        oauth_timeout: Duration::from_secs(180),
    };
    /// The same steps with millisecond waits, for scripted tests.
    pub const FAST: Self = Self {
        retry: Duration::from_millis(1),
        wake_poll: Duration::from_millis(10),
        device_poll: Duration::from_millis(20),
        ..Self::REAL
    };
}

impl Default for Pace {
    fn default() -> Self {
        Self::REAL
    }
}

/// Opens the person's own computer and waits until it runs, telling
/// `on_phase` each step the Cloud reports.
pub fn open_and_wait_until_running_detailed(
    client: &Client,
    project_id: &str,
    pace: Pace,
    mut on_phase: impl FnMut(&str),
) -> std::result::Result<PersonalAgentWorkbench, WakeError> {
    let retry_backoff = pace.retry;

    on_phase("queued");
    let mut open_attempt = 0usize;
    let wb = loop {
        match client.open(project_id) {
            Ok(wb) => break wb,
            Err(err) if is_transient_open_error(&err) && open_attempt < 3 => {
                open_attempt += 1;
                log_personal_agent_error(
                    "[personal-agent] transient open error; retrying",
                    project_id,
                    &err,
                );
                on_phase("connecting");
                std::thread::sleep(retry_backoff);
            }
            Err(err) => {
                log_personal_agent_error("[personal-agent] open failed", project_id, &err);
                return Err(WakeError::Api(err));
            }
        }
    };
    if wb.is_running() {
        on_phase("discovering");
        return Ok(wb);
    }
    if let Some(error) = wb.operation_error() {
        crate::platform::diagnostics::note(
            "[personal-agent] open operation failed",
            &[
                ("project", project_id),
                ("state", &wb.state),
                ("error", error),
            ],
        );
        return Err(WakeError::Operation(error.to_owned()));
    }
    on_phase(&wb_phase_tag(&wb));
    let deadline = Instant::now() + pace.wake_timeout;
    let mut latest = wb;
    while Instant::now() < deadline && latest.is_waking() {
        std::thread::sleep(pace.wake_poll);
        match client.status(project_id) {
            Ok(Some(next)) if next.is_running() => {
                on_phase("discovering");
                return Ok(next);
            }
            Ok(Some(next)) => {
                if let Some(error) = next.operation_error() {
                    crate::platform::diagnostics::note(
                        "[personal-agent] wake operation failed",
                        &[
                            ("project", project_id),
                            ("state", &next.state),
                            ("error", error),
                        ],
                    );
                    return Err(WakeError::Operation(error.to_owned()));
                }
                on_phase(&wb_phase_tag(&next));
                latest = next;
            }
            Ok(None) => {}
            Err(err) if is_transient_open_error(&err) => {
                crate::platform::diagnostics::note(
                    "[personal-agent] transient status error while waking; continuing poll",
                    &[("project", project_id), ("error", &format!("{err:?}"))],
                );
            }
            Err(err) => return Err(WakeError::Api(err)),
        }
    }
    if latest.is_running() {
        Ok(latest)
    } else if let Some(error) = latest.operation_error() {
        Err(WakeError::Operation(error.to_owned()))
    } else {
        let phase = latest.operation.as_ref().and_then(|op| op.phase.clone());
        crate::platform::diagnostics::note(
            "[personal-agent] wake did not reach running",
            &[
                ("project", project_id),
                ("state", &latest.state),
                ("phase", phase.as_deref().unwrap_or("none")),
            ],
        );
        Err(WakeError::TimedOut {
            state: latest.state,
            phase,
        })
    }
}

/// Ensures the caller's Personal Agent VM is running, polling while waking.
pub fn open_and_wait_until_running(
    client: &Client,
    project_id: &str,
    pace: Pace,
) -> std::result::Result<PersonalAgentWorkbench, ServiceError> {
    open_and_wait_until_running_detailed(client, project_id, pace, |_| {}).map_err(
        |err| match err {
            WakeError::Api(api) => api,
            WakeError::Operation(_) | WakeError::TimedOut { .. } => ServiceError::Unavailable,
        },
    )
}

enum LiveModelInspectOutcome {
    Inspected(RemoteByoInspection),
    /// Backend or VM does not support `thin_executor: 1` yet; safe to fall back
    /// to legacy HTTP `inspect_agent`.
    LegacyFallback,
    /// Live CLI inspection over `execd` failed; do NOT fabricate expired models.
    Failed(String),
}

/// Queries live models directly from the logged-in BYO CLI inside the user's
/// Personal Agent VM using the native `po-agent` protocol adapters over `execd`.
fn inspect_live_models_via_execd(
    broker: &Arc<Broker>,
    binding: &Binding,
    client: &Client,
    project_id: &str,
    cli: CliAgentId,
) -> LiveModelInspectOutcome {
    let ticket = match client.issue_exec_ticket(project_id) {
        Ok(ticket) => ticket,
        Err(err) if should_fallback_to_legacy_http(&err) => {
            return LiveModelInspectOutcome::LegacyFallback;
        }
        Err(err) => {
            log_personal_agent_error(
                "[personal-agent] exec ticket for live model inspection failed",
                project_id,
                &err,
            );
            return LiveModelInspectOutcome::Failed(format_api_error(err));
        }
    };
    let cancel = Cancellation::default();
    let (proto, ticket_proto) = ticket.subprotocols();
    let initial_socket =
        match broker.agent_exec_stream(binding, project_id, (&proto, &ticket_proto), &cancel) {
            Ok(socket) => socket,
            Err(crate::cloud::auth::Error::Response(404 | 405 | 503, _, _)) => {
                return LiveModelInspectOutcome::LegacyFallback;
            }
            Err(err) => {
                crate::platform::diagnostics::note(
                    "[agent-compute] failed to open model inspection stream",
                    &[("project", project_id), ("error", &format!("{err:?}"))],
                );
                return LiveModelInspectOutcome::Failed(
                    t("cloud.agentCompute.error.streamConnectFailed").to_owned(),
                );
            }
        };

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            crate::platform::diagnostics::note(
                "[agent-compute] failed to build model inspection runtime",
                &[("project", project_id), ("error", &err.to_string())],
            );
            return LiveModelInspectOutcome::Failed(
                t("cloud.agentCompute.error.localRuntimeFailed").to_owned(),
            );
        }
    };

    let initial_slot = Rc::new(RefCell::new(Some(initial_socket)));
    let connector: RemoteExecConnector = {
        let broker = broker.clone();
        let binding = binding.clone();
        let client = client.clone();
        let project_id = project_id.to_owned();
        let cancel = cancel.clone();
        Rc::new(move || {
            if let Some(socket) = initial_slot.borrow_mut().take() {
                let transport: Rc<dyn RemoteExecTransport> =
                    Rc::new(ScreenSocketExecTransport::new(socket));
                return Box::pin(async move { Ok(transport) });
            }
            let broker = broker.clone();
            let binding = binding.clone();
            let client = client.clone();
            let project_id = project_id.clone();
            let cancel = cancel.clone();
            Box::pin(async move {
                let socket = tokio::task::spawn_blocking(move || {
                    let ticket = client
                        .issue_exec_ticket(&project_id)
                        .map_err(|e| AgentError::new(format_api_error(e)))?;
                    let (proto, ticket_proto) = ticket.subprotocols();
                    broker
                        .agent_exec_stream(&binding, &project_id, (&proto, &ticket_proto), &cancel)
                        .map_err(|e| {
                            crate::platform::diagnostics::note(
                                "[agent-compute] failed to reconnect model inspection stream",
                                &[("project", &project_id), ("error", &format!("{e:?}"))],
                            );
                            AgentError::new(
                                t("cloud.agentCompute.error.streamConnectFailed").to_owned(),
                            )
                        })
                })
                .await
                .map_err(|e| {
                    crate::platform::diagnostics::note(
                        "[agent-compute] model inspection reconnect join error",
                        &[("error", &e.to_string())],
                    );
                    AgentError::new(t("cloud.agentCompute.error.localRuntimeFailed").to_owned())
                })??;
                Ok(Rc::new(ScreenSocketExecTransport::new(socket)) as Rc<dyn RemoteExecTransport>)
            })
        })
    };

    let local = tokio::task::LocalSet::new();
    match local.block_on(&rt, async move {
        inspect_remote_byo_local(cli, connector, RemoteProcessConfig::default()).await
    }) {
        Ok(inspected) => LiveModelInspectOutcome::Inspected(inspected),
        Err(err) => LiveModelInspectOutcome::Failed(err.message),
    }
}

/// Discovers installed CLIs and enriches each installed & logged-in CLI with
/// real, live provider models via native `po-agent` adapters over `execd`
/// (never fabricating expired static model lists).
pub fn discover_and_inspect_all(
    broker_and_binding: Option<&(Arc<Broker>, Binding)>,
    client: &Client,
    project_id: &str,
    pace: Pace,
) -> std::result::Result<Vec<DiscoveredCloudCliAgent>, ServiceError> {
    let retry_backoff = pace.retry;

    let mut attempt = 0usize;
    let mut agents = loop {
        match client.discover_agents(project_id) {
            Ok(agents) => break agents,
            Err(err) if is_transient_open_error(&err) && attempt < 2 => {
                attempt += 1;
                log_personal_agent_error(
                    "[personal-agent] transient discover error; retrying",
                    project_id,
                    &err,
                );
                std::thread::sleep(retry_backoff);
            }
            Err(err) => {
                log_personal_agent_error("[personal-agent] discover failed", project_id, &err);
                return Err(err);
            }
        }
    };
    for agent in &mut agents {
        if !agent.installed {
            continue;
        }
        let Some(cli) = cloud_byo_agent_from_installation_id(&agent.id) else {
            continue;
        };
        if !agent.is_logged_in() {
            agent.models.clear();
            continue;
        }
        if let Some((broker, binding)) = broker_and_binding {
            match inspect_live_models_via_execd(broker, binding, client, project_id, cli) {
                LiveModelInspectOutcome::Inspected(inspected) => {
                    if inspected.requires_auth && inspected.account.is_none() {
                        agent.auth_state = "expired".to_owned();
                        agent.account = None;
                        agent.models.clear();
                    } else {
                        agent.models = inspected.models;
                        if let Some(account) = inspected.account {
                            agent.account = Some(account);
                        }
                    }
                    continue;
                }
                LiveModelInspectOutcome::Failed(err) => {
                    crate::platform::diagnostics::note(
                        "[personal-agent] live execd model inspection failed",
                        &[
                            ("project", project_id),
                            ("cli", cli.as_str()),
                            ("error", &err),
                        ],
                    );
                    agent.models.clear();
                    continue;
                }
                LiveModelInspectOutcome::LegacyFallback => {}
            }
        }
        if let Ok(detailed) = client.inspect_agent(project_id, cli) {
            *agent = detailed;
        }
    }
    Ok(agents)
}

/// Runs one Personal BYO Agent turn against the caller's own VM, waking the VM
/// automatically if it has gone to sleep.
pub fn run_personal_byo_turn(
    client: &Client,
    project_id: &str,
    vm_known_running: bool,
    req: &PersonalAgentRunRequest,
    pace: Pace,
) -> std::result::Result<PersonalAgentRunResult, String> {
    if !vm_known_running {
        open_and_wait_until_running(client, project_id, pace).map_err(format_api_error)?;
    }
    match client.run_turn(project_id, req) {
        Ok(res) => Ok(res),
        Err(ref err) if is_not_running_conflict(err) && vm_known_running => {
            open_and_wait_until_running(client, project_id, pace).map_err(format_api_error)?;
            client.run_turn(project_id, req).map_err(format_api_error)
        }
        Err(err) => Err(format_api_error(err)),
    }
}

/// Issues a single-use `execd` WebSocket ticket, automatically waking a paused
/// Personal Agent VM if the first attempt returns `409`.
pub fn issue_exec_ticket_with_wake(
    client: &Client,
    project_id: &str,
    vm_known_running: bool,
    pace: Pace,
) -> std::result::Result<PersonalAgentExecTicket, ServiceError> {
    if !vm_known_running {
        open_and_wait_until_running(client, project_id, pace)?;
    }
    match client.issue_exec_ticket(project_id) {
        Ok(ticket) => Ok(ticket),
        Err(ref err) if is_not_running_conflict(err) && vm_known_running => {
            open_and_wait_until_running(client, project_id, pace)?;
            client.issue_exec_ticket(project_id)
        }
        Err(err) => Err(err),
    }
}

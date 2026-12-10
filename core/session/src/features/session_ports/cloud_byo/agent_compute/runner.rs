//! One turn of the person's own CLI on their cloud computer: an execd ticket
//! (waking the computer if it slept), the execd stream, and the installed
//! Personal BYO driver (the engine's adapter for that CLI: Claude Code's SDK
//! stream, Codex's app server, Copilot's ACP) speaking to the CLI over it;
//! on a Cloud without the thin
//! executor yet, the older HTTP runs instead. [`starter`] is what a
//! [`ByoExecContext`](super::super::ByoExecContext) starts its turns with.

use super::super::cli::{cli_label, reasoning_effort_as_str};
use super::super::turn::{ByoTurn, ByoTurnStarter, PersonalByoStreamHandle};
use super::errors::{format_api_error, should_fallback_to_legacy_http};
use super::lifecycle::{Pace, issue_exec_ticket_with_wake, run_personal_byo_turn};
use crate::agent::agent_error::AgentError;
use crate::agent::contract::remote_byo::RemoteByoUpdate;
use crate::workspace::cloud::remote_byo::{OpenSocket, RemoteByoTurnRequest, driver};
use crate::cloud::auth::Cancellation;
use crate::localization::t;
use crate::workspace::cloud::agent_compute_api::{CliAgentId, PersonalAgentRunResult};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The turn starter desktop and the phone apps give their BYO sessions.
pub fn starter() -> ByoTurnStarter {
    Arc::new(spawn_personal_byo_stream_turn)
}

fn emit_legacy_turn_result(
    tx: &async_channel::Sender<RemoteByoUpdate>,
    result: std::result::Result<PersonalAgentRunResult, String>,
    cli: CliAgentId,
    provider_session_id: Option<String>,
) {
    match result {
        Ok(res) => {
            let text = if !res.text.trim().is_empty() {
                res.text
            } else {
                res.stderr.clone().unwrap_or_default()
            };
            match res.status.as_str() {
                "completed" | "succeeded" | "ok" => {
                    let _ = tx.send_blocking(RemoteByoUpdate::Completed {
                        text,
                        provider_session_id,
                    });
                }
                "stopped" | "cancelled" | "canceled" => {
                    let _ = tx.send_blocking(RemoteByoUpdate::Stopped {
                        text,
                        provider_session_id,
                    });
                }
                _ if res.exit_code == Some(0) => {
                    let _ = tx.send_blocking(RemoteByoUpdate::Completed {
                        text,
                        provider_session_id,
                    });
                }
                _ => {
                    let message =
                        res.stderr
                            .filter(|m| !m.trim().is_empty())
                            .unwrap_or_else(|| {
                                format!(
                                    "{} exited with status {}",
                                    cli_label(cli),
                                    res.exit_code
                                        .map(|c| c.to_string())
                                        .unwrap_or_else(|| res.status.clone())
                                )
                            });
                    let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                        message,
                        partial_text: text,
                        provider_session_id,
                    });
                }
            }
        }
        Err(message) => {
            let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                message,
                partial_text: String::new(),
                provider_session_id,
            });
        }
    }
}

/// Launches one live-streaming Personal BYO Agent turn driven by the native
/// `po-agent` protocol adapters over the thin `execd` WebSocket bridge, with
/// transparent `proc.attach { from_seq }` reconnect and automatic graceful
/// fallback to legacy HTTP `/personal-agent/runs` if the backend or VM does
/// not advertise `thin_executor: 1` yet.
pub fn spawn_personal_byo_stream_turn(turn: ByoTurn) -> PersonalByoStreamHandle {
    let ByoTurn {
        broker_and_binding,
        client,
        project_id,
        vm_known_running,
        request,
        provider_session_id,
    } = turn;
    let (tx, rx) = async_channel::unbounded::<RemoteByoUpdate>();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let cancel = Cancellation::default();
    let cancel_bg = cancel.clone();
    let used_legacy_http = Arc::new(AtomicBool::new(false));
    let used_legacy_bg = used_legacy_http.clone();

    let _ = std::thread::Builder::new()
        .name("personal-byo-exec".into())
        .spawn(move || {
            let cli = request.agent_id;
            let Some((broker, binding)) = broker_and_binding else {
                used_legacy_bg.store(true, Ordering::SeqCst);
                let result = run_personal_byo_turn(
                    &client,
                    &project_id,
                    vm_known_running,
                    &request,
                    Pace::REAL,
                );
                emit_legacy_turn_result(&tx, result, cli, provider_session_id);
                return;
            };

            let initial_ticket = match issue_exec_ticket_with_wake(
                &client,
                &project_id,
                vm_known_running,
                Pace::REAL,
            ) {
                Ok(ticket) => ticket,
                Err(err) if should_fallback_to_legacy_http(&err) => {
                    used_legacy_bg.store(true, Ordering::SeqCst);
                    let result =
                        run_personal_byo_turn(&client, &project_id, true, &request, Pace::REAL);
                    emit_legacy_turn_result(&tx, result, cli, provider_session_id);
                    return;
                }
                Err(err) => {
                    let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                        message: format_api_error(err),
                        partial_text: String::new(),
                        provider_session_id,
                    });
                    return;
                }
            };

            let (proto, ticket_proto) = initial_ticket.subprotocols();
            let initial_socket = match broker.agent_exec_stream(
                &binding,
                &project_id,
                (&proto, &ticket_proto),
                &cancel_bg,
            ) {
                Ok(socket) => socket,
                Err(crate::cloud::auth::Error::Response(404 | 405 | 503, _, _)) => {
                    used_legacy_bg.store(true, Ordering::SeqCst);
                    let result =
                        run_personal_byo_turn(&client, &project_id, true, &request, Pace::REAL);
                    emit_legacy_turn_result(&tx, result, cli, provider_session_id);
                    return;
                }
                Err(err) => {
                    crate::platform::diagnostics::note(
                        "[agent-compute] failed to open remote turn stream",
                        &[("project", &project_id), ("error", &format!("{err:?}"))],
                    );
                    let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                        message: t("cloud.agentCompute.error.streamConnectFailed").to_owned(),
                        partial_text: String::new(),
                        provider_session_id,
                    });
                    return;
                }
            };

            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(err) => {
                    crate::platform::diagnostics::note(
                        "[agent-compute] failed to start local turn runtime",
                        &[("project", &project_id), ("error", &err.to_string())],
                    );
                    let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                        message: t("cloud.agentCompute.error.localRuntimeFailed").to_owned(),
                        partial_text: String::new(),
                        provider_session_id,
                    });
                    return;
                }
            };

            let initial_slot = Rc::new(RefCell::new(Some(initial_socket)));
            let open: OpenSocket = {
                let broker = broker.clone();
                let binding = binding.clone();
                let client = client.clone();
                let project_id = project_id.clone();
                let cancel = cancel_bg.clone();
                Rc::new(move || {
                    if let Some(socket) = initial_slot.borrow_mut().take() {
                        return Box::pin(async move { Ok(socket) });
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
                                .agent_exec_stream(
                                    &binding,
                                    &project_id,
                                    (&proto, &ticket_proto),
                                    &cancel,
                                )
                                .map_err(|e| {
                                    crate::platform::diagnostics::note(
                                        "[agent-compute] failed to reconnect remote turn stream",
                                        &[("project", &project_id), ("error", &format!("{e:?}"))],
                                    );
                                    AgentError::new(
                                        t("cloud.agentCompute.error.streamConnectFailed")
                                            .to_owned(),
                                    )
                                })
                        })
                        .await
                        .map_err(|e| {
                            crate::platform::diagnostics::note(
                                "[agent-compute] remote turn reconnect join error",
                                &[("error", &e.to_string())],
                            );
                            AgentError::new(
                                t("cloud.agentCompute.error.localRuntimeFailed").to_owned(),
                            )
                        })??;
                        Ok(socket)
                    })
                })
            };

            let remote_request = RemoteByoTurnRequest {
                cli,
                prompt: request.prompt,
                model: request.model,
                effort: request
                    .reasoning_effort
                    .map(|e| reasoning_effort_as_str(e).to_owned()),
                provider_session_id,
            };
            let local = tokio::task::LocalSet::new();
            let tx_events = tx.clone();
            local.block_on(&rt, async move {
                match driver() {
                    Ok(driver) => {
                        driver
                            .run_turn(
                                remote_request,
                                open,
                                stop_rx,
                                Box::new(move |update| {
                                    let _ = tx_events.try_send(update);
                                }),
                            )
                            .await
                    }
                    Err(error) => {
                        let _ = tx_events.try_send(RemoteByoUpdate::Failed {
                            message: error.message,
                            partial_text: String::new(),
                            provider_session_id: None,
                        });
                    }
                }
            });
        });

    PersonalByoStreamHandle::new(rx, stop_tx, cancel, used_legacy_http)
}

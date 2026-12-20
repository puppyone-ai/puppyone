//! Channel 1 framing, backpressure, authorization and stream lifetime.
//! The application injects the handler. Transport never constructs an Agent.
use super::protocol::{
    AgentSessionRequest, AgentSessionResponse, MAX_AGENT_SESSION_LINE_BYTES,
    MAX_SESSION_REQUESTS_IN_FLIGHT, RawWireRequest, WirePush, WireResponse,
};
use crate::agent::contract::session_port::{RunEvent, RunEventKind, SessionPortError};
use crate::workspace::hosts::{lines::Allow, protocol::Capability};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, watch};

pub const LONG_POLL_SLICE: Duration = Duration::from_millis(150);
const LONG_POLL_TIMEOUT: Duration = Duration::from_secs(15);
pub type RootResolver = Arc<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;

/// The same protocol endpoint is used by SSH, the local socket and in-process clients.
pub trait Channel1Handler: Send + Sync {
    /// The revision contains no account, folder or Agent information.
    fn catalog_changes(&self) -> Option<watch::Receiver<u64>> {
        None
    }

    fn project_changes(&self, _grant: Option<&std::path::Path>) -> Option<watch::Receiver<i64>> {
        None
    }

    fn uses_saved_workspaces(&self) -> bool {
        false
    }

    /// Called on a worker, after resolving the live folder grant. The client
    /// provides a saved session ID, never a path, project label or principal.
    fn session_root(
        &self,
        grant: Option<PathBuf>,
        _session: &str,
    ) -> Result<Option<PathBuf>, SessionPortError> {
        Ok(grant)
    }

    /// Explicit withdrawal of consent, never an ordinary network disconnect.
    /// None covers the remote endpoint's entire device. A late submit can
    /// be interrupted by ID without interrupting a new grant for this folder.
    fn revoke_remote(&self, _folder: Option<&str>, _late_run: Option<&str>) {}

    fn handle_with_root(
        &self,
        folder: &str,
        root: Option<PathBuf>,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError>;

    /// The Host, never the wire client, resolves aliases for event delivery.
    fn event_scope(
        &self,
        folder: &str,
        _resolve: &RootResolver,
    ) -> Result<String, SessionPortError> {
        Ok(folder.to_owned())
    }

    fn subscribe_events(
        &self,
        _folder: &str,
        _run: Option<String>,
        _session: Option<String>,
        _after: u64,
        _admissions_only: bool,
    ) -> Result<(String, Vec<RunEvent>, mpsc::UnboundedReceiver<RunEvent>), SessionPortError> {
        Err(SessionPortError::unsupported(
            "This endpoint does not support push events.",
        ))
    }
    fn unsubscribe_events(&self, _id: &str) -> bool {
        false
    }

    fn poll_events_wait(
        &self,
        _folder: &str,
        _run: &str,
        _after: u64,
        _allow: &Allow,
        _cancelled: &AtomicBool,
        _timeout: Duration,
    ) -> Result<Vec<RunEvent>, SessionPortError> {
        Err(SessionPortError::unsupported(
            "This endpoint does not support polling.",
        ))
    }
    fn wake_waiters(&self) {}
}

async fn next_line<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    line: &mut Vec<u8>,
) -> Option<Vec<u8>> {
    loop {
        let buffer = reader.fill_buf().await.ok()?;
        if buffer.is_empty() {
            return None;
        }
        match buffer.iter().position(|b| *b == b'\n') {
            Some(end) => {
                line.extend_from_slice(&buffer[..end]);
                reader.consume(end + 1);
                return (line.len() <= MAX_AGENT_SESSION_LINE_BYTES).then(|| std::mem::take(line));
            }
            None => {
                let n = buffer.len();
                line.extend_from_slice(buffer);
                reader.consume(n);
                if line.len() > MAX_AGENT_SESSION_LINE_BYTES {
                    return None;
                }
            }
        }
    }
}

fn spawn_writer<W: AsyncWrite + Unpin + Send + 'static>(
    mut write: W,
) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(mut line) = rx.recv().await {
            line.push('\n');
            if write.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
        let _ = write.shutdown().await;
    });
    tx
}

/// Serves the `puppyone-agent-session` Channel 1 protocol over a multiplexed
/// stream (SSH subsystem or Local Unix socket) until closed. Re-checks
/// `allow(Capability::Agent)` on every request, during `PollEvents` long-polls,
/// and across live `SubscribeEvents` push pumps so revoking consent takes
/// immediate effect.
pub async fn serve<S>(
    stream: S,
    service: Arc<dyn Channel1Handler>,
    folder: String,
    resolve_root: RootResolver,
    allow: Allow,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (_keep, stop) = watch::channel(false);
    serve_until(stream, service, folder, resolve_root, allow, stop).await;
}

pub(crate) async fn serve_until<S>(
    stream: S,
    service: Arc<dyn Channel1Handler>,
    folder: String,
    resolve_root: RootResolver,
    allow: Allow,
    mut stop: watch::Receiver<bool>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (read, write) = tokio::io::split(stream);
    let send = spawn_writer(write);
    let inflight = Arc::new(AtomicUsize::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let active_subs: Arc<Mutex<HashMap<String, watch::Sender<bool>>>> = Arc::default();
    let mut reader = BufReader::new(read);
    // A catalog push may win select! between chunks of one request.
    // Keep the bytes already consumed even when the read future is dropped.
    let mut pending = Vec::new();
    let mut catalog: Option<watch::Receiver<u64>> = None;
    let mut projects: Option<watch::Receiver<i64>> = None;

    loop {
        let raw = tokio::select! {
            biased;
            _ = stop.wait_for(|stopped| *stopped) => break,
            changed = async { catalog.as_mut().unwrap().changed().await }, if catalog.is_some() => {
                if changed.is_err() || !allow(Capability::Agent) {
                    catalog = None;
                } else if let Ok(text) = serde_json::to_string(
                    &WireResponse::push(WirePush::AgentCatalogChanged),
                ) {
                    let _ = send.send(text);
                }
                continue;
            }
            changed = async { projects.as_mut().unwrap().changed().await }, if projects.is_some() => {
                if changed.is_err() || !allow(Capability::Agent) || resolve_root(&folder).is_none() {
                    projects = None;
                } else if let Ok(text) = serde_json::to_string(&WireResponse::push(WirePush::ProjectDirectoryChanged)) {
                    let _ = send.send(text);
                }
                continue;
            }
            raw = next_line(&mut reader, &mut pending) => match raw {
                Some(raw) => raw,
                None => break,
            },
        };
        let Ok(raw_frame) = serde_json::from_slice::<RawWireRequest>(&raw) else {
            break;
        };
        let id = raw_frame.id;
        if !allow(Capability::Agent) {
            let reply = WireResponse::err(
                id,
                SessionPortError::permission_denied(
                    "folder.agent capability is revoked or unavailable.",
                ),
            );
            if let Ok(text) = serde_json::to_string(&reply) {
                let _ = send.send(text);
            }
            continue;
        }
        let request = match serde_json::from_value::<AgentSessionRequest>(raw_frame.request) {
            Ok(req) => req,
            Err(err) => {
                let reply = WireResponse::err(
                    id,
                    SessionPortError::unsupported(format!(
                        "Unsupported or invalid Channel 1 request: {err}"
                    )),
                );
                if let Ok(text) = serde_json::to_string(&reply) {
                    let _ = send.send(text);
                }
                continue;
            }
        };

        if projects.is_none() && matches!(request, AgentSessionRequest::ProjectDirectory { .. }) {
            projects = service.project_changes(resolve_root(&folder).as_deref());
        }
        // History and management requests may come from an unbound browser.
        // The operation's own ID takes precedence; a tab hint can only fill in
        // requests such as receipts, controls and reference staging without one.
        let resolve_root = if service.uses_saved_workspaces()
            && let Some(session) = request.workspace_target(raw_frame.workspace_session.as_deref())
        {
            let session = match session {
                Ok(session) => session.to_owned(),
                Err(error) => {
                    if let Ok(text) = serde_json::to_string(&WireResponse::err(id, error)) {
                        let _ = send.send(text);
                    }
                    continue;
                }
            };
            let resolver = resolve_root.clone();
            let handler = service.clone();
            let grant_id = folder.clone();
            let root = tokio::task::spawn_blocking(move || {
                let grant = resolver(&grant_id);
                let root = handler.session_root(grant.clone(), &session)?;
                Ok::<_, SessionPortError>((grant, root))
            })
            .await
            .unwrap_or_else(|_| {
                Err(SessionPortError::unavailable(
                    "Cannot resolve chat workspace.",
                ))
            });
            let (grant, root) = match root {
                Ok(pair) => pair,
                Err(error) => {
                    if let Ok(text) = serde_json::to_string(&WireResponse::err(id, error)) {
                        let _ = send.send(text);
                    }
                    continue;
                }
            };
            let resolver = resolve_root.clone();
            Arc::new(move |folder: &str| {
                (resolver(folder) == grant).then(|| root.clone()).flatten()
            }) as RootResolver
        } else {
            resolve_root.clone()
        };
        if catalog.is_none()
            && matches!(
                request,
                AgentSessionRequest::Capabilities {
                    catalog: Some(_),
                    ..
                }
            )
        {
            catalog = service.catalog_changes();
        }
        match request {
            AgentSessionRequest::SubscribeEvents {
                run_id,
                session_id,
                after_seq,
                admissions_only,
            } => {
                let subscription = service
                    .event_scope(&folder, &resolve_root)
                    .and_then(|scope| {
                        service.subscribe_events(
                            &scope,
                            run_id,
                            session_id,
                            after_seq,
                            admissions_only,
                        )
                    });
                match subscription {
                    Ok((sub_id, catch_up, mut rx)) => {
                        let ack = WireResponse::ok(
                            id,
                            AgentSessionResponse::Subscribed {
                                subscription_id: sub_id.clone(),
                            },
                        );
                        if let Ok(text) = serde_json::to_string(&ack)
                            && send.send(text).is_err()
                        {
                            service.unsubscribe_events(&sub_id);
                            break;
                        }

                        let (stop_tx, mut stop_rx) = watch::channel(false);
                        active_subs.lock().unwrap().insert(sub_id.clone(), stop_tx);
                        let pump_send = send.clone();
                        let pump_service = service.clone();
                        let pump_subs = active_subs.clone();
                        let pump_allow = allow.clone();
                        let pump_cancelled = cancelled.clone();
                        tokio::spawn(async move {
                            let mut last_seq_by_run: HashMap<String, u64> = HashMap::new();
                            if !pump_allow(Capability::Agent) {
                                let closed = WireResponse::push(WirePush::SubscriptionClosed {
                                    subscription_id: sub_id.clone(),
                                    reason: Some("capability_revoked".into()),
                                });
                                if let Ok(text) = serde_json::to_string(&closed) {
                                    let _ = pump_send.send(text);
                                }
                                pump_service.unsubscribe_events(&sub_id);
                                pump_subs.lock().unwrap().remove(&sub_id);
                                return;
                            }
                            if !catch_up.is_empty() {
                                let mut initial = Vec::with_capacity(catch_up.len());
                                for ev in catch_up {
                                    let entry =
                                        last_seq_by_run.entry(ev.run_id.clone()).or_insert(0);
                                    if ev.seq > *entry
                                        || matches!(ev.kind, RunEventKind::Reset { .. })
                                    {
                                        *entry = (*entry).max(ev.seq);
                                        initial.push(ev);
                                    }
                                }
                                if !initial.is_empty() {
                                    let frame = WireResponse::push(WirePush::RunEvents {
                                        subscription_id: sub_id.clone(),
                                        events: initial,
                                    });
                                    if let Ok(text) = serde_json::to_string(&frame)
                                        && pump_send.send(text).is_err()
                                    {
                                        pump_service.unsubscribe_events(&sub_id);
                                        pump_subs.lock().unwrap().remove(&sub_id);
                                        return;
                                    }
                                }
                            }

                            loop {
                                tokio::select! {
                                    changed = stop_rx.changed() => {
                                        if changed.is_err() || *stop_rx.borrow() {
                                            break;
                                        }
                                    }
                                    maybe_ev = rx.recv() => {
                                        let Some(first) = maybe_ev else {
                                            break;
                                        };
                                        if !pump_allow(Capability::Agent) {
                                            let closed = WireResponse::push(WirePush::SubscriptionClosed {
                                                subscription_id: sub_id.clone(),
                                                reason: Some("capability_revoked".into()),
                                            });
                                            if let Ok(text) = serde_json::to_string(&closed) {
                                                let _ = pump_send.send(text);
                                            }
                                            break;
                                        }
                                        let mut batch = Vec::new();
                                        let push_dedup = |ev: RunEvent,
                                                          last_seq_by_run: &mut HashMap<String, u64>,
                                                          batch: &mut Vec<RunEvent>| {
                                            if admissions_only {
                                                // One admission per run; no per-token cursor or
                                                // ever-growing run map for a long-lived chat.
                                                batch.push(ev);
                                                return;
                                            }
                                            let entry = last_seq_by_run
                                                .entry(ev.run_id.clone())
                                                .or_insert(0);
                                            if ev.seq > *entry
                                                || matches!(ev.kind, RunEventKind::Reset { .. })
                                            {
                                                *entry = (*entry).max(ev.seq);
                                                batch.push(ev);
                                            }
                                        };
                                        push_dedup(first, &mut last_seq_by_run, &mut batch);
                                        while let Ok(next) = rx.try_recv() {
                                            push_dedup(next, &mut last_seq_by_run, &mut batch);
                                            if batch.len() >= 64 {
                                                break;
                                            }
                                        }
                                        if !batch.is_empty() {
                                            let frame = WireResponse::push(WirePush::RunEvents {
                                                subscription_id: sub_id.clone(),
                                                events: batch,
                                            });
                                            if let Ok(text) = serde_json::to_string(&frame)
                                                && pump_send.send(text).is_err()
                                            {
                                                break;
                                            }
                                        }
                                    }
                                    _ = tokio::time::sleep(LONG_POLL_SLICE) => {
                                        if pump_cancelled.load(Ordering::SeqCst) {
                                            break;
                                        }
                                        if !pump_allow(Capability::Agent) {
                                            let closed = WireResponse::push(WirePush::SubscriptionClosed {
                                                subscription_id: sub_id.clone(),
                                                reason: Some("capability_revoked".into()),
                                            });
                                            if let Ok(text) = serde_json::to_string(&closed) {
                                                let _ = pump_send.send(text);
                                            }
                                            break;
                                        }
                                    }
                                }
                            }
                            pump_service.unsubscribe_events(&sub_id);
                            pump_subs.lock().unwrap().remove(&sub_id);
                        });
                    }
                    Err(err) => {
                        let reply = WireResponse::err(id, err);
                        if let Ok(text) = serde_json::to_string(&reply) {
                            let _ = send.send(text);
                        }
                    }
                }
                continue;
            }
            AgentSessionRequest::UnsubscribeEvents { subscription_id } => {
                // An ID learned on another connection confers no cancellation rights.
                let stop = active_subs.lock().unwrap().remove(&subscription_id);
                let removed = stop.is_some();
                if let Some(stop_tx) = stop {
                    service.unsubscribe_events(&subscription_id);
                    let _ = stop_tx.send(true);
                }
                let reply = WireResponse::ok(
                    id,
                    AgentSessionResponse::Unsubscribed {
                        subscription_id,
                        removed,
                    },
                );
                if let Ok(text) = serde_json::to_string(&reply) {
                    let _ = send.send(text);
                }
                continue;
            }
            other => {
                if inflight.fetch_add(1, Ordering::SeqCst) >= MAX_SESSION_REQUESTS_IN_FLIGHT {
                    inflight.fetch_sub(1, Ordering::SeqCst);
                    let reply = WireResponse::err(
                        id,
                        SessionPortError::unavailable(
                            "Too many in-flight Agent session requests on this host.",
                        ),
                    );
                    if let Ok(text) = serde_json::to_string(&reply) {
                        let _ = send.send(text);
                    }
                    continue;
                }

                let service = service.clone();
                let folder = folder.clone();
                let resolve_root = resolve_root.clone();
                let allow = allow.clone();
                let cancelled = cancelled.clone();
                let send = send.clone();
                let inflight = inflight.clone();
                tokio::spawn(async move {
                    let outcome = tokio::task::spawn_blocking(move || {
                        if !allow(Capability::Agent) {
                            return Err(SessionPortError::permission_denied(
                                "folder.agent capability is revoked or unavailable.",
                            ));
                        }
                        match other {
                            AgentSessionRequest::PollEvents { run_id, after_seq } => service
                                .poll_events_wait(
                                    &service.event_scope(&folder, &resolve_root)?,
                                    &run_id,
                                    after_seq,
                                    &allow,
                                    &cancelled,
                                    LONG_POLL_TIMEOUT,
                                )
                                .map(|events| AgentSessionResponse::Events { events }),
                            req => {
                                let folder_root = resolve_root(&folder);
                                let submission = matches!(req, AgentSessionRequest::Submit { .. });
                                let result = service.handle_with_root(&folder, folder_root, req);
                                if !allow(Capability::Agent) {
                                    if submission
                                        && let Ok(AgentSessionResponse::Run { run }) = &result
                                    {
                                        service.revoke_remote(Some(&folder), Some(&run.id));
                                    }
                                    return Err(SessionPortError::permission_denied(
                                        "folder.agent capability is revoked or unavailable.",
                                    ));
                                }
                                result
                            }
                        }
                    })
                    .await
                    .unwrap_or_else(|_| {
                        Err(SessionPortError::unavailable(
                            "Host session worker panicked.",
                        ))
                    });

                    let reply = match outcome {
                        Ok(result) => WireResponse::ok(id, result),
                        Err(error) => WireResponse::err(id, error),
                    };
                    if let Ok(text) = serde_json::to_string(&reply) {
                        let _ = send.send(text);
                    }
                    inflight.fetch_sub(1, Ordering::SeqCst);
                });
            }
        }
    }

    cancelled.store(true, Ordering::SeqCst);
    for (sub_id, stop_tx) in active_subs.lock().unwrap().drain() {
        let _ = stop_tx.send(true);
        service.unsubscribe_events(&sub_id);
    }
    service.wake_waiters();
}

//! A subscription is a delivery mechanism, not the lifetime of its run.
//! Check an interrupted or silent feed against the same accepted request.
use super::*;
use crate::agent::contract::session_port::RunEventKind;
use std::time::Duration;

#[cfg(test)]
#[path = "../../../../../../tests/regression/chat/integration/po_client/server_access/agent/channel/client/follow.rs"]
mod integration_tests;

const SILENT: Duration = Duration::from_secs(20);
pub(super) const MIN_RETRY: Duration = Duration::from_millis(250);
pub(super) const MAX_RETRY: Duration = Duration::from_secs(30);

pub(super) struct Follow {
    owner: Weak<Shared>,
    session: String,
    run: String,
    request: String,
}

impl Follow {
    fn cursor(&self) -> Option<u64> {
        self.owner
            .upgrade()?
            .sessions
            .active_cursor(&self.session, &self.run)
    }

    // Never hold the owner across network waits. Its Drop cancels this task.
    pub(super) async fn connection(shared: &Weak<Shared>) -> Option<AgentSessionClient> {
        let connector = {
            let owner = shared.upgrade()?;
            if let Some(client) = owner
                .client
                .lock()
                .unwrap()
                .as_ref()
                .filter(|c| c.is_open())
            {
                return Some(owner.scoped_client(client.clone()));
            }
            owner.connector.clone()
        };
        let opened = connector.connect().await.ok()?;
        let owner = shared.upgrade()?;
        let mut slot = owner.client.lock().unwrap();
        if let Some(client) = slot.as_ref().filter(|c| c.is_open()) {
            return Some(owner.scoped_client(client.clone()));
        }
        *slot = Some(opened.clone());
        Some(owner.scoped_client(opened))
    }

    fn apply(&self, event: &RunEvent) -> bool {
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        if event.run_id == self.run && owner.sessions.apply_pushed_event(&self.session, event) {
            notify_shared(&owner);
            return true;
        }
        false
    }

    async fn reconcile(&self, client: &AgentSessionClient) {
        let Some(seq) = self.cursor() else { return };
        let receipt = if self.request.is_empty() {
            None
        } else {
            match client.receipt(self.request.clone()).await {
                Ok(run) => run,
                Err(err) if err.code == SessionPortErrorCode::Unsupported => None,
                Err(_) => return,
            }
        };
        let run = match receipt {
            Some(run) => run,
            None => {
                // History-only runs may not have a submission receipt on this Server.
                let Ok(runs) = client.get_runs(self.session.clone()).await else {
                    return;
                };
                let Some(run) = runs.into_iter().find(|r| r.id == self.run) else {
                    return;
                };
                run
            }
        };
        if run.id != self.run
            || run.session_id != self.session
            || (!self.request.is_empty() && run.request_id != self.request)
            || run.sequence < seq
            || (run.sequence == seq && !run.state.is_terminal())
        {
            return;
        }
        // Use the ordinary sequence and terminal guards, publishing both the
        // final content and the lifecycle transition in one revision.
        self.apply(&RunEvent {
            run_id: self.run.clone(),
            seq: run.sequence,
            kind: RunEventKind::Reset { run: Box::new(run) },
        });
    }

    async fn run(&self) {
        let mut retry = MIN_RETRY;
        let mut reconnecting = false;
        while self.cursor().is_some() {
            if reconnecting {
                tokio::time::sleep(retry).await;
                retry = (retry * 2).min(MAX_RETRY);
            }
            let reconnect = reconnecting;
            reconnecting = true;
            let Some(client) = Self::connection(&self.owner).await else {
                continue;
            };
            if reconnect {
                self.reconcile(&client).await;
            }
            let Some(cursor) = self.cursor() else { break };
            let mut sub = match client.subscribe_run_events(self.run.clone(), cursor).await {
                Ok(sub) => sub,
                Err(e)
                    if matches!(
                        e.code,
                        SessionPortErrorCode::Unauthorized
                            | SessionPortErrorCode::PermissionDenied
                            | SessionPortErrorCode::InvalidInput
                    ) =>
                {
                    break;
                }
                Err(_) => continue,
            };
            let mut check = None;
            let mut deadline = tokio::time::Instant::now() + SILENT;
            while self.cursor().is_some() {
                // A slow receipt lookup must never block text or a terminal push.
                tokio::select! {
                    event = sub.events.recv() => {
                        let Some(event) = event else { break };
                        if event.run_id != self.run { continue; }
                        // Never splice a suffix over a missing delta. Reconnect from
                        // the last applied cursor, unless the frame is a full snapshot.
                        if !matches!(&event.kind, RunEventKind::Reset { .. } | RunEventKind::Terminal { .. })
                            && self.cursor().is_some_and(|seq| event.seq > seq.saturating_add(1))
                        {
                            break;
                        }
                        if self.apply(&event) {
                            retry = MIN_RETRY;
                            deadline = tokio::time::Instant::now() + SILENT;
                        }
                    }
                    _ = tokio::time::sleep_until(deadline), if check.is_none() => {
                        check = Some(Box::pin(self.reconcile(&client)));
                    }
                    _ = async { check.as_mut().unwrap().await }, if check.is_some() => {
                        check = None;
                        deadline = tokio::time::Instant::now() + SILENT;
                    }
                }
            }
            if sub.is_push && client.is_open() {
                let _ = client.unsubscribe_events(sub.subscription_id).await;
            }
        }
    }
}

impl AgentClient {
    pub(super) fn ensure_push_subscription(&self, run: &DurableRun) {
        if run.session_id.is_empty() || run.id.is_empty() || !run.state.is_active() {
            return;
        }
        let mut subs = self.shared.subscriptions.lock().unwrap();
        if subs
            .get(&run.id)
            .is_some_and(|existing| !existing.is_finished())
        {
            return;
        }
        let follow = Follow {
            owner: Arc::downgrade(&self.shared),
            session: run.session_id.clone(),
            run: run.id.clone(),
            request: run.request_id.clone(),
        };
        let handle = runtime().spawn(async move {
            follow.run().await;
            if let Some(owner) = follow.owner.upgrade() {
                owner.subscriptions.lock().unwrap().remove(&follow.run);
            }
        });
        subs.insert(run.id.clone(), handle);
    }
}

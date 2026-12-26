//! Discover turns admitted by another view. A chat watch does not stream
//! tokens, keep a runtime alive, or replace each run's own recovery cursor.
use super::follow::{Follow, MAX_RETRY, MIN_RETRY};
use super::*;
use crate::agent::contract::session_port::RunEventKind;

impl AgentClient {
    pub(super) fn watch_bound_chat(&self) {
        let SessionBindingMode::BoundSaved {
            session_id,
            runtime_id,
        } = self.shared.binding_mode.lock().unwrap().clone()
        else {
            return;
        };
        // Do not subscribe history probes, unopened cards, or draft tabs.
        let listeners = self.shared.listeners.lock().unwrap();
        if listeners.is_empty() {
            return;
        }
        let mut watch = self.shared.watch.lock().unwrap();
        if watch.as_ref().is_some_and(|stop| !stop.is_closed()) {
            return;
        }
        let (stop, cancel) = tokio::sync::oneshot::channel();
        *watch = Some(stop);
        let owner = Arc::downgrade(&self.shared);
        runtime().spawn(watch_chat(owner, session_id, runtime_id, cancel));
    }
}

async fn watch_chat(
    owner: Weak<Shared>,
    session: String,
    provider: String,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
) {
    let mut retry = MIN_RETRY;
    loop {
        let connection = tokio::select! {
            _ = &mut cancel => return,
            client = Follow::connection(&owner) => client,
        };
        if let Some(client) = connection {
            let registered = client.watch_session(session.clone()).await;
            match registered {
                Ok(mut sub) => {
                    // Subscribe first, then reconcile: a simultaneous submission
                    // may appear twice, but cannot fall between snapshot and push.
                    let follow = async {
                        let Some(before) =
                            owner.upgrade().map(|s| s.sessions.known_run_ids(&session))
                        else {
                            return Ok(());
                        };
                        let (header, runs) = client.session_runs(session.clone()).await?;
                        let mut ids = std::collections::HashSet::new();
                        if header.as_ref().and_then(|s| s.provider_id.as_deref()) != Some(&provider)
                            || runs.iter().any(|r| {
                                r.id.is_empty()
                                    || !ids.insert(&r.id)
                                    || r.provider_id.as_ref().is_some_and(|p| p != &provider)
                            })
                        {
                            return Err(SessionPortError::conflict(
                                "The saved Agent does not match this chat on the Server.",
                            ));
                        }
                        let mut confirmed = {
                            let Some(shared) = owner.upgrade() else {
                                return Ok(());
                            };
                            let tab = AgentClient { shared };
                            tab.shared
                                .sessions
                                .install_title(&session, header.and_then(|s| s.title));
                            let active: Vec<_> = runs
                                .iter()
                                .filter(|r| r.state.is_active())
                                .cloned()
                                .collect();
                            let confirmed = tab
                                .shared
                                .sessions
                                .install_watch_snapshot(&session, &before, runs);
                            for run in &active {
                                tab.ensure_push_subscription(run);
                            }
                            tab.notify_listeners();
                            confirmed
                        };
                        retry = MIN_RETRY;
                        while let Some(event) = sub.events.recv().await {
                            let RunEventKind::Reset { run } = event.kind else {
                                continue;
                            };
                            if event.seq != 0
                                || run.sequence != 0
                                || run.id.is_empty()
                                || run.id != event.run_id
                                || run.session_id != session
                                || run.provider_id.as_ref() != Some(&provider)
                                || run.request_id.is_empty()
                                || !run.state.is_active()
                            {
                                continue;
                            }
                            let Some(shared) = owner.upgrade() else { break };
                            let tab = AgentClient { shared };
                            tab.shared.sessions.track_admission(&run, &mut confirmed);
                            tab.ensure_push_subscription(&run);
                            tab.notify_listeners();
                        }
                        Ok(())
                    };
                    let result = tokio::select! {
                        biased;
                        _ = &mut cancel => None,
                        result = follow => Some(result),
                    };
                    if client.is_open() {
                        let _ = client.unsubscribe_events(sub.subscription_id).await;
                    }
                    match result {
                        None => return,
                        Some(Err(error)) if !retryable(&error) => return,
                        _ => {}
                    }
                }
                Err(error) if !retryable(&error) => return,
                Err(_) => {}
            }
        }
        tokio::select! {
            _ = &mut cancel => return,
            _ = tokio::time::sleep(retry) => retry = (retry * 2).min(MAX_RETRY),
        }
    }
}

fn retryable(error: &SessionPortError) -> bool {
    !matches!(
        error.code,
        SessionPortErrorCode::Unauthorized
            | SessionPortErrorCode::PermissionDenied
            | SessionPortErrorCode::NotFound
            | SessionPortErrorCode::Unsupported
            | SessionPortErrorCode::InvalidInput
            | SessionPortErrorCode::Conflict
    )
}

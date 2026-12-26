//! A saved tab is never a draft. Fence sends before scheduling IO and
//! publish the binding only after the Server has identified this conversation.
use super::*;

impl AgentClient {
    pub(crate) fn restoring(&self) -> bool {
        matches!(
            *self.shared.binding_mode.lock().unwrap(),
            SessionBindingMode::Restoring { .. }
        )
    }

    fn begin_restore(&self, sid: &str, expected: Option<&str>) -> Result<(), SessionPortError> {
        let mut mode = self.shared.binding_mode.lock().unwrap();
        if sid.trim().is_empty() || mode.session_id().is_some() {
            return Err(SessionPortError::conflict("Cannot rebind a chat."));
        }
        let hint = expected.filter(|id| !id.trim().is_empty());
        if let (Some(current), Some(expected)) = (mode.runtime_id(), hint)
            && current != expected
        {
            return Err(SessionPortError::conflict(
                "This chat is bound to another Agent.",
            ));
        }
        *mode = SessionBindingMode::Restoring {
            session_id: sid.to_owned(),
            expected_runtime_id: hint.or(mode.runtime_id()).map(str::to_owned),
        };
        Ok(())
    }

    /// Called on a fresh tab client, before the controller's first frame.
    pub fn restore_saved_session(
        &self,
        sid: String,
        expected: Option<String>,
    ) -> Result<(), SessionPortError> {
        self.begin_restore(&sid, expected.as_deref())?;
        let loader = self.clone();
        runtime().spawn_blocking(move || {
            let _ = loader.finish_restore();
        });
        Ok(())
    }

    /// Blocking variant for history browsers already running on a worker.
    pub fn open_saved_session(
        &self,
        sid: &str,
        expected: Option<&str>,
    ) -> Result<(), SessionPortError> {
        self.begin_restore(sid, expected)?;
        self.finish_restore()
    }

    pub fn bind_saved_session(&self, sid: String, expected: Option<String>) {
        let _ = self.open_saved_session(&sid, expected.as_deref());
    }

    pub(super) fn retry_restore(&self) -> Result<(), SessionPortError> {
        if self.shared.restore_error.lock().unwrap().take().is_none() {
            return Err(SessionPortError::conflict("No failed restore to retry."));
        }
        self.notify_listeners();
        self.finish_restore()
    }

    fn finish_restore(&self) -> Result<(), SessionPortError> {
        let result = self.read_binding();
        if let Err(error) = &result {
            *self.shared.restore_error.lock().unwrap() = Some(error.clone());
        }
        self.notify_listeners();
        result
    }

    fn read_binding(&self) -> Result<(), SessionPortError> {
        let restoring = self.shared.binding_mode.lock().unwrap().clone();
        let SessionBindingMode::Restoring {
            session_id,
            expected_runtime_id,
        } = &restoring
        else {
            return Err(SessionPortError::conflict("No saved chat to restore."));
        };
        let sid = session_id.clone();
        let (header, runs) = self.with_client(|c| async move { c.session_runs(sid).await })?;
        self.shared.sessions.install_listing(session_id, &runs);
        // Older ServerConnections: use an exact entry from the same authorized folder,
        // never the first available Agent or a possibly mislabelled last run.
        let summary = match header {
            Some(header) => Some(header),
            None => {
                let mut entries = self
                    .list_sessions_with_options(0, true)?
                    .into_iter()
                    .filter(|s| s.id == *session_id);
                let first = entries.next();
                if entries.any(|other| {
                    first
                        .as_ref()
                        .is_some_and(|s| s.provider_id != other.provider_id)
                }) {
                    return Err(SessionPortError::conflict(
                        "The Server lists conflicting Agents for this chat.",
                    ));
                }
                first
            }
        };
        self.shared
            .sessions
            .install_title(session_id, summary.as_ref().and_then(|s| s.title.clone()));
        let runtime_id = summary
            .and_then(|s| s.provider_id)
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| {
                SessionPortError::not_found("The Server could not confirm this chat's Agent.")
            })?;
        if expected_runtime_id
            .as_ref()
            .is_some_and(|id| id != &runtime_id)
        {
            return Err(SessionPortError::conflict(
                "The saved Agent does not match this chat on the Server.",
            ));
        }
        {
            let mut mode = self.shared.binding_mode.lock().unwrap();
            if *mode != restoring {
                return Err(SessionPortError::conflict(
                    "The chat changed while opening.",
                ));
            }
            self.shared.selected.lock().unwrap().provider_id = Some(runtime_id.clone());
            *mode = SessionBindingMode::BoundSaved {
                session_id: session_id.clone(),
                runtime_id,
            };
        }
        for run in runs.iter().filter(|run| run.state.is_active()) {
            self.ensure_push_subscription(run);
        }
        self.watch_bound_chat();
        // The session is prepared, but discovery belongs to the active
        // panel. Reading history must not start a model inspection.
        *self.shared.preparation.lock().unwrap() = AgentSessionPreparation::Ready;
        Ok(())
    }
}

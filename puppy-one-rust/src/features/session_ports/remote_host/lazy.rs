//! [`LazyRemoteAgentSessionPort`]: a chat on another computer that opens
//! before the computer answers, reaching it through the shared host pool.
use super::port::RemoteAgentSessionPort;
use crate::agent::contract::session_port::{
    AgentSessionPort, DisplayRead, DurableRun, MachineCapabilities, RunEvent, RunSessions,
    SessionControlAction, SessionPortError, SessionPortErrorCode, SessionStatus, SessionSummary,
    SubmitTurn,
};
use crate::workspace::hosts::remote::{Hosts, runtime};
use std::sync::{Arc, Mutex};

/// Zero-blocking lazy [`AgentSessionPort`] wrapper over [`Hosts::agent_session`].
///
/// Instantiated synchronously on the UI thread (`0ms`) when opening a remote
/// computer's session in ADE View; lazily opens Channel 1 over SSH on the
/// controller's background worker thread, reconnects cleanly after transient
/// drops, and formats `app_not_running` into a localized message naming the
/// remote computer without touching Channel 2 file access.
pub struct LazyRemoteAgentSessionPort {
    hosts: Arc<Hosts>,
    folder_id: String,
    device_name: String,
    cached: Mutex<Option<Arc<RemoteAgentSessionPort>>>,
    /// The chat's sessions, kept across reconnects.
    sessions: RunSessions,
}

impl LazyRemoteAgentSessionPort {
    pub fn new(hosts: Arc<Hosts>, folder_id: String, device_name: String) -> Self {
        Self {
            hosts,
            folder_id,
            device_name,
            cached: Mutex::new(None),
            sessions: RunSessions::new(None),
        }
    }

    fn run_async<F, T>(&self, future: F) -> T
    where
        F: std::future::Future<Output = T>,
    {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
            Err(_) => runtime().block_on(future),
        }
    }

    fn port(&self) -> Result<Arc<RemoteAgentSessionPort>, SessionPortError> {
        if let Some(port) = self.cached.lock().unwrap().clone() {
            return Ok(port);
        }
        let hosts = self.hosts.clone();
        let folder_id = self.folder_id.clone();
        let opened = self.run_async(async move {
            hosts
                .agent_session(&folder_id)
                .await
                .map(RemoteAgentSessionPort::new)
        });
        match opened {
            Ok(port) => {
                let port = Arc::new(port);
                *self.cached.lock().unwrap() = Some(port.clone());
                Ok(port)
            }
            Err(err) => Err(self.map_host_error(err)),
        }
    }

    fn map_host_error(&self, err: crate::workspace::hosts::lines::HostError) -> SessionPortError {
        if err.code == "app_not_running" {
            return self.localized_app_not_running();
        }
        if err.status == 401 || err.status == 403 || err.code == "folder_unavailable" {
            return SessionPortError::new(
                SessionPortErrorCode::PermissionDenied,
                crate::localization::t("hosts.folder.denied"),
                false,
            );
        }
        if matches!(
            err.code.as_str(),
            "device_offline" | "device_disconnected" | "device_timeout" | "network_unavailable"
        ) || err.status == 0
        {
            return SessionPortError::new(
                SessionPortErrorCode::Unavailable,
                crate::localization::tf(
                    "hosts.folder.offline",
                    &[("computer", self.device_name.clone().into())],
                ),
                true,
            );
        }
        SessionPortError::unavailable(err.code)
    }

    fn localized_app_not_running(&self) -> SessionPortError {
        SessionPortError::new(
            SessionPortErrorCode::AppNotRunning,
            crate::localization::tf(
                "hosts.agent.appNotRunning",
                &[("computer", self.device_name.clone().into())],
            ),
            true,
        )
    }

    fn map_port_error(&self, err: SessionPortError) -> SessionPortError {
        if matches!(
            err.code,
            SessionPortErrorCode::Unavailable | SessionPortErrorCode::AppNotRunning
        ) {
            *self.cached.lock().unwrap() = None;
        }
        if err.code == SessionPortErrorCode::AppNotRunning {
            return self.localized_app_not_running();
        }
        err
    }

    fn with_port<T>(
        &self,
        f: impl FnOnce(&RemoteAgentSessionPort) -> Result<T, SessionPortError>,
    ) -> Result<T, SessionPortError> {
        let port = self.port()?;
        f(&port).map_err(|err| self.map_port_error(err))
    }
}

impl AgentSessionPort for LazyRemoteAgentSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        self.port()
            .map(|p| p.capabilities())
            .unwrap_or_else(|_| MachineCapabilities::remote_host(Vec::new()))
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.with_port(|p| p.list_sessions(limit))
    }

    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.with_port(|p| p.get_runs(session_id))
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        let run = self.with_port(|p| p.submit(turn))?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn receipt(&self, request_id: &str) -> Result<Option<DurableRun>, SessionPortError> {
        self.with_port(|p| p.receipt(request_id))
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.with_port(|p| p.poll_events(run_id, after_seq))
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        let run = self.with_port(|p| p.control(run_id, action))?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn status(&self, session_id: Option<&str>) -> SessionStatus {
        self.sessions.status(session_id)
    }

    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        self.sessions.read_display(self, session_id, after_revision)
    }
}

//! [`LazyRemoteAgentSessionPort`]: a chat on another computer that opens
//! before the computer answers, reaching it through the shared host pool.
use super::port::RemoteAgentSessionPort;
use crate::agent::contract::session_port::{
    AgentSessionPort, DisplayRead, DurableRun, MachineCapabilities, RunEvent, RunSessions,
    RunSource, SessionControlAction, SessionPortError, SessionPortErrorCode, SessionStatus,
    SessionSummary, SubmitTurn,
};
use crate::workspace::hosts::remote::{Hosts, runtime};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct LazySelectedControls {
    provider_id: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
}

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
    cached_capabilities: Mutex<Option<MachineCapabilities>>,
    selected_controls: Mutex<LazySelectedControls>,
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
            cached_capabilities: Mutex::new(None),
            selected_controls: Mutex::default(),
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
        match self.port() {
            Ok(port) => {
                let caps = port.capabilities();
                if !caps.providers.is_empty() {
                    *self.cached_capabilities.lock().unwrap() = Some(caps.clone());
                }
                caps
            }
            Err(_) => MachineCapabilities::remote_host(Vec::new()),
        }
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.with_port(|p| p.list_sessions(limit))
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        {
            let mut selected = self.selected_controls.lock().unwrap();
            if turn.provider_id.is_some() {
                selected.provider_id = turn.provider_id.clone();
            }
            if turn.model_id.is_some() {
                selected.model = turn.model_id.clone();
            }
            if turn.effort.is_some() {
                selected.effort = turn.effort.clone();
            }
            if turn.mode_id.is_some() {
                selected.mode = turn.mode_id.clone();
            }
        }
        let run = self.with_port(|p| p.submit(turn))?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        if let SessionControlAction::SetControls {
            model,
            effort,
            mode,
        } = &action
        {
            let mut selected = self.selected_controls.lock().unwrap();
            if model.is_some() {
                selected.model = model.clone();
            }
            if effort.is_some() {
                selected.effort = effort.clone();
            }
            if mode.is_some() {
                selected.mode = mode.clone();
            }
        }
        let run = self.with_port(|p| p.control(run_id, action))?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn status(&self, session_id: Option<&str>) -> SessionStatus {
        let mut status = self.sessions.status(session_id);
        if status.controls.is_empty()
            && let Some(caps) = self.cached_capabilities.lock().unwrap().clone()
        {
            let selected = self.selected_controls.lock().unwrap().clone();
            let provider = selected
                .provider_id
                .as_deref()
                .and_then(|pid| caps.providers.iter().find(|p| p.id == pid))
                .or_else(|| caps.providers.first());
            if let Some(provider) = provider {
                status.controls = provider.session_controls(
                    selected.model.as_deref(),
                    selected.effort.as_deref(),
                    selected.mode.as_deref(),
                );
            }
        }
        status
    }

    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        self.sessions.read_display(self, session_id, after_revision)
    }
}

/// The other computer reports its sessions' turns as runs.
impl RunSource for LazyRemoteAgentSessionPort {
    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.with_port(|p| p.get_runs(session_id))
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.with_port(|p| p.poll_events(run_id, after_seq))
    }
}

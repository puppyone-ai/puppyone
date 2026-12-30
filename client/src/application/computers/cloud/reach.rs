//! Waking the person's cloud computer and finding its PuppyOne Server.
use super::Pace;
use super::wake::{format_wake_error, open_and_wait_until_running_detailed};
use crate::agent::contract::session_port::{SessionPortError, SessionPortErrorCode};
use crate::localization::t;
use crate::cloud_access::computers::Client;
use crate::server_access::protocol::Capability;
use crate::{
    application::computers::Device,
    server_access::connections::{ServerConnections, runtime},
};
use std::sync::Arc;
use std::time::Instant;

/// Where a cloud computer's Server shares its workspace for Agents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudComputerEndpoint {
    pub device_id: String,
    pub folder_id: String,
    /// What the computer is called among the person's computers.
    pub name: String,
}

/// Wakes a cloud computer and finds its Server (it blocks: off the UI thread).
pub type Reach = Arc<dyn Fn() -> Result<CloudComputerEndpoint, SessionPortError> + Send + Sync>;

/// What waiting for the computer's Server reports as its phase.
pub const SERVER_PHASE: &str = "host";

/// Wakes `project_id`'s cloud computer, then waits (up to
/// [`Pace::server_wait`]) until its Server has enrolled and answers among the
/// person's computers in `servers`.
pub fn reach(
    client: &Client,
    servers: &ServerConnections,
    project_id: &str,
    pace: Pace,
) -> Result<CloudComputerEndpoint, SessionPortError> {
    reach_with(client, servers, project_id, pace, |_| {})
}

/// [`reach()`], saying each phase on the way: the computer's own (`queued`,
/// `starting`, ...), then [`SERVER_PHASE`] while its Server is awaited.
pub fn reach_with(
    client: &Client,
    servers: &ServerConnections,
    project_id: &str,
    pace: Pace,
    on_phase: impl FnMut(&str),
) -> Result<CloudComputerEndpoint, SessionPortError> {
    reach_reporting(client, servers, project_id, pace, on_phase, |_| {})
}

pub(super) fn reach_reporting(
    client: &Client,
    servers: &ServerConnections,
    project_id: &str,
    pace: Pace,
    mut on_phase: impl FnMut(&str),
    on_failure: impl FnOnce(crate::cloud_access::failure::Described),
) -> Result<CloudComputerEndpoint, SessionPortError> {
    let computer = open_and_wait_until_running_detailed(client, project_id, pace, &mut on_phase)
        .map_err(|error| {
            let detail = error.description();
            on_failure(detail);
            SessionPortError::new(
                SessionPortErrorCode::Unavailable,
                format_wake_error(error),
                detail.action == crate::cloud_access::failure::Action::Retry,
            )
        })?;
    on_phase(SERVER_PHASE);
    let deadline = Instant::now() + pace.server_wait;
    let mut device = computer.server_device_id.clone();
    loop {
        if let Some(id) = device.as_deref() {
            match blocking(servers.catalog()) {
                Ok(devices) => {
                    if let Some(found) = answering(&devices, id) {
                        servers
                            .bind_folder(&found.device_id, &found.folder_id)
                            .map_err(|_| {
                                SessionPortError::new(
                                    SessionPortErrorCode::PermissionDenied,
                                    t("hosts.folder.denied"),
                                    false,
                                )
                            })?;
                        return Ok(found);
                    }
                }
                Err(error) if matches!(error.status, 401 | 403) => {
                    return Err(SessionPortError::new(
                        SessionPortErrorCode::PermissionDenied,
                        t("hosts.folder.denied"),
                        false,
                    ));
                }
                Err(_) => {}
            }
        }
        if Instant::now() >= deadline {
            let message = if device.is_some() {
                t("cloud.computer.hostNotAnswering")
            } else {
                t("cloud.computer.noHost")
            };
            return Err(SessionPortError::new(
                SessionPortErrorCode::Unavailable,
                message,
                device.is_some(),
            ));
        }
        std::thread::sleep(pace.wake_poll.min(deadline.saturating_duration_since(Instant::now())));
        if device.is_none() && Instant::now() < deadline {
            match client.status(project_id) {
                Ok(Some(status)) if super::wake::same_computer(&computer, &status)
                    && status.is_running() && status.operation_error().is_none() => {
                    device = status.server_device_id;
                }
                Err(error) if matches!(error.status_code(), Some(401 | 403)) => {
                    return Err(SessionPortError::new(
                        SessionPortErrorCode::PermissionDenied,
                        t("hosts.folder.denied"),
                        false,
                    ));
                }
                Err(error) if super::wake::is_transient_open_error(&error) => {}
                _ => return Err(SessionPortError::new(
                    SessionPortErrorCode::Unavailable, t("cloud.computer.noHost"), true,
                )),
            }
        }
    }
}

/// The computer was set up before Agents ran on it: it has no Server, and
/// waiting longer does not change that (a new cloud computer does).
pub fn is_missing_server(error: &SessionPortError) -> bool {
    error.code == SessionPortErrorCode::Unavailable && !error.retryable
}

/// The device `id` once it is online with a folder to share.
fn answering(devices: &[Device], id: &str) -> Option<CloudComputerEndpoint> {
    let device = devices.iter().find(|d| d.id.eq_ignore_ascii_case(id))?;
    let folder = device.resolve_folder(None, Capability::Agent)?;
    Some(CloudComputerEndpoint {
        device_id: device.id.clone(),
        folder_id: folder.id.clone(),
        name: device.name.clone(),
    })
}

pub(super) fn blocking<T>(future: impl std::future::Future<Output = T>) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
        Err(_) => runtime().block_on(future),
    }
}

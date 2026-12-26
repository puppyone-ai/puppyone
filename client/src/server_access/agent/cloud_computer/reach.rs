//! Waking the person's cloud computer and finding its PuppyOne Server.
use super::Pace;
use super::wake::{format_wake_error, open_and_wait_until_running_detailed};
use crate::agent::contract::session_port::{SessionPortError, SessionPortErrorCode};
use crate::localization::t;
use crate::cloud_access::agent_compute_api::Client;
use crate::server_access::protocol::Capability;
use crate::{
    application::computers::Device,
    server_access::connections::{ServerConnections, runtime},
};
use std::sync::Arc;
use std::time::Instant;

/// Where a cloud computer's Host shares its workspace for Agents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudComputerHost {
    pub device_id: String,
    pub folder_id: String,
    /// What the computer is called among the person's computers.
    pub name: String,
}

/// Wakes a cloud computer and finds its Host (it blocks: off the UI thread).
pub type Reach = Arc<dyn Fn() -> Result<CloudComputerHost, SessionPortError> + Send + Sync>;

/// What waiting for the computer's Host reports as its phase.
pub const HOST_PHASE: &str = "host";

/// Wakes `project_id`'s cloud computer, then waits (up to
/// [`Pace::host_wait`]) until its Host has enrolled and answers among the
/// person's computers in `hosts`.
pub fn reach(
    client: &Client,
    hosts: &ServerConnections,
    project_id: &str,
    pace: Pace,
) -> Result<CloudComputerHost, SessionPortError> {
    reach_with(client, hosts, project_id, pace, |_| {})
}

/// [`reach()`], saying each phase on the way: the computer's own (`queued`,
/// `starting`, ...), then [`HOST_PHASE`] while its Host is awaited.
pub fn reach_with(
    client: &Client,
    hosts: &ServerConnections,
    project_id: &str,
    pace: Pace,
    mut on_phase: impl FnMut(&str),
) -> Result<CloudComputerHost, SessionPortError> {
    let computer = open_and_wait_until_running_detailed(client, project_id, pace, &mut on_phase)
        .map_err(|error| {
            SessionPortError::new(
                SessionPortErrorCode::Unavailable,
                format_wake_error(error),
                true,
            )
        })?;
    on_phase(HOST_PHASE);
    let deadline = Instant::now() + pace.host_wait;
    let mut device = computer.host_device_id;
    loop {
        if let Some(id) = device.as_deref() {
            match blocking(hosts.catalog()) {
                Ok(devices) => {
                    if let Some(found) = answering(&devices, id) {
                        hosts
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
        std::thread::sleep(pace.wake_poll);
        if device.is_none()
            && let Ok(Some(status)) = client.status(project_id)
        {
            device = status.host_device_id;
        }
    }
}

/// The computer was set up before Agents ran on it: it has no Host, and
/// waiting longer does not change that (a new cloud computer does).
pub fn is_no_host(error: &SessionPortError) -> bool {
    error.code == SessionPortErrorCode::Unavailable && !error.retryable
}

/// The device `id` once it is online with a folder to share.
fn answering(devices: &[Device], id: &str) -> Option<CloudComputerHost> {
    let device = devices.iter().find(|d| d.id.eq_ignore_ascii_case(id))?;
    let folder = device.resolve_folder(None, Capability::Agent)?;
    Some(CloudComputerHost {
        device_id: device.id.clone(),
        folder_id: folder.id.clone(),
        name: device.name.clone(),
    })
}

fn blocking<T>(future: impl std::future::Future<Output = T>) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
        Err(_) => runtime().block_on(future),
    }
}

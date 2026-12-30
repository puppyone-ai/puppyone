//! Resolve names only once. Recheck the selected registration before dialing.
use super::computers::{Device, remote_commands};
use crate::server_access::{ServerError, apps::AppsClient, connections::ServerConnections};
pub use po_contracts::apps::{Action, Request, Response, valid_id};

pub async fn request(
    servers: &ServerConnections,
    devices: &[Device],
    computer: &str,
    request: &Request,
) -> Result<Response, ServerError> {
    let device = remote_commands::resolve(devices, computer)
        .map_err(|s| ServerError::new(s.split(':').next().unwrap_or("wrong_target")))?;
    AppsClient(servers).request(device, request).await
}

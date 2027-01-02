//! Resolve names only once. Recheck selected registrations before dialing.
use super::computers::{Device, remote_commands};
use crate::server_access::ServerError;
pub use crate::server_access::apps::Session;
pub use po_contracts::apps::{Action, Invocation, Origin, Request, Response, access, valid_id};
pub async fn local() -> Result<Session, ServerError> {
    Session::local().await
}
pub async fn connect(
    servers: &crate::server_access::connections::ServerConnections,
    devices: &[Device],
    computer: &str,
) -> Result<Session, ServerError> {
    let device = remote_commands::resolve(devices, computer)
        .map_err(|s| ServerError::new(s.split(':').next().unwrap_or("wrong_target")))?;
    Session::remote(servers, device, false).await
}
pub async fn request(
    servers: &crate::server_access::connections::ServerConnections,
    devices: &[Device],
    computer: &str,
    request: &Request,
) -> Result<Response, ServerError> {
    if !request.valid() {
        return Err(ServerError::new("invalid_request"));
    }
    connect(servers, devices, computer)
        .await?
        .request(request)
        .await
}

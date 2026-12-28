//! Open the signed Cloud relay. The viewer never handles proof headers.
use crate::application::screen::ScreenFailure;
use crate::cloud_access::{
    account::{Broker, Cancellation, ServerTunnel, model::Binding},
    devices::status::{caller_headers_for_account, note_caller_refusal},
};

pub(crate) fn personal_screen(
    broker: &std::sync::Arc<Broker>,
    binding: &Binding,
    device: &str,
    cancel: &Cancellation,
) -> Result<ServerTunnel, ScreenFailure> {
    use ScreenFailure::*;
    let device = uuid::Uuid::parse_str(device)
        .map_err(|_| Failed)?
        .to_string();
    let headers =
        caller_headers_for_account(broker, binding, "screen", &device, cancel).map_err(Caller)?;
    let mut url = url::Url::parse(binding.environment.api()).map_err(|_| Failed)?;
    url.set_path(&format!("/api/v1/hosts/devices/{device}/screen"));
    url.set_scheme(if url.scheme() == "https" { "wss" } else { "ws" })
        .map_err(|_| Failed)?;
    broker
        .server_tunnel_with_headers(binding, &url, &headers, cancel)
        .map_err(|error| {
            note_caller_refusal(binding, &error);
            Signaling(error)
        })
}

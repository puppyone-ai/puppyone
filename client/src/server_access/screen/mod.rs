//! Personal screen protocol over an authenticated socket. No account or endpoint selection.
pub mod stream;
use crate::application::screen::{
    DisplayInfo, PreviewGroup, ScreenCapabilities, ScreenFailure, SelectionError,
};
use futures_util::{SinkExt, StreamExt};
use po_transport::{
    auth::{Cancellation, ScreenSocket, ServerTunnel},
    screen::{ConnectedScreen, IceServerSpec},
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

pub(crate) struct AdmittedDisplay {
    pub transport: ConnectedScreen,
    pub capabilities: ScreenCapabilities,
    pub display: String,
    pub group: Option<PreviewGroup>,
}

/// Personal screen routing shared by desktop and mobile. Pin the current registration
/// and rollout at selection; only the authenticated probe can offer control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenClient {
    pub(crate) registration: String,
    pub(crate) allow_control: bool,
}

impl ScreenClient {
    pub fn for_device(device: &crate::application::computers::Device) -> Option<Self> {
        use crate::application::computers::{Availability, Operation};
        Some(Self {
            registration: device.screen_registration()?.to_owned(),
            allow_control: device.availability(Operation::Control) == Availability::ProbeRequired,
        })
    }

    pub(crate) async fn admit(
        &self,
        mut socket: ServerTunnel,
        display: Option<&str>,
        parent: Option<&str>,
        cancel: Cancellation,
        alternatives: &mut Vec<DisplayInfo>,
    ) -> Result<AdmittedDisplay, ScreenFailure> {
        use ScreenFailure::*;
        let hello = read(&mut socket).await?;
        if hello["type"] != "displays" || hello["ticket"].as_str().is_none_or(str::is_empty) {
            return Err(Failed);
        }
        let mut caps: ScreenCapabilities =
            serde_json::from_value(hello.clone()).map_err(|_| Failed)?;
        let decision = match caps.choose(
            display,
            hello["max_displays"].as_u64(),
            self.allow_control,
            parent.is_some(),
        ) {
            Ok(decision) => decision,
            Err(SelectionError::NoDesktop)
                if display.is_some() && parent.is_none() && caps.validate().is_ok() =>
            {
                *alternatives = caps.displays;
                return Err(NoDesktop);
            }
            Err(error) => return Err(error.into()),
        };
        let selected = decision.display.clone();
        caps.control = decision.control;
        let mut selection = json!({"type":"select","ticket":hello["ticket"],"display":selected,"control":caps.control});
        if let Some(parent) = parent {
            selection["parent"] = json!(parent);
        }
        socket
            .send(Message::Text(selection.to_string().into()))
            .await
            .map_err(|_| Offline)?;
        let ready = read(&mut socket).await?;
        if ready["type"] != "session" {
            return Err(Failed);
        }
        let grant = decision.admit(&ready)?;
        caps.control = grant.control;
        let ice_servers: Vec<IceServerSpec> =
            serde_json::from_value(ready["ice_servers"].clone()).map_err(|_| Failed)?;
        let (tx, cmd) = async_channel::bounded::<Vec<u8>>(64);
        let (events, rx) = async_channel::bounded(64);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _=cancel.cancelled()=>break,
                    next=cmd.recv()=>{
                        let Ok(bytes)=next else{break};
                        let Ok(raw)=String::from_utf8(bytes) else{break};
                        if socket.send(Message::Text(raw.into())).await.is_err(){break}
                    }
                    frame=socket.next()=>match frame{
                        Some(Ok(Message::Text(text))) if text.len()<=65536=>{
                            if events.try_send(text.as_bytes().to_vec()).is_err(){break}
                        }
                        Some(Ok(Message::Ping(_)|Message::Pong(_)))=>{},
                        _=>break
                    }
                }
            }
            let _ = events.try_send(br#"{"type":"error","code":"closed"}"#.to_vec());
            let _ = socket.close(None).await;
        });

        Ok(AdmittedDisplay {
            transport: ConnectedScreen::WebRtc {
                signal: ScreenSocket::from_channels(tx, rx).personal(),
                ice_servers,
                region: None,
            },
            capabilities: caps,
            display: selected,
            group: grant.group,
        })
    }
}

async fn read(socket: &mut ServerTunnel) -> Result<Value, ScreenFailure> {
    use ScreenFailure::*;
    // Ping and pong belong to WebSocket liveness. A Cloud admission can
    // involve a slow entitlement check before the first application frame.
    let text = loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) if text.len() <= 65536 => break text,
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(Message::Text(_))) => return Err(Failed),
            _ => return Err(Offline),
        }
    };
    let data: Value = serde_json::from_str(&text).map_err(|_| Failed)?;
    if data["type"] == "error" {
        return Err(match data["code"].as_str() {
            Some("desktop_plan_required") => PlanRequired,
            Some("disabled") => Disabled,
            Some("busy") => Busy,
            Some("no_desktop" | "display") => NoDesktop,
            _ => Failed,
        });
    }
    Ok(data)
}

#[cfg(test)]
#[path = "../../../../tests/regression/screen/unit/po_client/server_access/screen/mod.rs"]
mod unit_tests;

//! Machine-level screens. A file root is neither required nor accepted here.
pub mod stream;
use crate::cloud_access::account::{
    Broker, Cancellation, ScreenSocket, ServerTunnel, model::Binding,
};
use crate::cloud_access::{
    devices::status::{caller_headers_for_account, note_caller_refusal},
    sandbox::{ConnectedScreen, IceServerSpec, SandboxTarget, ScreenConnectError},
};
use futures_util::{SinkExt, StreamExt};
use po_transport::relay::runtime;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio_tungstenite::tungstenite::Message;

/// Personal screen routing shared by desktop and mobile. Pin the current registration
/// and rollout at selection; only the authenticated probe can offer control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenClient {
    registration: String,
    allow_control: bool,
}

impl ScreenClient {
    pub fn for_device(device: &crate::server_access::connections::Device) -> Option<Self> {
        use crate::application::computers::{Availability, Operation};
        Some(Self {
            registration: device.screen_registration()?.to_owned(),
            allow_control: device.availability(Operation::Control) == Availability::ProbeRequired,
        })
    }

    pub fn target(
        &self,
        broker: Arc<Broker>,
        binding: Binding,
        display: Option<String>,
    ) -> ScreenTarget {
        ScreenTarget::Personal {
            broker,
            binding,
            device: self.registration.clone(),
            display,
            allow_control: self.allow_control,
            preview_of: None,
        }
    }
}

#[derive(Clone)]
pub enum ScreenTarget {
    Cloud(SandboxTarget),
    Local(u16),
    Personal {
        broker: Arc<Broker>,
        binding: Binding,
        device: String,
        display: Option<String>,
        allow_control: bool,
        preview_of: Option<String>,
    },
}
#[derive(Clone, Default, Debug, Deserialize, PartialEq, Eq)]
pub struct DisplayInfo {
    pub id: String,
}
#[derive(Clone, Default, Debug, Deserialize)]
pub struct ScreenCapabilities {
    pub displays: Vec<DisplayInfo>,
    pub control: bool,
}
pub struct ScreenSession {
    pub transport: ConnectedScreen,
    pub capabilities: Option<ScreenCapabilities>,
    pub selected_display: Option<String>,
    group: Option<(String, usize)>,
}
impl ScreenSession {
    /// Only the gateway can bind a preview to the same login and Host connection.
    /// Reuse the primary's route, never its ticket, transport or input grant.
    pub fn preview(&self, primary: &ScreenTarget, id: &str) -> Option<ScreenTarget> {
        let (root, _) = self.group.as_ref()?;
        if self.selected_display.as_deref() == Some(id) {
            return None;
        }
        let display = self.capabilities.as_ref()?.select(Some(id))?;
        let ScreenTarget::Personal {
            broker,
            binding,
            device,
            preview_of: None,
            ..
        } = primary
        else {
            return None;
        };
        Some(ScreenTarget::Personal {
            broker: broker.clone(),
            binding: binding.clone(),
            device: device.clone(),
            display: Some(display.id.clone()),
            allow_control: false,
            preview_of: Some(root.clone()),
        })
    }

    pub fn display_limit(&self) -> usize {
        self.group.as_ref().map_or(1, |(_, limit)| *limit)
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum ScreenFailure {
    PlanRequired,
    HoursExhausted,
    Asleep,
    /// Failed on the requesting client, before the target could answer the probe.
    Caller(crate::cloud_access::account::Error),
    /// The signaling connection failed, not an explicit denial from the target.
    Signaling(crate::cloud_access::account::Error),
    Disabled,
    NoDesktop,
    Busy,
    Offline,
    Failed,
}
impl From<ScreenConnectError> for ScreenFailure {
    fn from(e: ScreenConnectError) -> Self {
        match e {
            ScreenConnectError::PlanRequired => Self::PlanRequired,
            ScreenConnectError::HoursExhausted => Self::HoursExhausted,
            ScreenConnectError::Asleep => Self::Asleep,
            ScreenConnectError::Failed => Self::Failed,
        }
    }
}
pub trait ScreenPort {
    fn connect(
        &self,
        prefer_webrtc: bool,
        cancel: &Cancellation,
    ) -> Result<ScreenSession, ScreenFailure>;
}
impl ScreenPort for ScreenTarget {
    fn connect(
        &self,
        prefer_webrtc: bool,
        cancel: &Cancellation,
    ) -> Result<ScreenSession, ScreenFailure> {
        use ScreenFailure::*;
        cancel.check().map_err(|_| Failed)?;
        let transport = match self {
            Self::Cloud(target) if prefer_webrtc => target.connect_screen_auto(cancel)?,
            Self::Cloud(target) => ConnectedScreen::Vnc(target.connect_screen(cancel)?),
            Self::Local(port) => {
                let address = std::net::SocketAddr::from(([127, 0, 0, 1], *port));
                let stream = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(3))
                    .map_err(|_| Failed)?;
                let _ = stream.set_nodelay(true);
                ConnectedScreen::Vnc(ScreenSocket::tcp(stream).map_err(|_| Failed)?)
            }
            Self::Personal {
                broker,
                binding,
                device,
                display,
                allow_control,
                preview_of,
            } => {
                let device = uuid::Uuid::parse_str(device)
                    .map_err(|_| Failed)?
                    .to_string();
                let headers =
                    caller_headers_for_account(broker, binding, "screen", &device, cancel)
                        .map_err(Caller)?;
                let mut url = url::Url::parse(binding.environment.api()).map_err(|_| Failed)?;
                url.set_path(&format!("/api/v1/hosts/devices/{device}/screen"));
                url.set_scheme(if url.scheme() == "https" { "wss" } else { "ws" })
                    .map_err(|_| Failed)?;
                let socket = broker
                    .host_tunnel_with_headers(binding, &url, &headers, cancel)
                    .map_err(|error| {
                        note_caller_refusal(binding, &error);
                        Signaling(error)
                    })?;
                return runtime().block_on(async {
                    tokio::select! {
                        _=cancel.cancelled()=>Err(Failed),
                        r=tokio::time::timeout(Duration::from_secs(15),admit(socket,display.as_deref(),*allow_control,preview_of.as_deref(),cancel.clone()))=>r.unwrap_or(Err(Offline))
                    }
                });
            }
        };
        Ok(ScreenSession {
            transport,
            capabilities: None,
            selected_display: None,
            group: None,
        })
    }
}

async fn read(socket: &mut ServerTunnel) -> Result<Value, ScreenFailure> {
    use ScreenFailure::*;
    let Some(Ok(Message::Text(text))) = socket.next().await else {
        return Err(Offline);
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

async fn admit(
    mut socket: ServerTunnel,
    display: Option<&str>,
    allow_control: bool,
    parent: Option<&str>,
    cancel: Cancellation,
) -> Result<ScreenSession, ScreenFailure> {
    use ScreenFailure::*;
    let hello = read(&mut socket).await?;
    if hello["type"] != "displays" || hello["ticket"].as_str().is_none_or(str::is_empty) {
        return Err(Failed);
    }
    let mut caps: ScreenCapabilities = serde_json::from_value(hello.clone()).map_err(|_| Failed)?;
    let mut ids = std::collections::HashSet::new();
    if !(1..=64).contains(&caps.displays.len())
        || caps
            .displays
            .iter()
            .any(|d| d.id.trim().is_empty() || d.id.chars().count() > 256 || !ids.insert(&d.id))
    {
        return Err(NoDesktop);
    }
    let limit = hello["max_displays"].as_u64().unwrap_or(1).clamp(1, 4) as usize;
    let limit = limit.min(caps.displays.len());
    caps.control &= allow_control && parent.is_none();
    let selected = caps.select(display).ok_or(NoDesktop)?.id.clone();
    let mut selection =
        json!({"type":"select","ticket":hello["ticket"],"display":selected,"control":caps.control});
    if let Some(parent) = parent {
        if limit == 1 || display.is_none() {
            return Err(Disabled);
        }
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
    if ready
        .get("display")
        .is_some_and(|d| d.as_str() != Some(&selected))
    {
        return Err(NoDesktop);
    }
    if parent.is_some() && ready["control"] != false {
        return Err(Disabled);
    }
    if let Some(grant) = ready.get("control") {
        caps.control &= grant == true;
    }
    let group = ready["subscription"]
        .as_str()
        .filter(|id| parent.is_none() && limit > 1 && uuid::Uuid::parse_str(id).is_ok())
        .map(|id| (id.to_owned(), limit));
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
    Ok(ScreenSession {
        transport: ConnectedScreen::WebRtc {
            signal: ScreenSocket::from_channels(tx, rx).personal(),
            ice_servers,
            region: None,
        },
        capabilities: Some(caps),
        selected_display: Some(selected),
        group,
    })
}

impl ScreenCapabilities {
    pub fn select(&self, id: Option<&str>) -> Option<&DisplayInfo> {
        let requested = id.unwrap_or(&self.displays.first()?.id);
        let mut matching = self
            .displays
            .iter()
            .filter(|d| !requested.trim().is_empty() && d.id == requested);
        let selected = matching.next()?;
        matching.next().is_none().then_some(selected)
    }
}
#[cfg(test)]
#[path = "../../../../tests/regression/hosts/unit/po_client/server_access/screen/mod.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../tests/regression/hosts/integration/po_client/server_access/screen/mod.rs"]
mod integration_tests;

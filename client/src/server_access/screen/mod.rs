//! Machine-level screens. A file root is neither required nor accepted here.
pub mod stream;
use crate::cloud_access::account::{Broker, Cancellation, ScreenSocket, ServerTunnel, model::Binding};
use crate::cloud_access::{
    devices::status::{caller_headers_for_account, note_caller_refusal},
    computers::sandbox::{ConnectedScreen, IceServerSpec, SandboxTarget, ScreenConnectError},
};
use futures_util::{SinkExt, StreamExt};
use po_transport::relay::runtime;
pub use crate::application::screen::{DisplayInfo, ScreenCapabilities};
use crate::application::screen::SelectionError;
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
    pub fn for_device(device: &crate::application::computers::Device) -> Option<Self> {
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
pub struct ScreenSession {
    pub transport: ConnectedScreen,
    pub capabilities: Option<ScreenCapabilities>,
    pub selected_display: Option<String>,
    /// Authenticated, bounded read-only invitations. No ticket or primary
    /// input channel is exposed to a thumbnail.
    pub previews: Vec<ScreenPreview>,
}

impl ScreenSession {
    pub fn display_limit(&self) -> usize {
        1 + self.previews.len()
    }
}

#[derive(Clone)]
pub struct ScreenPreview(ScreenTarget);

impl ScreenPreview {
    pub fn display(&self) -> &str {
        match &self.0 {
            ScreenTarget::Personal {
                display: Some(id), ..
            } => id,
            _ => unreachable!("only an admitted personal primary can create previews"),
        }
    }

    /// Re-admit each secondary on its own ticket and connection. There is no
    /// command handle on this API, including when the primary has control.
    #[cfg(feature = "screen-webrtc")]
    pub async fn stream(
        self,
        sink: impl stream::H264Sink,
        cancel: Cancellation,
    ) -> Result<(), ScreenFailure> {
        let expected = self.display().to_owned();
        let stop = cancel.clone();
        let target = self.0.clone();
        let session = runtime()
            .spawn_blocking(move || self.0.connect(true, &stop))
            .await
            .map_err(|_| ScreenFailure::Failed)??;
        if cancel.is_cancelled()
            || session.selected_display.as_ref() != Some(&expected)
            || session.capabilities.is_none_or(|caps| caps.control)
            || !session.previews.is_empty()
        {
            return Err(ScreenFailure::Disabled);
        }
        let ConnectedScreen::WebRtc {
            signal,
            ice_servers,
            ..
        } = session.transport
        else {
            return Err(ScreenFailure::Failed);
        };
        let (_hold, commands) = async_channel::bounded(1);
        let stream = stream::webrtc::run_session(signal, ice_servers, commands, || {}, sink);
        match target.run_stream(&cancel, stream).await {
            Ok(()) => Ok(()),
            Err(stream::TransportError::Closed) if cancel.is_cancelled() => Ok(()),
            Err(stream::TransportError::Auth) => Err(ScreenFailure::Disabled),
            Err(_) => Err(ScreenFailure::Offline),
        }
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
impl From<SelectionError> for ScreenFailure {
    fn from(error: SelectionError) -> Self {
        match error {
            SelectionError::NoDesktop => Self::NoDesktop,
            SelectionError::Disabled => Self::Disabled,
        }
    }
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
/// A disconnected monitor can leave alternative IDs for deliberate selection.
/// A failed admission never conveys a control grant or a reusable ticket.
#[derive(Debug)]
pub struct ScreenRejection {
    pub reason: ScreenFailure,
    pub alternatives: Vec<DisplayInfo>,
}

pub trait ScreenPort {
    fn connect(
        &self,
        prefer_webrtc: bool,
        cancel: &Cancellation,
    ) -> Result<ScreenSession, ScreenFailure> {
        self.connect_with_inventory(prefer_webrtc, cancel)
            .map_err(|error| error.reason)
    }

    fn connect_with_inventory(
        &self,
        prefer_webrtc: bool,
        cancel: &Cancellation,
    ) -> Result<ScreenSession, ScreenRejection>;
}

impl ScreenPort for ScreenTarget {
    fn connect_with_inventory(
        &self,
        prefer_webrtc: bool,
        cancel: &Cancellation,
    ) -> Result<ScreenSession, ScreenRejection> {
        let pinned = matches!(
            self,
            Self::Personal {
                display: Some(_),
                ..
            }
        );
        let mut attempt = 0;
        loop {
            let mut alternatives = Vec::new();
            let reason = match self.connect_once(prefer_webrtc, cancel, &mut alternatives) {
                Ok(session) => return Ok(session),
                Err(error) => error,
            };
            let Some(delay) = crate::application::screen::display_retry_delay_ms(pinned, attempt)
                .filter(|_| reason == ScreenFailure::Busy && !cancel.is_cancelled())
            else {
                return Err(ScreenRejection {
                    reason,
                    alternatives,
                });
            };
            attempt += 1;
            runtime().block_on(async {
                tokio::select! {
                    _ = cancel.cancelled() => {},
                    _ = tokio::time::sleep(Duration::from_millis(u64::from(delay))) => {},
                }
            });
        }
    }
}

impl ScreenTarget {
    /// Admission is not a perpetual grant. Stop either transport when the
    /// owner cancels or a different login replaces the one on its ticket.
    pub async fn run_stream(
        &self,
        cancel: &Cancellation,
        stream: impl std::future::Future<Output = Result<(), stream::TransportError>>,
    ) -> Result<(), stream::TransportError> {
        use crate::cloud_access::account::LoginScope;
        let login = match self {
            Self::Personal {
                broker, binding, ..
            } => Some(LoginScope::pinned(broker, binding)),
            Self::Cloud(target) => Some(target.login_scope()),
            Self::Local(_) => None,
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(stream::TransportError::Closed),
            _ = async {
                if let Some(login) = login {
                    login.ended().await;
                } else {
                    std::future::pending().await
                }
            } => Err(stream::TransportError::Auth),
            result = stream => result,
        }
    }

    fn connect_once(
        &self,
        prefer_webrtc: bool,
        cancel: &Cancellation,
        alternatives: &mut Vec<DisplayInfo>,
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
                ..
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
                    .server_tunnel_with_headers(binding, &url, &headers, cancel)
                    .map_err(|error| {
                        note_caller_refusal(binding, &error);
                        Signaling(error)
                    })?;
                return runtime().block_on(async {
                    let handshake = admit(socket, self, cancel.clone(), alternatives);
                    tokio::select! {
                        _ = cancel.cancelled() => Err(Failed),
                        result = tokio::time::timeout(Duration::from_secs(15), handshake) => {
                            result.unwrap_or(Err(Offline))
                        }
                    }
                });
            }
        };
        Ok(ScreenSession {
            transport,
            capabilities: None,
            selected_display: None,
            previews: Vec::new(),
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
    target: &ScreenTarget,
    cancel: Cancellation,
    alternatives: &mut Vec<DisplayInfo>,
) -> Result<ScreenSession, ScreenFailure> {
    use ScreenFailure::*;
    let ScreenTarget::Personal {
        broker,
        binding,
        device,
        display,
        allow_control,
        preview_of,
    } = target
    else {
        return Err(Failed);
    };
    let display = display.as_deref();
    let parent = preview_of.as_deref();
    let hello = read(&mut socket).await?;
    if hello["type"] != "displays" || hello["ticket"].as_str().is_none_or(str::is_empty) {
        return Err(Failed);
    }
    let mut caps: ScreenCapabilities = serde_json::from_value(hello.clone()).map_err(|_| Failed)?;
    let decision = match caps.choose(
        display,
        hello["max_displays"].as_u64(),
        *allow_control,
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
    let mut selection =
        json!({"type":"select","ticket":hello["ticket"],"display":selected,"control":caps.control});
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
    // Derive every secondary from this exact authenticated route. A caller
    // cannot substitute another account or registration after the handshake.
    let previews = grant
        .group
        .map(|group| {
            group
                .previews
                .into_iter()
                .map(|id| {
                    ScreenPreview(ScreenTarget::Personal {
                        broker: broker.clone(),
                        binding: binding.clone(),
                        device: device.clone(),
                        display: Some(id),
                        allow_control: false,
                        preview_of: Some(group.id.clone()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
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
        previews,
    })
}

#[cfg(test)]
#[path = "../../../../tests/regression/screen/unit/po_client/server_access/screen/mod.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../tests/regression/screen/integration/po_client/server_access/screen/mod.rs"]
mod integration_tests;

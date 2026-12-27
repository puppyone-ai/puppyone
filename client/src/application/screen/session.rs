//! Resolve a screen route, obtain admission through Cloud Access, then let
//! Server Access negotiate a display. Each preview belongs to the login
//! and the exact registration that received the primary grant.
use super::{CloudScreenPlan, ConnectedScreen, DisplayInfo, ScreenCapabilities, SelectionError};
use crate::cloud_access::{
    account::{Broker, Cancellation, LoginScope, ScreenSocket, ServerTunnel, model::Binding},
    computers::sandbox::{SandboxTarget, ScreenConnectError},
    gateway::personal_screen,
};
use crate::server_access::screen::{ScreenClient, stream};
use po_transport::relay::runtime;
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
pub struct ScreenTarget(Route);

#[derive(Clone)]
enum Route {
    Cloud(SandboxTarget),
    Local(u16),
    Personal {
        broker: Arc<Broker>,
        binding: Binding,
        client: ScreenClient,
        display: Option<String>,
        preview_of: Option<String>,
    },
}

impl ScreenTarget {
    pub fn local(port: u16) -> Self {
        Self(Route::Local(port))
    }

    pub fn cloud(target: SandboxTarget) -> Self {
        Self(Route::Cloud(target))
    }

    pub fn personal(
        client: &ScreenClient,
        broker: Arc<Broker>,
        binding: Binding,
        display: Option<String>,
    ) -> Self {
        Self(Route::Personal {
            client: client.clone(),
            broker,
            binding,
            display,
            preview_of: None,
        })
    }

    pub fn is_personal(&self) -> bool {
        matches!(self.0, Route::Personal { .. })
    }
    pub fn is_local(&self) -> bool {
        matches!(self.0, Route::Local(_))
    }

    /// Keep the admitted display on reconnect, even if the OS changes its ordering.
    pub fn pin_display(&mut self, session: &ScreenSession) {
        if let Route::Personal {
            display,
            preview_of: None,
            ..
        } = &mut self.0
            && let Some(selected) = &session.selected_display
        {
            *display = Some(selected.clone());
        }
    }
}
pub struct ScreenSession {
    pub transport: ConnectedScreen,
    /// Only a Cloud Computer ticket can authorize an RFB fallback.
    pub cloud_plan: Option<CloudScreenPlan>,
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
        let ScreenTarget(route) = &self.0;
        match route {
            Route::Personal {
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
            self.0,
            Route::Personal {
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
        let login = match &self.0 {
            Route::Personal {
                broker, binding, ..
            } => Some(LoginScope::pinned(broker, binding)),
            Route::Cloud(target) => Some(target.login_scope()),
            Route::Local(_) => None,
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
        let (transport, cloud_plan) = match &self.0 {
            Route::Cloud(target) => {
                let (transport, plan) = target.connect_screen(prefer_webrtc, cancel)?;
                (transport, Some(plan))
            }
            Route::Local(port) => {
                let address = std::net::SocketAddr::from(([127, 0, 0, 1], *port));
                let stream = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(3))
                    .map_err(|_| Failed)?;
                let _ = stream.set_nodelay(true);
                (
                    ConnectedScreen::Vnc(ScreenSocket::tcp(stream).map_err(|_| Failed)?),
                    None,
                )
            }
            Route::Personal {
                broker,
                binding,
                client,
                ..
            } => {
                let socket = personal_screen(broker, binding, &client.registration, cancel)?;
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
            cloud_plan,
            capabilities: None,
            selected_display: None,
            previews: Vec::new(),
        })
    }
}

async fn admit(
    socket: ServerTunnel,
    target: &ScreenTarget,
    cancel: Cancellation,
    alternatives: &mut Vec<DisplayInfo>,
) -> Result<ScreenSession, ScreenFailure> {
    let Route::Personal {
        broker,
        binding,
        client,
        display,
        preview_of,
    } = &target.0
    else {
        return Err(ScreenFailure::Failed);
    };
    let login = LoginScope::pinned(broker, binding);
    let admitted = tokio::select! {
        biased;
        _ = login.ended() => return Err(ScreenFailure::Disabled),
        _ = cancel.cancelled() => return Err(ScreenFailure::Failed),
        result = client.admit(socket, display.as_deref(), preview_of.as_deref(), cancel.clone(), alternatives) => result?,
    };
    if !login.is_current() {
        return Err(ScreenFailure::Disabled);
    }
    let previews = admitted
        .group
        .map(|group| {
            group
                .previews
                .into_iter()
                .map(|id| {
                    ScreenPreview(ScreenTarget(Route::Personal {
                        broker: broker.clone(),
                        binding: binding.clone(),
                        client: ScreenClient {
                            registration: client.registration.clone(),
                            allow_control: false,
                        },
                        display: Some(id),
                        preview_of: Some(group.id.clone()),
                    }))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ScreenSession {
        transport: admitted.transport,
        cloud_plan: None,
        capabilities: Some(admitted.capabilities),
        selected_display: Some(admitted.display),
        previews,
    })
}

#[cfg(test)]
#[path = "../../../../tests/regression/screen/integration/po_client/application/screen/session.rs"]
mod integration_tests;

//! A negotiated transport for a personal, local or Cloud Computer screen.
//! Login, endpoint selection and the right to control a display belong to the caller.
use crate::auth::ScreenSocket;

/// Short-lived ICE configuration advertised by the authenticated gateway.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct IceServerSpec {
    pub urls: Vec<String>,
    pub username: Option<String>,
    pub credential: Option<String>,
}

/// Channel returned by an admitted screen session.
pub enum ConnectedScreen {
    Vnc(ScreenSocket),
    WebRtc {
        signal: ScreenSocket,
        ice_servers: Vec<IceServerSpec>,
        region: Option<String>,
    },
}

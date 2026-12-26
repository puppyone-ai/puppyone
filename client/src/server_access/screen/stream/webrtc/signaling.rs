//! NDJSON WebRTC signaling wire messages exchanged over `/workbench/screen/signal`.
use crate::cloud_access::account::ScreenSender;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ClientSignal {
    Offer {
        sdp: String,
    },
    Ice {
        candidate: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        sdp_mid: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        sdp_mline_index: Option<u16>,
    },
    Bye,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ServerSignal {
    Answer {
        sdp: String,
    },
    Ice {
        candidate: String,
        #[serde(default)]
        sdp_mid: Option<String>,
        #[serde(default)]
        sdp_mline_index: Option<u16>,
    },
    Ready {
        #[allow(dead_code)]
        width: u32,
        #[allow(dead_code)]
        height: u32,
    },
    Error {
        #[allow(dead_code)]
        code: String,
        #[serde(default)]
        #[allow(dead_code)]
        message: Option<String>,
    },
}

pub(super) async fn send_signal(tx: &ScreenSender, msg: &ClientSignal) -> Result<(), ()> {
    let json = serde_json::to_vec(msg).map_err(|_| ())?;
    tx.send(json).await.map_err(|_| ())
}

pub(super) fn parse_server_signal(bytes: &[u8]) -> Option<ServerSignal> {
    serde_json::from_slice(bytes).ok()
}

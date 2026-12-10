//! The Host protocol: what every client (a desktop window, the phone apps,
//! the web through the relay) says to the PuppyOne Host on a computer.
//!
//! The Host is the Agent server; one runs on every computer. A client
//! connects (a local socket on the same computer, the device relay from
//! anywhere else), greets with [`ClientHello`], and from then on sends
//! [`ClientMessage::Request`]s and reads [`HostMessage`]s.
//!
//! What a request asks and what the answer says is the Agent contract the
//! window already speaks: a request is an [`AgentOperation`]'s channel and
//! its checked transport form ([`AgentRequest::to_value`]), an answer is
//! that operation's response transport form (or its `{ agentFailure }`
//! envelope), and an event is a session frame. This module only adds the
//! envelope: protocol version, request ids, event sequence numbers, the
//! handshake, and one JSON message per line, at most [`MAX_LINE_BYTES`].
//!
//! Reconnecting needs nothing new: a client re-attaches each session it
//! shows and the session feed resumes from its revision (or says
//! `resync-required`), exactly as a window does after a reload.
use crate::agent::contract::dto::{OperationFailure, SessionFrame};
use crate::agent::contract::protocol::{
    AgentOperation, AgentRequest, AgentResponse, ResponseError,
};
use crate::agent::contract::schema::parse_agent_ipc_request;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use std::path::{Path, PathBuf};

/// The protocol version this build speaks.
pub const HOST_PROTOCOL_VERSION: u32 = 1;
/// The oldest protocol version this build still answers.
pub const MIN_HOST_PROTOCOL_VERSION: u32 = 1;
/// The largest message, newline included (the cross-computer channel's
/// frame limit).
pub const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;

/// The client's greeting: the first message on every connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientHello {
    /// The newest version the client speaks.
    pub protocol_version: u32,
    /// The oldest version the client still speaks.
    pub min_protocol_version: u32,
    /// Who is asking, for the Host's log (`puppyone-desktop/0.6.0`).
    pub client: String,
    /// The connection secret: the local socket's token file, or the
    /// relay's grant.
    pub token: String,
}

/// What a Host offers beyond requests and answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostCapability {
    /// The Host pushes session frames for attached sessions.
    SessionFrames,
    /// The Host pushes every session's running / idle status.
    SessionStatuses,
}

/// The Host's answer to a greeting it accepts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostWelcome {
    /// The version both sides speak from now on.
    pub protocol_version: u32,
    /// The Host build (`0.6.0`).
    pub host_version: String,
    /// The channels it answers.
    pub operations: Vec<String>,
    pub capabilities: Vec<HostCapability>,
}

/// Why the Host turned a greeting away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefusalCode {
    /// The token does not open this Host.
    Unauthorized,
    /// The two sides share no protocol version.
    VersionUnsupported,
    /// The Host is starting or stopping.
    NotReady,
}

/// A refused greeting. The Host closes the connection after sending it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostRefusal {
    pub code: RefusalCode,
    pub message: String,
    /// The Host's version range, so a client can say which side to update
    /// (zero when the token was wrong).
    pub host_protocol_version: u32,
    pub min_protocol_version: u32,
}

/// What a client sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ClientMessage {
    Hello(ClientHello),
    /// The workspace roots this client has open: the Host serves requests
    /// for these roots only. A relayed guest's roots come from its grant
    /// instead, and the Host ignores this message from it.
    AuthorizeRoots { roots: Vec<String> },
    /// An operation's request. `id` is the client's own, unique per
    /// connection; the answer carries it back.
    Request {
        id: u64,
        channel: String,
        payload: Value,
    },
    /// The client is leaving; running turns carry on.
    Goodbye,
}

/// What the Host sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum HostMessage {
    Welcome(HostWelcome),
    Refused(HostRefusal),
    /// A request's answer, in any order: the operation's response transport
    /// form, or `{ agentFailure }`.
    Reply { id: u64, payload: Value },
    /// A session frame. `sequence` counts every event on this connection
    /// from 1, so a client sees a gap the moment it happens.
    Frame { sequence: u64, frame: Value },
    /// A session's status changed (running, waiting, idle).
    SessionStatus { sequence: u64, status: Value },
}

/// Why a message could not cross.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostProtocolError {
    /// The message is over [`MAX_LINE_BYTES`] (its size).
    TooLarge(usize),
    /// The line is not a protocol message.
    Malformed(String),
    /// No operation has this channel.
    UnknownChannel(String),
    /// The operation is the window's own; the Host does not serve it.
    NotHostOperation(String),
    /// The payload breaks the operation's request contract.
    Contract(String),
}

impl fmt::Display for HostProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(size) => write!(
                f,
                "Host message is {size} bytes; the limit is {MAX_LINE_BYTES}."
            ),
            Self::Malformed(error) => write!(f, "Malformed Host message: {error}"),
            Self::UnknownChannel(channel) => write!(f, "Unknown Agent channel {channel}."),
            Self::NotHostOperation(channel) => {
                write!(f, "{channel} is not served by the Agent host.")
            }
            Self::Contract(error) => f.write_str(error),
        }
    }
}

impl std::error::Error for HostProtocolError {}

/// One message as one line: compact JSON and a newline.
pub fn encode_line<T: Serialize>(message: &T) -> Result<Vec<u8>, HostProtocolError> {
    let mut line =
        serde_json::to_vec(message).map_err(|error| HostProtocolError::Malformed(error.to_string()))?;
    line.push(b'\n');
    if line.len() > MAX_LINE_BYTES {
        return Err(HostProtocolError::TooLarge(line.len()));
    }
    Ok(line)
}

/// One line as one message (a trailing `\n` or `\r\n` is fine).
pub fn decode_line<T: DeserializeOwned>(line: &[u8]) -> Result<T, HostProtocolError> {
    if line.len() > MAX_LINE_BYTES {
        return Err(HostProtocolError::TooLarge(line.len()));
    }
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    serde_json::from_slice(line).map_err(|error| HostProtocolError::Malformed(error.to_string()))
}

/// What a Host knows about itself when it answers a greeting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostIdentity {
    pub host_version: String,
    /// The secret a client must present.
    pub token: String,
    pub operations: Vec<AgentOperation>,
    pub capabilities: Vec<HostCapability>,
}

/// The Host's answer to `hello`: the token first (a stranger learns no
/// versions), then the newest version both sides speak.
pub fn negotiate(hello: &ClientHello, host: &HostIdentity) -> Result<HostWelcome, HostRefusal> {
    if !same_secret(hello.token.as_bytes(), host.token.as_bytes()) {
        return Err(HostRefusal {
            code: RefusalCode::Unauthorized,
            message: "This connection is not allowed to use the Agent host.".into(),
            host_protocol_version: 0,
            min_protocol_version: 0,
        });
    }
    let version = hello.protocol_version.min(HOST_PROTOCOL_VERSION);
    if version < MIN_HOST_PROTOCOL_VERSION || version < hello.min_protocol_version {
        let side = if hello.protocol_version < MIN_HOST_PROTOCOL_VERSION {
            "client"
        } else {
            "Agent host"
        };
        return Err(HostRefusal {
            code: RefusalCode::VersionUnsupported,
            message: format!(
                "The {side} is out of date: the client speaks versions {}–{}, the Agent host {}–{}.",
                hello.min_protocol_version,
                hello.protocol_version,
                MIN_HOST_PROTOCOL_VERSION,
                HOST_PROTOCOL_VERSION
            ),
            host_protocol_version: HOST_PROTOCOL_VERSION,
            min_protocol_version: MIN_HOST_PROTOCOL_VERSION,
        });
    }
    Ok(HostWelcome {
        protocol_version: version,
        host_version: host.host_version.clone(),
        operations: host
            .operations
            .iter()
            .map(|operation| operation.channel().to_string())
            .collect(),
        capabilities: host.capabilities.clone(),
    })
}

/// Compares two secrets in time that depends only on their lengths.
fn same_secret(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() || left.is_empty() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

/// A typed request as the message a client sends: its channel and its
/// checked transport form.
pub fn request_message(id: u64, request: &AgentRequest) -> Result<ClientMessage, HostProtocolError> {
    let operation = request.operation();
    if !AgentOperation::MAIN.contains(&operation) {
        return Err(HostProtocolError::NotHostOperation(
            operation.channel().to_string(),
        ));
    }
    let payload = request
        .to_value()
        .map_err(|error| HostProtocolError::Contract(error.0))?;
    Ok(ClientMessage::Request {
        id,
        channel: operation.channel().to_string(),
        payload,
    })
}

/// The Host's reading of a request: the operation and its payload checked
/// (and stripped) by the operation's request contract.
pub fn read_request(
    channel: &str,
    payload: &Value,
) -> Result<(AgentOperation, Value), HostProtocolError> {
    let operation = AgentOperation::from_channel(channel)
        .ok_or_else(|| HostProtocolError::UnknownChannel(channel.to_string()))?;
    if !AgentOperation::MAIN.contains(&operation) {
        return Err(HostProtocolError::NotHostOperation(channel.to_string()));
    }
    let checked = parse_agent_ipc_request(channel, payload)
        .map_err(|error| HostProtocolError::Contract(error.0))?;
    Ok((operation, checked))
}

/// The client's reading of an answer (the window's own reading).
pub fn read_reply(operation: AgentOperation, payload: &Value) -> Result<AgentResponse, ResponseError> {
    AgentResponse::read(operation, payload)
}

/// A failure as an answer's payload: `{ agentFailure }`.
pub fn failure_payload(failure: &OperationFailure) -> Value {
    json!({ "agentFailure": failure })
}

/// The client's reading of a frame (the window's own reading).
pub fn read_frame(frame: &Value) -> SessionFrame {
    SessionFrame::read(frame)
}

/// The local Host endpoint's file name in the app's data directory.
pub const LOCAL_HOST_SOCKET: &str = "agent-host.sock";
/// The local Host token's file name in the app's data directory.
pub const LOCAL_HOST_TOKEN: &str = "agent-host.token";

/// Where the local Host listens on this computer: an endpoint only this
/// user can open, and the token a client presents in its greeting (both
/// private to the user, in the app's data directory). The platform's local
/// IPC decides what the endpoint is: a socket at `socket` (moved under the
/// home folder when the path is too long for a socket) or, on Windows, a
/// file holding a loopback port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalHostPaths {
    pub socket: PathBuf,
    pub token: PathBuf,
}

/// The local Host's endpoint and token under `data_dir`, by name.
pub fn local_host_paths(data_dir: &Path) -> LocalHostPaths {
    LocalHostPaths {
        socket: data_dir.join(LOCAL_HOST_SOCKET),
        token: data_dir.join(LOCAL_HOST_TOKEN),
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod unit_tests;

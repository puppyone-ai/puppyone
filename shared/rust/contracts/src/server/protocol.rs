//! Server file protocol v1 (`contracts/host-file-protocol-v1.json`, pinned
//! byte for byte from `puppyone-cloud/contracts`): folders on the owner's
//! other computers, reached only through SSH that ends on the Server. The
//! Cloud relays bytes it cannot read; a folder is a server-registered id the
//! Server alone maps to a local path.
use serde::{Deserialize, Serialize};

/// `revision`: lowercase sha256 hex of the bytes.
pub fn revision(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The pinned contract.
pub const CONTRACT: &str = include_str!("../../../../../contracts/host-file-protocol-v1.json");
/// Protocol versions this app speaks (`protocol.supported`).
pub const PROTOCOL_VERSION: u64 = 1;
/// `limits`.
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_DIRECTORY_ENTRIES: usize = 10_000;
pub const MAX_PATH_CHARACTERS: usize = 4096;
pub const MAX_LINE_BYTES: usize = 12 * 1024 * 1024;
pub const MAX_REQUESTS_IN_FLIGHT: usize = 16;
pub const MAX_WATCHES_PER_CHANNEL: usize = 4;
pub const MAX_TUNNELS_PER_DEVICE: usize = 16;
pub const MAX_TUNNEL_CHUNK_BYTES: usize = 64 * 1024;
pub const CLIENT_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
pub const CLIENT_WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);
/// `transport.ssh.user` is the folder id; the files subsystem's name.
pub const FILES_SUBSYSTEM: &str = "puppyone-files";
/// Channel 1 structured Agent session subsystem multiplexed over the same SSH connection.
pub const AGENT_SESSION_SUBSYSTEM: &str = "puppyone-agent-session";
/// Agents run as `puppyone-agent <launcher>`.
pub const AGENT_COMMAND: &str = "puppyone-agent";
/// The launcher that opens the folder's own shell rather than an Agent.
pub const SHELL_LAUNCHER: &str = "shell";
/// `<launcher> --sign-in`: the Agent's own sign-in rather than the Agent.
pub const SIGN_IN_FLAG: &str = "--sign-in";

/// The terminal launcher that signs `agent` in on the other computer.
pub fn sign_in_launcher(agent: &str) -> String {
    format!("{agent} {SIGN_IN_FLAG}")
}

/// The Agent a `<launcher> --sign-in` signs in, when the host can: an Agent
/// it knows with a sign-in for a person elsewhere.
pub fn signing_in(launcher: &str) -> Option<&str> {
    let agent = launcher.strip_suffix(SIGN_IN_FLAG)?.strip_suffix(' ')?;
    (agent != SHELL_LAUNCHER
        && crate::agent::contract::provider_catalog::lookup_provider(agent).is_some()
        && crate::agent::contract::provider_catalog::remote_sign_in_args(agent).is_some())
    .then_some(agent)
}
/// The contract's `transport.execution.launchers`: the shell, then every
/// registered provider that declares a terminal launcher, in launcher order.
pub fn launchers() -> Vec<String> {
    std::iter::once(SHELL_LAUNCHER.to_owned())
        .chain(crate::agent::contract::provider_catalog::terminal_provider_ids())
        .collect()
}
static DEFAULT_AGENT_LAUNCHER: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
/// The composition root names the Agent a Server session runs when the request
/// names none.
pub fn install_default_agent_launcher(id: &'static str) {
    let _ = DEFAULT_AGENT_LAUNCHER.set(id);
}
/// The Agent a Server session runs when the request names none.
pub fn default_agent_launcher() -> Option<&'static str> {
    DEFAULT_AGENT_LAUNCHER.get().copied()
}
pub use crate::agent::contract::provider_catalog::is_agent_launcher;

/// `ServerFolderCapability`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Capability {
    #[serde(rename = "folder.read")]
    Read,
    #[serde(rename = "folder.write")]
    Write,
    #[serde(rename = "folder.shell")]
    Shell,
    #[serde(rename = "folder.git")]
    Git,
    #[serde(rename = "folder.agent")]
    Agent,
}

/// `errors`: a Server file error code and the HTTP-like status the editor
/// understands (`STATUS` in the access side's client).
pub fn status(code: &str) -> u16 {
    match code {
        "invalid_path"
        | "unsupported_file"
        | "too_many_entries"
        | "invalid_content"
        | "revision_required"
        | "file_operation_failed"
        | "invalid_request" => 400,
        "not_found" => 404,
        "already_exists" | "conflict" | "not_empty" => 409,
        "folder_unavailable" | "root_changed" | "not_allowed" => 403,
        "too_large" => 413,
        "device_offline"
        | "device_busy"
        | "device_disconnected"
        | "audit_unavailable"
        | "tunnel_limit"
        | "tunnel_unavailable" => 503,
        "device_timeout" => 504,
        "network_unavailable" => 0,
        _ => 400,
    }
}

/// `ServerFileEntry`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// Nanoseconds since the epoch, as a decimal string.
    pub modified_ns: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Directory,
    File,
}

/// `ServerFileOperation`: one request on the files channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum Request {
    List {
        #[serde(default)]
        path: String,
    },
    Read {
        path: String,
    },
    Write {
        path: String,
        content_base64: String,
        /// `Some(None)` (JSON null) creates a new file without overwriting;
        /// a missing field (`None`) is refused (`revision_required`).
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        expected_revision: Option<Option<String>>,
    },
    Mkdir {
        path: String,
    },
    Move {
        path: String,
        destination: String,
    },
    #[serde(rename = "remove_empty_dir")]
    RemoveEmptyDir {
        path: String,
    },
    /// A separate action: old ServerConnections must reject it, never ignore a precondition.
    #[serde(rename = "remove_if_revision")]
    RemoveIfRevision {
        path: String,
        expected_revision: String,
    },
    Remove {
        path: String,
    },
    /// A named Git operation (`folder.git`); never a command line.
    Git(GitRequest),
}
/// A field that is there, even as null.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}
impl Request {
    pub fn required_capability(&self) -> Capability {
        match self {
            Self::List { .. } | Self::Read { .. } => Capability::Read,
            Self::Git(_) => Capability::Git,
            _ => Capability::Write,
        }
    }

    pub fn mutating(&self) -> bool {
        match self {
            Self::List { .. } | Self::Read { .. } => false,
            Self::Git(git) => !git.reads(),
            _ => true,
        }
    }
}

/// `identity.path`: folder-relative, '/'-separated; never absolute, '.',
/// '..', '\\', NUL or a '.git' segment. The root is "" where allowed.
pub fn relative_path(value: &str, root: bool) -> Result<String, &'static str> {
    if value.chars().count() > MAX_PATH_CHARACTERS
        || value.contains('\\')
        || value.contains('\0')
        || value.starts_with('/')
    {
        return Err("invalid_path");
    }
    let parts: Vec<&str> = value.split('/').filter(|p| !p.is_empty()).collect();
    if value
        .split('/')
        .any(|p| p == ".." || p == "." || p.eq_ignore_ascii_case(".git"))
    {
        return Err("invalid_path");
    }
    let normalized = parts.join("/");
    if !root && normalized.is_empty() {
        return Err("invalid_path");
    }
    Ok(normalized)
}

/// One named operation (`{op, paths?, path?, scope?, commit?, message?}`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GitRequest {
    pub op: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
/// The reads; everything else changes the repository and is never replayed.
pub const READS: [&str; 4] = ["status", "graph", "commit_detail", "file_diff"];
impl GitRequest {
    pub fn reads(&self) -> bool {
        READS.contains(&self.op.as_str())
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/server/unit/po_contracts/server/protocol.rs"]
mod unit_tests;

//! Managed app requests contain no source, path, arguments or authority.
use serde::{Deserialize, Serialize};

pub const SUBSYSTEM: &str = "puppyone-apps-v1";
pub const MAX_REQUEST: usize = 1024;
pub const MAX_REPLY: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    List,
    Inspect,
    Install,
    Update,
    Repair,
    Uninstall,
}

impl Action {
    pub fn writes(self) -> bool {
        !matches!(self, Self::List | Self::Inspect)
    }
}

pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub action: Action,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}
impl Request {
    pub fn valid(&self) -> bool {
        match (&self.id, self.action) {
            (None, Action::List) => true,
            (Some(id), action) if action != Action::List => valid_id(id),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    System,
    App,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub id: String,
    pub origin: Origin,
    pub version: Option<String>,
    pub latest_approved: String,
    pub update_available: bool,
    pub healthy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Response {
    List(Vec<App>),
    Inspect(App),
    Change {
        id: String,
        status: String,
        previous_version: Option<String>,
        version: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    InvalidRequest,
    PermissionDenied,
    Unavailable,
    VerificationFailed,
    NotInstalled,
    AlreadyInstalled,
    SystemManaged,
    VersionMismatch,
    Busy,
}
impl Error {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::PermissionDenied => "permission_denied",
            Self::Unavailable => "apps_unavailable",
            Self::VerificationFailed => "verification_failed",
            Self::NotInstalled => "not_installed",
            Self::AlreadyInstalled => "already_installed",
            Self::SystemManaged => "system_managed",
            Self::VersionMismatch => "version_mismatch",
            Self::Busy => "apps_busy",
        }
    }
}
pub type Reply = Result<Response, Error>;

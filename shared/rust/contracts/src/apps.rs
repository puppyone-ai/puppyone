//! Management and invocation are separate. Neither accepts a binary path or identity.
use serde::{Deserialize, Serialize};

pub mod access;

pub const SUBSYSTEM: &str = "puppyone-apps-v1";
pub const HEADLESS: &str = "puppyone-apps-v2";
pub const CHAT: &str = "puppyone-chat-apps-v2";
pub const MAX_REQUEST: usize = 128 * 1024;
pub const MAX_FRAME: usize = 32 * 1024;
pub const STDIN: u8 = 1;
pub const EOF: u8 = 2;
pub const CANCEL: u8 = 3;
pub const STDOUT: u8 = 4;
pub const STDERR: u8 = 5;
pub const EXIT: u8 = 6;
pub const ERROR: u8 = 7;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Invocation {
    pub id: String,
    pub args: Vec<String>,
    pub interactive: bool,
    pub tty: bool,
    pub detach: bool,
    pub workdir: Option<String>,
    pub env: std::collections::BTreeMap<String, String>,
    pub timeout_ms: Option<u64>,
}

impl Invocation {
    pub fn valid(&self) -> bool {
        valid_id(&self.id)
            && self.args.len() <= 4096
            && self.args.iter().all(|s| !s.contains('\0'))
            && self
                .workdir
                .as_ref()
                .is_none_or(|s| !s.is_empty() && !s.contains('\0'))
            && self
                .timeout_ms
                .is_none_or(|ms| (1..=3_600_000).contains(&ms))
            && !(self.detach && (self.interactive || self.tty))
            && self.env.len() <= 64
            && self.env.iter().all(|(k, v)| {
                !k.is_empty()
                    && !k.as_bytes()[0].is_ascii_digit()
                    && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    && !v.contains('\0')
            })
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub run: Invocation,
}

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
    Enable,
    Disable,
    Search,
    Skill,
    Describe,
    Status,
    Cancel,
    Run,
}

impl Action {
    pub fn writes(self) -> bool {
        !matches!(
            self,
            Self::List | Self::Inspect | Self::Skill | Self::Describe | Self::Search | Self::Status
        )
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
            (Some(query), Action::Search) => {
                (1..=64).contains(&query.len())
                    && !query.trim().is_empty()
                    && !query.chars().any(char::is_control)
            }
            (Some(id), action) if !matches!(action, Action::List | Action::Run) => valid_id(id),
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
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub callable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Response {
    List(Vec<App>),
    Inspect(App),
    Job {
        run_id: String,
        id: String,
        status: String,
        exit_code: Option<u32>,
    },
    Guide {
        id: String,
        version: String,
        skill: String,
    },
    Description {
        id: String,
        version: String,
        operations: Vec<String>,
    },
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
    ApprovalRequired,
    Unavailable,
    VerificationFailed,
    NotInstalled,
    AlreadyInstalled,
    SystemManaged,
    VersionMismatch,
    Busy,
    AppDisabled,
    UnsupportedOperation,
    Timeout,
    OutcomeUnknown,
}
impl Error {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::ApprovalRequired => "approval_required",
            Self::PermissionDenied => "permission_denied",
            Self::Unavailable => "apps_unavailable",
            Self::VerificationFailed => "verification_failed",
            Self::NotInstalled => "not_installed",
            Self::AlreadyInstalled => "already_installed",
            Self::SystemManaged => "system_managed",
            Self::VersionMismatch => "version_mismatch",
            Self::AppDisabled => "app_disabled",
            Self::UnsupportedOperation => "unsupported_operation",
            Self::Timeout => "timeout",
            Self::OutcomeUnknown => "outcome_unknown",
            Self::Busy => "apps_busy",
        }
    }
}
pub type Reply = Result<Response, Error>;

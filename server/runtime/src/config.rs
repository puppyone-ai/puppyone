//! What a Server process is told when it starts: its command line, then its
//! environment, then the platform's defaults.
//!
//! The desktop app starts it as `<app> --puppyone-server` and keeps device
//! keys in the system keychain; a headless Server (`--headless`, a cloud
//! computer) keeps them in files beside its state and is told its Cloud
//! deployment when it starts, because no window will tell it.
use std::path::PathBuf;

/// The desktop app's argument for its Server branch (accepted and ignored).
pub use po_workspace::workspace::hosts::process::{LEGACY_SERVER_ARGUMENT, SERVER_ARGUMENT};
/// Run without the app: device keys in files, no release gate.
pub const HEADLESS_FLAG: &str = "--headless";
/// Where the Server keeps its state (the app's data directory).
pub const DATA_DIR_FLAG: &str = "--data-dir";
/// The Cloud deployment's API base this Server belongs to.
pub const DEPLOYMENT_FLAG: &str = "--deployment";
/// Where chat records are kept: `local` (this computer's `chats.sqlite`) or
/// `cloud` (the Cloud's records, for a cloud computer).
pub const RECORDS_FLAG: &str = "--records";
/// `--data-dir` from the environment.
pub const DATA_DIR_ENV: &str = "PUPPYONE_HOST_DATA_DIR";
/// `--deployment` from the environment.
pub const DEPLOYMENT_ENV: &str = "PUPPYONE_HOST_DEPLOYMENT";
/// The file a new cloud computer's one-time enrollment code arrives in.
pub const ENROLL_CODE_FILE_FLAG: &str = "--enroll-code-file";
/// The folder an enrolling cloud computer shares (its workspace).
pub const SHARE_FLAG: &str = "--share";
/// The Cloud's pinned Agent CLIs (its version manifest) a cloud computer's
/// Server keeps installed.
pub const CLI_MANIFEST_FLAG: &str = "--cli-manifest";
/// The name an enrolling cloud computer's device is shown by.
pub const NAME_ENV: &str = "PUPPYONE_HOST_NAME";
/// What an enrolled cloud computer is called unless told.
pub const DEFAULT_NAME: &str = "Cloud computer";
/// The name its shared workspace is shown by.
pub const SHARED_FOLDER_NAME: &str = "workspace";

/// Where device keys live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyStorage {
    /// The system credential store (the desktop's Server).
    System,
    /// Private files beside the Host's state (a headless Server has no
    /// keychain to use).
    Files,
}

/// Where this Server's Agents keep their chat records (ADR-026: where the
/// Agent runs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Records {
    /// This computer's `chats.sqlite`.
    #[default]
    Local,
    /// The Cloud's records (a cloud computer: they are its owner's, read
    /// through the computer, and outlive its disk).
    Cloud,
}

/// One Server process's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerConfig {
    pub data_dir: PathBuf,
    pub version: String,
    /// The Cloud's API base (`https://…/api/v1`), configured at start.
    pub deployment: Option<String>,
    pub keys: KeyStorage,
    pub records: Records,
    /// Whether the release gate decides that the Server runs at all: the
    /// desktop's Host obeys it, a headless Server is started on purpose.
    pub gated: bool,
    /// A new cloud computer enrolls itself with the code the Cloud hands it.
    pub enrollment: Option<Enrollment>,
    /// A cloud computer keeps the Agent CLIs this manifest pins installed
    /// (the Agent runtime steward); on a person's computer the CLIs are theirs.
    pub cli_manifest: Option<PathBuf>,
}

/// How a new cloud computer's Server enrolls (ADR-025 decision A): no one
/// signs in on it; the Cloud writes a one-time code to `code_file`, the Server
/// proves it once with its own key and shares `share` for its owner's Agents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enrollment {
    pub code_file: PathBuf,
    pub share: PathBuf,
    /// What the owner sees the computer as.
    pub name: String,
}

/// Why the command line could not be read.
#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// A flag that needs a value came last.
    MissingValue(&'static str),
    /// An argument this program does not know.
    Unknown(String),
    /// The deployment is not an `https` URL (or `http` on this computer).
    BadDeployment(String),
    /// `--records` is neither `local` nor `cloud`.
    BadRecords(String),
    /// Cloud records need the Cloud deployment.
    RecordsNeedDeployment,
    /// Enrolling needs a headless Server, its Cloud and a folder to share.
    EnrollmentIncomplete,
    /// Only a headless Server (a cloud computer) installs CLIs on its own.
    CliManifestNeedsHeadless,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingValue(flag) => write!(f, "{flag} needs a value"),
            Self::Unknown(argument) => write!(f, "unknown argument {argument}"),
            Self::BadRecords(value) => write!(f, "--records is local or cloud, not {value}"),
            Self::RecordsNeedDeployment => f.write_str("--records cloud needs --deployment"),
            Self::EnrollmentIncomplete => {
                f.write_str("--enroll-code-file needs --headless, --deployment and --share")
            }
            Self::CliManifestNeedsHeadless => f.write_str("--cli-manifest needs --headless"),
            Self::BadDeployment(value) => write!(
                f,
                "{value} is not a Cloud deployment (an https URL, or http on this computer)"
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

impl ServerConfig {
    /// A Server with no App beside it (a cloud computer): no one signs in
    /// here, so it answers as the device its owner provisioned.
    pub fn headless(&self) -> bool {
        !self.gated
    }

    /// Reads `args` (without the program name), falling back to `env` and
    /// then to `default_data_dir`.
    pub fn from_args(
        args: impl IntoIterator<Item = String>,
        env: impl Fn(&str) -> Option<String>,
        default_data_dir: impl FnOnce() -> PathBuf,
        version: &str,
    ) -> Result<Self, ConfigError> {
        let mut data_dir = None;
        let mut deployment = None;
        let mut headless = false;
        let mut records = Records::Local;
        let mut code_file = None;
        let mut share = None;
        let mut cli_manifest = None;
        let mut args = args.into_iter();
        while let Some(argument) = args.next() {
            let (flag, inline) = match argument.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag.to_string(), Some(value.to_string())),
                _ => (argument.clone(), None),
            };
            let mut value = |name: &'static str| {
                inline
                    .clone()
                    .or_else(|| args.next())
                    .filter(|value| !value.is_empty())
                    .ok_or(ConfigError::MissingValue(name))
            };
            match flag.as_str() {
                SERVER_ARGUMENT | LEGACY_SERVER_ARGUMENT => {}
                HEADLESS_FLAG => headless = true,
                DATA_DIR_FLAG => data_dir = Some(PathBuf::from(value(DATA_DIR_FLAG)?)),
                DEPLOYMENT_FLAG => deployment = Some(value(DEPLOYMENT_FLAG)?),
                ENROLL_CODE_FILE_FLAG => {
                    code_file = Some(PathBuf::from(value(ENROLL_CODE_FILE_FLAG)?))
                }
                SHARE_FLAG => share = Some(PathBuf::from(value(SHARE_FLAG)?)),
                CLI_MANIFEST_FLAG => cli_manifest = Some(PathBuf::from(value(CLI_MANIFEST_FLAG)?)),
                RECORDS_FLAG => {
                    records = match value(RECORDS_FLAG)?.as_str() {
                        "local" => Records::Local,
                        "cloud" => Records::Cloud,
                        other => return Err(ConfigError::BadRecords(other.to_string())),
                    }
                }
                _ => return Err(ConfigError::Unknown(argument)),
            }
        }
        let data_dir = data_dir
            .or_else(|| env(DATA_DIR_ENV).filter(|v| !v.is_empty()).map(PathBuf::from))
            .unwrap_or_else(default_data_dir);
        let deployment = match deployment.or_else(|| env(DEPLOYMENT_ENV).filter(|v| !v.is_empty())) {
            Some(value) => Some(deployment_base(&value)?),
            None => None,
        };
        if records == Records::Cloud && deployment.is_none() {
            return Err(ConfigError::RecordsNeedDeployment);
        }
        let enrollment = match (code_file, share) {
            (None, _) => None,
            (Some(code_file), Some(share)) if headless && deployment.is_some() => {
                Some(Enrollment {
                    code_file,
                    share,
                    name: env(NAME_ENV)
                        .map(|name| name.trim().chars().take(120).collect::<String>())
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| DEFAULT_NAME.to_owned()),
                })
            }
            _ => return Err(ConfigError::EnrollmentIncomplete),
        };
        if cli_manifest.is_some() && !headless {
            return Err(ConfigError::CliManifestNeedsHeadless);
        }
        Ok(Self {
            data_dir,
            version: version.to_string(),
            deployment,
            records,
            keys: if headless {
                KeyStorage::Files
            } else {
                KeyStorage::System
            },
            gated: !headless,
            enrollment,
            cli_manifest,
        })
    }
}

/// The API base without a trailing slash; only `https`, or `http` to this
/// computer (a local development Cloud).
fn deployment_base(value: &str) -> Result<String, ConfigError> {
    let bad = || ConfigError::BadDeployment(value.to_string());
    let url = url::Url::parse(value.trim()).map_err(|_| bad())?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        _ => return Err(bad()),
    }
    if url.host_str().is_none() {
        return Err(bad());
    }
    Ok(value.trim().trim_end_matches('/').to_string())
}

#[cfg(test)]
#[path = "../../../tests/regression/agent/unit/puppyone_server/runtime/config_tests.rs"]
mod unit_tests;

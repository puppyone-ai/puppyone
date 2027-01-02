//! Computer CLI's access to a personal Server. The Desktop connection pool
//! never lends this caller a channel or accepts its restricted connections.
use super::{ServerError, connections::ServerConnections};
use crate::agent::contract::session_port::ComputerShell;
use crate::application::computers::Device;
use crate::application::computers::Operation;
use russh::ChannelMsg;
// Compatibility import for older Client consumers.
pub use super::apps::managed as cli;

use po_transport::relay::CertificateScope;

/// A choice made by the user. Names are for presentation only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    device: String,
    registration: String,
    folder: String,
    revision: i64,
    shell: ComputerShell,
    platform: String,
    pub(super) purpose: CertificateScope,
}

fn shell_name(platform: &str, shell: ComputerShell) -> &'static str {
    match shell {
        ComputerShell::Project => "sh",
        ComputerShell::PowerShell => "PowerShell",
        ComputerShell::Posix if matches!(platform, "darwin" | "macos") => "zsh",
        ComputerShell::Posix => "sh",
        ComputerShell::Multiple => "varies",
    }
}

impl Target {
    pub(crate) fn app_platform(&self) -> (&str, ComputerShell) {
        (&self.platform, self.shell)
    }
    pub(crate) fn shell_name(&self) -> String {
        shell_name(&self.platform, self.shell).into()
    }
    pub(crate) fn command_for(&self, device: &str, registration: &str) -> bool {
        matches!(
            self.purpose,
            CertificateScope::Apps
                | CertificateScope::ExecuteInFolder
                | CertificateScope::ExecuteOnComputer
        ) && self.device == device
            && self.registration == registration
    }

    pub fn folder_revision(&self) -> (String, i64) {
        if self.purpose == CertificateScope::ExecuteOnComputer {
            (format!("device:{}", self.folder), 1)
        } else {
            (self.folder.clone(), self.revision)
        }
    }

    /// A selection is a routing pin only. The target verifies Chat-specific grants.
    pub fn apps(device: &Device) -> Option<Self> {
        if device.availability(Operation::Apps)
            != po_contracts::computer::Availability::ProbeRequired
        {
            return None;
        }
        Some(Self {
            device: device.id.clone(),
            platform: device.platform.clone(),
            registration: device.registration().into(),
            folder: format!("apps:{}", device.registration()),
            revision: 1,
            shell: ComputerShell::Multiple,
            purpose: CertificateScope::Apps,
        })
    }

    pub fn device(device: &Device) -> Option<Self> {
        let id = device.exec_grant.as_deref()?;
        if !device.availability(Operation::ExecuteOnComputer).ready() {
            return None;
        }
        Some(Self {
            device: device.id.clone(),
            platform: device.platform.clone(),
            registration: device.registration().into(),
            folder: id.into(),
            revision: 1,
            shell: if matches!(device.platform.as_str(), "win32" | "windows") {
                ComputerShell::PowerShell
            } else {
                ComputerShell::Posix
            },
            purpose: CertificateScope::ExecuteOnComputer,
        })
    }

    pub fn resolve(device: &Device, folder: &str) -> Option<Self> {
        Self::for_action(device, folder, CertificateScope::ExecuteInFolder)
    }

    pub fn readable(device: &Device, folder: &str) -> Option<Self> {
        Self::for_action(device, folder, CertificateScope::Read)
    }

    fn for_action(device: &Device, folder: &str, purpose: CertificateScope) -> Option<Self> {
        let operation = match purpose {
            CertificateScope::Apps => return None,
            CertificateScope::ExecuteOnComputer => {
                return Self::device(device).filter(|t| t.folder == folder);
            }
            CertificateScope::Read => Operation::Read(folder),
            CertificateScope::ExecuteInFolder => Operation::ExecuteInFolder(folder),
        };
        if !device.availability(operation).ready() {
            return None;
        }
        let path = device.exact_folder(folder)?;
        Some(Self {
            device: device.id.clone(),
            platform: device.platform.clone(),
            registration: device.registration().to_owned(),
            folder: path.id.clone(),
            revision: path.revision,
            shell: ComputerShell::Project,
            purpose,
        })
    }

    pub(super) fn matches(&self, device: &Device, folder: &str) -> bool {
        Self::for_action(device, folder, self.purpose).as_ref() == Some(self)
    }
}

// Both the POSIX sandbox and WSL use sh -c. Pass argv literally, even when
// the provider supplied whitespace, quotes or command substitutions.
#[cfg(test)]
fn command(args: &[String]) -> Result<String, ServerError> {
    if args.first().is_none_or(|s| s.is_empty()) {
        return Err(ServerError::new("invalid_request"));
    }
    let mut command = String::new();
    for arg in args {
        if arg.contains('\0') || arg.len() > 65536 {
            return Err(ServerError::new("invalid_request"));
        }
        if !command.is_empty() {
            command.push(' ');
        }
        command.push('\'');
        command.push_str(&arg.replace('\'', "'\\''"));
        command.push('\'');
        if command.len() > 65536 {
            return Err(ServerError::new("invalid_request"));
        }
    }
    Ok(command)
}

/// A command never exposes the SSH handle or an interactive input stream.
pub struct Command {
    channel: russh::Channel<russh::client::Msg>,
    _access: super::ssh::Access,
}

pub enum Output {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    Exit(u32),
}

/// A single dispatch, scoped to the chosen account's connection pool and exact grant.
/// The caller owns human approval. A chat must still be attached after dialing.
pub struct ExecuteClient<'a> {
    servers: &'a ServerConnections,
    target: &'a Target,
}

impl ServerConnections {
    pub fn execute_client<'a>(&'a self, target: &'a Target) -> ExecuteClient<'a> {
        ExecuteClient {
            servers: self,
            target,
        }
    }

    #[cfg(test)]
    async fn execute_command(
        &self,
        target: &Target,
        argv: &[String],
    ) -> Result<Command, ServerError> {
        self.execute_client(target).execute(&command(argv)?).await
    }
}

impl ExecuteClient<'_> {
    pub async fn execute(self, cmd: &str) -> Result<Command, ServerError> {
        self.dispatch(cmd, None).await
    }

    /// SSH Exec carries a single literal command. Only the target chooses its shell.
    async fn dispatch(
        self,
        cmd: &str,
        check: Option<cli::CheckAttachment>,
    ) -> Result<Command, ServerError> {
        let Self { servers, target } = self;
        if !cli::valid_command(cmd) {
            return Err(ServerError::new("invalid_request"));
        }
        if !matches!(
            target.purpose,
            CertificateScope::ExecuteInFolder | CertificateScope::ExecuteOnComputer
        ) {
            return Err(ServerError::new("not_allowed"));
        }
        let (access, _) = servers.connect(&target.folder, Some(target)).await?;
        if let Some(check) = check
            && !check().await
        {
            return Err(ServerError::new("not_allowed"));
        }
        let channel = access.exec(cmd).await?;
        channel.eof().await.map_err(|_| ServerError::lost(true))?;
        Ok(Command {
            channel,
            _access: access,
        })
    }
}

impl Command {
    /// EOF is not an exit status. A lost connection is an uncertain outcome.
    pub async fn next_output(&mut self) -> Result<Output, ServerError> {
        loop {
            match self.channel.wait().await {
                Some(ChannelMsg::Data { data }) => return Ok(Output::Stdout(data.to_vec())),
                Some(ChannelMsg::ExtendedData { data, .. }) => {
                    return Ok(Output::Stderr(data.to_vec()));
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    return Ok(Output::Exit(exit_status));
                }
                Some(ChannelMsg::Close | ChannelMsg::ExitSignal { .. }) | None => {
                    return Err(ServerError::lost(true));
                }
                _ => continue,
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/integration/po_client/server_access/execute/mod.rs"]
mod integration_tests;

//! Computer CLI's access to a personal Host. The Desktop connection pool
//! never lends this caller a channel or accepts its restricted connections.
use super::{
    lines::ServerError,
    connections::{Device, ServerConnections},
};
use crate::agent::contract::session_port::ComputerShell;
use crate::application::computers::Operation;
use russh::ChannelMsg;
pub mod cli;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Read,
    Exec,
    Device,
}

impl Purpose {
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Self::Read => "read-v1",
            Self::Exec => "exec-v1",
            Self::Device => "device-exec-v1",
        }
    }
}

/// A choice made by the user. Names are for presentation only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    device: String,
    registration: String,
    folder: String,
    revision: i64,
    shell: ComputerShell,
    platform: String,
    pub(super) purpose: Purpose,
}

impl Target {
    pub fn folder_revision(&self) -> (String, i64) {
        if self.purpose == Purpose::Device {
            (format!("device:{}", self.folder), 1)
        } else {
            (self.folder.clone(), self.revision)
        }
    }

    pub fn device(device: &Device) -> Option<Self> {
        let id = device.exec_grant.as_deref()?;
        if !device.availability(Operation::DeviceExec).ready() {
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
            purpose: Purpose::Device,
        })
    }

    pub fn resolve(device: &Device, folder: &str) -> Option<Self> {
        Self::for_action(device, folder, Purpose::Exec)
    }

    pub fn readable(device: &Device, folder: &str) -> Option<Self> {
        Self::for_action(device, folder, Purpose::Read)
    }

    fn for_action(device: &Device, folder: &str, purpose: Purpose) -> Option<Self> {
        let operation = match purpose {
            Purpose::Device => return Self::device(device).filter(|t| t.folder == folder),
            Purpose::Read => Operation::Read(folder),
            Purpose::Exec => Operation::ProjectExec(folder),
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
pub struct ExecClient<'a> {
    hosts: &'a ServerConnections,
    target: &'a Target,
}

impl ServerConnections {
    pub fn exec_client<'a>(&'a self, target: &'a Target) -> ExecClient<'a> {
        ExecClient {
            hosts: self,
            target,
        }
    }

    #[cfg(test)]
    async fn computer_exec(&self, target: &Target, argv: &[String]) -> Result<Command, ServerError> {
        self.exec_client(target).execute(&command(argv)?).await
    }
}

impl ExecClient<'_> {
    pub async fn execute(self, cmd: &str) -> Result<Command, ServerError> {
        self.dispatch(cmd, None).await
    }

    /// SSH Exec carries a single literal command. Only the target chooses its shell.
    async fn dispatch(
        self,
        cmd: &str,
        check: Option<cli::CheckAttachment>,
    ) -> Result<Command, ServerError> {
        let Self { hosts, target } = self;
        if !cli::valid_command(cmd) {
            return Err(ServerError::new("invalid_request"));
        }
        if !matches!(target.purpose, Purpose::Exec | Purpose::Device) {
            return Err(ServerError::new("not_allowed"));
        }
        let (access, _) = hosts.connect(&target.folder, Some(target)).await?;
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
#[path = "../../../../tests/regression/hosts/integration/po_client/server_access/execute/mod.rs"]
mod integration_tests;

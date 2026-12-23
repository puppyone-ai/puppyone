//! Computer CLI's access to a personal Host. The Desktop connection pool
//! never lends this caller a channel or accepts its restricted connections.
use super::{
    lines::HostError,
    protocol::Capability,
    remote::{Device, Hosts},
};
use russh::ChannelMsg;
pub mod cli;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Read,
    Exec,
}

impl Purpose {
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Self::Read => "read-v1",
            Self::Exec => "exec-v1",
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
    pub(super) purpose: Purpose,
}

impl Target {
    pub fn folder_revision(&self) -> (String, i64) {
        (self.folder.clone(), self.revision)
    }

    pub fn resolve(device: &Device, folder: &str) -> Option<Self> {
        Self::for_action(device, folder, Purpose::Exec)
    }

    pub fn readable(device: &Device, folder: &str) -> Option<Self> {
        Self::for_action(device, folder, Purpose::Read)
    }

    fn for_action(device: &Device, folder: &str, purpose: Purpose) -> Option<Self> {
        if device.managed_by.is_some() || device.id.starts_with("vm:") {
            return None;
        }
        let action = match purpose {
            Purpose::Read => Capability::Read,
            Purpose::Exec => Capability::Shell,
        };
        let path = device.resolve_folder(Some(folder), action)?;
        if path.is_home && purpose == Purpose::Exec {
            return None;
        }
        Some(Self {
            device: device.id.clone(),
            registration: device.registration().to_owned(),
            folder: path.id.clone(),
            revision: path.revision,
            purpose,
        })
    }

    pub(super) fn matches(&self, device: &Device, folder: &str) -> bool {
        Self::for_action(device, folder, self.purpose).as_ref() == Some(self)
    }
}

// Both the POSIX sandbox and WSL use sh -c. Pass argv literally, even when
// the provider supplied whitespace, quotes or command substitutions.
fn command(args: &[String]) -> Result<String, HostError> {
    if args.first().is_none_or(|s| s.is_empty()) {
        return Err(HostError::new("invalid_request"));
    }
    let mut command = String::new();
    for arg in args {
        if arg.contains('\0') || arg.len() > 65536 {
            return Err(HostError::new("invalid_request"));
        }
        if !command.is_empty() {
            command.push(' ');
        }
        command.push('\'');
        command.push_str(&arg.replace('\'', "'\\''"));
        command.push('\'');
        if command.len() > 65536 {
            return Err(HostError::new("invalid_request"));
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

impl Hosts {
    /// A delegated reader gets exactly one Files request on its own connection.
    async fn computer_read(
        &self,
        target: &Target,
        request: super::protocol::Request,
    ) -> Result<serde_json::Value, HostError> {
        use super::protocol::Request;
        if target.purpose != Purpose::Read
            || !matches!(request, Request::List { .. } | Request::Read { .. })
        {
            return Err(HostError::new("not_allowed"));
        }
        let (access, _) = self.connect(&target.folder, Some(target)).await?;
        access.files().await?.request(&request).await
    }

    /// One connection per non-interactive command. No implicit retries.
    pub async fn computer_exec(
        &self,
        target: &Target,
        argv: &[String],
    ) -> Result<Command, HostError> {
        if target.purpose != Purpose::Exec {
            return Err(HostError::new("not_allowed"));
        }
        let cmd = command(argv)?;
        let (access, _) = self.connect(&target.folder, Some(target)).await?;
        let channel = access.exec(&cmd).await?;
        channel.eof().await.map_err(|_| HostError::lost(true))?;
        Ok(Command {
            channel,
            _access: access,
        })
    }
}

impl Command {
    /// EOF is not an exit status. A lost connection is an uncertain outcome.
    pub async fn next_output(&mut self) -> Result<Output, HostError> {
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
                    return Err(HostError::lost(true));
                }
                _ => continue,
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/computer.rs"]
mod integration_tests;

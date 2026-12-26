//! Access one authorized server. Check the pinned key on every connection.
use super::{
    agent_session::RemoteAgentSessionClient,
    lines::{FilesClient, ServerError},
    protocol::{AGENT_COMMAND, AGENT_SESSION_SUBSYSTEM, FILES_SUBSYSTEM},
};
pub use po_transport::ssh::{new_key, public_line};
use russh::{Channel, keys::{Certificate, PrivateKey, PublicKey}};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite};

/// The access side's check of the host: only the registered key.
struct Verifier {
    host_key: PublicKey,
}
impl russh::client::Handler for Verifier {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(match key {
            russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } => {
                key.key_data() == self.host_key.key_data()
            }
            _ => false,
        })
    }
}

/// One SSH connection to a folder on another computer.
pub struct Access {
    handle: russh::client::Handle<Verifier>,
    files: tokio::sync::Mutex<Option<FilesClient>>,
    agent_session: tokio::sync::Mutex<Option<RemoteAgentSessionClient>>,
}
impl Access {
    /// Logs in to `folder` over `stream` with `key` and the certificate the
    /// Cloud issued for it, checking the host against `host_key`.
    pub async fn connect<S>(
        stream: S,
        folder: &str,
        key: PrivateKey,
        certificate: &str,
        host_key: &str,
    ) -> Result<Self, ServerError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let certificate = Certificate::from_openssh(certificate.trim())
            .map_err(|_| ServerError::new("folder_unavailable"))?;
        let host_key = PublicKey::from_openssh(host_key.trim())
            .map_err(|_| ServerError::new("folder_unavailable"))?;
        let config = Arc::new(russh::client::Config {
            // Two unanswered keepalives (about 20 s) end a dropped connection.
            keepalive_interval: Some(Duration::from_secs(10)),
            keepalive_max: 2,
            ..Default::default()
        });
        let mut handle = tokio::time::timeout(
            Duration::from_secs(20),
            russh::client::connect_stream(config, stream, Verifier { host_key }),
        )
        .await
        .map_err(|_| ServerError::new("device_timeout"))?
        .map_err(|_| ServerError::new("network_unavailable"))?;
        let auth = handle
            .authenticate_openssh_cert(folder, Arc::new(key), certificate)
            .await
            .map_err(|_| ServerError::new("network_unavailable"))?;
        if !auth.success() {
            return Err(ServerError::new("folder_unavailable"));
        }
        Ok(Self {
            handle,
            files: tokio::sync::Mutex::new(None),
            agent_session: tokio::sync::Mutex::new(None),
        })
    }
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }
    /// The folder's files channel, opened once and reused while open.
    pub async fn files(&self) -> Result<FilesClient, ServerError> {
        let mut files = self.files.lock().await;
        if let Some(open) = files.as_ref().filter(|f| f.is_open()) {
            return Ok(open.clone());
        }
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|_| ServerError::new("network_unavailable"))?;
        channel
            .request_subsystem(true, FILES_SUBSYSTEM)
            .await
            .map_err(|_| ServerError::new("folder_unavailable"))?;
        confirmed(&mut channel)
            .await
            .map_err(|_| ServerError::new("folder_unavailable"))?;
        let client = FilesClient::new(channel.into_stream());
        *files = Some(client.clone());
        Ok(client)
    }
    /// The folder's Channel 1 structured Agent session subsystem, opened once
    /// and reused while open over this same SSH connection.
    pub async fn agent_session(&self) -> Result<RemoteAgentSessionClient, ServerError> {
        let mut slot = self.agent_session.lock().await;
        if let Some(open) = slot.as_ref().filter(|c| c.is_open()) {
            return Ok(open.clone());
        }
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|_| ServerError::new("network_unavailable"))?;
        channel
            .request_subsystem(true, AGENT_SESSION_SUBSYSTEM)
            .await
            .map_err(|_| ServerError::new("folder_unavailable"))?;
        confirmed(&mut channel)
            .await
            .map_err(|_| ServerError::new("folder_unavailable"))?;
        let client = RemoteAgentSessionClient::new(channel.into_stream());
        *slot = Some(client.clone());
        Ok(client)
    }
    /// A terminal (`launcher` "shell") or an Agent, with a pty.
    pub async fn terminal(
        &self,
        launcher: &str,
        cols: u32,
        rows: u32,
    ) -> Result<Channel<russh::client::Msg>, ServerError> {
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|_| ServerError::new("network_unavailable"))?;
        channel
            .request_pty(true, "xterm-256color", cols, rows, 0, 0, &[])
            .await
            .map_err(|_| ServerError::new("not_allowed"))?;
        confirmed(&mut channel).await?;
        let started = if launcher == "shell" {
            channel.request_shell(true).await
        } else {
            channel
                .exec(true, format!("{AGENT_COMMAND} {launcher}"))
                .await
        };
        started.map_err(|_| ServerError::new("not_allowed"))?;
        confirmed(&mut channel).await?;
        Ok(channel)
    }
    /// One command, binary safe, with its exit status.
    pub async fn exec(&self, command: &str) -> Result<Channel<russh::client::Msg>, ServerError> {
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|_| ServerError::new("network_unavailable"))?;
        channel
            .exec(true, command)
            .await
            .map_err(|_| ServerError::lost(true))?;
        loop {
            match channel.wait().await {
                Some(russh::ChannelMsg::Success) => break,
                Some(russh::ChannelMsg::Failure) => return Err(ServerError::new("not_allowed")),
                Some(russh::ChannelMsg::Close) | None => return Err(ServerError::lost(true)),
                _ => {}
            }
        }
        Ok(channel)
    }
    pub async fn close(&self) {
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "")
            .await;
    }
}

/// A terminal or an Agent running on the other computer, as its view
/// reads and drives it.
pub struct RemoteSession(Channel<russh::client::Msg>);
/// What a [`RemoteSession`] says next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Data(Vec<u8>),
    Exit(u32),
    Closed,
}
impl RemoteSession {
    pub async fn next(&mut self) -> Output {
        loop {
            match self.0.wait().await {
                Some(russh::ChannelMsg::Data { data })
                | Some(russh::ChannelMsg::ExtendedData { data, .. }) => {
                    return Output::Data(data.to_vec());
                }
                Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                    return Output::Exit(exit_status);
                }
                Some(russh::ChannelMsg::Close) | None => return Output::Closed,
                Some(_) => {}
            }
        }
    }
    pub async fn input(&self, bytes: &[u8]) {
        let _ = self.0.data(bytes).await;
    }
    pub async fn resize(&self, cols: u16, rows: u16) {
        let _ = self.0.window_change(cols.into(), rows.into(), 0, 0).await;
    }
    pub async fn close(&self) {
        let _ = self.0.close().await;
    }
}
impl Access {
    /// [`Access::terminal`] as a session for a view.
    pub async fn session(
        &self,
        launcher: &str,
        cols: u16,
        rows: u16,
    ) -> Result<RemoteSession, ServerError> {
        self.terminal(launcher, cols.into(), rows.into())
            .await
            .map(RemoteSession)
    }
}

/// Waits for the host's answer to the request just sent on `channel`.
async fn confirmed(channel: &mut Channel<russh::client::Msg>) -> Result<(), ServerError> {
    loop {
        match channel.wait().await {
            Some(russh::ChannelMsg::Success) => return Ok(()),
            Some(russh::ChannelMsg::Failure) | Some(russh::ChannelMsg::Close) | None => {
                return Err(ServerError::new("not_allowed"));
            }
            Some(_) => {}
        }
    }
}

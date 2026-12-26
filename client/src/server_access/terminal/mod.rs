//! Interactive PTY on an authorized Server channel.
use super::{ssh::Access, lines::ServerError};
use russh::Channel;
use super::{
    connections::ServerConnections,
    protocol::{Capability, SHELL_LAUNCHER},
};

/// Shells and Agent CLIs share PTY framing but require different grants,
/// including provider sign-in invocations. The Server validates the launcher.
fn launcher_capability(launcher: &str) -> Capability {
    if launcher == SHELL_LAUNCHER {
        Capability::Shell
    } else {
        Capability::Agent
    }
}

impl ServerConnections {
    pub async fn terminal(
        &self,
        folder: &str,
        launcher: &str,
        cols: u16,
        rows: u16,
    ) -> Result<RemoteSession, ServerError> {
        self.access_for(folder, launcher_capability(launcher))
            .await?
            .session(launcher, cols, rows)
            .await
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

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/server_access/terminal.rs"]
mod unit_tests;

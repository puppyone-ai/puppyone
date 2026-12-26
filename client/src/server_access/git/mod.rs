//! Typed Changes panel operations. The transport checks the current Git grant
//! and may reconnect for a status read. Mutations are always sent at most once.
use super::{
    connections::ServerConnections,
    lines::ServerError,
    protocol::{GitRequest, Request, relative_path},
};
use serde::Deserialize;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Change {
    Stage(String),
    Unstage(String),
    StageAll,
    UnstageAll,
    Commit(String),
}

impl Change {
    fn request(self) -> Result<GitRequest, ServerError> {
        let mut request = GitRequest::default();
        request.op = match self {
            Self::Stage(ref path) | Self::Unstage(ref path) => {
                let op = if matches!(self, Self::Stage(_)) {
                    "stage"
                } else {
                    "unstage"
                };
                request
                    .paths
                    .push(relative_path(path, false).map_err(ServerError::new)?);
                op
            }
            Self::StageAll => "stage_all",
            Self::UnstageAll => "unstage_all",
            Self::Commit(message) => {
                let message = message.trim();
                if message.is_empty() || message.encode_utf16().count() > 10_000 {
                    return Err(ServerError::new("invalid_content"));
                }
                request.message = Some(message.into());
                "commit"
            }
        }
        .into();
        Ok(request)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
struct Entry {
    path: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub is_repo: bool,
    pub branch: Option<String>,
    #[serde(default)]
    staged_entries: Vec<Entry>,
    #[serde(default)]
    unstaged_entries: Vec<Entry>,
    #[serde(default)]
    untracked_entries: Vec<Entry>,
}

impl GitStatus {
    pub fn staged(&self) -> impl Iterator<Item = &str> {
        self.staged_entries.iter().map(|entry| entry.path.as_str())
    }

    pub fn changed(&self) -> impl Iterator<Item = &str> {
        self.unstaged_entries
            .iter()
            .chain(&self.untracked_entries)
            .map(|entry| entry.path.as_str())
    }
}

pub struct GitClient<'a> {
    connections: &'a ServerConnections,
    folder: &'a str,
}

impl ServerConnections {
    pub fn git<'a>(&'a self, folder: &'a str) -> GitClient<'a> {
        GitClient {
            connections: self,
            folder,
        }
    }
}

impl GitClient<'_> {
    pub async fn status(&self) -> Result<GitStatus, ServerError> {
        let request = GitRequest {
            op: "status".into(),
            ..Default::default()
        };
        let reply = self
            .connections
            .request(self.folder, &Request::Git(request))
            .await?;
        serde_json::from_value(reply).map_err(|_| ServerError::new("invalid_response"))
    }

    pub async fn apply(&self, change: Change) -> Result<(), ServerError> {
        let request = change.request()?;
        self.connections
            .request(self.folder, &Request::Git(request))
            .await?;
        Ok(())
    }
}
#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/server_access/git.rs"]
mod unit_tests;

//! The personal Host owns the directory. Only authenticated local IPC carries ChatKeys.
use super::session_port::SessionSummary;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectKind {
    Chats,
    Workspace,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatProject {
    pub id: String,
    pub name: String,
    pub kind: ProjectKind,
}

/// A stable, ordered projection. No paths, execution credentials or chat bodies.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectDirectory {
    pub revision: String,
    pub projects: Vec<ChatProject>,
    pub sessions: Vec<SessionSummary>,
}

/// Only explicit user actions. No replace-all operation and no client-supplied roots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ProjectEdit {
    Create {
        id: String,
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Assign {
        session: String,
        project: Option<String>,
    },
    Remove {
        id: String,
    },
}

pub type ChatKey = (String, String); // exact workspace root, opaque session id

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DirectoryEntry {
    pub key: ChatKey,
    pub listed: bool,
    pub record: Option<(String, String, String)>, // provider, title, updated_at
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DirectoryChanges {
    pub revision: i64,
    pub entries: Vec<DirectoryEntry>,
}

//! The personal Server owns the directory. Only authenticated local IPC carries ChatKeys.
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

impl ProjectDirectory {
    // This reserved workspace is local to the authenticated folder grant. The
    // client already has its label. Never synthesize a name from a private path.
    const FOLDER: &'static str = "folder";

    pub fn single_folder(mut sessions: Vec<SessionSummary>) -> Self {
        for session in &mut sessions {
            session.project_id =
                (!session.archived && !session.history_only).then(|| Self::FOLDER.to_owned());
        }
        Self {
            revision: String::new(),
            projects: vec![ChatProject {
                id: Self::FOLDER.into(),
                kind: ProjectKind::Workspace,
                name: String::new(),
            }],
            sessions,
        }
    }

    pub fn is_single_folder(&self) -> bool {
        matches!(self.projects.as_slice(), [group] if group.kind == ProjectKind::Workspace && group.id == Self::FOLDER)
    }

    /// A revision alone cannot turn a plain history list into a directory.
    /// Even an empty computer has its Chats group; an exact grant has one workspace.
    pub fn has_valid_membership(&self) -> bool {
        let mut groups = std::collections::HashSet::new();
        let mut sessions = std::collections::HashSet::new();
        (self.is_single_folder() || self.projects.iter().any(|p| p.kind == ProjectKind::Chats))
            && self
                .projects
                .iter()
                .all(|p| !p.id.is_empty() && groups.insert(&p.id))
            && self.sessions.iter().all(|s| {
                !s.id.trim().is_empty()
                    && sessions.insert(&s.id)
                    && if s.history_only || s.archived {
                        s.project_id.is_none()
                    } else {
                        s.project_id.as_ref().is_some_and(|id| groups.contains(id))
                    }
            })
    }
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

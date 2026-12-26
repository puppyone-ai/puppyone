//! Shared identity and metadata types for a Cloud Computer's Agent chats.
//!
//! All Cloud Computer Agent execution now runs through the computer's
//! PuppyOne Server (`CloudComputerSessionPort` over SSH Channel 1); the legacy
//! `/agents/runs` HTTP client has been retired (Step 15d).
use crate::cloud_access::account::{Broker, model::Binding};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The Cloud Project target an Agent conversation is associated with: the same
/// identity (account binding and storage namespace) as the Cloud files on screen.
#[derive(Clone)]
pub struct AgentTarget {
    pub broker: Arc<Broker>,
    pub binding: Binding,
    pub project: String,
    pub workbench: Option<String>,
    /// The workspace's storage identity (API, account, Project, root).
    pub storage: String,
}

impl AgentTarget {
    /// Builds a zero-latency Control-Plane target for `project` without waking
    /// or allocating compute. Shares the exact same `storage` identity as an
    /// opened Cloud `Workspace`.
    pub fn control_plane(broker: Arc<Broker>, binding: Binding, project: String) -> Option<Self> {
        let storage = super::storage_identity(&binding, &project).ok()?;
        Some(Self {
            broker,
            binding,
            project,
            workbench: None,
            storage: storage.as_str().to_owned(),
        })
    }
}

impl std::fmt::Debug for AgentTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentTarget")
            .field("project", &self.project)
            .field("workbench", &self.workbench)
            .field("storage", &self.storage)
            .finish()
    }
}

/// Metadata summary for a Cloud conversation record (used by sidebar library
/// reconciliation and dev-capture fixtures).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub agent_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub owner_user_id: Option<String>,
    #[serde(default)]
    pub owner_name: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

impl Session {
    /// Deterministic seed handle for reopening a known Cloud conversation by `id`.
    pub fn by_id(id: impl Into<String>, title: Option<String>) -> Self {
        Self {
            id: id.into(),
            agent_id: String::new(),
            title,
            mode: String::new(),
            visibility: None,
            owner_user_id: None,
            owner_name: None,
            updated_at: String::new(),
        }
    }

    /// Whether this session is shared across Project members.
    pub fn is_shared(&self) -> bool {
        self.visibility.as_deref() == Some("project")
    }
}

/// Inline image attachment staged by the Cloud launcher composer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudAttachment {
    pub kind: String,
    pub name: String,
    pub mime_type: String,
    pub data_base64: String,
}

/// An identifier safe to place in a URL path segment.
pub(super) fn segment(id: &str) -> Result<&str, &'static str> {
    if !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Ok(id)
    } else {
        Err("Cloud Agent identifier is invalid.")
    }
}

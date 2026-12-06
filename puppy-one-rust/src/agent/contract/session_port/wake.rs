//! Dual-plane compute wake state and team collaboration metadata for
//! Channel 1 (`AgentSessionPort`).
use super::types::SessionVisibility;
use serde::{Deserialize, Serialize};

/// Explicit compute-plane wake state advertised by backends that separate
/// instant chat control from on-demand compute sandboxes (Cloud Dual-Plane).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputeWakeState {
    #[default]
    Live,
    Sleeping,
    Waking,
    Failed,
}

/// Team visibility, ownership, and handoff metadata projected for the unified
/// `TaskBar`, `VisibilityToggle`, and `ReadOnlyTaskDock`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TeamSessionMeta {
    /// True when the session lives on a shared Team machine (vs personal machine).
    pub team_machine: bool,
    pub visibility: SessionVisibility,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    /// Name of the teammate whose task was just taken over (renders brief handoff banner).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_over_notice: Option<String>,
}

impl TeamSessionMeta {
    pub fn is_shared(&self) -> bool {
        self.visibility == SessionVisibility::Project
    }

    pub fn is_teammate_owned(&self, current_user_id: Option<&str>) -> bool {
        let Some(me) = current_user_id.filter(|s| !s.is_empty()) else {
            return false;
        };
        let Some(owner) = self.owner_user_id.as_deref().filter(|s| !s.is_empty()) else {
            return false;
        };
        owner != me
    }

    pub fn is_team_context(&self, current_user_id: Option<&str>) -> bool {
        self.team_machine || self.is_shared() || self.is_teammate_owned(current_user_id)
    }
}

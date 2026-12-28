pub mod appearance_outbox;
pub mod billing_store;
pub mod chat_apps_store;
pub mod home_details;
pub mod home_details_store;
pub mod home_previews;
pub mod installations;
pub mod organizations_store;
pub mod presence;
pub mod spaces;
pub mod wake_policy;
pub mod workspace_agents_store;

/// Non-persistent state belongs to a single broker instance and login, even
/// when a new process or account starts another generation with the same number.
pub fn login_key(binding: &crate::cloud_access::account::model::Binding) -> String {
    serde_json::json!([
        binding.environment.api(), binding.user, binding.instance, binding.epoch
    ]).to_string()
}

pub fn project_key(binding: &crate::cloud_access::account::model::Binding, project: &str) -> String {
    serde_json::json!([login_key(binding), project]).to_string()
}

/// Only an explicit refusal or removal invalidates a previously visible resource.
pub(crate) fn directory_refused(status: Option<u16>) -> bool {
    matches!(status, Some(401 | 403 | 404 | 410))
}

pub use wake_policy::{
    ComputePlaneSnapshot, ComputeSurface, WakeDecision, WakeReason, decide_wake,
    surface_needs_compute,
};

//! Only the wire schema lives here. The Client owns classification and the
//! identity of an attempt, including retries after a lost response.
pub use po_client::application::computers::cloud::creation::{CreationIntent, CreationProblem};
use po_client::application::computers::cloud::projects::CreationDestinations;

use crate::SpaceInfo;

/// Display options from the most recent verified directory. Submission
/// still rechecks the real membership and binding in the Client.
#[derive(uniffi::Record, Clone, Debug)]
pub struct CreationOptions {
    pub choices: Vec<SpaceInfo>,
    pub selected: Option<SpaceInfo>,
}

#[uniffi::export]
pub fn creation_options(spaces: Vec<SpaceInfo>, selected_id: Option<String>) -> CreationOptions {
    let allowed = CreationDestinations::from_permissions(
        spaces
            .iter()
            .map(|space| (space.id.as_str(), space.can_create_projects)),
    );
    let selected = allowed.selection(selected_id.as_deref());
    CreationOptions {
        choices: spaces
            .iter()
            .filter(|s| allowed.contains(&s.id))
            .cloned()
            .collect(),
        selected: spaces
            .iter()
            .find(|s| Some(s.id.as_str()) == selected)
            .cloned(),
    }
}

#[uniffi::remote(Record)]
pub struct CreationIntent {
    pub organization_id: Option<String>,
    pub name: String,
    pub shape: String,
    pub color: String,
    pub operation: String,
}

#[uniffi::remote(Enum)]
pub enum CreationProblem {
    ProjectLimitReached,
    PermissionDenied,
    SignInRequired,
    Unavailable,
    ScopeChanged,
    OutcomeUnknown,
    Other,
}

#[uniffi::export]
pub fn prepare_cloud_creation(
    previous: Option<CreationIntent>,
    organization_id: Option<String>,
    name: String,
    shape: String,
    color: String,
) -> CreationIntent {
    CreationIntent::prepare(
        previous.as_ref(),
        organization_id.as_deref(),
        &name,
        &shape,
        &color,
    )
}

impl From<CreationProblem> for crate::MobileError {
    fn from(problem: CreationProblem) -> Self {
        Self::Creation {
            problem,
            reason: po_platform::localization::t(problem.message_key()).to_owned(),
        }
    }
}

//! Only the wire schema lives here. The Client owns classification and the
//! identity of an attempt, including retries after a lost response.
pub use po_client::application::computers::cloud::creation::{CreationIntent, CreationProblem};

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

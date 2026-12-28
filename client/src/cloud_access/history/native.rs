//! Bound, cancellable history reads for native clients.
use super::{Commit, History, Invalid, detail_request, page_request, parse_detail, parse_page};
use crate::cloud_access::account::{Broker, Cancellation, Error as AuthError, model::Binding};

/// Keep transport failures distinct from invalid payloads on every platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Auth(AuthError),
    Invalid(Invalid),
}
impl Failure {
    /// `isHistorySnapshotRestartError`: the server says the snapshot moved.
    pub fn restarts(self) -> bool {
        self == Self::Auth(AuthError::Http(409))
    }
}

pub(crate) fn read_page(
    broker: &Broker,
    binding: &Binding,
    cancel: &Cancellation,
    project: &str,
    cursor: Option<&str>,
) -> Result<History, Failure> {
    let request = page_request(project, cursor).ok_or(Failure::Invalid(Invalid::Project))?;
    let value = broker
        .request_scoped(binding, &request, cancel)
        .map_err(Failure::Auth)?;
    parse_page(&value, project, cursor.is_some()).map_err(Failure::Invalid)
}

pub(crate) fn read_detail(
    broker: &Broker,
    binding: &Binding,
    cancel: &Cancellation,
    project: &str,
    id: &str,
) -> Result<Commit, Failure> {
    let request = detail_request(project, id).ok_or(Failure::Invalid(Invalid::Project))?;
    let value = broker
        .request_scoped(binding, &request, cancel)
        .map_err(Failure::Auth)?;
    parse_detail(&value, id).map_err(Failure::Invalid)
}

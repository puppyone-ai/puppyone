//! Project and organization discovery. An account grant and a deployment
//! feature are independent; neither a cached row nor a default org is a grant.
use crate::cloud_access::{
    account::{Broker, Error, model::Binding},
    catalog::{self, ACTIVITY_CONCURRENCY, CloudEntry},
    organizations::OrganizationMembership,
};
use std::{sync::Arc, time::Duration};

/// Only known memberships may narrow an existing list. Missing org IDs are
/// legacy personal rows. A refusal (no memberships) withdraws those too.
pub fn retain_projects(entries: &mut Vec<CloudEntry>, orgs: &[OrganizationMembership]) -> bool {
    let before = entries.len();
    entries.retain(|entry| {
        !orgs.is_empty()
            && entry
                .org
                .as_deref()
                .is_none_or(|id| orgs.iter().any(|org| org.id == id))
    });
    entries.len() != before
}

pub fn projects_in(entries: &[CloudEntry], org: &str) -> Vec<CloudEntry> {
    entries
        .iter()
        .filter(|e| !org.is_empty() && e.org.as_deref() == Some(org))
        .cloned()
        .collect()
}

pub fn creatable_organizations(entries: &[OrganizationMembership]) -> Vec<(String, String)> {
    entries
        .iter()
        .filter(|org| destination(entries, Some(&org.id)).is_some())
        .map(|org| (org.id.clone(), org.name.clone()))
        .collect()
}

/// Explicit destinations never fall through to the default. A legacy caller
/// can ask for the unique writable default with `default_destination`.
pub fn destination<'a>(
    memberships: &'a [OrganizationMembership],
    selected: Option<&str>,
) -> Option<&'a OrganizationMembership> {
    let id = selected.filter(|id| !id.is_empty())?;
    let mut matching = memberships.iter().filter(|m| m.id == id);
    let org = matching.next()?;
    (org.can_create_projects && matching.next().is_none()).then_some(org)
}

pub fn default_destination(
    memberships: &[OrganizationMembership],
) -> Option<&OrganizationMembership> {
    let mut defaults = memberships.iter().filter(|s| s.is_default);
    let only = defaults.next()?;
    if defaults.next().is_some() {
        return None;
    }
    destination(memberships, Some(&only.id))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListingFailure {
    Denied,
    Unavailable,
    Stopped,
}

impl From<Error> for ListingFailure {
    fn from(error: Error) -> Self {
        use Error::*;
        match error {
            InvalidCredentials | Expired => Self::Denied,
            Http(status) | Service(status, _) | Response(status, _, _)
                if crate::application::account::directory_refused(Some(status)) =>
            {
                Self::Denied
            }
            Timeout
            | Unavailable
            | InvalidResponse
            | Http(408 | 425 | 429 | 500..=599)
            | Service(408 | 425 | 429 | 500..=599, _) => Self::Unavailable,
            Response(408 | 425 | 429 | 500..=599, _, detail) if detail.retryable != Some(false) => {
                Self::Unavailable
            }
            _ => Self::Stopped,
        }
    }
}

/// Both native adapters supply a timer and cancel it on a newer read.
/// The capped interval keeps a long outage recoverable without a restart.
pub fn retry_delay(attempt: usize) -> Duration {
    Duration::from_secs([3, 10, 30, 60].get(attempt).copied().unwrap_or(120))
}

#[derive(Clone)]
pub struct ProjectList {
    pub(super) broker: Arc<Broker>,
    pub(super) binding: Binding,
}

impl ProjectList {
    pub fn new(broker: Arc<Broker>, binding: Binding) -> Self {
        Self { broker, binding }
    }

    pub fn read(&self) -> Result<Vec<CloudEntry>, ListingFailure> {
        if self.broker.signed_in_binding().as_ref() != Some(&self.binding) {
            return Err(ListingFailure::Stopped);
        }
        catalog::read_projects(&self.broker, &self.binding).map_err(Into::into)
    }

    /// A history lookup never launches compute. An absent date leaves the
    /// project metadata time untouched.
    pub fn activity(&self, projects: &[CloudEntry]) -> Vec<ActivityJob> {
        let width = projects.len().div_ceil(ACTIVITY_CONCURRENCY).max(1);
        projects
            .chunks(width)
            .map(|chunk| ActivityJob {
                account: self.clone(),
                ids: chunk.iter().map(|p| p.id.clone()).collect(),
            })
            .collect()
    }
}

pub struct ActivityJob {
    account: ProjectList,
    ids: Vec<String>,
}

impl ActivityJob {
    pub fn run(self) -> Vec<(String, i64)> {
        let ProjectList { broker, binding } = self.account;
        let mut dates = Vec::new();
        for id in self.ids {
            if broker.signed_in_binding().as_ref() != Some(&binding) {
                break;
            }
            if let Some(time) = catalog::last_activity(&broker, &binding, &id) {
                dates.push((id, time));
            }
        }
        dates
    }
}

//! Project and organization discovery. An account grant and a deployment
//! feature are independent; neither a cached row nor a default org is a grant.
use crate::cloud_access::{
    account::{Broker, Error, model::Binding},
    catalog::{self, CloudEntry},
    organizations::OrganizationMembership,
};
use std::{collections::HashSet, sync::Arc, time::Duration};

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

/// Eligible ids in one directory snapshot. Duplicate rows are ambiguous
/// even if only one of them says the account can create a project.
pub struct CreationDestinations<'a> {
    ids: HashSet<&'a str>,
}

impl<'a> CreationDestinations<'a> {
    pub fn from_permissions(rows: impl IntoIterator<Item = (&'a str, bool)>) -> Self {
        let mut seen = HashSet::new();
        let mut ids = HashSet::new();
        for (id, allowed) in rows {
            if id.is_empty() || id.trim() != id {
                continue;
            }
            if !seen.insert(id) {
                ids.remove(id);
            } else if allowed {
                ids.insert(id);
            }
        }
        Self { ids }
    }

    pub fn from_memberships(rows: &'a [OrganizationMembership]) -> Self {
        Self::from_permissions(rows.iter().map(|m| (m.id.as_str(), m.can_create_projects)))
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    /// A fresh picker can preselect its only eligible option. An explicit
    /// selection that disappeared must stay unresolved until the next tap.
    pub fn selection(&self, choice: Option<&str>) -> Option<&'a str> {
        match choice {
            Some(id) => self.ids.get(id).copied(),
            None if self.ids.len() == 1 => self.ids.iter().next().copied(),
            None => None,
        }
    }
}

pub fn creatable_organizations(entries: &[OrganizationMembership]) -> Vec<(String, String)> {
    let allowed = CreationDestinations::from_memberships(entries);
    entries
        .iter()
        .filter(|org| allowed.contains(&org.id))
        .map(|org| (org.id.clone(), org.name.clone()))
        .collect()
}

/// Explicit destinations never fall through to the default. A legacy caller
/// can ask for the unique writable default with `default_destination`.
pub fn destination<'a>(
    memberships: &'a [OrganizationMembership],
    selected: Option<&str>,
) -> Option<&'a OrganizationMembership> {
    let id = selected?;
    let allowed = CreationDestinations::from_memberships(memberships);
    if !allowed.contains(id) {
        return None;
    }
    memberships.iter().find(|m| m.id == id)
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
}

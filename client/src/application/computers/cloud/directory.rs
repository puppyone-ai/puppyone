//! The signed-in account's organization and computer directory. One active
//! read per login, with at most one queued refresh. Results never carry UI
//! objects, file handles or live Server grants.
use super::{
    creation::{CreateProject, Destination, named_appearance},
    projects::{ListingFailure, ProjectList, destination, retry_delay},
};
use crate::application::{
    account::{
        home_details_store::now_millis,
        organizations_store::{
            CreationScope, OrganizationStore, OrganizationsDone, OrganizationsJob, Status,
        },
    },
    computers::identity::{ComputerIdentity, resolve_cloud_entries},
};
use crate::cloud_access::{
    account::{Broker, model::Binding},
    catalog::CloudEntry,
    organizations::OrganizationMembership,
    services,
};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// One lifetime of a project in this account. The public identifier lets
/// native clients discard stale views even when they coalesce list changes.
struct ProjectAdmission {
    id: String,
    cancellation: crate::cloud_access::account::Cancellation,
}

impl Default for ProjectAdmission {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            cancellation: Default::default(),
        }
    }
}

pub struct CloudDirectory {
    owner: Arc<()>,
    memberships: OrganizationStore,
    login: Option<Binding>,
    entries: Vec<CloudEntry>,
    listed: bool,
    leases: std::collections::HashMap<String, ProjectAdmission>,
    ticket: u64,
    access_epoch: u64,
    pending: bool,
    again: bool,
    failures: usize,
    failure: Option<ListingFailure>,
}

pub struct Read {
    owner: Arc<()>,
    ticket: u64,
    memberships: OrganizationsJob,
    projects: ProjectList,
}

pub struct Response {
    owner: Arc<()>,
    ticket: u64,
    memberships: OrganizationsDone,
    projects: Result<Vec<CloudEntry>, ListingFailure>,
}

impl Read {
    pub fn run(self) -> Response {
        let memberships = self.memberships.run();
        let projects = if memberships.refused() {
            Err(ListingFailure::Denied)
        } else {
            self.projects.read()
        };
        Response {
            owner: self.owner,
            ticket: self.ticket,
            memberships,
            projects,
        }
    }
}

pub struct Retry {
    owner: Arc<()>,
    ticket: u64,
    pub after: Duration,
}

pub struct Update {
    pub failure: Option<ListingFailure>,
    pub retry: Option<Retry>,
}

pub struct Row {
    pub entry: CloudEntry,
    pub identity: ComputerIdentity,
    pub organization: Option<String>,
}

/// Rows preserve old unscoped responses without assigning a made-up owner.
/// A named owner, on the other hand, must still be a membership.
pub fn rows(entries: &[CloudEntry], memberships: &[OrganizationMembership]) -> Vec<Row> {
    let mut entries: Vec<_> = entries
        .iter()
        .filter(|entry| {
            entry
                .org
                .as_deref()
                .is_none_or(|id| memberships.iter().any(|org| org.id == id))
        })
        .cloned()
        .collect();
    let mut identities = resolve_cloud_entries(&entries);
    entries.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.name.cmp(&b.name)));
    entries
        .into_iter()
        .map(|entry| Row {
            identity: identities
                .remove(&entry.id)
                .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(&entry.id)),
            organization: entry
                .org
                .as_deref()
                .and_then(|id| memberships.iter().find(|m| m.id == id))
                .map(|m| m.name.clone()),
            entry,
        })
        .collect()
}

impl CloudDirectory {
    pub fn new(cache: Option<PathBuf>) -> Self {
        Self {
            owner: Arc::new(()),
            memberships: OrganizationStore::new(cache),
            login: None,
            entries: vec![],
            listed: false,
            leases: Default::default(),
            ticket: 0,
            access_epoch: 0,
            pending: false,
            again: false,
            failures: 0,
            failure: None,
        }
    }

    pub fn reset(&mut self) {
        self.owner = Arc::new(());
        self.memberships
            .ensure_for_binding(true, false, false, true, None);
        self.entries.clear();
        for (_, lease) in self.leases.drain() {
            lease.cancellation.cancel();
        }
        self.listed = false;
        self.login = None;
        self.access_epoch += 1;
        self.invalidate_read();
        self.failure = None;
    }

    fn invalidate_read(&mut self) {
        self.ticket += 1;
        self.pending = false;
        self.again = false;
        self.failures = 0;
    }

    /// A cached membership may label a row but cannot grant creation.
    pub fn creation_available(&self) -> bool {
        self.memberships.verified()
            && self
                .failure
                .is_none_or(|f| f == ListingFailure::Unavailable)
    }

    pub fn organizations(&self) -> &[OrganizationMembership] {
        self.memberships.organizations()
    }
    /// A deep link may arrive while the first list is pending. After an
    /// authoritative answer a removed project cannot reuse a cached handle.
    pub fn excludes(&self, id: &str) -> bool {
        self.listed && !self.entries.iter().any(|entry| entry.id == id)
    }

    /// Cancellation only narrows a provider grant; it supplies no authority.
    /// Readmission creates a distinct lifetime so old input cannot resume.
    pub fn lease(&mut self, id: &str) -> Option<crate::cloud_access::account::Cancellation> {
        Some(self.lifetime(id)?.cancellation.child())
    }

    fn lifetime(&mut self, id: &str) -> Option<&ProjectAdmission> {
        if id.trim().is_empty() || self.excludes(id) {
            return None;
        }
        Some(self.leases.entry(id.to_string()).or_default())
    }

    pub fn admission(&mut self, project: &str) -> Option<&str> {
        Some(&self.lifetime(project)?.id)
    }

    /// Native rows can only narrow an existing admission. A stale tap
    /// cannot mint a fresh lease after removal and readmission.
    pub fn admitted_lease(
        &self,
        project: &str,
        admission: &str,
    ) -> Option<crate::cloud_access::account::Cancellation> {
        let current = self.leases.get(project)?;
        (current.id == admission && !self.excludes(project)).then(|| current.cancellation.child())
    }

    pub fn rows(&self) -> Vec<Row> {
        rows(&self.entries, self.organizations())
    }

    pub fn begin(&mut self, broker: &Arc<Broker>, login: &Binding) -> Option<Read> {
        if broker.signed_in_binding().as_ref() != Some(login) {
            return None;
        }
        if self.login.as_ref().is_some_and(|old| old != login) {
            self.reset();
        }
        self.login = Some(login.clone());
        if self.pending {
            self.again = true;
            return None;
        }
        let memberships = self
            .memberships
            .ensure_for_binding(
                true,
                true,
                true,
                false,
                Some((broker.clone(), login.clone())),
            )
            .job?;
        self.ticket += 1;
        self.pending = true;
        Some(Read {
            owner: self.owner.clone(),
            ticket: self.ticket,
            memberships,
            projects: ProjectList::new(broker.clone(), login.clone()),
        })
    }

    pub fn retry_current(&self, retry: &Retry) -> bool {
        Arc::ptr_eq(&self.owner, &retry.owner) && self.ticket == retry.ticket && !self.pending
    }

    pub fn finish(&mut self, response: Response) -> Option<Update> {
        if !Arc::ptr_eq(&self.owner, &response.owner)
            || !self.pending
            || self.ticket != response.ticket
        {
            return None;
        }
        if !self.memberships.finish(response.memberships) {
            return None;
        }
        self.pending = false;
        let org_error = self.memberships.status() == Status::Error;
        self.failure = match response.projects {
            Ok(entries) if !org_error => {
                self.entries = entries;
                self.listed = true;
                None
            }
            Ok(_) => Some(ListingFailure::Unavailable),
            Err(failure) => Some(failure),
        };
        if self
            .failure
            .is_some_and(|f| f != ListingFailure::Unavailable)
        {
            self.entries.clear();
            self.listed = true;
            self.access_epoch += 1;
        } else {
            // Even a project-list timeout may accompany the loss of a membership.
            if let Some(orgs) = self.memberships.project_memberships() {
                super::projects::retain_projects(&mut self.entries, orgs);
            }
        }
        if self.listed {
            self.leases.retain(|id, lease| {
                let keep = self.entries.iter().any(|row| row.id == *id);
                if !keep {
                    lease.cancellation.cancel();
                }
                keep
            });
        }
        let after = if self.failure == Some(ListingFailure::Unavailable) {
            let delay = retry_delay(self.failures);
            self.failures = self.failures.saturating_add(1);
            Some(delay)
        } else {
            self.failures = 0;
            None
        };
        let after = if std::mem::take(&mut self.again) {
            Some(Duration::ZERO)
        } else {
            after
        };
        Some(Update {
            failure: self.failure,
            retry: after.map(|after| Retry {
                owner: self.owner.clone(),
                ticket: self.ticket,
                after,
            }),
        })
    }

    /// A cached organization can help paint the list. It cannot submit a
    /// project until this login has had a successful membership response.
    pub fn prepare_create(
        &self,
        broker: &Arc<Broker>,
        login: &Binding,
        input: NewComputer<'_>,
    ) -> Option<Creation> {
        if self.login.as_ref() != Some(login)
            || broker.signed_in_binding().as_ref() != Some(login)
            || !self.creation_available()
        {
            return None;
        }
        let client = services::Client::new(Arc::new(services::BrokerTransport {
            broker: broker.clone(),
            binding: login.clone(),
            cancel: Default::default(),
        }));
        let destination = input
            .organization
            .map_or(Destination::Default, Destination::Selected);
        let project = CreateProject::prepare(
            client,
            &self.memberships,
            destination,
            input.name,
            input.operation,
            Some(named_appearance(input.shape, input.color, input.operation)),
        )?;
        Some(Creation {
            owner: self.owner.clone(),
            project,
            login: login.clone(),
            access_epoch: self.access_epoch,
        })
    }

    pub fn publish(&mut self, result: Created) -> Option<String> {
        if !Arc::ptr_eq(&self.owner, &result.owner)
            || self.login.as_ref() != Some(&result.login)
            || self.access_epoch != result.access_epoch
            || !result.scope.current()
        {
            return None;
        }
        destination(self.organizations(), result.entry.org.as_deref())?;
        let id = result.entry.id.clone();
        // An earlier read cannot remove the just-created computer. Its caller
        // will schedule one fresh authoritative list after publishing.
        self.invalidate_read();
        if !self.entries.iter().any(|p| p.id == id) {
            self.entries.insert(0, result.entry);
        }
        Some(id)
    }
}

pub struct NewComputer<'a> {
    pub name: &'a str,
    pub operation: &'a str,
    pub organization: Option<&'a str>,
    pub shape: &'a str,
    pub color: &'a str,
}

pub struct Creation {
    owner: Arc<()>,
    login: Binding,
    project: CreateProject,
    access_epoch: u64,
}

pub struct Created {
    scope: CreationScope,
    owner: Arc<()>,
    login: Binding,
    entry: CloudEntry,
    access_epoch: u64,
}

impl Creation {
    pub fn run(self) -> services::Result<Created> {
        let response = self.project.run();
        // The same membership must own both successes and failures. A late
        // quota response cannot disable the next organization's create UI.
        let scope = self.project.scope();
        scope.check()?;
        let created = response?;
        Ok(Created {
            scope,
            owner: self.owner,
            login: self.login,
            access_epoch: self.access_epoch,
            entry: CloudEntry {
                capabilities_known: !created.capabilities.is_empty(),
                can_rename: created.can("project.settings.manage"),
                can_delete: created.can("project.delete"),
                can_manage_members: created.can("project.member.manage"),
                org: Some(self.project.organization().to_owned()),
                updated: Some(now_millis()),
                appearance: created.appearance.or_else(|| {
                    self.project
                        .appearance
                        .as_ref()
                        .map(ComputerIdentity::to_cloud_appearance)
                }),
                id: created.id,
                name: created.name,
            },
        })
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_client/application/computers/cloud/directory.rs"]
mod integration_tests;

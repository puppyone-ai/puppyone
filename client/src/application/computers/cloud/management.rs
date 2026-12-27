//! Project actions are a property of a verified listing and the current
//! account's selected organization. Disk rows are for display only. Cloud
//! still authorizes each individual request.
use super::projects::{ListingFailure, ProjectList};
use crate::{
    application::account::organizations_store::OrganizationStore,
    cloud_access::{
        account::{Cancellation, model::Binding},
        catalog::CloudEntry,
        organizations::Member,
        projects::ProjectUpdate,
        services::{BrokerTransport, Client, Error, Result},
    },
};
use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, Weak},
};

/// Only an authenticated project response can populate management rights.
pub struct LiveProjects {
    source: ProjectList,
    entries: Vec<CloudEntry>,
}

impl ProjectList {
    pub fn read_for_management(&self) -> std::result::Result<LiveProjects, ListingFailure> {
        Ok(LiveProjects {
            source: self.clone(),
            entries: self.read()?,
        })
    }
}

#[derive(PartialEq)]
struct Rights {
    organization: String,
    rename: bool,
    delete: bool,
    members: bool,
}

struct Grant {
    id: String,
    login: Binding,
    rights: Rights,
    client: Client,
    cancel: Cancellation,
}

/// Only the directory owns this guard. An open menu must not keep it alive.
struct Listed(Arc<Grant>);

impl Drop for Listed {
    fn drop(&mut self) {
        self.0.cancel.cancel();
    }
}

#[derive(Default)]
pub struct ProjectPermissions {
    authority: Option<String>,
    listed: HashMap<String, Listed>,
}

impl ProjectPermissions {
    /// Preserve a dialog across an ordinary refresh. Losing the entry,
    /// changing its owner, login or capabilities permanently expires it.
    pub fn apply(&mut self, response: LiveProjects) -> Vec<CloudEntry> {
        let LiveProjects { source, entries } = response;
        self.authority = Some(OrganizationStore::authority_key(&source.binding));
        let mut previous = std::mem::take(&mut self.listed);
        for entry in &entries {
            let Some(org) = entry.org.as_ref().filter(|id| !id.is_empty()) else {
                continue;
            };
            if !(entry.can_rename || entry.can_delete || entry.can_manage_members) {
                continue;
            }
            let rights = Rights {
                organization: org.clone(),
                rename: entry.can_rename,
                delete: entry.can_delete,
                members: entry.can_manage_members,
            };
            let current = previous
                .remove(&entry.id)
                .filter(|grant| grant.0.login == source.binding && grant.0.rights == rights)
                .unwrap_or_else(|| {
                    let cancel = Cancellation::default();
                    Listed(Arc::new(Grant {
                        id: entry.id.clone(),
                        login: source.binding.clone(),
                        rights,
                        client: Client::new(Arc::new(BrokerTransport {
                            broker: source.broker.clone(),
                            binding: source.binding.clone(),
                            cancel: cancel.clone(),
                        })),
                        cancel,
                    }))
                });
            self.listed.insert(entry.id.clone(), current);
        }
        entries
    }

    /// A filtered list can narrow but never create an authority.
    pub fn retain(&mut self, entries: &[CloudEntry]) {
        let kept: std::collections::HashSet<_> = entries.iter().map(|e| &e.id).collect();
        self.listed.retain(|id, _| kept.contains(id));
    }

    pub fn clear(&mut self) {
        self.authority = None;
        self.listed.clear();
    }

    /// The names of cached projects may be visible before actions are available.
    pub fn visible(
        &self,
        entries: &[CloudEntry],
        memberships: &OrganizationStore,
    ) -> Vec<CloudEntry> {
        let Some(org) = memberships.active_organization() else {
            return Vec::new();
        };
        let mut rows = super::projects::projects_in(entries, &org.id);
        let active = memberships.active_scope(&org.id).is_some()
            && self.authority.as_deref() == memberships.authority();
        for row in &mut rows {
            let rights = self
                .listed
                .get(&row.id)
                .filter(|grant| active && grant.0.rights.organization == org.id)
                .map(|g| &g.0.rights);
            row.can_rename = rights.is_some_and(|r| r.rename);
            row.can_delete = rights.is_some_and(|r| r.delete);
            row.can_manage_members = rights.is_some_and(|r| r.members);
        }
        rows
    }

    pub fn for_project(&self, id: &str, memberships: &OrganizationStore) -> Option<Management> {
        let grant = &self.listed.get(id)?.0;
        if memberships.authority()? != self.authority.as_deref()? {
            return None;
        }
        Some(Management {
            grant: grant.clone(),
            selection: memberships.active_scope(&grant.rights.organization)?,
        })
    }
}

/// Capture once when presenting an action. Keep the same handle through
/// confirmation, background work and publication of the result.
#[derive(Clone)]
pub struct Management {
    grant: Arc<Grant>,
    selection: Weak<()>,
}

impl fmt::Debug for Management {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Management").finish_non_exhaustive()
    }
}

impl PartialEq for Management {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.grant, &other.grant) && self.selection.ptr_eq(&other.selection)
    }
}

impl Management {
    pub fn project(&self) -> &str {
        &self.grant.id
    }

    pub fn current(&self) -> bool {
        self.selection.strong_count() != 0 && !self.grant.cancel.is_cancelled()
    }

    pub fn can_rename(&self) -> bool {
        self.current() && self.grant.rights.rename
    }
    pub fn can_delete(&self) -> bool {
        self.current() && self.grant.rights.delete
    }
    pub fn can_manage_members(&self) -> bool {
        self.current() && self.grant.rights.members
    }

    fn check(&self, allowed: bool) -> Result<()> {
        allowed
            .then_some(())
            .ok_or(Error::Invalid("project access"))
    }

    pub fn rename(&self, name: String) -> Result<String> {
        self.check(self.can_rename())?;
        let project = self.grant.client.update_project(
            &self.grant.id,
            ProjectUpdate {
                name: Some(name),
                ..Default::default()
            },
        )?;
        self.check(
            self.can_rename()
                && project
                    .org_id
                    .as_ref()
                    .is_none_or(|org| org == &self.grant.rights.organization),
        )?;
        Ok(project.name)
    }

    pub fn delete(&self) -> Result<()> {
        self.check(self.can_delete())?;
        self.grant.client.delete_project(&self.grant.id)?;
        self.check(self.can_delete())
    }

    /// Re-read the roster at confirmation. Someone may have gained a
    /// different role, lost access or left the organization in the meantime.
    pub fn access(&self, change: Option<Change>) -> Result<AccessList> {
        let list = self.load()?;
        let Some(change) = change else {
            return Ok(list);
        };
        let id = &self.grant.id;
        self.check(self.can_manage_members())?;
        match change {
            Change::Grant(person) if list.may_grant(&person) => self
                .grant
                .client
                .add_project_member(id, &person.user_id, "editor")?,
            Change::Remove(person) if list.may_remove(&person) => self
                .grant
                .client
                .remove_project_member(id, &person.user_id)?,
            _ => return Err(Error::Invalid("member")),
        }
        self.load()
    }

    fn load(&self) -> Result<AccessList> {
        self.check(self.can_manage_members())?;
        let grant = &self.grant;
        let project = grant.client.project(&grant.id)?;
        self.check(
            self.can_manage_members()
                && project.can("project.member.manage")
                && project.org_id.as_ref() == Some(&grant.rights.organization),
        )?;
        let organization_wide = match project.visibility.as_deref() {
            Some("org") => true,
            Some("private") => false,
            _ => return Err(Error::Invalid("project visibility")),
        };
        let members = grant.client.project_members(&grant.id)?;
        self.check(self.can_manage_members())?;
        let candidates = if organization_wide {
            Some(Vec::new())
        } else {
            grant
                .client
                .members(&grant.rights.organization)
                .ok()
                .map(|mut list| {
                    list.retain(|m| {
                        !m.user_id.is_empty()
                            && m.user_id != grant.login.user
                            && !members.iter().any(|a| a.user_id == m.user_id)
                    });
                    list.sort_by_cached_key(|m| m.label().to_lowercase());
                    list
                })
        };
        self.check(self.can_manage_members())?;
        Ok(AccessList {
            members,
            candidates,
            organization_wide,
            me: grant.login.user.clone(),
        })
    }
}

#[derive(Clone)]
pub enum Change {
    Grant(Member),
    Remove(Member),
}

pub struct AccessList {
    pub members: Vec<Member>,
    pub candidates: Option<Vec<Member>>,
    pub organization_wide: bool,
    me: String,
}

impl AccessList {
    fn matches_one(&self, list: &[Member], person: &Member) -> bool {
        if self.organization_wide || person.user_id.is_empty() || person.user_id == self.me {
            return false;
        }
        let mut matches = list.iter().filter(|m| m.user_id == person.user_id);
        matches.next().is_some_and(|m| m.role == person.role) && matches.next().is_none()
    }

    pub fn may_remove(&self, person: &Member) -> bool {
        matches!(person.role.as_str(), "editor" | "viewer")
            && self.matches_one(&self.members, person)
    }

    pub fn may_grant(&self, person: &Member) -> bool {
        self.candidates
            .as_deref()
            .is_some_and(|list| self.matches_one(list, person))
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_client/application/computers/cloud/management.rs"]
mod integration_tests;

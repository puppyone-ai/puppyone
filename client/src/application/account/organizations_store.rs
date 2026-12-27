//! Personal and team organization membership state machine and
//! disk cache (`cloud-spaces.v1.json`), without any UI runtime dependency.
//!
//! Callers drive [`OrganizationStore`] by passing an authority snapshot into
//! [`OrganizationStore::ensure_for_binding`] (or [`OrganizationStore::ensure`]),
//! running any returned [`OrganizationsJob`] off the UI thread, and feeding the
//! [`OrganizationsDone`] back into [`OrganizationStore::finish`].
use crate::cloud_access::account::{Broker, Cancellation, model::Binding};
use crate::cloud_access::{
    livery::{self, LiveryFamily},
    organizations::{self, OrganizationMembership},
    services,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Weak};

/// `status` of [`OrganizationStore`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    SignedOut,
    Loading,
    Ready,
    Error,
}

/// Blocking work requested by [`OrganizationStore`].
pub struct OrganizationsJob {
    epoch: u64,
    authority: String,
    scope: String,
    client: services::Client,
}

impl OrganizationsJob {
    /// Executes the organization discovery request off the UI thread.
    pub fn run(self) -> OrganizationsDone {
        let result = organizations::discover(&self.client);
        OrganizationsDone {
            epoch: self.epoch,
            authority: self.authority,
            scope: self.scope,
            result,
        }
    }
}

/// Result of a completed [`OrganizationsJob`], passed back to [`OrganizationStore::finish`].
pub struct OrganizationsDone {
    epoch: u64,
    authority: String,
    scope: String,
    result: services::Result<Vec<OrganizationMembership>>,
}

impl OrganizationsDone {
    fn retryable(&self) -> bool {
        self.result.as_ref().is_err_and(|error| {
            error.retryable() != Some(false)
                && (matches!(
                    error,
                    services::Error::Unavailable | services::Error::Invalid(_)
                ) || matches!(error.status_code(), Some(408 | 425 | 429 | 500..=599)))
        })
    }

    pub(crate) fn refused(&self) -> bool {
        self.result.as_ref().err().is_some_and(|error| super::directory_refused(error.status_code()))
    }
}

/// A refresh of the project list is needed only when a previously confirmed
/// membership changed. A timeout never grants a previously withdrawn scope.
pub struct OrganizationUpdate {
    pub refresh_projects: bool,
    pub retry: Option<u64>,
}

/// Effect returned by [`OrganizationStore::ensure`].
#[derive(Default)]
pub struct OrganizationsStep {
    /// Whether callers should redraw / broadcast a change.
    pub notify: bool,
    /// Optional blocking discovery job to run off the UI thread.
    pub job: Option<OrganizationsJob>,
}

/// Account-scoped disk cache (`cloud-spaces.v1.json`) retained for downgrade
/// compatibility with earlier desktop releases.
pub mod cache {
    use super::OrganizationMembership;
    use serde_json::{Value, json};
    use std::path::Path;

    pub const FILE: &str = "cloud-spaces.v1.json";

    /// Reads cached Cloud Machines, accepting legacy `"space"`, `"personal"`,
    /// `"team"`, and `"machine"` kinds.
    pub fn read(dir: &Path, scope: &str) -> Option<Vec<OrganizationMembership>> {
        let value: Value = serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?;
        if value["scope"].as_str() != Some(scope) {
            return None;
        }
        Some(
            value["spaces"]
                .as_array()?
                .iter()
                .filter_map(|s| {
                    if !matches!(
                        s["kind"].as_str()?,
                        "space" | "personal" | "team" | "machine"
                    ) {
                        return None;
                    }
                    Some(OrganizationMembership {
                        id: s["id"].as_str()?.to_owned(),
                        name: s["name"].as_str()?.to_owned(),
                        is_default: s["isDefault"] == true,
                        role: s["role"].as_str().map(str::to_owned),
                        can_manage_space: s["canManageSpace"] == true,
                        can_create_projects: s["canCreateProjects"].as_bool()?,
                        plan_id: s["planId"].as_str().map(str::to_owned),
                        livery_family: s["liveryFamily"]
                            .as_str()
                            .and_then(crate::cloud_access::livery::LiveryFamily::parse),
                        livery_seed: s["liverySeed"]
                            .as_u64()
                            .and_then(|v| u32::try_from(v).ok())
                            .and_then(|v| crate::cloud_access::livery::normalize_seed(Some(v))),
                    })
                })
                .collect(),
        )
    }

    /// Writes cached Cloud Machine records (retaining `cloud-spaces.v1.json`
    /// wire layout for downgrade compatibility).
    pub fn write(dir: &Path, scope: &str, memberships: &[OrganizationMembership]) {
        let spaces: Vec<Value> = memberships
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "name": s.name,
                    "kind": "space",
                    "canCreateProjects": s.can_create_projects,
                    "isDefault": s.is_default,
                    "role": s.role,
                    "canManageSpace": s.can_manage_space,
                    "planId": s.plan_id,
                    "liveryFamily": s.livery_family.map(|f| f.key()),
                    "liverySeed": s.livery_seed,
                })
            })
            .collect();
        if std::fs::create_dir_all(dir).is_ok()
            && let Ok(bytes) = serde_json::to_vec(&json!({"scope": scope, "spaces": spaces}))
        {
            let _ = std::fs::write(dir.join(FILE), bytes);
        }
    }

    pub fn clear(dir: &Path) {
        let _ = std::fs::remove_file(dir.join(FILE));
    }
}

/// Kept alive only by an uninterrupted, verified writable membership. A
/// cached row can label the UI but cannot create a new scope. This is local
/// cancellation, never a substitute for authorization by Cloud.
#[derive(Clone)]
pub struct CreationScope(Weak<()>);

impl CreationScope {
    pub fn current(&self) -> bool {
        self.0.strong_count() != 0
    }

    pub(crate) fn check(&self) -> services::Result<()> {
        self.current()
            .then_some(())
            .ok_or(services::Error::Invalid("membership"))
    }
}

/// Sans-IO state machine for the signed-in account's Cloud Machines (Spaces).
pub struct OrganizationStore {
    /// `[api, user, generation]` of the session read for.
    authority: Option<String>,
    /// Memberships have been confirmed or explicitly denied in this login.
    /// A cache hit, or an initial transient failure, cannot establish a scope.
    confirmed: bool,
    creation: HashMap<String, Arc<()>>,
    // A selection is a separate lifetime from permission to create projects.
    // Switching away and back cannot re-activate an old confirmation.
    active_scope: Option<ActiveSpace>,
    /// What that authority answered, and whether the last read failed.
    own: Option<(String, Vec<OrganizationMembership>, bool)>,
    /// `[api, user]`'s Cloud Machines as the account last saw them.
    cached: Option<(String, Vec<OrganizationMembership>)>,
    // A navigation preference, never a grant. Bind it to the account, not the
    // session generation, and resolve it only against that account's memberships.
    selection: Option<(String, Option<String>)>,
    epoch: u64,
    /// The authority a read is on its way for.
    reading: Option<String>,
    /// Where the account's last Cloud Machines are kept; none in tests unless given.
    pub cache_dir: Option<PathBuf>,
}

struct ActiveSpace {
    id: String,
    role: Option<String>,
    manage: bool,
    token: Arc<()>,
}

impl OrganizationStore {
    pub fn new(cache_dir: Option<PathBuf>) -> Self {
        Self {
            authority: None,
            confirmed: false,
            creation: HashMap::new(),
            active_scope: None,
            own: None,
            cached: None,
            epoch: 0,
            selection: None,
            reading: None,
            cache_dir,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_seeded(
        authority: Option<String>,
        own: Option<(String, Vec<OrganizationMembership>, bool)>,
        cached: Option<(String, Vec<OrganizationMembership>)>,
        epoch: u64,
        cache_dir: Option<PathBuf>,
    ) -> Self {
        let mut store = Self {
            creation: HashMap::new(),
            active_scope: None,
            confirmed: own.as_ref().is_some_and(|(_, _, failed)| !failed),
            authority,
            own,
            cached,
            epoch,
            selection: None,
            reading: None,
            cache_dir,
        };
        store.reconcile_memberships();
        store
    }

    /// `[api, user]`: the account, across its sessions.
    pub fn scope(binding: &Binding) -> String {
        serde_json::json!([binding.environment.api(), binding.user]).to_string()
    }

    /// `[api, user, instance, epoch]`: one sign-in authority.
    pub fn authority_key(binding: &Binding) -> String {
        serde_json::json!([
            binding.environment.api(),
            binding.user,
            binding.instance,
            binding.epoch
        ])
        .to_string()
    }

    /// Convenience wrapper over [`Self::ensure`] for a `(Broker, Binding)` pair.
    pub fn ensure_for_binding(
        &mut self,
        enabled: bool,
        visible: bool,
        retry: bool,
        signed_out: bool,
        account: Option<(Arc<Broker>, Binding)>,
    ) -> OrganizationsStep {
        let access = account.map(|(broker, binding)| {
            let authority = Self::authority_key(&binding);
            let scope = Self::scope(&binding);
            let client = services::Client::new(Arc::new(services::BrokerTransport {
                broker,
                binding,
                cancel: Cancellation::default(),
            }));
            (authority, scope, client)
        });
        self.ensure(enabled, visible, retry, signed_out, access)
    }

    /// Reads the spaces for the signed-in account once per authority while
    /// `enabled` and `visible`; `retry` reads again.
    pub fn ensure(
        &mut self,
        enabled: bool,
        visible: bool,
        retry: bool,
        signed_out: bool,
        access: Option<(String, String, services::Client)>,
    ) -> OrganizationsStep {
        if !enabled && !signed_out {
            return OrganizationsStep::default();
        }
        let Some((authority, scope, client)) = access.filter(|_| !signed_out) else {
            if signed_out {
                if let Some(dir) = &self.cache_dir {
                    cache::clear(dir);
                }
                self.cached = None;
            }
            self.confirmed = false;
            self.creation.clear();
            self.active_scope = None;
            self.selection = None;
            if self.authority.take().is_some() {
                self.own = None;
                self.reading = None;
                self.epoch += 1;
                return OrganizationsStep {
                    notify: true,
                    job: None,
                };
            }
            return OrganizationsStep::default();
        };
        if self.selection.as_ref().map(|(key, _)| key) != Some(&scope) {
            let preferred = self.preferences().remove(&scope);
            self.selection = Some((scope.clone(), preferred));
        }
        if self.cached.as_ref().map(|(s, _)| s) != Some(&scope) {
            self.cached = self
                .cache_dir
                .as_deref()
                .and_then(|dir| cache::read(dir, &scope))
                .map(|spaces| (scope.clone(), spaces));
        }
        let same = self.authority.as_ref() == Some(&authority);
        if !same {
            self.confirmed = false;
            self.creation.clear();
            self.active_scope = None;
            self.reading = None;
            self.own = None;
        }
        self.authority = Some(authority.clone());
        let answered = self.own.as_ref().is_some_and(|o| o.0 == authority);
        let asking = self.reading.as_ref() == Some(&authority);
        if !visible || (same && !retry && (answered || asking)) {
            return OrganizationsStep {
                notify: !same,
                job: None,
            };
        }
        self.reading = Some(authority.clone());
        self.epoch += 1;
        OrganizationsStep {
            notify: true,
            job: Some(OrganizationsJob {
                epoch: self.epoch,
                authority,
                scope,
                client,
            }),
        }
    }

    /// Return an authoritative limit for project rows. Empty after a refusal,
    /// and absent when there is only a cache or discovery is still pending.
    pub fn project_memberships(&self) -> Option<&[OrganizationMembership]> {
        self.confirmed.then(|| self.organizations())
    }

    pub fn retry_current(&self, revision: u64) -> bool {
        self.epoch == revision && self.reading.is_none() && self.status() == Status::Error
    }

    pub fn apply(&mut self, done: OrganizationsDone) -> Option<OrganizationUpdate> {
        let refresh_projects = self.project_memberships().is_some_and(|prior| {
            done.result.as_ref().is_ok_and(|next| {
                prior.len() != next.len()
                    || prior
                        .iter()
                        .any(|row| !next.iter().any(|entry| entry.id == row.id))
            })
        });
        let retry = done.retryable().then_some(done.epoch);
        self.finish(done).then_some(OrganizationUpdate {
            refresh_projects,
            retry,
        })
    }

    /// Applies the outcome of a [`OrganizationsJob`]. Returns `true` when state
    /// changed and callers should notify listeners.
    pub fn finish(&mut self, done: OrganizationsDone) -> bool {
        if self.epoch != done.epoch
            || self.authority.as_ref() != Some(&done.authority)
            || self.reading.as_ref() != Some(&done.authority)
        {
            return false;
        }
        self.reading = None;
        self.confirmed |= done.result.is_ok() || done.refused();
        match done.result {
            Ok(spaces) => {
                if let Some(dir) = &self.cache_dir {
                    cache::write(dir, &done.scope, &spaces);
                }
                self.cached = Some((done.scope, spaces.clone()));
                self.own = Some((done.authority, spaces, false));
                // Forget a revoked preference only on a successful directory read.
                if let Some((_, Some(id))) = &self.selection
                    && !self.organizations().iter().any(|org| &org.id == id)
                {
                    self.save_selection(None);
                }
            }
            Err(error) if super::directory_refused(error.status_code()) => {
                if let Some(dir) = &self.cache_dir { cache::clear(dir); }
                self.cached = None;
                self.own = Some((done.authority, Vec::new(), true));
            }
            // Keep this account's last answer only on a transient failure.
            Err(_) => {
                let kept = self
                    .own
                    .take()
                    .filter(|o| o.0 == done.authority)
                    .map(|o| o.1)
                    .unwrap_or_default();
                self.own = Some((done.authority, kept, true));
            }
        }
        self.reconcile_memberships();
        true
    }

    fn reconcile_memberships(&mut self) {
        let mut prior = std::mem::take(&mut self.creation);
        if self.verified() {
            let mut seen = std::collections::HashSet::new();
            let mut current = HashMap::new();
            for org in self.organizations() {
                if !seen.insert(&org.id) {
                    current.remove(&org.id);
                } else if org.can_create_projects && !org.id.is_empty() {
                    current.insert(org.id.clone(), prior.remove(&org.id).unwrap_or_default());
                }
            }
            self.creation = current;
        }
        self.reconcile_selection();
    }

    fn reconcile_selection(&mut self) {
        let selected = self.active_organization().filter(|o| {
            self.verified()
                && !o.id.is_empty()
                && self
                    .organizations()
                    .iter()
                    .filter(|other| other.id == o.id)
                    .count()
                    == 1
        });
        if let Some(space) = selected {
            if self.active_scope.as_ref().is_some_and(|active| {
                active.id == space.id
                    && active.role == space.role
                    && active.manage == space.can_manage_space
            }) {
                return;
            }
            self.active_scope = Some(ActiveSpace {
                id: space.id.clone(),
                role: space.role.clone(),
                manage: space.can_manage_space,
                token: Arc::new(()),
            });
        } else {
            self.active_scope = None;
        }
    }

    pub(crate) fn active_scope(&self, id: &str) -> Option<Weak<()>> {
        let active = self.active_scope.as_ref()?;
        (active.id == id).then(|| Arc::downgrade(&active.token))
    }

    pub(crate) fn creation_scope(&self, id: &str) -> Option<CreationScope> {
        self.creation
            .get(id)
            .map(|token| CreationScope(Arc::downgrade(token)))
    }

    pub fn active_for_creation(&self) -> Option<&OrganizationMembership> {
        self.active_organization()
            .filter(|org| self.creation.contains_key(&org.id))
    }

    fn preferences(&self) -> std::collections::BTreeMap<String, String> {
        self.cache_dir
            .as_ref()
            .and_then(|dir| std::fs::read(dir.join("active-organization.v1.json")).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Do not choose a different organization just because the user has
    /// permission to create computers there. Even a read-only org can be active.
    pub fn active_organization(&self) -> Option<&OrganizationMembership> {
        let memberships = self.organizations();
        let preferred = self.selection.as_ref().and_then(|(_, id)| id.as_deref());
        if let Some(id) = preferred
            && let Some(org) = memberships.iter().find(|m| m.id == id)
        {
            return Some(org);
        }
        if let [only] = memberships {
            return Some(only);
        }
        let mut defaults = memberships.iter().filter(|m| m.is_default);
        let org = defaults.next()?;
        defaults.next().is_none().then_some(org)
    }

    /// A menu action can outlive a logout, membership revocation or re-login.
    pub fn select_organization(&mut self, authority: &str, id: &str) -> bool {
        if self.authority() != Some(authority)
            || id.is_empty()
            || self.organizations().iter().filter(|m| m.id == id).count() != 1
        {
            return false;
        }
        if self.selection.is_none() {
            return false;
        }
        self.save_selection(Some(id.to_owned()));
        self.reconcile_selection();
        true
    }

    fn save_selection(&mut self, id: Option<String>) {
        let Some((scope, selected)) = &mut self.selection else {
            return;
        };
        if *selected == id {
            return;
        }
        *selected = id.clone();
        let scope = scope.clone();
        if let Some(dir) = &self.cache_dir {
            let mut choices = self.preferences();
            if let Some(id) = id {
                choices.insert(scope, id);
            } else {
                choices.remove(&scope);
            }
            let tmp = dir.join("active-organization.v1.tmp");
            if std::fs::create_dir_all(dir).is_ok()
                && let Ok(bytes) = serde_json::to_vec(&choices)
                && std::fs::write(&tmp, bytes).is_ok()
            {
                let _ = std::fs::rename(tmp, dir.join("active-organization.v1.json"));
            }
        }
    }

    /// The Cloud Machines (`Personal Machine` first, then Team Machines): this
    /// session's answer, else the account's cached list, else empty.
    pub fn organizations(&self) -> &[OrganizationMembership] {
        let own = self
            .own
            .as_ref()
            .filter(|o| Some(&o.0) == self.authority.as_ref() && (!o.2 || !o.1.is_empty()));
        match (own, &self.cached) {
            (Some(own), _) => &own.1,
            (None, Some((_, cached))) if self.authority.is_some() => cached,
            _ => &[],
        }
    }

    /// A persisted navigation hint is insufficient to authorize a new operation.
    pub(crate) fn verified(&self) -> bool {
        self.own.as_ref().is_some_and(|(authority, _, failed)| {
            !failed && self.authority.as_ref() == Some(authority)
        })
    }

    pub fn status(&self) -> Status {
        if self.authority.is_none() {
            return Status::SignedOut;
        }
        match self
            .own
            .as_ref()
            .filter(|o| Some(&o.0) == self.authority.as_ref())
        {
            Some((_, _, true)) => Status::Error,
            Some(_) => Status::Ready,
            None if self.cached.is_some() => Status::Ready,
            None => Status::Loading,
        }
    }

    /// The session the Cloud Machines were read for (`authority`), which fixes
    /// a publication intent.
    pub fn authority(&self) -> Option<&str> {
        self.authority.as_deref()
    }

    /// Optimistically update one Cloud Machine's livery locally and in disk
    /// cache. Returns `true` if any entry changed.
    pub fn set_organization_livery(
        &mut self,
        org_id: &str,
        family: LiveryFamily,
        seed: u32,
    ) -> bool {
        let safe_seed = seed % livery::LIVERY_SEED_MODULO;
        let mut changed = false;
        if let Some((_, list, _)) = &mut self.own {
            for space in list.iter_mut() {
                if space.id == org_id {
                    space.livery_family = Some(family);
                    space.livery_seed = Some(safe_seed);
                    changed = true;
                }
            }
        }
        if let Some((scope, list)) = &mut self.cached {
            let mut cached_changed = false;
            for space in list.iter_mut() {
                if space.id == org_id {
                    space.livery_family = Some(family);
                    space.livery_seed = Some(safe_seed);
                    cached_changed = true;
                    changed = true;
                }
            }
            if cached_changed && let Some(dir) = &self.cache_dir {
                cache::write(dir, scope, list);
            }
        }
        changed
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/application/account/organizations_store.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_client/application/account/organizations_store.rs"]
mod integration_tests;

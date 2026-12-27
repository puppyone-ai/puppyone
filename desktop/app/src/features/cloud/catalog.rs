//! `useHomepageCloudProjects`: the shared account catalog for the Homepage
//! and Header project menu. Loads automatically when Cloud is enabled and an
//! account is signed in; account/session changes revalidate it; failures
//! keep local rows usable and offer Retry. Activity dates enrich the rows
//! with at most four concurrent single-commit history reads.
//!
//! `homepageCloudCatalogCache` / `homepageCloudActivity`: the list (and the
//! dates) an account last saw stand in until its fresh catalog answers, so a
//! Homepage can appear whole at once. They prove nothing (every Cloud open is
//! still authorized). Never read them on an offline launch. A transient
//! refresh failure keeps the visible rows until a definitive answer arrives.
use po_client::cloud_access::{
    catalog::CloudEntry,
    projects::ProjectAppearance,
};
use crate::ui::components::ComputerShape;
use gpui::*;
use std::collections::HashMap;

/// A Cloud Computer currently being created / provisioned in the background
/// (from clicking "Turn on" until its VM reaches `Live`). Views render this
/// computer in a muted loading ("Creating…" / "新建中") state and block
/// entering it until provisioning finishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatingCloudMachine {
    pub attempt: u64,
    /// Real server `project_id` once `create_project` completes; `None` while
    /// the initial record-creation RPC is still in flight.
    pub project_id: Option<String>,
    pub name: String,
    pub shape: ComputerShape,
    pub color: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Loading,
    Ready(Vec<CloudEntry>),
    Failed,
}
pub struct CloudCatalog {
    pub state: State,
    pub activity: HashMap<String, i64>,
    /// Cloud Computer currently being created & provisioned (shared across
    /// Sidebar Grid/Rail/Tree views, Composer Place menu, and Homepage Grid).
    pub creating: Option<CreatingCloudMachine>,
    creating_org: Option<String>,
    /// This session's own listing and history have arrived, so the order is
    /// the real one (`fresh`).
    pub fresh: bool,
    /// A refresh failed, possibly with a previous, display-only list still visible.
    pub refresh_failed: bool,
    epoch: u64,
    permissions: ProjectPermissions,
    loaded_for: Option<po_client::cloud_access::account::model::Binding>,
    /// Where the account's last list is kept; none in tests unless given.
    pub cache_dir: Option<std::path::PathBuf>,
    /// History reads still on their way for this listing.
    enriching: usize,
}

use po_client::application::computers::cloud::{
    cache,
    management::{Management, ProjectPermissions},
    projects::{ListingFailure, ProjectList, retain_projects, retry_delay},
};

struct Service(Entity<CloudCatalog>);
impl Global for Service {}

pub fn global(cx: &mut App) -> Entity<CloudCatalog> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let catalog = cx.new(|_| CloudCatalog {
        state: State::Idle,
        activity: HashMap::new(),
        creating: None,
        creating_org: None,
        fresh: false,
        refresh_failed: false,
        epoch: 0,
        permissions: ProjectPermissions::default(),
        loaded_for: None,
        cache_dir: (!cfg!(test)).then(|| crate::platform::data_dir().join("cloud")),
        enriching: 0,
    });
    cx.set_global(Service(catalog.clone()));
    catalog
}

/// The space holding `project`, as the account's catalog names it
/// (`ProjectHomeItem.cloudOrganizationId`).
pub fn owner_of(project: &str, cx: &App) -> Option<String> {
    let catalog = cx.try_global::<Service>()?.0.read(cx);
    if !catalog.belongs_to_login(cx) {
        return None;
    }
    match &catalog.state {
        State::Ready(entries) => entries
            .iter()
            .find(|entry| entry.id == project)
            .and_then(|entry| entry.org.clone()),
        _ => None,
    }
}

/// `project`'s name as the account's catalog shows it (`Trash can`).
pub fn name_of(project: &str, cx: &App) -> Option<String> {
    let catalog = cx.try_global::<Service>()?.0.read(cx);
    if !catalog.belongs_to_login(cx) {
        return None;
    }
    match &catalog.state {
        State::Ready(entries) => entries
            .iter()
            .find(|entry| entry.id == project)
            .map(|entry| entry.name.clone()),
        _ => None,
    }
}

/// `main.log`: a Cloud Machine's look reached the cloud after `attempts` tries.
pub fn log_appearance_saved(project_id: &str, attempts: u32) {
    crate::platform::diagnostics::info(
        "[cloud-appearance] saved",
        serde_json::json!({ "project_id": project_id, "attempts": attempts }),
    );
}

/// `main.log`: saving a Cloud Machine's look failed; `retrying` says whether
/// it stays queued.
pub fn log_appearance_save_failed(
    project_id: &str,
    error: &po_client::cloud_access::services::Error,
    attempts: u32,
    retrying: bool,
) {
    crate::platform::diagnostics::warn(
        "[cloud-appearance] save failed",
        serde_json::json!({
            "project_id": project_id,
            "status": error.status_code(),
            "error": format!("{error:?}"),
            "attempts": attempts,
            "retrying": retrying,
        }),
    );
}

fn apply_scope(entries: &mut Vec<CloudEntry>, cx: &App) -> bool {
    super::current_memberships(cx)
        .and_then(|store| store.project_memberships())
        .is_some_and(|orgs| retain_projects(entries, orgs))
}

pub(super) fn memberships_changed(refresh: bool, cx: &mut App) {
    // A denial can precede the first project view. Its persisted list and
    // previews must be retired even when no view has requested them yet.
    let catalog = global(cx);
    catalog.update(cx, |c, cx| {
        let Some(orgs) =
            super::current_memberships(cx).and_then(|store| store.project_memberships())
        else {
            return;
        };
        if orgs.is_empty() {
            c.withdraw_memberships(cx);
            return;
        }
        if !c
            .loaded_for
            .as_ref()
            .is_some_and(|b| super::account::binding_is_current(cx, b))
        {
            return;
        }
        let revoked_creation = c
            .creating_org
            .as_ref()
            .is_some_and(|id| !orgs.iter().any(|org| &org.id == id));
        if let State::Ready(entries) = &mut c.state
            && retain_projects(entries, orgs)
        {
            c.permissions.retain(entries);
            let kept = entries.iter().map(|p| p.id.as_str()).collect();
            c.activity
                .retain(|id, _| entries.iter().any(|p| p.id == *id));
            super::global_home_details(cx).update(cx, |d, cx| d.prune_to_catalog(&kept, cx));
            c.cache_change(cx);
            if let (Some(dir), Some(scope)) = (&c.cache_dir, CloudCatalog::scope(cx)) {
                cache::write_activity(dir, &scope, &c.activity);
            }
            cx.notify();
        }
        if revoked_creation {
            c.creating = None;
            c.creating_org = None;
            cx.notify();
        }
        if refresh {
            c.ensure(true, true, cx);
        }
    });
}

impl CloudCatalog {
    fn forget_cloud(&mut self, cx: &mut Context<Self>) {
        self.permissions.clear();
        self.activity.clear();
        self.creating = None;
        self.creating_org = None;
        if let Some(dir) = &self.cache_dir {
            cache::clear(dir);
            super::home_details_cache::clear_disk_cache(dir);
        }
        super::global_home_details(cx).update(cx, |d, cx| d.ensure_scope(None, true, false, cx));
    }

    fn withdraw_memberships(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.forget_cloud(cx);
        self.enriching = 0;
        self.fresh = false;
        self.state = State::Failed;
        self.refresh_failed = true;
        cx.notify();
    }

    fn belongs_to_login(&self, cx: &App) -> bool {
        self.loaded_for.as_ref().is_none_or(|b| {
            super::account::binding_is_current(cx, b)
                && super::account::capabilities(cx).cloud_computers
        })
    }

    /// A disk row or a login still waiting for memberships cannot start a mutation.
    pub fn management(&self, id: &str, cx: &App) -> Option<Management> {
        if self.loaded_for.is_none() || !self.belongs_to_login(cx) {
            return None;
        }
        self.permissions
            .for_project(id, super::current_memberships(cx)?)
    }

    /// Loaded project entries (`State::Ready`), or an empty slice otherwise.
    pub fn visible_projects(&self, cx: &App) -> Vec<CloudEntry> {
        let Some(memberships) =
            super::current_memberships(cx).filter(|_| self.belongs_to_login(cx))
        else {
            return Vec::new();
        };
        let mut entries = self.permissions.visible(self.projects(), memberships);
        entries.sort_by(|a, b| {
            let at = self.activity.get(&a.id).copied().or(a.updated);
            let bt = self.activity.get(&b.id).copied().or(b.updated);
            bt.cmp(&at).then_with(|| a.name.cmp(&b.name))
        });
        entries
    }

    pub fn visible_creation(&self, cx: &App) -> Option<&CreatingCloudMachine> {
        let org = super::active_organization(cx).map(|m| m.id.as_str());
        self.creating
            .as_ref()
            .filter(|_| self.creating_org.as_deref() == org)
    }

    /// Account-wide source for reconciliation and background connections only.
    pub fn projects(&self) -> &[CloudEntry] {
        match &self.state {
            State::Ready(entries) => entries,
            _ => &[],
        }
    }

    /// Whether `project_id` is currently being created & provisioned (should
    /// render in loading/"Creating…" state and not be entered yet).
    pub fn is_creating(&self, project_id: &str) -> bool {
        self.creating.as_ref().and_then(|c| c.project_id.as_deref()) == Some(project_id)
    }

    /// Marks a new Cloud Computer as creating/provisioning across all views.
    pub fn set_creating(&mut self, machine: CreatingCloudMachine, cx: &mut Context<Self>) {
        if self.creating.as_ref() != Some(&machine) {
            self.creating_org = super::active_organization(cx).map(|org| org.id.clone());
            self.creating = Some(machine);
            cx.notify();
        }
    }

    /// Attaches the real server `project_id` to an in-flight creating machine.
    pub fn set_creating_project_id(
        &mut self,
        attempt: u64,
        project_id: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(creating) = self.creating.as_mut()
            && creating.attempt == attempt
            && creating.project_id.as_deref() != Some(project_id.as_str())
        {
            creating.project_id = Some(project_id);
            cx.notify();
        }
    }

    /// Clears the in-flight creating marker for `attempt` (on `Live`, failure,
    /// or cancellation).
    pub fn clear_creating(&mut self, attempt: u64, cx: &mut Context<Self>) {
        if self.creating.as_ref().is_some_and(|c| c.attempt == attempt) {
            self.creating = None;
            cx.notify();
        }
    }

    /// A new launch's catalog: nothing loaded for any account yet.
    #[cfg(test)]
    pub fn forget(&mut self) {
        self.permissions.clear();
        self.state = State::Idle;
        self.activity.clear();
        self.creating = None;
        self.loaded_for = None;
        self.fresh = false;
        self.refresh_failed = false;
    }
    /// The account scope of the cache (`[api, user]`, across sessions).
    fn scope(cx: &App) -> Option<String> {
        let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
        Some(po_client::application::account::organizations_store::OrganizationStore::scope(&binding))
    }
    /// `applyChange`: the change also reaches the cached list.
    fn cache_change(&self, cx: &App) {
        if self.loaded_for.is_none() || !self.belongs_to_login(cx) {
            return;
        }
        if let (Some(dir), Some(scope), State::Ready(entries)) =
            (&self.cache_dir, Self::scope(cx), &self.state)
        {
            cache::write_catalog(dir, &scope, entries);
        }
    }
    /// Optimistically updates a Cloud Machine's persisted `appearance` inside
    /// the in-memory catalog and on-disk cache without triggering a full reload.
    pub fn apply_appearance(
        &mut self,
        id: &str,
        appearance: ProjectAppearance,
        cx: &mut Context<Self>,
    ) {
        if let State::Ready(entries) = &mut self.state
            && let Some(entry) = entries.iter_mut().find(|e| e.id == id)
            && entry.appearance.as_ref() != Some(&appearance)
        {
            entry.appearance = Some(appearance);
            self.cache_change(cx);
            cx.notify();
        }
    }

    /// `renameProject`'s effect on the list: the entry takes its new name,
    /// then the catalog reloads (dropping a listing still in flight).
    pub fn apply_rename(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        if let State::Ready(entries) = &mut self.state
            && let Some(entry) = entries.iter_mut().find(|e| e.id == id)
        {
            entry.name = name.to_owned();
        }
        self.cache_change(cx);
        self.reload(cx);
    }
    /// `deleteProject`'s effect: the entry leaves, then the catalog reloads.
    pub fn apply_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        if let State::Ready(entries) = &mut self.state {
            entries.retain(|e| e.id != id);
            self.permissions.retain(entries);
        }
        self.activity.remove(id);
        self.cache_change(cx);
        self.reload(cx);
    }
    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.loaded_for.is_some() {
            // `setReload`: the same account lists again, keeping the
            // changed entries on screen meanwhile.
            let shown = self.state.clone();
            self.loaded_for = None;
            self.ensure(true, true, cx);
            if let State::Loading = self.state {
                self.state = shown;
            }
        }
    }
    /// Loads for the current account once; `retry` forces a reload.
    pub fn ensure(&mut self, enabled: bool, retry: bool, cx: &mut Context<Self>) {
        self.load(enabled, retry, 0, cx);
    }

    fn load(&mut self, enabled: bool, retry: bool, attempt: usize, cx: &mut Context<Self>) {
        let deployment = super::account::deployment(cx);
        let enabled = enabled && deployment.capabilities().cloud_computers;
        if enabled && super::account::establishing_login(cx) {
            // Do not mark the pending generation as loaded. Keep the previous
            // snapshot for display only until sign-in completes or is cancelled.
            return;
        }
        let Some((broker, binding)) =
            crate::features::cloud::account::broker_and_binding(cx).filter(|_| enabled)
        else {
            if deployment.cloud_withdrawn()
                || super::account::status(cx)
                    == Some(po_client::cloud_access::account::Status::SignedOut)
            {
                self.forget_cloud(cx);
            }
            if self.state != State::Idle || self.creating.is_some() || self.loaded_for.is_some() {
                self.epoch += 1;
                self.permissions.clear();
                self.state = State::Idle;
                self.activity.clear();
                self.creating = None;
                self.loaded_for = None;
                self.fresh = false;
                self.refresh_failed = false;
                cx.notify();
            }
            return;
        };
        if super::current_memberships(cx)
            .and_then(|m| m.project_memberships())
            .is_some_and(<[_]>::is_empty)
        {
            // Record demand without making a request. A later positive
            // membership result will revalidate this login automatically.
            if self.loaded_for.as_ref() != Some(&binding) {
                self.loaded_for = Some(binding);
                self.withdraw_memberships(cx);
            }
            return;
        }
        if !retry && self.loaded_for.as_ref() == Some(&binding) {
            return;
        }
        if self.loaded_for.as_ref() != Some(&binding) {
            self.permissions.clear();
        }
        let own = self.loaded_for.as_ref().is_some_and(|last| {
            last.environment == binding.environment && last.user == binding.user
        });
        if !own && self.loaded_for.is_some() {
            self.activity.clear();
            self.creating = None;
        }
        self.loaded_for = Some(binding.clone());
        self.epoch += 1;
        let epoch = self.epoch;
        self.fresh = false;
        self.refresh_failed = false;
        // `beginLoading`: revalidating never empties the list, and an
        // account's cached list stands in for its first answer (never
        // offline, where the listing cannot answer).
        let offline = crate::features::cloud::account::status(cx)
            == Some(po_client::cloud_access::account::Status::Offline);
        let scope = Self::scope(cx);
        let cached = (!own && !offline)
            .then(|| self.cache_dir.as_deref().zip(scope.as_deref()))
            .flatten()
            .and_then(|(dir, scope)| {
                Some((
                    cache::catalog(dir, scope)?,
                    cache::activity(dir, scope).unwrap_or_default(),
                ))
            });
        if !(own && matches!(self.state, State::Ready(_))) {
            match cached {
                Some((mut entries, mut activity)) => {
                    if apply_scope(&mut entries, cx) {
                        activity.retain(|id, _| entries.iter().any(|p| p.id == *id));
                        if let (Some(dir), Some(scope)) = (&self.cache_dir, &scope) {
                            cache::write_catalog(dir, scope, &entries);
                            cache::write_activity(dir, scope, &activity);
                        }
                    }
                    self.state = State::Ready(entries);
                    self.activity = activity;
                }
                None => self.state = State::Loading,
            }
        }
        cx.notify();
        let listing = ProjectList::new(broker, binding.clone());
        let task = cx.background_executor().spawn(async move {
            let result = listing.read_for_management();
            (listing, result)
        });
        cx.spawn(async move |this, cx| {
            let (listing, result) = task.await;
            let _ = this.update(cx, |c, cx| {
                if c.epoch != epoch
                    || !super::account::capabilities(cx).cloud_computers
                    || !crate::features::cloud::account::binding_is_current(cx, &binding)
                {
                    return;
                }
                match result {
                    Ok(response) => {
                        let mut projects = c.permissions.apply(response);
                        if apply_scope(&mut projects, cx) {
                            c.permissions.retain(&projects);
                        }
                        if let (Some(dir), Some(scope)) = (&c.cache_dir, Self::scope(cx)) {
                            cache::write_catalog(dir, &scope, &projects);
                        }
                        // A project the fresh list no longer has loses its
                        // cached date with it.
                        c.activity
                            .retain(|id, _| projects.iter().any(|p| &p.id == id));
                        c.enrich(&projects, listing, binding, epoch, cx);
                        c.state = State::Ready(projects);
                    }
                    Err(error) => {
                        c.permissions.clear();
                        let transient = error == ListingFailure::Unavailable;
                        if error == ListingFailure::Denied {
                            c.forget_cloud(cx);
                        }
                        c.refresh_failed = true;
                        if !transient || c.projects().is_empty() {
                            c.state = State::Failed;
                            c.fresh = true;
                        }
                        crate::platform::diagnostics::warn(
                            "[cloud-catalog] list failed",
                            serde_json::json!({
                                "error": format!("{error:?}"),
                                "attempt": attempt + 1,
                                "retained": c.projects().len(),
                            }),
                        );
                        if transient {
                            c.retry_later(attempt, binding, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// Retry the read only. A manual refresh, sign-out, account change or
    /// disabled Cloud invalidates any pending timer, including a late wakeup.
    fn retry_later(
        &self,
        attempt: usize,
        binding: po_client::cloud_access::account::model::Binding,
        cx: &mut Context<Self>,
    ) {
        let epoch = self.epoch;
        let timer = cx.background_executor().timer(retry_delay(attempt));
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |c, cx| {
                if c.epoch == epoch
                    && c.refresh_failed
                    && crate::features::cloud::account::binding_is_current(cx, &binding)
                {
                    c.load(true, true, attempt.saturating_add(1), cx);
                }
            });
        })
        .detach();
    }

    /// `loadCloudProjectActivity`: newest commit time, bounded concurrency;
    /// failures keep the Project metadata time.
    fn enrich(
        &mut self,
        projects: &[CloudEntry],
        listing: ProjectList,
        binding: po_client::cloud_access::account::model::Binding,
        epoch: u64,
        cx: &mut Context<Self>,
    ) {
        let jobs = listing.activity(projects);
        self.enriching = jobs.len();
        if jobs.is_empty() {
            self.fresh = true;
        }
        for job in jobs {
            let expected = binding.clone();
            let task = cx.background_executor().spawn(async move { job.run() });
            cx.spawn(async move |this, cx| {
                let found = task.await;
                let _ = this.update(cx, |c, cx| {
                    if c.epoch == epoch
                        && super::account::capabilities(cx).cloud_computers
                        && crate::features::cloud::account::binding_is_current(cx, &expected)
                    {
                        // A failed history read keeps the project's last
                        // known date, so it does not move.
                        if let State::Ready(entries) = &c.state {
                            c.activity.extend(
                                found
                                    .into_iter()
                                    .filter(|(id, _)| entries.iter().any(|p| &p.id == id)),
                            );
                        }
                        c.enriching = c.enriching.saturating_sub(1);
                        if c.enriching == 0 {
                            c.fresh = true;
                            if let (Some(dir), Some(scope)) = (&c.cache_dir, Self::scope(cx)) {
                                cache::write_activity(dir, &scope, &c.activity);
                            }
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_app/cloud/catalog.rs"]
mod integration_tests;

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
    account::model::ApiRequest,
    catalog::{ACTIVITY_CONCURRENCY, CloudEntry},
    projects::ProjectAppearance,
};
use crate::ui::components::ComputerShape;
use gpui::*;
use reqwest::Method;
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
    loaded_for: Option<po_client::cloud_access::account::model::Binding>,
    /// Where the account's last list is kept; none in tests unless given.
    pub cache_dir: Option<std::path::PathBuf>,
    /// History reads still on their way for this listing.
    enriching: usize,
}

/// `puppyone.desktop.cloud-project-catalog.v1` and
/// `…cloud-project-activity.v1`, keyed by `[api, user]`.
mod cache {
    use super::CloudEntry;
    use serde_json::{Value, json};
    use std::{collections::HashMap, path::Path};

    const CATALOG: &str = "cloud-project-catalog.v1.json";
    const ACTIVITY: &str = "cloud-project-activity.v1.json";

    fn read(dir: &Path, name: &str, scope: &str) -> Option<Value> {
        let bytes = std::fs::read(dir.join(name)).ok()?;
        let value: Value = serde_json::from_slice(&bytes).ok()?;
        (value["scope"].as_str() == Some(scope)).then_some(value)
    }
    fn write(dir: &Path, name: &str, value: &Value) {
        // Without the cache the next launch waits for the catalog.
        if std::fs::create_dir_all(dir).is_ok()
            && let Ok(bytes) = serde_json::to_vec(value)
        {
            let _ = std::fs::write(dir.join(name), bytes);
        }
    }
    pub fn catalog(dir: &Path, scope: &str) -> Option<Vec<CloudEntry>> {
        let value = read(dir, CATALOG, scope)?;
        Some(
            value["projects"]
                .as_array()?
                .iter()
                .filter_map(|p| {
                    Some(CloudEntry {
                        id: p["id"].as_str()?.to_owned(),
                        name: p["name"].as_str()?.to_owned(),
                        org: p["org_id"].as_str().map(str::to_owned),
                        updated: p["updated"].as_i64(),
                        can_rename: p["can_rename"].as_bool().unwrap_or(false),
                        can_delete: p["can_delete"].as_bool().unwrap_or(false),
                        can_manage_members: p["can_manage_members"].as_bool().unwrap_or(false),
                        appearance: p
                            .get("appearance")
                            .filter(|v| v.is_object())
                            .and_then(|v| serde_json::from_value(v.clone()).ok()),
                    })
                })
                .collect(),
        )
    }
    pub fn activity(dir: &Path, scope: &str) -> Option<HashMap<String, i64>> {
        let value = read(dir, ACTIVITY, scope)?;
        Some(
            value["activity"]
                .as_object()?
                .iter()
                .filter_map(|(id, at)| Some((id.clone(), at.as_i64()?)))
                .collect(),
        )
    }
    pub fn write_catalog(dir: &Path, scope: &str, entries: &[CloudEntry]) {
        let projects: Vec<Value> = entries
            .iter()
            .map(|e| {
                json!({"id": e.id, "name": e.name, "org_id": e.org, "updated": e.updated,
                    "can_rename": e.can_rename, "can_delete": e.can_delete,
                    "can_manage_members": e.can_manage_members,
                    "appearance": e.appearance})
            })
            .collect();
        write(dir, CATALOG, &json!({"scope": scope, "projects": projects}));
    }
    pub fn write_activity(dir: &Path, scope: &str, activity: &HashMap<String, i64>) {
        write(
            dir,
            ACTIVITY,
            &json!({"scope": scope, "activity": activity}),
        );
    }
    pub fn clear(dir: &Path) {
        for name in [CATALOG, ACTIVITY] {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
}
pub(crate) fn projects_in(entries: &[CloudEntry], org: &str) -> Vec<CloudEntry> {
    entries
        .iter()
        .filter(|e| !org.is_empty() && e.org.as_deref() == Some(org))
        .cloned()
        .collect()
}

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
    match &catalog.state {
        State::Ready(entries) => entries
            .iter()
            .find(|entry| entry.id == project)
            .map(|entry| entry.name.clone()),
        _ => None,
    }
}

// The listing's request and parsing live in core, shared with the phone app.
pub use po_client::cloud_access::catalog::parse_projects;
use po_client::cloud_access::catalog::{parse_time, projects_request};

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

impl CloudCatalog {
    /// Loaded project entries (`State::Ready`), or an empty slice otherwise.
    pub fn visible_projects(&self, cx: &App) -> Vec<CloudEntry> {
        let Some(org) = super::active_organization(cx) else {
            return Vec::new();
        };
        if self
            .loaded_for
            .as_ref()
            .is_some_and(|b| !super::account::binding_is_current(cx, b))
        {
            return Vec::new();
        }
        let mut entries = projects_in(self.projects(), &org.id);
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
        Some(serde_json::json!([binding.environment.api(), binding.user]).to_string())
    }
    /// `applyChange`: the change also reaches the cached list.
    fn cache_change(&self, cx: &App) {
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
        if enabled && crate::features::cloud::account::signing_in(cx) {
            // Do not mark the pending generation as loaded. Keep the previous
            // snapshot for display only until sign-in completes or is cancelled.
            return;
        }
        let Some((broker, binding)) =
            crate::features::cloud::account::broker_and_binding(cx).filter(|_| enabled)
        else {
            // Signed out (not merely restoring): the names leave with it.
            if enabled
                && crate::features::cloud::account::status(cx)
                    == Some(po_client::cloud_access::account::Status::SignedOut)
                && let Some(dir) = &self.cache_dir
            {
                cache::clear(dir);
                super::home_details_cache::clear_disk_cache(dir);
            }
            if self.state != State::Idle || self.creating.is_some() {
                self.epoch += 1;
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
        if !retry && self.loaded_for.as_ref() == Some(&binding) {
            return;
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
                Some((entries, activity)) => {
                    self.state = State::Ready(entries);
                    self.activity = activity;
                }
                None => self.state = State::Loading,
            }
        }
        cx.notify();
        let request = projects_request();
        let (b, bind) = (broker.clone(), binding.clone());
        let task = cx.background_executor().spawn(async move {
            let value = b.request(&bind, &request)?;
            // A missing list is a broken response, not an authoritative empty list.
            if !value["data"].is_array() {
                return Err(po_client::cloud_access::account::Error::InvalidResponse);
            }
            Ok(parse_projects(&value))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |c, cx| {
                if c.epoch != epoch
                    || !crate::features::cloud::account::binding_is_current(cx, &binding)
                {
                    return;
                }
                match result {
                    Ok(projects) => {
                        if let (Some(dir), Some(scope)) = (&c.cache_dir, Self::scope(cx)) {
                            cache::write_catalog(dir, &scope, &projects);
                        }
                        // A project the fresh list no longer has loses its
                        // cached date with it.
                        c.activity
                            .retain(|id, _| projects.iter().any(|p| &p.id == id));
                        c.enrich(&projects, broker, binding, epoch, cx);
                        c.state = State::Ready(projects);
                    }
                    Err(error) => {
                        let transient = retryable_listing(error);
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
        let Some(&seconds) = [3, 10, 30, 60].get(attempt) else {
            return;
        };
        let epoch = self.epoch;
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_secs(seconds));
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |c, cx| {
                if c.epoch == epoch
                    && c.refresh_failed
                    && crate::features::cloud::account::binding_is_current(cx, &binding)
                {
                    c.load(true, true, attempt + 1, cx);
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
        broker: std::sync::Arc<po_client::cloud_access::account::Broker>,
        binding: po_client::cloud_access::account::model::Binding,
        epoch: u64,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<String> = projects.iter().map(|p| p.id.clone()).collect();
        let chunks: Vec<Vec<String>> = ids
            .chunks(ids.len().div_ceil(ACTIVITY_CONCURRENCY).max(1))
            .map(<[String]>::to_vec)
            .collect();
        self.enriching = chunks.len();
        if chunks.is_empty() {
            self.fresh = true;
        }
        for chunk in chunks {
            let (broker, binding) = (broker.clone(), binding.clone());
            let expected = binding.clone();
            let task = cx.background_executor().spawn(async move {
                chunk
                    .into_iter()
                    .filter_map(|id| {
                        let request = ApiRequest {
                            idempotency_key: None,
                            method: Method::GET,
                            path: format!("/content/{id}/commits"),
                            query: vec![
                                ("limit".into(), "1".into()),
                                ("order".into(), "topo".into()),
                            ],
                            body: None,
                        };
                        let value = broker.request(&binding, &request).ok()?;
                        let commits = value["data"]["commits"]
                            .as_array()
                            .or(value["data"].as_array())?;
                        let time = commits
                            .iter()
                            .filter_map(|c| parse_time(&c["created_at"]))
                            .max()?;
                        Some((id, time))
                    })
                    .collect::<Vec<_>>()
            });
            cx.spawn(async move |this, cx| {
                let found = task.await;
                let _ = this.update(cx, |c, cx| {
                    if c.epoch == epoch
                        && crate::features::cloud::account::binding_is_current(cx, &expected)
                    {
                        // A failed history read keeps the project's last
                        // known date, so it does not move.
                        c.activity.extend(found);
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

fn retryable_listing(error: po_client::cloud_access::account::Error) -> bool {
    use po_client::cloud_access::account::Error;
    match error {
        Error::Timeout | Error::Unavailable | Error::InvalidResponse => true,
        Error::Http(408 | 429 | 500..=599) | Error::Service(408 | 429 | 500..=599, _) => true,
        Error::Response(408 | 429 | 500..=599, _, detail) => detail.retryable != Some(false),
        _ => false,
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_app/cloud/catalog.rs"]
mod integration_tests;

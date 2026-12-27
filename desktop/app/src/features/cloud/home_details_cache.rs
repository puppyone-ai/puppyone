//! GPUI shell for Projects Home SWR cache (`HomeDetailsCache`), delegating all
//! freshness policy, disk persistence, and state transitions to
//! `po_client::application::account::home_details_store::HomeDetailsCore`.
use gpui::*;
#[allow(unused_imports)]
pub use po_client::application::account::home_details_store::{
    AGENTS_FOCUS_STALE_MS, AGENTS_STALE_MS, CachedCloudProjectDetails, CachedFilePreview,
    CachedProjectAgent, DETAILS_CONCURRENCY, ERROR_BACKOFF_MS, HomeDetailsCore,
    PREVIEW_FOCUS_STALE_MS, PREVIEW_STALE_MS, ProjectFetchPlan, clear_disk_cache, fetch_plan,
    now_millis,
};
use std::{
    collections::{HashMap, HashSet},
    ops::{Deref, DerefMut},
    path::PathBuf,
};

/// Shared app-wide SWR cache for Homepage Cloud previews, Cloud Agents, and
/// local folder previews.
pub struct HomeDetailsCache {
    core: HomeDetailsCore,
}

impl Deref for HomeDetailsCache {
    type Target = HomeDetailsCore;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl DerefMut for HomeDetailsCache {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

struct Service(Entity<HomeDetailsCache>);
impl Global for Service {}

pub fn global_home_details(cx: &mut App) -> Entity<HomeDetailsCache> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let cache = cx.new(|_| HomeDetailsCache::new_default());
    cx.set_global(Service(cache.clone()));
    cache
}

pub fn read_home_details(cx: &App) -> Option<&HomeDetailsCache> {
    cx.try_global::<Service>().map(|s| s.0.read(cx))
}

impl HomeDetailsCache {
    pub fn new_default() -> Self {
        let data = (!cfg!(test)).then(crate::platform::data_dir);
        Self {
            core: HomeDetailsCore::new(data.as_ref().map(|d| d.join("cloud")), data),
        }
    }

    pub fn scope_key(api: &str, user: &str) -> String {
        HomeDetailsCore::scope_key(api, user)
    }

    pub fn current_scope(cx: &App) -> Option<String> {
        let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
        Some(Self::scope_key(binding.environment.api(), &binding.user))
    }

    pub fn record_local_previews(
        &mut self,
        previews: HashMap<PathBuf, Vec<CachedFilePreview>>,
        cx: &mut Context<Self>,
    ) {
        if self.core.record_local_previews(previews) {
            cx.notify();
        }
    }

    pub fn ensure_scope(
        &mut self,
        scope: Option<&str>,
        signed_out: bool,
        offline: bool,
        cx: &mut Context<Self>,
    ) {
        if self.core.ensure_scope(scope, signed_out, offline) {
            cx.notify();
        }
    }

    pub fn prune_to_catalog(&mut self, known_ids: &HashSet<&str>, cx: &mut Context<Self>) {
        if self.core.prune_to_catalog(known_ids) {
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish_fetch(
        &mut self,
        epoch: u64,
        project_id: &str,
        plan: ProjectFetchPlan,
        previews: Option<(Vec<CachedFilePreview>, Option<i64>)>,
        agents: Option<Vec<CachedProjectAgent>>,
        now_ms: i64,
        cx: &mut Context<Self>,
    ) {
        if self
            .core
            .finish_fetch(epoch, project_id, plan, previews, agents, now_ms)
        {
            cx.notify();
        }
    }

    pub fn record_cloud_previews(
        &mut self,
        scope: &str,
        project_id: &str,
        previews: Vec<CachedFilePreview>,
        modified: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        if self
            .core
            .record_cloud_previews(scope, project_id, previews, modified, now_millis())
        {
            cx.notify();
        }
    }

    pub fn record_cloud_agents(
        &mut self,
        scope: &str,
        project_id: &str,
        agents: Vec<CachedProjectAgent>,
        cx: &mut Context<Self>,
    ) {
        if self
            .core
            .record_cloud_agents(scope, project_id, agents, now_millis())
        {
            cx.notify();
        }
    }
}

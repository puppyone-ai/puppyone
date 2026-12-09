//! GPUI shell for Projects Home SWR cache (`HomeDetailsCache`), delegating all
//! freshness policy, disk persistence, and state transitions to
//! `po_session::features::cloud::home_details_store::HomeDetailsCore`.
use gpui::*;
#[allow(unused_imports)]
pub use po_session::features::cloud::home_details_store::{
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

#[cfg(test)]
mod integration_tests {
    use super::*;
    use core::prelude::v1::test;
    use po_session::features::cloud::home_details_store::disk;

    #[test]
    fn fetch_plan_skips_unchanged_previews_and_respects_focus_cooldown() {
        let base = 1_700_000_000_000i64;
        let cached = CachedCloudProjectDetails {
            previews: vec![CachedFilePreview {
                name: "README.md".into(),
                kind: "md".into(),
            }],
            previews_modified: Some(12345),
            previews_fetched_ms: base,
            agents: vec![],
            agents_fetched_ms: base,
            ..Default::default()
        };

        let p = fetch_plan(Some(&cached), Some(12345), base + 10_000, false);
        assert!(!p.fetch_previews && !p.fetch_agents);
        let p_focus = fetch_plan(Some(&cached), Some(12345), base + 10_000, true);
        assert!(!p_focus.fetch_previews && !p_focus.fetch_agents);

        let p_focus_agents = fetch_plan(Some(&cached), Some(12345), base + 35_000, true);
        assert!(!p_focus_agents.fetch_previews && p_focus_agents.fetch_agents);

        let p_changed = fetch_plan(Some(&cached), Some(99999), base + 10_000, false);
        assert!(p_changed.fetch_previews && !p_changed.fetch_agents);

        let p_expired = fetch_plan(Some(&cached), Some(12345), base + 11 * 60 * 1000, false);
        assert!(p_expired.fetch_previews && p_expired.fetch_agents);

        let errored = CachedCloudProjectDetails {
            agents_error_ms: base,
            previews_error_ms: base,
            ..Default::default()
        };
        let p_backed_off = fetch_plan(Some(&errored), Some(12345), base + 10_000, true);
        assert!(!p_backed_off.fetch_previews && !p_backed_off.fetch_agents);
        let p_retry = fetch_plan(
            Some(&errored),
            Some(12345),
            base + ERROR_BACKOFF_MS + 1,
            true,
        );
        assert!(p_retry.fetch_previews && p_retry.fetch_agents);
    }

    #[test]
    fn disk_roundtrip_is_account_scoped_and_clears_stale_active_flag() {
        let dir = tempfile::tempdir().unwrap();
        let mut projects = HashMap::new();
        projects.insert(
            "p-1".into(),
            CachedCloudProjectDetails {
                previews: vec![CachedFilePreview {
                    name: "index.html".into(),
                    kind: "html".into(),
                }],
                previews_modified: Some(500),
                previews_fetched_ms: 1000,
                agents: vec![CachedProjectAgent {
                    id: "a-1".into(),
                    name: "Grok Bot".into(),
                    avatar: None,
                    active: true,
                    last_active_at: Some("2026-11-26T10:00:00Z".into()),
                }],
                agents_fetched_ms: 1000,
                ..Default::default()
            },
        );
        disk::write_cloud(dir.path(), "https://api.a:user-1", &projects);

        assert!(disk::read_cloud(dir.path(), "https://api.a:user-2").is_none());

        let restored = disk::read_cloud(dir.path(), "https://api.a:user-1").unwrap();
        let p1 = &restored["p-1"];
        assert_eq!(p1.previews.len(), 1);
        assert_eq!(p1.agents.len(), 1);
        assert_eq!(p1.agents[0].name, "Grok Bot");
        assert!(
            !p1.agents[0].active,
            "cold disk read must never fake a stale live active dot"
        );

        clear_disk_cache(dir.path());
        assert!(disk::read_cloud(dir.path(), "https://api.a:user-1").is_none());
    }
}

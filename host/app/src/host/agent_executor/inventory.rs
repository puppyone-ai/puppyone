//! Explicit capability discovery. The submit and replay paths do not call this code.
use super::*;

impl AgentHostRuntimeDriver {
    /// One runtime's provider and readiness. Only that runtime is inspected,
    /// outside the machine-wide inventory and its lock, so asking about one
    /// Agent never waits for every other Agent on the computer; `refresh`
    /// rereads it past the Core's caches (and drops the inventory's). Only
    /// the readiness's status, code, message and version travel: never the
    /// account or the provider's diagnostics.
    pub(super) fn runtime_inventory(
        &self,
        runtime_id: &str,
        refresh: bool,
    ) -> Result<(Vec<ProviderCapability>, Option<RuntimeReadiness>), SessionPortError> {
        let response = self.request(AgentRequest::DiscoverRuntimes(RuntimeQuery {
            runtime_id: Some(runtime_id.to_owned()),
            refresh: refresh.then_some(true),
            ..RuntimeQuery::default()
        }))?;
        let AgentResponse::Inspection(inspection) = response else {
            return Err(SessionPortError::unavailable(
                "The runtime inspection did not come back.",
            ));
        };
        let inspected = inspection
            .selected_runtime_id
            .as_deref()
            .or_else(|| inspection.runtime.as_ref().map(|rt| rt.id.as_str()));
        if inspected.is_some_and(|inspected| inspected != runtime_id) {
            return Err(SessionPortError::unavailable(
                "The Host inspected another runtime.",
            ));
        }
        if refresh {
            *self.cached_providers.lock().unwrap() = None;
        }
        let readiness = inspection.readiness.as_ref().map(|r| RuntimeReadiness {
            runtime_id: Some(runtime_id.to_owned()),
            provider: runtime_id.to_owned(),
            status: r.status.clone(),
            code: r.code.clone(),
            message: r.message.clone(),
            version: r.version.clone(),
            minimum_version: r.minimum_version.clone(),
            selectable: r.selectable,
            ..RuntimeReadiness::default()
        });
        let providers = if runnable(&inspection) {
            providers_from_inspection(&inspection, |_| None)
                .into_iter()
                .filter(|provider| provider.id == runtime_id)
                .collect()
        } else {
            Vec::new()
        };
        Ok((providers, readiness))
    }

    pub(super) fn inventory(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
        const PROVIDER_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30);
        let _guard = self.discover_lock.lock().unwrap();
        if let Some((captured_at, cached)) = self.cached_providers.lock().unwrap().as_ref()
            && captured_at.elapsed() < PROVIDER_CACHE_TTL
        {
            return Ok(cached.clone());
        }
        let resp = self.request(AgentRequest::DiscoverRuntimes(RuntimeQuery::default()))?;
        let AgentResponse::Inspection(inspection) = resp else {
            return Ok(Vec::new());
        };
        let selected = inspection
            .selected_runtime_id
            .clone()
            .or_else(|| inspection.runtime.as_ref().map(|rt| rt.id.clone()));
        let other_ids: Vec<String> = inspection
            .runtimes
            .as_ref()
            .map(|catalog| {
                catalog
                    .iter()
                    .filter(|entry| entry.readiness.selectable.unwrap_or(true))
                    .map(|entry| entry.descriptor.id.clone())
                    .filter(|id| selected.as_deref() != Some(id.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        let mut own_inspections: HashMap<String, RuntimeInspection> = HashMap::new();
        if !other_ids.is_empty()
            && let Ok(handle) = self.handle()
        {
            let window_id = self.window_id;
            let fetched = runtime().block_on(async move {
                let mut tasks = Vec::with_capacity(other_ids.len());
                for id in other_ids {
                    let handle = handle.clone();
                    tasks.push(tokio::spawn(async move {
                        let res = handle
                            .request(
                                window_id,
                                AgentRequest::DiscoverRuntimes(RuntimeQuery {
                                    runtime_id: Some(id.clone()),
                                    ..RuntimeQuery::default()
                                }),
                            )
                            .await;
                        (id, res)
                    }));
                }
                let mut map = HashMap::with_capacity(tasks.len());
                for task in tasks {
                    if let Ok((id, Ok(AgentResponse::Inspection(own)))) = task.await {
                        map.insert(id, *own);
                    }
                }
                map
            });
            own_inspections = fetched;
        }
        let providers = providers_from_inspection(&inspection, |id| own_inspections.remove(id));
        *self.cached_providers.lock().unwrap() =
            Some((std::time::Instant::now(), providers.clone()));
        Ok(providers)
    }
}

/// Every runtime the Host can run, each with its own models and modes: the
/// selected one's from `inspection`, any other's from `inspect` (its own
/// inspection). One whose own inspection says it cannot run here (not
/// signed in on this computer, or not runnable) is left out.
pub fn providers_from_inspection(
    inspection: &RuntimeInspection,
    mut inspect: impl FnMut(&str) -> Option<RuntimeInspection>,
) -> Vec<ProviderCapability> {
    let lists = |inspection: &RuntimeInspection| {
        let model_infos: Vec<ProviderModelInfo> = inspection
            .models
            .iter()
            .map(ProviderModelInfo::from_runtime_model)
            .collect();
        let modes: Vec<String> = inspection
            .modes
            .as_ref()
            .map(|list| list.iter().map(|m| m.id.clone()).collect())
            .unwrap_or_default();
        (model_infos, modes)
    };
    let selected = inspection
        .selected_runtime_id
        .clone()
        .or_else(|| inspection.runtime.as_ref().map(|rt| rt.id.clone()));
    if let Some(catalog) = &inspection.runtimes {
        return catalog
            .iter()
            .filter(|entry| entry.readiness.selectable.unwrap_or(true))
            .filter_map(|entry| {
                let id = entry.descriptor.id.clone();
                let (model_infos, modes) = if selected.as_deref() == Some(id.as_str()) {
                    lists(inspection)
                } else {
                    match inspect(&id) {
                        Some(own) if !runnable(&own) => return None,
                        Some(own) => lists(&own),
                        None => (Vec::new(), Vec::new()),
                    }
                };
                Some(ProviderCapability::from_catalog_with_models(
                    id,
                    entry.descriptor.display_name.clone(),
                    entry.descriptor.icon_key.clone(),
                    model_infos,
                    modes,
                ))
            })
            .collect();
    }
    let (model_infos, modes) = lists(inspection);
    inspection
        .runtime
        .as_ref()
        .map(|rt| {
            vec![ProviderCapability::from_catalog_with_models(
                rt.id.clone(),
                rt.display_name.clone(),
                rt.icon_key.clone(),
                model_infos,
                modes,
            )]
        })
        .unwrap_or_default()
}

/// A runtime's own inspection lets it run here: not refused for its
/// sign-in, nor otherwise unselectable.
fn runnable(inspection: &RuntimeInspection) -> bool {
    inspection.readiness.as_ref().is_none_or(|readiness| {
        readiness.selectable != Some(false)
            && !matches!(
                readiness.code.as_str(),
                "AUTHENTICATION_REQUIRED" | "AUTHENTICATION_EXPIRED"
            )
    })
}

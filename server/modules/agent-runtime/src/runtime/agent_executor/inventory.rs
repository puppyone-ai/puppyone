//! Explicit capability discovery. The submit and replay paths do not call this code.
use super::*;

/// Both principals share invalidations, never cached evidence or sessions.
#[derive(Clone)]
pub(crate) struct CatalogRevision(tokio::sync::watch::Sender<u64>);

impl Default for CatalogRevision {
    fn default() -> Self {
        Self(tokio::sync::watch::channel(0).0)
    }
}

impl CatalogRevision {
    pub(super) fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.0.subscribe()
    }

    pub(crate) fn invalidate(&self) {
        self.0.send_modify(|n| *n = n.wrapping_add(1));
    }
}

struct Cached {
    revision: u64,
    captured: std::time::Instant,
    catalog: AgentCatalog,
}

#[derive(Default)]
pub(super) struct CatalogCache {
    summary: Mutex<Option<Cached>>,
    detailed: Mutex<Option<Cached>>,
}

impl CatalogCache {
    fn read(
        &self,
        revision: &CatalogRevision,
        mode: AgentCatalogMode,
        refresh: bool,
        load: impl FnOnce() -> Result<AgentCatalog, SessionPortError>,
    ) -> Result<AgentCatalog, SessionPortError> {
        // Only like queries join a flight. A summary or a scoped model
        // check must never wait for all the other adapters to finish.
        let mut slot = match mode {
            AgentCatalogMode::Summary => self.summary.lock().unwrap(),
            AgentCatalogMode::Detailed => self.detailed.lock().unwrap(),
        };
        let before = *revision.0.borrow();
        if !refresh
            && let Some(cached) = slot.as_ref()
            && cached.revision == before
            && cached.captured.elapsed() < std::time::Duration::from_secs(30)
        {
            return Ok(cached.catalog.clone());
        }
        let result = load();
        if refresh {
            revision.invalidate();
        }
        let catalog = result?;
        let after = *revision.0.borrow();
        if after == before.wrapping_add(u64::from(refresh)) {
            *slot = Some(Cached {
                revision: after,
                captured: std::time::Instant::now(),
                catalog: catalog.clone(),
            });
        }
        Ok(catalog)
    }
}

impl AgentEngineDriver {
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
        if !matches_runtime(&inspection, runtime_id) {
            return Err(SessionPortError::unavailable(
                "The Server inspected another runtime.",
            ));
        }
        if refresh {
            self.catalog_revision.invalidate();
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
        let mut providers = if runnable(&inspection) {
            providers_from_inspection(&inspection, |_| None)
                .into_iter()
                .filter(|provider| provider.id == runtime_id)
                .collect()
        } else {
            Vec::new()
        };
        self.scope_permissions(&mut providers);
        Ok((providers, readiness))
    }

    fn scope_permissions(&self, providers: &mut [ProviderCapability]) {
        if self.managed_guest_roots {
            for provider in providers {
                provider.modes.retain(|id| {
                    !crate::agent::contract::session_port::permission::is_permission(id)
                });
            }
        }
    }

    pub(super) fn inventory(
        &self,
        mode: AgentCatalogMode,
        refresh: bool,
    ) -> Result<AgentCatalog, SessionPortError> {
        let mut catalog = self
            .catalog_cache
            .read(&self.catalog_revision, mode, refresh, || {
                self.load_catalog(mode, refresh)
            })?;
        self.scope_permissions(&mut catalog.providers);
        Ok(catalog)
    }

    fn load_catalog(
        &self,
        mode: AgentCatalogMode,
        refresh: bool,
    ) -> Result<AgentCatalog, SessionPortError> {
        // A summary must not run version, authentication or protocol probes,
        // even on a cold start or when the user rescans installed Agents.
        let resp = self.request(AgentRequest::DiscoverRuntimes(RuntimeQuery {
            refresh: refresh.then_some(true),
            probe_all: (mode == AgentCatalogMode::Detailed).then_some(true),
            ..Default::default()
        }))?;
        let AgentResponse::Inspection(inspection) = resp else {
            return Err(SessionPortError::unavailable(
                "The Agent catalog did not come back.",
            ));
        };
        if mode == AgentCatalogMode::Summary {
            return Ok(catalog_from_inspections(&inspection, None));
        }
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
        if !other_ids.is_empty() {
            let handle = self.handle.clone();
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
        Ok(catalog_from_inspections(&inspection, Some(own_inspections)))
    }
}

fn availability(readiness: &RuntimeReadiness) -> AgentAvailability {
    match readiness.code.as_str() {
        "RUNTIME_DETECTED" => AgentAvailability::Detected,
        // Claude Code says RUNTIME_SETUP_REQUIRED when nobody signed it in.
        "AUTHENTICATION_REQUIRED"
        | "AUTHENTICATION_EXPIRED"
        | "AUTH_REQUIRED"
        | "AUTH_EXPIRED"
        | "RUNTIME_SETUP_REQUIRED"
        | "PROVIDER_CREDENTIALS_REJECTED" => AgentAvailability::SignInRequired,
        "RUNTIME_NOT_INSTALLED" => AgentAvailability::NotInstalled,
        _ if readiness.status == "not-installed" => AgentAvailability::NotInstalled,
        _ if readiness.is_ready() && readiness.selectable != Some(false) => {
            AgentAvailability::Detected
        }
        _ => AgentAvailability::Unavailable,
    }
}

pub(super) fn catalog_from_inspections(
    inspection: &RuntimeInspection,
    details: Option<HashMap<String, RuntimeInspection>>,
) -> AgentCatalog {
    let mut seen = HashSet::new();
    let listings = inspection.runtimes.as_ref().map(|rows| {
        rows.iter()
            .filter(|row| {
                !row.descriptor.id.trim().is_empty() && seen.insert(row.descriptor.id.clone())
            })
            .map(|row| {
                let id = &row.descriptor.id;
                let mut state = availability(&row.readiness);
                if let Some(details) = &details
                    && state == AgentAvailability::Detected
                {
                    let own = if inspection.selected_runtime_id.as_ref() == Some(id) {
                        Some(inspection)
                    } else {
                        details.get(id)
                    };
                    state = match own {
                        Some(result) if matches_runtime(result, id) && runnable(result) => {
                            AgentAvailability::Ready
                        }
                        Some(result) if matches_runtime(result, id) => result
                            .readiness
                            .as_ref()
                            .map(availability)
                            .unwrap_or(AgentAvailability::Unavailable),
                        _ => AgentAvailability::Unavailable,
                    };
                }
                AgentListing {
                    id: id.clone(),
                    display_name: row.descriptor.display_name.clone(),
                    icon_key: row.descriptor.icon_key.clone(),
                    availability: state,
                    can_sign_in: matches!(
                        state,
                        AgentAvailability::Ready | AgentAvailability::SignInRequired
                    )
                        && crate::agent::contract::provider_catalog::remote_sign_in_args(id)
                            .is_some(),
                }
            })
            .collect::<Vec<_>>()
    });
    let providers = details
        .map(|mut details| providers_from_inspection(inspection, |id| details.remove(id)))
        .unwrap_or_default();
    AgentCatalog {
        providers,
        listings,
    }
}

fn matches_runtime(inspection: &RuntimeInspection, id: &str) -> bool {
    inspection
        .selected_runtime_id
        .as_deref()
        .is_none_or(|s| s == id)
        && inspection.runtime.as_ref().is_none_or(|rt| rt.id == id)
        && inspection
            .readiness
            .as_ref()
            .and_then(|r| r.runtime_id.as_deref())
            .is_none_or(|s| s == id)
}

/// Every runtime the Server can run, each with its own models and modes: the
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
        // Channel 1 uses the first mode as the default, not necessarily the
        // first advertised by a native session.
        let mut modes = Vec::new();
        if inspection.capability(crate::agent::contract::dto::Capability::ModeSelection) {
            let offered = inspection.mode_list();
            for mode in offered
                .iter()
                .filter(|m| m.is_default)
                .chain(offered.iter().filter(|m| !m.is_default))
            {
                modes.push(mode.id.clone());
            }
        }
        (model_infos, modes)
    };
    let selected = inspection
        .selected_runtime_id
        .clone()
        .or_else(|| inspection.runtime.as_ref().map(|rt| rt.id.clone()));
    if let Some(catalog) = &inspection.runtimes {
        let mut seen = HashSet::new();
        return catalog
            .iter()
            .filter(|entry| {
                !entry.descriptor.id.trim().is_empty() && seen.insert(entry.descriptor.id.clone())
            })
            .filter(|entry| availability(&entry.readiness) == AgentAvailability::Detected)
            .filter_map(|entry| {
                let id = entry.descriptor.id.clone();
                let (model_infos, modes) = if selected.as_deref() == Some(id.as_str()) {
                    if !runnable(inspection) || !matches_runtime(inspection, &id) {
                        return None;
                    }
                    lists(inspection)
                } else {
                    let own = inspect(&id)?;
                    if !matches_runtime(&own, &id) || !runnable(&own) {
                        return None;
                    }
                    lists(&own)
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
    inspection
        .readiness
        .as_ref()
        .is_none_or(|readiness| availability(readiness) == AgentAvailability::Detected)
}

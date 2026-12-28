//! Project detail refresh for Home. The platform schedules workers and renders
//! completed changes. This module owns the account, request plan and fan-out.
use super::{
    home_details_store::{
        CachedFilePreview, CachedProjectAgent, DETAILS_CONCURRENCY, HomeDetailsCore,
        ProjectFetchPlan, now_millis,
    },
    home_previews::{select_cloud_previews, to_cached},
};
use crate::cloud_access::{
    account::{Broker, model::Binding},
    services, workspace_agents,
};
use async_channel::{Receiver, Sender};
use std::sync::{Arc, Mutex};

type Target = (String, Option<i64>, ProjectFetchPlan);

pub struct Refresh {
    pub workers: Vec<Worker>,
    pub results: Receiver<Details>,
}

pub struct Worker {
    epoch: u64,
    queue: Arc<Mutex<std::vec::IntoIter<Target>>>,
    transport: Arc<dyn services::Transport>,
    results: Sender<Details>,
}

/// Opaque, single-use completion. A view cannot rebind a result to another
/// login, project or plan.
pub struct Details {
    epoch: u64,
    id: String,
    plan: ProjectFetchPlan,
    previews: Option<(Vec<CachedFilePreview>, Option<i64>)>,
    agents: Option<Vec<CachedProjectAgent>>,
}

impl HomeDetailsCore {
    pub fn refresh_details(
        &mut self,
        broker: Arc<Broker>,
        binding: Binding,
        targets: &[(String, Option<i64>)],
        on_focus: bool,
    ) -> Option<Refresh> {
        if broker.signed_in_binding().as_ref() != Some(&binding)
            || !self.matches_scope(&Self::scope_key(binding.environment.api(), &binding.user))
        {
            return None;
        }
        let transport = services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        };
        self.prepare(Arc::new(transport), targets, on_focus)
    }

    fn prepare(
        &mut self,
        transport: Arc<dyn services::Transport>,
        targets: &[(String, Option<i64>)],
        on_focus: bool,
    ) -> Option<Refresh> {
        let work = self.plan_and_claim(targets, now_millis(), on_focus);
        if work.is_empty() {
            return None;
        }
        let count = work.len().min(DETAILS_CONCURRENCY);
        let queue = Arc::new(Mutex::new(work.into_iter()));
        let (tx, results) = async_channel::unbounded();
        let workers = (0..count)
            .map(|_| Worker {
                epoch: self.epoch(),
                queue: queue.clone(),
                transport: transport.clone(),
                results: tx.clone(),
            })
            .collect();
        Some(Refresh { workers, results })
    }

    pub fn apply_details(&mut self, details: Details) -> bool {
        self.finish_fetch(
            details.epoch,
            &details.id,
            details.plan,
            details.previews,
            details.agents,
            now_millis(),
        )
    }
}

impl Worker {
    /// Blocking service reads. Never hold the queue lock during I/O.
    pub fn run(self) {
        let projects = services::Client::new(self.transport.clone());
        let agents = workspace_agents::Client::new(self.transport);
        while !self.results.is_closed() {
            let Some((id, modified, plan)) = self.queue.lock().unwrap().next() else {
                break;
            };
            let previews = plan
                .fetch_previews
                .then(|| {
                    response(projects.list_root_entries(&id))
                        .map(|entries| (to_cached(&select_cloud_previews(&entries)), modified))
                })
                .flatten();
            let agents = plan
                .fetch_agents
                .then(|| response(read_agents(&agents, &id)))
                .flatten();
            if self
                .results
                .send_blocking(Details {
                    epoch: self.epoch,
                    id,
                    plan,
                    previews,
                    agents,
                })
                .is_err()
            {
                break;
            }
        }
    }
}

/// A definitive refusal replaces only the affected part of a preview. A
/// transport outage leaves its last known value available for retry.
fn response<T>(result: services::Result<Vec<T>>) -> Option<Vec<T>> {
    match result {
        Ok(rows) => Some(rows),
        Err(error) if super::directory_refused(error.status_code()) => Some(Vec::new()),
        Err(_) => None,
    }
}

fn read_agents(
    client: &workspace_agents::Client,
    project: &str,
) -> services::Result<Vec<CachedProjectAgent>> {
    let inventory = client.links(project)?;
    if inventory.connections.is_empty() {
        return Ok(vec![]);
    }
    let sessions = client.sessions(project).ok();
    Ok(
        workspace_agents::resolve(&inventory.connections, sessions.as_deref(), now_millis())
            .into_iter()
            .map(|item| CachedProjectAgent {
                id: item.agent.id,
                name: item.agent.name,
                avatar: item.agent.avatar,
                active: item.active,
                last_active_at: item.last_active_at,
            })
            .collect(),
    )
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_client/application/account/home_details.rs"]
mod integration_tests;

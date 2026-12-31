//! The window's handle on [`ComputerAgents`] (po-client): every cloud
//! computer's Agent CLIs and the steps that get one ready. Core decides; this
//! GPUI entity supplies the signed-in Cloud access and the way to the
//! computers' ServerConnections, runs each [`Job`] on the background executor, hands the
//! result back, asks a window to open a sign-in terminal on the computer
//! ([`OpenSignIn`]) and redraws while the computer wakes.

use crate::features::chat_session::AgentSessionControlId;
use crate::features::cloud::clients::personal_agent_client;
use gpui::*;
use po_client::application::computers::cloud::{
    Access, AgentChoice, CloudComputerSessionPort, ComputerAgents, ComputerState, Pace, Reach,
    SignIn, Step, reach,
};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Duration;

/// A sign-in to open in a terminal on the cloud computer: the window the
/// person is in opens it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSignIn(pub SignIn);

/// Tests: the access jobs use instead of the signed-in account's.
#[allow(dead_code)]
pub(super) type AccessFactory = Arc<dyn Fn() -> Option<Access> + Send + Sync>;

/// Window-shared store of every cloud computer's Agents: reached or not,
/// what its Server runs, the open sign-in and the model choices per Cloud
/// Project. Reads go straight to [`ComputerAgents`] (`Deref`).
pub struct ComputerAgentStore {
    agents: ComputerAgents,
    catalog_tasks: std::collections::HashMap<String, Task<()>>,
    #[cfg(test)]
    pub(super) access_factory: Option<AccessFactory>,
}

impl EventEmitter<OpenSignIn> for ComputerAgentStore {}

impl Default for ComputerAgentStore {
    fn default() -> Self {
        let pace = if cfg!(test) { Pace::FAST } else { Pace::REAL };
        Self {
            agents: ComputerAgents::new(pace),
            catalog_tasks: Default::default(),
            #[cfg(test)]
            access_factory: None,
        }
    }
}

impl Deref for ComputerAgentStore {
    type Target = ComputerAgents;
    fn deref(&self) -> &ComputerAgents {
        &self.agents
    }
}

impl DerefMut for ComputerAgentStore {
    fn deref_mut(&mut self) -> &mut ComputerAgents {
        &mut self.agents
    }
}

pub(crate) struct GlobalComputerAgents(pub(crate) Entity<ComputerAgentStore>);
impl Global for GlobalComputerAgents {}

/// Returns the app-wide [`ComputerAgentStore`] entity, creating it on first use.
pub fn global_computer_agents(cx: &mut App) -> Entity<ComputerAgentStore> {
    if let Some(existing) = cx.try_global::<GlobalComputerAgents>() {
        return existing.0.clone();
    }
    let entity = cx.new(|_| ComputerAgentStore::default());
    cx.set_global(GlobalComputerAgents(entity.clone()));
    entity
}

/// Read the last server probe without starting a connection or waking compute.
pub(crate) fn computer_observation<'a>(
    cx: &'a App,
    project_id: &str,
) -> Option<&'a po_client::application::computers::cloud::Computer> {
    let store = &cx.try_global::<GlobalComputerAgents>()?.0;
    store.read(cx).project(project_id)
}

/// The Agent chosen on `project_id`'s cloud computer without mutating
/// [`App`] (`None` before the global store exists, or for the hosted Agent).
pub fn try_selected_agent(cx: &App, project_id: &str) -> Option<String> {
    cx.try_global::<GlobalComputerAgents>()
        .and_then(|g| g.0.read(cx).selected_agent(project_id))
}

/// A chat of `choice` on `project_id`'s cloud computer: showing it wakes
/// nothing; its first turn reaches the computer's Server. A turn the Server
/// refuses for the sign-in tells `store`, which offers it.
pub fn computer_port(
    store: &Entity<ComputerAgentStore>,
    project_id: &str,
    choice: AgentChoice,
    cx: &mut App,
) -> Result<Arc<CloudComputerSessionPort>, String> {
    let access = store.update(cx, |s, cx| s.access(cx)).ok_or_else(|| {
        crate::localization::t("cloud.agentCompute.error.signInCloudFirst").to_owned()
    })?;
    let pace = store.read(cx).pace();
    let reach: Reach = {
        let Access { client, servers } = access.clone();
        let project = project_id.to_owned();
        // A VM may have been replaced between picking its Agent and the
        // first send. Never hand the draft to a different device or grant.
        let expected = store
            .read(cx)
            .project(project_id)
            .and_then(|entry| match &entry.state {
                ComputerState::Reached(host) => Some(host.clone()),
                _ => None,
            });
        Arc::new(move || {
            let actual = reach(&client, &servers, &project, pace)?;
            if expected.as_ref().is_some_and(|target| {
                target.device_id != actual.device_id || target.folder_id != actual.folder_id
            }) {
                return Err(
                    crate::agent::contract::session_port::SessionPortError::conflict(
                        crate::localization::t("hosts.agent.chooseAgain"),
                    ),
                );
            }
            Ok(actual)
        })
    };
    let (refused, refusals) = async_channel::unbounded::<String>();
    let weak = store.downgrade();
    let project = project_id.to_owned();
    cx.spawn(async move |cx| {
        while let Ok(agent) = refusals.recv().await {
            let alive = weak
                .update(cx, |s, cx| s.signed_out(&project, &agent, cx))
                .is_ok();
            if !alive {
                break;
            }
        }
    })
    .detach();
    let (cached_device_id, offered) = store
        .read(cx)
        .project(project_id)
        .map(|p| (p.server_device_id.clone(), p.offered.clone()))
        .unwrap_or_default();
    Ok(Arc::new(
        CloudComputerSessionPort::new(access.servers, reach, choice)
            .with_offered(offered)
            .with_cloud_history(access.client, project_id.to_owned(), cached_device_id)
            .on_signed_out(Arc::new(move |agent: &str| {
                let _ = refused.try_send(agent.to_owned());
            })),
    ))
}

impl ComputerAgentStore {
    /// Explicit provider links also cover older owner catalogs lacking managed_by.
    pub(crate) fn linked_computers(&self) -> std::collections::HashSet<String> {
        self.projects()
            .filter_map(|id| self.project(id)?.server_device_id.as_deref())
            .map(str::to_owned)
            .collect()
    }

    #[cfg(test)]
    pub fn set_access_factory(&mut self, factory: Option<AccessFactory>) {
        self.access_factory = factory;
    }

    /// Tests: core's state, past this entity's own methods of the same name.
    #[cfg(test)]
    pub fn agents_mut(&mut self) -> &mut ComputerAgents {
        &mut self.agents
    }

    /// The signed-in account's way to its cloud computers, or `None` when
    /// signed out.
    fn access(&self, cx: &mut App) -> Option<Access> {
        #[cfg(test)]
        if let Some(factory) = &self.access_factory {
            return factory();
        }
        Some(Access {
            client: personal_agent_client(cx)?,
            servers: crate::features::computers::account_connections(cx)?,
        })
    }

    /// Does what `step` asks: the sign-in now (for the window the person is
    /// in), each job on the background executor with its result handed back
    /// to core (which may ask for more).
    fn drive(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(watch) = step.observe {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(watch.delay).await;
                let _ = this.update(cx, |s, cx| {
                    let access = s.access(cx);
                    let step = s.agents.observe(watch, access);
                    s.drive(step, cx);
                });
            })
            .detach();
        }
        if let Some((project, host, updates)) = step.catalog_watch {
            use crate::agent::contract::session_port::AgentCatalogMode;
            use crate::features::session_ports::{CatalogStart, follow_catalog};
            self.catalog_tasks.insert(
                project.clone(),
                follow_catalog(
                    cx,
                    AgentCatalogMode::Detailed,
                    CatalogStart::Follow(updates),
                    move |s, result, cx| {
                        let accepted = s.agents.update_catalog(&project, &host, result);
                        if accepted {
                            cx.notify();
                        }
                        accepted
                    },
                ),
            );
        }
        if let Some(sign_in) = step.sign_in {
            cx.emit(OpenSignIn(sign_in));
        }
        for job in step.jobs {
            if job.is_long() {
                self.catalog_tasks.remove(job.project());
                self.start_busy_ticker(job.project(), cx);
            }
            let task = cx.background_executor().spawn(async move { job.run() });
            cx.spawn(async move |this, cx| {
                let done = task.await;
                let _ = this.update(cx, |s, cx| {
                    let access = s.access(cx);
                    let step = s.agents.finish(done, access);
                    s.drive(step, cx);
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Redraws once a second while the computer wakes, so the status row's
    /// elapsed time moves.
    fn start_busy_ticker(&self, project_id: &str, cx: &mut Context<Self>) {
        let project = project_id.to_owned();
        cx.spawn(async move |this, cx| {
            for _ in 0..420 {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = this
                    .update(cx, |s, cx| {
                        let busy = s.project(&project).is_some_and(|p| p.is_reaching());
                        if busy {
                            cx.notify();
                        }
                        busy
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// Drops everything known (sign-out or another account).
    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        self.catalog_tasks.clear();
        self.agents.clear_all();
        cx.notify();
    }

    /// Reads lifecycle, pinned Agents and saved history without a Server connection.
    pub fn probe_status(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let access = self.access(cx);
        let step = self.agents.probe_status(project_id, access);
        if !step.jobs.is_empty() {
            self.drive(step, cx);
        }
    }

    /// `None` chooses the hosted PuppyOne Agent; `Some(agent)` one of the
    /// computer's CLIs, whose computer starts getting ready.
    pub fn select_agent(
        &mut self,
        project_id: &str,
        agent: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let access = self.access(cx);
        let step = self.agents.select_agent(project_id, agent, access);
        self.drive(step, cx);
    }

    /// Picks a model or reasoning effort for the computer's chosen CLI.
    pub fn select_control(
        &mut self,
        project_id: &str,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        self.agents.select_control(project_id, id, value);
        cx.notify();
    }

    /// Picks a model or reasoning effort for a chat of `agent`.
    pub fn select_control_for(
        &mut self,
        project_id: &str,
        agent: &str,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        self.agents.select_control_for(project_id, agent, id, value);
        cx.notify();
    }

    /// Signs `agent` in on the computer: a terminal there, now or once the
    /// computer answers.
    pub fn request_sign_in(&mut self, project_id: &str, agent: &str, cx: &mut Context<Self>) {
        let access = self.access(cx);
        let step = self.agents.request_sign_in(project_id, agent, access);
        self.drive(step, cx);
    }

    /// The computer's Server refused a turn of `agent`: it is not signed in
    /// there.
    pub fn signed_out(&mut self, project_id: &str, agent: &str, cx: &mut Context<Self>) {
        self.agents.signed_out(project_id, agent);
        cx.notify();
    }

    /// `agent`'s sign-in terminal ended: ask the computer's Server again.
    pub fn sign_in_ended(&mut self, project_id: &str, agent: &str, cx: &mut Context<Self>) {
        let access = self.access(cx);
        let step = self.agents.sign_in_ended(project_id, agent, access);
        self.drive(step, cx);
    }

    /// The status row's Retry / Check again.
    pub fn check_again(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let access = self.access(cx);
        let step = self.agents.check_again(project_id, access);
        self.drive(step, cx);
    }

    /// Dev captures (`cloud-computer:<state>`): `project_id`'s computer and
    /// its chosen Codex stand at `state`: `menu` / `ready` (reached, Codex
    /// signed in), `needs` (Codex not signed in there), `preparing` (the
    /// computer waking), `signing` (Codex's sign-in terminal open), `nohost`
    /// or `failed`. Sets fields only; nothing reaches the network.
    #[cfg(feature = "dev-capture")]
    pub fn lab_state(&mut self, project_id: &str, state: &str, cx: &mut Context<Self>) {
        use crate::agent::contract::session_port::ProviderCapability;
        use po_client::application::computers::cloud::{CloudComputerEndpoint, ComputerState};
        let offered = |id: &str, models: &[&str]| ProviderCapability {
            id: id.into(),
            display_name: id.into(),
            models: models.iter().map(|m| (*m).to_owned()).collect(),
            ..ProviderCapability::default()
        };
        let mut signed_in = vec![offered("claude", &["sonnet", "opus"])];
        if !matches!(state, "needs" | "signing") {
            signed_in.push(offered("codex", &["gpt-5.4", "gpt-5.4-mini"]));
        }
        self.agents.seed_reached(
            project_id,
            CloudComputerEndpoint {
                device_id: "00000000-0000-4000-8000-00000000c0de".into(),
                folder_id: "00000000-0000-4000-8000-0000000f01de".into(),
                name: "Cloud computer".into(),
            },
            signed_in,
        );
        let _ = self
            .agents
            .select_agent(project_id, Some("codex".into()), None);
        match state {
            "needs" => self.agents.signed_out(project_id, "codex"),
            "signing" => {
                let _ = self.agents.request_sign_in(project_id, "codex", None);
            }
            "preparing" => {
                self.agents
                    .lab_set_state(project_id, ComputerState::Reaching);
            }
            "nohost" => {
                self.agents
                    .lab_set_state(project_id, ComputerState::NoServer);
            }
            "failed" => {
                self.agents.lab_set_state(
                    project_id,
                    ComputerState::Failed(
                        crate::localization::t("cloud.agentCompute.error.startFailed").to_owned(),
                    ),
                );
            }
            _ => {}
        }
        cx.notify();
    }
}

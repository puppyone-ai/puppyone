//! The window's handle on [`PersonalAgents`] (po-session): every cloud
//! computer's own CLIs and the steps that get one ready. Core decides; this
//! GPUI entity supplies the signed-in Cloud access, runs each [`Job`] on the
//! background executor, hands the result back, puts sign-in codes on the
//! clipboard and redraws while a long wait (waking, installing) shows its
//! elapsed time.

#[cfg(feature = "dev-capture")]
use super::{ActiveOAuthFlow, PersonalVmState};
use crate::features::chat_session::AgentSessionControlId;
use crate::features::cloud::clients::personal_agent_client;
#[cfg(feature = "dev-capture")]
use crate::localization::t;
use crate::workspace::cloud::agent_compute_api::{CliAgentId, Client, CloudCliAuthMethod};
#[cfg(any(test, feature = "dev-capture"))]
use crate::workspace::cloud::agent_compute_api::{DiscoveredCloudCliAgent, PersonalAgentWorkbench};
use gpui::*;
use po_session::features::session_ports::cloud_byo::agent_compute::{
    Access, Pace, PersonalAgents, Step, UrlOpener,
};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Duration;
#[cfg(feature = "dev-capture")]
use std::time::Instant;

#[allow(dead_code)] // Not wired up yet (or only used by tests).
pub(super) type ClientFactory = Arc<dyn Fn() -> Option<Client> + Send + Sync>;

/// Window-shared store of every cloud computer's own CLIs: status, discovery,
/// sign-in and model/effort choices per Cloud Project. Reads go straight to
/// [`PersonalAgents`] (`Deref`).
pub struct PersonalAgentStore {
    agents: PersonalAgents,
    #[cfg(test)]
    pub(super) client_factory: Option<ClientFactory>,
}

impl Default for PersonalAgentStore {
    fn default() -> Self {
        let pace = if cfg!(test) { Pace::FAST } else { Pace::REAL };
        Self {
            agents: PersonalAgents::new(pace, desktop_opener()),
            #[cfg(test)]
            client_factory: None,
        }
    }
}

fn desktop_opener() -> UrlOpener {
    Arc::new(|url: &str| crate::platform::desktop::open_url(url))
}

impl Deref for PersonalAgentStore {
    type Target = PersonalAgents;
    fn deref(&self) -> &PersonalAgents {
        &self.agents
    }
}

impl DerefMut for PersonalAgentStore {
    fn deref_mut(&mut self) -> &mut PersonalAgents {
        &mut self.agents
    }
}

pub(super) struct GlobalPersonalAgent(pub(super) Entity<PersonalAgentStore>);
impl Global for GlobalPersonalAgent {}

/// Returns the app-wide [`PersonalAgentStore`] entity, creating it on first use.
pub fn global_personal_agent(cx: &mut App) -> Entity<PersonalAgentStore> {
    if let Some(existing) = cx.try_global::<GlobalPersonalAgent>() {
        return existing.0.clone();
    }
    let entity = cx.new(|_| PersonalAgentStore::default());
    cx.set_global(GlobalPersonalAgent(entity.clone()));
    entity
}

/// Reads the currently selected Personal BYO CLI for `project_id` without
/// mutating [`App`] (returns `None` if the global store has not been created yet).
pub fn try_selected_agent(cx: &App, project_id: &str) -> Option<CliAgentId> {
    cx.try_global::<GlobalPersonalAgent>()
        .and_then(|g| g.0.read(cx).selected_agent(project_id))
}

/// Reads whether `project_id`'s Personal Agent VM is already known to be running.
pub fn try_is_vm_running(cx: &App, project_id: &str) -> bool {
    cx.try_global::<GlobalPersonalAgent>()
        .is_some_and(|g| g.0.read(cx).is_vm_running(project_id))
}

impl PersonalAgentStore {
    #[cfg(test)]
    pub fn set_client_factory(&mut self, factory: Option<ClientFactory>) {
        self.client_factory = factory;
    }

    #[cfg(test)]
    pub fn set_browser_opener(&mut self, opener: Option<UrlOpener>) {
        self.agents
            .set_opener(opener.unwrap_or_else(desktop_opener));
    }

    /// The signed-in account's way to the Cloud, or `None` when signed out.
    fn access(&self, cx: &App) -> Option<Access> {
        #[cfg(test)]
        if let Some(factory) = &self.client_factory {
            return factory().map(|client| Access {
                client,
                broker_and_binding: None,
            });
        }
        let client = personal_agent_client(cx)?;
        Some(Access {
            client,
            broker_and_binding: crate::features::cloud::account::broker_and_binding(cx),
        })
    }

    /// Does what `step` asks: the clipboard now, each job on the background
    /// executor with its result handed back to core (which may ask for more).
    fn drive(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(code) = step.copy {
            cx.write_to_clipboard(ClipboardItem::new_string(code));
        }
        for job in step.jobs {
            if job.is_long() {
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

    /// Redraws once a second while the computer wakes or a CLI installs, so
    /// the status row's elapsed time moves.
    fn start_busy_ticker(&self, project_id: &str, cx: &mut Context<Self>) {
        let project = project_id.to_owned();
        cx.spawn(async move |this, cx| {
            for _ in 0..420 {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = this
                    .update(cx, |s, cx| {
                        let busy = s
                            .project(&project)
                            .is_some_and(|e| e.is_busy_loading() || e.installing.is_some());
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

    /// Cancels sign-ins on the way and drops everything known (sign-out or
    /// another account).
    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        self.agents.clear_all();
        cx.notify();
    }

    /// Reads whether the computer runs (no wake); lists its CLIs if it does.
    pub fn probe_status(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let step = self.agents.probe_status(project_id, self.access(cx));
        self.drive(step, cx);
    }

    /// Lists the running computer's CLIs again.
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn refresh_agents(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let step = self.agents.refresh_agents(project_id, self.access(cx));
        self.drive(step, cx);
    }

    /// `None` chooses the hosted PuppyOne Agent; `Some(cli)` the person's own
    /// CLI, whose computer starts getting ready.
    pub fn select_agent(
        &mut self,
        project_id: &str,
        agent: Option<CliAgentId>,
        cx: &mut Context<Self>,
    ) {
        let step = self.agents.select_agent(project_id, agent, self.access(cx));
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

    /// Picks a model or reasoning effort for a chat pinned to `cli`.
    pub fn select_control_for_cli(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        self.agents
            .select_control_for_cli(project_id, cli, id, value);
        cx.notify();
    }

    /// Installs `cli` on the person's own computer.
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn install_cli(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let step = self.agents.install_cli(project_id, cli, self.access(cx));
        self.drive(step, cx);
    }

    /// Starts the browser sign-in for `cli`.
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn start_oauth_login(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        self.start_oauth_login_with_method(project_id, cli, CloudCliAuthMethod::Loopback, cx);
    }

    /// Starts signing `cli` in with a device code or the browser round trip.
    pub fn start_oauth_login_with_method(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        method: CloudCliAuthMethod,
        cx: &mut Context<Self>,
    ) {
        let step = self
            .agents
            .start_sign_in(project_id, cli, method, self.access(cx));
        self.drive(step, cx);
    }

    /// Signs `cli` out on the person's own computer.
    pub fn logout_cli(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let step = self.agents.logout_cli(project_id, cli, self.access(cx));
        self.drive(step, cx);
    }

    /// One "Sign in": wake, install, then sign in.
    pub fn request_sign_in(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let step = self
            .agents
            .request_sign_in(project_id, cli, self.access(cx));
        self.drive(step, cx);
    }

    /// Opens the waiting sign-in page again and copies its code.
    pub fn reopen_sign_in_page(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let step = self.agents.reopen_sign_in_page(project_id);
        self.drive(step, cx);
    }

    /// The status row's Retry.
    pub fn retry_setup(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let step = self.agents.retry_setup(project_id, cli, self.access(cx));
        self.drive(step, cx);
    }

    /// Records a running computer and what it reported.
    #[cfg(test)]
    pub fn seed_for_test(
        &mut self,
        project_id: &str,
        wb: PersonalAgentWorkbench,
        agents: Vec<DiscoveredCloudCliAgent>,
        cx: &mut Context<Self>,
    ) {
        self.agents.seed_running(project_id, wb, agents);
        cx.notify();
    }

    /// Dev captures (`cloud-byo:<state>`): `project_id`'s computer is running,
    /// its catalog offers the three CLIs, and the chosen one stands at
    /// `state`: `menu` / `needs` (Codex never signed in here), `preparing`
    /// (Codex installing, sign-in asked for), `code` (Codex device code),
    /// `authorize` (Claude Code's browser sign-in), `failed`, or `ready`.
    /// Sets fields only; nothing reaches the network.
    #[cfg(feature = "dev-capture")]
    pub fn lab_state(&mut self, project_id: &str, state: &str, cx: &mut Context<Self>) {
        use crate::workspace::cloud::agent_compute_api::{CloudCliAuthMethod, CloudCliModel};
        let cli = if state == "authorize" {
            CliAgentId::Claude
        } else {
            CliAgentId::Codex
        };
        let model = |id: &str, label: &str, is_default: bool| CloudCliModel {
            id: id.into(),
            label: label.into(),
            is_default,
            ..Default::default()
        };
        let codex = match state {
            "ready" => DiscoveredCloudCliAgent {
                auth_state: "logged_in".into(),
                models: vec![
                    model("gpt-5.4", "GPT-5.4", true),
                    model("gpt-5.4-mini", "GPT-5.4 mini", false),
                ],
                installed: true,
                ..Default::default()
            },
            "preparing" => DiscoveredCloudCliAgent {
                auth_state: "not_installed".into(),
                ..Default::default()
            },
            _ => DiscoveredCloudCliAgent {
                auth_state: "logged_out".into(),
                installed: true,
                ..Default::default()
            },
        };
        let offered =
            |id: &str, name: &str, base: DiscoveredCloudCliAgent| DiscoveredCloudCliAgent {
                id: id.into(),
                name: name.into(),
                tier: 1,
                installable: true,
                ..base
            };
        let not_installed = || DiscoveredCloudCliAgent {
            auth_state: "not_installed".into(),
            ..Default::default()
        };
        let claude = if state == "authorize" {
            DiscoveredCloudCliAgent {
                auth_state: "logged_out".into(),
                installed: true,
                ..Default::default()
            }
        } else {
            not_installed()
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.vm_state = PersonalVmState::Running(PersonalAgentWorkbench {
            id: "wb-lab".into(),
            state: "running".into(),
            ..Default::default()
        });
        entry.apply_discovered_agents(vec![
            offered("codex", "Codex", codex),
            offered("claude", "Claude Code", claude),
            offered("copilot", "GitHub Copilot", not_installed()),
        ]);
        entry.selected_agent = Some(cli);
        match state {
            "preparing" => {
                entry.installing = Some(cli);
                entry.install_started_at = Some(Instant::now());
                entry.sign_in_requested = Some(cli);
            }
            "code" | "authorize" => {
                entry.auth_in_flight = Some(ActiveOAuthFlow {
                    cli,
                    method: if state == "code" {
                        CloudCliAuthMethod::DeviceCode
                    } else {
                        CloudCliAuthMethod::Loopback
                    },
                    cancel: Default::default(),
                    auth_url: Some(if state == "code" {
                        "https://auth.openai.com/codex/device".into()
                    } else {
                        "https://claude.ai/oauth/authorize".into()
                    }),
                    user_code: (state == "code").then(|| "K7QF-29XMP".into()),
                });
            }
            "failed" => {
                entry.last_error = Some(t("cloud.agentCompute.error.startFailed").to_owned());
            }
            _ => {}
        }
        cx.notify();
    }
}

//! Where the user's own CLIs stand on each cloud computer: the computer's
//! state, which CLIs it has and their models, the sign-in on the way, and
//! what the person picked. [`super::PersonalAgents`] changes it; desktop
//! and the phone apps read it.

use super::super::cli::{
    cloud_byo_agent_from_installation_id, reasoning_effort_as_str, reasoning_effort_from_str,
};
use crate::cloud::auth::Cancellation;
use crate::features::chat_session::domain::session_controls::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
};
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, CloudCliAuthMethod, DiscoveredCloudCliAgent, PersonalAgentWorkbench,
    ReasoningEffort,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

/// In-flight sign-in for one CLI inside a cloud computer.
#[derive(Clone)]
pub struct ActiveOAuthFlow {
    pub cli: CliAgentId,
    pub method: CloudCliAuthMethod,
    pub cancel: Cancellation,
    pub auth_url: Option<String>,
    pub user_code: Option<String>,
}

/// Lifecycle state of the caller's Personal Agent VM in one Cloud Project.
// One per Cloud Project; boxing `Running` would only add an allocation.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PersonalVmState {
    #[default]
    Unchecked,
    Checking,
    Idle,
    Waking,
    Running(PersonalAgentWorkbench),
    /// Server does not implement `/workbench/personal-agent/*` (404/405).
    Unsupported,
    Error(String),
}

/// Selected Personal BYO Agent run configuration for one Cloud Project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalAgentSelection {
    pub agent_id: CliAgentId,
    pub model: Option<String>,
    pub reasoning_effort: Option<ReasoningEffort>,
}

/// Per-project cached state for the caller's Personal BYO Agent VM.
#[derive(Clone, Default)]
pub struct ProjectPersonalAgent {
    pub vm_state: PersonalVmState,
    pub discovering: bool,
    pub discovered: bool,
    pub wake_phase: Arc<std::sync::Mutex<Option<String>>>,
    pub wake_started_at: Option<Instant>,
    pub install_started_at: Option<Instant>,
    pub agents: Vec<DiscoveredCloudCliAgent>,
    pub inspected: HashSet<CliAgentId>,
    pub auth_in_flight: Option<ActiveOAuthFlow>,
    pub logging_out: Option<CliAgentId>,
    pub installing: Option<CliAgentId>,
    pub auto_installed: HashSet<CliAgentId>,
    pub auto_updated: HashSet<CliAgentId>,
    pub last_error: Option<String>,
    /// The person asked to sign `cli` in here; [`super::PersonalAgents`]
    /// takes the next step after every lifecycle change until it is signed in.
    pub sign_in_requested: Option<CliAgentId>,
    /// `None` = Hosted `Puppyone Agent`; `Some(cli)` = Personal BYO CLI.
    pub selected_agent: Option<CliAgentId>,
    pub selected_models: HashMap<CliAgentId, String>,
    pub selected_efforts: HashMap<CliAgentId, ReasoningEffort>,
}

impl ProjectPersonalAgent {
    pub fn discovered_cli(&self, cli: CliAgentId) -> Option<&DiscoveredCloudCliAgent> {
        self.agents.iter().find(|a| a.id == cli.as_str())
    }

    pub fn is_cli_logged_in(&self, cli: CliAgentId) -> bool {
        self.discovered_cli(cli)
            .is_some_and(DiscoveredCloudCliAgent::is_logged_in)
    }

    pub fn is_vm_running(&self) -> bool {
        matches!(self.vm_state, PersonalVmState::Running(_))
    }

    pub fn is_busy_loading(&self) -> bool {
        matches!(
            self.vm_state,
            PersonalVmState::Checking | PersonalVmState::Waking
        ) || self.discovering
    }

    /// Projects a logged-in Personal BYO CLI's discovered models & reasoning
    /// efforts into standard [`AgentSessionControl`]s for the session menu.
    pub fn controls_for(&self, cli: CliAgentId) -> Vec<AgentSessionControl> {
        self.controls_for_with_selection(cli, None, None)
    }

    /// Like [`Self::controls_for`], allowing an individual open conversation to
    /// reflect its own pinned `model_override` and `effort_override`.
    pub fn controls_for_with_selection(
        &self,
        cli: CliAgentId,
        model_override: Option<&str>,
        effort_override: Option<ReasoningEffort>,
    ) -> Vec<AgentSessionControl> {
        let Some(agent) = self.discovered_cli(cli).filter(|a| a.is_logged_in()) else {
            return Vec::new();
        };
        if agent.models.is_empty() {
            return Vec::new();
        }
        let default_model_id = agent
            .models
            .iter()
            .find(|m| m.is_default)
            .or_else(|| agent.models.first())
            .map(|m| m.id.clone());
        let chosen_model = model_override
            .filter(|id| agent.models.iter().any(|m| m.id == *id))
            .map(str::to_owned)
            .or_else(|| {
                self.selected_models
                    .get(&cli)
                    .filter(|id| agent.models.iter().any(|m| &m.id == *id))
                    .cloned()
            })
            .or(default_model_id);

        let model_options: Vec<AgentSessionControlOption> = agent
            .models
            .iter()
            .map(|m| {
                let default_effort = m
                    .default_reasoning
                    .as_ref()
                    .filter(|e| m.reasoning.iter().any(|r| r.eq_ignore_ascii_case(e)))
                    .or_else(|| {
                        m.reasoning
                            .iter()
                            .find(|e| e.eq_ignore_ascii_case("medium"))
                    })
                    .or_else(|| m.reasoning.first())
                    .cloned();
                AgentSessionControlOption {
                    value: m.id.clone(),
                    label: if m.label.trim().is_empty() {
                        m.id.clone()
                    } else {
                        m.label.clone()
                    },
                    efforts: m.reasoning.clone(),
                    default_effort,
                    ..Default::default()
                }
            })
            .collect();

        let active_model = chosen_model
            .as_deref()
            .and_then(|id| agent.models.iter().find(|m| m.id == id));
        let active_model_efforts = active_model
            .map(|m| m.reasoning.clone())
            .unwrap_or_default();

        let mut controls = vec![AgentSessionControl {
            id: AgentSessionControlId::Model,
            value: chosen_model,
            options: model_options,
        }];

        if !active_model_efforts.is_empty() {
            let default_effort = active_model
                .and_then(|m| m.default_reasoning.as_ref())
                .filter(|e| {
                    active_model_efforts
                        .iter()
                        .any(|r| r.eq_ignore_ascii_case(e))
                })
                .or_else(|| {
                    active_model_efforts
                        .iter()
                        .find(|e| e.eq_ignore_ascii_case("medium"))
                })
                .or_else(|| active_model_efforts.first())
                .cloned();
            let chosen_effort = effort_override
                .or_else(|| self.selected_efforts.get(&cli).copied())
                .map(|e| reasoning_effort_as_str(e).to_owned())
                .filter(|v| active_model_efforts.iter().any(|e| e == v))
                .or(default_effort);
            let effort_options = active_model_efforts
                .into_iter()
                .map(|e| AgentSessionControlOption {
                    value: e.clone(),
                    label: e,
                    ..Default::default()
                })
                .collect();
            controls.push(AgentSessionControl {
                id: AgentSessionControlId::Effort,
                value: chosen_effort,
                options: effort_options,
            });
        }
        controls
    }

    pub fn active_selection(&self) -> Option<PersonalAgentSelection> {
        let cli = self.selected_agent?;
        let controls = self.controls_for(cli);
        let model = controls
            .iter()
            .find(|c| c.id == AgentSessionControlId::Model)
            .and_then(|c| c.value.clone())
            .or_else(|| self.selected_models.get(&cli).cloned());
        let reasoning_effort = controls
            .iter()
            .find(|c| c.id == AgentSessionControlId::Effort)
            .and_then(|c| c.value.as_deref())
            .and_then(reasoning_effort_from_str)
            .or_else(|| self.selected_efforts.get(&cli).copied());
        Some(PersonalAgentSelection {
            agent_id: cli,
            model,
            reasoning_effort,
        })
    }
}

impl ProjectPersonalAgent {
    pub fn apply_discovered_agents(&mut self, agents: Vec<DiscoveredCloudCliAgent>) {
        self.inspected.clear();
        for agent in &agents {
            if let Some(cli) = cloud_byo_agent_from_installation_id(&agent.id) {
                if !agent.models.is_empty() {
                    self.inspected.insert(cli);
                }
                if agent.is_logged_in() {
                    let still_valid = self
                        .selected_models
                        .get(&cli)
                        .is_some_and(|id| agent.models.iter().any(|m| &m.id == id));
                    if !still_valid {
                        if let Some(preferred) = agent
                            .models
                            .iter()
                            .find(|m| m.is_default)
                            .or_else(|| agent.models.first())
                        {
                            self.selected_models.insert(cli, preferred.id.clone());
                        } else {
                            self.selected_models.remove(&cli);
                        }
                    }
                }
            }
        }
        self.agents = agents;
        self.discovered = true;
    }
}

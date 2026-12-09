//! [`PersonalAgents`]: every cloud computer's CLIs as the person's apps know
//! them, and the one place that decides what happens next — wake the
//! computer, list its CLIs, install one, sign it in or out.
//!
//! It never blocks and never spawns. Each call changes the state at once and
//! hands back a [`Step`]: the [`Job`]s to run (network work that blocks) and
//! the text to put on the clipboard. A host runs each job off its UI thread
//! ([`Job::run`]) and gives the [`Done`] back to [`PersonalAgents::finish`],
//! which may ask for more. Desktop drives it from a GPUI entity; the phone
//! bridge from plain threads. Both see the same states in the same order.
//!
//! "Sign in once and it works": [`PersonalAgents::request_sign_in`] records
//! the intent; every step that finishes (wake, discovery, install, sign-in)
//! takes the next one until the CLI is signed in. A failure drops the intent
//! so nothing retries on its own; the status row's Retry asks again. Waking
//! and installing need no intent: choosing a CLI already starts them; only
//! the sign-in waits for the person.

use super::super::cli::reasoning_effort_from_str;
use super::errors::{
    WakeError, format_api_error, format_oauth_error, format_wake_error, is_not_running_conflict,
};
use super::lifecycle::{
    Pace, discover_and_inspect_all, open_and_wait_until_running,
    open_and_wait_until_running_detailed,
};
use super::loopback_relay::{
    LoopbackRelayError, OAuthFlowError, complete_oauth_via_loopback, poll_device_code_auth,
};
use super::readiness::preferred_auth_method;
use super::state::{
    ActiveOAuthFlow, PersonalAgentSelection, PersonalVmState, ProjectPersonalAgent,
};
use crate::cloud::auth::{Broker, Cancellation, model::Binding};
use crate::features::chat_session::domain::session_controls::AgentSessionControlId;
use crate::localization::t;
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, Client, CloudCliAuthLogout, CloudCliAuthMethod, CloudCliAuthStart,
    DiscoveredCloudCliAgent, PersonalAgentWorkbench,
};
use crate::workspace::cloud::services::Error as ServiceError;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Opens a page in the person's browser.
pub type UrlOpener = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// What a job needs to reach the Cloud: the personal-agent client and, for
/// the live execd reads, the signed-in broker and its binding.
#[derive(Clone)]
pub struct Access {
    pub client: Client,
    pub broker_and_binding: Option<(Arc<Broker>, Binding)>,
}

/// What a call asks of its host once the state has changed.
#[must_use = "run its jobs and put its text on the clipboard"]
#[derive(Default)]
pub struct Step {
    /// Work to run off the UI thread; give each [`Done`] back to
    /// [`PersonalAgents::finish`].
    pub jobs: Vec<Job>,
    /// A one-time sign-in code to put on the clipboard.
    pub copy: Option<String>,
}

impl Step {
    fn job(project: &str, work: Work) -> Self {
        Self {
            jobs: vec![Job {
                project: project.to_owned(),
                work,
            }],
            copy: None,
        }
    }

    /// This step, then `next`.
    pub fn and(mut self, next: Step) -> Self {
        self.jobs.extend(next.jobs);
        if next.copy.is_some() {
            self.copy = next.copy;
        }
        self
    }
}

/// Blocking work for one computer.
pub struct Job {
    project: String,
    work: Work,
}

enum Work {
    Probe {
        client: Client,
    },
    Wake {
        access: Access,
        phase: Arc<Mutex<Option<String>>>,
        pace: Pace,
    },
    Refresh {
        access: Access,
        pace: Pace,
    },
    Install {
        client: Client,
        cli: CliAgentId,
        pace: Pace,
    },
    SignInStart {
        client: Client,
        cli: CliAgentId,
        method: CloudCliAuthMethod,
        vm_running: bool,
        cancel: Cancellation,
        pace: Pace,
    },
    SignInFinish {
        client: Client,
        cli: CliAgentId,
        start: CloudCliAuthStart,
        device_code: bool,
        cancel: Cancellation,
        opener: UrlOpener,
        pace: Pace,
    },
    Logout {
        client: Client,
        cli: CliAgentId,
    },
}

/// A finished [`Job`], for [`PersonalAgents::finish`].
pub struct Done {
    project: String,
    outcome: Outcome,
}

type Woken<T> = Result<(Option<PersonalAgentWorkbench>, T), WakeError>;

enum Outcome {
    Probe(Result<Option<PersonalAgentWorkbench>, ServiceError>),
    Wake(Result<(PersonalAgentWorkbench, Vec<DiscoveredCloudCliAgent>), WakeError>),
    Refresh(Woken<Vec<DiscoveredCloudCliAgent>>),
    Install(Woken<DiscoveredCloudCliAgent>),
    SignInStart {
        client: Client,
        cli: CliAgentId,
        cancel: Cancellation,
        result: Result<(Option<PersonalAgentWorkbench>, CloudCliAuthStart), OAuthFlowError>,
    },
    SignInFinish {
        cli: CliAgentId,
        result: Result<bool, OAuthFlowError>,
    },
    Logout {
        cli: CliAgentId,
        result: Result<CloudCliAuthLogout, ServiceError>,
    },
}

impl Job {
    /// The cloud computer (Cloud Project) it works on.
    pub fn project(&self) -> &str {
        &self.project
    }

    /// Waking or installing: a wait the person watches, so the host may
    /// redraw its elapsed time while it runs.
    pub fn is_long(&self) -> bool {
        matches!(self.work, Work::Wake { .. } | Work::Install { .. })
    }

    /// Does the work. Blocks (network, polling); never call it on a UI thread.
    pub fn run(self) -> Done {
        let project = self.project;
        let outcome = match self.work {
            Work::Probe { client } => Outcome::Probe(client.status(&project)),
            Work::Wake {
                access,
                phase,
                pace,
            } => Outcome::Wake((|| {
                let wb =
                    open_and_wait_until_running_detailed(&access.client, &project, pace, |p| {
                        *phase.lock().unwrap() = Some(p.to_owned());
                    })?;
                *phase.lock().unwrap() = Some("discovering".into());
                let agents = discover_and_inspect_all(
                    access.broker_and_binding.as_ref(),
                    &access.client,
                    &project,
                    pace,
                )
                .map_err(WakeError::Api)?;
                Ok((wb, agents))
            })()),
            Work::Refresh { access, pace } => {
                let discover = || {
                    discover_and_inspect_all(
                        access.broker_and_binding.as_ref(),
                        &access.client,
                        &project,
                        pace,
                    )
                };
                Outcome::Refresh(match discover() {
                    Ok(agents) => Ok((None, agents)),
                    Err(ref err) if is_not_running_conflict(err) => (|| {
                        let wb = open_and_wait_until_running_detailed(
                            &access.client,
                            &project,
                            pace,
                            |_| {},
                        )?;
                        let agents = discover().map_err(WakeError::Api)?;
                        Ok((Some(wb), agents))
                    })(),
                    Err(err) => Err(WakeError::Api(err)),
                })
            }
            Work::Install { client, cli, pace } => {
                Outcome::Install(match client.install_agent(&project, cli) {
                    Ok(agent) => Ok((None, agent)),
                    Err(ref err) if is_not_running_conflict(err) => (|| {
                        let wb =
                            open_and_wait_until_running_detailed(&client, &project, pace, |_| {})?;
                        let agent = client
                            .install_agent(&project, cli)
                            .map_err(WakeError::Api)?;
                        Ok((Some(wb), agent))
                    })(),
                    Err(err) => Err(WakeError::Api(err)),
                })
            }
            Work::SignInStart {
                client,
                cli,
                method,
                vm_running,
                cancel,
                pace,
            } => {
                let result =
                    sign_in_start(&client, &project, cli, method, vm_running, &cancel, pace);
                Outcome::SignInStart {
                    client,
                    cli,
                    cancel,
                    result,
                }
            }
            Work::SignInFinish {
                client,
                cli,
                start,
                device_code,
                cancel,
                opener,
                pace,
            } => Outcome::SignInFinish {
                cli,
                result: sign_in_finish(
                    &client,
                    &project,
                    cli,
                    start,
                    device_code,
                    &cancel,
                    opener,
                    pace,
                ),
            },
            Work::Logout { client, cli } => Outcome::Logout {
                cli,
                result: client.logout_agent(&project, cli),
            },
        };
        Done { project, outcome }
    }
}

/// Asks the computer's CLI for a sign-in (waking the computer first, or
/// again if it paused since): a device code or a browser page.
fn sign_in_start(
    client: &Client,
    project: &str,
    cli: CliAgentId,
    method: CloudCliAuthMethod,
    vm_running: bool,
    cancel: &Cancellation,
    pace: Pace,
) -> Result<(Option<PersonalAgentWorkbench>, CloudCliAuthStart), OAuthFlowError> {
    let requested_method = match method {
        CloudCliAuthMethod::DeviceCode => Some(CloudCliAuthMethod::DeviceCode),
        CloudCliAuthMethod::Loopback => None,
    };
    let mut woken = if vm_running {
        None
    } else {
        Some(open_and_wait_until_running(client, project, pace).map_err(OAuthFlowError::Api)?)
    };
    if cancel.is_cancelled() {
        return Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled));
    }
    let start = match client.start_auth_with_method(project, cli, requested_method) {
        Ok(start) => start,
        Err(ref err) if is_not_running_conflict(err) => {
            // The computer may have paused since it was last seen running:
            // wake it and ask once more.
            let wb =
                open_and_wait_until_running(client, project, pace).map_err(OAuthFlowError::Api)?;
            woken = Some(wb);
            if cancel.is_cancelled() {
                return Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled));
            }
            client
                .start_auth_with_method(project, cli, requested_method)
                .map_err(OAuthFlowError::Api)?
        }
        Err(err) => return Err(OAuthFlowError::Api(err)),
    };
    Ok((woken, start))
}

/// Waits for the person to finish signing in: polls a device code, or
/// relays the browser's redirect on `127.0.0.1` back to the CLI.
#[allow(clippy::too_many_arguments)]
fn sign_in_finish(
    client: &Client,
    project: &str,
    cli: CliAgentId,
    start: CloudCliAuthStart,
    device_code: bool,
    cancel: &Cancellation,
    opener: UrlOpener,
    pace: Pace,
) -> Result<bool, OAuthFlowError> {
    if device_code {
        let status = poll_device_code_auth(
            client,
            project,
            cli,
            &start.session_id,
            pace.device_timeout,
            pace.device_poll,
            cancel,
        )?;
        return Ok(status.is_logged_in());
    }
    if start.callback_port.is_none() {
        if let Some(url) = start.auth_url.as_deref().filter(|u| !u.trim().is_empty()) {
            let _ = opener(url);
        }
        return Err(OAuthFlowError::UnsupportedMode(start.mode));
    }
    let completed = complete_oauth_via_loopback(
        client,
        project,
        cli,
        &start,
        pace.oauth_timeout,
        cancel,
        move |url| opener(url),
    )?;
    Ok(completed.is_logged_in())
}

/// Every cloud computer's CLIs, keyed by Cloud Project id.
pub struct PersonalAgents {
    pub projects: HashMap<String, ProjectPersonalAgent>,
    pace: Pace,
    opener: UrlOpener,
    allow_loopback: bool,
}

impl PersonalAgents {
    /// `opener` opens sign-in pages; `pace` is [`Pace::REAL`] outside tests.
    pub fn new(pace: Pace, opener: UrlOpener) -> Self {
        Self {
            projects: HashMap::new(),
            pace,
            opener,
            allow_loopback: true,
        }
    }

    /// Controls whether browser loopback (`127.0.0.1`) OAuth flows are allowed.
    /// Desktop leaves this `true`; mobile sets it to `false` until loopback
    /// redirect handling is verified on physical devices.
    pub fn set_allow_loopback(&mut self, allow: bool) {
        self.allow_loopback = allow;
    }

    pub fn pace(&self) -> Pace {
        self.pace
    }

    pub fn set_opener(&mut self, opener: UrlOpener) {
        self.opener = opener;
    }

    /// Cancels sign-ins on the way and forgets everything (sign-out or
    /// another account).
    pub fn clear_all(&mut self) {
        for project in self.projects.values_mut() {
            if let Some(active) = project.auth_in_flight.take() {
                active.cancel.cancel();
            }
        }
        self.projects.clear();
    }

    pub fn project(&self, project_id: &str) -> Option<&ProjectPersonalAgent> {
        self.projects.get(project_id)
    }

    pub fn selected_agent(&self, project_id: &str) -> Option<CliAgentId> {
        self.projects.get(project_id).and_then(|p| p.selected_agent)
    }

    pub fn active_selection(&self, project_id: &str) -> Option<PersonalAgentSelection> {
        self.projects
            .get(project_id)
            .and_then(ProjectPersonalAgent::active_selection)
    }

    pub fn is_cli_logged_in(&self, project_id: &str, cli: CliAgentId) -> bool {
        self.projects
            .get(project_id)
            .is_some_and(|p| p.is_cli_logged_in(cli))
    }

    /// `cli` is signed in on a cloud computer other than `project_id`.
    pub fn signed_in_elsewhere(&self, project_id: &str, cli: CliAgentId) -> bool {
        self.projects
            .iter()
            .any(|(id, project)| id != project_id && project.is_cli_logged_in(cli))
    }

    pub fn is_vm_running(&self, project_id: &str) -> bool {
        self.projects
            .get(project_id)
            .is_some_and(ProjectPersonalAgent::is_vm_running)
    }

    /// One sentence for a send that has to wait on `cli` (the status row's
    /// words, so both say the same thing).
    pub fn readiness_notice(&self, project_id: &str, cli: CliAgentId, computer: &str) -> String {
        super::status::cloud_status_row_for(self, project_id, cli, computer, true)
            .map(|row| match row.hint {
                Some(hint) => format!("{} · {hint}", row.text),
                None => row.text,
            })
            .unwrap_or_default()
    }

    /// Records a running computer and what it reported (tests, previews).
    pub fn seed_running(
        &mut self,
        project_id: &str,
        wb: PersonalAgentWorkbench,
        agents: Vec<DiscoveredCloudCliAgent>,
    ) {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.vm_state = PersonalVmState::Running(wb);
        entry.apply_discovered_agents(agents);
    }

    /// Reads whether the computer runs (no wake); when it already does,
    /// lists its CLIs.
    pub fn probe_status(&mut self, project_id: &str, access: Option<Access>) -> Step {
        let (should_probe, should_discover) = match self.projects.get(project_id) {
            Some(state) => {
                let probe = matches!(
                    state.vm_state,
                    PersonalVmState::Unchecked | PersonalVmState::Error(_)
                );
                let discover =
                    !probe && state.is_vm_running() && !state.discovered && !state.discovering;
                (probe, discover)
            }
            None => (true, false),
        };
        if should_discover {
            return self.refresh_agents(project_id, access);
        }
        if !should_probe {
            return Step::default();
        }
        let Some(access) = access else {
            return Step::default();
        };
        let state = self.projects.entry(project_id.to_owned()).or_default();
        state.vm_state = PersonalVmState::Checking;
        state.last_error = None;
        Step::job(
            project_id,
            Work::Probe {
                client: access.client,
            },
        )
    }

    /// Wakes the computer if it sleeps and lists its CLIs with their
    /// models. Safe to call again; it never runs twice at once.
    pub fn ensure_ready(&mut self, project_id: &str, access: Option<Access>) -> Step {
        if let Some(entry) = self.projects.get(project_id) {
            if matches!(
                entry.vm_state,
                PersonalVmState::Unsupported | PersonalVmState::Waking
            ) {
                return Step::default();
            }
            if entry.is_vm_running() {
                if !entry.discovered && !entry.discovering {
                    return self.refresh_agents(project_id, access);
                }
                return Step::default();
            }
        }
        let Some(access) = access else {
            return Step::default();
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.vm_state = PersonalVmState::Waking;
        entry.wake_started_at = Some(Instant::now());
        *entry.wake_phase.lock().unwrap() = Some("queued".into());
        entry.last_error = None;
        Step::job(
            project_id,
            Work::Wake {
                access,
                phase: entry.wake_phase.clone(),
                pace: self.pace,
            },
        )
    }

    /// Lists the running computer's CLIs again (waking it if it paused).
    pub fn refresh_agents(&mut self, project_id: &str, access: Option<Access>) -> Step {
        if self.projects.get(project_id).is_some_and(|e| e.discovering) {
            return Step::default();
        }
        let Some(access) = access else {
            return Step::default();
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.discovering = true;
        entry.last_error = None;
        Step::job(
            project_id,
            Work::Refresh {
                access,
                pace: self.pace,
            },
        )
    }

    /// Chooses the computer's Agent: `None` is the hosted PuppyOne Agent,
    /// `Some(cli)` the person's own CLI, whose computer starts getting ready.
    pub fn select_agent(
        &mut self,
        project_id: &str,
        agent: Option<CliAgentId>,
        access: Option<Access>,
    ) -> Step {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.selected_agent = agent;
        entry.last_error = None;
        if entry.sign_in_requested.is_some() && entry.sign_in_requested != agent {
            entry.sign_in_requested = None;
        }
        // A sign-in still waiting for another CLI stops once the person
        // moves on.
        if entry
            .auth_in_flight
            .as_ref()
            .is_some_and(|active| Some(active.cli) != agent)
        {
            self.cancel_sign_in(project_id);
        }
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        let needs_wake = agent.is_some()
            && !matches!(
                entry.vm_state,
                PersonalVmState::Running(_)
                    | PersonalVmState::Waking
                    | PersonalVmState::Unsupported
            );
        let needs_discover =
            agent.is_some() && entry.is_vm_running() && !entry.discovered && !entry.discovering;
        if needs_wake {
            self.ensure_ready(project_id, access)
        } else if needs_discover {
            self.refresh_agents(project_id, access)
        } else if agent.is_some() {
            self.maybe_install_or_update(project_id, access)
        } else {
            Step::default()
        }
    }

    /// Installs the chosen CLI once when the computer offers but lacks it,
    /// or quietly reinstalls it when its version is behind the catalog's
    /// (never touching its credentials in `/home/node`).
    fn maybe_install_or_update(&mut self, project_id: &str, access: Option<Access>) -> Step {
        if access.is_none() {
            return Step::default();
        }
        let action = self.projects.get(project_id).and_then(|entry| {
            let cli = entry.selected_agent?;
            if entry.installing.is_some() || !entry.is_vm_running() {
                return None;
            }
            let discovered = entry.discovered_cli(cli)?;
            if !discovered.installable {
                return None;
            }
            if !discovered.installed && !entry.auto_installed.contains(&cli) {
                return Some((cli, false));
            }
            if discovered.needs_version_update() && !entry.auto_updated.contains(&cli) {
                return Some((cli, true));
            }
            None
        });
        let Some((cli, is_update)) = action else {
            return Step::default();
        };
        if let Some(entry) = self.projects.get_mut(project_id) {
            if is_update {
                entry.auto_updated.insert(cli);
            } else {
                entry.auto_installed.insert(cli);
            }
        }
        self.install_cli(project_id, cli, access)
    }

    /// Picks a model or reasoning effort for the computer's chosen CLI.
    pub fn select_control(&mut self, project_id: &str, id: AgentSessionControlId, value: String) {
        let Some(cli) = self
            .projects
            .get(project_id)
            .and_then(|entry| entry.selected_agent)
        else {
            return;
        };
        self.select_control_for_cli(project_id, cli, id, value);
    }

    /// Picks a model or reasoning effort for `cli`, even when another chat
    /// switched the computer's picker to a different CLI.
    pub fn select_control_for_cli(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        id: AgentSessionControlId,
        value: String,
    ) {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        match id {
            AgentSessionControlId::Model => {
                entry.selected_models.insert(cli, value);
            }
            AgentSessionControlId::Effort => {
                if let Some(effort) = reasoning_effort_from_str(&value) {
                    entry.selected_efforts.insert(cli, effort);
                }
            }
            AgentSessionControlId::Mode => {}
        }
    }

    /// Installs the catalog's version of `cli` into `/home/node/.local` on
    /// the person's own computer.
    pub fn install_cli(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        access: Option<Access>,
    ) -> Step {
        let Some(access) = access else {
            return Step::default();
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if entry.installing.is_some() {
            return Step::default();
        }
        entry.installing = Some(cli);
        entry.install_started_at = Some(Instant::now());
        entry.last_error = None;
        Step::job(
            project_id,
            Work::Install {
                client: access.client,
                cli,
                pace: self.pace,
            },
        )
    }

    /// Starts signing `cli` in with `method` (a device code or the browser
    /// round trip), waking the computer first when it sleeps.
    pub fn start_sign_in(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        method: CloudCliAuthMethod,
        access: Option<Access>,
    ) -> Step {
        let Some(access) = access else {
            return Step::default();
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if let Some(prev) = entry.auth_in_flight.take() {
            prev.cancel.cancel();
        }
        let cancel = Cancellation::default();
        let vm_running = entry.is_vm_running();
        entry.auth_in_flight = Some(ActiveOAuthFlow {
            cli,
            method,
            cancel: cancel.clone(),
            auth_url: None,
            user_code: None,
        });
        entry.last_error = None;
        Step::job(
            project_id,
            Work::SignInStart {
                client: access.client,
                cli,
                method,
                vm_running,
                cancel,
                pace: self.pace,
            },
        )
    }

    /// Stops a sign-in on the way (its relay or code poll) and drops the
    /// person's sign-in request.
    pub fn cancel_sign_in(&mut self, project_id: &str) {
        if let Some(entry) = self.projects.get_mut(project_id) {
            entry.sign_in_requested = None;
            if let Some(active) = entry.auth_in_flight.take() {
                active.cancel.cancel();
            }
        }
    }

    /// Signs `cli` out and removes its credentials on the person's own
    /// computer only (never on the device they use).
    pub fn logout_cli(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        access: Option<Access>,
    ) -> Step {
        let Some(access) = access else {
            return Step::default();
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if entry.logging_out == Some(cli) {
            return Step::default();
        }
        if let Some(active) = entry.auth_in_flight.take() {
            active.cancel.cancel();
        }
        entry.logging_out = Some(cli);
        entry.last_error = None;
        Step::job(
            project_id,
            Work::Logout {
                client: access.client,
                cli,
            },
        )
    }

    /// The person asked to use `cli` on this computer: wake, install, then
    /// sign in. While a sign-in already waits on the browser, opens its page
    /// again instead of starting over.
    pub fn request_sign_in(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        access: Option<Access>,
    ) -> Step {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if entry
            .auth_in_flight
            .as_ref()
            .is_some_and(|active| active.cli == cli)
        {
            return self.reopen_sign_in_page(project_id);
        }
        entry.sign_in_requested = Some(cli);
        entry.last_error = None;
        if matches!(entry.vm_state, PersonalVmState::Error(_)) {
            entry.vm_state = PersonalVmState::Idle;
        }
        self.advance_setup(project_id, access)
    }

    /// Opens the waiting sign-in page again (the person closed it) and puts
    /// its one-time code back on the clipboard.
    pub fn reopen_sign_in_page(&mut self, project_id: &str) -> Step {
        let Some(active) = self
            .projects
            .get(project_id)
            .and_then(|entry| entry.auth_in_flight.clone())
        else {
            return Step::default();
        };
        let step = Step {
            jobs: Vec::new(),
            copy: active
                .user_code
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_owned),
        };
        if let Some(url) = active
            .auth_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            && let Err(err) = (self.opener)(url)
            && let Some(entry) = self.projects.get_mut(project_id)
        {
            entry.last_error = Some(format_oauth_error(OAuthFlowError::BrowserOpen(err)));
        }
        step
    }

    /// The status row's Retry: asks for the sign-in again when the CLI is
    /// not signed in, else reads the computer again.
    pub fn retry_setup(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        access: Option<Access>,
    ) -> Step {
        let signed_in = self
            .projects
            .get(project_id)
            .is_some_and(|entry| entry.is_cli_logged_in(cli));
        if signed_in {
            if let Some(entry) = self.projects.get_mut(project_id) {
                entry.last_error = None;
            }
            return if self.is_vm_running(project_id) {
                self.refresh_agents(project_id, access)
            } else {
                self.ensure_ready(project_id, access)
            };
        }
        self.request_sign_in(project_id, cli, access)
    }

    /// Takes the next step toward a signed-in `sign_in_requested` CLI, if
    /// any. Safe after every change; does nothing while a step still runs.
    /// Drops the intent once signed in, or on any failure, so a later
    /// refresh never opens a sign-in page on its own.
    fn advance_setup(&mut self, project_id: &str, access: Option<Access>) -> Step {
        enum Next {
            Done,
            Wait,
            Wake,
            Discover,
            Install(CliAgentId),
            SignIn(CliAgentId),
        }
        let next = match self.projects.get(project_id) {
            None => Next::Done,
            Some(entry) => match entry.sign_in_requested {
                None => Next::Done,
                Some(cli) => {
                    let discovered = entry.discovered_cli(cli);
                    if discovered.is_some_and(|a| a.is_logged_in()) || entry.last_error.is_some() {
                        Next::Done
                    } else if entry.auth_in_flight.is_some()
                        || entry.installing.is_some()
                        || entry.logging_out.is_some()
                        || entry.is_busy_loading()
                    {
                        Next::Wait
                    } else if matches!(entry.vm_state, PersonalVmState::Unsupported) {
                        Next::Done
                    } else if !entry.is_vm_running() {
                        Next::Wake
                    } else {
                        match discovered {
                            None if !entry.discovered => Next::Discover,
                            None => Next::Done,
                            Some(agent) if !agent.installed && agent.installable => {
                                Next::Install(cli)
                            }
                            Some(agent) if !agent.installed => Next::Done,
                            Some(agent) if agent.is_auth_unknown() => Next::Discover,
                            Some(_) => Next::SignIn(cli),
                        }
                    }
                }
            },
        };
        match next {
            Next::Done => {
                if let Some(entry) = self.projects.get_mut(project_id) {
                    entry.sign_in_requested = None;
                }
                Step::default()
            }
            Next::Wait => Step::default(),
            Next::Wake => self.ensure_ready(project_id, access),
            Next::Discover => self.refresh_agents(project_id, access),
            Next::Install(cli) => self.install_cli(project_id, cli, access),
            Next::SignIn(cli) => {
                let method = preferred_auth_method(
                    cli,
                    self.projects
                        .get(project_id)
                        .and_then(|entry| entry.discovered_cli(cli)),
                );
                if !self.allow_loopback && method == CloudCliAuthMethod::Loopback {
                    if let Some(entry) = self.projects.get_mut(project_id) {
                        entry.last_error = Some(format_oauth_error(
                            OAuthFlowError::UnsupportedMode("loopback".into()),
                        ));
                        entry.sign_in_requested = None;
                    }
                    return Step::default();
                }
                self.start_sign_in(project_id, cli, method, access)
            }
        }
    }

    /// Takes in a finished job and decides what comes next.
    pub fn finish(&mut self, done: Done, access: Option<Access>) -> Step {
        let project = done.project;
        match done.outcome {
            Outcome::Probe(result) => self.finish_probe(&project, result, access),
            Outcome::Wake(result) => self.finish_wake(&project, result, access),
            Outcome::Refresh(result) => self.finish_refresh(&project, result, access),
            Outcome::Install(result) => self.finish_install(&project, result, access),
            Outcome::SignInStart {
                client,
                cli,
                cancel,
                result,
            } => self.finish_sign_in_start(&project, client, cli, cancel, result),
            Outcome::SignInFinish { cli, result } => {
                self.finish_sign_in(&project, cli, result, access)
            }
            Outcome::Logout { cli, result } => {
                self.finish_logout(&project, cli, result);
                Step::default()
            }
        }
    }

    fn finish_probe(
        &mut self,
        project: &str,
        result: Result<Option<PersonalAgentWorkbench>, ServiceError>,
        access: Option<Access>,
    ) -> Step {
        let entry = self.projects.entry(project.to_owned()).or_default();
        if !matches!(entry.vm_state, PersonalVmState::Checking) {
            return Step::default();
        }
        let mut should_discover = false;
        let mut should_resume_wake = false;
        match result {
            Ok(Some(wb)) if wb.is_running() => {
                entry.vm_state = PersonalVmState::Running(wb);
                should_discover = true;
            }
            Ok(Some(wb)) if wb.is_waking() => {
                entry.vm_state = PersonalVmState::Idle;
                should_resume_wake = true;
            }
            Ok(_) => {
                entry.vm_state = PersonalVmState::Idle;
            }
            Err(err) if Client::is_route_missing(&err) => {
                entry.vm_state = PersonalVmState::Unsupported;
                entry.selected_agent = None;
            }
            Err(err) => {
                entry.vm_state = PersonalVmState::Error(format_api_error(err));
            }
        }
        if should_discover {
            self.refresh_agents(project, access)
        } else if should_resume_wake {
            self.ensure_ready(project, access)
        } else {
            Step::default()
        }
    }

    fn finish_wake(
        &mut self,
        project: &str,
        result: Result<(PersonalAgentWorkbench, Vec<DiscoveredCloudCliAgent>), WakeError>,
        access: Option<Access>,
    ) -> Step {
        let entry = self.projects.entry(project.to_owned()).or_default();
        entry.discovering = false;
        entry.wake_started_at = None;
        *entry.wake_phase.lock().unwrap() = None;
        let mut step = Step::default();
        match result {
            Ok((wb, agents)) => {
                entry.vm_state = PersonalVmState::Running(wb);
                entry.apply_discovered_agents(agents);
                entry.last_error = None;
                step = self.maybe_install_or_update(project, access.clone());
            }
            Err(WakeError::Api(err)) if Client::is_route_missing(&err) => {
                entry.vm_state = PersonalVmState::Unsupported;
                entry.selected_agent = None;
            }
            Err(err) => {
                let msg = format_wake_error(err);
                entry.vm_state = PersonalVmState::Error(msg.clone());
                entry.last_error = Some(msg);
            }
        }
        step.and(self.advance_setup(project, access))
    }

    fn finish_refresh(
        &mut self,
        project: &str,
        result: Woken<Vec<DiscoveredCloudCliAgent>>,
        access: Option<Access>,
    ) -> Step {
        let entry = self.projects.entry(project.to_owned()).or_default();
        entry.discovering = false;
        let mut step = Step::default();
        match result {
            Ok((woken, agents)) => {
                if let Some(wb) = woken {
                    entry.vm_state = PersonalVmState::Running(wb);
                }
                entry.apply_discovered_agents(agents);
                entry.last_error = None;
                step = self.maybe_install_or_update(project, access.clone());
            }
            Err(WakeError::Api(err)) if Client::is_route_missing(&err) => {
                entry.vm_state = PersonalVmState::Unsupported;
                entry.selected_agent = None;
            }
            Err(err) => {
                let msg = format_wake_error(err);
                if !entry.is_vm_running() {
                    entry.vm_state = PersonalVmState::Error(msg.clone());
                }
                entry.last_error = Some(msg);
            }
        }
        step.and(self.advance_setup(project, access))
    }

    fn finish_install(
        &mut self,
        project: &str,
        result: Woken<DiscoveredCloudCliAgent>,
        access: Option<Access>,
    ) -> Step {
        let entry = self.projects.entry(project.to_owned()).or_default();
        entry.installing = None;
        entry.install_started_at = None;
        match result {
            Ok((woken, installed_agent)) => {
                if let Some(wb) = woken {
                    entry.vm_state = PersonalVmState::Running(wb);
                }
                if let Some(existing) = entry.agents.iter_mut().find(|a| a.id == installed_agent.id)
                {
                    *existing = installed_agent;
                } else {
                    entry.agents.push(installed_agent);
                }
                entry.discovered = true;
                entry.last_error = None;
                return self.refresh_agents(project, access);
            }
            Err(err) => {
                if matches!(&err, WakeError::Api(api) if is_not_running_conflict(api)) {
                    entry.vm_state = PersonalVmState::Idle;
                }
                entry.last_error = Some(format_wake_error(err));
            }
        }
        self.advance_setup(project, access)
    }

    fn finish_sign_in_start(
        &mut self,
        project: &str,
        client: Client,
        cli: CliAgentId,
        cancel: Cancellation,
        result: Result<(Option<PersonalAgentWorkbench>, CloudCliAuthStart), OAuthFlowError>,
    ) -> Step {
        let entry = self.projects.entry(project.to_owned()).or_default();
        let (woken, start) = match result {
            Ok(pair) => pair,
            Err(err) => {
                if entry
                    .auth_in_flight
                    .as_ref()
                    .is_some_and(|active| active.cli == cli)
                {
                    entry.auth_in_flight = None;
                }
                if !matches!(err, OAuthFlowError::Relay(LoopbackRelayError::Cancelled)) {
                    if matches!(&err, OAuthFlowError::Api(api) if is_not_running_conflict(api)) {
                        entry.vm_state = PersonalVmState::Idle;
                    }
                    entry.last_error = Some(format_oauth_error(err));
                }
                entry.sign_in_requested = None;
                return Step::default();
            }
        };
        let device_code = start.mode == "device_code"
            && start
                .user_code
                .as_deref()
                .is_some_and(|c| !c.trim().is_empty());

        // Show the live challenge (the one-time code and its page) at once
        // and open the page.
        if let Some(wb) = woken {
            entry.vm_state = PersonalVmState::Running(wb);
        }
        if let Some(active) = entry.auth_in_flight.as_mut()
            && active.cli == cli
        {
            active.auth_url = start.auth_url.clone();
            active.user_code = start.user_code.clone();
        }
        if !device_code && !self.allow_loopback {
            if entry
                .auth_in_flight
                .as_ref()
                .is_some_and(|active| active.cli == cli)
            {
                entry.auth_in_flight = None;
            }
            entry.last_error = Some(format_oauth_error(OAuthFlowError::UnsupportedMode(
                start.mode,
            )));
            entry.sign_in_requested = None;
            return Step::default();
        }
        let mut step = Step::default();
        if device_code {
            step.copy = start
                .user_code
                .as_deref()
                .filter(|c| !c.trim().is_empty())
                .map(str::to_owned);
            if let Some(url) = start.auth_url.as_deref().filter(|u| !u.trim().is_empty())
                && let Err(err) = (self.opener)(url)
            {
                let entry = self.projects.entry(project.to_owned()).or_default();
                if entry
                    .auth_in_flight
                    .as_ref()
                    .is_some_and(|active| active.cli == cli)
                {
                    entry.auth_in_flight = None;
                }
                entry.last_error = Some(format_oauth_error(OAuthFlowError::BrowserOpen(err)));
                entry.sign_in_requested = None;
                return step;
            }
        }
        step.jobs.push(Job {
            project: project.to_owned(),
            work: Work::SignInFinish {
                client,
                cli,
                start,
                device_code,
                cancel,
                opener: self.opener.clone(),
                pace: self.pace,
            },
        });
        step
    }

    fn finish_sign_in(
        &mut self,
        project: &str,
        cli: CliAgentId,
        result: Result<bool, OAuthFlowError>,
        access: Option<Access>,
    ) -> Step {
        let entry = self.projects.entry(project.to_owned()).or_default();
        let still_matching = entry
            .auth_in_flight
            .as_ref()
            .is_some_and(|active| active.cli == cli);
        if still_matching {
            entry.auth_in_flight = None;
        }
        match result {
            Ok(true) => {
                entry.last_error = None;
                return self.refresh_agents(project, access);
            }
            Ok(false) => {
                entry.last_error =
                    Some(t("cloud.agentCompute.error.authStillLoggedOut").to_owned());
            }
            Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled)) => {
                // Cancelled or replaced by a newer sign-in; nothing to say.
            }
            Err(err) => {
                if matches!(&err, OAuthFlowError::Api(api) if is_not_running_conflict(api)) {
                    entry.vm_state = PersonalVmState::Idle;
                }
                entry.last_error = Some(format_oauth_error(err));
            }
        }
        if still_matching {
            entry.sign_in_requested = None;
        }
        Step::default()
    }

    fn finish_logout(
        &mut self,
        project: &str,
        cli: CliAgentId,
        result: Result<CloudCliAuthLogout, ServiceError>,
    ) {
        let entry = self.projects.entry(project.to_owned()).or_default();
        if entry.logging_out == Some(cli) {
            entry.logging_out = None;
        }
        match result {
            Ok(done) if done.is_logged_out() => {
                entry.last_error = None;
                entry.selected_models.remove(&cli);
                if let Some(agent) = entry.agents.iter_mut().find(|a| a.id == cli.as_str()) {
                    agent.auth_state = if done.auth_state.is_empty() {
                        "needs_auth".to_owned()
                    } else {
                        done.auth_state
                    };
                    agent.account = None;
                    agent.models.clear();
                }
            }
            Ok(_) => {
                entry.last_error =
                    Some(t("cloud.agentCompute.error.logoutStillSignedIn").to_owned());
            }
            Err(err) => {
                entry.last_error = Some(format_api_error(err));
            }
        }
    }
}

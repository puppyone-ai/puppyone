//! Engine-free client facade for local Agent installation discovery and
//! terminal launch resolution (Step 19).
//!
//! Desktop UI modules depend strictly on the plain DTOs and port handles here
//! (zero `po-agent` or `po-providers` linkage); the desktop composition root
//! registers the real Host-backed factories once at startup.
use crate::agent::agent_error::AgentResult;
use crate::agent::contract::local_installation::Installation;
use crate::platform::local_agent_setup::Observation;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// Discovery status of one local Agent installation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallationStatus {
    Found,
    NotFound,
    Failed,
}

/// Verified executable candidate for a discovered local Agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallationCandidate {
    pub executable_path: String,
}

/// Outcome of probing one product's local CLI installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallationResult {
    agent_id: String,
    status: InstallationStatus,
    reason_code: Option<String>,
    candidate: Option<InstallationCandidate>,
}

impl InstallationResult {
    pub fn new(
        agent_id: impl Into<String>,
        status: InstallationStatus,
        reason_code: Option<String>,
        candidate: Option<InstallationCandidate>,
    ) -> Self {
        Self {
            agent_id: agent_id.into(),
            status,
            reason_code,
            candidate,
        }
    }

    pub fn agent_id(&self) -> &str {
        &self.agent_id
    }

    pub fn status(&self) -> InstallationStatus {
        self.status
    }

    pub fn reason_code(&self) -> Option<&str> {
        self.reason_code.as_deref()
    }

    pub fn candidate(&self) -> Option<&InstallationCandidate> {
        self.candidate.as_ref()
    }
}

/// Incremental discovery progress event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallationProgress {
    generation: u64,
    completed_agent_count: usize,
    candidates: BTreeMap<String, InstallationCandidate>,
}

impl InstallationProgress {
    pub fn new(
        generation: u64,
        completed_agent_count: usize,
        candidates: BTreeMap<String, InstallationCandidate>,
    ) -> Self {
        Self {
            generation,
            completed_agent_count,
            candidates,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn completed_agent_count(&self) -> usize {
        self.completed_agent_count
    }

    pub fn candidate(&self, id: &str) -> Option<&InstallationCandidate> {
        self.candidates.get(id)
    }
}

/// Completed local installation discovery snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallationSnapshot {
    generation: u64,
    results: Vec<InstallationResult>,
}

impl InstallationSnapshot {
    pub fn new(generation: u64, results: Vec<InstallationResult>) -> Self {
        Self {
            generation,
            results,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn results(&self) -> &[InstallationResult] {
        &self.results
    }

    pub fn candidate(&self, id: &str) -> Option<&InstallationCandidate> {
        self.results
            .iter()
            .find(|r| r.agent_id == id)
            .and_then(|r| r.candidate.as_ref())
    }
}

/// Event streamed by [`InstallationHostPort`].
pub enum InstallationEvent {
    Progress(Arc<InstallationProgress>),
    Completed {
        request: u64,
        result: AgentResult<Arc<InstallationSnapshot>>,
    },
    Unavailable,
}

/// Abstract handle driving local installation scans off the UI thread.
pub trait InstallationHostPort: Send + Sync {
    fn discover(&self, request_id: u64, refresh: bool) -> bool;
    fn close(&self);
}

/// Single-product consent-time observation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallationObservation {
    Found { executable_path: String },
    NotFound,
    Failed { reason_code: Option<String> },
}

/// Discovered local Agent inventory projected for launcher & settings UI.
#[derive(Clone, Debug)]
pub struct Inventory {
    pub installations: Vec<Installation>,
    pub observations: Vec<Observation>,
}

/// Resolved launch parameters for opening a local Agent CLI inside a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalAgentLaunch {
    pub executable_path: String,
    pub args: Vec<String>,
    pub display_name: String,
    pub environment: BTreeMap<String, String>,
}

impl TerminalAgentLaunch {
    pub fn into_shell_agent(self) -> crate::platform::terminal::shell::AgentCommand {
        crate::platform::terminal::shell::AgentCommand {
            executable_path: self.executable_path,
            args: self.args,
            display_name: Some(self.display_name),
            path_entries: vec![],
            environment: Some(self.environment),
        }
    }

    pub fn into_command(self) -> crate::platform::terminal::LaunchCommand {
        crate::platform::terminal::LaunchCommand {
            executable: self.executable_path.into(),
            arguments: self.args,
            environment: self.environment.into_iter().collect(),
        }
    }
}

/// Factory creating the production installation discovery host.
pub type StartInstallationDiscovery = fn() -> (
    Box<dyn InstallationHostPort>,
    tokio::sync::mpsc::UnboundedReceiver<InstallationEvent>,
);
/// One-shot synchronous resolver for activation consent checks.
pub type ResolveInstallationNow = fn(&str) -> Result<InstallationObservation, String>;
/// One-shot synchronous resolver for launching a local Agent CLI in a terminal.
pub type ResolveTerminalLaunchNow = fn(&str) -> Result<TerminalAgentLaunch, String>;

static START_DISCOVERY: OnceLock<StartInstallationDiscovery> = OnceLock::new();
static RESOLVE_INSTALLATION: OnceLock<ResolveInstallationNow> = OnceLock::new();
static RESOLVE_TERMINAL_LAUNCH: OnceLock<ResolveTerminalLaunchNow> = OnceLock::new();

pub fn register_installation_discovery(factory: StartInstallationDiscovery) {
    let _ = START_DISCOVERY.set(factory);
}

pub fn register_installation_resolver(resolver: ResolveInstallationNow) {
    let _ = RESOLVE_INSTALLATION.set(resolver);
}

pub fn register_terminal_launch_resolver(resolver: ResolveTerminalLaunchNow) {
    let _ = RESOLVE_TERMINAL_LAUNCH.set(resolver);
}

struct UnavailableDiscoveryHost;
impl InstallationHostPort for UnavailableDiscoveryHost {
    fn discover(&self, _request_id: u64, _refresh: bool) -> bool {
        false
    }
    fn close(&self) {}
}

/// Starts local installation discovery via the registered composition-root
/// factory (returns an unavailable handle if none was registered).
pub fn start_installation_discovery() -> (
    Box<dyn InstallationHostPort>,
    tokio::sync::mpsc::UnboundedReceiver<InstallationEvent>,
) {
    if let Some(factory) = START_DISCOVERY.get() {
        factory()
    } else {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let _ = tx.send(InstallationEvent::Unavailable);
        (Box::new(UnavailableDiscoveryHost), rx)
    }
}

/// Resolves whether local Agent `id` is currently installed on this computer.
pub fn resolve_installation_now(id: &str) -> Result<InstallationObservation, String> {
    match RESOLVE_INSTALLATION.get() {
        Some(resolver) => resolver(id),
        None => Err("Local agent installation resolver is not registered.".into()),
    }
}

/// Resolves launch command & environment for starting local Agent `id` in a
/// desktop terminal tab.
pub fn resolve_terminal_launch_now(id: &str) -> Result<TerminalAgentLaunch, String> {
    match RESOLVE_TERMINAL_LAUNCH.get() {
        Some(resolver) => resolver(id),
        None => Err("Local terminal launch resolver is not registered.".into()),
    }
}

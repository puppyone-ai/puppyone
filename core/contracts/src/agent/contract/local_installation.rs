//! Pure-contract local CLI installation metadata and registry.
//!
//! Holds the data types (`Installation`, `LocalAgent`, `Locator`) and the
//! process-wide `OnceLock` catalog so clients can display local Agent recipes
//! and installations without linking `po-agent` or `po-providers`.
use super::runtime::Runtime;
use std::path::PathBuf;
use std::sync::OnceLock;

/// One local Agent entry shown in pickers and Settings.
#[derive(Clone, Debug)]
pub struct Installation {
    pub runtime: Runtime,
    /// Local agent id (`claude`, `workbuddy-china`, …) or `puppyone-agent`.
    pub id: &'static str,
    pub label: String,
    pub executable: PathBuf,
    pub chat: bool,
}

impl Installation {
    pub fn bundled(&self) -> bool {
        self.runtime == Runtime::PUPPYONE
    }
}

pub const BUILT_IN_AGENT_ID: &str = "puppyone-agent";
/// `BUILT_IN_AGENT_CREATION_RECIPE.label`.
pub const BUILT_IN_AGENT_LABEL: &str = "Built-in Agent";

/// Where a product's CLI is found.
#[derive(Clone, Copy, Debug)]
pub enum Locator {
    /// Executable names searched on the user's PATH and known install dirs.
    Path(&'static [&'static str]),
    /// macOS app bundles with an embedded CLI, plus an explicit override.
    AppBundle {
        app: &'static str,
        cli: &'static [&'static str],
        override_env: &'static str,
    },
}

/// One user-installed chat product, declared in its own product folder and
/// registered by the composition root.
#[derive(Clone, Copy, Debug)]
pub struct LocalAgent {
    pub id: &'static str,
    pub label: &'static str,
    pub runtime: Runtime,
    pub locator: Locator,
}

static DEFAULT_LOADER: OnceLock<fn() -> Vec<LocalAgent>> = OnceLock::new();
static ENSURE_LOCAL_AGENTS: OnceLock<fn()> = OnceLock::new();

/// Optional bootstrap hook installed by `po-agent` so `local_agents()` triggers
/// full engine registration when linked.
pub fn register_default_local_agents_ensure(ensure: fn()) {
    let _ = ENSURE_LOCAL_AGENTS.set(ensure);
}

/// Installs the composition root's list of local chat products.
pub fn install_default_local_agent_loader(loader: fn() -> Vec<LocalAgent>) {
    let _ = DEFAULT_LOADER.set(loader);
}

/// User-installed chat products, sorted by English label
/// (`LOCAL_AGENT_CHAT_RECIPES`). Fixed once the composition root has run.
pub fn local_agents() -> &'static [LocalAgent] {
    static AGENTS: OnceLock<Vec<LocalAgent>> = OnceLock::new();
    AGENTS.get_or_init(|| {
        if let Some(ensure) = ENSURE_LOCAL_AGENTS.get() {
            ensure();
        }
        let mut agents = DEFAULT_LOADER.get().map(|load| load()).unwrap_or_default();
        agents.sort_by_key(|agent| agent.label.to_lowercase());
        agents
    })
}

/// The runtime of a local Agent id (`claude`, `opencode`, …).
pub fn runtime_for(id: &str) -> Option<Runtime> {
    local_agents()
        .iter()
        .find(|a| a.id == id)
        .map(|a| a.runtime)
}

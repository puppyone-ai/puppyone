//! Local Agent setup: official setup guides, suggestions from installed
//! companion apps, and activation (installing an Agent's CLI where the
//! product has a reviewed recipe).
//!
//! Ports `electron/main/local-agent-catalog` (the trusted declarations),
//! `local-agent-installation/setup` (registry, advisor, companion presence)
//! and `local-agent-activation` (recipes, service, journal, installer).
pub mod activation;
pub mod companion;
pub mod installer;

/// `strategy` of a setup capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    ExternalCli,
    AppBundledRuntime,
    CompanionManagedRuntime,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    Chat,
    Terminal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Sha256,
    Sha512,
}
/// A reviewed, platform-qualified CLI artifact (`recipes/*.mjs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub setup_id: &'static str,
    pub version: &'static str,
    /// The stable entry point under `current/` (`codex`, `cursor-agent`).
    pub entry: &'static str,
    /// The executable inside the unpacked archive.
    pub binary: String,
    pub url: String,
    pub algorithm: Algorithm,
    /// The digest, base64 as in the product.
    pub digest: &'static str,
}

/// One setup route (`createSetupRegistry` over `defaultLocalAgentCatalog`).
#[derive(Clone, Copy, Debug)]
pub struct Route {
    /// The setup id, which is also the installation id.
    pub id: &'static str,
    pub display_name: &'static str,
    pub publisher: &'static str,
    pub guide_url: &'static str,
    pub platforms: &'static [&'static str],
    pub strategy: Strategy,
    /// A Chat runtime exists (`runtimeId`).
    pub chat: bool,
    /// A terminal recipe exists (`terminalRecipeId`).
    pub terminal: bool,
    /// Sort order in terminal launcher lists (lower appears earlier).
    pub terminal_sort_order: u16,
    /// The companion app's bundle identifier.
    pub companion: Option<&'static str>,
    pub recipe: fn(&str, &str) -> Option<Recipe>,
    /// A translation key for a note shown while setting the product up for
    /// Chat (what Chat needs beyond the CLI itself).
    pub chat_note_key: Option<&'static str>,
}
impl Route {
    /// `supportsSetupSurface`.
    pub fn supports(&self, surface: Surface) -> bool {
        match surface {
            Surface::Chat => self.chat,
            Surface::Terminal => self.terminal,
        }
    }
    /// `localAgentCapabilities(...).recipe`.
    pub fn recipe(&self, platform: &str, arch: &str) -> Option<Recipe> {
        self.platforms
            .contains(&platform)
            .then(|| (self.recipe)(platform, arch))
            .flatten()
    }
}
/// Default recipe factory for guided-only setup routes.
pub fn guided(_: &str, _: &str) -> Option<Recipe> {
    None
}
/// All desktop platforms supported by standard cross-platform external CLIs.
pub const ALL_PLATFORMS: &[&str] = &["darwin", "linux", "win32"];

static REGISTERED_ROUTES: std::sync::RwLock<Vec<Route>> = std::sync::RwLock::new(Vec::new());
static DEFAULT_ROUTE_LOADER: std::sync::OnceLock<fn() -> Vec<Route>> = std::sync::OnceLock::new();

/// Installs the composition root's lazy loader for built-in setup routes.
pub fn install_default_route_loader(loader: fn() -> Vec<Route>) {
    let _ = DEFAULT_ROUTE_LOADER.set(loader);
}

fn ensure_routes_loaded() {
    let empty = REGISTERED_ROUTES
        .read()
        .map(|g| g.is_empty())
        .unwrap_or(true);
    if !empty {
        return;
    }
    if let Some(loader) = DEFAULT_ROUTE_LOADER.get() {
        let mut loaded = loader();
        loaded.sort_by_key(|r| r.display_name);
        if let Ok(mut guard) = REGISTERED_ROUTES.write()
            && guard.is_empty()
        {
            *guard = loaded;
        }
    }
}

/// Replaces the registered setup routes (sorted by `display_name`).
pub fn register_routes(mut routes: Vec<Route>) {
    routes.sort_by_key(|r| r.display_name);
    if let Ok(mut guard) = REGISTERED_ROUTES.write() {
        *guard = routes;
    }
}

/// Returns all registered setup routes, sorted by `display_name`.
pub fn routes() -> Vec<Route> {
    ensure_routes_loaded();
    REGISTERED_ROUTES
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn route(id: &str) -> Option<Route> {
    routes().into_iter().find(|r| r.id == id)
}
/// Node's `process.platform` for this build.
pub fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(windows) {
        "win32"
    } else {
        "linux"
    }
}
/// Node's `process.arch` for this build.
pub fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}
/// Registered setup IDs supporting Chat, sorted by display name.
pub fn chat_ids() -> Vec<&'static str> {
    routes()
        .into_iter()
        .filter(|r| r.chat)
        .map(|r| r.id)
        .collect()
}
/// Registered setup IDs supporting Terminal, sorted by `terminal_sort_order`.
pub fn terminal_ids() -> Vec<&'static str> {
    let mut list: Vec<Route> = routes().into_iter().filter(|r| r.terminal).collect();
    list.sort_by_key(|r| (r.terminal_sort_order, r.id));
    list.into_iter().map(|r| r.id).collect()
}

/// Installation observations preserve failures and missing evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservationStatus {
    Found,
    NotFound,
    Failed,
    Unknown,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservationFailure {
    EnvironmentUnavailable,
    ContextError,
    Product,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub id: String,
    pub status: ObservationStatus,
    pub failure: Option<ObservationFailure>,
}
impl Observation {
    pub fn new(id: &str, status: ObservationStatus) -> Self {
        Self {
            id: id.into(),
            status,
            failure: None,
        }
    }
}
/// A setup row never claims absence from failed or absent evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Found,
    NotFound,
    Unknown,
}
/// Completed fixture/legacy evidence; omitted IDs in an unfinished scan must
/// use an empty observation list instead of this helper.
pub fn completed_observations(found: &[&str]) -> Vec<Observation> {
    routes()
        .into_iter()
        .map(|r| {
            Observation::new(
                r.id,
                if found.contains(&r.id) {
                    ObservationStatus::Found
                } else {
                    ObservationStatus::NotFound
                },
            )
        })
        .collect()
}
/// `LocalAgentSetupEntry`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub setup_id: &'static str,
    pub display_name: &'static str,
    pub strategy: Strategy,
    pub status: Found,
    pub companion_present: bool,
    pub recommended: bool,
}
/// The renderer's narrowing of a setup inspection (`LocalAgentSetupRequest`).
pub struct Request<'a> {
    pub surface: Surface,
    pub eligible: &'a [&'a str],
    pub hidden: &'a [String],
    pub enabled: bool,
    pub dismissed: &'a [String],
    pub snoozed_until: &'a std::collections::BTreeMap<String, u64>,
}
/// `adviseSetup`: a pure projection. Missing evidence never becomes an
/// installation claim; a recommendation needs a missing CLI next to its
/// installed companion app.
pub fn advise(
    request: &Request,
    platform: &str,
    observations: &[Observation],
    companions: &[(&'static str, companion::Presence)],
    now: u64,
    suppressed: &std::collections::HashSet<String>,
) -> Vec<Entry> {
    let environment_healthy = !observations.iter().any(|o| {
        matches!(
            o.failure,
            Some(ObservationFailure::EnvironmentUnavailable | ObservationFailure::ContextError)
        )
    });
    routes()
        .into_iter()
        .filter(|r| {
            r.platforms.contains(&platform)
                && r.supports(request.surface)
                && request.eligible.contains(&r.id)
        })
        .map(|r| {
            let status = match observations.iter().find(|o| o.id == r.id).map(|o| o.status) {
                Some(ObservationStatus::Found) => Found::Found,
                Some(ObservationStatus::NotFound) if environment_healthy => Found::NotFound,
                _ => Found::Unknown,
            };
            let companion_present = r.companion.is_some()
                && companions
                    .iter()
                    .any(|(id, p)| *id == r.id && *p == companion::Presence::Present);
            let recommended = status == Found::NotFound
                && companion_present
                && request.enabled
                && !request.hidden.iter().any(|h| h == r.id)
                && !request.dismissed.iter().any(|d| d == r.id)
                && request
                    .snoozed_until
                    .get(r.id)
                    .is_none_or(|until| *until <= now)
                && !suppressed.contains(r.id);
            Entry {
                setup_id: r.id,
                display_name: r.display_name,
                strategy: r.strategy,
                status,
                companion_present,
                recommended,
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/unit/po_platform/local_agent_setup/tests.rs"]
mod unit_tests;

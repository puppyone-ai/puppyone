//! The Agent chat contribution's window state (`projectAgentControllers.ts`
//! and `lazy.ts`'s preparation): this window's Agent bridge, each open
//! project's controllers and History, and the routing every open chat
//! follows. The hosted Agent's chats are the Cloud feature's.
use crate::agent::contract::dto::RuntimeInspection;
use crate::agent::contract::protocol::RuntimeQuery;
#[cfg(any(test, feature = "dev-capture"))]
use crate::agent::host::agent_host::AgentHostHandle;
use crate::features::chat_session::{
    AgentRouting, CommitCloseFn, ConversationHistorySource, HistoryBrowser,
    HistoryTarget as AuxiliaryWorkbenchHistoryTarget, SeededSubmission, UnifiedChatConversation,
    UnifiedChatItem, parse_agent_chat_history_target,
};
use crate::agent::contract::session_port::AgentControllerPhase;
use crate::features::local_agents::hidden_agent_chat_runtime_ids;
use crate::features::session_ports::{
    AgentClient as _, AgentClientPort, AgentControllerRegistry, AgentHostClient,
    AgentSessionController, ConversationHistoryController, LocalHostSessionPort, UiRuntime,
    WindowUiRuntime, create_project_agent_client_provider,
};
use crate::features::settings::AgentRoutingPreferences;
use crate::features::settings::PreferencesStore;
use futures_util::future::LocalBoxFuture;
use gpui::{App, AppContext as _, Entity, WeakEntity, Window};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// This window's Agent bridge (the preload's `agent:*` API): its frames
/// arrive on the window's executor, and closing the window releases its
/// sessions and staged attachments on the host.
struct WindowAgent {
    link: WindowLink,
    #[cfg(any(test, feature = "dev-capture"))]
    window: u64,
    client: Rc<AgentHostClient>,
    runtime: Rc<dyn UiRuntime>,
}

/// Where this window's engine runs: in the PuppyOne Host process behind
/// the local Host socket, shared by every window, where turns outlive the
/// window; in this process only for tests and development captures.
enum WindowLink {
    #[cfg(any(test, feature = "dev-capture"))]
    InProcess(AgentHostHandle),
    Host(po_client::features::session_ports::local::HostConnection),
}

impl WindowAgent {
    fn authorize_roots(&self, roots: Vec<String>) {
        match &self.link {
            #[cfg(any(test, feature = "dev-capture"))]
            WindowLink::InProcess(handle) => handle.authorize_roots(self.window, roots),
            WindowLink::Host(connection) => connection.authorize_roots(roots),
        }
    }
}

impl Drop for WindowAgent {
    fn drop(&mut self) {
        match &self.link {
            #[cfg(any(test, feature = "dev-capture"))]
            WindowLink::InProcess(handle) => handle.close_window(self.window),
            WindowLink::Host(connection) => connection.close(),
        }
    }
}

/// This window's link to the engine: the Host's (a window never starts its
/// own), or this process's in tests and captures.
fn engine_link(
    window: u64,
    runtime: &Rc<dyn UiRuntime>,
    cx: &mut App,
) -> Result<(WindowLink, Rc<AgentHostClient>), String> {
    #[cfg(any(test, feature = "dev-capture"))]
    if crate::features::hosts::engine_in_process() {
        let handle = crate::features::session_ports::agent_host(cx)?;
        let client = AgentHostClient::connect(
            crate::features::session_ports::InProcessEngine(handle.clone()),
            window,
            runtime,
        );
        return Ok((WindowLink::InProcess(handle), client));
    }
    let connection = crate::features::hosts::connect_host_window(cx)?;
    let client = AgentHostClient::connect(connection.clone(), window, runtime);
    Ok((WindowLink::Host(connection), client))
}

/// `projectAgentControllers(project)`: one registry per open project, and
/// its `agent-history` resource.
struct ProjectAgents {
    registry: Rc<AgentControllerRegistry>,
    history: ConversationHistoryController,
}

impl Drop for ProjectAgents {
    fn drop(&mut self) {
        self.registry.dispose();
        self.history.dispose();
    }
}

/// A saved conversation being opened for a launcher tab
/// (`restoreAgentChatWorkbenchItem`): it becomes the tab's chat only once
/// its session opened.
pub struct SavedChat {
    root: PathBuf,
    registry: Rc<AgentControllerRegistry>,
    item: String,
    controller: AgentSessionController,
    opening: Option<LocalBoxFuture<'static, Result<(), OpenFailure>>>,
}

/// Why a saved chat did not open: the failure's `code` and `retryable`
/// (`recordCreationFailure`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenFailure {
    pub code: Option<String>,
    pub retryable: bool,
}

impl OpenFailure {
    /// `OPEN_FAILURE_MESSAGE_KEYS`: the message its code names, if any.
    pub fn message_key(&self) -> Option<&'static str> {
        Some(match self.code.as_deref()? {
            "SESSION_NOT_FOUND" => "agent.history.openError.sessionNotFound",
            "SOURCE_CHANGED" => "agent.history.openError.sourceChanged",
            "HISTORY_READ_FAILED" => "agent.history.openError.readFailed",
            "AUTH_REQUIRED" => "agent.history.openError.authRequired",
            "AUTH_EXPIRED" => "agent.history.openError.authExpired",
            "RUNTIME_UNAVAILABLE" => "agent.history.openError.runtimeUnavailable",
            "RESUME_UNSUPPORTED" => "agent.history.openError.unsupported",
            "RESUME_TIMED_OUT" => "agent.history.openError.timedOut",
            "WORKSPACE_MISMATCH" => "agent.history.openError.workspaceMismatch",
            "PROTOCOL_ERROR" => "agent.history.openError.protocol",
            _ => return None,
        })
    }
}

impl SavedChat {
    /// Whether the saved session opened.
    pub fn opening(&mut self) -> LocalBoxFuture<'static, Result<(), OpenFailure>> {
        self.opening
            .take()
            .unwrap_or_else(|| Box::pin(async { Err(OpenFailure::default()) }))
    }

    /// The abandoned reservation releases its native session.
    pub fn discard(self) -> LocalBoxFuture<'static, ()> {
        Box::pin(async move { self.registry.discard(&self.item).await })
    }
}

/// A new chat prepared ahead of its first prompt: the first screen's
/// `useAgentSessionPreparation`. Its panel starts the Agent and prepares an
/// empty native session while the person writes, so sending only starts the
/// turn. It follows the routing like any open chat.
struct Reserve {
    root: PathBuf,
    runtime_id: String,
    registry: Rc<AgentControllerRegistry>,
    item: String,
    panel: Entity<UnifiedChatConversation>,
}

/// Builds the async tab-close hook releasing a local session in `registry`.
fn local_commit_close(registry: Rc<AgentControllerRegistry>, item: String) -> CommitCloseFn {
    Rc::new(move || {
        let closing = registry.close(&item);
        Box::pin(async move { closing.await.closed() })
    })
}

/// A prepared chat nobody took: its native session is rolled back.
fn discard(registry: Rc<AgentControllerRegistry>, item: String, cx: &mut App) {
    cx.foreground_executor()
        .spawn(async move { registry.discard(&item).await })
        .detach();
}

/// The Agent chat contribution of one window's AgentBench.
pub struct AgentChats {
    window_id: u64,
    window: Option<WindowAgent>,
    /// The open projects the window may use (`authorizeWorkspaceRoot`).
    roots: Vec<PathBuf>,
    projects: HashMap<PathBuf, ProjectAgents>,
    /// Local agent ids hidden in Settings → Local Agents.
    hidden_agents: Vec<String>,
    /// `agentRoutingPreferences` and the Payments experience.
    routing: AgentRoutingPreferences,
    payments: bool,
    preferences: Option<Entity<PreferencesStore>>,
    /// Every chat conversation this window opened.
    panels: Vec<(PathBuf, WeakEntity<UnifiedChatConversation>)>,
    /// The new chat prepared ahead, at most one.
    reserve: Option<Reserve>,
}

impl AgentChats {
    pub fn new(window_id: u64) -> Self {
        Self {
            window_id,
            window: None,
            roots: Vec::new(),
            projects: HashMap::new(),
            hidden_agents: Vec::new(),
            routing: AgentRoutingPreferences::default(),
            payments: false,
            preferences: None,
            panels: Vec::new(),
            reserve: None,
        }
    }

    pub fn set_preference_store(&mut self, store: Entity<PreferencesStore>) {
        self.preferences = Some(store);
    }

    /// The window's open projects; the Agent host authorizes their roots.
    pub fn set_roots(&mut self, roots: Vec<PathBuf>) {
        self.roots = roots;
        self.authorize_roots();
    }

    fn is_authorized_root(&self, root: &Path) -> bool {
        self.roots.iter().any(|open| open == root)
    }

    fn authorize_roots(&self) {
        let Some(agent) = &self.window else {
            return;
        };
        let mut seen = std::collections::HashSet::new();
        let roots = self
            .roots
            .iter()
            .filter(|root| root.is_absolute() && seen.insert((*root).clone()))
            .map(|root| root.to_string_lossy().into_owned())
            .collect();
        agent.authorize_roots(roots);
    }

    /// Hidden local Agents, routing and Payments reach every open chat.
    pub fn set_preferences(
        &mut self,
        hidden: Vec<String>,
        routing: AgentRoutingPreferences,
        payments: bool,
        cx: &mut App,
    ) -> bool {
        let hidden_changed = self.hidden_agents != hidden;
        let routing_changed = self.routing != routing || self.payments != payments;
        self.hidden_agents = hidden;
        self.routing = routing;
        self.payments = payments;
        if hidden_changed {
            let hidden = hidden_agent_chat_runtime_ids(&self.hidden_agents);
            for panel in self.live_panels(None) {
                panel.update(cx, |panel, cx| {
                    panel.set_hidden_runtime_ids(hidden.clone(), cx)
                });
            }
        }
        if hidden_changed || routing_changed {
            let (routing, payments) = (self.panel_routing(), self.payments);
            for panel in self.live_panels(None) {
                panel.update(cx, |panel, cx| {
                    panel.set_payments(payments, cx);
                    panel.set_routing(routing.clone(), cx);
                });
            }
        }
        hidden_changed || routing_changed
    }

    /// Model connections changed: every chat rereads them.
    pub fn reload_model_connections(&mut self, cx: &mut App) {
        for panel in self.live_panels(None) {
            panel.update(cx, |panel, cx| panel.reload_model_connections(cx));
        }
    }

    /// The window's projects closed: their controllers are released.
    pub fn shutdown(&mut self) {
        self.reserve = None;
        self.projects.clear();
        self.panels.clear();
    }

    /// `preferredRuntimeId` (unless hidden) and `selectAgentPreferredRoute`.
    fn panel_routing(&self) -> AgentRouting {
        let hidden = hidden_agent_chat_runtime_ids(&self.hidden_agents);
        AgentRouting {
            preferred_runtime_id: self
                .routing
                .selected_runtime_id
                .clone()
                .filter(|id| !hidden.contains(id)),
            preferred_route: self.routing.preferred_route(),
        }
    }

    /// The open chats (of `root`, or all).
    fn live_panels(&self, root: Option<&Path>) -> Vec<Entity<UnifiedChatConversation>> {
        self.panels
            .iter()
            .filter(|(owner, _)| root.is_none_or(|root| owner == root))
            .filter_map(|(_, panel)| panel.upgrade())
            .collect()
    }

    /// This window's Agent bridge, connected on first use.
    fn agent_window(&mut self, cx: &mut App) -> Result<&WindowAgent, String> {
        if self.window.is_none() {
            let runtime = WindowUiRuntime::create(cx);
            // Not connected yet: the next use tries again.
            let (link, client) = engine_link(self.window_id, &runtime, cx)?;
            self.window = Some(WindowAgent {
                link,
                #[cfg(any(test, feature = "dev-capture"))]
                window: self.window_id,
                client,
                runtime,
            });
            self.authorize_roots();
        }
        Ok(self.window.as_ref().expect("connected"))
    }

    /// `projectAgentControllers(project)` for `root`.
    fn project_agents(&mut self, root: &Path, cx: &mut App) -> Result<&ProjectAgents, String> {
        if !self.projects.contains_key(root) {
            if !self.is_authorized_root(root) {
                return Err("This project is closing.".into());
            }
            let agent = self.agent_window(cx)?;
            let port: Rc<dyn AgentClientPort> = agent.client.clone();
            let runtime = agent.runtime.clone();
            let root_path = root.to_string_lossy().into_owned();
            let history_port = port.clone();
            let history = ConversationHistoryController::new(
                &root_path,
                create_project_agent_client_provider(Rc::new(move || Some(history_port.clone()))),
                runtime.clone(),
            );
            let registry = Rc::new(AgentControllerRegistry::new(
                &root_path,
                Rc::new(move |_item| {
                    let port = port.clone();
                    create_project_agent_client_provider(Rc::new(move || Some(port.clone())))
                }),
                runtime,
                false,
            ));
            self.projects
                .insert(root.to_path_buf(), ProjectAgents { registry, history });
        }
        Ok(&self.projects[root])
    }

    /// The chat over `controller`, wired to the routing. The chat reaches
    /// the engine through this computer's session port
    /// (`session_ports::local`), like a chat on any other machine.
    fn panel_for(
        &mut self,
        root: &Path,
        controller: AgentSessionController,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<UnifiedChatConversation> {
        let hidden = hidden_agent_chat_runtime_ids(&self.hidden_agents);
        let (payments, routing) = (self.payments, self.panel_routing());
        let runtime = self
            .window
            .as_ref()
            .expect("the window's Agent bridge is connected before its chats")
            .runtime
            .clone();
        let panel = cx.new(|cx| {
            let port = LocalHostSessionPort::new(controller, runtime);
            let mut panel = UnifiedChatConversation::over_port(Arc::new(port), window, cx);
            panel.set_hidden_runtime_ids(hidden, cx);
            panel.set_payments(payments, cx);
            panel.set_routing(routing, cx);
            panel
        });
        self.track(root, &panel);
        panel
    }

    fn track(&mut self, root: &Path, panel: &Entity<UnifiedChatConversation>) {
        self.panels.retain(|(_, panel)| panel.upgrade().is_some());
        self.panels.push((root.to_path_buf(), panel.downgrade()));
    }

    /// Inspects `runtime_id` for `root` (capabilities, models, effort variants,
    /// and modes) without creating a session or starting a turn.
    pub fn inspect_runtime(
        &mut self,
        root: &Path,
        runtime_id: &str,
        refresh: bool,
        cx: &mut App,
    ) -> Result<LocalBoxFuture<'static, Result<RuntimeInspection, String>>, String> {
        let agent = self.agent_window(cx)?;
        let client = agent.client.clone();
        let request = RuntimeQuery {
            root_path: Some(root.to_string_lossy().into_owned()),
            runtime_id: Some(runtime_id.to_owned()),
            refresh: Some(refresh),
        };
        Ok(Box::pin(async move {
            client
                .discover_runtimes(request)
                .await
                .map_err(|error| error.message)
        }))
    }

    /// `prepareAgentChatWorkbenchItem(project, itemId, runtimeId)` or, with
    /// a session, `restoreAgentChatWorkbenchItem`.
    pub fn prepare(
        &mut self,
        root: &Path,
        runtime_id: &str,
        session_id: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        self.prepare_with_prompt(root, runtime_id, session_id, None, window, cx)
    }

    /// Prepares a new runtime chat pre-seeded with `initial_prompt` for one-shot
    /// auto-submission once discovery and routing preferences settle.
    pub fn prepare_seeded(
        &mut self,
        root: &Path,
        runtime_id: &str,
        initial_prompt: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        self.prepare_with_prompt(root, runtime_id, None, Some(initial_prompt), window, cx)
    }

    /// Prepares a new runtime chat pre-seeded with prompt segments and staged
    /// attachments (workspace paths, external files, pasted images) from the L1
    /// launcher.
    pub fn prepare_seeded_submission(
        &mut self,
        root: &Path,
        runtime_id: &str,
        submission: SeededSubmission,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        if submission.attachments.is_empty() {
            return self.prepare_seeded(root, runtime_id, &submission.text, window, cx);
        }
        if let Some((panel, item)) = self.take_reserve(root, runtime_id, cx) {
            panel.update(cx, |p, cx| p.set_seeded_submission(submission, window, cx));
            return Ok(item);
        }
        let registry = self.project_agents(root, cx)?.registry.clone();
        let item = uuid::Uuid::new_v4().to_string();
        let controller = registry.get(&item).map_err(|error| error.message)?;
        controller.begin_initialize_for_runtime(runtime_id);
        let panel = self.panel_for(root, controller, window, cx);
        panel.update(cx, |p, cx| p.set_seeded_submission(submission, window, cx));
        Ok(UnifiedChatItem::new(panel, root.to_path_buf())
            .with_preferences(self.preferences.clone())
            .with_commit_close(Some(local_commit_close(registry, item))))
    }

    fn prepare_with_prompt(
        &mut self,
        root: &Path,
        runtime_id: &str,
        session_id: Option<String>,
        initial_prompt: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        if session_id.is_none()
            && let Some((panel, item)) = self.take_reserve(root, runtime_id, cx)
        {
            if let Some(prompt) = initial_prompt {
                panel.update(cx, |p, cx| {
                    p.set_seeded_submission(
                        SeededSubmission {
                            text: prompt.to_owned(),
                            ..Default::default()
                        },
                        window,
                        cx,
                    )
                });
            }
            return Ok(item);
        }
        let registry = self.project_agents(root, cx)?.registry.clone();
        let item = uuid::Uuid::new_v4().to_string();
        let controller = registry.get(&item).map_err(|error| error.message)?;
        match session_id {
            Some(session_id) => drop(controller.open_saved_session(&session_id, runtime_id)),
            None => controller.begin_initialize_for_runtime(runtime_id),
        }
        let panel = self.panel_for(root, controller, window, cx);
        if let Some(prompt) = initial_prompt {
            panel.update(cx, |p, cx| {
                p.set_seeded_submission(
                    SeededSubmission {
                        text: prompt.to_owned(),
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            });
        }
        Ok(UnifiedChatItem::new(panel, root.to_path_buf())
            .with_preferences(self.preferences.clone())
            .with_commit_close(Some(local_commit_close(registry, item))))
    }

    /// Keeps a new chat for `runtime_id` in `root` prepared ahead of its
    /// first prompt; one for another Agent or folder is released first.
    pub fn reserve(&mut self, root: &Path, runtime_id: &str, window: &mut Window, cx: &mut App) {
        if self
            .reserve
            .as_ref()
            .is_some_and(|r| r.root == root && r.runtime_id == runtime_id)
        {
            return;
        }
        self.release_reserve(cx);
        let Ok(registry) = self.project_agents(root, cx).map(|p| p.registry.clone()) else {
            return;
        };
        let item = uuid::Uuid::new_v4().to_string();
        let Ok(controller) = registry.get(&item) else {
            return;
        };
        controller.begin_initialize_for_runtime(runtime_id);
        let panel = self.panel_for(root, controller, window, cx);
        self.reserve = Some(Reserve {
            root: root.to_path_buf(),
            runtime_id: runtime_id.to_owned(),
            registry,
            item,
            panel,
        });
    }

    /// The prepared chat for `runtime_id` in `root`, now the caller's; one
    /// whose Agent failed or exited is released instead.
    fn take_reserve(
        &mut self,
        root: &Path,
        runtime_id: &str,
        cx: &mut App,
    ) -> Option<(Entity<UnifiedChatConversation>, UnifiedChatItem)> {
        let Reserve {
            root,
            registry,
            item,
            panel,
            ..
        } = self
            .reserve
            .take_if(|r| r.root == root && r.runtime_id == runtime_id)?;
        let phase = panel.read(cx).agent_state().map(|state| state.phase);
        if matches!(
            phase,
            Some(AgentControllerPhase::Failed | AgentControllerPhase::RuntimeExited)
        ) {
            discard(registry, item, cx);
            return None;
        }
        let chat = UnifiedChatItem::new(panel.clone(), root)
            .with_preferences(self.preferences.clone())
            .with_commit_close(Some(local_commit_close(registry, item)));
        Some((panel, chat))
    }

    /// The prepared chat is no longer wanted.
    fn release_reserve(&mut self, cx: &mut App) {
        if let Some(Reserve { registry, item, .. }) = self.reserve.take() {
            discard(registry, item, cx);
        }
    }

    /// Opens the History `target` in `root` for a launcher tab.
    pub fn open_saved(
        &mut self,
        root: &Path,
        target: &AuxiliaryWorkbenchHistoryTarget,
        cx: &mut App,
    ) -> Result<SavedChat, String> {
        let payload = parse_agent_chat_history_target(target)
            .ok_or_else(|| String::from("Invalid Agent chat history target."))?;
        let registry = self.project_agents(root, cx)?.registry.clone();
        let item = uuid::Uuid::new_v4().to_string();
        let controller = registry.get(&item).map_err(|error| error.message)?;
        let opening = controller.open_saved_session(&payload.session_id, &payload.runtime_id);
        Ok(SavedChat {
            root: root.to_path_buf(),
            registry,
            item,
            controller,
            opening: Some(Box::pin(async move {
                match opening.await {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(OpenFailure::default()),
                    Err(error) => Err(OpenFailure {
                        code: error.code.clone(),
                        retryable: error.retryable == Some(true),
                    }),
                }
            })),
        })
    }

    /// The chat of a saved conversation that opened.
    pub fn saved_chat(
        &mut self,
        saved: SavedChat,
        window: &mut Window,
        cx: &mut App,
    ) -> UnifiedChatItem {
        let SavedChat {
            root,
            registry,
            item,
            controller,
            ..
        } = saved;
        let panel = self.panel_for(&root, controller, window, cx);
        UnifiedChatItem::new(panel, root)
            .with_preferences(self.preferences.clone())
            .with_commit_close(Some(local_commit_close(registry, item)))
    }

    /// The chat contribution's `history.renderBrowser`: the project's Agent
    /// History, discovering only with the user's permission.
    pub fn history_browser(
        &mut self,
        root: &Path,
        discovery: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<HistoryBrowser>, String> {
        let source: Rc<dyn ConversationHistorySource> =
            Rc::new(self.project_agents(root, cx)?.history.clone());
        Ok(cx.new(|cx| HistoryBrowser::new(source, discovery, window, cx)))
    }

    /// Cached recent sessions for `root` (at most `limit`, excluding already
    /// open chat ids), without triggering unpermitted history discovery.
    pub fn cached_recent_sessions(
        &self,
        root: &Path,
        excluded: &[String],
        limit: usize,
    ) -> Vec<crate::agent::contract::dto::SessionMetadata> {
        let Some(project) = self.projects.get(root) else {
            return Vec::new();
        };
        project
            .history
            .snapshot()
            .sessions
            .into_iter()
            .filter(|s| !excluded.contains(&s.id))
            .take(limit)
            .collect()
    }

    /// Activates and watches `root`'s conversation history when the user has
    /// already granted `chatHistoryDiscoveryEnabled`.
    pub fn watch_recent_history(
        &mut self,
        root: &Path,
        wake: crate::wake::Wake,
        cx: &mut App,
    ) -> Option<Box<dyn FnOnce()>> {
        let history = self.project_agents(root, cx).ok()?.history.clone();
        let unwatch = history.watch(wake);
        history.activate();
        Some(unwatch)
    }

    /// Dev captures: every chat of `root` is prepared, or failed.
    #[cfg(feature = "dev-capture")]
    pub fn capture_settled(&self, root: &Path, cx: &App) -> bool {
        use crate::agent::contract::session_port::{AgentControllerPhase, AgentSessionPreparation};
        self.live_panels(Some(root)).iter().all(|panel| {
            let Some(state) = panel.read(cx).agent_state() else {
                return true;
            };
            state.phase == AgentControllerPhase::Failed
                || matches!(
                    state.session_preparation,
                    AgentSessionPreparation::Ready | AgentSessionPreparation::Failed
                )
        })
    }

    /// Dev captures: the first chat of `root` sends `text`; `false` until it
    /// can.
    #[cfg(feature = "dev-capture")]
    pub fn capture_prompt(&self, root: &Path, text: &str, cx: &App) -> bool {
        let Some(panel) = self.capture_panel(root, cx) else {
            return false;
        };
        let Some(state) = panel.read(cx).agent_state() else {
            return false;
        };
        if state.session.is_none() || state.running_turn_id().is_some() {
            return false;
        }
        panel.read(cx).send_prompt(text);
        true
    }

    /// Dev captures: the first chat's turn has settled.
    #[cfg(feature = "dev-capture")]
    pub fn capture_idle(&self, root: &Path, cx: &App) -> bool {
        self.capture_panel(root, cx).is_some_and(|panel| {
            let Some(state) = panel.read(cx).agent_state() else {
                return false;
            };
            state.running_turn_id().is_none()
                && state
                    .projection
                    .messages
                    .iter()
                    .any(|m| m.role == "assistant" && !m.streaming)
        })
    }

    #[cfg(feature = "dev-capture")]
    fn capture_panel(&self, root: &Path, cx: &App) -> Option<Entity<UnifiedChatConversation>> {
        let reserved = self.reserve.as_ref().map(|r| r.panel.entity_id());
        self.live_panels(Some(root))
            .into_iter()
            .find(|panel| Some(panel.entity_id()) != reserved)
            .filter(|panel| panel.read(cx).reports_agent_state())
    }
}

#[cfg(test)]
mod integration_tests {
    use super::{AgentChats, OpenFailure};
    use crate::agent::application::agent_requests::AgentRequests;
    use crate::agent::application::tests::harness::{HarnessOptions, create_service_harness};
    use crate::agent::host::agent_host::{
        AgentHostHandle, AgentHostServices, window_root_authorizer,
    };
    use crate::agent::contract::session_port::AgentSessionPreparation;
    use crate::features::session_ports::install_for_test;
    use gpui::{AppContext as _, TestAppContext, VisualTestContext};
    use std::rc::Rc;

    fn start_host() -> AgentHostHandle {
        AgentHostHandle::start(Box::new(|roots| {
            let harness = create_service_harness(HarnessOptions::default());
            Ok(AgentHostServices {
                requests: AgentRequests {
                    agent_service: Rc::new(harness.service.clone()),
                    local_agent_inventory: None,
                    authorize_workspace_root: window_root_authorizer(roots),
                    resolve_workspace_resource: None,
                    attachment_store: None,
                    pick_workspace_paths: None,
                },
                service: harness.service,
                attachment_store: None,
            })
        }))
        .expect("host")
    }

    /// Lets the host thread answer until `done` holds.
    fn settle(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
        for _ in 0..400 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(done(cx), "never settled");
    }

    /// A new chat kept ready prepares its session before any prompt; the
    /// first prompt goes to it; a chat for another folder replaces it.
    #[gpui::test]
    fn a_chat_prepared_ahead_takes_the_first_prompt(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let host = start_host();
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let one = std::fs::canonicalize(one.path()).unwrap();
        let two = std::fs::canonicalize(two.path()).unwrap();
        cx.update(|cx| install_for_test(host.clone(), cx));
        let chats = cx.new(|_| {
            let mut chats = AgentChats::new(9);
            chats.set_roots(vec![one.clone(), two.clone()]);
            chats
        });
        let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
        let reserved = |cx: &mut VisualTestContext| {
            chats.read_with(cx, |c, _| c.reserve.as_ref().map(|r| r.panel.clone()))
        };
        cx.update(|window, cx| chats.update(cx, |c, cx| c.reserve(&one, "codex", window, cx)));
        let panel = reserved(cx).expect("a chat kept ready");
        settle(cx, |cx| {
            panel.read_with(cx, |p, _| {
                p.agent_state().unwrap().session_preparation
            }) == AgentSessionPreparation::Ready
        });

        // The same Agent and folder keep it; the first prompt goes to it.
        cx.update(|window, cx| chats.update(cx, |c, cx| c.reserve(&one, "codex", window, cx)));
        assert_eq!(reserved(cx).map(|p| p.entity_id()), Some(panel.entity_id()));
        cx.update(|window, cx| {
            chats.update(cx, |c, cx| {
                c.prepare_seeded(&one, "codex", "Hello", window, cx)
                    .unwrap()
            })
        });
        assert!(reserved(cx).is_none(), "taken by the first prompt");
        settle(cx, |cx| {
            panel.read_with(cx, |p, _| {
                p.agent_state()
                    .unwrap()
                    .projection
                    .messages
                    .iter()
                    .any(|m| m.text == "Hello")
            })
        });

        // Another folder replaces the chat kept ready.
        cx.update(|window, cx| chats.update(cx, |c, cx| c.reserve(&one, "codex", window, cx)));
        let first = reserved(cx).unwrap().entity_id();
        cx.update(|window, cx| chats.update(cx, |c, cx| c.reserve(&two, "codex", window, cx)));
        let second = reserved(cx).unwrap().entity_id();
        assert_ne!(first, second);
        cx.update(|_, cx| chats.update(cx, |c, _| c.shutdown()));
        drop(host);
    }

    /// Staging HTML File Mode context (`@rel_path`, PNG bytes, and prompt) onto
    /// a local chat panel preserves both references and prompt text cleanly.
    #[gpui::test]
    fn html_file_mode_context_stages_workspace_file_png_and_prompt(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let host = start_host();
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("index.html"), "<h1>Hello</h1>").unwrap();
        cx.update(|cx| install_for_test(host.clone(), cx));
        let chats = cx.new(|_| {
            let mut chats = AgentChats::new(10);
            chats.set_roots(vec![root.clone()]);
            chats
        });
        let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
        let item = cx.update(|window, cx| {
            chats.update(cx, |c, cx| c.prepare(&root, "codex", None, window, cx).unwrap())
        });
        use crate::features::agent_bench::AgentBenchItem as _;
        let panel = item
            .view()
            .downcast::<crate::features::chat_session::UnifiedChatConversation>()
            .expect("unified local chat view");
        settle(cx, |cx| {
            panel.read_with(cx, |p, _| p.agent_state().unwrap().initialized)
        });

        let png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        cx.update(|window, cx| {
            panel.update(cx, |p, cx| {
                p.stage_html_context(
                    "index.html",
                    Some(("capture.png".into(), png)),
                    "Fix the header spacing",
                    window,
                    cx,
                );
            });
        });
        settle(cx, |cx| {
            panel.read_with(cx, |p, _| {
                let (draft, _) = p.debug_staged_summary();
                draft.contains("Fix the header spacing")
            })
        });
        panel.read_with(cx, |p, _| {
            let (draft, refs) = p.debug_staged_summary();
            assert!(draft.contains("Fix the header spacing"), "draft={draft:?}");
            assert!(
                refs.iter().any(|r| r.contains("capture.png")),
                "refs={refs:?}"
            );
        });
        cx.update(|_, cx| chats.update(cx, |c, _| c.shutdown()));
        drop(host);
    }

    #[test]
    fn open_failures_name_their_cause() {
        let key = |code: &str| {
            OpenFailure {
                code: Some(code.into()),
                retryable: false,
            }
            .message_key()
        };
        assert_eq!(
            key("RESUME_TIMED_OUT"),
            Some("agent.history.openError.timedOut")
        );
        assert_eq!(
            key("WORKSPACE_MISMATCH"),
            Some("agent.history.openError.workspaceMismatch")
        );
        assert_eq!(key("SOMETHING_ELSE"), None);
        assert_eq!(OpenFailure::default().message_key(), None);
        for code in [
            "SESSION_NOT_FOUND",
            "SOURCE_CHANGED",
            "HISTORY_READ_FAILED",
            "AUTH_REQUIRED",
            "AUTH_EXPIRED",
            "RUNTIME_UNAVAILABLE",
            "RESUME_UNSUPPORTED",
            "PROTOCOL_ERROR",
        ] {
            let message = key(code).unwrap();
            assert_ne!(crate::localization::t(message), message, "{code}");
        }
    }
}

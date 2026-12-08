//! `useCloudAgentWorkspace` and `CloudAgentWorkbench.prepare`: the hosted
//! targets' Hubs (one per binding and workbench), the location shown, and
//! its chats and History.
use super::picker::{attach_cloud_picker, capture_byo_exec_context};
use crate::agent::connections::legacy_local_agent_inventory::Installation;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::agent::contract::session_port::{AgentSessionPort, InputPart};
use crate::features::chat_session::{HistoryBrowser, WorkspaceMediaSource};
use crate::features::chat_session::{
    UnifiedChatConversation, UnifiedChatItem, UnifiedSessionController,
};
use crate::features::session_ports::CloudByoSessionPort;
use crate::features::session_ports::HostedHistory;
use crate::features::session_ports::{ByoSessionRecord, ByoSessionSummary};
use crate::features::session_ports::{
    CloudHostedSessionPort, HOSTED_AGENT_LABEL as LABEL, HOSTED_INSTALLATION_ID as INSTALLATION_ID,
    HOSTED_RUNTIME_ID, Hub, hosted_storage_dir as storage_dir,
};
use crate::wake::Wake;
use crate::workspace::Workspace;
use crate::workspace::cloud::agent::{
    AgentTarget, BrokerTransport, Client, CloudAttachment, Session,
};
use crate::workspace::cloud::personal_agent::{CliAgentId, ReasoningEffort};
use gpui::{App, AppContext as _, Entity, WeakEntity, Window};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// `CLOUD_AGENT_LABEL`'s creation recipe: the only runtime a Cloud launcher
/// offers (no local discovery, no terminal).
pub fn hosted_installation() -> Installation {
    Installation {
        runtime: Runtime::PUPPYONE,
        id: INSTALLATION_ID,
        label: LABEL.into(),
        executable: PathBuf::new(),
        chat: true,
    }
}

/// The hosted Agent's multi-machine Hub pool in one window.
///
/// Retains one warm [`Hub`] per `(storage, account binding, workbench)` so
/// multiple Cloud Machines stay live concurrently in ADE View while IDE View
/// continues to focus one isolated project slot via [`Self::open`] / [`Self::close`].
#[derive(Default)]
pub struct HostedChats {
    /// The isolated hosted location shown in IDE View (single-project sidebar).
    hosted: Option<Arc<Hub>>,
    /// All warm Hubs keyed by `(storage, binding instance/epoch)` so upgrading
    /// a Control-Plane Hub with a newly woken `workbench_id` mutates it in
    /// place without replacing the Hub or tearing down open tabs.
    hubs: HashMap<String, Arc<Hub>>,
    /// Latest live `(Hub, isolated_root)` indexed by Cloud Machine `project_id`.
    by_project: HashMap<String, (Arc<Hub>, PathBuf)>,
    /// Channel 2 media sources per Cloud Machine `project_id`.
    media_sources: HashMap<String, WorkspaceMediaSource>,
    /// Live Cloud conversations indexed by `project_id` so newly attached
    /// Cloud Workspaces immediately unlock inline/viewed images.
    conversations: RefCell<HashMap<String, Vec<WeakEntity<UnifiedChatConversation>>>>,
}

impl HostedChats {
    /// Registers (or reuses/upgrades in place) a warm [`Hub`] for `target` in
    /// the multi-machine pool without disturbing any other Cloud Machine's Hub.
    ///
    /// When `target.workbench` is `None`, registers the zero-latency Chat
    /// Control Plane immediately; when `Some(workbench_id)` arrives later,
    /// attaches it to the exact same `Hub` in place.
    pub fn register(
        &mut self,
        target: AgentTarget,
        published: Box<dyn Fn() + Send + Sync>,
    ) -> (Arc<Hub>, PathBuf) {
        let identity = format!(
            "{}#{}#{}",
            target.storage, target.binding.instance, target.binding.epoch
        );
        let hub = self
            .hubs
            .entry(identity)
            .or_insert_with(|| {
                let transport = Arc::new(BrokerTransport {
                    broker: target.broker.clone(),
                    binding: target.binding.clone(),
                    cancel: Default::default(),
                    wait: crate::workspace::cloud::agent::BATCH_WAIT,
                });
                let hub = Hub::new_with_user(
                    Client::new_optional(
                        transport,
                        target.project.clone(),
                        target.workbench.clone(),
                    ),
                    target.storage.clone(),
                    storage_dir(),
                    Some(target.binding.user.clone()),
                    published,
                );
                let pa_transport = Arc::new(crate::workspace::cloud::services::BrokerTransport {
                    broker: target.broker.clone(),
                    binding: target.binding.clone(),
                    cancel: Default::default(),
                });
                hub.set_personal_agent_client(
                    crate::workspace::cloud::agent_compute_api::Client::new(pa_transport),
                );
                hub
            })
            .clone();
        if let Some(wb) = target.workbench {
            hub.attach_workbench(wb);
        }
        let isolated_root = PathBuf::from(format!(
            "puppyone-cloud-agent-{}",
            blake3::hash(target.storage.as_bytes()).to_hex()
        ));
        self.by_project
            .insert(target.project, (hub.clone(), isolated_root.clone()));
        (hub, isolated_root)
    }

    /// The hosted Project's Agent: tabs persist per API, account and
    /// target; one Hub per binding and workbench. The Workbench location of
    /// its tabs.
    #[allow(dead_code)]
    pub fn open(&mut self, target: AgentTarget, published: Box<dyn Fn() + Send + Sync>) -> PathBuf {
        let (hub, isolated_root) = self.register(target, published);
        self.hosted = Some(hub);
        isolated_root
    }

    /// The hosted location over `hub` (tests and dev captures).
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn open_hub(&mut self, hub: Arc<Hub>) {
        let root = PathBuf::from(format!("puppyone-cloud-agent-test-{}", hub.project()));
        self.by_project
            .insert(hub.project().to_owned(), (hub.clone(), root));
        self.hosted = Some(hub);
    }

    /// Looks up a warm [`Hub`] in the multi-machine pool by Cloud Machine `project_id`.
    pub fn hub_for(&self, project_id: &str) -> Option<Arc<Hub>> {
        self.by_project
            .get(project_id)
            .map(|(hub, _)| hub.clone())
            .or_else(|| {
                self.hosted
                    .as_ref()
                    .filter(|h| h.project() == project_id)
                    .cloned()
            })
    }

    /// Returns the isolated IDE workbench root for a warm Cloud Machine, if present.
    pub fn root_for(&self, project_id: &str) -> Option<PathBuf> {
        self.by_project
            .get(project_id)
            .map(|(_, root)| root.clone())
    }

    /// Focuses an already-warm Cloud Machine as the active isolated IDE target.
    pub fn focus_project(&mut self, project_id: &str) -> bool {
        if let Some(hub) = self.hub_for(project_id) {
            self.hosted = Some(hub);
            true
        } else {
            false
        }
    }

    /// All Cloud Machine `project_id`s currently warm in this window's pool.
    pub fn warm_projects(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.by_project.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Attaches a live Cloud [`Workspace`] handle as Channel 2 media authority
    /// for `project_id` and updates any already-open conversations on that machine.
    pub fn attach_workspace(&mut self, project_id: &str, workspace: Arc<Workspace>, cx: &mut App) {
        let source = WorkspaceMediaSource::from_workspace(workspace);
        self.media_sources
            .insert(project_id.to_owned(), source.clone());
        let mut live: Vec<Entity<UnifiedChatConversation>> = Vec::new();
        if let Some(entries) = self.conversations.borrow_mut().get_mut(project_id) {
            entries.retain(|weak| {
                if let Some(entity) = weak.upgrade() {
                    live.push(entity);
                    true
                } else {
                    false
                }
            });
        }
        for conv in live {
            let source = source.clone();
            conv.update(cx, |c, cx| c.set_media_source(Some(source), cx));
        }
    }

    /// Drops a single deleted Cloud Computer's warm Hub, media source,
    /// locally persisted Personal BYO session snapshots, and live conversation
    /// handles without disturbing other Cloud Computers.
    pub fn remove_project(&mut self, project_id: &str) {
        if let Some(hub) = self.hub_for(project_id) {
            crate::features::session_ports::remove_byo_storage(hub.dir(), hub.storage());
        }
        if self
            .hosted
            .as_ref()
            .is_some_and(|hub| hub.project() == project_id)
        {
            self.hosted = None;
        }
        self.by_project.remove(project_id);
        self.hubs.retain(|_, hub| hub.project() != project_id);
        self.media_sources.remove(project_id);
        self.conversations.borrow_mut().remove(project_id);
    }

    /// Removes one deleted Personal BYO session snapshot & catalog entry on
    /// `project_id`, notifies History watchers, and writes a cloud soft-delete
    /// tombstone so other devices remove it and never resurrect it.
    pub fn remove_byo_session(&self, project_id: &str, session_id: &str) {
        if let Some(hub) = self.hub_for(project_id) {
            crate::features::session_ports::remove_byo_session(
                hub.dir(),
                hub.storage(),
                session_id,
            );
            hub.notify_history_changed();
            if let Some(pa) = hub.personal_agent_client() {
                let project_id = project_id.to_owned();
                let session_id = session_id.to_owned();
                std::thread::spawn(move || {
                    let _ = pa.delete_session(&project_id, &session_id);
                });
            }
        }
    }

    /// Drops every warm Hub in this window (used when Cloud authority is revoked
    /// or the signed-in account changes).
    pub fn clear_all(&mut self) {
        self.hosted = None;
        self.by_project.clear();
        self.hubs.clear();
        self.media_sources.clear();
        self.conversations.borrow_mut().clear();
        crate::features::session_ports::clear_transcript_memory();
        crate::features::session_ports::clear_byo_memory();
    }

    /// The hosted location's Hub.
    #[allow(dead_code)]
    pub fn hub(&self) -> Option<Arc<Hub>> {
        self.hosted.clone()
    }

    /// The hosted Project whose Agent is shown.
    pub fn project(&self) -> Option<String> {
        self.hosted.as_ref().map(|hub| hub.project().to_owned())
    }

    /// A local project is shown (leaves the isolated IDE slot while keeping
    /// warm Cloud Hubs cached in `by_project` / `hubs`).
    pub fn close(&mut self) {
        self.hosted = None;
    }

    /// Whether the isolated hosted Agent slot is shown.
    pub fn is_open(&self) -> bool {
        self.hosted.is_some()
    }

    /// Creates a hosted chat tab for a specific warm Cloud Machine `project_id`
    /// inside `tab_root` (used by ADE View's multi-machine global workbench).
    #[allow(clippy::too_many_arguments)]
    pub fn chat_for_project(
        &self,
        project_id: &str,
        tab_root: &Path,
        key: &str,
        session: Option<Session>,
        initial_prompt: Option<String>,
        shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        self.chat_for_project_with_attachments(
            project_id,
            tab_root,
            key,
            session,
            initial_prompt,
            Vec::new(),
            shared,
            window,
            cx,
        )
    }

    /// Creates a hosted chat tab for a specific warm Cloud Machine `project_id`
    /// with optional initial prompt text and/or multimodal image attachments.
    #[allow(clippy::too_many_arguments)]
    pub fn chat_for_project_with_attachments(
        &self,
        project_id: &str,
        tab_root: &Path,
        key: &str,
        session: Option<Session>,
        initial_prompt: Option<String>,
        initial_attachments: Vec<CloudAttachment>,
        shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        let hub = self
            .hub_for(project_id)
            .ok_or_else(|| format!("Cloud machine {project_id} is not connected yet."))?;
        self.chat_with_hub(
            hub,
            tab_root,
            key,
            session,
            initial_prompt,
            initial_attachments,
            shared,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn chat_with_hub(
        &self,
        hub: Arc<Hub>,
        root: &Path,
        key: &str,
        session: Option<Session>,
        initial_prompt: Option<String>,
        initial_attachments: Vec<CloudAttachment>,
        shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        let project_id = hub.project().to_owned();
        let current_user = hub.current_user().map(str::to_owned);
        let media_source = self.media_sources.get(&project_id).cloned();
        let initial_sid = session.as_ref().map(|s| s.id.clone());
        let port = Arc::new(CloudHostedSessionPort::new(
            hub.clone(),
            key,
            session,
            shared,
        )?);
        let prompt = initial_prompt.unwrap_or_default();
        port.submit_initial_with_attachments(prompt, initial_attachments);
        let (wake, changes) = Wake::channel();
        let port_dyn: Arc<dyn AgentSessionPort> = port;
        let controller = UnifiedSessionController::new(port_dyn, initial_sid, current_user, wake);
        let project_for_sync = project_id.clone();
        let conversation = cx.new(|cx| {
            let mut conv =
                UnifiedChatConversation::new(controller, changes, media_source, window, cx);
            attach_cloud_picker(&mut conv, hub, None, window, cx);
            attach_chat_app_sync(&mut conv, project_for_sync, window, cx);
            conv
        });
        {
            let mut map = self.conversations.borrow_mut();
            let list = map.entry(project_id).or_default();
            list.retain(|weak| weak.upgrade().is_some());
            list.push(conversation.downgrade());
        }
        Ok(UnifiedChatItem::new(conversation, root.to_path_buf()))
    }

    /// Opens a fresh or restored **Personal BYO Agent** chat tab for `project_id`
    /// backed directly by [`CloudByoSessionPort`] (zero Hosted Control Plane
    /// `/runs` polling, zero stale `tab:{id}.json` receipt reads, zero Hosted
    /// sandbox wake).
    #[allow(clippy::too_many_arguments)]
    pub fn personal_byo_chat_for_project(
        &self,
        project_id: &str,
        tab_root: &Path,
        restore_session_id: Option<&str>,
        fallback_cli: Option<CliAgentId>,
        fallback_title: Option<&str>,
        model: Option<String>,
        reasoning_effort: Option<ReasoningEffort>,
        initial_prompt: Option<String>,
        _shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        let hub = self
            .hub_for(project_id)
            .ok_or_else(|| format!("Cloud machine {project_id} is not connected yet."))?;
        let current_user = hub.current_user().map(str::to_owned);
        let media_source = self.media_sources.get(project_id).cloned();
        let exec_ctx = capture_byo_exec_context(project_id, cx);
        let byo_port = match restore_session_id {
            Some(sid) => {
                let (record, needs_cloud_hydrate) = if let Some(local) =
                    crate::features::session_ports::load_byo_session(hub.dir(), hub.storage(), sid)
                {
                    (local, false)
                } else if let Some(summary) = crate::features::session_ports::byo_session_summary(
                    hub.dir(),
                    hub.storage(),
                    sid,
                ) {
                    let mut rec = ByoSessionRecord::fallback(
                        summary.session_id,
                        project_id.to_owned(),
                        summary.cli,
                        Some(&summary.title),
                    );
                    rec.runtime_id = summary.runtime_id;
                    if !summary.created_at.trim().is_empty() {
                        rec.created_at = summary.created_at;
                    }
                    if !summary.updated_at.trim().is_empty() {
                        rec.updated_at = summary.updated_at;
                    }
                    rec.updated_at_ms = summary.updated_at_ms;
                    if let Some(psid) = summary.provider_session_id {
                        rec.provider_sessions.insert(summary.cli, psid);
                    }
                    (rec, true)
                } else {
                    (
                        ByoSessionRecord::fallback(
                            sid.to_owned(),
                            project_id.to_owned(),
                            fallback_cli.unwrap_or_else(
                                crate::features::cloud::agent_compute::default_cloud_byo_agent,
                            ),
                            fallback_title,
                        ),
                        true,
                    )
                };
                Arc::new(CloudByoSessionPort::from_restored(
                    hub.clone(),
                    record,
                    exec_ctx,
                    needs_cloud_hydrate,
                )?)
            }
            None => Arc::new(CloudByoSessionPort::new_fresh(
                hub.clone(),
                fallback_cli
                    .unwrap_or_else(crate::features::cloud::agent_compute::default_cloud_byo_agent),
                model,
                reasoning_effort,
                exec_ctx,
            )?),
        };
        let (wake, changes) = Wake::channel();
        let port_dyn: Arc<dyn AgentSessionPort> = byo_port.clone();
        let controller = UnifiedSessionController::new(
            port_dyn,
            restore_session_id.map(str::to_owned),
            current_user,
            wake,
        );
        if let Some(prompt) = initial_prompt
            && !prompt.trim().is_empty()
        {
            let _ = controller.submit(vec![InputPart::Text { text: prompt }]);
        }
        let conversation = cx.new(|cx| {
            let mut conv =
                UnifiedChatConversation::new(controller, changes, media_source, window, cx);
            attach_cloud_picker(&mut conv, hub, Some(byo_port), window, cx);
            conv
        });
        {
            let mut map = self.conversations.borrow_mut();
            let list = map.entry(project_id.to_owned()).or_default();
            list.retain(|weak| weak.upgrade().is_some());
            list.push(conversation.downgrade());
        }
        Ok(UnifiedChatItem::new(conversation, tab_root.to_path_buf()))
    }

    /// All locally persisted Personal BYO sessions for `project_id`, newest
    /// activity first (`0ms` metadata-only index read).
    pub fn byo_sessions_for_project(&self, project_id: &str) -> Vec<ByoSessionSummary> {
        let Some(hub) = self.hub_for(project_id) else {
            return Vec::new();
        };
        crate::features::session_ports::list_byo_sessions(hub.dir(), hub.storage())
    }

    /// `CloudAgentWorkbench.prepare(id, session)`: a hosted chat of the
    /// location `root` whose receipts persist under `key`; a History
    /// `session` opens it.
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn chat(
        &mut self,
        root: &Path,
        key: &str,
        session: Option<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        self.chat_with_prompt(root, key, session, None, window, cx)
    }

    /// Creates a hosted chat tab and optionally submits an initial prompt right
    /// away (used by the L1 composer-first launcher).
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn chat_with_prompt(
        &mut self,
        root: &Path,
        key: &str,
        session: Option<Session>,
        initial_prompt: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        self.chat_with_options(root, key, session, initial_prompt, false, window, cx)
    }

    /// Creates a hosted chat tab with explicit team-channel visibility (`shared`)
    /// and optional initial prompt.
    #[allow(clippy::too_many_arguments)]
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn chat_with_options(
        &mut self,
        root: &Path,
        key: &str,
        session: Option<Session>,
        initial_prompt: Option<String>,
        shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        let hub = self
            .hosted
            .clone()
            .ok_or_else(|| String::from("The hosted Agent is not open."))?;
        self.chat_with_hub(
            hub,
            root,
            key,
            session,
            initial_prompt,
            Vec::new(),
            shared,
            window,
            cx,
        )
    }

    /// The hosted History's conversation `id` on the focused isolated Hub.
    #[allow(dead_code)]
    pub fn session(&self, id: &str) -> Option<Session> {
        self.hosted
            .as_ref()?
            .history()
            .sessions
            .into_iter()
            .find(|s| s.id == id)
    }

    /// Looks up conversation `id` in a specific warm Cloud Machine's history.
    pub fn session_for_project(&self, project_id: &str, id: &str) -> Option<Session> {
        self.hub_for(project_id)?
            .history()
            .sessions
            .into_iter()
            .find(|s| s.id == id)
    }

    /// All cached sessions for a specific warm Cloud Machine, newest activity first.
    pub fn sessions_for_project(&self, project_id: &str) -> Vec<Session> {
        let Some(hub) = self.hub_for(project_id) else {
            return Vec::new();
        };
        let mut sessions = hub.history().sessions;
        sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        sessions
    }

    /// Cached hosted recent sessions (pure memory/disk read, no network calls).
    #[allow(dead_code)]
    pub fn cached_recent_sessions(
        &self,
        excluded: &[String],
        limit: usize,
    ) -> Vec<crate::agent::contract::dto::SessionMetadata> {
        let Some(hub) = self.hosted.as_ref() else {
            return Vec::new();
        };
        Self::recent_from_hub(hub, excluded, limit)
    }

    /// Cached hosted recent sessions for a specific warm Cloud Machine.
    pub fn cached_recent_sessions_for_project(
        &self,
        project_id: &str,
        excluded: &[String],
        limit: usize,
    ) -> Vec<crate::agent::contract::dto::SessionMetadata> {
        let Some(hub) = self.hub_for(project_id) else {
            return Vec::new();
        };
        Self::recent_from_hub(&hub, excluded, limit)
    }

    fn recent_from_hub(
        hub: &Hub,
        excluded: &[String],
        limit: usize,
    ) -> Vec<crate::agent::contract::dto::SessionMetadata> {
        let mut combined: Vec<crate::agent::contract::dto::SessionMetadata> = hub
            .history()
            .sessions
            .into_iter()
            .filter(|s| !excluded.contains(&s.id))
            .map(|s| crate::agent::contract::dto::SessionMetadata {
                id: s.id,
                title: s
                    .title
                    .as_deref()
                    .and_then(crate::agent::contract::display_state::sanitize_session_title)
                    .map(str::to_owned)
                    .unwrap_or_else(|| LABEL.into()),
                updated_at: s.updated_at,
                updated_at_known: Some(true),
                runtime_id: Some(HOSTED_RUNTIME_ID.into()),
                ..Default::default()
            })
            .collect();
        for byo in crate::features::session_ports::list_byo_sessions(hub.dir(), hub.storage()) {
            if excluded.contains(&byo.session_id)
                || combined
                    .iter()
                    .any(|existing| existing.id == byo.session_id)
            {
                continue;
            }
            combined.push(crate::agent::contract::dto::SessionMetadata {
                id: byo.session_id,
                title: byo.title,
                updated_at: byo.updated_at,
                updated_at_known: Some(true),
                runtime_id: Some(byo.runtime_id),
                ..Default::default()
            });
        }
        combined.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        combined.truncate(limit);
        combined
    }

    /// `CloudAgentHistory`: the hosted target's locators, which need no
    /// discovery permission.
    #[allow(dead_code)]
    pub fn history_browser(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<HistoryBrowser>> {
        let hub = self.hosted.clone()?;
        Some(cx.new(|cx| HistoryBrowser::new(Rc::new(HostedHistory(hub)), true, window, cx)))
    }

    /// `CloudAgentHistory` browser for a specific warm Cloud Machine.
    pub fn history_browser_for_project(
        &self,
        project_id: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<HistoryBrowser>> {
        let hub = self.hub_for(project_id)?;
        Some(cx.new(|cx| HistoryBrowser::new(Rc::new(HostedHistory(hub)), true, window, cx)))
    }
}

/// Wires bidirectional chat-thread sync state and IM speaker attribution ONLY
/// onto built-in Cloud Agent conversations (`chat_with_hub`). Never attached to
/// Cloud BYO (Claude Code / Codex) or Local conversations.
fn attach_chat_app_sync(
    conv: &mut UnifiedChatConversation,
    project_id: String,
    window: &mut Window,
    cx: &mut gpui::Context<UnifiedChatConversation>,
) {
    use crate::features::chat_session::{ChatMessageOrigin, ChatSyncState};
    use crate::features::cloud::{
        chat_platform_logo, chat_platform_name, global_chat_sessions, read_global_chat_sessions,
    };

    let index = global_chat_sessions(cx);
    let pid_refresh = project_id.clone();
    index.update(cx, |idx, cx| idx.refresh_project(&pid_refresh, cx));
    cx.observe_in(&index, window, |s, _, window, cx| {
        s.refresh_chat_sync(window, cx);
    })
    .detach();

    let pid_read = project_id.clone();
    let provider = Rc::new(move |session_id: &str, cx: &App| {
        let Some(idx) = read_global_chat_sessions(cx) else {
            return (None, std::collections::HashMap::new());
        };
        let can_manage = idx.can_manage(&pid_read);
        let sync = idx.session_link(&pid_read, session_id).map(|link| {
            let (logo_asset, logo_fills) = chat_platform_logo(link.platform);
            ChatSyncState {
                platform_wire: link.platform.wire().to_owned(),
                app_name: chat_platform_name(link.platform),
                logo_asset,
                logo_fills,
                chat_name: link.chat_name.clone(),
                synced: link.synced,
                active: link.active,
                can_toggle: can_manage,
                can_approve_in_chat: link.can_approve_in_chat,
            }
        });
        let origins = idx
            .run_origins_for_project(&pid_read)
            .into_iter()
            .filter(|(_, r)| r.session_id == session_id)
            .map(|(run_id, r)| {
                let (logo_asset, logo_fills) = chat_platform_logo(r.platform);
                (
                    run_id,
                    ChatMessageOrigin {
                        platform_wire: r.platform.wire().to_owned(),
                        app_name: chat_platform_name(r.platform),
                        logo_asset,
                        logo_fills,
                        asker_label: r.asker_label.unwrap_or_default(),
                        chat_name: r.chat_name,
                    },
                )
            })
            .collect();
        (sync, origins)
    });

    let pid_toggle = project_id;
    let on_toggle = Rc::new(
        move |session_id: &str, synced: bool, _window: &mut Window, cx: &mut App| {
            global_chat_sessions(cx).update(cx, |idx, cx| {
                idx.set_sync(&pid_toggle, session_id, synced, cx)
            });
        },
    );

    conv.set_chat_sync_hooks(provider, on_toggle, window, cx);
}

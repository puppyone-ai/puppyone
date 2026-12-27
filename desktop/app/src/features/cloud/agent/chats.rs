//! Multi-machine Cloud Computer chat registry (`CloudComputerChats`): tracks
//! connected Cloud Projects, Channel 2 media sources, and opens every Cloud
//! Computer chat (both the built-in PuppyOne Agent and pinned CLIs) over the
//! computer's PuppyOne Server (`CloudComputerSessionPort`).
use super::picker::attach_cloud_picker;
use crate::agent::contract::local_installation::Installation;
use crate::agent::contract::runtime::Runtime;
use crate::agent::contract::dto::SessionMetadata;
use crate::agent::contract::session_port::{
    AgentSessionPort, AttachmentKind, InlineAttachment, InputPart,
};
use crate::features::chat_session::{
    HistoryBrowser, PortHistory, UnifiedChatConversation, UnifiedChatItem,
    UnifiedSessionController, WorkspaceMediaSource,
};
use crate::features::cloud::agent_compute::{
    self, AgentChoice, agent_label, built_in_agent, cloud_computer_name, global_computer_agents,
    is_built_in_agent,
};
use crate::wake::Wake;
use crate::workspace::Workspace;
use po_client::cloud_access::chat_metadata::{AgentTarget, CloudAttachment};
use gpui::{App, AppContext as _, Entity, WeakEntity, Window};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// Display label of the default built-in Agent on a Cloud Computer.
pub const CLOUD_AGENT_LABEL: &str = "PuppyOne Agent";
/// Icon key of the default built-in Agent on a Cloud Computer.
pub const CLOUD_AGENT_ICON_KEY: &str = "puppyone-agent";
/// Synthetic installation id of the default built-in Agent in Cloud pickers.
pub const CLOUD_AGENT_INSTALLATION_ID: &str = "puppyone-cloud-agent";

/// The built-in Agent's creation recipe for a Cloud Computer launcher.
pub fn hosted_installation() -> Installation {
    Installation {
        runtime: Runtime::PUPPYONE,
        id: CLOUD_AGENT_INSTALLATION_ID,
        label: CLOUD_AGENT_LABEL.into(),
        executable: PathBuf::new(),
        chat: true,
    }
}

struct CloudProjectSlot {
    isolated_root: PathBuf,
    current_user: Option<String>,
    team_machine: bool,
    workbench: Option<String>,
}

/// Multi-machine Cloud Computer chat registry in one window.
///
/// Tracks per-project metadata (isolated IDE workbench root, signed-in user,
/// team-machine flag, attached workbench id) and Channel 2 media sources while
/// every conversation runs over the computer's PuppyOne Server
/// (`CloudComputerSessionPort`).
#[derive(Default)]
pub struct CloudComputerChats {
    /// Focused Cloud Project in IDE View's isolated right-sidebar slot.
    focused: Option<String>,
    /// Registered Cloud Projects indexed by `project_id`.
    projects: HashMap<String, CloudProjectSlot>,
    /// Channel 2 media sources per Cloud Machine `project_id`.
    media_sources: HashMap<String, WorkspaceMediaSource>,
    /// Live Cloud conversations indexed by `project_id` so newly attached
    /// Cloud Workspaces immediately unlock inline/viewed images.
    conversations: RefCell<HashMap<String, Vec<WeakEntity<UnifiedChatConversation>>>>,
}

impl CloudComputerChats {
    /// Registers (or updates in place) `target` in the multi-machine registry
    /// without disturbing any other Cloud Machine.
    pub fn register(&mut self, target: &AgentTarget) -> (PathBuf, bool) {
        let isolated_root = PathBuf::from(format!(
            "puppyone-cloud-agent-{}",
            blake3::hash(target.storage.as_bytes()).to_hex()
        ));
        if let Some(slot) = self.projects.get_mut(&target.project) {
            slot.current_user = Some(target.binding.user.clone());
            if target.workbench.is_some() {
                slot.workbench = target.workbench.clone();
            }
            return (slot.isolated_root.clone(), false);
        }
        self.projects.insert(
            target.project.clone(),
            CloudProjectSlot {
                isolated_root: isolated_root.clone(),
                current_user: Some(target.binding.user.clone()),
                team_machine: false,
                workbench: target.workbench.clone(),
            },
        );
        (isolated_root, true)
    }

    /// Registers a test/dev-capture Cloud Project directly as focused.
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn register_test_project(&mut self, project_id: &str) -> PathBuf {
        let root = PathBuf::from(format!("puppyone-cloud-agent-test-{project_id}"));
        self.projects.insert(
            project_id.to_owned(),
            CloudProjectSlot {
                isolated_root: root.clone(),
                current_user: None,
                team_machine: false,
                workbench: Some("wb-test".into()),
            },
        );
        self.focused = Some(project_id.to_owned());
        root
    }

    pub fn has_project(&self, project_id: &str) -> bool {
        self.projects.contains_key(project_id)
    }

    #[cfg(test)]
    pub fn has_workbench(&self, project_id: &str) -> bool {
        self.projects
            .get(project_id)
            .is_some_and(|slot| slot.workbench.is_some())
    }

    pub fn detach_workbench(&mut self, project_id: &str) -> bool {
        if let Some(slot) = self.projects.get_mut(project_id)
            && slot.workbench.is_some()
        {
            slot.workbench = None;
            return true;
        }
        false
    }

    pub fn set_team_machine(&mut self, project_id: &str, team: bool) {
        if let Some(slot) = self.projects.get_mut(project_id) {
            slot.team_machine = team;
        }
    }

    pub fn is_team_machine(&self, project_id: &str) -> bool {
        self.projects
            .get(project_id)
            .is_some_and(|slot| slot.team_machine)
    }

    pub fn current_user(&self, project_id: &str) -> Option<&str> {
        self.projects
            .get(project_id)
            .and_then(|slot| slot.current_user.as_deref())
    }

    pub fn root_for(&self, project_id: &str) -> Option<PathBuf> {
        self.projects
            .get(project_id)
            .map(|slot| slot.isolated_root.clone())
    }

    pub fn focus_project(&mut self, project_id: &str) -> bool {
        if self.projects.contains_key(project_id) {
            self.focused = Some(project_id.to_owned());
            true
        } else {
            false
        }
    }

    pub fn warm_projects(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.projects.keys().cloned().collect();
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

    pub fn remove_project(&mut self, project_id: &str) {
        if self.focused.as_deref() == Some(project_id) {
            self.focused = None;
        }
        self.projects.remove(project_id);
        self.media_sources.remove(project_id);
        self.conversations.borrow_mut().remove(project_id);
    }

    pub fn clear_all(&mut self) {
        self.focused = None;
        self.projects.clear();
        self.media_sources.clear();
        self.conversations.borrow_mut().clear();
    }

    pub fn project(&self) -> Option<String> {
        self.focused.clone()
    }

    pub fn close(&mut self) {
        self.focused = None;
    }

    pub fn is_open(&self) -> bool {
        self.focused.is_some()
    }

    /// Opens a fresh or restored chat on `project_id`'s cloud computer (either
    /// the built-in PuppyOne Agent or one of the computer's pinned CLIs)
    /// through the computer's PuppyOne Server ([`CloudComputerSessionPort`]).
    ///
    /// Opening an empty draft wakes nothing; its first turn (or restoring a
    /// saved session) reaches the computer's Server over SSH Channel 1.
    #[allow(clippy::too_many_arguments)]
    pub fn computer_chat_for_project(
        &self,
        project_id: &str,
        tab_root: &Path,
        restore_session_id: Option<&str>,
        agent: &str,
        model: Option<String>,
        initial_mode: Option<String>,
        initial_prompt: Option<String>,
        initial_attachments: Vec<CloudAttachment>,
        shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        let store = global_computer_agents(cx);
        let effort = store
            .read(cx)
            .project(project_id)
            .and_then(|p| p.efforts.get(agent).cloned());
        let choice = AgentChoice {
            agent: agent.to_owned(),
            model,
            effort,
        };
        let port = agent_compute::store::computer_port(&store, project_id, choice, cx)?;
        let current_user = self
            .current_user(project_id)
            .map(str::to_owned)
            .or_else(|| {
                crate::features::cloud::account::broker_and_binding(cx).map(|(_, b)| b.user)
            });
        let media_source = self.media_sources.get(project_id).cloned();
        let (wake, changes) = Wake::channel();
        let port_dyn: Arc<dyn AgentSessionPort> = port.clone();
        let controller = UnifiedSessionController::new(
            port_dyn,
            restore_session_id.map(str::to_owned),
            current_user,
            wake,
        );
        if restore_session_id.is_none() && shared {
            controller.set_shared(true);
        }
        let mut parts: Vec<InputPart> = Vec::new();
        if let Some(prompt) = initial_prompt
            && !prompt.trim().is_empty()
        {
            parts.push(InputPart::Text { text: prompt });
        }
        for att in initial_attachments {
            parts.push(InputPart::Attachment(InlineAttachment {
                kind: AttachmentKind::Image,
                name: att.name,
                mime_type: att.mime_type,
                data_base64: att.data_base64,
            }));
        }
        let has_initial_submit = !parts.is_empty();
        if has_initial_submit {
            if restore_session_id.is_none()
                && let Some(mode) = initial_mode
            {
                controller.set_turn_mode(mode);
            }
            controller.submit(parts).map_err(|err| err.message)?;
        }
        let built_in = is_built_in_agent(agent);
        let pinned = restore_session_id.is_some() || has_initial_submit || !built_in;
        let project = project_id.to_owned();
        let project_for_sync = project_id.to_owned();
        let conversation = cx.new(|cx| {
            let mut conv =
                UnifiedChatConversation::new(controller, changes, media_source, window, cx);
            attach_cloud_picker(&mut conv, project, port, pinned, window, cx);
            if built_in {
                attach_chat_app_sync(&mut conv, project_for_sync, restore_session_id, window, cx);
            }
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

    /// Cached recent sessions reported by `project_id`'s Server, newest first
    /// (pure memory read, no network calls).
    pub fn cached_recent_sessions_for_project(
        &self,
        project_id: &str,
        excluded: &[String],
        limit: usize,
        cx: &App,
    ) -> Vec<SessionMetadata> {
        let Some(store) = cx.try_global::<agent_compute::store::GlobalComputerAgents>() else {
            return Vec::new();
        };
        let Some(project) = store.0.read(cx).project(project_id) else {
            return Vec::new();
        };
        let mut combined: Vec<SessionMetadata> = project
            .chats
            .iter()
            .filter(|s| !excluded.contains(&s.id))
            .filter_map(|s| {
                let runtime_id = s.provider_id.as_ref().filter(|id| !id.trim().is_empty())?;
                Some(SessionMetadata {
                    id: s.id.clone(),
                    title: s
                        .title
                        .as_deref()
                        .and_then(crate::agent::contract::display_state::sanitize_session_title)
                        .map(str::to_owned)
                        .unwrap_or_else(|| agent_label(runtime_id)),
                    updated_at: s.updated_at.clone(),
                    updated_at_known: Some(true),
                    runtime_id: Some(runtime_id.clone()),
                    ..Default::default()
                })
            })
            .collect();
        combined.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        combined.truncate(limit);
        combined
    }

    /// History browser for `project_id`, listing conversations directly from
    /// the computer's PuppyOne Server over Channel 1 ([`PortHistory`]).
    pub fn history_browser_for_project(
        &self,
        project_id: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<HistoryBrowser>> {
        let store = global_computer_agents(cx);
        let choice = AgentChoice {
            agent: built_in_agent(),
            model: None,
            effort: None,
        };
        let port: Arc<dyn AgentSessionPort> =
            agent_compute::store::computer_port(&store, project_id, choice, cx).ok()?;
        let name = cloud_computer_name(project_id, cx);
        let history = PortHistory::new(port, name);
        Some(cx.new(|cx| HistoryBrowser::new(Rc::new(history), true, window, cx)))
    }
}

/// Enrich built-in cloud conversations with their chat source and speaker.
/// Only non-Slack sources may offer an outbound sync control.
fn attach_chat_app_sync(
    conv: &mut UnifiedChatConversation,
    project_id: String,
    session_id: Option<&str>,
    window: &mut Window,
    cx: &mut gpui::Context<UnifiedChatConversation>,
) {
    use crate::features::chat_session::{ChatMessageOrigin, ChatSyncState};
    use crate::features::cloud::{
        chat_platform_logo, chat_platform_name, global_chat_sessions, read_global_chat_sessions,
    };

    let index = global_chat_sessions(cx);
    index.update(cx, |idx, cx| idx.refresh_origin(&project_id, session_id, cx));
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
                project_id: pid_read.clone(),
                platform_wire: link.platform.wire().to_owned(),
                app_name: chat_platform_name(link.platform),
                logo_asset,
                logo_fills,
                chat_name: link.chat_name.clone(),
                synced: link.platform.wire() != "slack" && link.synced,
                active: link.active,
                can_toggle: link.platform.wire() != "slack" && can_manage,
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

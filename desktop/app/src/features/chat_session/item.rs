//! Unified workbench item (`UnifiedChatItem`) implementing [`AgentBenchItem`]
//! for any [`UnifiedChatConversation`] — Local host (`po-agent`), Remote Host
//! (`russh`), Cloud Hosted (`cloud-pi`), and a cloud computer's own CLIs.
//!
//! All four chat backends mount inside `AgentBench` through this single item type.
#![allow(dead_code)]
use super::conversation::{UnifiedChatConversation, UnifiedChatEvent};
use super::presentation::AgentChatTabPresentation;
use crate::features::agent_bench::{
    AgentBench, AgentBenchEvent, AgentBenchItem, CloseCopy, CloseDecision, ItemKind, ItemSnapshot,
    ItemStatus, RetainedItem,
};
use crate::features::settings::PreferencesStore;
use crate::localization::{t as tr, tf};
use futures_util::future::LocalBoxFuture;
use gpui::{AnyView, App, Context, Entity, Subscription, Window};
use std::path::PathBuf;
use std::rc::Rc;

/// `presentAgentChatWorkbenchItem(presentation, agentLabel)`.
pub fn present_agent_chat_workbench_item(
    presentation: &AgentChatTabPresentation,
    agent_label: &str,
) -> ItemSnapshot {
    let status = if presentation.running {
        ItemStatus::Running
    } else {
        match presentation.status_code.as_str() {
            "checking" => ItemStatus::Starting,
            "needs-repair" => ItemStatus::Error,
            _ => ItemStatus::Idle,
        }
    };
    let detail = match &presentation.runtime_label {
        Some(label) if !label.is_empty() => format!("{label} — {}", presentation.status_code),
        _ => presentation.status_code.clone(),
    };
    let accessible_label = [
        presentation.title.as_str(),
        presentation
            .runtime_label
            .as_deref()
            .filter(|label| !label.is_empty())
            .unwrap_or(agent_label),
        presentation.status_code.as_str(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" — ");
    let stand_in = presentation.title.trim().is_empty()
        || presentation.title == tr("agent.header.newChat")
        || presentation.runtime_label.as_deref() == Some(presentation.title.as_str())
        || crate::agent::contract::display_state::is_placeholder_session_title(
            &presentation.title,
            presentation.runtime_label.as_deref().unwrap_or(agent_label),
        );
    ItemSnapshot {
        own_title: !stand_in,
        title: presentation.title.clone(),
        accessible_label,
        detail: Some(detail),
        icon_key: presentation.runtime_icon_key.clone(),
        status,
        running: presentation.running,
        waiting: presentation.waiting,
        resource_id: presentation.session_id.clone(),
    }
}

/// The close dialog of a chat tab: a blocked one (an unconfirmed hosted
/// submission) keeps the tab; a running one asks to close it.
pub fn agent_chat_close_copy(blocked: bool, title: String) -> CloseCopy {
    if blocked {
        return CloseCopy {
            title: tr("cloud.agent.pendingTitle").into(),
            detail: tr("cloud.agent.pendingDetail"),
            action: tr("agent.closeDialog.keepOpen"),
            blocked: true,
        };
    }
    CloseCopy {
        title: tf("agent.closeDialog.activeTitle", &[("title", title.into())]),
        detail: tr("agent.closeDialog.activeDetail"),
        action: tr("common.action.close"),
        blocked: false,
    }
}

/// Optional async session-release callback invoked when a tab commits closing.
pub type CommitCloseFn = Rc<dyn Fn() -> LocalBoxFuture<'static, bool>>;

/// One unified chat tab mounted inside `AgentBench`.
#[derive(Clone)]
pub struct UnifiedChatItem {
    conversation: Entity<UnifiedChatConversation>,
    root: PathBuf,
    preferences: Option<Entity<PreferencesStore>>,
    commit_close: Option<CommitCloseFn>,
    was_command_target: std::cell::Cell<bool>,
}

impl UnifiedChatItem {
    pub fn new(conversation: Entity<UnifiedChatConversation>, root: PathBuf) -> Self {
        Self {
            conversation,
            root,
            preferences: None,
            commit_close: None,
            was_command_target: std::cell::Cell::new(false),
        }
    }

    pub fn with_preferences(mut self, preferences: Option<Entity<PreferencesStore>>) -> Self {
        self.preferences = preferences;
        self
    }

    pub fn with_commit_close(mut self, commit_close: Option<CommitCloseFn>) -> Self {
        self.commit_close = commit_close;
        self
    }

    pub fn conversation(&self) -> &Entity<UnifiedChatConversation> {
        &self.conversation
    }

    #[cfg(feature = "dev-capture")]
    pub fn visual_fixture(populated: bool, window: &mut Window, cx: &mut App) -> Self {
        use gpui::AppContext as _;
        Self::new(
            cx.new(|cx| UnifiedChatConversation::visual_fixture(populated, window, cx)),
            PathBuf::new(),
        )
    }

    #[cfg(feature = "dev-capture")]
    pub fn lab_fixture(scenario: &str, window: &mut Window, cx: &mut App) -> Self {
        use gpui::AppContext as _;
        Self::new(
            cx.new(|cx| UnifiedChatConversation::lab_fixture(scenario, window, cx)),
            PathBuf::new(),
        )
    }

    #[cfg(feature = "dev-capture")]
    pub fn visual_fixture_chat_sync_variant(
        variant: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        use gpui::AppContext as _;
        Self::new(
            cx.new(|cx| {
                UnifiedChatConversation::visual_fixture_chat_sync_variant(variant, window, cx)
            }),
            PathBuf::new(),
        )
    }
}

impl AgentBenchItem for UnifiedChatItem {
    fn composing(&self, window: &mut Window, cx: &mut App) -> bool {
        self.conversation
            .read(cx)
            .composer
            .clone()
            .update(cx, |s, cx| s.composing(window, cx))
    }
    fn set_skin(&self, skin: std::sync::Arc<crate::features::ui_templates::Skin>, cx: &mut App) {
        if !std::sync::Arc::ptr_eq(&self.conversation.read(cx).skin, &skin) {
            self.conversation
                .update(cx, |chat, cx| chat.apply_skin(skin, cx));
        }
    }

    fn kind(&self) -> ItemKind {
        ItemKind::Chat
    }

    fn snapshot(&self, cx: &App) -> ItemSnapshot {
        match self.conversation.read(cx).presentation() {
            Some(presentation) => present_agent_chat_workbench_item(presentation, tr("agent.name")),
            None => {
                let title = tr("agent.header.newChat").to_string();
                ItemSnapshot {
                    accessible_label: title.clone(),
                    title,
                    detail: None,
                    icon_key: None,
                    status: ItemStatus::Idle,
                    running: false,
                    waiting: false,
                    own_title: false,
                    resource_id: None,
                }
            }
        }
    }

    fn view(&self) -> AnyView {
        self.conversation.clone().into()
    }

    fn retained(&self, cx: &App) -> RetainedItem {
        let (runtime_id, runtime, thread, title) = self.conversation.read(cx).retained_info();
        RetainedItem::Chat {
            runtime_id,
            runtime: runtime.to_provider_id(),
            thread,
            title,
        }
    }

    fn close_decision(&self, cx: &App) -> CloseDecision {
        self.conversation.read(cx).close_decision()
    }

    fn close_copy(&self, blocked: bool, title: String) -> CloseCopy {
        agent_chat_close_copy(blocked, title)
    }

    fn commit_close(&self) -> Option<LocalBoxFuture<'static, bool>> {
        self.commit_close.as_ref().map(|f| f())
    }

    fn set_presentation(
        &self,
        presented: bool,
        command_target: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Bench notifications also follow every dialog key, sibling update
        // and status change. Only a new command target should take focus.
        let active = presented && command_target;
        let was_active = self.was_command_target.replace(active);
        self.conversation.update(cx, |c, cx| {
            c.set_presentation(presented, command_target, window, cx);
            if active && !was_active && !c.reports_agent_state() {
                c.focus_composer(window, cx);
            }
        });
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.conversation
            .update(cx, |c, cx| c.focus_composer(window, cx));
    }

    fn watch(&self, cx: &mut Context<AgentBench>) -> Subscription {
        let root = self.root.clone();
        let preferences = self.preferences.clone();
        cx.subscribe(&self.conversation, move |_, _, event, cx| match event {
            UnifiedChatEvent::Presentation => cx.notify(),
            UnifiedChatEvent::OpenFile(path) => cx.emit(AgentBenchEvent::OpenAgentFile {
                root: root.clone(),
                path: path.clone(),
            }),
            UnifiedChatEvent::OpenUrl(url) => cx.emit(AgentBenchEvent::OpenAgentUrl(url.clone())),
            UnifiedChatEvent::ForkTask { title, owner_name } => {
                cx.emit(AgentBenchEvent::ForkCloudTask {
                    root: root.clone(),
                    title: title.clone(),
                    owner_name: owner_name.clone(),
                })
            }
            UnifiedChatEvent::ComputeIntent { submit } => {
                cx.emit(AgentBenchEvent::CloudComputeIntent {
                    root: root.clone(),
                    submit: *submit,
                })
            }
            UnifiedChatEvent::OpenModelConnections => {
                cx.emit(AgentBenchEvent::OpenModelConnections)
            }
            UnifiedChatEvent::OpenAccount => cx.emit(AgentBenchEvent::OpenAccount),
            UnifiedChatEvent::PreferredRuntime(runtime) => {
                if let Some(store) = &preferences {
                    let runtime = runtime.clone();
                    store.update(cx, |store, cx| {
                        store.change(
                            |p| {
                                p.agent_routing = p.agent_routing.select_runtime(runtime.as_deref())
                            },
                            cx,
                        )
                    });
                }
            }
            UnifiedChatEvent::PreferredRoute(patch) => {
                if let Some(store) = &preferences {
                    let patch = patch.clone();
                    store.update(cx, |store, cx| {
                        store.change(
                            |p| p.agent_routing = p.agent_routing.set_preferred_route(&patch),
                            cx,
                        )
                    });
                }
            }
        })
    }
}

#[cfg(test)]
mod unit_tests {
    use super::present_agent_chat_workbench_item;
    use crate::features::agent_bench::ItemStatus;
    use crate::features::chat_session::AgentChatTabPresentation;

    fn presentation(
        status: &str,
        running: bool,
        runtime: Option<&str>,
    ) -> AgentChatTabPresentation {
        AgentChatTabPresentation {
            title: "Review".into(),
            runtime_label: runtime.map(str::to_string),
            runtime_icon_key: Some("codex".into()),
            session_id: Some("session-1".into()),
            status_code: status.into(),
            running,
            waiting: false,
        }
    }

    #[test]
    fn the_item_snapshot_maps_status_and_labels_like_the_product() {
        let snapshot = present_agent_chat_workbench_item(
            &presentation("ready", false, Some("Codex")),
            "Agent",
        );
        assert_eq!(snapshot.status, ItemStatus::Idle);
        assert_eq!(snapshot.detail.as_deref(), Some("Codex — ready"));
        assert_eq!(snapshot.accessible_label, "Review — Codex — ready");
        assert_eq!(snapshot.resource_id.as_deref(), Some("session-1"));
        let running =
            present_agent_chat_workbench_item(&presentation("needs-repair", true, None), "Agent");
        assert_eq!(running.status, ItemStatus::Running);
        assert_eq!(running.detail.as_deref(), Some("needs-repair"));
        assert_eq!(running.accessible_label, "Review — Agent — needs-repair");
        let checking =
            present_agent_chat_workbench_item(&presentation("checking", false, None), "Agent");
        assert_eq!(checking.status, ItemStatus::Starting);
        let repair =
            present_agent_chat_workbench_item(&presentation("needs-repair", false, None), "Agent");
        assert_eq!(repair.status, ItemStatus::Error);
    }
}

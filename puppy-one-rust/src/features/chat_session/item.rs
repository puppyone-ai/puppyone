//! Unified workbench item (`UnifiedChatItem`) implementing [`AgentBenchItem`]
//! for any [`UnifiedChatConversation`] backed by `Arc<dyn AgentSessionPort>` +
//! optional Channel 2 [`WorkspaceMediaSource`].
//!
//! Allows Local, Remote Host (`russh`), Cloud Hosted (`cloud-pi`), and Cloud
//! Personal BYO chat sessions to mount inside `AgentBench` through a single
//! item type.
#![allow(dead_code)]
use super::conversation::{UnifiedChatConversation, UnifiedChatEvent};
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::agent::contract::session_port::SessionClosePolicy;
use crate::features::agent_bench::{
    AgentBench, AgentBenchEvent, AgentBenchItem, CloseCopy, CloseDecision, ItemKind, ItemSnapshot,
    ItemStatus, RetainedItem,
};
use crate::features::desktop_agent::{agent_chat_close_copy, present_agent_chat_workbench_item};
use crate::features::settings::PreferencesStore;
use crate::localization::t as tr;
use futures_util::future::LocalBoxFuture;
use gpui::{AnyView, App, Context, Entity, Subscription, Window};
use std::path::PathBuf;
use std::rc::Rc;

/// Optional async session-release callback invoked when a tab commits closing.
pub type CommitCloseFn = Rc<dyn Fn() -> LocalBoxFuture<'static, bool>>;

/// One unified Channel 1 chat tab mounted inside `AgentBench`.
#[derive(Clone)]
pub struct UnifiedChatItem {
    conversation: Entity<UnifiedChatConversation>,
    root: PathBuf,
    preferences: Option<Entity<PreferencesStore>>,
    commit_close: Option<CommitCloseFn>,
}

impl UnifiedChatItem {
    pub fn new(conversation: Entity<UnifiedChatConversation>, root: PathBuf) -> Self {
        Self {
            conversation,
            root,
            preferences: None,
            commit_close: None,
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
}

impl AgentBenchItem for UnifiedChatItem {
    fn kind(&self) -> ItemKind {
        ItemKind::Chat
    }

    fn snapshot(&self, cx: &App) -> ItemSnapshot {
        match self.conversation.read(cx).presentation() {
            Some(presentation) => {
                present_agent_chat_workbench_item(presentation, tr("agent.name"))
            }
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
        let conv = self.conversation.read(cx);
        let presentation = conv.presentation().cloned();
        let snap = conv.controller().snapshot();
        let runtime_id = snap.selected_provider_id;
        RetainedItem::Chat {
            runtime_id,
            runtime: presentation
                .as_ref()
                .and_then(|p| p.runtime_icon_key.as_deref())
                .and_then(Runtime::from_icon_key)
                .unwrap_or(Runtime::PuppyOne),
            thread: presentation.as_ref().and_then(|p| p.session_id.clone()),
            title: presentation.map(|p| p.title).unwrap_or_default(),
        }
    }

    fn close_decision(&self, cx: &App) -> CloseDecision {
        let ctrl = self.conversation.read(cx).controller();
        let snap = ctrl.snapshot();
        match snap.capabilities.close_policy {
            SessionClosePolicy::AlwaysAllow => CloseDecision::Close,
            SessionClosePolicy::BlockWhileUnconfirmed => {
                if snap.can_release {
                    CloseDecision::Close
                } else {
                    CloseDecision::Blocked
                }
            }
            SessionClosePolicy::ConfirmWhileRunning => {
                if snap.running() || snap.submitting {
                    CloseDecision::Confirm
                } else {
                    CloseDecision::Close
                }
            }
        }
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
        self.conversation.update(cx, |c, cx| {
            c.set_presentation(presented, command_target, window, cx);
            if presented {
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
                            |p| p.agent_routing = p.agent_routing.select_runtime(runtime.as_deref()),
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

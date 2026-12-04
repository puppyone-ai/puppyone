//! Unified workbench item (`UnifiedChatItem`) implementing [`AgentBenchItem`]
//! for any [`UnifiedChatConversation`] backed by `Arc<dyn AgentSessionPort>` +
//! optional Channel 2 [`WorkspaceMediaSource`].
//!
//! Allows Local, Remote Host (`russh`), and Cloud chat sessions to mount inside
//! `AgentBench` through a single item type.
#![allow(dead_code)]
use super::conversation::{UnifiedChatConversation, UnifiedChatEvent};
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::features::agent_bench::{
    AgentBench, AgentBenchEvent, AgentBenchItem, CloseCopy, CloseDecision, ItemKind, ItemSnapshot,
    ItemStatus, RetainedItem,
};
use crate::features::desktop_agent::{agent_chat_close_copy, present_agent_chat_workbench_item};
use crate::localization::t as tr;
use gpui::{AnyView, App, Context, Entity, Subscription, Window};
use std::path::PathBuf;

/// One unified Channel 1 chat tab mounted inside `AgentBench`.
#[derive(Clone)]
pub struct UnifiedChatItem {
    conversation: Entity<UnifiedChatConversation>,
    root: PathBuf,
}

impl UnifiedChatItem {
    pub fn new(conversation: Entity<UnifiedChatConversation>, root: PathBuf) -> Self {
        Self { conversation, root }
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
        let runtime_id = conv.controller().snapshot().selected_provider_id;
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
        if self.conversation.read(cx).controller().can_release() {
            CloseDecision::Close
        } else {
            CloseDecision::Blocked
        }
    }

    fn close_copy(&self, blocked: bool, title: String) -> CloseCopy {
        agent_chat_close_copy(blocked, title)
    }

    fn set_presentation(
        &self,
        presented: bool,
        _command_target: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if presented {
            self.conversation
                .update(cx, |c, cx| c.focus_composer(window, cx));
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.conversation
            .update(cx, |c, cx| c.focus_composer(window, cx));
    }

    fn watch(&self, cx: &mut Context<AgentBench>) -> Subscription {
        let root = self.root.clone();
        cx.subscribe(&self.conversation, move |_, _, event, cx| match event {
            UnifiedChatEvent::Presentation => cx.notify(),
            UnifiedChatEvent::OpenFile(path) => cx.emit(AgentBenchEvent::OpenAgentFile {
                root: root.clone(),
                path: path.clone(),
            }),
            UnifiedChatEvent::OpenUrl(url) => cx.emit(AgentBenchEvent::OpenAgentUrl(url.clone())),
        })
    }
}

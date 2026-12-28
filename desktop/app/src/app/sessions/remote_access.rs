//! Window-local access to the selected remote folder. Presence tells us when
//! a peer goes offline, but a heartbeat alone never makes a failed open ready.
use super::*;
use crate::agent::contract::session_port::SessionBindingMode;
use crate::app::explorer::{ExplorerSession, SwitchingTarget};
use crate::features::chat_session::UnifiedChatConversation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum RemoteAccess {
    Connecting,
    Ready,
    Reconnecting,
    Offline,
    Failed,
}

/// Only cold opens can take over the canvas. A retained file tree or a
/// readable transcript must remain mounted if its sibling channel fails.
#[derive(PartialEq, Eq)]
pub(super) struct RemoteOpen {
    target: WorkspaceTarget,
    failure: Option<String>,
}

impl RemoteOpen {
    fn read(files: &ExplorerSession) -> Option<Self> {
        let SwitchingTarget::Remote {
            device_id,
            folder_id,
            ..
        } = files.switching_target()?
        else {
            return None;
        };
        Some(Self {
            target: WorkspaceTarget::Remote {
                device_id: device_id.clone(),
                folder_id: folder_id.clone(),
            },
            failure: files.switching_error().map(|(_, reason)| reason.to_owned()),
        })
    }
}

impl Sessions {
    pub(in crate::app) fn observe_remote_open(
        &mut self,
        files: &Entity<ExplorerSession>,
        cx: &mut Context<Self>,
    ) {
        self.remote_open = RemoteOpen::read(files.read(cx));
        cx.observe(files, |s, files, cx| {
            let open = RemoteOpen::read(files.read(cx));
            if s.remote_open != open {
                s.remote_open = open;
                cx.notify();
            }
        })
        .detach();
    }

    fn restoring_chat(&self, cx: &App) -> Option<Entity<UnifiedChatConversation>> {
        let card = self.library.card(self.shown()?)?;
        let [session] = card.sessions.as_slice() else {
            return None;
        };
        let bench = self.workbench.read(cx);
        let tab = self.live.get(&session.id)?.tab;
        if bench.active_tab() != Some(tab) {
            return None;
        }
        let view = bench
            .active_item_view(ItemKind::Chat)?
            .downcast::<UnifiedChatConversation>()
            .ok()?;
        let chat = view.read(cx).controller().snapshot();
        (matches!(chat.binding_mode, SessionBindingMode::Restoring { .. })
            && chat.is_empty_conversation())
        .then_some(view)
    }

    pub(in crate::app) fn remote_access(&self, cx: &App) -> Option<RemoteAccess> {
        let Machine::Remote(device) = self.context().machine() else {
            return None;
        };
        let catalog = crate::features::computers::current(cx)?;
        let peer = catalog.other_device(device)?;
        if !catalog.reachable(peer, cx) {
            return Some(RemoteAccess::Offline);
        }
        let (_, folder) = self.context().workspace()?.remote_target()?;
        let Some(open) = self
            .remote_open
            .as_ref()
            .filter(|o| o.target.matches_remote(device, folder))
        else {
            return Some(RemoteAccess::Ready);
        };
        let unavailable = self
            .remote_history
            .as_ref()
            .is_some_and(|h| h.matches(device, folder) && h.unavailable());
        // A permission, unsupported-directory or chat-only error belongs to
        // that feature. Do not infer a shared outage from localized strings.
        if open.failure.is_none() {
            return Some(if unavailable {
                RemoteAccess::Reconnecting
            } else {
                RemoteAccess::Connecting
            });
        }
        let cold = self
            .shown()
            .and_then(|id| self.library.card(id))
            .is_none_or(|card| card.is_draft())
            || self.restoring_chat(cx).is_some();
        Some(if unavailable && cold {
            RemoteAccess::Failed
        } else {
            RemoteAccess::Ready
        })
    }

    pub(super) fn connection_notice(&self, cx: &App) -> Option<ChatNotice> {
        if self.remote_access(cx) != Some(RemoteAccess::Failed) {
            return None;
        }
        let catalog = crate::features::computers::current(cx)?;
        let peer = catalog.other_device(self.context().machine().remote_id()?)?;
        Some(ChatNotice::Connection {
            platform: peer.platform.clone(),
            name: catalog.device_label(peer),
            reason: self.remote_open.as_ref()?.failure.clone()?,
            generation: self.context().generation(),
        })
    }

    pub(in crate::app) fn retry_remote(
        &mut self,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> Option<(String, String)> {
        if !self.context().is_current(generation)
            || self.remote_access(cx) != Some(RemoteAccess::Failed)
        {
            return None;
        }
        let (device, folder) = self.context().workspace()?.remote_target()?;
        let target = (device.to_owned(), folder.to_owned());
        if let Some(chat) = self.restoring_chat(cx) {
            let controller = chat.read(cx).controller();
            if controller
                .snapshot()
                .diagnostic
                .is_some_and(|d| d.retryable)
            {
                controller.retry();
            }
        }
        self.wake_remote_history();
        self.remote_open.as_mut()?.failure = None;
        cx.notify();
        Some(target)
    }
}

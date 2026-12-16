//! The board and composer belong to the draft. Each Agent owns its own
//! conversation in that folder, never another Agent's session or controls.
use super::window::Creative;
use crate::features::{
    agent_bench::AgentBenchItem,
    chat_session::{UnifiedChatEvent, session_menu::AgentChoice},
    local_agents::{agent_chat_runtime_id, hidden_agent_chat_runtime_ids},
};
use gpui::{Context, Window};
use std::rc::Rc;

impl Creative {
    pub(super) fn refresh_agent_rail(&self, keep_open: bool, cx: &mut Context<Self>) {
        let Some(item) = &self.chat else { return };
        let hidden = &self.prefs.read(cx).state.local_agents.hidden_agent_ids;
        let agents = self
            .installations
            .iter()
            .filter(|i| i.chat && (i.bundled() || !hidden.iter().any(|id| id == i.id)))
            .map(|i| AgentChoice {
                id: agent_chat_runtime_id(i),
                label: i.label.clone().into(),
                icon_key: i.runtime.icon_key().to_owned(),
                available: true,
                focus: None,
                attention: false,
                note: None,
            })
            .collect();
        let editor = cx.weak_entity();
        let choose = Rc::new(move |id: String, window: &mut Window, cx: &mut gpui::App| {
            let _ = editor.update(cx, |s, cx| s.open_chat(Some(id), window, cx));
        });
        item.conversation()
            .update(cx, |c, cx| c.set_agent_rail(agents, choose, keep_open, cx));
    }

    pub(super) fn start_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_chat(None, window, cx);
    }

    fn open_chat(&mut self, choice: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.draft.as_mut() else { return };
        let p = &self.prefs.read(cx).state;
        let hidden = p.local_agents.hidden_agent_ids.clone();
        let hidden_ids = hidden_agent_chat_runtime_ids(&hidden);
        let switching = choice.is_some();
        let runtime = choice
            .clone()
            .or_else(|| d.runtime.clone())
            .or_else(|| p.agent_routing.selected_runtime_id.clone())
            .filter(|id| !hidden_ids.contains(id) || (choice.is_none() && d.session.is_some()));
        let previous = self
            .chat
            .as_ref()
            .map(|item| item.conversation().read(cx).controller().snapshot());
        if let Some(snap) = &previous
            && (runtime.is_none()
                || runtime == snap.selected_provider_id
                || snap.running()
                || snap.submitting
                || snap.stopping
                || snap.pending_request_id.is_some())
        {
            return;
        }
        let document = previous.map(|snap| (snap.draft, snap.draft_mentions));
        let root = d.folder();
        let session = runtime.as_deref().and_then(|id| d.session_for(id));
        let routing = runtime.as_deref().map(|id| d.routing(id, &p.agent_routing));
        let payments = p.experimental.payments;
        self.chats.set_roots(vec![root.clone()]);
        // This editor follows the draft's choice, not the foreground project.
        self.chats
            .set_preferences(hidden, Default::default(), payments, cx);
        let item = match self.chats.creative_chat(
            &root,
            runtime.as_deref(),
            session.clone(),
            document,
            window,
            cx,
        ) {
            Ok(item) => item,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        if let Some(id) = choice
            && let Err(e) = d.remember(id, session)
        {
            drop(item.commit_close());
            self.error = Some(e);
            cx.notify();
            return;
        }
        self.error = None;
        let chat = item.conversation();
        cx.subscribe(chat, |s, chat, event: &UnifiedChatEvent, cx| {
            // A late restore or presentation from a replaced panel is stale.
            if s.chat
                .as_ref()
                .is_none_or(|item| item.conversation() != &chat)
            {
                return;
            }
            let Some(d) = &mut s.draft else { return };
            let result = match event {
                UnifiedChatEvent::Presentation => {
                    cx.notify();
                    let (runtime, _, session, _) = chat.read(cx).retained_info();
                    if let (Some(id), Some(sid)) = (runtime, session) {
                        d.remember(id, Some(sid))
                    } else {
                        Ok(())
                    }
                }
                UnifiedChatEvent::PreferredRuntime(Some(id)) => {
                    let routing = d.routing(id, &s.prefs.read(cx).state.agent_routing);
                    chat.update(cx, |c, cx| c.set_routing(routing, cx));
                    s.refresh_agent_rail(false, cx);
                    Ok(())
                }
                UnifiedChatEvent::PreferredRoute(patch) => {
                    let Some(id) = chat.read(cx).controller().snapshot().selected_provider_id
                    else {
                        return;
                    };
                    d.remember_route(id, patch)
                }
                _ => return,
            };
            if let Err(e) = result {
                s.error = Some(e);
                cx.notify();
            }
        })
        .detach();
        chat.update(cx, |c, cx| {
            c.present_creative(window, cx);
            if let Some(routing) = routing {
                c.set_routing(routing, cx);
            }
            c.focus_composer(window, cx)
        });
        if let Some(old) = self.chat.replace(item) {
            drop(old.commit_close());
        }
        self.refresh_agent_rail(switching, cx);
        cx.notify();
    }
}

//! A mention binds one target registration for Apps. The destination
//! checks individual grants at request time. Human file attachments stay local.
use super::{Choice, Peer};
use super::{
    DraftComputer, PromptMention, Target, UnifiedChatConversation, UnifiedSessionState, computers,
    local, mention, rows, t,
};
use crate::agent::contract::session_port::{ChatComputer, ComputerIntent};
use crate::features::chat_session::session::ComputerSelection;
use gpui::*;
use po_client::server_access::connections::ServerConnections;
use std::sync::Arc;

pub(crate) struct Resolved {
    servers: Arc<ServerConnections>,
    pub(crate) alias: String,
    target: Target,
}

impl Peer {
    pub(super) fn restore(&self, saved: &ChatComputer) -> Option<Choice> {
        self.choice().restore(saved)
    }
}

impl DraftComputer {
    /// A passive, account-bound snapshot. Reading it opens no tunnels.
    pub(in crate::features::chat_session) fn automatic_directory(
        &self,
        state: &UnifiedSessionState,
        cx: &App,
    ) -> Option<po_client::server_access::apps::managed::Directory> {
        if self.local_only
            || !local(state)
            || state.running()
            || state.submitting
            || !self.selected.is_empty()
            || !state.chat_computers.is_empty()
            || !state.capabilities.supports_chat_directory()
        {
            return None;
        }
        let catalog = computers::current(cx)?;
        Some(po_client::server_access::apps::managed::Directory {
            servers: catalog.servers()?,
            peers: catalog.others().cloned().collect(),
        })
    }

    pub(in crate::features::chat_session) fn selection(
        &self,
        state: &UnifiedSessionState,
        _window: &mut Window,
        cx: &mut Context<UnifiedChatConversation>,
    ) -> Result<Vec<ComputerSelection>, &'static str> {
        let unavailable = || t("agent.computer.unavailable");
        if !local(state) {
            return if !self.selected.is_empty() {
                Err(unavailable())
            } else {
                Ok(vec![])
            };
        }
        if self.local_only && (!self.selected.is_empty() || !state.chat_computers.is_empty()) {
            return Err(unavailable());
        }
        let multi = state.capabilities.supports_chat_computers();
        let mut selections = Vec::new();
        let explicit = if self.selected.is_empty() && !state.chat_computers.is_empty() {
            vec![]
        } else {
            self.resolve(&state.draft, &state.draft_mentions, cx)?
        };
        if !explicit.is_empty() {
            if (!multi && explicit.len() > 1)
                || (multi && state.session_id.is_some() && !state.chat_computers.is_empty())
            {
                return Err(unavailable());
            }
            for (resolved, choice) in explicit.into_iter().zip(&self.selected) {
                let intent = (multi || state.capabilities.supports_chat_computer()).then(|| {
                    ComputerIntent {
                        selection: choice.snapshot(),
                        explicit: true,
                    }
                });
                selections.push(resolved.for_turn(intent));
            }
        } else if !state.chat_computers.is_empty() {
            let catalog = rows(cx);
            for saved in &state.chat_computers {
                let Some((peer, choice)) = catalog
                    .iter()
                    .find_map(|p| p.restore(saved).map(|c| (p, c)))
                else {
                    // A missing peer cannot turn into authority on some other
                    // device. Explicit requests for that peer must stop here.
                    if state
                        .draft
                        .to_lowercase()
                        .contains(&saved.alias.to_lowercase())
                    {
                        return Err(unavailable());
                    }
                    continue;
                };
                let resolved = Self::resolve_choice(peer, &choice, cx)?;
                selections.push(resolved.for_turn(Some(ComputerIntent {
                    selection: saved.clone(),
                    explicit: false,
                })));
            }
            if selections.is_empty() {
                return Err(unavailable());
            }
        }
        Ok(selections)
    }

    pub(crate) fn resolve(
        &self,
        text: &str,
        files: &[PromptMention],
        cx: &App,
    ) -> Result<Vec<Resolved>, &'static str> {
        if self.selected.is_empty() && !text.contains('@') {
            return Ok(vec![]);
        }
        let catalog = rows(cx);
        if let Some(range) = mention(text, files) {
            let name = &text[range.start + 1..range.end];
            if !name.is_empty()
                && self.text_only.as_deref() != Some(name)
                && !self
                    .selected
                    .iter()
                    .any(|c| c.alias.eq_ignore_ascii_case(name))
                && catalog.iter().any(|c| c.alias.eq_ignore_ascii_case(name))
            {
                return Err(t("agent.computer.select"));
            }
        }
        self.selected
            .iter()
            .map(|choice| {
                let peer = catalog
                    .iter()
                    .find(|p| p.contains(choice))
                    .ok_or_else(|| t("agent.computer.unavailable"))?;
                Self::resolve_choice(peer, choice, cx)
            })
            .collect()
    }

    fn resolve_choice(peer: &Peer, choice: &Choice, cx: &App) -> Result<Resolved, &'static str> {
        let servers = computers::current(cx)
            .and_then(|catalog| catalog.servers())
            .ok_or_else(|| t("agent.computer.unavailable"))?;
        let [target] = choice.targets.as_slice() else {
            return Err(t("agent.computer.unavailable"));
        };
        if !peer.contains(choice) {
            return Err(t("agent.computer.unavailable"));
        }
        Ok(Resolved {
            servers,
            alias: choice.alias.clone(),
            target: target.clone(),
        })
    }
}

impl Resolved {
    fn for_turn(self, intent: Option<ComputerIntent>) -> ComputerSelection {
        ComputerSelection {
            intent,
            servers: self.servers,
            access: self.target,
            alias: self.alias,
        }
    }
}

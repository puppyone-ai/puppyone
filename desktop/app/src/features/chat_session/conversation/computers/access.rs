//! The editor only pins a computer. Ask for a project if and when the
//! submitted turn first needs a command and has more than one choice.
use super::{Choice, Peer};
use super::{
    DraftComputer, PromptMention, Target, UnifiedChatConversation, UnifiedSessionState, computers,
    local, mention, rows, t,
};
use crate::agent::contract::session_port::{ChatComputer, ComputerIntent};
use crate::features::chat_session::session::ComputerSelection;
use crate::localization::bidi_isolate;
use po_client::server_access::{execute::cli::CommandAccess, connections::ServerConnections};
use gpui::*;
use std::sync::Arc;
use tokio::sync::oneshot;

pub(crate) struct Resolved {
    servers: Arc<ServerConnections>,
    pub(crate) alias: String,
    label: String,
    folders: Vec<(String, Target)>,
}

impl Choice {
    pub(super) fn snapshot(&self) -> ChatComputer {
        ChatComputer {
            account: self.account.clone(),
            device: self.device.clone(),
            registration: self.registration.clone(),
            alias: self.alias.clone(),
            reads: Vec::new(), // Legacy wire field. No file grants go to a turn.
            commands: self.targets.iter().map(Target::folder_revision).collect(),
        }
    }
}

impl Peer {
    // Rebuild from live targets only. Never accept a new registration, folder,
    // revision or action just because the alias still matches.
    pub(super) fn restore(&self, saved: &ChatComputer) -> Option<Choice> {
        if saved.commands.is_empty()
            || self.status.is_some()
            || self.account != saved.account
            || self.id != saved.device
            || self.registration != saved.registration
            || self.alias != saved.alias
        {
            return None;
        }
        let mut choice = self.choice(None);
        choice
            .targets
            .retain(|t| saved.commands.contains(&t.folder_revision()));
        (choice.targets.len() == saved.commands.len()).then_some(choice)
    }
}

impl DraftComputer {
    pub(in crate::features::chat_session) fn selection(
        &self,
        state: &UnifiedSessionState,
        window: &mut Window,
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
                selections.push(resolved.for_turn(intent, window, cx));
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
                selections.push(resolved.for_turn(
                    Some(ComputerIntent {
                        selection: saved.clone(),
                        explicit: false,
                    }),
                    window,
                    cx,
                ));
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
        let folders: Vec<_> = peer
            .folders
            .iter()
            .filter_map(|f| {
                let target = f.command.as_ref()?;
                choice
                    .targets
                    .contains(target)
                    .then(|| (f.name.clone(), target.clone()))
            })
            .collect();
        if folders.is_empty() {
            return Err(t("agent.computer.unavailable"));
        }
        Ok(Resolved {
            servers,
            alias: choice.alias.clone(),
            label: peer.label.clone(),
            folders,
        })
    }
}

impl Resolved {
    fn for_turn(
        self,
        intent: Option<ComputerIntent>,
        window: &mut Window,
        cx: &mut Context<UnifiedChatConversation>,
    ) -> ComputerSelection {
        let access = match self.folders.as_slice() {
            [] => unreachable!("empty selections are rejected before a turn"),
            [(_, target)] => CommandAccess::Folder(target.clone()),
            _ => {
                let (labels, folders): (Vec<_>, Vec<_>) = self.folders.into_iter().unzip();
                let (request, question) = oneshot::channel::<oneshot::Sender<usize>>();
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(reply) = question.await else { return };
                    let Ok(Some(answer)) = this.update_in(cx, |_, window, cx| {
                        if reply.is_closed() || window.has_active_prompt() {
                            return None;
                        }
                        let mut answers = vec![PromptButton::cancel(t("native.host.cancel"))];
                        answers.extend(
                            labels
                                .iter()
                                .map(|name| PromptButton::new(bidi_isolate(name))),
                        );
                        Some(window.prompt(
                            PromptLevel::Info,
                            t("agent.computer.select"),
                            Some(&bidi_isolate(&self.label)),
                            &answers,
                            cx,
                        ))
                    }) else {
                        return;
                    };
                    if let Ok(index) = answer.await
                        && let Some(index) = index.checked_sub(1)
                    {
                        let _ = reply.send(index);
                    }
                })
                .detach();
                CommandAccess::Ask { folders, request }
            }
        };
        ComputerSelection {
            intent,
            servers: self.servers,
            access,
            alias: self.alias,
        }
    }
}

//! The editor only pins a computer. Ask for a project if and when the
//! submitted turn first needs a command and has more than one choice.
use super::{Choice, Peer};
use super::{
    DraftComputer, PromptMention, Target, UnifiedChatConversation, UnifiedSessionState, hosts,
    local, mention, rows, t,
};
use crate::agent::contract::session_port::{ChatComputer, ComputerIntent};
use crate::features::chat_session::session::ComputerSelection;
use crate::localization::bidi_isolate;
use crate::workspace::hosts::{computer::cli::CommandAccess, remote::Hosts};
use gpui::*;
use std::sync::Arc;
use tokio::sync::oneshot;

pub(crate) struct Resolved {
    hosts: Arc<Hosts>,
    pub(crate) alias: String,
    label: String,
    folders: Vec<(String, Target)>,
    reads: Vec<(String, Target)>,
}

impl Choice {
    fn snapshot(&self) -> ChatComputer {
        ChatComputer {
            account: self.account.clone(),
            device: self.device.clone(),
            registration: self.registration.clone(),
            alias: self.alias.clone(),
            reads: self.reads.iter().map(Target::folder_revision).collect(),
            commands: self.targets.iter().map(Target::folder_revision).collect(),
        }
    }
}

impl Peer {
    // Rebuild from live targets only. Never accept a new registration, folder,
    // revision or action just because the alias still matches.
    pub(super) fn restore(&self, saved: &ChatComputer) -> Option<Choice> {
        if self.status.is_some()
            || self.account != saved.account
            || self.id != saved.device
            || self.registration != saved.registration
            || self.alias != saved.alias
        {
            return None;
        }
        let mut choice = self.choice(None);
        choice
            .reads
            .retain(|t| saved.reads.contains(&t.folder_revision()));
        choice
            .targets
            .retain(|t| saved.commands.contains(&t.folder_revision()));
        (choice.reads.len() == saved.reads.len() && choice.targets.len() == saved.commands.len())
            .then_some(choice)
    }
}

impl DraftComputer {
    pub(in crate::features::chat_session) fn selection(
        &self,
        state: &UnifiedSessionState,
        window: &mut Window,
        cx: &mut Context<UnifiedChatConversation>,
    ) -> Result<Option<ComputerSelection>, &'static str> {
        if !local(state) {
            return if self.selected.is_some() {
                Err(t("agent.computer.unavailable"))
            } else {
                Ok(None)
            };
        }
        let explicit = self.resolve(&state.draft, &state.draft_mentions, cx)?;
        let (resolved, intent) = if let (Some(resolved), Some(choice)) = (explicit, &self.selected)
        {
            let intent = state
                .capabilities
                .supports_chat_computer()
                .then(|| ComputerIntent {
                    selection: choice.snapshot(),
                    explicit: true,
                });
            (resolved, intent)
        } else if let Some(saved) = &state.chat_computer {
            let (peer, choice) = rows(cx)
                .into_iter()
                .find_map(|p| p.restore(saved).map(|c| (p, c)))
                .ok_or_else(|| t("agent.computer.unavailable"))?;
            (
                Self::resolve_choice(peer, &choice, cx)?,
                Some(ComputerIntent {
                    selection: saved.clone(),
                    explicit: false,
                }),
            )
        } else {
            return Ok(None);
        };
        Ok(Some(resolved.for_turn(intent, window, cx)))
    }

    pub(crate) fn resolve(
        &self,
        text: &str,
        files: &[PromptMention],
        cx: &App,
    ) -> Result<Option<Resolved>, &'static str> {
        let typed = mention(text, files).map(|r| &text[r.start + 1..r.end]);
        if let Some(choice) = &self.selected {
            let Some(peer) = rows(cx).into_iter().find(|p| p.contains(choice)) else {
                return Err(t("agent.computer.unavailable"));
            };
            if self.selected_range(text).is_none() {
                return Err(t("agent.computer.unavailable"));
            }
            return Self::resolve_choice(peer, choice, cx).map(Some);
        }
        if let Some(name) = typed
            && !name.is_empty()
            && self.text_only.as_deref() != typed
            && rows(cx).iter().any(|c| c.alias.eq_ignore_ascii_case(name))
        {
            return Err(t("agent.computer.select"));
        }
        Ok(None)
    }

    fn resolve_choice(peer: Peer, choice: &Choice, cx: &App) -> Result<Resolved, &'static str> {
        let hosts = hosts::current(cx)
            .and_then(|catalog| catalog.hosts())
            .ok_or_else(|| t("agent.computer.unavailable"))?;
        let reads = peer
            .folders
            .iter()
            .filter_map(|f| {
                let target = f.read.as_ref()?;
                choice
                    .reads
                    .contains(target)
                    .then(|| (f.name.clone(), target.clone()))
            })
            .collect();
        let folders = peer
            .folders
            .into_iter()
            .filter_map(|f| {
                let target = f.command?;
                choice.targets.contains(&target).then_some((f.name, target))
            })
            .collect();
        Ok(Resolved {
            hosts,
            alias: choice.alias.clone(),
            reads,
            label: peer.label,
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
            [] => CommandAccess::MentionOnly,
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
            hosts: self.hosts,
            reads: self.reads,
            access,
            alias: self.alias,
        }
    }
}

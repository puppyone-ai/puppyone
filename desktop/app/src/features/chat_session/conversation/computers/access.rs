//! The editor only pins a computer. Ask for a project if and when the
//! submitted turn first needs a command and has more than one choice.
use super::{
    DraftComputer, PromptMention, Target, UnifiedChatConversation, UnifiedSessionState, hosts,
    local, mention, rows, t,
};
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
        Ok(self
            .resolve(&state.draft, &state.draft_mentions, cx)?
            .map(|resolved| resolved.for_turn(window, cx)))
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
            return Ok(Some(Resolved {
                hosts,
                alias: choice.alias.clone(),
                reads,
                label: peer.label,
                folders,
            }));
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
}

impl Resolved {
    fn for_turn(
        self,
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
            hosts: self.hosts,
            reads: self.reads,
            access,
            alias: self.alias,
        }
    }
}

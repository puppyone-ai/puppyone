//! A status snapshot describes activity. Only the selected path's Host can
//! tell us about saved conversations that have no current activity.
use super::*;
use crate::app::cloud_authority::account_key;
use crate::features::session_ports::HostClient;
use std::sync::Arc;

impl Sessions {
    pub(in crate::app) fn loading_remote_card(&self, card: &Card) -> bool {
        // A completed task stays in the slot to deduplicate this navigation.
        self.remote_history
            .as_ref()
            .is_some_and(|(generation, task)| {
                self.context().is_current(*generation) && !task.is_ready()
            })
            && self.matches_scope(card)
            && card.is_remote_placeholder()
    }

    pub(in crate::app) fn load_remote_history(
        &mut self,
        device: &str,
        folder: &str,
        cx: &mut Context<Self>,
    ) {
        let generation = self.context().generation();
        if !self.context().matches_remote(device, folder)
            || self
                .remote_history
                .as_ref()
                .is_some_and(|(g, _)| *g == generation)
        {
            return;
        }
        let Some(authority) = account_key(cx) else {
            return;
        };
        let Ok((hosts, name, _)) = AgentBenchLauncher::remote_host(device, folder, cx) else {
            return;
        };
        let device = device.to_owned();
        let folder = folder.to_owned();
        let port = HostClient::remote_ssh(hosts.clone(), folder.clone(), name);
        let load = cx
            .background_executor()
            .spawn(async move { port.chat_directory() });
        let task = cx.spawn(async move |this, cx| {
            let result = load.await;
            let _ = this.update(cx, |s, cx| {
                if !s.context().is_current(generation)
                    || !s.context().matches_remote(&device, &folder)
                {
                    return;
                }
                // Stop showing placeholders even for an empty, failed or rejected reply.
                cx.notify();
                let authorized = crate::features::hosts::current(cx).is_some_and(|catalog| {
                    catalog.hosts().is_some_and(|h| Arc::ptr_eq(&h, &hosts))
                        && catalog
                            .remote_agent_for(&device, Some(&folder))
                            .is_some_and(|(host, _)| catalog.reachable(host, cx))
                });
                if !authorized || account_key(cx).as_ref() != Some(&authority) {
                    s.remote_history = None;
                    return;
                }
                let Ok((history, _complete)) = result else {
                    s.remote_history = None;
                    return;
                };
                if s.library.merge_remote_history(&device, &folder, &history) {
                    s.persist();
                }
            });
        });
        self.remote_history = Some((generation, task));
        cx.notify();
    }
}

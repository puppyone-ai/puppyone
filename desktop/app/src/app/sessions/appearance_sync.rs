//! GPUI shell for saving each Cloud Machine's look (shape, color, banner) in
//! the cloud, delegating outbox tracking, backoff, and refusal policy to
//! `po_client::application::account::appearance_outbox::AppearanceOutbox`.
use super::Sessions;
use gpui::*;
pub(super) use po_client::application::account::appearance_outbox::{
    AppearanceOutbox, AppearanceSaveDone,
};
use std::time::Duration;

impl Sessions {
    /// Queues the look chosen here for `project_id` and sends it now, even if
    /// an earlier save of this machine is waiting for its retry.
    pub(super) fn queue_appearance(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if self.library.mark_appearance_unsynced(project_id) {
            self.persist();
        }
        self.appearance_outbox.picked_again(project_id);
        self.flush_appearances(cx);
    }

    /// Sends every queued look not already on its way, for machines the
    /// account lists right now (the rest wait for the list). A machine whose
    /// save failed waits for its retry: a new Cloud list does not resend it.
    pub(super) fn flush_appearances(&mut self, cx: &mut Context<Self>) {
        let waiting: Vec<String> = self
            .library
            .unsynced_appearances()
            .map(str::to_owned)
            .collect();
        if waiting.is_empty() {
            return;
        }
        let Some(client) = crate::features::cloud::services_client(cx) else {
            return;
        };
        let catalog = crate::features::cloud::global_catalog(cx);
        let projects = catalog.read(cx).projects();
        let identities = &self.library.computer_identities;
        let plan = self.appearance_outbox.plan_saves(
            waiting.iter().map(String::as_str),
            &client,
            |id| identities.get(id),
            |id| {
                projects
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(|entry| entry.appearance.as_ref())
            },
        );
        let mut forgotten = false;
        for id in plan.forgotten {
            forgotten |= self.library.mark_appearance_synced(&id);
        }
        for job in plan.jobs {
            let request = cx.background_executor().spawn(async move { job.run() });
            cx.spawn(async move |this, cx| {
                let done = request.await;
                let _ = this.update(cx, |s, cx| s.appearance_save_finished(done, cx));
            })
            .detach();
        }
        if forgotten {
            self.persist();
        }
    }

    fn appearance_save_finished(&mut self, done: AppearanceSaveDone, cx: &mut Context<Self>) {
        let current = self.library.computer_identities.get(&done.project_id);
        let outcome = self.appearance_outbox.finish(done, current);
        if let Some(saved) = outcome.saved_appearance {
            crate::features::cloud::log_appearance_saved(&outcome.project_id, outcome.attempts);
            if outcome.mark_synced && self.library.mark_appearance_synced(&outcome.project_id) {
                self.persist();
            }
            crate::features::cloud::global_catalog(cx).update(cx, |c, cx| {
                c.apply_appearance(&outcome.project_id, saved, cx)
            });
            if outcome.flush_again {
                self.flush_appearances(cx);
            }
        } else if let Some((error, for_good)) = outcome.failure {
            crate::features::cloud::log_appearance_save_failed(
                &outcome.project_id,
                &error,
                outcome.attempts,
                !for_good,
            );
            if outcome.mark_synced && self.library.mark_appearance_synced(&outcome.project_id) {
                self.persist();
            }
            if let Some(delay) = outcome.retry_after {
                self.schedule_appearance_retry(delay, cx);
            }
        }
    }

    fn schedule_appearance_retry(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if !self.appearance_outbox.claim_retry_timer() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |s, cx| {
                s.appearance_outbox.retry_timer_fired();
                s.flush_appearances(cx);
            });
        })
        .detach();
    }
}

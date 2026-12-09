//! Saving each Cloud Machine's look (shape, color, banner) in the cloud.
//!
//! A look chosen here shows at once and is queued in the [`Library`]'s
//! unsynced set, which is kept across launches. The queue is sent whenever the
//! Cloud list changes and when a retry comes due, until the cloud accepts each
//! look or refuses it for good (the machine is gone, the account may not manage
//! it, or the look is invalid). Every failed save is written to `main.log`.
//!
//! [`Library`]: super::Library
use super::Sessions;
use crate::workspace::cloud::services::{Error, Project, ProjectAppearance, ProjectUpdate};
use gpui::*;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

/// The saves on their way and the retry clock (not saved; the queue itself is).
#[derive(Default)]
pub(super) struct AppearanceOutbox {
    /// Machines whose save is on its way.
    in_flight: HashSet<String>,
    /// Failed saves in a row, per machine.
    failures: HashMap<String, u32>,
    /// A retry is already scheduled.
    retry_scheduled: bool,
}

/// How long to wait before trying again after `failures` failed saves in a row.
fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 5,
        2 => 30,
        3 => 120,
        4 => 600,
        _ => 1800,
    })
}

/// The cloud will never take this look, so it stays on this computer only.
fn refused_for_good(error: &Error) -> bool {
    matches!(error.status_code(), Some(403 | 404 | 422))
}

impl Sessions {
    /// Queues the look chosen here for `project_id` and sends it now, even if
    /// an earlier save of this machine is waiting for its retry.
    pub(super) fn queue_appearance(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if self.library.mark_appearance_unsynced(project_id) {
            self.persist();
        }
        self.appearance_outbox.failures.remove(project_id);
        self.flush_appearances(cx);
    }

    /// Sends every queued look not already on its way, for machines the
    /// account lists right now (the rest wait for the list). A machine whose
    /// save failed waits for its retry: a new Cloud list does not resend it.
    pub(super) fn flush_appearances(&mut self, cx: &mut Context<Self>) {
        let outbox = &self.appearance_outbox;
        let waiting: Vec<String> = self
            .library
            .unsynced_appearances()
            .filter(|id| !outbox.in_flight.contains(*id))
            .filter(|id| !(outbox.retry_scheduled && outbox.failures.contains_key(*id)))
            .map(str::to_owned)
            .collect();
        if waiting.is_empty() {
            return;
        }
        let Some(client) = crate::features::cloud::services_client(cx) else {
            return;
        };
        let catalog = crate::features::cloud::global_catalog(cx);
        let mut forgotten = false;
        for project_id in waiting {
            let Some(identity) = self.library.computer_identities.get(&project_id) else {
                forgotten |= self.library.mark_appearance_synced(&project_id);
                continue;
            };
            let Some(entry) = catalog
                .read(cx)
                .projects()
                .iter()
                .find(|entry| entry.id == project_id)
            else {
                continue;
            };
            let mut appearance = identity.to_cloud_appearance();
            if let Some(saved) = &entry.appearance {
                appearance.extra = saved.extra.clone();
            }
            self.appearance_outbox.in_flight.insert(project_id.clone());
            let request = {
                let client = client.clone();
                let project_id = project_id.clone();
                let appearance = appearance.clone();
                cx.background_executor().spawn(async move {
                    client.update_project(
                        &project_id,
                        ProjectUpdate {
                            appearance: Some(appearance),
                            ..Default::default()
                        },
                    )
                })
            };
            cx.spawn(async move |this, cx| {
                let result = request.await;
                let _ = this.update(cx, |s, cx| {
                    s.appearance_save_finished(project_id, appearance, result, cx)
                });
            })
            .detach();
        }
        if forgotten {
            self.persist();
        }
    }

    fn appearance_save_finished(
        &mut self,
        project_id: String,
        sent: ProjectAppearance,
        result: Result<Project, Error>,
        cx: &mut Context<Self>,
    ) {
        self.appearance_outbox.in_flight.remove(&project_id);
        let attempts = self
            .appearance_outbox
            .failures
            .get(&project_id)
            .copied()
            .unwrap_or(0)
            + 1;
        match result {
            Ok(project) => {
                self.appearance_outbox.failures.remove(&project_id);
                crate::features::cloud::log_appearance_saved(&project_id, attempts);
                // Chosen again while this save was on its way: the newer look
                // stays queued and goes next.
                let still_chosen = self
                    .library
                    .computer_identities
                    .get(&project_id)
                    .is_some_and(|identity| {
                        let mut now = identity.to_cloud_appearance();
                        now.extra = sent.extra.clone();
                        now == sent
                    });
                if still_chosen && self.library.mark_appearance_synced(&project_id) {
                    self.persist();
                }
                let saved = project.appearance.unwrap_or(sent);
                crate::features::cloud::global_catalog(cx)
                    .update(cx, |c, cx| c.apply_appearance(&project_id, saved, cx));
                if !still_chosen {
                    self.flush_appearances(cx);
                }
            }
            Err(error) => {
                let for_good = refused_for_good(&error);
                crate::features::cloud::log_appearance_save_failed(
                    &project_id,
                    &error,
                    attempts,
                    !for_good,
                );
                if for_good {
                    self.appearance_outbox.failures.remove(&project_id);
                    if self.library.mark_appearance_synced(&project_id) {
                        self.persist();
                    }
                    return;
                }
                self.appearance_outbox.failures.insert(project_id, attempts);
                self.schedule_appearance_retry(retry_delay(attempts), cx);
            }
        }
    }

    fn schedule_appearance_retry(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.appearance_outbox.retry_scheduled, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |s, cx| {
                s.appearance_outbox.retry_scheduled = false;
                s.flush_appearances(cx);
            });
        })
        .detach();
    }
}

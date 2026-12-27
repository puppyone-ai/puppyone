//! Saving each Cloud Machine's look (shape, color, banner) in the cloud:
//! sans-IO outbox state machine (in-flight tracking, backoff schedule, permanent
//! refusal classification, superseded-save detection).
use crate::application::computers::identity::ComputerIdentity;
use crate::cloud_access::{
    services::{self, Error},
    projects::{Project, ProjectAppearance, ProjectUpdate},
};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

/// How long to wait before trying again after `failures` failed saves in a row.
pub fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 5,
        2 => 30,
        3 => 120,
        4 => 600,
        _ => 1800,
    })
}

/// The cloud will never take this look, so it stays on this computer only.
pub fn refused_for_good(error: &Error) -> bool {
    matches!(error.status_code(), Some(403 | 404 | 422))
}

/// One queued appearance save to execute off the UI thread.
pub struct AppearanceSaveJob {
    pub project_id: String,
    pub appearance: ProjectAppearance,
    client: services::Client,
}

impl AppearanceSaveJob {
    pub fn run(self) -> AppearanceSaveDone {
        let result = self.client.update_project(
            &self.project_id,
            ProjectUpdate {
                appearance: Some(self.appearance.clone()),
                ..Default::default()
            },
        );
        AppearanceSaveDone {
            project_id: self.project_id,
            sent: self.appearance,
            result,
        }
    }
}

/// Result of a completed [`AppearanceSaveJob`].
pub struct AppearanceSaveDone {
    pub project_id: String,
    pub sent: ProjectAppearance,
    pub result: Result<Project, Error>,
}

/// State-machine outcome after a save finishes.
pub struct AppearanceSaveOutcome {
    pub project_id: String,
    pub attempts: u32,
    /// Caller should clear `project_id` from its persisted unsynced set.
    pub mark_synced: bool,
    /// When `Ok`, the authoritative saved appearance to apply to the catalog.
    pub saved_appearance: Option<ProjectAppearance>,
    /// User picked another look while this save was in flight: flush again.
    pub flush_again: bool,
    /// Non-permanent failure: caller should schedule a retry after this delay.
    pub retry_after: Option<Duration>,
    /// Error details for logging when `saved_appearance.is_none()`.
    pub failure: Option<(Error, bool /* refused_for_good */)>,
}

/// Plan returned by [`AppearanceOutbox::plan_saves`].
#[derive(Default)]
pub struct AppearancePlan {
    pub jobs: Vec<AppearanceSaveJob>,
    /// Unsynced ids whose local identity no longer exists and should be pruned.
    pub forgotten: Vec<String>,
}

/// The saves on their way and the retry clock (not persisted; the queue itself is).
#[derive(Default)]
pub struct AppearanceOutbox {
    /// Machines whose save is on its way.
    in_flight: HashSet<String>,
    /// Failed saves in a row, per machine.
    failures: HashMap<String, u32>,
    /// A retry is already scheduled.
    retry_scheduled: bool,
}

impl AppearanceOutbox {
    /// Selects unsynced project ids not already in flight, building jobs for
    /// projects currently present in the catalog and marking orphaned entries
    /// as forgotten. A machine whose save failed waits for its retry while
    /// one is scheduled: a new Cloud list does not resend it early.
    pub fn plan_saves<'a, I, G, E>(
        &mut self,
        unsynced: I,
        client: &services::Client,
        mut identity_for: G,
        mut catalog_extra_for: E,
    ) -> AppearancePlan
    where
        I: IntoIterator<Item = &'a str>,
        G: FnMut(&str) -> Option<&'a ComputerIdentity>,
        E: FnMut(&str) -> Option<Option<&'a ProjectAppearance>>,
    {
        let mut plan = AppearancePlan::default();
        for project_id in unsynced {
            if self.in_flight.contains(project_id) {
                continue;
            }
            if self.retry_scheduled && self.failures.contains_key(project_id) {
                continue;
            }
            let Some(identity) = identity_for(project_id) else {
                plan.forgotten.push(project_id.to_owned());
                continue;
            };
            let Some(saved_appearance) = catalog_extra_for(project_id) else {
                // Not in the account's catalog yet; wait for the next list.
                continue;
            };
            let mut appearance = identity.to_cloud_appearance();
            if let Some(saved) = saved_appearance {
                appearance.extra = saved.extra.clone();
            }
            self.in_flight.insert(project_id.to_owned());
            plan.jobs.push(AppearanceSaveJob {
                project_id: project_id.to_owned(),
                appearance,
                client: client.clone(),
            });
        }
        plan
    }

    /// Processes a completed [`AppearanceSaveJob`] against the currently chosen
    /// identity (if still present).
    pub fn finish(
        &mut self,
        done: AppearanceSaveDone,
        current_identity: Option<&ComputerIdentity>,
    ) -> AppearanceSaveOutcome {
        let project_id = done.project_id;
        self.in_flight.remove(&project_id);
        let attempts = self.failures.get(&project_id).copied().unwrap_or(0) + 1;
        match done.result {
            Ok(project) => {
                self.failures.remove(&project_id);
                let still_chosen = current_identity.is_some_and(|identity| {
                    let mut now = identity.to_cloud_appearance();
                    now.extra = done.sent.extra.clone();
                    now == done.sent
                });
                let saved = project.appearance.unwrap_or(done.sent);
                AppearanceSaveOutcome {
                    project_id,
                    attempts,
                    mark_synced: still_chosen,
                    saved_appearance: Some(saved),
                    flush_again: !still_chosen,
                    retry_after: None,
                    failure: None,
                }
            }
            Err(error) => {
                let for_good = refused_for_good(&error);
                if for_good {
                    self.failures.remove(&project_id);
                    return AppearanceSaveOutcome {
                        project_id,
                        attempts,
                        mark_synced: true,
                        saved_appearance: None,
                        flush_again: false,
                        retry_after: None,
                        failure: Some((error, true)),
                    };
                }
                self.failures.insert(project_id.clone(), attempts);
                let delay = retry_delay(attempts);
                AppearanceSaveOutcome {
                    project_id,
                    attempts,
                    mark_synced: false,
                    saved_appearance: None,
                    flush_again: false,
                    retry_after: Some(delay),
                    failure: Some((error, false)),
                }
            }
        }
    }

    /// The user picked a look for `project_id` again: it goes out at once,
    /// even if an earlier save of it is waiting for its retry.
    pub fn picked_again(&mut self, project_id: &str) {
        self.failures.remove(project_id);
    }

    /// Claims the single retry timer slot. Returns `true` if the caller should
    /// schedule a timer now, or `false` if one is already pending.
    pub fn claim_retry_timer(&mut self) -> bool {
        !std::mem::replace(&mut self.retry_scheduled, true)
    }

    /// Marks the retry timer as fired so a future failure can schedule another.
    pub fn retry_timer_fired(&mut self) {
        self.retry_scheduled = false;
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/application/account/appearance_outbox.rs"]
mod unit_tests;

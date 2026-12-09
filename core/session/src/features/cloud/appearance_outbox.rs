//! Saving each Cloud Machine's look (shape, color, banner) in the cloud:
//! sans-IO outbox state machine (in-flight tracking, backoff schedule, permanent
//! refusal classification, superseded-save detection).
use crate::workspace::cloud::services::{self, Error, Project, ProjectAppearance, ProjectUpdate};
use crate::workspace::computer_identity::ComputerIdentity;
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
mod unit_tests {
    use super::*;
    use crate::cloud::auth::model::ApiRequest;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    struct FakeTransport(Mutex<Result<Value, Error>>);

    impl services::Transport for FakeTransport {
        fn request(&self, _request: ApiRequest) -> services::Result<Value> {
            self.0.lock().unwrap().clone()
        }
    }

    fn client(result: Result<Value, Error>) -> services::Client {
        services::Client::new(Arc::new(FakeTransport(Mutex::new(result))))
    }

    #[test]
    fn outbox_dedups_detects_superseded_look_and_handles_backoff_vs_refusal() {
        let mut outbox = AppearanceOutbox::default();
        let id1 = ComputerIdentity::cloud_deterministic("proj-1");
        let id2 = ComputerIdentity::cloud_deterministic("proj-2");
        let identities: HashMap<&str, &ComputerIdentity> = [("proj-1", &id1)].into_iter().collect();

        // Transient failure increments backoff and claims single retry timer.
        let fail_client = client(Err(Error::Status(503)));
        let plan = outbox.plan_saves(
            ["proj-1", "orphan"],
            &fail_client,
            |id| identities.get(id).copied(),
            |id| (id == "proj-1").then_some(None),
        );
        assert_eq!(plan.forgotten, vec!["orphan"]);
        assert_eq!(plan.jobs.len(), 1);
        // Overlapping flush skips proj-1 while in flight.
        let overlap = outbox.plan_saves(
            ["proj-1"],
            &fail_client,
            |id| identities.get(id).copied(),
            |_| Some(None),
        );
        assert!(overlap.jobs.is_empty());

        let done = plan.jobs.into_iter().next().unwrap().run();
        let out = outbox.finish(done, Some(&id1));
        assert_eq!(out.attempts, 1);
        assert!(!out.mark_synced);
        assert_eq!(out.retry_after, Some(Duration::from_secs(5)));
        assert!(outbox.claim_retry_timer());
        assert!(!outbox.claim_retry_timer());
        // While the retry waits, a new Cloud list sends nothing more...
        let early = outbox.plan_saves(
            ["proj-1"],
            &fail_client,
            |id| identities.get(id).copied(),
            |_| Some(None),
        );
        assert!(early.jobs.is_empty(), "the retry waits its turn");
        // ...but a look the user picks again goes out at once.
        outbox.picked_again("proj-1");
        let picked = outbox.plan_saves(
            ["proj-1"],
            &fail_client,
            |id| identities.get(id).copied(),
            |_| Some(None),
        );
        assert_eq!(picked.jobs.len(), 1);
        let done = picked.jobs.into_iter().next().unwrap().run();
        assert_eq!(outbox.finish(done, Some(&id1)).attempts, 1);
        outbox.retry_timer_fired();

        // Permanent 403 refusal marks synced and clears failure counter.
        let deny_client = client(Err(Error::Status(403)));
        let plan = outbox.plan_saves(
            ["proj-1"],
            &deny_client,
            |id| identities.get(id).copied(),
            |_| Some(None),
        );
        let done = plan.jobs.into_iter().next().unwrap().run();
        let out = outbox.finish(done, Some(&id1));
        assert_eq!(out.attempts, 2);
        assert!(out.mark_synced);
        assert!(out.retry_after.is_none());
        assert!(out.failure.as_ref().is_some_and(|(_, fg)| *fg));

        // Success while user already switched to a newer look requests flush_again.
        let ok_client = client(Ok(json!({
            "id": "proj-1",
            "name": "P1",
            "appearance": id1.to_cloud_appearance()
        })));
        let plan = outbox.plan_saves(
            ["proj-1"],
            &ok_client,
            |id| identities.get(id).copied(),
            |_| Some(None),
        );
        let done = plan.jobs.into_iter().next().unwrap().run();
        let out = outbox.finish(done, Some(&id2));
        assert!(!out.mark_synced && out.flush_again);
        assert!(out.saved_appearance.is_some());
    }
}

use super::*;
use crate::cloud_access::account::model::ApiRequest;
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

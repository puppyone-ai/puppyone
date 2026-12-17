use super::*;
use crate::platform::agent_activity::{Access, Operation, adapters::SourceTarget};
use core::prelude::v1::test;
use std::sync::{Arc, Mutex};
type Log = Arc<Mutex<Vec<(String, PublicEvent)>>>;
fn service() -> (Service, Log) {
    let log: Log = Arc::default();
    let sink = log.clone();
    let service = Service::new(Box::new(move |owner, event| {
        sink.lock().unwrap().push((owner.into(), event))
    }));
    (service, log)
}
fn event(session: &str, call: &str, phase: Phase, path: &str) -> SourceEvent {
    SourceEvent {
        provider_id: "codex".into(),
        terminal_session_id: session.into(),
        source_session_id: Some("src".into()),
        native_turn_id: None,
        native_tool_call_id: call.into(),
        native_tool_name: "Edit".into(),
        phase,
        operation: Operation::Write,
        cwd: "/".into(),
        targets: vec![SourceTarget {
            path: path.into(),
            access: Access::Write,
        }],
        occurred_at: 10,
    }
}
fn target(path: &str) -> Vec<PublicTarget> {
    vec![PublicTarget {
        relative: path.into(),
        access: Access::Write,
    }]
}
fn session(provider: &str) -> Session {
    Session {
        provider_id: provider.into(),
        root: "/repo".into(),
        owner: "window:1".into(),
    }
}
#[test]
fn a_tool_call_claims_its_files_until_it_finishes() {
    let (mut s, log) = service();
    s.register("t1", session("codex"));
    assert!(s.ingest(event("t1", "c1", Phase::Started, "a"), target("a")));
    // The same call again refreshes the claim instead of adding one.
    assert!(s.ingest(event("t1", "c1", Phase::Started, "a"), target("a")));
    assert_eq!(s.claim_count(), 1);
    assert_eq!(s.snapshot("window:1").len(), 1);
    assert!(s.snapshot("window:2").is_empty());
    assert!(s.ingest(event("t1", "c1", Phase::Completed, "a"), vec![]));
    assert_eq!(s.claim_count(), 0);
    let log = log.lock().unwrap();
    let phases: Vec<Phase> = log.iter().map(|(_, e)| e.phase).collect();
    assert_eq!(phases, [Phase::Started, Phase::Started, Phase::Completed]);
    assert!(
        log.iter()
            .all(|(owner, e)| owner == "window:1" && e.activity_id == log[0].1.activity_id)
    );
    assert_eq!(log[0].1.root, PathBuf::from("/repo"));
}
#[test]
fn foreign_providers_unknown_sessions_and_empty_targets_claim_nothing() {
    let (mut s, log) = service();
    s.register("t1", session("claude"));
    assert!(!s.ingest(event("t1", "c1", Phase::Started, "a"), target("a")));
    assert!(!s.ingest(event("t2", "c1", Phase::Started, "a"), target("a")));
    s.register("shell", session("*"));
    assert!(s.ingest(event("shell", "c1", Phase::Started, "a"), vec![]));
    assert!(log.lock().unwrap().is_empty());
    // A shell session accepts every provider.
    assert!(s.ingest(event("shell", "c1", Phase::Started, "a"), target("a")));
    assert_eq!(s.claim_count(), 1);
}
#[test]
fn closing_ending_and_expiry_cancel_claims() {
    let (mut s, log) = service();
    s.register("t1", session("codex"));
    s.ingest(event("t1", "c1", Phase::Started, "a"), target("a"));
    s.ingest(event("t1", "c2", Phase::Started, "b"), target("b"));
    s.close_source_session("t1", Some("other"));
    assert_eq!(s.claim_count(), 2);
    s.close_source_session("t1", Some("src"));
    assert_eq!(s.claim_count(), 0);
    s.ingest(event("t1", "c3", Phase::Started, "c"), target("c"));
    assert!(s.close_terminal_session("t1"));
    assert!(!s.close_terminal_session("t1"));
    assert_eq!(s.claim_count(), 0);
    let (s2, _) = service();
    let mut s2 = s2.with_lease(Duration::ZERO);
    s2.register("t1", session("codex"));
    s2.ingest(event("t1", "c1", Phase::Started, "a"), target("a"));
    s2.expire(Instant::now());
    assert_eq!(s2.claim_count(), 0);
    let cancelled = log
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, e)| e.phase == Phase::Cancelled)
        .count();
    assert_eq!(cancelled, 3);
}
#[test]
fn a_window_keeps_at_most_its_bound_of_claims() {
    let (mut s, log) = service();
    s.register("t1", session("codex"));
    for i in 0..=limits::ACTIVE_CLAIMS_PER_WINDOW {
        let mut e = event("t1", &format!("c{i}"), Phase::Started, "a");
        e.occurred_at = i as u64;
        s.ingest(e, target("a"));
    }
    assert_eq!(s.claim_count(), limits::ACTIVE_CLAIMS_PER_WINDOW);
    let log = log.lock().unwrap();
    let cancelled: Vec<_> = log
        .iter()
        .filter(|(_, e)| e.phase == Phase::Cancelled)
        .collect();
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0].1.activity_id, log[0].1.activity_id);
}

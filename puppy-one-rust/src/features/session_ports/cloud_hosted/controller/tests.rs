use super::*;
use crate::features::session_ports::project_cloud_agent_runs;
use crate::{
    cloud::auth::model::ApiRequest,
    workspace::cloud::agent::{Error, Event, Transport},
};
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicUsize};

type Handler = Box<dyn Fn(&ApiRequest) -> Result<Value, Error> + Send + Sync>;
/// A scripted Cloud: every request is recorded; `handler` answers.
struct Fake {
    requests: Mutex<Vec<(String, String, Value)>>,
    handler: Mutex<Handler>,
    events: Mutex<Vec<Vec<Event>>>,
    event_reads: AtomicUsize,
}
impl Fake {
    fn new(
        handler: impl Fn(&ApiRequest) -> Result<Value, Error> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            requests: Mutex::default(),
            handler: Mutex::new(Box::new(handler)),
            events: Mutex::default(),
            event_reads: AtomicUsize::new(0),
        })
    }
    fn set(&self, handler: impl Fn(&ApiRequest) -> Result<Value, Error> + Send + Sync + 'static) {
        *self.handler.lock().unwrap() = Box::new(handler);
    }
    fn count(&self, method: &str, prefix: &str) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _)| m == method && p.starts_with(prefix))
            .count()
    }
    fn bodies(&self, path: &str) -> Vec<Value> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p, _)| p == path)
            .map(|(_, _, b)| b.clone())
            .collect()
    }
}
impl Transport for Fake {
    fn request(&self, request: ApiRequest) -> Result<Value, Error> {
        self.requests.lock().unwrap().push((
            request.method.to_string(),
            request.path.clone(),
            request.body.clone().unwrap_or_default(),
        ));
        (self.handler.lock().unwrap())(&request)
    }
    fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
        self.event_reads.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
        Ok(self.events.lock().unwrap().pop().unwrap_or_default())
    }
}
fn status(code: u16) -> Error {
    Error {
        status: Some(code),
        code: None,
        request_id: None,
        unknown: false,
        message: format!("HTTP {code}"),
    }
}
fn lost() -> Error {
    Error {
        status: None,
        code: None,
        request_id: None,
        unknown: true,
        message: "outcome unknown".into(),
    }
}
fn run(id: &str, request: &str, state: &str, sequence: u64) -> Value {
    json!({"id": id, "project_id": "project-a", "workbench_id": "wb-1", "agent_id": "agent-1",
        "session_id": "session-1", "request_id": request, "prompt": "hello", "state": state,
        "sequence": sequence, "snapshot": {"text": format!("reply {sequence}")},
        "created_at": format!("2026-10-30T00:00:0{}Z", id.len() % 10), "updated_at": "2026-10-30T00:00:00Z"})
}
struct Setup {
    fake: Arc<Fake>,
    hub: Arc<Hub>,
    published: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}
fn setup(fake: Arc<Fake>) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let published = Arc::new(AtomicUsize::new(0));
    let hub = Hub::new(
        Client::new(fake.clone(), "project-a".into(), "wb-1".into()),
        "puppyone-cloud://api/user-1/project-a/root/".into(),
        dir.path().to_path_buf(),
        Box::new({
            let published = published.clone();
            move || {
                published.fetch_add(1, Ordering::SeqCst);
            }
        }),
    );
    Setup {
        fake,
        hub,
        published,
        _dir: dir,
    }
}
fn controller(hub: &Arc<Hub>, key: &str) -> CloudAgentController {
    let (wake, _rx) = Wake::channel();
    CloudAgentController::new(hub.clone(), key, None, wake).unwrap()
}
fn settle(c: &CloudAgentController, what: &str, ready: impl Fn(&CloudAgentState) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if ready(&c.snapshot()) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{what} did not settle"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
/// The transcript's (role, text) rows.
fn texts(state: &CloudAgentState) -> Vec<(String, String)> {
    project_cloud_agent_runs(&state.runs)
        .messages
        .iter()
        .map(|m| (m.role.clone(), m.text.clone()))
        .collect()
}

#[test]
fn an_empty_tab_sends_nothing() {
    let s = setup(Fake::new(|_| Ok(json!({}))));
    let c = controller(&s.hub, "tab-1");
    std::thread::sleep(Duration::from_millis(500));
    assert!(s.fake.requests.lock().unwrap().is_empty());
    assert_eq!(s.fake.event_reads.load(Ordering::SeqCst), 0);
    assert!(c.snapshot().runs.is_empty());
}

#[test]
fn a_lost_receipt_is_queried_then_resubmitted_with_the_same_uuid() {
    let fake = Fake::new(|r| {
        if r.path == "/agents/runs" {
            Err(lost())
        } else {
            Err(status(404))
        }
    });
    let s = setup(fake);
    let c = controller(&s.hub, "tab-1");
    c.set_draft("hello".into());
    c.submit("hello".into());
    settle(&c, "the lost receipt", |state| {
        state.error.is_some() && !state.submitting
    });
    // The tab keeps its unconfirmed submission, and its draft.
    assert!(!c.can_release());
    assert_eq!(c.snapshot().draft, "hello");
    // Another message waits for this one.
    c.submit("something else".into());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.fake.count("POST", "/agents/runs"), 1);
    // The same text again: the receipt is queried first, then the same UUID.
    s.fake.set(|r| {
        if r.path.starts_with("/agents/requests/") {
            Err(status(404))
        } else if r.path == "/agents/runs" {
            let request = r.body.as_ref().unwrap()["request_id"]
                .as_str()
                .unwrap()
                .to_owned();
            Ok(run("run-1", &request, "succeeded", 3))
        } else {
            Ok(run("run-1", "x", "succeeded", 3))
        }
    });
    c.retry();
    settle(&c, "the confirmed run", |state| {
        state.session_id.as_deref() == Some("session-1")
    });
    let bodies = s.fake.bodies("/agents/runs");
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0]["request_id"], bodies[1]["request_id"]);
    assert_eq!(s.fake.count("GET", "/agents/requests/project-a/"), 1);
    settle(&c, "the release", |state| {
        state.pending.is_none() && !state.submitting
    });
    assert!(c.can_release());
    // A confirmed prompt leaves the composer.
    assert!(c.snapshot().draft.is_empty());
    let rows = texts(&c.snapshot());
    assert!(rows.contains(&("user".into(), "hello".into())));
    assert!(rows.contains(&("assistant".into(), "reply 3".into())));
}

#[test]
fn a_definite_refusal_forgets_the_submission() {
    let s = setup(Fake::new(|_| Err(status(422))));
    let c = controller(&s.hub, "tab-1");
    c.submit("hello".into());
    settle(&c, "the refusal", |state| state.error.is_some());
    // Forgetting the submission is a write of its own; the tab may go once
    // it has landed.
    settle(&c, "the release", |_| c.can_release());
}

#[test]
fn a_pending_receipt_survives_a_restart_and_is_confirmed_on_load() {
    let s = setup(Fake::new(|_| Err(lost())));
    let first = controller(&s.hub, "tab-1");
    first.submit("hello".into());
    settle(&first, "the lost receipt", |state| state.error.is_some());
    let request = s.fake.bodies("/agents/runs")[0]["request_id"]
        .as_str()
        .unwrap()
        .to_owned();
    drop(first);
    s.fake.set(move |r| {
        if r.path == format!("/agents/requests/project-a/{request}") {
            Ok(run("run-1", &request, "succeeded", 2))
        } else if r.path.ends_with("/runs") {
            Ok(json!([run("run-1", &request, "succeeded", 2)]))
        } else {
            Ok(run("run-1", &request, "succeeded", 2))
        }
    });
    let again = controller(&s.hub, "tab-1");
    settle(&again, "the confirmed receipt", |state| {
        state.session_id.as_deref() == Some("session-1") && !state.runs.is_empty()
    });
    assert!(again.can_release());
    // Confirmation never submits a second time.
    assert_eq!(s.fake.count("POST", "/agents/runs"), 1);
}

#[test]
fn closing_a_tab_never_stops_its_run() {
    let fake = Fake::new(|r| {
        if r.path == "/agents/runs" {
            Ok(run(
                "run-1",
                r.body.as_ref().unwrap()["request_id"].as_str().unwrap(),
                "running",
                1,
            ))
        } else {
            Ok(run("run-1", "x", "running", 1))
        }
    });
    let s = setup(fake);
    let c = controller(&s.hub, "tab-1");
    c.submit("hello".into());
    settle(&c, "the running turn", CloudAgentState::running);
    drop(c);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(s.fake.count("POST", "/agents/runs/run-1/stop"), 0);
}

#[test]
fn stop_and_approvals_target_the_exact_run_and_a_retry_keeps_its_decision() {
    let fake = Fake::new(|r| {
        let mut value = run("run-1", "req", "waiting_approval", 2);
        value["tools"] = json!([{"call_id": "call-1", "name": "bash", "input": {"command": "ls"}, "state": "waiting"}]);
        if r.path == "/agents/runs" {
            value["request_id"] = r.body.as_ref().unwrap()["request_id"].clone();
        }
        Ok(value)
    });
    let s = setup(fake);
    let c = controller(&s.hub, "tab-1");
    c.submit("hello".into());
    settle(&c, "the approval", |state| {
        !project_cloud_agent_runs(&state.runs).approvals.is_empty()
    });
    let projection = project_cloud_agent_runs(&c.snapshot().runs);
    let approval = projection.approvals[0].clone();
    assert_eq!(approval.kind, "command");
    assert_eq!(approval.command.as_deref(), Some("ls"));
    let call = approval.request_id.clone();
    c.approve(call.clone(), true);
    std::thread::sleep(Duration::from_millis(150));
    c.approve(call.clone(), true);
    std::thread::sleep(Duration::from_millis(150));
    // A different answer to the same call is refused.
    c.approve(call, false);
    std::thread::sleep(Duration::from_millis(150));
    let decisions = s.fake.bodies("/agents/runs/run-1/approvals/call-1");
    assert_eq!(decisions.len(), 2);
    assert_eq!(decisions[0]["decision_id"], decisions[1]["decision_id"]);
    assert_eq!(decisions[0]["allow"], true);
    c.stop();
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(s.fake.count("POST", "/agents/runs/run-1/stop"), 1);
}

#[test]
fn events_resume_by_sequence_a_reset_replaces_and_a_commit_publishes_once() {
    let fake = Fake::new(|r| {
        if r.path == "/agents/runs" {
            return Ok(run(
                "run-1",
                r.body.as_ref().unwrap()["request_id"].as_str().unwrap(),
                "running",
                1,
            ));
        }
        let mut done = run("run-1", "req", "succeeded", 9);
        done["publication"] = json!({"status": "committed"});
        Ok(done)
    });
    let s = setup(fake);
    let mut reset = serde_json::from_value::<Value>(run("run-1", "req", "running", 5)).unwrap();
    reset["snapshot"]["text"] = json!("partial");
    s.fake.events.lock().unwrap().push(vec![Event {
        id: 5,
        event: "reset".into(),
        data: reset,
    }]);
    let c = controller(&s.hub, "tab-1");
    c.submit("hello".into());
    settle(&c, "the finished run", |state| {
        !state.running()
            && state.session_id.is_some()
            && texts(state).iter().any(|(_, text)| text == "reply 9")
    });
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(s.published.load(Ordering::SeqCst), 1);
}

#[test]
fn one_history_request_per_agent_and_an_open_conversation_is_not_opened_twice() {
    let fake = Fake::new(|r| {
        if r.path == "/agents/sessions" {
            std::thread::sleep(Duration::from_millis(100));
            return Ok(json!([
                {"id": "session-1", "agent_id": "agent-1", "mode": "cloud_pi", "title": "First", "updated_at": "2026-10-02T00:00:00Z"},
                {"id": "session-2", "agent_id": "agent-1", "mode": "cloud_pi", "title": "Second", "updated_at": "2026-10-01T00:00:00Z"}]));
        }
        if r.path == "/agents/runs" {
            return Ok(run(
                "run-1",
                r.body.as_ref().unwrap()["request_id"].as_str().unwrap(),
                "succeeded",
                1,
            ));
        }
        if r.path.ends_with("/runs") {
            return Ok(json!([run("run-1", "req", "succeeded", 1)]));
        }
        Ok(run("run-1", "req", "succeeded", 1))
    });
    let s = setup(fake);
    let a = controller(&s.hub, "tab-a");
    a.submit("hello".into());
    settle(&a, "tab A's session", |state| {
        state.session_id.as_deref() == Some("session-1")
    });
    // Two refreshes at once: one request for the one known Agent.
    s.hub.refresh_history();
    s.hub.refresh_history();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !s.hub.history().loaded {
        assert!(
            std::time::Instant::now() < deadline,
            "the shared history did not settle"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(s.fake.count("GET", "/agents/sessions"), 1);
    let sessions = s.hub.history().sessions;
    assert_eq!(sessions.len(), 2);
    // Opening the conversation another tab shows is refused; the other one
    // opens with its runs.
    let (wake, _rx) = Wake::channel();
    let open = sessions.iter().find(|s| s.id == "session-1").cloned();
    assert!(CloudAgentController::new(s.hub.clone(), "tab-b", open, wake.clone()).is_err());
    let other = sessions.iter().find(|s| s.id == "session-2").cloned();
    let b = CloudAgentController::new(s.hub.clone(), "tab-b", other, wake).unwrap();
    assert_eq!(b.snapshot().session_id.as_deref(), Some("session-2"));
}

/// `cloudAgentController.test.ts`: "binds a submission to the current
/// workspace without exposing credentials" — the admission names this
/// Project's workbench and the prompt; the transport is handed no token.
#[test]
fn a_submission_names_this_projects_workbench_and_its_prompt() {
    let s = setup(Fake::new(|r| {
        let request = r.body.as_ref().unwrap()["request_id"].as_str().unwrap();
        Ok(run("run-1", request, "running", 1))
    }));
    let c = controller(&s.hub, "tab-1");
    c.submit("Edit notes".into());
    settle(&c, "the admitted run", |state| state.session_id.is_some());
    let body = &s.fake.bodies("/agents/runs")[0];
    assert_eq!(body["workbench_id"], "wb-1");
    assert_eq!(body["project_id"], "project-a");
    assert_eq!(body["prompt"], "Edit notes");
    let sent = format!("{:?}", s.fake.requests.lock().unwrap());
    assert!(!sent.contains("Bearer") && !sent.contains("access_token"));
}

/// `cloudAgentController.test.ts`: "keeps a draft after rejection and never
/// clears later edits on a delayed receipt".
#[test]
fn a_refusal_keeps_the_draft_and_a_late_receipt_keeps_later_edits() {
    let s = setup(Fake::new(|_| Err(status(403))));
    let c = controller(&s.hub, "tab-1");
    c.set_draft("Edit notes".into());
    c.submit("Edit notes".into());
    settle(&c, "the refusal", |state| {
        state.error.is_some() && !state.submitting
    });
    assert_eq!(c.snapshot().draft, "Edit notes");
    assert!(c.snapshot().pending.is_none());
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    let asked = Arc::new(AtomicUsize::new(0));
    let seen = asked.clone();
    s.fake.set(move |r| {
        seen.fetch_add(1, Ordering::SeqCst);
        let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(5));
        let request = r.body.as_ref().unwrap()["request_id"].as_str().unwrap();
        Ok(run("run-1", request, "running", 1))
    });
    c.submit("Edit notes".into());
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while asked.load(Ordering::SeqCst) == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the send did not start"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    c.set_draft("Next instruction".into());
    release.send(()).unwrap();
    settle(&c, "the late receipt", |state| {
        state.session_id.is_some() && !state.submitting
    });
    assert_eq!(c.snapshot().draft, "Next instruction");
}

/// `cloudAgentController.test.ts`: "restores a persisted accepted run without
/// submitting it again" — opening a conversation reads its runs and sends no
/// message.
#[test]
fn opening_a_conversation_reads_its_runs_and_sends_nothing() {
    let s = setup(Fake::new(|r| {
        if r.path.ends_with("/runs") {
            let mut saved = run("run-1", "req", "succeeded", 8);
            saved["snapshot"]["text"] = json!("Saved answer");
            Ok(json!([saved]))
        } else {
            Ok(json!([]))
        }
    }));
    let session: Session = serde_json::from_value(json!({"id": "session-1",
        "agent_id": "agent-1", "mode": "cloud_pi", "title": "Notes",
        "updated_at": "2026-10-01T00:00:00Z"}))
    .unwrap();
    let (wake, _rx) = Wake::channel();
    let c = CloudAgentController::new(s.hub.clone(), "tab-1", Some(session), wake).unwrap();
    settle(&c, "the saved run", |state| !state.runs.is_empty());
    assert!(
        texts(&c.snapshot())
            .iter()
            .any(|(_, text)| text == "Saved answer")
    );
    assert_eq!(s.fake.count("POST", "/"), 0);
}

/// `cloudAgentController.test.ts`: "keeps a 500 submission unresolved across
/// reopen and retries its receipt before admission".
#[test]
fn a_server_error_stays_unresolved_across_reopen_and_its_receipt_is_asked_first() {
    let s = setup(Fake::new(|_| Err(status(500))));
    let first = controller(&s.hub, "tab-1");
    first.set_draft("Connection test".into());
    first.submit("Connection test".into());
    settle(&first, "the server error", |state| {
        state.error.is_some() && !state.submitting
    });
    assert_eq!(first.snapshot().error_status, Some(500));
    let request = first.snapshot().pending.unwrap().request_id;
    drop(first);
    let again = controller(&s.hub, "tab-1");
    settle(&again, "the reopened tab", |state| !state.loading);
    let reopened = again.snapshot();
    assert_eq!(reopened.draft, "Connection test");
    assert_eq!(
        reopened.pending.map(|p| p.request_id),
        Some(request.clone())
    );
    assert!(reopened.runs.is_empty());
    assert_eq!(s.fake.count("POST", "/agents/runs"), 1);
    s.fake.set(|r| {
        if r.path.starts_with("/agents/requests/") {
            Err(status(404))
        } else if r.path == "/agents/runs" {
            let request = r.body.as_ref().unwrap()["request_id"].as_str().unwrap();
            Ok(run("run-1", request, "succeeded", 2))
        } else {
            Ok(json!([]))
        }
    });
    again.submit("Connection test".into());
    settle(&again, "the admitted retry", |state| {
        state.pending.is_none() && !state.submitting
    });
    let requests = s.fake.requests.lock().unwrap().clone();
    let receipt = requests
        .iter()
        .position(|(_, p, _)| *p == format!("/agents/requests/project-a/{request}"))
        .unwrap();
    let admission = requests
        .iter()
        .rposition(|(m, p, _)| m == "POST" && p == "/agents/runs")
        .unwrap();
    assert!(receipt < admission);
    assert_eq!(
        s.fake.bodies("/agents/runs")[1]["request_id"],
        request.as_str()
    );
    let state = again.snapshot();
    assert!(state.draft.is_empty() && state.error.is_none());
}

/// `cloudAgentController.test.ts`: "does not treat EOF as completion or
/// unknown/conflict outcomes as success" — empty event batches leave a run
/// running, and an unknown or conflicting outcome has no terminal state.
#[test]
fn an_empty_event_read_is_not_completion_and_unknown_outcomes_are_not_success() {
    let s = setup(Fake::new(|r| {
        if r.path == "/agents/runs" {
            let request = r.body.as_ref().unwrap()["request_id"].as_str().unwrap();
            Ok(run("run-1", request, "running", 1))
        } else if r.path.ends_with("/runs") || r.path.starts_with("/agents/sessions") {
            Ok(json!([]))
        } else {
            Ok(run("run-1", "req", "running", 1))
        }
    }));
    let c = controller(&s.hub, "tab-1");
    c.submit("Edit notes".into());
    settle(&c, "the running turn", CloudAgentState::running);
    // Two empty batches (an idle stream that ended) leave it running.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while s.fake.event_reads.load(Ordering::SeqCst) < 2 {
        assert!(std::time::Instant::now() < deadline, "no event read");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(c.snapshot().running());
    for state in ["outcome_unknown", "conflict"] {
        let mut value = run("run-2", "req", state, 3);
        value["snapshot"]["text"] = json!("Unconfirmed result");
        let projection = project_cloud_agent_runs(&[serde_json::from_value(value).unwrap()]);
        let reply = projection
            .messages
            .iter()
            .find(|m| m.role == "assistant")
            .unwrap();
        assert_eq!(reply.terminal_state, None, "{state}");
        assert_ne!(
            projection.presentation.unwrap().terminal_state,
            "completed",
            "{state}"
        );
    }
}

fn hub_for(fake: &Arc<Fake>, project: &str, storage: &str, dir: &std::path::Path) -> Arc<Hub> {
    Hub::new(
        Client::new(fake.clone(), project.into(), "wb-1".into()),
        storage.into(),
        dir.to_path_buf(),
        Box::new(|| {}),
    )
}

/// `useCloudAgentWorkspace.test.tsx`: what a hosted chat holds belongs to
/// its workspace identity (API, account, Project, root): another account,
/// API or Project starts empty, and the same identity finds it again.
#[test]
fn a_chats_pending_message_belongs_to_its_workspace_identity() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::new(|_| Err(lost()));
    let own = "puppyone-cloud://api/user-1/project-a/root/";
    let first = controller(&hub_for(&fake, "project-a", own, dir.path()), "tab-1");
    first.set_draft("Private draft".into());
    first.submit("Private draft".into());
    settle(&first, "the lost receipt", |s| {
        s.error.is_some() && !s.submitting
    });
    drop(first);
    for other in [
        "puppyone-cloud://api/user-2/project-a/root/",
        "puppyone-cloud://other-api/user-1/project-a/root/",
        "puppyone-cloud://api/user-1/project-b/root/",
    ] {
        let project = if other.contains("project-b") {
            "project-b"
        } else {
            "project-a"
        };
        let elsewhere = controller(&hub_for(&fake, project, other, dir.path()), "tab-1");
        settle(&elsewhere, "the other identity", |s| !s.loading);
        let state = elsewhere.snapshot();
        assert!(state.pending.is_none() && state.draft.is_empty(), "{other}");
    }
    let again = controller(&hub_for(&fake, "project-a", own, dir.path()), "tab-1");
    settle(&again, "the same identity", |s| !s.loading);
    assert_eq!(
        again.snapshot().pending.map(|p| p.prompt).as_deref(),
        Some("Private draft")
    );
}

/// `keeps a delayed admission with its original project while the user
/// changes projects`: a late receipt lands on the chat that sent it, never
/// on the next Project's.
#[test]
fn a_late_receipt_lands_on_the_chat_that_sent_it() {
    let dir = tempfile::tempdir().unwrap();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    let fake = Fake::new(move |r| {
        if r.path == "/agents/runs" {
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(5));
            let request = r.body.as_ref().unwrap()["request_id"].as_str().unwrap();
            return Ok(run("run-1", request, "succeeded", 2));
        }
        Ok(json!([]))
    });
    let first = controller(
        &hub_for(
            &fake,
            "project-a",
            "puppyone-cloud://api/user-1/project-a/root/",
            dir.path(),
        ),
        "tab-1",
    );
    first.submit("Private instruction".into());
    let next = controller(
        &hub_for(
            &fake,
            "project-b",
            "puppyone-cloud://api/user-1/project-b/root/",
            dir.path(),
        ),
        "tab-1",
    );
    release.send(()).unwrap();
    settle(&first, "the late receipt", |s| !s.runs.is_empty());
    settle(&next, "the next project", |s| !s.loading);
    assert!(next.snapshot().runs.is_empty());
    assert!(next.snapshot().draft.is_empty());
}

#[test]
fn structured_refusal_code_and_request_id_survive_and_clear_on_recovery() {
    let fake = Fake::new(|_| {
        Err(Error {
            status: Some(409),
            code: Some("agent_model_unconfigured"),
            request_id: Some("req-cloud-409".into()),
            unknown: false,
            message: "The service rejected this request.".into(),
        })
    });
    let s = setup(fake);
    let c = controller(&s.hub, "tab-1");
    c.set_draft("hello".into());
    c.submit("hello".into());
    settle(&c, "the structured refusal", |state| {
        state.error.is_some() && !state.submitting
    });
    let failed = c.snapshot();
    assert_eq!(failed.error_status, Some(409));
    assert_eq!(failed.error_code, Some("agent_model_unconfigured"));
    assert_eq!(failed.error_request_id.as_deref(), Some("req-cloud-409"));
    assert!(failed.pending.is_none());

    s.fake.set(|r| {
        if r.path == "/agents/runs" {
            let request = r.body.as_ref().unwrap()["request_id"].as_str().unwrap();
            Ok(run("run-1", request, "succeeded", 2))
        } else {
            Ok(json!([]))
        }
    });
    c.submit("hello".into());
    settle(&c, "the recovery", |state| {
        state.error.is_none() && !state.runs.is_empty() && !state.submitting
    });
    let recovered = c.snapshot();
    assert_eq!(recovered.error_status, None);
    assert_eq!(recovered.error_code, None);
    assert_eq!(recovered.error_request_id, None);
}

#[test]
fn shared_channel_submission_sends_project_visibility_and_idle_sync_picks_up_teammate_runs() {
    let teammate_posted = Arc::new(AtomicBool::new(false));
    let teammate_flag = teammate_posted.clone();
    let fake = Fake::new(move |r| {
        if r.path == "/agents/runs" {
            let body = r.body.as_ref().unwrap();
            let req = body["request_id"].as_str().unwrap();
            return Ok(json!({
                "id": "run-1", "project_id": "project-a", "workbench_id": "wb-1",
                "agent_id": "agent-1", "session_id": "session-team", "request_id": req,
                "user_id": "user-bob", "sender_name": "Bob", "session_visibility": "project",
                "prompt": body["prompt"].as_str().unwrap(), "state": "succeeded",
                "sequence": 2, "snapshot": {"text": "Done for Bob"},
                "created_at": "2026-12-02T05:00:00Z", "updated_at": "2026-12-02T05:00:01Z"
            }));
        }
        if r.path == "/agents/sessions/session-team/runs" {
            let mut list = vec![json!({
                "id": "run-1", "project_id": "project-a", "workbench_id": "wb-1",
                "agent_id": "agent-1", "session_id": "session-team", "request_id": "req-1",
                "user_id": "user-bob", "sender_name": "Bob", "session_visibility": "project",
                "prompt": "Hi team", "state": "succeeded",
                "sequence": 2, "snapshot": {"text": "Done for Bob"},
                "created_at": "2026-12-02T05:00:00Z", "updated_at": "2026-12-02T05:00:01Z"
            })];
            if teammate_flag.load(Ordering::SeqCst) {
                list.push(json!({
                    "id": "run-2", "project_id": "project-a", "workbench_id": "wb-1",
                    "agent_id": "agent-1", "session_id": "session-team", "request_id": "req-2",
                    "user_id": "user-alice", "sender_name": "Alice", "session_visibility": "project",
                    "prompt": "Follow up from Alice", "state": "succeeded",
                    "sequence": 3, "snapshot": {"text": "Done for Alice"},
                    "created_at": "2026-12-02T05:01:00Z", "updated_at": "2026-12-02T05:01:02Z"
                }));
            }
            return Ok(json!(list));
        }
        Ok(json!([]))
    });
    let dir = tempfile::tempdir().unwrap();
    let hub = Hub::new_with_user(
        Client::new(fake.clone(), "project-a".into(), "wb-1".into()),
        "puppyone-cloud://api/user-bob/project-a/root/".into(),
        dir.path().to_path_buf(),
        Some("user-bob".into()),
        Box::new(|| {}),
    );
    hub.set_idle_poll_ms(40);
    let (wake, _rx) = Wake::channel();
    let c = CloudAgentController::new_with_shared(hub, "team-tab", None, true, wake).unwrap();
    assert!(c.snapshot().is_shared());
    c.submit("Hi team".into());
    settle(&c, "bob's first shared turn", |s| {
        s.session_id.as_deref() == Some("session-team") && !s.running()
    });
    let body = &fake.bodies("/agents/runs")[0];
    assert_eq!(body["session_visibility"], "project");

    // Teammate Alice submits a run from another client; idle polling merges it automatically.
    teammate_posted.store(true, Ordering::SeqCst);
    settle(&c, "alice's teammate run arrives via idle sync", |s| {
        s.runs
            .iter()
            .any(|r| r.id == "run-2" && r.sender_name.as_deref() == Some("Alice"))
    });
    assert_eq!(c.snapshot().runs.len(), 2);
}

#[test]
fn take_over_stops_teammate_run_and_submits_followup_once_settled() {
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_flag = stopped.clone();
    let fake = Fake::new(move |r| {
        if r.path == "/agents/sessions/session-team/runs" {
            let state = if stopped_flag.load(Ordering::SeqCst) {
                "stopped"
            } else {
                "running"
            };
            return Ok(json!([{
                "id": "run-alice", "project_id": "project-a", "workbench_id": "wb-1",
                "agent_id": "agent-1", "session_id": "session-team", "request_id": "req-alice",
                "user_id": "user-alice", "sender_name": "Alice", "session_visibility": "project",
                "prompt": "Long task", "state": state, "stop_requested": stopped_flag.load(Ordering::SeqCst),
                "sequence": 1, "snapshot": {"text": "Working…"},
                "created_at": "2026-12-02T05:00:00Z", "updated_at": "2026-12-02T05:00:01Z"
            }]));
        }
        if r.path == "/agents/runs/run-alice/stop" {
            stopped_flag.store(true, Ordering::SeqCst);
            return Ok(json!({
                "id": "run-alice", "project_id": "project-a", "workbench_id": "wb-1",
                "agent_id": "agent-1", "session_id": "session-team", "request_id": "req-alice",
                "user_id": "user-alice", "sender_name": "Alice", "session_visibility": "project",
                "prompt": "Long task", "state": "stopped", "stop_requested": true,
                "sequence": 2, "snapshot": {"text": "Working…"},
                "created_at": "2026-12-02T05:00:00Z", "updated_at": "2026-12-02T05:00:02Z"
            }));
        }
        if r.path == "/agents/runs/run-alice" {
            let is_stopped = stopped_flag.load(Ordering::SeqCst);
            return Ok(json!({
                "id": "run-alice", "project_id": "project-a", "workbench_id": "wb-1",
                "agent_id": "agent-1", "session_id": "session-team", "request_id": "req-alice",
                "user_id": "user-alice", "sender_name": "Alice", "session_visibility": "project",
                "prompt": "Long task", "state": if is_stopped { "stopped" } else { "running" },
                "stop_requested": is_stopped, "sequence": if is_stopped { 2 } else { 1 },
                "snapshot": {"text": "Working…"},
                "created_at": "2026-12-02T05:00:00Z", "updated_at": "2026-12-02T05:00:02Z"
            }));
        }
        if r.path == "/agents/runs" {
            let body = r.body.as_ref().unwrap();
            let req = body["request_id"].as_str().unwrap();
            return Ok(json!({
                "id": "run-bob", "project_id": "project-a", "workbench_id": "wb-1",
                "agent_id": "agent-1", "session_id": "session-team", "request_id": req,
                "user_id": "user-bob", "sender_name": "Bob", "session_visibility": "project",
                "prompt": body["prompt"].as_str().unwrap(), "state": "succeeded",
                "sequence": 2, "snapshot": {"text": "Bob took over"},
                "created_at": "2026-12-02T05:01:00Z", "updated_at": "2026-12-02T05:01:01Z"
            }));
        }
        Ok(json!([]))
    });
    let dir = tempfile::tempdir().unwrap();
    let hub = Hub::new_with_user(
        Client::new(fake.clone(), "project-a".into(), "wb-1".into()),
        "puppyone-cloud://api/user-bob/project-a/root/".into(),
        dir.path().to_path_buf(),
        Some("user-bob".into()),
        Box::new(|| {}),
    );
    let session = Session {
        id: "session-team".into(),
        agent_id: "agent-1".into(),
        title: Some("Team Standup".into()),
        mode: "cloud_pi".into(),
        visibility: Some("project".into()),
        owner_user_id: Some("user-alice".into()),
        owner_name: Some("Alice".into()),
        updated_at: "2026-12-02T05:00:00Z".into(),
    };
    let (wake, _rx) = Wake::channel();
    let c = CloudAgentController::new(hub, "team-tab", Some(session), wake).unwrap();
    settle(&c, "alice's active run loaded", |s| {
        s.running() && s.active_run_is_teammate()
    });
    assert_eq!(c.snapshot().active_sender_name().as_deref(), Some("Alice"));

    // Bob takes over with a follow-up prompt.
    c.take_over(Some("My turn now".into()));
    settle(&c, "bob's takeover run completed", |s| {
        s.runs
            .iter()
            .any(|r| r.id == "run-bob" && r.prompt == "My turn now")
    });
    assert_eq!(fake.count("POST", "/agents/runs/run-alice/stop"), 1);
    assert_eq!(fake.bodies("/agents/runs").len(), 1);
    assert!(
        fake.bodies("/agents/runs")[0]
            .get("session_visibility")
            .is_none()
    );
}

#[test]
fn history_discovers_project_agents_when_cache_is_empty() {
    let fake = Fake::new(|r| {
        if r.path == "/projects/project-a/access/surfaces" {
            return Ok(json!([{"id": "agent-discovered", "kind": "agent"}]));
        }
        if r.path == "/agents/sessions" {
            return Ok(json!([{
                "id": "session-shared", "agent_id": "agent-discovered", "mode": "cloud_pi",
                "title": "Launch Room", "visibility": "project",
                "owner_user_id": "user-alice", "owner_name": "Alice",
                "updated_at": "2026-12-02T05:00:00Z"
            }]));
        }
        Ok(json!([]))
    });
    let s = setup(fake);
    s.hub.refresh_history();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !s.hub.history().loaded {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    let sessions = s.hub.history().sessions;
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "session-shared");
    assert!(sessions[0].is_shared());
    assert_eq!(
        s.fake.count("GET", "/projects/project-a/access/surfaces"),
        1
    );
}

#[test]
fn history_falls_back_to_project_sessions_when_project_agents_returns_empty() {
    let fake = Fake::new(|r| {
        if r.path == "/projects/project-a/access/surfaces" || r.path == "/access/surfaces" {
            return Ok(json!([]));
        }
        if r.path == "/agents/sessions" {
            let has_agent_filter = r.query.iter().any(|(k, _)| k == "agent_id");
            assert!(!has_agent_filter);
            return Ok(json!([{
                "id": "session-from-mac",
                "agent_id": "agent-hosted-default",
                "mode": "cloud_pi",
                "title": "Existing Cloud Thread",
                "visibility": "private",
                "updated_at": "2026-12-06T12:00:00Z"
            }]));
        }
        Ok(json!([]))
    });
    let s = setup(fake);
    s.hub.refresh_history();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !s.hub.history().loaded {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    let sessions = s.hub.history().sessions;
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "session-from-mac");
    assert_eq!(sessions[0].agent_id, "agent-hosted-default");
}

#[test]
fn reopen_by_session_id_bypasses_empty_history_and_hydrates_from_swr_cache() {
    let hold_runs = Arc::new(AtomicBool::new(false));
    let serve_seq = Arc::new(AtomicUsize::new(1));
    let fake = Fake::new({
        let hold_runs = hold_runs.clone();
        let serve_seq = serve_seq.clone();
        move |r| {
            if r.path == "/agents/sessions/session-1/runs" {
                while hold_runs.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let seq = serve_seq.load(Ordering::SeqCst) as u64;
                return Ok(json!([run("run-1", "req-1", "completed", seq)]));
            }
            Ok(json!([]))
        }
    });
    let s = setup(fake);
    // Brand-new Hub: history has never been fetched or populated.
    assert!(!s.hub.history().loaded);
    assert!(s.hub.history().sessions.is_empty());

    let (wake, _rx) = Wake::channel();
    let stub = Session::by_id("session-1", Some("Release Planning".into()));
    let c1 = CloudAgentController::new(s.hub.clone(), "tab-a", Some(stub.clone()), wake).unwrap();
    // Immediately bound to session-1 with seed title on frame 0.
    let initial = c1.snapshot();
    assert_eq!(initial.session_id.as_deref(), Some("session-1"));
    assert_eq!(initial.seed_title.as_deref(), Some("Release Planning"));

    // Observer fetches GET /runs directly without waiting for /agents/sessions
    // and hydrates agent_id + runs + transcript cache.
    settle(&c1, "deterministic reopen runs loaded", |st| {
        !st.loading && st.runs.len() == 1
    });
    let loaded = c1.snapshot();
    assert_eq!(loaded.agent_id.as_deref(), Some("agent-1"));
    assert_eq!(
        texts(&loaded),
        vec![
            ("user".into(), "hello".into()),
            ("assistant".into(), "reply 1".into())
        ]
    );
    assert_eq!(s.fake.count("GET", "/agents/sessions/session-1/runs"), 1);
    drop(c1);

    // Reopen the same session while the network is stalled: SWR cache hydrates
    // cached runs synchronously at 0ms before GET /runs returns.
    hold_runs.store(true, Ordering::SeqCst);
    serve_seq.store(2, Ordering::SeqCst);
    let (wake2, _rx2) = Wake::channel();
    let c2 = CloudAgentController::new(s.hub.clone(), "tab-b", Some(stub), wake2).unwrap();
    let cached = c2.snapshot();
    assert_eq!(
        texts(&cached),
        vec![
            ("user".into(), "hello".into()),
            ("assistant".into(), "reply 1".into())
        ],
        "reopened Cloud session renders cached transcript at 0ms while revalidating"
    );
    assert_eq!(cached.agent_id.as_deref(), Some("agent-1"));

    // Unblock network revalidation -> smoothly updates to sequence 2.
    hold_runs.store(false, Ordering::SeqCst);
    settle(&c2, "SWR revalidation settled", |st| {
        !st.loading && st.runs.last().is_some_and(|r| r.sequence == 2)
    });
    assert_eq!(
        texts(&c2.snapshot()),
        vec![
            ("user".into(), "hello".into()),
            ("assistant".into(), "reply 2".into())
        ]
    );
}

#[test]
fn update_visibility_and_takeover_task_update_owner_visibility_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let vis_state = Arc::new(Mutex::new("project".to_owned()));
    let owner_state = Arc::new(Mutex::new(("user-alice".to_owned(), "Alice".to_owned())));
    let fake = Fake::new({
        let vis_state = vis_state.clone();
        let owner_state = owner_state.clone();
        move |req| {
            if req.method == "PATCH" && req.path == "/agents/sessions/session-team/visibility" {
                let next = req
                    .body
                    .as_ref()
                    .and_then(|b| b["visibility"].as_str())
                    .unwrap_or("private")
                    .to_owned();
                *vis_state.lock().unwrap() = next.clone();
                let (oid, oname) = owner_state.lock().unwrap().clone();
                return Ok(json!({
                    "id": "session-team",
                    "agent_id": "agent-1",
                    "title": "Team Q2",
                    "mode": "cloud_pi",
                    "visibility": next,
                    "owner_user_id": oid,
                    "owner_name": oname,
                    "updated_at": "2026-12-04T02:00:00Z"
                }));
            }
            if req.method == "POST" && req.path == "/agents/sessions/session-team/takeover" {
                *owner_state.lock().unwrap() = ("user-bob".to_owned(), "Bob".to_owned());
                let vis = vis_state.lock().unwrap().clone();
                return Ok(json!({
                    "id": "session-team",
                    "agent_id": "agent-1",
                    "title": "Team Q2",
                    "mode": "cloud_pi",
                    "visibility": vis,
                    "owner_user_id": "user-bob",
                    "owner_name": "Bob",
                    "updated_at": "2026-12-04T02:05:00Z"
                }));
            }
            if req.path == "/agents/sessions/session-team/runs" {
                let vis = vis_state.lock().unwrap().clone();
                let (oid, oname) = owner_state.lock().unwrap().clone();
                return Ok(json!({"data": [{
                    "id": "run-1",
                    "project_id": "project-team",
                    "workbench_id": "wb-1",
                    "agent_id": "agent-1",
                    "session_id": "session-team",
                    "request_id": "req-1",
                    "user_id": "user-alice",
                    "sender_name": "Alice",
                    "session_visibility": vis,
                    "session_owner_user_id": oid,
                    "session_owner_name": oname,
                    "prompt": "Prepare Q2 report",
                    "state": "succeeded",
                    "sequence": 2,
                    "snapshot": {"text": "Draft ready."},
                    "created_at": "2026-12-04T01:00:00Z",
                    "updated_at": "2026-12-04T01:01:00Z"
                }]}));
            }
            Ok(json!({}))
        }
    });
    let hub = Hub::new_with_user(
        Client::new(fake.clone(), "project-team".into(), "wb-1".into()),
        "puppyone-cloud://api/user-bob/project-team/root/".into(),
        dir.path().to_path_buf(),
        Some("user-bob".into()),
        Box::new(|| {}),
    );
    hub.set_team_machine(true);
    let session = Session {
        id: "session-team".into(),
        agent_id: "agent-1".into(),
        title: Some("Team Q2".into()),
        mode: "cloud_pi".into(),
        visibility: Some("project".into()),
        owner_user_id: Some("user-alice".into()),
        owner_name: Some("Alice".into()),
        updated_at: "2026-12-04T01:01:00Z".into(),
    };
    let (wake, _rx) = Wake::channel();
    let ctrl =
        CloudAgentController::new_with_shared(hub.clone(), "tab-team", Some(session), true, wake)
            .unwrap();
    settle(&ctrl, "teammate task loaded", |st| {
        !st.loading && st.runs.len() == 1
    });
    let snap = ctrl.snapshot();
    assert!(snap.is_teammate_task());
    assert!(snap.is_shared());
    assert_eq!(snap.owner_display_name().as_deref(), Some("Alice"));
    assert_eq!(snap.task_status(), CloudTaskStatus::Done);

    // Bob takes over Alice's task.
    ctrl.takeover_task();
    settle(&ctrl, "takeover settled", |st| {
        st.is_owner() && st.resolving.is_none()
    });
    let taken = ctrl.snapshot();
    assert!(!taken.is_teammate_task());
    assert_eq!(taken.owner_display_name().as_deref(), Some("Bob"));
    assert_eq!(taken.taken_over_notice.as_deref(), Some("Bob"));
    assert_eq!(
        fake.count("POST", "/agents/sessions/session-team/takeover"),
        1
    );

    // Now as owner, Bob locks the task -> private, then unlocks -> project.
    ctrl.update_visibility(false);
    settle(&ctrl, "visibility locked", |st| {
        !st.visibility_updating && !st.is_shared()
    });
    assert_eq!(
        fake.bodies("/agents/sessions/session-team/visibility"),
        vec![json!({"visibility": "private"})]
    );

    ctrl.update_visibility(true);
    settle(&ctrl, "visibility unlocked", |st| {
        !st.visibility_updating && st.is_shared()
    });
    assert_eq!(
        fake.bodies("/agents/sessions/session-team/visibility"),
        vec![
            json!({"visibility": "private"}),
            json!({"visibility": "project"}),
        ]
    );
}

#[test]
fn cold_load_commits_runs_and_latest_tools_atomically_without_intermediate_jump() {
    let (runs_seen_tx, runs_seen_rx) = std::sync::mpsc::channel();
    let (release_snap_tx, release_snap_rx) = std::sync::mpsc::channel();
    let release_snap_rx = Arc::new(Mutex::new(release_snap_rx));
    let fake = Fake::new(move |req| {
        if req.path == "/agents/sessions/session-tools/runs" {
            let mut r = run("run-tools", "req-1", "succeeded", 2);
            r["session_id"] = json!("session-tools");
            r["snapshot"] = json!({"text": "Done checking files."});
            // Match production `/sessions/{id}/runs`: omits `tools`.
            return Ok(json!({"data": [r]}));
        }
        if req.path == "/agents/runs/run-tools" {
            let _ = runs_seen_tx.send(());
            let _ = release_snap_rx.lock().unwrap().recv();
            let mut r = run("run-tools", "req-1", "succeeded", 2);
            r["session_id"] = json!("session-tools");
            r["snapshot"] = json!({"text": "Done checking files."});
            r["tools"] = json!([{
                "call_id": "call-1",
                "name": "bash",
                "input": {"command": "ls -la"},
                "state": "completed",
                "result": {"isError": false, "content": [{"type": "text", "text": "README.md"}]}
            }]);
            return Ok(r);
        }
        Ok(json!({}))
    });
    let s = setup(fake);
    let session = Session {
        id: "session-tools".into(),
        agent_id: "agent".into(),
        title: Some("Check files".into()),
        mode: "cloud_pi".into(),
        visibility: None,
        owner_user_id: None,
        owner_name: None,
        updated_at: "2026-12-04T08:00:00Z".into(),
    };
    let (wake, _rx) = Wake::channel();
    let ctrl = CloudAgentController::new(s.hub.clone(), "tab-atomic", Some(session), wake).unwrap();
    runs_seen_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("runs fetched and snapshot requested");
    // Before snapshot returns with tools, the tab must stay in loading instead
    // of painting a tool-less page that will jump once tools arrive.
    let mid = ctrl.snapshot();
    assert!(mid.loading, "still loading until tools snapshot arrives");
    assert!(
        mid.runs.is_empty(),
        "must not paint tool-less runs before snapshot completes: {:?}",
        mid.runs
    );

    release_snap_tx.send(()).unwrap();
    settle(&ctrl, "atomic load completed with tools", |st| {
        !st.loading && st.runs.len() == 1
    });
    let done = ctrl.snapshot();
    assert_eq!(done.runs.len(), 1);
    assert_eq!(
        done.runs[0].tools.as_ref().map(Vec::len),
        Some(1),
        "tools land in the same single commit as the runs"
    );
}

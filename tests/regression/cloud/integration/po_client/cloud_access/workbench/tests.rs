//! Real loopback HTTP + streaming fixtures with synthetic auth and injected
//! memory storage. Never a native vault, hosted project, browser or deployment.
//!
//! Provider, opening and event tests over a loopback Cloud.
//!
//! `workspace-state.md` acceptance matrix (C-15.1):
//!
//! | # | Row | Evidence |
//! |---|---|---|
//! | 1 | No local folder: sign in, list, open, read, write | `live_files_share_the_facade_without_a_local_root_or_git_fallback`, `app::tests::cloud_opening::a_catalog_reload_keeps_an_open_failure_and_retry_reopens_that_project` |
//! | 2 | Missing, wrong-host or unauthorized association stays Local with scoped recovery | `app::tests::cloud_opening::a_refused_association_leaves_the_account_catalog_usable`, `app::tests::a_failed_header_switch_stays_local_with_its_recovery_in_place`, `crate::cloud_access::repository` |
//! | 3 | A mismatched target or failed root read commits nothing | `exact_authorized_root_and_running_generation_are_required_before_handoff`, `app::tests::a_failed_header_switch_stays_local_with_its_recovery_in_place` |
//! | 4 | Cancel, a new selection, sign-out or another account: no late navigation or old-account mutation | `lease_revocation_interrupts_reads_and_rejects_late_mutation_receipts`, `explicit_opening_cancelled_at_files_cannot_deliver_a_provider`, `app::tests::cloud_opening::turning_cloud_off_cancels_an_opening_in_flight` |
//! | 5 | The same account signing in again rebinds documents and saves | `a_reopened_lease_rebinds_a_document_baseline_and_saves`, `documents::tests::a_new_lease_of_the_same_storage_rebinds_the_working_copy_and_keeps_saving` |
//! | 6 | Homepage listing, merge, order, Open menu, account frame, cancel and retry | `app::tests::the_homepage_merges_a_linked_checkout_and_remembers_where_it_opened`, `crate::cloud_access::catalog` |
//! | 7 | Projects isolate content and drafts; Local restores | `content_integrity_and_foreign_revisions_fail_closed`, `app::tests::the_header_switches_a_linked_checkout_to_cloud_and_back_keeping_both_hosts` |
//! | 8 | Read-only grants and Scope hold; an outage never shows local bytes | `readonly_grants_and_invalid_paths_fail_before_mutation_dispatch`, `exact_authorized_root_and_running_generation_are_required_before_handoff`, `live_files_share_the_facade_without_a_local_root_or_git_fallback` |
//!
//! Failure injection (C-15.2): `app::tests::cloud_opening::injected_opening_failures_reach_the_recovery_with_the_product_code`
//! (transport, timeouts, 5xx, reason codes, 402/403/404/426/429),
//! `crate::cloud_access::failure` (the full table), `service_generation_errors_are_not_misclassified_as_file_conflicts`
//! and `reconnect_revalidates_without_wake_and_wrong_generation_retires_the_lease`
//! (generation replaced), `non_sse_responses_fail_closed`,
//! `transport_losses_keep_reconnecting_and_never_end_the_workspace`,
//! and `streaming_auth_refresh_and_planned_renewal_do_not_exhaust_reconnect_budget` (SSE drops).
use super::*;
use crate::{cloud_access::account as auth, cloud_access::account::Environment};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize},
        mpsc,
    },
    thread,
};
const GENERATION: &str = "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859";

fn opening_row(state: &str) -> Value {
    json!({"id":"workspace-a","project_id":"project-a","generation":GENERATION,"state":state,"operation":null})
}
fn explicit_open(
    f: &Fixture,
    cancel: &Cancellation,
    progress: impl FnMut(opening::Phase),
) -> std::result::Result<Prepared, opening::Failure> {
    opening::prepare(
        f.broker.clone(),
        f.binding.clone(),
        Target::ProjectRoot {
            project_id: "project-a".into(),
        },
        cancel,
        false,
        progress,
    )
}

#[test]
fn explicit_opening_reuses_running_workbench_and_reads_files_before_handoff() {
    let f = Fixture::new();
    let mut phases = Vec::new();
    let prepared = explicit_open(&f, &Cancellation::default(), |p| phases.push(p)).unwrap();
    let (workspace, root) = prepared.into_parts().unwrap();
    assert_eq!(
        phases,
        vec![opening::Phase::Checking, opening::Phase::Files]
    );
    assert!(!root.is_empty());
    assert!(workspace.local_root().is_none());
    assert_eq!(f.state.count("POST", "/workbench"), 0);
    assert_eq!(f.state.count("GET", "/workbench"), 1);
    assert_eq!(f.state.count("GET", "/files"), 1);
}

#[test]
fn explicit_opening_wakes_once_and_only_observes_pending_operation() {
    let f = Fixture::new();
    f.state
        .opening_status
        .lock()
        .unwrap()
        .extend([opening_row("paused"), opening_row("running")]);
    let mut pending = opening_row("starting");
    pending["operation"] = json!({"pending":true,"deadline":null,"error":null,"retryable":true});
    *f.state.opening_reply.lock().unwrap() = Some(pending);
    let mut phases = Vec::new();
    let prepared = explicit_open(&f, &Cancellation::default(), |p| phases.push(p)).unwrap();
    assert_eq!(
        phases,
        vec![
            opening::Phase::Checking,
            opening::Phase::Connecting,
            opening::Phase::Files
        ]
    );
    assert_eq!(f.state.count("POST", "/workbench"), 1);
    assert_eq!(f.state.count("GET", "/workbench"), 2);
    assert!(
        f.state
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|(m, p)| m == "GET" && p.ends_with("workbench?wait_seconds=20"))
    );
    assert!(prepared.into_parts().is_ok());
}

/// `cloudWorkspaceReadiness`: a server that ignores `wait_seconds` and
/// answers a pending opening at once is polled at most once a second, and a
/// ready answer is used without any added delay.
#[test]
fn a_fast_legacy_answer_is_paced_and_a_ready_one_is_not_delayed() {
    let f = Fixture::new();
    let mut waiting = opening_row("starting");
    waiting["operation"] =
        json!({"pending":true,"deadline":null,"error":null,"retryable":true,"phase":"connecting"});
    f.state.opening_status.lock().unwrap().extend([
        opening_row("paused"),
        waiting.clone(),
        opening_row("running"),
    ]);
    *f.state.opening_reply.lock().unwrap() = Some(waiting);
    let started = Instant::now();
    explicit_open(&f, &Cancellation::default(), |_| {}).unwrap();
    let elapsed = started.elapsed();
    assert_eq!(f.state.count("GET", "/workbench"), 3);
    assert!(elapsed >= Duration::from_secs(1), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
}
/// N-7: `initializing` and `checking_files` mean the wait is for the files.
/// N-8: the operation's reason decides the copy and the action.
#[test]
fn an_opening_follows_the_server_phase_and_keeps_its_reason() {
    let f = Fixture::new();
    let mut preparing = opening_row("starting");
    preparing["operation"] = json!({"pending":true,"deadline":null,"error":null,"retryable":true,"phase":"checking_files"});
    f.state.opening_status.lock().unwrap().extend([
        opening_row("paused"),
        preparing,
        opening_row("running"),
    ]);
    let mut pending = opening_row("starting");
    pending["operation"] =
        json!({"pending":true,"deadline":null,"error":null,"retryable":true,"phase":"starting"});
    *f.state.opening_reply.lock().unwrap() = Some(pending);
    let mut phases = Vec::new();
    let mut files_after = None;
    explicit_open(&f, &Cancellation::default(), |p| {
        if p == opening::Phase::Files {
            files_after = Some(f.state.count("GET", "/workbench"));
        }
        phases.push(p)
    })
    .unwrap();
    assert_eq!(
        phases,
        vec![
            opening::Phase::Checking,
            opening::Phase::Connecting,
            opening::Phase::Files
        ]
    );
    // The Files stage begins while the server still checks its files,
    // before the poll that finds it running.
    assert_eq!(files_after, Some(2));
    assert_eq!(f.state.count("GET", "/workbench"), 3);

    for (reason, retryable, code, recovery) in [
        (
            "workbench_plan_required",
            false,
            "workspace-plan-required",
            opening::Recovery::Account,
        ),
        (
            "workbench_hours_exhausted",
            false,
            "workspace-hours-exhausted",
            opening::Recovery::Account,
        ),
        (
            "workbench_billing_pending",
            true,
            "workspace-billing-pending",
            opening::Recovery::Retry,
        ),
        (
            "workbench_billing_conflict",
            false,
            "workspace-billing-conflict",
            opening::Recovery::None,
        ),
        (
            "workbench_billing_unavailable",
            false,
            "workspace-billing-unavailable",
            opening::Recovery::None,
        ),
        (
            "workbench_preparing",
            true,
            "workspace-preparing",
            opening::Recovery::Retry,
        ),
        (
            "something_new",
            false,
            "workspace-open-failed",
            opening::Recovery::None,
        ),
    ] {
        let f = Fixture::new();
        f.state
            .opening_status
            .lock()
            .unwrap()
            .push_back(opening_row("paused"));
        let mut failed = opening_row("starting");
        failed["operation"] =
            json!({"pending":false,"deadline":null,"error":reason,"retryable":retryable});
        *f.state.opening_reply.lock().unwrap() = Some(failed);
        let error = explicit_open(&f, &Cancellation::default(), |_| {})
            .err()
            .unwrap();
        assert_eq!((error.code, error.recovery), (code, recovery), "{reason}");
    }
}

#[test]
fn explicit_opening_keeps_the_billing_reason_while_the_machine_is_protected() {
    for (reason, code) in [
        ("workbench_hours_exhausted", "workspace-hours-exhausted"),
        ("workbench_plan_required", "workspace-plan-required"),
    ] {
        for state in ["allocating", "resuming", "retained", "cleanup_pending"] {
            let f = Fixture::new();
            let mut row = opening_row(state);
            row["operation"] = json!({
                "id":"op-billing-1", "phase":"failed", "pending":false,
                "error":reason, "retryable":false
            });
            *f.state.runtime.lock().unwrap() = Some(row);
            let error = explicit_open(&f, &Cancellation::default(), |_| {})
                .err()
                .unwrap();
            assert_eq!(error.code, code);
            assert_eq!(error.reason, Some(reason));
            assert_eq!(error.status, Some(402));
            assert_eq!(error.recovery, opening::Recovery::Account);
            assert_eq!(
                error.diagnostic().unwrap().1.as_deref(),
                Some("op-billing-1")
            );
            assert_eq!(f.state.count("POST", "/workbench"), 0);
        }
    }
}

#[test]
fn explicit_opening_rechecks_hours_after_reconciliation() {
    for state in ["retired", "paused"] {
        let f = Fixture::new();
        let mut previous = opening_row(state);
        previous["operation"] = json!({
            "phase":"failed", "pending":false, "error":"workbench_hours_exhausted", "retryable":false
        });
        f.state.opening_status.lock().unwrap().push_back(previous);
        *f.state.opening_reply.lock().unwrap() = Some(opening_row("running"));
        explicit_open(&f, &Cancellation::default(), |_| {}).unwrap();
        assert_eq!(f.state.count("POST", "/workbench"), 1);
    }
}

#[test]
fn explicit_opening_recovery_and_access_denial_never_wake() {
    for retained in ["retained", "cleanup_pending"] {
        let f = Fixture::new();
        *f.state.runtime.lock().unwrap() = Some(opening_row(retained));
        let error = explicit_open(&f, &Cancellation::default(), |_| {})
            .err()
            .unwrap();
        assert_eq!(error.code, "workspace-recovery-required");
        assert_eq!(error.recovery, opening::Recovery::None);
        assert_eq!(f.state.count("POST", "/workbench"), 0);
    }
    let f = Fixture::new();
    *f.state.context.lock().unwrap() = Some(
        json!({"target":{"kind":"project_root","project_id":"project-a"},"project":{"id":"project-a","name":"Fixture","capabilities":[]},"scope_path":null}),
    );
    assert_eq!(
        explicit_open(&f, &Cancellation::default(), |_| {})
            .err()
            .unwrap()
            .recovery,
        opening::Recovery::None
    );
    assert_eq!(f.state.count("GET", "/workbench"), 0);
}

#[test]
fn explicit_opening_generation_replacement_and_deadline_fail_before_files() {
    // Replaced while opening: opened again once by itself; replaced again,
    // it is reported. A missed start deadline is reported at once.
    for expired in [false, true] {
        let f = Fixture::new();
        let replaced = || {
            let mut row = opening_row("running");
            row["generation"] = json!(uuid::Uuid::new_v4().to_string());
            row
        };
        f.state.opening_status.lock().unwrap().extend([
            opening_row("paused"),
            replaced(),
            opening_row("paused"),
            replaced(),
        ]);
        let mut pending = opening_row("starting");
        pending["operation"] = json!({"pending":true,"deadline":if expired {Some("2000-01-01T00:00:00Z")} else {None},"error":null,"retryable":true});
        *f.state.opening_reply.lock().unwrap() = Some(pending);
        let failure = explicit_open(&f, &Cancellation::default(), |_| {})
            .err()
            .unwrap();
        let attempts = if expired { 1 } else { 2 };
        assert_eq!(
            (failure.code, failure.reopen),
            if expired {
                ("workspace-start-timeout", false)
            } else {
                ("workspace-changed", true)
            }
        );
        assert_eq!(f.state.count("GET", "/files"), 0);
        assert_eq!(f.state.count("POST", "/workbench"), attempts);
        assert_eq!(
            f.state.count("GET", "/workbench"),
            2 * attempts - usize::from(expired)
        );
    }
}

#[test]
fn explicit_opening_cancelled_at_files_cannot_deliver_a_provider() {
    let f = Fixture::new();
    let cancel = Cancellation::default();
    let result = explicit_open(&f, &cancel, |phase| {
        if phase == opening::Phase::Files {
            cancel.cancel()
        }
    });
    assert!(result.is_err());
    assert_eq!(f.state.count("GET", "/files"), 0);
}

struct Gate {
    held: AtomicBool,
    arrived: AtomicUsize,
    lock: Mutex<()>,
    changed: Condvar,
}
impl Gate {
    fn new() -> Self {
        Self {
            held: AtomicBool::new(false),
            arrived: AtomicUsize::new(0),
            lock: Mutex::new(()),
            changed: Condvar::new(),
        }
    }
    fn block(&self, stop: &AtomicBool) {
        self.arrived.fetch_add(1, Ordering::SeqCst);
        let mut lock = self.lock.lock().unwrap();
        while self.held.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
            lock = self
                .changed
                .wait_timeout(lock, Duration::from_millis(10))
                .unwrap()
                .0;
        }
    }
    fn release(&self) {
        self.held.store(false, Ordering::SeqCst);
        self.changed.notify_all();
    }
}
struct State {
    files: Mutex<BTreeMap<String, Option<Vec<u8>>>>,
    requests: Mutex<Vec<(String, String)>>,
    streams: Mutex<HashMap<usize, mpsc::Sender<String>>>,
    stream_count: AtomicUsize,
    read: Gate,
    write: Gate,
    /// Only writes of this path wait at `write` (`live.hold(path)`).
    write_only: Mutex<Option<String>>,
    stop: AtomicBool,
    readonly: AtomicBool,
    denied: AtomicBool,
    drop_write_reply: AtomicBool,
    stream_disconnects: AtomicUsize,
    stream_401: AtomicUsize,
    stream_wrong_type: AtomicBool,
    /// The Workspace sleeps: file and stream requests are refused with
    /// `workbench_not_running` until a POST wakes it, as `replace_on_wake`
    /// says, under the same generation or another one.
    asleep: AtomicBool,
    replace_on_wake: AtomicBool,
    expires: AtomicUsize,
    file_failure: Mutex<Option<(u16, &'static str)>>,
    context: Mutex<Option<Value>>,
    runtime: Mutex<Option<Value>>,
    opening_status: Mutex<std::collections::VecDeque<Value>>,
    opening_reply: Mutex<Option<Value>>,
    file_reply: Mutex<Option<Value>>,
}
impl State {
    fn new() -> Self {
        Self {
            files: Mutex::new(BTreeMap::from([
                ("live.md".into(), Some(b"live before Git\n".to_vec())),
                ("image.png".into(), Some(vec![137, 80, 78, 71, 0, 255])),
            ])),
            requests: Mutex::new(Vec::new()),
            streams: Mutex::new(HashMap::new()),
            stream_count: AtomicUsize::new(0),
            read: Gate::new(),
            write: Gate::new(),
            write_only: Mutex::new(None),
            stop: AtomicBool::new(false),
            readonly: AtomicBool::new(false),
            denied: AtomicBool::new(false),
            drop_write_reply: AtomicBool::new(false),
            stream_disconnects: AtomicUsize::new(0),
            stream_401: AtomicUsize::new(0),
            stream_wrong_type: AtomicBool::new(false),
            asleep: AtomicBool::new(false),
            replace_on_wake: AtomicBool::new(false),
            expires: AtomicUsize::new(3600),
            file_failure: Mutex::new(None),
            context: Mutex::new(None),
            runtime: Mutex::new(None),
            opening_status: Mutex::default(),
            opening_reply: Mutex::new(None),
            file_reply: Mutex::new(None),
        }
    }
    fn count(&self, method: &str, suffix: &str) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p)| m == method && p.split('?').next().unwrap().ends_with(suffix))
            .count()
    }
    fn event(&self, value: &str) {
        for sender in self.streams.lock().unwrap().values() {
            let _ = sender.send(value.into());
        }
    }
    fn reset(&self) {
        self.event(&format!(
            "event: change\r\ndata: {{\"generation\":\"{GENERATION}\",\"reset\":true}}\r\n\r\n"
        ));
    }
}
struct Fixture {
    state: Arc<State>,
    broker: Arc<Broker>,
    binding: Binding,
    server: Option<thread::JoinHandle<()>>,
}
impl Fixture {
    fn new() -> Self {
        Self::with_expiry(3600)
    }
    fn with_expiry(expires: usize) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let environment = Environment::new(&format!("{origin}/api/v1"), &origin).unwrap();
        let state = Arc::new(State::new());
        state.expires.store(expires, Ordering::SeqCst);
        let shared = state.clone();
        let server = thread::spawn(move || {
            let mut threads = Vec::new();
            while !shared.stop.load(Ordering::SeqCst) {
                if let Ok((stream, _)) = listener.accept() {
                    let state = shared.clone();
                    let origin = origin.clone();
                    threads.push(thread::spawn(move || connection(stream, state, &origin)));
                } else {
                    thread::sleep(Duration::from_millis(2));
                }
            }
            for child in threads {
                let _ = child.join();
            }
        });
        let (broker, binding) = auth::protocol_fixture(environment);
        Self {
            state,
            broker,
            binding,
            server: Some(server),
        }
    }
    fn prepare(&self) -> Result<Prepared> {
        prepare_running(
            self.broker.clone(),
            self.binding.clone(),
            Target::ProjectRoot {
                project_id: "project-a".into(),
            },
            &Cancellation::default(),
        )
    }
    fn open(&self) -> Arc<Workspace> {
        self.scoped().0
    }
    fn scoped(&self) -> (Arc<Workspace>, Arc<Shared>) {
        let prepared = self.prepare().unwrap();
        let shared = prepared.shared.clone();
        (prepared.into_parts().unwrap().0, shared)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::SeqCst);
        self.state.read.release();
        self.state.write.release();
        let _ = self.server.take().unwrap().join();
    }
}
fn reply(stream: &mut TcpStream, status: u16, value: Value) {
    let body = value.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} Result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}
fn failure(stream: &mut TcpStream, status: u16, code: &str) {
    reply(
        stream,
        status,
        json!({"code":status,"message":"upstream-private-detail", "data":{"code":code}}),
    );
}
fn connection(mut stream: TcpStream, state: Arc<State>, origin: &str) {
    // macOS can inherit O_NONBLOCK from the listening socket.
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut raw = Vec::new();
    let (method, raw_path, authorized, body) = loop {
        let mut part = [0; 16384];
        let Ok(n) = stream.read(&mut part) else {
            return;
        };
        if n == 0 {
            return;
        }
        raw.extend_from_slice(&part[..n]);
        assert!(raw.len() < 13 * 1024 * 1024);
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        let Ok(httparse::Status::Complete(offset)) = request.parse(&raw) else {
            continue;
        };
        let length = request
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("content-length"))
            .map(|h| {
                std::str::from_utf8(h.value)
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()
            })
            .unwrap_or(0);
        if raw.len() < offset + length {
            continue;
        }
        let body = if length == 0 {
            Value::Null
        } else {
            serde_json::from_slice(&raw[offset..offset + length]).unwrap()
        };
        break (
            request.method.unwrap().to_owned(),
            request.path.unwrap().to_owned(),
            request.headers.iter().any(|h| {
                h.name.eq_ignore_ascii_case("authorization")
                    && h.value == b"Bearer synthetic-access"
            }),
            body,
        );
    };
    state
        .requests
        .lock()
        .unwrap()
        .push((method.clone(), raw_path.clone()));
    let url = url::Url::parse(&format!("{origin}{raw_path}")).unwrap();
    let path = url.path();
    if path == "/api/v1/auth/config" {
        reply(
            &mut stream,
            200,
            json!({"supabase_url":origin,"supabase_anon_key":"sb_publishable_fixture"}),
        );
        return;
    }
    if path == "/auth/v1/token" {
        reply(
            &mut stream,
            200,
            json!({"access_token":"synthetic-access","refresh_token":"synthetic-refresh","expires_in":state.expires.load(Ordering::SeqCst),"user":{"id":"fixture-user","email":"fixture@example.test"}}),
        );
        return;
    }
    if path == "/auth/v1/logout" || path == "/api/v1/auth/initialize" {
        reply(&mut stream, 200, json!({}));
        return;
    }
    assert!(authorized);
    assert!(!raw_path.contains("synthetic"));
    if path.ends_with("/repository-context") {
        assert!(
            String::from_utf8_lossy(&raw)
                .to_ascii_lowercase()
                .contains("\r\nx-puppyone-repository-contract: 2\r\n")
        );
        assert_eq!(method, "POST");
        assert_eq!(
            body["target"],
            json!({"kind":"project_root","project_id":"project-a"})
        );
        let capabilities = if state.readonly.load(Ordering::SeqCst) {
            vec!["content.read"]
        } else {
            vec!["content.read", "content.write"]
        };
        let value = state.context.lock().unwrap().clone().unwrap_or_else(|| json!({"target":{"kind":"project_root","project_id":"project-a"},"project":{"id":"project-a","name":"Fixture","capabilities":capabilities},"scope_path":null}));
        reply(&mut stream, 200, json!({"code":0,"data":value}));
        return;
    }
    if path.ends_with("/workbench") {
        if method == "POST" && state.asleep.swap(false, Ordering::SeqCst) {
            let mut row = opening_row("running");
            if state.replace_on_wake.load(Ordering::SeqCst) {
                row["generation"] = json!("5c7d2b56-9f0e-4c41-8a51-2d7b8b0f9a10");
            }
            reply(&mut stream, 200, row);
            return;
        }
        if method == "GET" && state.asleep.load(Ordering::SeqCst) {
            reply(&mut stream, 200, json!({"workspace":opening_row("paused")}));
            return;
        }
        if method == "POST" {
            let value = state
                .opening_reply
                .lock()
                .unwrap()
                .clone()
                .expect("only explicit opening fixtures permit wake");
            reply(&mut stream, 200, value);
            return;
        }
        assert_eq!(method, "GET", "provider must never allocate/wake compute");
        let value = state.opening_status.lock().unwrap().pop_front().or_else(|| state.runtime.lock().unwrap().clone()).unwrap_or_else(|| json!({"id":"workspace-a","project_id":"project-a","generation":GENERATION,"state":"running","target_ref":"refs/heads/main"}));
        reply(&mut stream, 200, json!({"workspace":value}));
        return;
    }
    let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
    if method == "GET" && path.contains("/agents/runs/") {
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        );
        if path.contains("run-idle") {
            while !state.stop.load(Ordering::SeqCst) && stream.write_all(b": keepalive\n\n").is_ok()
            {
                thread::sleep(Duration::from_millis(10));
            }
            return;
        }
        let _ = stream.write_all(b"id: 4\nevent: delta\ndata: {\"n\":4}\n\n");
        let _ = stream.write_all(b"id: 5\nevent: delta\ndata: {\"n\":5}\n\n");
        let _ = stream.write_all(b": keepalive\n\n");
        // The connection stays open: the read ends itself.
        while !state.stop.load(Ordering::SeqCst) && stream.write_all(b": keepalive\n\n").is_ok() {
            thread::sleep(Duration::from_millis(10));
        }
        return;
    }
    assert_eq!(
        query.get("generation").map(String::as_str),
        Some(GENERATION)
    );
    if state.denied.load(Ordering::SeqCst) {
        failure(&mut stream, 403, "access_denied");
        return;
    }
    if let Some((status, code)) = *state.file_failure.lock().unwrap() {
        failure(&mut stream, status, code);
        return;
    }
    if state.asleep.load(Ordering::SeqCst) {
        failure(&mut stream, 409, "workbench_not_running");
        return;
    }
    if path.ends_with("/events") {
        if state
            .stream_401
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            failure(&mut stream, 401, "unauthorized");
            return;
        }
        if state.stream_wrong_type.load(Ordering::SeqCst) {
            reply(&mut stream, 200, json!({"not":"SSE"}));
            return;
        }
        let id = state.stream_count.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        state.streams.lock().unwrap().insert(id, tx);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\n\r\n");
        let _ = write!(
            stream,
            "event: change\ndata: {{\"generation\":\"{GENERATION}\",\"reset\":true}}\n\n"
        );
        if state
            .stream_disconnects
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_err()
        {
            while !state.stop.load(Ordering::SeqCst) {
                let value = rx
                    .recv_timeout(Duration::from_millis(10))
                    .unwrap_or_else(|_| ": keepalive\n\n".into());
                if stream.write_all(value.as_bytes()).is_err() {
                    break;
                }
            }
        }
        state.streams.lock().unwrap().remove(&id);
        return;
    }
    let name = query.get("path").cloned().unwrap_or_default();
    if method == "GET" && path.ends_with("/file") {
        let file = state.files.lock().unwrap().get(&name).cloned();
        state.read.block(&state.stop);
        let Some(Some(bytes)) = file else {
            failure(&mut stream, 404, "file_not_found");
            return;
        };
        let value = state.file_reply.lock().unwrap().clone().unwrap_or_else(|| json!({"name":Path::new(&name).file_name().unwrap().to_str().unwrap(),"kind":"file","size":bytes.len(),"content_base64":STANDARD.encode(&bytes),"revision":model::digest(&bytes)}));
        reply(&mut stream, 200, value);
        return;
    }
    if method == "GET" && path.ends_with("/files") {
        let values: Vec<_> = state.files.lock().unwrap().iter().filter(|(p,_)| Path::new(p).parent() == Some(Path::new(&name))).map(|(p,b)| json!({"name":Path::new(p).file_name().unwrap().to_str().unwrap(),"kind":if b.is_some(){"file"}else{"directory"},"size":b.as_ref().map_or(0,Vec::len)})).collect();
        reply(
            &mut stream,
            200,
            json!({"entries":values, "remove_if_revision":true, "remove_empty_dir":true, "incomplete":false}),
        );
        return;
    }
    if method == "PUT" && path.ends_with("/file") {
        let name = body["path"].as_str().unwrap();
        if state
            .write_only
            .lock()
            .unwrap()
            .as_deref()
            .is_none_or(|only| only == name)
        {
            state.write.block(&state.stop);
        }
        let bytes = STANDARD
            .decode(body["content_base64"].as_str().unwrap())
            .unwrap();
        let mut files = state.files.lock().unwrap();
        match (files.get(name), body["expected_revision"].as_str()) {
            (None, Some(_)) => {
                failure(&mut stream, 404, "file_not_found");
                return;
            }
            (Some(_), None) => {
                failure(&mut stream, 409, "file_conflict");
                return;
            }
            (Some(Some(old)), Some(version)) if model::digest(old) != version => {
                failure(&mut stream, 409, "file_conflict");
                return;
            }
            _ => {}
        }
        let value = json!({"size":bytes.len(),"revision":model::digest(&bytes)});
        files.insert(name.into(), Some(bytes));
        if !state.drop_write_reply.load(Ordering::SeqCst) {
            reply(&mut stream, 200, value);
        }
        return;
    }
    if method == "POST" && path.ends_with("/files") {
        let name = body["path"].as_str().unwrap();
        let mut files = state.files.lock().unwrap();
        match body["action"].as_str().unwrap() {
            "mkdir" => {
                if files.contains_key(name) {
                    failure(&mut stream, 409, "file_conflict");
                    return;
                }
                files.insert(name.into(), None);
            }
            "remove_if_revision" => {
                let Some(Some(data)) = files.get(name) else {
                    failure(&mut stream, 404, "file_not_found");
                    return;
                };
                let revision = model::digest(data);
                if body["expected_revision"] != revision {
                    failure(&mut stream, 409, "file_conflict");
                    return;
                }
                files.remove(name);
                reply(&mut stream, 200, json!({"removed_revision":revision}));
                return;
            }
            "remove_empty_dir" => {
                assert!(matches!(files.get(name), Some(None)));
                assert!(!files.keys().any(|p| Path::new(p).parent() == Some(Path::new(name))));
                files.remove(name);
                reply(&mut stream, 200, json!({"removed_empty_dir":true}));
                return;
            }
            "remove" => {
                if files.remove(name).is_none() {
                    failure(&mut stream, 404, "file_not_found");
                    return;
                }
                files.retain(|p, _| !Path::new(p).starts_with(name));
            }
            "move" => {
                let dest = body["destination"].as_str().unwrap();
                if files.contains_key(dest) {
                    failure(&mut stream, 409, "file_conflict");
                    return;
                }
                let Some(value) = files.remove(name) else {
                    failure(&mut stream, 404, "file_not_found");
                    return;
                };
                files.insert(dest.into(), value);
            }
            action => panic!("unexpected action {action}"),
        }
        reply(&mut stream, 200, json!({}));
        return;
    }
    panic!("unexpected protocol request {method} {path}");
}
fn wait(mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(8);
    while !ready() {
        assert!(Instant::now() < until, "fixture did not settle");
        thread::sleep(Duration::from_millis(5));
    }
}
fn p(name: &str) -> &Path {
    Path::new(name)
}
fn subscription(
    ws: &Workspace,
) -> (
    crate::application::workspace::Subscription,
    Arc<AtomicUsize>,
) {
    let count = Arc::new(AtomicUsize::new(0));
    let c = count.clone();
    (
        ws.watch_root(Arc::new(move || {
            c.fetch_add(1, Ordering::SeqCst);
        }))
        .unwrap(),
        count,
    )
}

#[test]
fn live_files_share_the_facade_without_a_local_root_or_git_fallback() {
    let f = Fixture::new();
    let ws = f.open();
    assert!(ws.local_root().is_none());
    assert_eq!(ws.text_limit(), 8 * 1024 * 1024);
    let doc = ws.read(p("live.md")).unwrap();
    assert_eq!(doc.text, "live before Git\n");
    let saved = ws.save(&doc, "native live change\n").unwrap();
    assert!(!saved.updated);
    assert_eq!(saved.document.text, "native live change\n");
    assert_eq!(
        f.state.files.lock().unwrap()["live.md"],
        Some(b"native live change\n".to_vec())
    );
    let preview = ws.resource(p("image.png")).unwrap();
    assert!(
        matches!(preview.data().unwrap(),PreviewData::Bytes { bytes, .. } if bytes.as_ref()==[137,80,78,71,0,255])
    );
    assert!(
        !ws.capabilities().copy && ws.capabilities().import && !ws.capabilities().local_actions
    );
    assert!(ws.absolute(p("live.md")).is_err());
    assert_eq!(f.state.count("POST", "/workbench"), 0);
    assert!(
        f.state
            .requests
            .lock()
            .unwrap()
            .iter()
            .all(|(_, p)| !p.contains("/git/") && !p.contains("/content"))
    );
}
#[test]
fn mutations_are_no_clobber_and_cas_returns_remote_bytes_without_replaying() {
    let f = Fixture::new();
    let ws = f.open();
    let old = ws.read(p("live.md")).unwrap();
    f.state
        .files
        .lock()
        .unwrap()
        .insert("live.md".into(), Some(b"agent edit\n".to_vec()));
    let rejected = ws.save(&old, "draft").unwrap();
    assert!(rejected.updated);
    assert_eq!(rejected.document.text, "agent edit\n");
    assert_eq!(f.state.count("PUT", "/file"), 1);
    assert_eq!(
        ws.create_entry(p(""), "live.md", false, "overwrite")
            .unwrap_err()
            .kind,
        ErrorKind::AlreadyExists
    );
    ws.create_entry(p(""), "folder", true, "").unwrap();
    ws.create_entry(p(""), "new.md", false, "new").unwrap();
    ws.rename_entry(p("new.md"), "renamed.md").unwrap();
    ws.move_entry(p("renamed.md"), p("folder")).unwrap();
    assert_eq!(ws.list(p("folder")).unwrap().len(), 1);
    ws.remove_entry(p("folder/renamed.md")).unwrap();
    assert_eq!(
        ws.read(p("folder/renamed.md")).unwrap_err().kind,
        ErrorKind::NotFound
    );
}
#[test]
fn exact_authorized_root_and_running_generation_are_required_before_handoff() {
    let f = Fixture::new();
    let before = f.state.requests.lock().unwrap().len();
    assert!(
        prepare_running(
            f.broker.clone(),
            f.binding.clone(),
            Target::Scope {
                project_id: "project-a".into(),
                scope_id: "scope".into()
            },
            &Cancellation::default()
        )
        .is_err()
    );
    assert_eq!(f.state.requests.lock().unwrap().len(), before);
    for context in [
        json!({"target":{"kind":"project_root","project_id":"other"},"project":{"id":"project-a","name":"x","capabilities":["content.read"]}}),
        json!({"target":{"kind":"project_root","project_id":"project-a"},"project":{"id":"other","name":"x","capabilities":["content.read"]}}),
        json!({"target":{"kind":"project_root","project_id":"project-a"},"project":{"id":"project-a","name":"x","capabilities":[]}}),
        json!({"target":{"kind":"project_root","project_id":"project-a"},"project":{"id":"project-a","name":"x","capabilities":["content.read"]},"scope_path":"private"}),
    ] {
        *f.state.context.lock().unwrap() = Some(context);
        assert!(f.prepare().is_err());
    }
    *f.state.context.lock().unwrap() = None;
    for state in ["pending", "retained", "cleanup_pending", "error"] {
        *f.state.runtime.lock().unwrap() = Some(
            json!({"id":"workspace-a","project_id":"project-a","generation":GENERATION,"state":state}),
        );
        assert!(f.prepare().is_err());
    }
    *f.state.runtime.lock().unwrap() = None;
    f.state.denied.store(true, Ordering::SeqCst);
    assert!(f.prepare().is_err());
    assert_eq!(f.state.count("POST", "/workbench"), 0);
}
#[test]
fn readonly_grants_and_invalid_paths_fail_before_mutation_dispatch() {
    let f = Fixture::new();
    f.state.readonly.store(true, Ordering::SeqCst);
    let ws = f.open();
    let doc = ws.read(p("live.md")).unwrap();
    assert_eq!(ws.save(&doc, "x").unwrap_err().kind, ErrorKind::Unsupported);
    assert!(ws.create_entry(p(""), "x", false, "").is_err());
    for path in [
        "/absolute",
        "../escape",
        "a/../b",
        ".git/config",
        "a\\b",
        "C:drive",
    ] {
        assert!(ws.read(p(path)).is_err(), "{path}");
    }
    assert_eq!(f.state.count("PUT", "/file"), 0);
}
#[test]
fn content_integrity_and_foreign_revisions_fail_closed() {
    let f = Fixture::new();
    let ws = f.open();
    let doc = ws.read(p("live.md")).unwrap();
    for field in ["name", "kind", "size", "revision", "content_base64"] {
        let bytes = b"x";
        let mut value = json!({"name":"live.md","kind":"file","size":1,"revision":model::digest(bytes),"content_base64":STANDARD.encode(bytes)});
        value[field] = json!("wrong");
        *f.state.file_reply.lock().unwrap() = Some(value);
        assert!(ws.read(p("live.md")).is_err(), "{field}");
    }
    *f.state.file_reply.lock().unwrap() = None;
    let mut revision = doc.revision_for_test().clone();
    revision.0 = revision
        .0
        .replace(GENERATION, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
    assert!(
        ws.provider_for_test()
            .write(&RelativePath::new(p("live.md")).unwrap(), &revision, "bad")
            .is_err()
    );
    assert!(
        ws.provider_for_test()
            .write(
                &RelativePath::new(p("other.md")).unwrap(),
                doc.revision_for_test(),
                "bad"
            )
            .is_err()
    );
    assert_eq!(f.state.count("PUT", "/file"), 0);
}
#[test]
fn cloud_text_limit_and_original_bom_crlf_are_preserved() {
    let f = Fixture::new();
    f.state.files.lock().unwrap().insert(
        "live.md".into(),
        Some(b"\xef\xbb\xbfone\r\ntwo\r\n".to_vec()),
    );
    let ws = f.open();
    let doc = ws.read(p("live.md")).unwrap();
    assert_eq!(doc.text, "one\ntwo\n");
    ws.save(&doc, "new\n").unwrap();
    assert_eq!(
        f.state.files.lock().unwrap()["live.md"],
        Some(b"\xef\xbb\xbfnew\r\n".to_vec())
    );
    let large = "x".repeat(8 * 1024 * 1024);
    ws.create_entry(p(""), "large.txt", false, &large).unwrap();
    let doc = ws.read(p("large.txt")).unwrap();
    assert_eq!(doc.text.len(), large.len());
    let count = f.state.count("PUT", "/file");
    assert!(ws.save(&doc, &"x".repeat(8 * 1024 * 1024 + 1)).is_err());
    assert_eq!(f.state.count("PUT", "/file"), count);
}
#[test]
fn uncertain_write_is_never_replayed_or_reported_as_not_written() {
    let f = Fixture::new();
    let ws = f.open();
    let doc = ws.read(p("live.md")).unwrap();
    f.state.drop_write_reply.store(true, Ordering::SeqCst);
    assert_eq!(
        ws.save(&doc, "possibly committed").unwrap_err().kind,
        ErrorKind::OutcomeUnknown
    );
    assert_eq!(f.state.count("PUT", "/file"), 1);
    assert_eq!(
        f.state.files.lock().unwrap()["live.md"],
        Some(b"possibly committed".to_vec())
    );
}
#[test]
fn lease_revocation_interrupts_reads_and_rejects_late_mutation_receipts() {
    for mutation in [false, true] {
        let f = Fixture::new();
        let ws = f.open();
        let doc = ws.read(p("live.md")).unwrap();
        let gate = if mutation {
            &f.state.write
        } else {
            &f.state.read
        };
        let initial = gate.arrived.load(Ordering::SeqCst);
        gate.held.store(true, Ordering::SeqCst);
        let worker = ws.clone();
        let task = thread::spawn(move || {
            if mutation {
                worker.save(&doc, "late").map(|_| ())
            } else {
                worker.read(p("live.md")).map(|_| ())
            }
        });
        wait(|| gate.arrived.load(Ordering::SeqCst) > initial);
        ws.revoke();
        wait(|| task.is_finished());
        let error = task.join().unwrap().unwrap_err();
        assert_eq!(
            error.kind,
            if mutation {
                ErrorKind::OutcomeUnknown
            } else {
                ErrorKind::StaleLease
            }
        );
        gate.release();
        assert!(ws.read(p("live.md")).is_err());
        assert_eq!(f.state.count("PUT", "/file"), usize::from(mutation));
    }
}
#[test]
fn preview_authority_is_not_a_snapshot_boolean_and_handles_are_independent() {
    let f = Fixture::new();
    let first = f.open();
    let second = f.open();
    let a = first.read(p("live.md")).unwrap();
    let b = second.read(p("live.md")).unwrap();
    assert_eq!(a.identity, b.identity);
    let preview = first.resource(p("image.png")).unwrap();
    first.revoke();
    assert!(preview.data().is_err());
    assert!(second.read(p("live.md")).is_ok());
    let preview = second.resource(p("image.png")).unwrap();
    f.broker.sign_out();
    wait(|| f.broker.subscribe().borrow().account.is_none());
    assert!(preview.data().is_err());
    assert!(second.read(p("live.md")).is_err());
}
#[test]
fn permission_loss_revokes_previously_acquired_preview_access() {
    for code in ["access_denied", "file_conflict", "file_not_found"] {
        let f = Fixture::new();
        let ws = f.open();
        let preview = ws.resource(p("image.png")).unwrap();
        *f.state.file_failure.lock().unwrap() = Some((403, code));
        assert!(ws.read(p("live.md")).is_err());
        assert!(preview.data().is_err());
    }
}
#[test]
fn concurrent_reads_coalesce_and_a_change_mid_read_reads_again() {
    let f = Fixture::new();
    let (ws, shared) = f.scoped();
    f.state.read.held.store(true, Ordering::SeqCst);
    let barrier = Arc::new(std::sync::Barrier::new(9));
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let ws = ws.clone();
        let barrier = barrier.clone();
        tasks.push(thread::spawn(move || {
            barrier.wait();
            ws.read(p("live.md"))
        }));
    }
    barrier.wait();
    wait(|| f.state.read.arrived.load(Ordering::SeqCst) == 1);
    thread::sleep(Duration::from_millis(75));
    assert_eq!(f.state.count("GET", "/file"), 1);
    f.state.read.release();
    for task in tasks {
        assert!(task.join().unwrap().is_ok());
    }
    let (watch, count) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    let _ = watch.next();
    f.state.read.held.store(true, Ordering::SeqCst);
    let worker = ws.clone();
    let task = thread::spawn(move || worker.read(p("live.md")));
    wait(|| f.state.read.arrived.load(Ordering::SeqCst) >= 2);
    let before = count.load(Ordering::SeqCst);
    let reads = f.state.count("GET", "/file");
    f.state.reset();
    wait(|| count.load(Ordering::SeqCst) > before);
    f.state.read.release();
    // The change superseded the held read: it is read again, never handed
    // back stale or reported to the reader.
    assert!(task.join().unwrap().is_ok());
    assert_eq!(f.state.count("GET", "/file"), reads + 1);
    assert!(ws.read(p("live.md")).is_ok());
}
#[test]
fn document_and_tree_subscriptions_share_one_stream_and_last_drop_stops_it() {
    let f = Fixture::new();
    let (ws, shared) = f.scoped();
    let doc = ws.read(p("live.md")).unwrap();
    let (root, count) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    let document = ws.watch(&doc, Arc::new(|| {})).unwrap();
    assert_eq!(f.state.stream_count.load(Ordering::SeqCst), 1);
    let _ = root.next();
    let _ = document.next();
    let epoch = shared.epoch.load(Ordering::SeqCst);
    let before = count.load(Ordering::SeqCst);
    for _ in 0..20 {
        f.state.reset();
    }
    wait(|| shared.epoch.load(Ordering::SeqCst) >= epoch + 20);
    assert_eq!(
        count.load(Ordering::SeqCst),
        before + 1,
        "one wake per unconsumed slot, not per frame"
    );
    assert!(matches!(root.next(), Some(WatchEvent::Invalidated)));
    assert!(root.next().is_none());
    assert!(matches!(document.next(), Some(WatchEvent::Invalidated)));
    drop(root);
    assert_eq!(f.state.streams.lock().unwrap().len(), 1);
    drop(document);
    wait(|| f.state.streams.lock().unwrap().is_empty());
    let (_next, _) = subscription(&ws);
    // Cache invalidation also advances the epoch when subscribers leave. It
    // cannot prove that a replacement HTTP stream has actually connected.
    wait(|| f.state.stream_count.load(Ordering::SeqCst) == 2);
    assert_eq!(f.state.stream_count.load(Ordering::SeqCst), 2);
    assert_eq!(f.state.streams.lock().unwrap().len(), 1);
}
/// `cloudWorkspaceEvents.test.mjs`: "drops late events after an account
/// change" — the change is never delivered and the stream is let go.
#[test]
fn a_late_event_after_an_account_change_is_dropped_and_ends_the_stream() {
    let f = Fixture::new();
    let (ws, shared) = f.scoped();
    let (watch, count) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    while watch.next().is_some() {}
    f.broker.sign_out();
    wait(|| f.broker.subscribe().borrow().account.is_none());
    let before = count.load(Ordering::SeqCst);
    f.state.event(&format!(
        "event: change\ndata: {{\"generation\":\"{GENERATION}\",\"paths\":[\"live.md\"]}}\n\n"
    ));
    wait(|| f.state.streams.lock().unwrap().is_empty());
    // A retired lease answers every read with its failure, never the change.
    assert!(matches!(watch.next(), Some(WatchEvent::Failed(e)) if e.kind == ErrorKind::StaleLease));
    assert_eq!(
        count.load(Ordering::SeqCst),
        before,
        "the late change wakes no one"
    );
    let n = f.state.stream_count.load(Ordering::SeqCst);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        f.state.stream_count.load(Ordering::SeqCst),
        n,
        "no reconnect"
    );
}
/// `cloudWorkspaceEvents.test.mjs`: "never retries revoked authority and
/// distinguishes server transport interruption" — a refused stream is asked
/// for once and its watcher hears the failure; a retryable `unavailable`
/// is an interruption the same GET recovers from, without waking compute.
#[test]
fn revoked_event_streams_are_asked_once_and_interruptions_reconnect() {
    let f = Fixture::new();
    let ws = f.open();
    *f.state.file_failure.lock().unwrap() = Some((403, "access_denied"));
    let (watch, _) = subscription(&ws);
    wait(|| matches!(watch.next(), Some(WatchEvent::Failed(_))));
    // Longer than the first reconnect delay (250 ms).
    thread::sleep(Duration::from_millis(400));
    assert_eq!(f.state.count("GET", "/events"), 1);

    let f = Fixture::new();
    let (ws, shared) = f.scoped();
    let (watch, _) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    while watch.next().is_some() {}
    f.state
        .event("event: unavailable\ndata: {\"retryable\":true}\n\n");
    wait(|| f.state.stream_count.load(Ordering::SeqCst) >= 2);
    let mut heard = vec![];
    wait(|| {
        heard.extend(watch.next());
        !heard.is_empty()
    });
    assert!(
        heard.iter().all(|e| matches!(e, WatchEvent::Invalidated)),
        "{heard:?}"
    );
    assert!(ws.read(p("live.md")).is_ok());
    assert_eq!(f.state.count("GET", "/events"), 2);
    assert_eq!(f.state.count("POST", "/workbench"), 0);
}
/// `cloudWorkspaceEvents.test.mjs`: "delivers path hints to the subscribing
/// window" — the paths a change names reach the subscription, once each.
#[test]
fn a_scoped_change_reaches_the_subscriber_with_its_paths() {
    let f = Fixture::new();
    let (ws, shared) = f.scoped();
    // Opening the stream and its first reset both invalidate the root.
    // The epoch advances before delivery, so draining the original slot
    // can race that reset and coalesce it with the change under test.
    let (_stream, _) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    // Register after the reset has selected its recipients. Only the new
    // subscription's initial revalidation should be pending here.
    let (watch, count) = subscription(&ws);
    assert_eq!(f.state.stream_count.load(Ordering::SeqCst), 1);
    assert!(matches!(watch.next(), Some(WatchEvent::Invalidated)));
    assert!(watch.next().is_none());
    let before = count.load(Ordering::SeqCst);
    changed_paths(&f, &["docs/a.md", "docs/a.md"]);
    wait(|| count.load(Ordering::SeqCst) > before);
    let Some(WatchEvent::Changed(paths)) = watch.next() else {
        panic!("expected the named paths");
    };
    assert_eq!(paths, [RelativePath::new(p("docs/a.md")).unwrap()]);
}
#[test]
fn reconnect_revalidates_without_wake_and_wrong_generation_retires_the_lease() {
    let f = Fixture::new();
    f.state.stream_disconnects.store(1, Ordering::SeqCst);
    let (ws, shared) = f.scoped();
    let preview = ws.resource(p("image.png")).unwrap();
    let (watch, _) = subscription(&ws);
    // A drop the stream recovers from is a revalidation, never a failure
    // (`reconnecting`), however often the watcher looks in meanwhile.
    let mut heard = vec![];
    wait(|| {
        heard.extend(watch.next());
        f.state.stream_count.load(Ordering::SeqCst) >= 2 && shared.epoch.load(Ordering::SeqCst) >= 5
    });
    heard.extend(watch.next());
    assert!(!heard.is_empty());
    assert!(
        heard.iter().all(|e| matches!(e, WatchEvent::Invalidated)),
        "{heard:?}"
    );
    assert!(ws.read(p("live.md")).is_ok());
    assert_eq!(f.state.count("POST", "/workbench"), 0);
    f.state
        .event("event: change\ndata: {\"generation\":\"replacement\",\"reset\":true}\n\n");
    wait(|| preview.data().is_err());
    assert!(matches!(watch.next(), Some(WatchEvent::Failed(_))));
    let n = f.state.stream_count.load(Ordering::SeqCst);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(f.state.stream_count.load(Ordering::SeqCst), n);
}
#[test]
fn subscription_revalidates_a_change_between_read_and_registration() {
    let f = Fixture::new();
    let (ws, shared) = f.scoped();
    let doc = ws.read(p("live.md")).unwrap();
    let (_root, _) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    f.state.files.lock().unwrap().insert(
        "live.md".into(),
        Some(b"changed before subscription".to_vec()),
    );
    f.state.reset();
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 3);
    let document = ws.watch(&doc, Arc::new(|| {})).unwrap();
    assert!(matches!(document.next(), Some(WatchEvent::Invalidated)));
    assert_eq!(
        ws.observe(&doc).unwrap().text,
        "changed before subscription"
    );
    assert_eq!(f.state.stream_count.load(Ordering::SeqCst), 1);
}
/// `cloudWorkspaceHandoff`: a prepared opening is a one-use receipt. It is
/// consumed once and the next opening asks the API again; a receipt whose
/// generation moved, or whose sign-in ended, is refused before its root is
/// shown.
#[test]
fn a_prepared_opening_is_one_use_and_ends_with_its_generation_or_sign_in() {
    let f = Fixture::new();
    let first = f.prepare().unwrap();
    let asked = f.state.count("GET", "/workbench");
    first.into_parts().unwrap();
    f.prepare().unwrap().into_parts().unwrap();
    assert_eq!(f.state.count("GET", "/workbench"), asked + 1);
    let moved = f.prepare().unwrap();
    moved.shared.invalidate();
    assert!(moved.into_parts().is_err());
    let signed_out = f.prepare().unwrap();
    f.broker.sign_out();
    wait(|| f.broker.subscribe().borrow().account.is_none());
    assert!(signed_out.into_parts().is_err());
}
#[test]
fn readiness_receipts_expire_and_cancellation_prevents_any_api_dispatch() {
    let f = Fixture::new();
    let mut prepared = f.prepare().unwrap();
    prepared.expires = Instant::now();
    assert!(prepared.into_parts().is_err());
    let cancel = Cancellation::default();
    cancel.cancel();
    let count = f.state.requests.lock().unwrap().len();
    assert!(
        prepare_running(
            f.broker.clone(),
            f.binding.clone(),
            Target::ProjectRoot {
                project_id: "project-a".into()
            },
            &cancel
        )
        .is_err()
    );
    assert_eq!(f.state.requests.lock().unwrap().len(), count);
}
#[test]
fn service_generation_errors_are_not_misclassified_as_file_conflicts() {
    let f = Fixture::new();
    let ws = f.open();
    let preview = ws.resource(p("image.png")).unwrap();
    let doc = ws.read(p("live.md")).unwrap();
    *f.state.file_failure.lock().unwrap() = Some((409, "workbench_generation_changed"));
    assert_eq!(
        ws.save(&doc, "draft").unwrap_err().kind,
        ErrorKind::OutcomeUnknown
    );
    assert!(preview.data().is_err());
    assert_eq!(f.state.count("PUT", "/file"), 1);
    assert_eq!(
        f.state.count("GET", "/file"),
        2,
        "generation failure must not fetch a conflict baseline from another runtime"
    );
}
#[test]
fn streaming_auth_refresh_and_planned_renewal_do_not_exhaust_reconnect_budget() {
    let f = Fixture::with_expiry(3);
    let (ws, shared) = f.scoped();
    f.state.stream_401.store(1, Ordering::SeqCst);
    let (watch, _) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    let _ = watch.next();
    wait(|| {
        f.state.stream_count.load(Ordering::SeqCst) >= 2 && shared.epoch.load(Ordering::SeqCst) >= 4
    });
    assert!(matches!(watch.next(), Some(WatchEvent::Invalidated)));
    assert!(ws.read(p("live.md")).is_ok());
    assert!(f.state.count("POST", "/auth/v1/token") >= 2);
}
#[test]
fn non_sse_responses_fail_closed() {
    let f = Fixture::new();
    f.state.stream_wrong_type.store(true, Ordering::SeqCst);
    f.state.stream_disconnects.store(100, Ordering::SeqCst);
    let ws = f.open();
    let preview = ws.resource(p("image.png")).unwrap();
    let (watch, _) = subscription(&ws);
    wait(|| preview.data().is_err());
    assert!(matches!(watch.next(), Some(WatchEvent::Failed(_))));
    assert_eq!(f.state.count("GET", "/events"), 1);
    assert_eq!(f.state.count("POST", "/workbench"), 0);
}
/// A lost connection is a passing fault however often it happens: the stream
/// keeps reconnecting while anyone watches, the files stay readable, and
/// watching never wakes the Workspace.
#[test]
fn transport_losses_keep_reconnecting_and_never_end_the_workspace() {
    let f = Fixture::new();
    f.state.stream_disconnects.store(100, Ordering::SeqCst);
    let ws = f.open();
    let preview = ws.resource(p("image.png")).unwrap();
    let (watch, _) = subscription(&ws);
    wait(|| f.state.count("GET", "/events") >= 5);
    assert!(!matches!(watch.next(), Some(WatchEvent::Failed(_))));
    assert!(preview.data().is_ok());
    assert!(ws.read(p("live.md")).is_ok());
    assert_eq!(f.state.count("POST", "/workbench"), 0);
}
/// A Workspace that went to sleep while open (`idle_pause_seconds`) is woken
/// by the next request, which is then sent again: nothing fails and nothing
/// is said.
#[test]
fn a_sleeping_workspace_is_woken_by_the_next_request_which_is_sent_again() {
    let f = Fixture::new();
    let ws = f.open();
    let posts = f.state.count("POST", "/workbench");
    f.state.asleep.store(true, Ordering::SeqCst);
    let doc = ws.read(p("live.md")).unwrap();
    assert_eq!(doc.text, "live before Git\n");
    assert_eq!(f.state.count("POST", "/workbench"), posts + 1);
    assert!(!f.state.asleep.load(Ordering::SeqCst));
    assert!(ws.list(p("")).is_ok());
    assert_eq!(f.state.count("POST", "/workbench"), posts + 1);
    let woken = crate::platform::diagnostics::recorded("[cloud-recovery] workspace woken");
    assert!(
        woken.iter().any(|l| l["fields"]["outcome"] == "Running"),
        "{woken:?}"
    );
}
/// Woken under another generation, it is another Workspace: the lease ends
/// and the Project reopens; nothing is sent to the new one in its name.
#[test]
fn a_workspace_woken_under_another_generation_ends_the_lease() {
    let f = Fixture::new();
    let ws = f.open();
    let reads = f.state.count("GET", "/file");
    f.state.asleep.store(true, Ordering::SeqCst);
    f.state.replace_on_wake.store(true, Ordering::SeqCst);
    let error = ws.read(p("live.md")).unwrap_err();
    assert_eq!(error.kind, ErrorKind::StaleLease);
    assert!(ws.lost());
    assert_eq!(f.state.count("GET", "/file"), reads + 1);
}
/// Watching never wakes a sleeping Workspace: the stream waits for it.
#[test]
fn a_sleeping_workspace_is_waited_for_by_its_change_stream() {
    let f = Fixture::new();
    let ws = f.open();
    let posts = f.state.count("POST", "/workbench");
    f.state.asleep.store(true, Ordering::SeqCst);
    let (watch, _) = subscription(&ws);
    wait(|| f.state.count("GET", "/events") >= 1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(f.state.count("GET", "/events"), 1);
    assert_eq!(f.state.count("POST", "/workbench"), posts);
    assert!(!matches!(watch.next(), Some(WatchEvent::Failed(_))));
    assert!(!ws.lost());
}
#[test]
fn directory_contract_rejects_duplicates_escape_names_and_unbounded_results() {
    let root = RelativePath::new(p("")).unwrap();
    for value in [
        json!({"entries":[{"name":"../escape","kind":"file","size":0}]}),
        json!({"entries":[{"name":".git","kind":"directory","size":0}]}),
        json!({"entries":[{"name":"x","kind":"file","size":0},{"name":"x","kind":"file","size":0}]}),
        json!({"entries":vec![json!({"name":"x","kind":"file","size":0});10001]}),
    ] {
        assert!(model::entries(value, &root).is_err());
    }
}
#[test]
fn parser_handles_fragmented_utf8_crlf_and_bounded_change_frames() {
    let message = format!(
        "event: change\r\ndata: {{\"generation\":\"{GENERATION}\",\"reset\":true,\"paths\":[\"你好.md\"]}}\r\n\r\n"
    );
    let mut parser = events::Parser::default();
    let mut count = 0;
    for byte in message.bytes() {
        parser
            .feed(&[byte], GENERATION, &mut |_| count += 1)
            .unwrap();
    }
    assert_eq!(count, 1);
    for message in [
        "event: change\ndata: {}\n\n",
        "event: change\ndata: invalid\n\n",
        "event: unavailable\ndata: {}\n\n",
    ] {
        assert!(
            events::Parser::default()
                .feed(message.as_bytes(), GENERATION, &mut |_| panic!(
                    "invalid reset"
                ))
                .is_err()
        );
    }
    assert!(
        events::Parser::default()
            .feed(&vec![b'x'; 32769], GENERATION, &mut |_| {})
            .is_err()
    );
    assert_eq!(
        events::Parser::default().feed(
            b"event: unavailable\ndata: {\"retryable\":true}\n\n",
            GENERATION,
            &mut |_| {}
        ),
        Err(auth::Error::Unavailable)
    );
}
#[test]
fn database_previews_refuse_active_sidecars_and_keep_one_snapshot() {
    let f = Fixture::new();
    let sqlite = b"SQLite format 3\0rest".to_vec();
    f.state
        .files
        .lock()
        .unwrap()
        .insert("data.sqlite".into(), Some(sqlite.clone()));
    let (ws, shared) = f.scoped();
    let (_watch, _) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    ws.list(p("")).unwrap(); // A live cached listing predates the WAL.
    let preview = ws.resource(p("data.sqlite")).unwrap();
    match preview.data().unwrap() {
        PreviewData::Bytes { bytes, .. } => assert_eq!(&bytes[..], &sqlite[..]),
        other => panic!("{other:?}"),
    }
    // A write-ahead log means recovery even before its SSE hint arrives.
    f.state
        .files
        .lock()
        .unwrap()
        .insert("data.sqlite-wal".into(), Some(vec![1, 2, 3]));
    let refused = ws.resource(p("data.sqlite")).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Unsupported);
    // Other files are not checked for sidecars.
    assert!(ws.resource(p("image.png")).is_ok());
}
#[test]
fn creating_an_unrelated_folder_and_file_finishes_while_a_slow_save_is_in_flight() {
    let f = Fixture::new();
    let ws = Arc::new(f.open());
    let old = ws.read(p("live.md")).unwrap();
    *f.state.write_only.lock().unwrap() = Some("live.md".into());
    f.state.write.held.store(true, Ordering::SeqCst);
    let saving = {
        let ws = ws.clone();
        thread::spawn(move || ws.save(&old, "first\n").map(|_| ()))
    };
    wait(|| f.state.write.arrived.load(Ordering::SeqCst) == 1);
    let (created, creation) = std::sync::mpsc::channel();
    let creating = {
        let ws = ws.clone();
        thread::spawn(move || {
            let result = ws
                .create_entry(p(""), "folder", true, "")
                .and_then(|_| ws.create_entry(p(""), "fresh.md", false, "created while saving"))
                .map(|_| ());
            let _ = created.send(result);
        })
    };
    // TS live-workspace-editing: unrelated creation must not wait for typing.
    let creation = creation.recv_timeout(Duration::from_secs(2));
    let unchanged = f.state.files.lock().unwrap()["live.md"].clone();
    f.state.write.release();
    creating.join().unwrap();
    saving.join().unwrap().unwrap();
    creation
        .expect("unrelated creation waited for the slow save")
        .unwrap();
    assert_eq!(unchanged.as_deref(), Some(b"live before Git\n".as_slice()));
    assert_eq!(f.state.count("POST", "/files"), 1);
    assert_eq!(
        f.state.files.lock().unwrap()["fresh.md"].as_deref(),
        Some(b"created while saving".as_slice())
    );
    assert_eq!(ws.read(p("live.md")).unwrap().text, "first\n");
}

fn cached_folders(f: &Fixture, ws: &Workspace) {
    for folder in ["", "docs", "docs/deep", "other"] {
        ws.list(p(folder)).unwrap();
    }
    f.state.requests.lock().unwrap().clear();
}
fn changed_paths(f: &Fixture, paths: &[&str]) {
    f.state.event(&format!(
        "event: change\ndata: {}\n\n",
        json!({"generation":GENERATION,"paths":paths})
    ));
}
fn list_requests(f: &Fixture) -> Vec<String> {
    f.state
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(method, path)| {
            let url = url::Url::parse(&format!("http://fixture{path}")).unwrap();
            (method == "GET" && url.path().ends_with("/files")).then(|| {
                url.query_pairs()
                    .find(|(k, _)| k == "path")
                    .unwrap()
                    .1
                    .into_owned()
            })
        })
        .collect()
}
fn seed_folders(f: &Fixture) {
    f.state.files.lock().unwrap().extend([
        ("docs".into(), None),
        ("docs/deep".into(), None),
        ("other".into(), None),
        ("docs/guide.md".into(), Some(b"guide".to_vec())),
    ]);
}
#[test]
fn saving_keeps_live_listings_and_creating_invalidates_only_its_parent() {
    let f = Fixture::new();
    seed_folders(&f);
    let (ws, shared) = f.scoped();
    let (_watch, _) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    cached_folders(&f, &ws);
    let before = ws.read(p("live.md")).unwrap();
    ws.save(&before, "saved").unwrap();
    for folder in ["", "docs", "docs/deep", "other"] {
        ws.list(p(folder)).unwrap();
    }
    assert!(
        list_requests(&f).is_empty(),
        "saving must not re-list directories"
    );
    ws.create_entry(p("docs"), "new.md", false, "fresh")
        .unwrap();
    for folder in ["", "docs", "docs/deep", "other"] {
        ws.list(p(folder)).unwrap();
    }
    assert_eq!(list_requests(&f), ["docs"]);
}
#[test]
fn scoped_events_drop_the_named_subtree_and_unknown_events_drop_every_listing() {
    let f = Fixture::new();
    seed_folders(&f);
    let (ws, shared) = f.scoped();
    let (_watch, count) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    _watch.next();
    for (paths, expected) in [
        (vec!["docs/guide.md"], vec!["docs"]),
        (vec!["docs"], vec!["", "docs", "docs/deep"]),
    ] {
        cached_folders(&f, &ws);
        let before = count.load(Ordering::SeqCst);
        changed_paths(&f, &paths);
        wait(|| count.load(Ordering::SeqCst) > before);
        for folder in ["", "docs", "docs/deep", "other"] {
            ws.list(p(folder)).unwrap();
        }
        assert_eq!(list_requests(&f), expected);
        // Consume the coalesced wake so the next change can notify again.
        _watch.next();
    }
    cached_folders(&f, &ws);
    let before = shared.epoch.load(Ordering::SeqCst);
    f.state.reset();
    wait(|| shared.epoch.load(Ordering::SeqCst) > before);
    for folder in ["", "docs", "docs/deep", "other"] {
        ws.list(p(folder)).unwrap();
    }
    assert_eq!(list_requests(&f), ["", "docs", "docs/deep", "other"]);
}
/// `cloudWorkspaceChanges`: the change event that echoes one's own save is
/// the same bytes: one read and one parent listing, no conflict, and the
/// next save follows on from it.
#[test]
fn the_echo_of_an_own_save_reads_once_as_the_same_bytes() {
    let f = Fixture::new();
    seed_folders(&f);
    let (ws, shared) = f.scoped();
    let (watch, count) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    watch.next();
    cached_folders(&f, &ws);
    let before = ws.read(p("live.md")).unwrap();
    let saved = ws.save(&before, "mine").unwrap();
    assert!(!saved.updated);
    f.state.requests.lock().unwrap().clear();
    let notified = count.load(Ordering::SeqCst);
    changed_paths(&f, &["live.md"]);
    wait(|| count.load(Ordering::SeqCst) > notified);
    let echo = ws.read(p("live.md")).unwrap();
    ws.list(p("")).unwrap();
    assert_eq!(echo.text, "mine");
    assert_eq!(f.state.count("GET", "/file"), 1);
    assert_eq!(list_requests(&f), [""]);
    let next = ws.save(&echo, "mine again").unwrap();
    assert!(!next.updated, "the echo is not a conflict");
}
#[test]
fn a_move_invalidates_both_parents_and_a_delete_invalidates_the_subtree() {
    let f = Fixture::new();
    seed_folders(&f);
    let (ws, shared) = f.scoped();
    let (_watch, _) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    cached_folders(&f, &ws);
    ws.move_entry(p("docs/guide.md"), p("other")).unwrap();
    for folder in ["", "docs", "docs/deep", "other"] {
        ws.list(p(folder)).unwrap();
    }
    assert_eq!(list_requests(&f), ["docs", "other"]);
    f.state.requests.lock().unwrap().clear();
    ws.remove_entry(p("docs")).unwrap();
    for folder in ["", "docs", "docs/deep", "other"] {
        ws.list(p(folder)).unwrap();
    }
    assert_eq!(list_requests(&f), ["", "docs", "docs/deep"]);
}
#[test]
fn failed_requests_and_stopped_watches_cannot_leave_authoritative_listings() {
    let f = Fixture::new();
    seed_folders(&f);
    let (ws, shared) = f.scoped();
    let (watch, _) = subscription(&ws);
    wait(|| shared.epoch.load(Ordering::SeqCst) >= 2);
    cached_folders(&f, &ws);
    assert!(ws.read(p("missing.md")).is_err());
    for folder in ["", "docs", "docs/deep", "other"] {
        ws.list(p(folder)).unwrap();
    }
    assert_eq!(list_requests(&f), ["", "docs", "docs/deep", "other"]);
    drop(watch);
    f.state.requests.lock().unwrap().clear();
    ws.list(p("")).unwrap();
    ws.list(p("")).unwrap();
    assert_eq!(list_requests(&f), ["", ""]);
}
#[test]
fn a_cloud_workspace_bounds_text_at_8_mib() {
    let f = Fixture::new();
    f.state
        .files
        .lock()
        .unwrap()
        .insert("big.md".into(), Some(vec![b'a'; 9 * 1024 * 1024]));
    let ws = f.open();
    // Viewers admit the smaller of their own budget and this bound
    // (`documents::read_budget`): Markdown 8 MiB in Cloud, HTML its 4 MiB.
    assert_eq!(ws.text_limit(), 8 * 1024 * 1024);
    assert!(ws.read(p("big.md")).is_err());
    assert_eq!(ws.read(p("live.md")).unwrap().text, "live before Git\n");
}
/// Matrix row 5: a document read under one lease saves under the next one
/// for the same account, Project and workbench.
#[test]
fn a_reopened_lease_rebinds_a_document_baseline_and_saves() {
    let f = Fixture::new();
    let (first, shared) = f.scoped();
    let document = first.read(p("live.md")).unwrap();
    shared.retire();
    assert!(first.save(&document, "stale lease\n").is_err());
    let second = f.open();
    // The old grant's handle is refused outright; `adopt` rereads it.
    assert_eq!(
        second.save(&document, "unadopted\n").unwrap_err().kind,
        ErrorKind::ForeignResource
    );
    let adopted = second.adopt(&document).unwrap();
    let saved = second.save(&adopted, "after reopening\n").unwrap();
    assert!(!saved.updated);
    assert_eq!(
        f.state.files.lock().unwrap()["live.md"],
        Some(b"after reopening\n".to_vec())
    );
}

/// A Scope's place in its Project is a relative path of plain segments.
#[test]
fn a_scope_path_is_a_plain_relative_path() {
    for good in ["docs", "docs/guides", "a b/ç"] {
        assert!(super::scope_path(good), "{good}");
    }
    for bad in ["", "/docs", "docs/", "../x", "a/./b", "a\\b", "a\u{0}b"] {
        assert!(!super::scope_path(bad), "{bad:?}");
    }
}

#[test]
fn dropped_files_import_through_the_create_only_write_and_keep_both_names() {
    let f = Fixture::new();
    let ws = f.open();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("note.md"), "from outside\n").unwrap();
    let source = outside.path().join("note.md");
    let first = ws.import_external(&source, p("")).unwrap();
    assert_eq!(first, p("note.md").to_path_buf());
    assert_eq!(
        f.state.files.lock().unwrap()["note.md"],
        Some(b"from outside\n".to_vec())
    );
    // The same name again keeps both; nothing is overwritten.
    let second = ws.import_external(&source, p("")).unwrap();
    assert_ne!(second, first);
    assert_eq!(f.state.count("PUT", "/file"), 3);
    assert!(f.state.files.lock().unwrap().contains_key("note.md"));
    assert!(
        f.state
            .files
            .lock()
            .unwrap()
            .contains_key(second.to_str().unwrap())
    );
}

#[test]
fn an_import_over_the_cloud_limit_or_unreadable_is_skipped_and_the_rest_come_in() {
    let f = Fixture::new();
    let ws = f.open();
    let outside = tempfile::tempdir().unwrap();
    let big = outside.path().join("big.bin");
    let file = std::fs::File::create(&big).unwrap();
    file.set_len(1_000_000_001).unwrap();
    let ok = outside.path().join("ok.md");
    std::fs::write(&ok, "ok").unwrap();
    let missing = outside.path().join("missing.md");
    let puts = f.state.count("PUT", "/file");
    assert!(ws.import_external(&big, p("")).is_err());
    assert!(ws.import_external(&missing, p("")).is_err());
    assert_eq!(f.state.count("PUT", "/file"), puts);
    ws.import_external(&ok, p("")).unwrap();
    assert_eq!(f.state.count("PUT", "/file"), puts + 1);
    assert!(!f.state.files.lock().unwrap().contains_key("big.bin"));
    // Exactly the inline editor limit is accepted in one request.
    let edge = outside.path().join("edge.bin");
    std::fs::write(&edge, vec![b'x'; 8 * 1024 * 1024]).unwrap();
    ws.import_external(&edge, p("")).unwrap();
}

#[test]
fn a_dropped_folder_copies_what_it_can_and_reports_the_failure() {
    let f = Fixture::new();
    let ws = f.open();
    let outside = tempfile::tempdir().unwrap();
    let dir = outside.path().join("docs");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "a").unwrap();
    let big = std::fs::File::create(dir.join("big.bin")).unwrap();
    big.set_len(1_000_000_001).unwrap();
    assert!(ws.import_external(&dir, p("")).is_err());
    let files = f.state.files.lock().unwrap();
    assert!(files.contains_key("docs"));
    assert_eq!(files["docs/a.md"], Some(b"a".to_vec()));
    assert!(!files.contains_key("docs/big.bin"));
}

#[test]
fn a_readonly_cloud_grant_refuses_imports() {
    let f = Fixture::new();
    f.state.readonly.store(true, Ordering::SeqCst);
    let ws = f.open();
    assert!(!ws.capabilities().import);
}

#[test]
fn transfer_cloud_tree_cleanup_requires_version_and_empty_directory_receipts() {
    let f = Fixture::new();
    {
        let mut files = f.state.files.lock().unwrap();
        files.insert("tree".into(), None);
        files.insert("tree/empty".into(), None);
        files.insert("tree/bytes".into(), Some(vec![0, 255]));
    }
    let ws = f.open();
    assert!(ws.can_move_folder_out());
    let local = tempfile::tempdir().unwrap();
    let target = Workspace::open(local.path()).unwrap();
    let send = |name: &str| {
        ws.transfer_file(p("tree"))
            .unwrap()
            .transfer_folder(target.transfer_file(p(name)).unwrap(), true)
            .unwrap()
            .unwrap()
    };
    let pending = send("one");
    assert_eq!(
        std::fs::read(local.path().join("one/bytes")).unwrap(),
        [0, 255]
    );
    assert!(local.path().join("one/empty").is_dir());
    assert_eq!(f.state.count("POST", "/files"), 0);
    pending.finish().unwrap();
    assert_eq!(f.state.count("POST", "/files"), 3);
    assert!(!f.state.files.lock().unwrap().contains_key("tree"));
    let mut files = f.state.files.lock().unwrap();
    files.insert("original".into(), Some(vec![1]));
    drop(files);
    let pending = ws
        .transfer_file(p("original"))
        .unwrap()
        .begin_move(target.transfer_file(p("saved")).unwrap())
        .unwrap();
    f.state
        .files
        .lock()
        .unwrap()
        .insert("original".into(), Some(vec![2]));
    assert!(pending.finish().is_err());
    assert_eq!(f.state.files.lock().unwrap()["original"], Some(vec![2]));
    assert_eq!(std::fs::read(local.path().join("saved")).unwrap(), [1]);
}

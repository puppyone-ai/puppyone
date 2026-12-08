//! This computer's port over a real Agent host whose fake provider answers
//! prompts: the shared conformance suite, and what the chat relies on.
use super::LocalHostSessionPort;
use crate::agent::application::tests::harness::run;
use crate::agent::contract::session_port::conformance::{Fixture, check_port};
use crate::agent::contract::session_port::{
    AgentControllerPhase, AgentSessionPort, ReplicaStatus, SessionCommand, SessionCommandOutcome,
};
use crate::features::desktop_agent::{TokioUiRuntime, UiRuntime, test_host};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

static NEXT_WINDOW: AtomicU64 = AtomicU64::new(100);

/// A port over a fresh engine for codex in a new folder, whose engine runs
/// on its own thread until the port is dropped.
fn local_port(host: &crate::agent::host::agent_host::AgentHostHandle) -> Arc<dyn AgentSessionPort> {
    let (sent, received) = mpsc::channel();
    let host = host.clone();
    std::thread::spawn(move || {
        let workspace = tempfile::tempdir().expect("workspace");
        let root = std::fs::canonicalize(workspace.path())
            .expect("root")
            .to_string_lossy()
            .into_owned();
        run(async move {
            let runtime: Rc<dyn UiRuntime> = TokioUiRuntime::create();
            let window = NEXT_WINDOW.fetch_add(1, Ordering::SeqCst);
            let engine = test_host::engine_on(host, window, &root, &runtime);
            engine.begin_initialize_for_runtime("codex");
            let port = Arc::new(LocalHostSessionPort::new(engine, runtime));
            let alive = Arc::downgrade(&port);
            sent.send(port).expect("the test waits for its port");
            while alive.strong_count() > 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        drop(workspace);
    });
    let port: Arc<dyn AgentSessionPort> = received.recv().expect("a port");
    // The chat discovers the runtime and prepares a session first.
    let ready = |port: &Arc<dyn AgentSessionPort>| {
        port.live_snapshot()
            .and_then(|live| live.engine)
            .is_some_and(|state| {
                state.initialized
                    && state.phase == AgentControllerPhase::Ready
                    && state.replica_status != ReplicaStatus::Subscribing
            })
    };
    for _ in 0..400 {
        if ready(&port) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(ready(&port), "the engine became ready");
    assert_eq!(
        port.command(SessionCommand::Prepare).expect("prepare"),
        SessionCommandOutcome::Accepted(true)
    );
    for _ in 0..400 {
        let live = port.live_snapshot().and_then(|l| l.engine);
        if live.is_some_and(|s| s.replica_status == ReplicaStatus::Live) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    port
}

#[test]
fn the_local_port_passes_the_conformance_suite() {
    let host = test_host::start_answering_host();
    let factory = host.clone();
    check_port(&Fixture {
        name: "local",
        make: Box::new(move || local_port(&factory)),
        quick_prompt: "Hello",
        endless_prompt: "endless work",
    });
    drop(host);
}

/// The chat's draft, written through the port, reaches the engine; a draft
/// the engine writes itself comes back once as an override.
#[test]
fn drafts_reach_the_engine_and_its_own_drafts_come_back_once() {
    let host = test_host::start_answering_host();
    let port = local_port(&host);
    port.sync_draft("Hello there", &[]);
    let engine_draft = || {
        port.live_snapshot()
            .and_then(|l| l.engine)
            .map(|s| s.draft)
            .unwrap_or_default()
    };
    for _ in 0..200 {
        if engine_draft() == "Hello there" {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(engine_draft(), "Hello there");
    assert!(
        port.live_snapshot().unwrap().draft_override.is_none(),
        "the chat's own draft is no override"
    );
    port.command(SessionCommand::AddPathText {
        text: "/tmp/folder".into(),
    })
    .expect("add a path as text");
    let over = port.live_snapshot().unwrap().draft_override;
    assert!(
        over.as_ref()
            .is_some_and(|o| o.text.contains("/tmp/folder")),
        "the engine's draft comes back: {over:?}"
    );
    drop(host);
}

//! The personal cloud computer's port, its turns scripted: the shared
//! conformance suite.
use super::{ByoExecContext, CloudByoSessionPort, PersonalByoStreamHandle};
use crate::agent::contract::remote_byo::RemoteByoUpdate;
use crate::agent::contract::session_port::AgentSessionPort;
use crate::agent::contract::session_port::conformance::{Fixture, check_port};
use crate::cloud::auth::Cancellation;
use crate::cloud::auth::model::ApiRequest;
use crate::features::session_ports::cloud_hosted::Hub;
use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
use crate::workspace::cloud::agent_compute_api::{CliAgentId, PersonalAgentRunRequest};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The Cloud itself is not asked: a personal turn runs on the computer.
struct NoCloud;

impl Transport for NoCloud {
    fn request(&self, _: ApiRequest) -> Result<Value, Error> {
        Ok(json!([]))
    }
    fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
        Ok(Vec::new())
    }
}

/// The CLI answers each prompt at once, except one containing `endless`,
/// which works until it is stopped.
fn scripted_turn(request: PersonalAgentRunRequest) -> PersonalByoStreamHandle {
    let (updates, received) = async_channel::unbounded();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        if !request.prompt.contains("endless") {
            let text = format!("Answer to {}", request.prompt);
            let _ = updates.send_blocking(RemoteByoUpdate::AssistantDelta(text.clone()));
            let _ = updates.send_blocking(RemoteByoUpdate::Completed {
                text,
                provider_session_id: Some("thread-1".into()),
            });
            return;
        }
        let _ = updates.send_blocking(RemoteByoUpdate::AssistantDelta("Working".into()));
        let _ = stopped.blocking_recv();
        let _ = updates.send_blocking(RemoteByoUpdate::Stopped {
            text: "Working".into(),
            provider_session_id: Some("thread-1".into()),
        });
    });
    PersonalByoStreamHandle::scripted(received, stop)
}

#[test]
fn the_personal_computer_port_passes_the_conformance_suite() {
    let dirs: Arc<Mutex<Vec<tempfile::TempDir>>> = Arc::default();
    let kept = dirs.clone();
    check_port(&Fixture {
        name: "cloud byo",
        make: Box::new(move || {
            let dir = tempfile::tempdir().unwrap();
            let hub = Hub::new(
                Client::new(Arc::new(NoCloud), "project-b".into(), "wb-b".into()),
                "puppyone-cloud://api/user-b/project-b/root/".into(),
                dir.path().to_path_buf(),
                Box::new(|| {}),
            );
            kept.lock().unwrap().push(dir);
            let port = CloudByoSessionPort::new_fresh(
                hub,
                CliAgentId::Codex,
                None,
                None,
                ByoExecContext {
                    broker_and_binding: None,
                    client: None,
                    vm_known_running: true,
                    start_turn: Arc::new(|_| unreachable!("the test scripts its turns")),
                },
            )
            .expect("a personal chat");
            port.script_turns(Arc::new(scripted_turn));
            Arc::new(port) as Arc<dyn AgentSessionPort>
        }),
        quick_prompt: "Hello",
        endless_prompt: "endless work",
    });
    drop(dirs);
}

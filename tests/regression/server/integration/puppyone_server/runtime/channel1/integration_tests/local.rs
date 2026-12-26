//! The same Channel 1 conformance contract over a real Unix socket and an
//! in-process stream using the Host service and the actual po-client.
use crate::agent::contract::session_port::conformance::{Fixture, check_port};
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRunState, ProviderCapability, RunEventKind, SessionCommand,
    SessionCommandOutcome, SessionPortError,
};
use crate::runtime::channel1::{
    ServerAgentExecutor, AgentSessionService, ServerExecutionContext, ServerExecutionMode,
    ServerExecutionOutput, ServerRunSink,
};
use po_client::server_access::agent_session::LocalChannel1Server;
use po_client::server_access::connections::runtime;
use po_client::server_access::agent::channel::AgentClient;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

#[derive(Default)]
struct AnsweringLocalExecutor {
    stops: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl ServerAgentExecutor for AnsweringLocalExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![ProviderCapability::from_catalog(
            "codex",
            "Codex",
            Some("codex".into()),
            vec!["gpt-5.4".into()],
            vec!["agent".into()],
        )]
    }

    fn execute(&self, ctx: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError> {
        Ok(ServerExecutionOutput {
            assistant_text: format!("Reply: {}", ctx.turn.prompt_text()),
            tools: Vec::new(),
            state: DurableRunState::Succeeded,
            error_code: None,
        })
    }

    fn start_turn(
        &self,
        ctx: ServerExecutionContext,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let prompt = ctx.turn.prompt_text();
        if prompt.contains("endless") {
            let stopped = Arc::new(AtomicBool::new(false));
            self.stops
                .lock()
                .unwrap()
                .insert(ctx.run_id.clone(), stopped.clone());
            std::thread::spawn(move || {
                sink.emit(RunEventKind::TextDelta {
                    delta: "working...".into(),
                });
                while !stopped.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(10));
                }
            });
            return Ok(ServerExecutionMode::Streaming);
        }
        sink.emit(RunEventKind::TextDelta {
            delta: format!("Reply: {prompt}"),
        });
        sink.finish(DurableRunState::Succeeded, None);
        Ok(ServerExecutionMode::Completed)
    }

    fn stop(
        &self,
        _folder_id: &str,
        run_id: &str,
        sink: ServerRunSink,
    ) -> Result<(), SessionPortError> {
        if let Some(flag) = self.stops.lock().unwrap().get(run_id) {
            flag.store(true, Ordering::SeqCst);
        }
        sink.finish(DurableRunState::Stopped, None);
        Ok(())
    }
}

#[test]
fn the_local_channel1_port_passes_the_conformance_suite() {
    let temp = tempfile::tempdir().expect("tempdir");
    let data_dir = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("data");
    let workspace = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("workspace");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let executor = Arc::new(AnsweringLocalExecutor::default());
    let service = Arc::new(AgentSessionService::new_local(executor));
    let resolver = Arc::new(|folder_id: &str| {
        let p = PathBuf::from(folder_id);
        let canon = crate::platform::paths::canonical_user_path(&p).ok()?;
        canon.is_dir().then_some(canon)
    });
    let server = runtime()
        .block_on(LocalChannel1Server::bind_with_version(
            data_dir.clone(),
            "0.7.0-local-test".into(),
            service,
            resolver,
            Arc::new(|_| true),
        ))
        .expect("bind LocalChannel1Server");

    let ws_str = workspace.to_string_lossy().into_owned();
    let ddir = data_dir.clone();
    check_port(&Fixture {
        name: "local-channel1",
        make: Box::new(move || {
            let port = AgentClient::local_socket(
                ddir.clone(),
                ws_str.clone(),
                Some("0.7.0-local-test".into()),
            );
            port.select_provider("codex");
            assert!(matches!(
                port.command(SessionCommand::Discover { refresh: false })
                    .expect("discover"),
                SessionCommandOutcome::Done
            ));
            assert_eq!(
                port.command(SessionCommand::Prepare).expect("prepare"),
                SessionCommandOutcome::Accepted(true)
            );
            Arc::new(port)
        }),
        quick_prompt: "Hello",
        endless_prompt: "endless work",
    });

    runtime().block_on(server.stop());
}

#[test]
fn in_process_channel1_passes_the_same_local_port_conformance_suite() {
    use crate::agent::contract::session_port::MachineKind;

    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let service = Arc::new(AgentSessionService::new_local(Arc::new(
        AnsweringLocalExecutor::default(),
    )));
    check_port(&Fixture {
        name: "duplex-channel1",
        make: Box::new(move || {
            let path = root.clone();
            let port = AgentClient::duplex_service(
                service.clone(),
                root.to_string_lossy().into_owned(),
                Arc::new(move |_| Some(path.clone())),
                MachineKind::Local,
                Some(root.to_string_lossy().into_owned()),
            );
            port.select_provider("codex");
            port.discover(false).unwrap();
            assert_eq!(
                port.command(SessionCommand::Prepare).unwrap(),
                SessionCommandOutcome::Accepted(true)
            );
            Arc::new(port)
        }),
        quick_prompt: "Hello",
        endless_prompt: "endless work",
    });
}

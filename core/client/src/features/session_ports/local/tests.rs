//! This computer's Channel 1 port (`HostClient::local_socket`) over a real
//! local Unix-socket `LocalChannel1Server`: runs the shared `AgentSessionPort`
//! conformance suite with zero `po-agent` or `po-providers` engine linkage.
use crate::agent::contract::session_port::conformance::{Fixture, check_port};
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRunState, ProviderCapability, RunEventKind, SessionCommand,
    SessionCommandOutcome, SessionPortError,
};
use crate::features::session_ports::host::HostClient;
use crate::workspace::hosts::agent_session::{
    HostAgentExecutor, HostAgentSessionService, HostExecutionContext, HostExecutionMode,
    HostExecutionOutput, HostRunSink, LocalChannel1Server,
};
use crate::workspace::hosts::remote::runtime;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

struct AnsweringLocalExecutor {
    stops: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl Default for AnsweringLocalExecutor {
    fn default() -> Self {
        Self {
            stops: Mutex::default(),
        }
    }
}

impl HostAgentExecutor for AnsweringLocalExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![ProviderCapability::from_catalog(
            "codex",
            "Codex",
            Some("codex".into()),
            vec!["gpt-5.4".into()],
            vec!["agent".into()],
        )]
    }

    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        Ok(HostExecutionOutput {
            assistant_text: format!("Reply: {}", ctx.turn.prompt_text()),
            tools: Vec::new(),
            state: DurableRunState::Succeeded,
            error_code: None,
        })
    }

    fn start_turn(
        &self,
        ctx: HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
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
            return Ok(HostExecutionMode::Streaming);
        }
        sink.emit(RunEventKind::TextDelta {
            delta: format!("Reply: {prompt}"),
        });
        sink.finish(DurableRunState::Succeeded, None);
        Ok(HostExecutionMode::Completed)
    }

    fn stop(&self, _folder_id: &str, run_id: &str) -> Result<(), SessionPortError> {
        if let Some(flag) = self.stops.lock().unwrap().get(run_id) {
            flag.store(true, Ordering::SeqCst);
        }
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
    let service = Arc::new(HostAgentSessionService::new_local(executor));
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
            let port = HostClient::local_socket(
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

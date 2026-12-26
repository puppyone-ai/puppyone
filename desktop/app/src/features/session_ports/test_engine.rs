//! An Agent engine in the App's own process, for tests and development
//! captures only (a capture must leave no Server behind): started when a
//! window first needs it, and drained before the app quits. The App itself
//! reaches the PuppyOne Server's engine (`computers::connect_server_window`).
use puppyone_server::runtime::channel1::AgentSessionService;
use gpui::{App, Global};
use po_providers::{AgentEngineHandle, AgentEngineOptions, start_production_engine};
use std::sync::Arc;
use std::time::Duration;

/// How long quitting waits for Agent sessions and processes to drain.
const QUIT_DRAIN: Duration = Duration::from_secs(10);

struct TestAgentEngine {
    _handle: AgentEngineHandle,
    channel1: Arc<AgentSessionService>,
}

impl Global for TestAgentEngine {}

fn ensure_global(cx: &mut App) -> Result<Arc<AgentSessionService>, String> {
    if let Some(global) = cx.try_global::<TestAgentEngine>() {
        return Ok(global.channel1.clone());
    }
    crate::features::computers::install_server_bootstrap();
    let model_connections = crate::features::computers::downcast_model_service(
        crate::features::model_connections::service(cx),
    );
    let handle = start_production_engine(AgentEngineOptions {
        user_data_path: crate::platform::data_dir(),
        compute_account: None,
        model_connections: model_connections.clone(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        app_path: None,
        executable_path: std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().into_owned()),
        records: Default::default(),
    })
    .map_err(|error| error.to_string())?;
    let executor = puppyone_server::runtime::agent_executor::build_local_agent_executor_with_models(
        handle.clone(),
        model_connections,
    );
    let channel1 = Arc::new(AgentSessionService::new_local(executor));
    let drain = handle.clone();
    cx.on_app_quit(move |_| {
        // GPUI waits only briefly for quit handlers; the drain blocks the
        // quit itself, bounded, as the product's quit coordinator does.
        let done = drain.shutdown();
        let (sender, drained) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread().build() {
                runtime.block_on(done);
            }
            let _ = sender.send(());
        });
        let _ = drained.recv_timeout(QUIT_DRAIN);
        async {}
    })
    .detach();
    cx.set_global(TestAgentEngine {
        _handle: handle,
        channel1: channel1.clone(),
    });
    Ok(channel1)
}

/// In-process local Channel 1 service for tests and development captures,
/// sharing the same [`AgentEngineHandle`] and wire service as `puppyone-server`.
pub fn in_process_channel1_service(cx: &mut App) -> Result<Arc<AgentSessionService>, String> {
    ensure_global(cx)
}

/// Tests: `handle` serves this app's windows in place of the production
/// host.
#[cfg(test)]
pub fn install_for_test(handle: AgentEngineHandle, cx: &mut App) {
    let executor = puppyone_server::runtime::agent_executor::build_local_agent_executor_with_models(
        handle.clone(),
        None,
    );
    let channel1 = Arc::new(AgentSessionService::new_local(executor));
    cx.set_global(TestAgentEngine {
        _handle: handle,
        channel1,
    });
}

//! An Agent engine in the App's own process, for tests and development
//! captures only (a capture must leave no Host behind): started when a
//! window first needs it, and drained before the app quits. The App itself
//! reaches the PuppyOne Host's engine (`hosts::connect_host_window`).
use crate::workspace::hosts::agent_session::HostAgentSessionService;
use gpui::{App, Global};
use po_providers::{AgentHostHandle, AgentHostOptions, start_production_host};
use std::sync::Arc;
use std::time::Duration;

/// How long quitting waits for Agent sessions and processes to drain.
const QUIT_DRAIN: Duration = Duration::from_secs(10);

struct AgentHostGlobal {
    handle: AgentHostHandle,
    channel1: Arc<HostAgentSessionService>,
}

impl Global for AgentHostGlobal {}

/// A window's link to the engine thread in this process (tests and
/// captures): the client reaches an engine only through a link.
#[allow(dead_code)]
#[derive(Clone)]
pub struct InProcessEngine(pub AgentHostHandle);

impl po_client::features::session_ports::local::AgentHostLink for InProcessEngine {
    fn open_window(&self, window: u64, sink: crate::agent::contract::protocol::EventSink) {
        self.0.open_window(window, sink);
    }

    fn request(
        &self,
        window: u64,
        request: crate::agent::contract::protocol::AgentRequest,
    ) -> po_client::features::session_ports::local::PendingReply {
        Box::pin(self.0.request(window, request))
    }

    fn close_window(&self, window: u64) {
        self.0.close_window(window);
    }
}

fn ensure_global(cx: &mut App) -> Result<(AgentHostHandle, Arc<HostAgentSessionService>), String> {
    if let Some(global) = cx.try_global::<AgentHostGlobal>() {
        return Ok((global.handle.clone(), global.channel1.clone()));
    }
    let model_connections = crate::features::model_connections::service(cx);
    let handle = start_production_host(AgentHostOptions {
        user_data_path: crate::platform::data_dir(),
        compute_account: None,
        model_connections: Some(model_connections.clone()),
        app_version: env!("CARGO_PKG_VERSION").into(),
        app_path: None,
        executable_path: std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().into_owned()),
        records: Default::default(),
    })
    .map_err(|error| error.to_string())?;
    let executor = puppyone_host::host::agent_executor::build_local_host_agent_executor_with_models(
        handle.clone(),
        Some(model_connections),
    );
    let channel1 = Arc::new(HostAgentSessionService::new_local(executor));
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
    cx.set_global(AgentHostGlobal {
        handle: handle.clone(),
        channel1: channel1.clone(),
    });
    Ok((handle, channel1))
}

/// The running Agent host, started on first use and wired to the single
/// process-wide [`crate::agent::model_connections::ModelConnectionService`].
#[allow(dead_code)]
pub fn agent_host(cx: &mut App) -> Result<AgentHostHandle, String> {
    ensure_global(cx).map(|(handle, _)| handle)
}

/// In-process local Channel 1 service for tests and development captures,
/// sharing the same [`AgentHostHandle`] and wire service as `puppyone-host`.
pub fn in_process_channel1_service(cx: &mut App) -> Result<Arc<HostAgentSessionService>, String> {
    ensure_global(cx).map(|(_, service)| service)
}

/// Tests: `handle` serves this app's windows in place of the production
/// host.
#[cfg(test)]
pub fn install_for_test(handle: AgentHostHandle, cx: &mut App) {
    let executor = puppyone_host::host::agent_executor::build_local_host_agent_executor_with_models(
        handle.clone(),
        None,
    );
    let channel1 = Arc::new(HostAgentSessionService::new_local(executor));
    cx.set_global(AgentHostGlobal { handle, channel1 });
}

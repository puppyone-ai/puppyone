//! The process's Agent host (`electron/main.mjs`'s Agent services): started
//! when a window first needs it, and drained before the app quits
//! (`agent-shutdown.mjs` holds quit until sessions and processes end).
use po_providers::{AgentHostHandle, AgentHostOptions, start_production_host};
use gpui::{App, Global};
use std::time::Duration;

/// How long quitting waits for Agent sessions and processes to drain.
const QUIT_DRAIN: Duration = Duration::from_secs(10);

struct AgentHostGlobal(AgentHostHandle);

impl Global for AgentHostGlobal {}

/// The running Agent host, started on first use and wired to the single
/// process-wide [`crate::agent::model_connections::ModelConnectionService`].
pub fn agent_host(cx: &mut App) -> Result<AgentHostHandle, String> {
    if let Some(AgentHostGlobal(handle)) = cx.try_global::<AgentHostGlobal>() {
        return Ok(handle.clone());
    }
    let model_connections = crate::features::model_connections::service(cx);
    let handle = start_production_host(AgentHostOptions {
        user_data_path: crate::platform::data_dir(),
        compute_account: None,
        model_connections: Some(model_connections),
        app_version: env!("CARGO_PKG_VERSION").into(),
        app_path: None,
        executable_path: std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().into_owned()),
        records: Default::default(),
    })
    .map_err(|error| error.to_string())?;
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
    cx.set_global(AgentHostGlobal(handle.clone()));
    Ok(handle)
}

/// Tests: `handle` serves this app's windows in place of the production
/// host.
#[cfg(test)]
pub fn install_for_test(handle: AgentHostHandle, cx: &mut App) {
    cx.set_global(AgentHostGlobal(handle));
}

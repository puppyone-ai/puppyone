//! Tests: a real Agent host over the service harness, and engines on it,
//! for suites outside this feature (the session ports' conformance).
use super::agent_host_client::AgentHostClient;
use super::project_agent_client::create_project_agent_client_provider;
use crate::agent::application::agent_requests::AgentRequests;
use crate::agent::application::tests::harness::{HarnessOptions, create_service_harness};
use crate::agent::host::agent_host::{AgentHostHandle, AgentHostServices, window_root_authorizer};
#[cfg(unix)]
pub use crate::agent::host::host_server::{HostServer, ServingHost};
use crate::features::session_ports::local::engine::agent_client_port::AgentClientPort;
use crate::features::session_ports::local::engine::agent_session_controller::AgentSessionController;
use crate::features::session_ports::local::engine::ui_runtime::UiRuntime;
use std::rc::Rc;

/// A host whose fake provider answers every prompt and finishes its turn,
/// except one containing `endless`, which runs until it is interrupted.
pub fn start_answering_host() -> AgentHostHandle {
    AgentHostHandle::start(Box::new(|roots| {
        let harness = create_service_harness(HarnessOptions {
            answer_turns: true,
            ..HarnessOptions::default()
        });
        Ok(AgentHostServices {
            requests: AgentRequests {
                agent_service: Rc::new(harness.service.clone()),
                local_agent_inventory: None,
                authorize_workspace_root: window_root_authorizer(roots),
                resolve_workspace_resource: None,
                attachment_store: None,
                pick_workspace_paths: None,
            },
            service: harness.service,
            attachment_store: None,
        })
    }))
    .expect("host")
}

/// [`start_answering_host`] served on the local Host socket under
/// `data_dir`, as the Host process serves its engine.
#[cfg(unix)]
pub fn serve_answering_host(data_dir: &std::path::Path) -> ServingHost {
    HostServer::new(start_answering_host(), "0.6.0-test")
        .listen(data_dir)
        .expect("listen")
}

/// Runs one async test on a single-threaded runtime.
pub fn run_local<F: std::future::Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    tokio::task::LocalSet::new().block_on(&runtime, future)
}

/// An engine for `root` in `window` on `host`, run by `runtime`.
pub fn engine_on(
    host: AgentHostHandle,
    window: u64,
    root: &str,
    runtime: &Rc<dyn UiRuntime>,
) -> AgentSessionController {
    host.authorize_roots(window, [root.to_owned()]);
    let client = AgentHostClient::connect(host, window, runtime);
    let port: Rc<dyn AgentClientPort> = client;
    let provider = create_project_agent_client_provider(Rc::new(move || Some(port.clone())));
    AgentSessionController::new(root, provider, runtime.clone())
}

//! The production Agent host: the engine composed with the installed
//! built-in products (`electron/main.mjs`'s Agent services).
//!
//! The engine builds its stores and service ([`engine_services`]); this file
//! adds what only the products know: the Built-in Agent's in-process kernel
//! and its model-connection leases, the title summarizer that uses those
//! connections, and the runtime registry over every installed product.
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::host::agent_host::{
    AgentHostHandle, EngineOptions, EngineRuntimes, RecordsLocation, engine_services,
};
use crate::agent::host::create_agent_runtime_host::{
    DefaultRuntimeHostOptions, create_default_agent_runtime_host,
};
use crate::agent::model_connections::{ComputeAccountRef, ModelConnectionService, NoComputeAccount};
use crate::agent::runtime::model_connection_port::ModelConnectionPort;
use crate::agent::runtimes::puppyone_agent::puppyone_agent_identity::PUPPYONE_AGENT_RUNTIME_ID;
use crate::agent::runtimes::puppyone_agent::title_summarizer::ModelConnectionTitleSummarizer;
use crate::agent::runtimes::puppyone_agent::{native_kernel, native_model_connections};
use crate::agent::tooling::discovery::command_environment::CachedCommandEnvironment;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// The production composition's paths and identity.
#[derive(Clone, Default)]
pub struct AgentHostOptions {
    pub user_data_path: PathBuf,
    /// Process-wide unified Model Connections & Managed Compute authority.
    pub model_connections: Option<Arc<ModelConnectionService>>,
    /// The account PuppyOne compute bills (fallback when `model_connections` is `None`).
    pub compute_account: Option<ComputeAccountRef>,
    pub app_version: String,
    pub app_path: Option<String>,
    pub executable_path: Option<String>,
    /// Where chat records are kept (this computer's, unless it is a cloud
    /// computer).
    pub records: RecordsLocation,
}

/// Installs the products and starts the engine with them.
pub fn start_production_server(options: AgentHostOptions) -> AgentResult<AgentHostHandle> {
    super::catalog::install();
    let model_connections = options.model_connections.clone();
    let handle = AgentHostHandle::start(Box::new(move |roots| {
        let engine = EngineOptions {
            user_data_path: options.user_data_path.clone(),
            app_version: options.app_version.clone(),
            records: options.records.clone(),
        };
        engine_services(engine, |environment| product_runtimes(options, environment), roots)
    }))?;
    if let Some(service) = model_connections {
        // Model connections or managed compute changed: the Built-in
        // Agent's readiness is read again.
        let mut updates = service.subscribe();
        let invalidate = handle.clone();
        handle.spawn_on_host(move || {
            Box::pin(async move {
                while updates.changed().await.is_ok() {
                    invalidate.invalidate_runtime_readiness(Some(PUPPYONE_AGENT_RUNTIME_ID));
                }
            })
        });
    }
    Ok(handle)
}

/// The runtime registry over the installed products, and the title
/// summarizer. The Built-in Agent runs its kernel in process: the native
/// harness serves the bundled worker's protocol, and its leases come from
/// this app's model connections.
fn product_runtimes(
    options: AgentHostOptions,
    command_environment: CachedCommandEnvironment,
) -> AgentResult<EngineRuntimes> {
    let user_data = options.user_data_path.to_string_lossy().into_owned();
    let (model_connection_port, puppyone_agent_spawner, title_summarizer): (
        Rc<dyn ModelConnectionPort>,
        crate::agent::transports::jsonl_rpc_connection::Spawner,
        Rc<ModelConnectionTitleSummarizer>,
    ) = if let Some(service) = options.model_connections.clone() {
        (
            Rc::new(native_model_connections::ServiceModelConnectionPort(
                service.clone(),
            )),
            native_kernel::native_kernel_spawner(native_kernel::service_complete(service.clone())),
            Rc::new(ModelConnectionTitleSummarizer::from_service(service)),
        )
    } else {
        let compute = options
            .compute_account
            .clone()
            .unwrap_or_else(|| Arc::new(NoComputeAccount));
        (
            Rc::new(native_model_connections::NativeModelConnectionPort::new(
                native_model_connections::configured_connections(compute.clone()),
            )),
            native_kernel::native_kernel_spawner(native_kernel::configured_complete(compute.clone())),
            Rc::new(ModelConnectionTitleSummarizer::from_account(compute)),
        )
    };
    let registry = create_default_agent_runtime_host(
        DefaultRuntimeHostOptions {
            app_version: Some(options.app_version.clone()),
            app_path: options.app_path.clone(),
            user_data_path: Some(user_data.clone()),
            executable_path: options.executable_path.clone(),
            command_environment: Some(command_environment),
            model_connection_port: Some(model_connection_port),
            kernel_spawner: Some(puppyone_agent_spawner),
            ..Default::default()
        }
        .with_discovery(
            PUPPYONE_AGENT_RUNTIME_ID,
            Rc::new(native_kernel::create_native_kernel_discovery(
                user_data,
                options.executable_path.clone().unwrap_or_default(),
            )),
        ),
    )?;
    Ok(EngineRuntimes {
        registry,
        title_summarizer: Some(title_summarizer),
    })
}

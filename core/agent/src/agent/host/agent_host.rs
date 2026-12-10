//! The Agent host: the Main-process half of the product's Agent
//! composition (`electron/main.mjs`) on its own thread. Every Agent object
//! lives on this thread's single-threaded runtime; windows talk to it only
//! through [`AgentHostHandle`], with typed requests ([`AgentRequest`]) and
//! typed events ([`AgentEvent`]) — the product's IPC channels and preload
//! have no counterpart here.
use crate::agent::application::agent_requests::{AgentRequests, AuthorizeWorkspaceRoot};
use crate::agent::application::agent_service::{AgentService, AgentServiceOptions};
use crate::agent::application::processes::agent_process_supervisor::AgentProcessSupervisor;
use crate::agent::contract::dto::{OperationFailure, SessionFrame};
use crate::agent::contract::host_protocol::failure_payload;
use crate::agent::contract::protocol::{AgentEvent, AgentOperation, AgentRequest, AgentResponse};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::host::create_agent_runtime_host::{
    DefaultRuntimeHostOptions, create_default_agent_runtime_host,
};
use crate::agent::host::session_status::SessionStatusObservation;
use crate::agent::runtime::sender::Sender;
use crate::agent::storage::agent_attachment_store::{AgentAttachmentStore, AttachmentStoreOptions};
use crate::agent::storage::agent_conversation_catalog::{AgentConversationCatalog, CatalogOptions};
use crate::agent::storage::agent_session_repository::AgentSessionRepository;
use crate::agent::storage::chat_record_store::ChatRecordStore;
use crate::agent::storage::ephemeral_agent_session_cache::EphemeralAgentSessionCache;
use crate::agent::tooling::connections::local_agent_inventory::{
    LocalAgentInventoryOptions, create_local_agent_inventory,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

pub use crate::agent::contract::protocol::{AgentReply, EventSink};

/// Delivers one session frame in its transport form (the Host protocol
/// forwards it unchanged).
pub type TransportSink = Box<dyn Fn(serde_json::Value) + Send>;


/// The window roots the Agent bridge may authorize.
pub type WindowRoots = Arc<Mutex<HashMap<u64, HashSet<String>>>>;

/// What the host thread composes.
pub struct AgentHostServices {
    pub requests: AgentRequests,
    pub service: AgentService,
    pub attachment_store: Option<AgentAttachmentStore>,
}

/// Builds the services on the host thread.
pub type ServicesFactory = Box<dyn FnOnce(WindowRoots) -> AgentResult<AgentHostServices> + Send>;

enum Command {
    Request {
        window: u64,
        request: Box<AgentRequest>,
        reply: oneshot::Sender<AgentReply>,
    },
    OpenWindow {
        window: u64,
        sink: EventSink,
    },
    RequestTransport {
        window: u64,
        operation: AgentOperation,
        payload: serde_json::Value,
        reply: oneshot::Sender<serde_json::Value>,
    },
    OpenTransportWindow {
        window: u64,
        sink: TransportSink,
    },
    CloseWindow {
        window: u64,
    },
    ConfigureRemoteGuest {
        window: u64,
        allowed_roots: Vec<String>,
    },
    SubscribeSessionStatuses {
        tx: tokio::sync::mpsc::UnboundedSender<SessionStatusObservation>,
    },
    SnapshotSessionStatuses {
        reply: oneshot::Sender<Vec<SessionStatusObservation>>,
    },
    InvalidateReadiness {
        runtime_id: Option<String>,
    },
    WatchModelConnections {
        updates: tokio::sync::watch::Receiver<
            Arc<crate::agent::model_connections::ModelConnectionSnapshot>,
        >,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

/// A window's handle on the Agent host.
#[derive(Clone)]
pub struct AgentHostHandle {
    commands: tokio::sync::mpsc::UnboundedSender<Command>,
    roots: WindowRoots,
}

/// The production composition's paths and identity.
#[derive(Clone, Default)]
pub struct AgentHostOptions {
    pub user_data_path: PathBuf,
    /// Process-wide unified Model Connections & Managed Compute authority.
    pub model_connections: Option<Arc<crate::agent::model_connections::ModelConnectionService>>,
    /// The account PuppyOne compute bills (fallback when `model_connections` is `None`).
    pub compute_account: Option<crate::agent::model_connections::ComputeAccountRef>,
    pub app_version: String,
    pub app_path: Option<String>,
    pub executable_path: Option<String>,
}

impl AgentHostHandle {
    /// Starts the host thread with `factory`'s services.
    pub fn start(factory: ServicesFactory) -> AgentResult<Self> {
        let (commands, mut queue) = tokio::sync::mpsc::unbounded_channel::<Command>();
        let roots: WindowRoots = Arc::default();
        let thread_roots = roots.clone();
        let (ready, started) = std::sync::mpsc::channel::<AgentResult<()>>();
        std::thread::Builder::new()
            .name("puppyone-agent-host".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = ready.send(Err(AgentError::new(error.to_string())));
                        return;
                    }
                };
                let local = tokio::task::LocalSet::new();
                local.block_on(&runtime, async move {
                    let services = match factory(thread_roots) {
                        Ok(services) => Rc::new(services),
                        Err(error) => {
                            let _ = ready.send(Err(error));
                            return;
                        }
                    };
                    let _ = ready.send(Ok(()));
                    let windows: Rc<RefCell<HashMap<u64, Sender>>> = Rc::default();
                    while let Some(command) = queue.recv().await {
                        match command {
                            Command::Request {
                                window,
                                request,
                                reply,
                            } => {
                                let sender = windows.borrow().get(&window).cloned();
                                let services = services.clone();
                                tokio::task::spawn_local(async move {
                                    let response = match sender {
                                        Some(sender) => {
                                            services.requests.handle(&sender, *request).await
                                        }
                                        None => Err(stopped(
                                            "This window is not connected to the Agent host.",
                                        )),
                                    };
                                    let _ = reply.send(response);
                                });
                            }
                            Command::OpenWindow { window, sink } => {
                                // Frames arrive pre-validated and strongly typed
                                // straight from AgentSessionFeed off the window thread.
                                let sender = Sender::new_typed(
                                    window,
                                    Rc::new(move |frame: SessionFrame| {
                                        sink(AgentEvent::SessionFrame(frame))
                                    }),
                                );
                                if let Some(previous) = windows.borrow_mut().insert(window, sender) {
                                    previous.destroy();
                                }
                            }
                            Command::RequestTransport {
                                window,
                                operation,
                                payload,
                                reply,
                            } => {
                                let sender = windows.borrow().get(&window).cloned();
                                let services = services.clone();
                                tokio::task::spawn_local(async move {
                                    let answer = match sender {
                                        Some(sender) => {
                                            services
                                                .requests
                                                .handle_transport(&sender, operation, &payload)
                                                .await
                                        }
                                        None => failure_payload(&stopped(
                                            "This connection is not open on the Agent host.",
                                        )),
                                    };
                                    let _ = reply.send(answer);
                                });
                            }
                            Command::OpenTransportWindow { window, sink } => {
                                let sender = Sender::new(window, Rc::new(move |frame| sink(frame)));
                                if let Some(previous) = windows.borrow_mut().insert(window, sender) {
                                    previous.destroy();
                                }
                            }
                            Command::CloseWindow { window } => {
                                services.service.detach_window_subscriptions(window);
                                services.service.unregister_remote_guest(window);
                                let sender = windows.borrow_mut().remove(&window);
                                if let Some(sender) = sender {
                                    sender.destroy();
                                }
                                if let Some(store) = services.attachment_store.as_ref() {
                                    store.revoke_owner(window as i64);
                                }
                            }
                            Command::ConfigureRemoteGuest {
                                window,
                                allowed_roots,
                            } => {
                                services
                                    .service
                                    .register_remote_guest(window, allowed_roots);
                            }
                            Command::SubscribeSessionStatuses { tx } => {
                                services.service.on_session_status(Rc::new(move |obs| {
                                    let _ = tx.send(obs);
                                }));
                            }
                            Command::SnapshotSessionStatuses { reply } => {
                                let _ = reply.send(services.service.snapshot_session_statuses());
                            }
                            Command::InvalidateReadiness { runtime_id } => {
                                services
                                    .service
                                    .invalidate_runtime_readiness(runtime_id.as_deref());
                            }
                            Command::WatchModelConnections { mut updates } => {
                                let services = services.clone();
                                tokio::task::spawn_local(async move {
                                    while updates.changed().await.is_ok() {
                                        services.service.invalidate_runtime_readiness(Some(
                                            crate::agent::runtimes::puppyone_agent::puppyone_agent_identity::PUPPYONE_AGENT_RUNTIME_ID,
                                        ));
                                    }
                                });
                            }
                            Command::Shutdown { reply } => {
                                // Drain any already-queued CloseWindow cleanup tasks before closing stores.
                                tokio::task::yield_now().await;
                                let closed = services.service.close_all().await;
                                if let Some(store) = services.attachment_store.as_ref() {
                                    store.close().await;
                                }
                                if let Err(error) = closed {
                                    po_platform::diagnosticln!("puppyone failed to drain Agent sessions during quit: {error}");
                                }
                                let _ = reply.send(());
                                return;
                            }
                        }
                    }
                });
            })
            .map_err(|error| AgentError::new(error.to_string()))?;
        started
            .recv()
            .map_err(|_| AgentError::new("The Agent host did not start."))??;
        Ok(Self { commands, roots })
    }

    /// Starts the production composition.
    pub fn start_production(options: AgentHostOptions) -> AgentResult<Self> {
        let model_connections = options.model_connections.clone();
        let handle = Self::start(Box::new(move |roots| production_services(options, roots)))?;
        if let Some(service) = model_connections {
            let _ = handle.commands.send(Command::WatchModelConnections {
                updates: service.subscribe(),
            });
        }
        Ok(handle)
    }

    /// Invalidates cached runtime readiness inspections (e.g. when model
    /// connections or managed compute change) without re-probing CLI binaries.
    pub fn invalidate_runtime_readiness(&self, runtime_id: Option<&str>) {
        let _ = self.commands.send(Command::InvalidateReadiness {
            runtime_id: runtime_id.map(str::to_owned),
        });
    }

    /// The window's event channel opens (`webContents` creation).
    pub fn open_window(&self, window: u64, sink: EventSink) {
        let _ = self.commands.send(Command::OpenWindow { window, sink });
    }

    /// A Host protocol connection opens: its session frames arrive in
    /// their transport form.
    pub fn open_transport_window(&self, window: u64, sink: TransportSink) {
        let _ = self
            .commands
            .send(Command::OpenTransportWindow { window, sink });
    }

    /// Sends `window`'s request in its transport form (as it crossed the
    /// Host protocol): the answer's transport form, or `{ agentFailure }`.
    pub fn request_transport(
        &self,
        window: u64,
        operation: AgentOperation,
        payload: serde_json::Value,
    ) -> impl std::future::Future<Output = serde_json::Value> + Send + 'static {
        let (reply, response) = oneshot::channel();
        let sent = self.commands.send(Command::RequestTransport {
            window,
            operation,
            payload,
            reply,
        });
        async move {
            let stopped_payload = || failure_payload(&stopped("The Agent host has stopped."));
            if sent.is_err() {
                return stopped_payload();
            }
            response.await.unwrap_or_else(|_| stopped_payload())
        }
    }

    /// The window may use `roots` (its open projects).
    pub fn authorize_roots(&self, window: u64, roots: impl IntoIterator<Item = String>) {
        let canonical: HashSet<String> = roots
            .into_iter()
            .map(|root| {
                crate::platform::paths::canonical_user_path(std::path::Path::new(&root))
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or(root)
            })
            .collect();
        if let Ok(mut windows) = self.roots.lock() {
            windows.insert(window, canonical);
        }
    }

    /// Registers (or updates) `window` as a remote proxy guest with access
    /// strictly limited to `allowed_roots` (canonical shared-with-agent folders;
    /// `$HOME` is always rejected inside `AgentSessionStore`).
    pub fn configure_remote_guest(
        &self,
        window: u64,
        allowed_roots: impl IntoIterator<Item = String>,
    ) {
        let roots: Vec<String> = allowed_roots.into_iter().collect();
        self.authorize_roots(window, roots.iter().cloned());
        let _ = self.commands.send(Command::ConfigureRemoteGuest {
            window,
            allowed_roots: roots,
        });
    }

    /// Subscribes to read-only coarse session status changes across all windows
    /// in this process (used by Machine A's P4 status reporter and P5 sidebar).
    pub fn subscribe_session_statuses(
        &self,
    ) -> tokio::sync::mpsc::UnboundedReceiver<SessionStatusObservation> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let _ = self.commands.send(Command::SubscribeSessionStatuses { tx });
        rx
    }

    /// Snapshots all non-draft live sessions across all windows in this process.
    pub fn snapshot_session_statuses(
        &self,
    ) -> impl std::future::Future<Output = Vec<SessionStatusObservation>> + Send + 'static {
        let (reply, done) = oneshot::channel();
        let sent = self
            .commands
            .send(Command::SnapshotSessionStatuses { reply });
        async move {
            if sent.is_err() {
                return Vec::new();
            }
            done.await.unwrap_or_default()
        }
    }

    /// The window closed: its sessions and staged attachments are released.
    pub fn close_window(&self, window: u64) {
        if let Ok(mut windows) = self.roots.lock() {
            windows.remove(&window);
        }
        let _ = self.commands.send(Command::CloseWindow { window });
    }

    /// Sends `window`'s `request`: its answer, or why it failed.
    pub fn request(
        &self,
        window: u64,
        request: AgentRequest,
    ) -> impl std::future::Future<Output = AgentReply> + Send + 'static {
        let (reply, response) = oneshot::channel();
        let sent = self.commands.send(Command::Request {
            window,
            request: Box::new(request),
            reply,
        });
        async move {
            if sent.is_err() {
                return Err(stopped("The Agent host has stopped."));
            }
            match response.await {
                Ok(reply) => reply,
                Err(_) => Err(stopped("The Agent host has stopped.")),
            }
        }
    }

    /// Drains every Agent session and process before quitting.
    pub fn shutdown(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
        let (reply, done) = oneshot::channel();
        let sent = self.commands.send(Command::Shutdown { reply });
        async move {
            if sent.is_ok() {
                let _ = done.await;
            }
        }
    }
}

/// A request the host could not deliver.
fn stopped(message: &str) -> OperationFailure {
    OperationFailure {
        schema_version: 1,
        code: "AGENT_OPERATION_FAILED".into(),
        message: message.into(),
        ..OperationFailure::default()
    }
}

/// `authorizeWorkspaceRoot(event, requested)`: a root the window opened.
pub fn window_root_authorizer(roots: WindowRoots) -> AuthorizeWorkspaceRoot {
    Rc::new(move |sender: &Sender, requested: String| {
        let canonical =
            crate::platform::paths::canonical_user_path(std::path::Path::new(&requested))
                .map(|path| path.to_string_lossy().into_owned())
                .ok();
        let allowed = canonical.as_ref().is_some_and(|canonical| {
            roots
                .lock()
                .ok()
                .and_then(|windows| {
                    windows
                        .get(&sender.id())
                        .map(|roots| roots.contains(canonical))
                })
                .unwrap_or(false)
        });
        Box::pin(async move {
            match canonical.filter(|_| allowed) {
                Some(root) => Ok(root),
                None => Err(AgentError::new(
                    "Requested workspace root does not match an open project.",
                )),
            }
        })
    })
}

/// The product composition (`electron/main.mjs`'s Agent services).
fn production_services(
    options: AgentHostOptions,
    roots: WindowRoots,
) -> AgentResult<AgentHostServices> {
    let runtime_data = options.user_data_path.join("agent-runtime");
    crate::agent::tooling::discovery::executable_fingerprint_cache::configure_global_fingerprint_cache(
        runtime_data.join("executable-probe-cache.json"),
    );
    let command_environment =
        crate::agent::tooling::discovery::command_environment::CachedCommandEnvironment::new(
            None, None, None,
        );
    let event_cache = EphemeralAgentSessionCache::new(Some(&options.user_data_path), None, None);
    let catalog = AgentConversationCatalog::new(CatalogOptions {
        file_path: runtime_data.join("conversations.json"),
        ..Default::default()
    })?;
    let chat_records = ChatRecordStore::open(runtime_data.join("chats.sqlite"));
    let repository = AgentSessionRepository::new(event_cache, catalog.clone());
    // The Built-in Agent runs its kernel in process: the native harness
    // serves the bundled worker's protocol, and its leases come from this
    // app's model connections.
    use crate::agent::runtimes::puppyone_agent::{native_kernel, native_model_connections};
    let user_data = options.user_data_path.to_string_lossy().into_owned();
    let (model_connection_port, puppyone_agent_spawner, title_summarizer): (
        Rc<dyn crate::agent::runtimes::puppyone_agent::model_connection_binding::ModelConnectionPort>,
        crate::agent::transports::jsonl_rpc_connection::Spawner,
        Rc<dyn crate::agent::application::session::title_summarizer::SessionTitleSummarizer>,
    ) = if let Some(service) = options.model_connections.clone() {
        (
            Rc::new(native_model_connections::ServiceModelConnectionPort(
                service.clone(),
            )),
            native_kernel::native_kernel_spawner(native_kernel::service_complete(service.clone())),
            Rc::new(
                crate::agent::application::session::title_summarizer::ModelConnectionTitleSummarizer::from_service(
                    service,
                ),
            ),
        )
    } else {
        let compute = options
            .compute_account
            .clone()
            .unwrap_or_else(|| {
                std::sync::Arc::new(crate::agent::model_connections::NoComputeAccount)
            });
        (
            Rc::new(native_model_connections::NativeModelConnectionPort::new(
                native_model_connections::configured_connections(compute.clone()),
            )),
            native_kernel::native_kernel_spawner(native_kernel::configured_complete(compute.clone())),
            Rc::new(
                crate::agent::application::session::title_summarizer::ModelConnectionTitleSummarizer::from_account(
                    compute,
                ),
            ),
        )
    };
    let registry = create_default_agent_runtime_host(DefaultRuntimeHostOptions {
        app_version: Some(options.app_version.clone()),
        app_path: options.app_path.clone(),
        user_data_path: Some(user_data.clone()),
        executable_path: options.executable_path.clone(),
        command_environment: Some(command_environment.clone()),
        model_connection_port: Some(model_connection_port),
        kernel_spawner: Some(puppyone_agent_spawner),
        ..Default::default()
    }
    .with_discovery(
        crate::agent::runtimes::puppyone_agent::puppyone_agent_identity::PUPPYONE_AGENT_RUNTIME_ID,
        Rc::new(native_kernel::create_native_kernel_discovery(
            user_data,
            options.executable_path.clone().unwrap_or_default(),
        )),
    ))?;
    {
        // Pre-warm the shared login-shell environment off the UI path right
        // after host start. No Agent is asked anything here: an Agent's
        // installation and sign-in are read when the person asks for it (its
        // models, a chat) or for History, never because the host started.
        let warm_env = command_environment;
        tokio::task::spawn_local(async move {
            let env = std::env::vars().collect();
            let home = crate::platform::paths::home_dir();
            let platform = crate::agent::tooling::discovery::bounded_process_probe::node_platform()
                .to_string();
            let _ = warm_env.read(env, home, platform, None).await;
        });
    }
    let attachment_store = AgentAttachmentStore::new(AttachmentStoreOptions {
        root_path: runtime_data.join("attachments"),
        ..Default::default()
    })?;
    {
        let store = attachment_store.clone();
        tokio::task::spawn_local(async move {
            if let Err(error) = store.initialize().await {
                po_platform::diagnosticln!(
                    "puppyone failed to initialize Agent attachment staging: {error}"
                );
            }
        });
    }
    let service = AgentService::with_title_summarizer(
        AgentServiceOptions {
            runtime_registry: registry,
            session_cache: Rc::new(repository),
            conversation_catalog: Some(Rc::new(catalog)),
            chat_records: Some(Rc::new(chat_records)),
            logger: None,
            attachment_store: Some(Rc::new(attachment_store.clone())),
            process_supervisor: Some(AgentProcessSupervisor::new(Some(2))),
        },
        Some(title_summarizer),
        None,
    );
    let inventory = create_local_agent_inventory(LocalAgentInventoryOptions {
        app_version: Some(options.app_version),
        cache_file_path: Some(options.user_data_path.join("agent-runtime-inventory.json")),
        ..Default::default()
    })?;
    Ok(AgentHostServices {
        requests: AgentRequests {
            agent_service: Rc::new(service.clone()),
            local_agent_inventory: Some(inventory),
            authorize_workspace_root: window_root_authorizer(roots),
            resolve_workspace_resource: None,
            attachment_store: Some(attachment_store.clone()),
            pick_workspace_paths: None,
        },
        service,
        attachment_store: Some(attachment_store),
    })
}

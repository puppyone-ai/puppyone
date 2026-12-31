//! The Agent engine: the Main-process half of the product's Agent
//! composition (`electron/main.mjs`) on its own thread. Every Agent object
//! lives on this thread's single-threaded runtime; windows talk to it only
//! through [`AgentEngineHandle`], with typed requests ([`AgentRequest`]) and
//! typed events ([`AgentEvent`]) — the product's IPC channels and preload
//! have no counterpart here.
use crate::agent::application::agent_requests::{AgentRequests, AuthorizeWorkspaceRoot};
use crate::agent::application::agent_service::{AgentService, AgentServiceOptions};
use crate::agent::application::processes::agent_process_supervisor::AgentProcessSupervisor;
use crate::agent::contract::dto::{OperationFailure, SessionFrame};
use crate::agent::contract::operation_error::failure_payload;
use crate::agent::contract::protocol::{AgentEvent, AgentOperation, AgentRequest};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::application::session::title_summarizer::SessionTitleSummarizer;
use crate::agent::runtime::agent_runtime_registry::AgentRuntimeRegistry;
use crate::agent::tooling::discovery::command_environment::CachedCommandEnvironment;
use crate::agent::bootstrap::session_status::SessionStatusObservation;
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

/// Delivers one session frame in its transport form (the Server protocol
/// forwards it unchanged).
pub type TransportSink = Box<dyn Fn(serde_json::Value) + Send>;


/// The window roots the Agent bridge may authorize.
pub type WindowRoots = Arc<Mutex<HashMap<u64, HashSet<String>>>>;

/// What the engine thread composes.
pub struct AgentEngineServices {
    pub requests: AgentRequests,
    pub service: AgentService,
    pub attachment_store: Option<AgentAttachmentStore>,
}

/// A task the composition runs on the engine thread.
type EngineTask = Box<dyn FnOnce() -> futures_util::future::LocalBoxFuture<'static, ()> + Send>;

/// Builds the services on the engine thread.
pub type ServicesFactory = Box<dyn FnOnce(WindowRoots) -> AgentResult<AgentEngineServices> + Send>;

enum Command {
    Request {
        window: u64,
        request: Box<AgentRequest>,
        reply: oneshot::Sender<AgentReply>,
    },
    OpenWindow {
        window: u64,
        owner_peer: Option<u64>,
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
    Spawn {
        task: EngineTask,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

/// A window's handle on the Agent engine.
#[derive(Clone)]
pub struct AgentEngineHandle {
    commands: tokio::sync::mpsc::UnboundedSender<Command>,
    roots: WindowRoots,
}

impl AgentEngineHandle {
    /// Starts the engine thread with `factory`'s services.
    pub fn start(factory: ServicesFactory) -> AgentResult<Self> {
        let (commands, mut queue) = tokio::sync::mpsc::unbounded_channel::<Command>();
        let roots: WindowRoots = Arc::default();
        let thread_roots = roots.clone();
        let (ready, started) = std::sync::mpsc::channel::<AgentResult<()>>();
        std::thread::Builder::new()
            .name("puppyone-agent-engine".into())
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
                                            "This window is not connected to the Agent engine.",
                                        )),
                                    };
                                    let _ = reply.send(response);
                                });
                            }
                            Command::OpenWindow { window, owner_peer, sink } => {
                                // Frames arrive pre-validated and strongly typed
                                // straight from AgentSessionFeed off the window thread.
                                let sender = Sender::channel(
                                    window,
                                    Rc::new(move |frame: SessionFrame| {
                                        sink(AgentEvent::SessionFrame(frame))
                                    }),
                                    owner_peer,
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
                                            "This connection is not open on the Agent engine.",
                                        )),
                                    };
                                    let _ = reply.send(answer);
                                });
                            }
                            Command::OpenTransportWindow { window, sink } => {
                                let sender = Sender::new(window, Rc::new(sink));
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
                            Command::Spawn { task } => {
                                tokio::task::spawn_local(task());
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
            .map_err(|_| AgentError::new("The Agent engine did not start."))??;
        Ok(Self { commands, roots })
    }

    /// Runs `task` on the engine thread (beside every Agent object), e.g. a
    /// watcher the composition adds.
    pub fn spawn_on_engine(
        &self,
        task: impl FnOnce() -> futures_util::future::LocalBoxFuture<'static, ()> + Send + 'static,
    ) {
        let _ = self.commands.send(Command::Spawn {
            task: Box::new(task),
        });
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
        self.open_channel_window(window, None, sink);
    }

    /// The Server may pair its own local and authenticated owner endpoints.
    /// This is process-local setup, never a field on a client request.
    pub fn open_channel_window(&self, window: u64, owner_peer: Option<u64>, sink: EventSink) {
        let _ = self.commands.send(Command::OpenWindow {
            window,
            owner_peer,
            sink,
        });
    }

    /// A Server protocol connection opens: its session frames arrive in
    /// their transport form.
    pub fn open_transport_window(&self, window: u64, sink: TransportSink) {
        let _ = self
            .commands
            .send(Command::OpenTransportWindow { window, sink });
    }

    /// Sends `window`'s request in its transport form (as it crossed the
    /// Server protocol): the answer's transport form, or `{ agentFailure }`.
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
            let stopped_payload = || failure_payload(&stopped("The Agent engine has stopped."));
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
    ) -> impl std::future::Future<Output = Option<Vec<SessionStatusObservation>>> + Send + 'static
    {
        let (reply, done) = oneshot::channel();
        let sent = self
            .commands
            .send(Command::SnapshotSessionStatuses { reply });
        async move {
            sent.ok()?;
            done.await.ok()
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
                return Err(stopped("The Agent engine has stopped."));
            }
            match response.await {
                Ok(reply) => reply,
                // The engine accepted the message. Losing the reply says
                // nothing about whether its side effects already happened.
                Err(_) => Err(OperationFailure {
                    code: "AGENT_REPLY_LOST".into(),
                    ..stopped("The Agent engine stopped before sending a receipt.")
                }),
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

/// The engine's paths and identity.
#[derive(Clone, Default)]
pub struct EngineOptions {
    pub user_data_path: PathBuf,
    pub app_version: String,
    pub records: RecordsLocation,
}

/// Where the engine keeps its chat records (ADR-026: a record lives where
/// its Agent runs).
#[derive(Clone, Default)]
pub enum RecordsLocation {
    /// This computer's `agent-runtime/chats.sqlite`.
    #[default]
    Local,
    /// A personal Server shares its local writer with its authorized directory reader.
    SharedLocal(ChatRecordStore),
    /// The Cloud's records, for a cloud computer.
    Cloud(crate::agent::storage::remote_chat_records::RemoteRecordsEndpoint),
}

/// What the installed products add to the engine: the runtime registry and
/// the title summarizer.
pub struct EngineRuntimes {
    pub registry: AgentRuntimeRegistry,
    pub title_summarizer: Option<Rc<dyn SessionTitleSummarizer>>,
}

/// The engine composition (`electron/main.mjs`'s Agent services) on the host
/// thread: its stores, the Agent service and the local inventory, around the
/// runtimes `runtimes` builds from the shared login-shell environment.
pub fn engine_services(
    options: EngineOptions,
    runtimes: impl FnOnce(CachedCommandEnvironment) -> AgentResult<EngineRuntimes>,
    roots: WindowRoots,
) -> AgentResult<AgentEngineServices> {
    let runtime_data = options.user_data_path.join("agent-runtime");
    crate::agent::tooling::discovery::executable_fingerprint_cache::configure_global_fingerprint_cache(
        runtime_data.join("executable-probe-cache.json"),
    );
    let command_environment = CachedCommandEnvironment::new(None, None, None);
    let event_cache = EphemeralAgentSessionCache::new(Some(&options.user_data_path), None, None);
    let catalog = AgentConversationCatalog::new(CatalogOptions {
        file_path: runtime_data.join("conversations.json"),
        ..Default::default()
    })?;
    let chat_records: Rc<dyn crate::agent::application::ports::ChatRecords> = match options.records {
        RecordsLocation::Local => Rc::new(ChatRecordStore::open(runtime_data.join("chats.sqlite"))),
        RecordsLocation::SharedLocal(store) => Rc::new(store),
        RecordsLocation::Cloud(endpoint) => Rc::new(
            crate::agent::storage::remote_chat_records::RemoteChatRecords::new(endpoint),
        ),
    };
    let repository = AgentSessionRepository::new(event_cache, catalog.clone());
    let EngineRuntimes {
        registry,
        title_summarizer,
    } = runtimes(command_environment.clone())?;
    {
        // Pre-warm the shared login-shell environment off the UI path right
        // after host start. No Agent is asked anything here: an Agent's
        // installation and sign-in are read when the person asks for it (its
        // models, a chat) or for History, never because the host started.
        let warm_env = command_environment.clone();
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
            chat_records: Some(chat_records),
            logger: None,
            attachment_store: Some(Rc::new(attachment_store.clone())),
            process_supervisor: Some(AgentProcessSupervisor::new(Some(2))),
        },
        title_summarizer,
        None,
    );
    let inventory = create_local_agent_inventory(LocalAgentInventoryOptions {
        app_version: Some(options.app_version),
        read_environment: Some(command_environment.as_read_environment()),
        cache_file_path: Some(options.user_data_path.join("agent-runtime-inventory.json")),
        ..Default::default()
    })?;
    Ok(AgentEngineServices {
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

#![allow(dead_code, unused_imports)]
//! Runtime registry acceptance from the pinned TypeScript discovery suites.
use crate::agent::runtime::agent_runtime_port::{AdapterCommand as _, AdapterInspection, ProviderSessionRecord};
use crate::agent::runtime::adapter_commands::{
    AdapterCommand as _, SessionResume, SessionSelection, TurnInterrupt, TurnStart, TurnStarted,
};
use crate::agent::runtime::agent_runtime_manifest::{
    define_agent_runtime_manifest, runtime_descriptor_from_manifest,
};
use crate::agent::runtime::agent_runtime_port::{AdapterFuture, AdapterOptions, AgentRuntimeAdapter};
use crate::agent::runtime::agent_runtime_registry::{AgentRuntimeRegistry, RuntimeDefinition, RuntimeDiscovery};
use crate::agent::application::processes::agent_process_supervisor::AgentProcessSupervisor;
use crate::agent::application::runtime_resolution::runtime_resolution_coordinator::RuntimeResolutionCoordinator;
use crate::agent::application::tests_support::{run_local, run_paused_local};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::runtime::tasks::CancelSignal;
use crate::agent::tooling::connections::runtime_discovery_cache::CachedRuntimeDiscovery;
use core::prelude::v1::test;
use futures_util::future::{LocalBoxFuture, join_all};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

type DiscoveryBehavior = dyn Fn(usize, CancelSignal) -> LocalBoxFuture<'static, AgentResult<Value>>;
struct Probe {
    calls: RefCell<Vec<(bool, CancelSignal)>>,
    behavior: Rc<DiscoveryBehavior>,
}
impl Probe {
    fn new(
        behavior: impl Fn(usize, CancelSignal) -> LocalBoxFuture<'static, AgentResult<Value>> + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            calls: RefCell::default(),
            behavior: Rc::new(behavior),
        })
    }
    fn ready(id: &'static str) -> Rc<Self> {
        Self::new(move |_, _| Box::pin(async move { Ok(ready(id)) }))
    }
    fn count(&self) -> usize {
        self.calls.borrow().len()
    }
}
impl RuntimeDiscovery for Probe {
    fn discover(
        &self,
        refresh: bool,
        signal: CancelSignal,
    ) -> LocalBoxFuture<'static, AgentResult<Value>> {
        self.calls.borrow_mut().push((refresh, signal.clone()));
        (self.behavior)(self.count(), signal)
    }
}
type InspectBehavior = dyn Fn() -> LocalBoxFuture<'static, AgentResult<Value>>;
#[derive(Default)]
struct Adapter {
    inspections: Cell<usize>,
    disposals: Cell<usize>,
    dispose_failures: Cell<usize>,
    inspection: RefCell<Option<Rc<InspectBehavior>>>,
}
impl AgentRuntimeAdapter for Adapter {
    fn inspect(&self) -> AdapterFuture<'_, AdapterInspection> {
        self.inspections.set(self.inspections.get() + 1);
        let scripted = self.inspection.borrow().clone();
        let raw: AdapterFuture<'_, Value> = match scripted {
            Some(inspection) => inspection(),
            None => Box::pin(async {
                Ok(
                    json!({ "account": { "account": null, "requiresOpenaiAuth": false }, "providers": [], "models": [], "modes": [], "commands": [], "capabilities": {}, "warnings": [] }),
                )
            }),
        };
        Box::pin(async move { AdapterInspection::from_value(&raw.await?) })
    }
    fn create_session(&self, selection: SessionSelection) -> AdapterFuture<'_, ProviderSessionRecord> {
        let raw: AdapterFuture<'_, Value> = {
            let selection = selection.to_value();
            Box::pin(async move { Ok(selection) })
        };
        Box::pin(async move { ProviderSessionRecord::from_value(&raw.await?) })
    }
    fn resume_session(&self, request: SessionResume) -> AdapterFuture<'_, ProviderSessionRecord> {
        let raw: AdapterFuture<'_, Value> = {
            let request = request.to_value();
            Box::pin(async move { Ok(request) })
        };
        Box::pin(async move { ProviderSessionRecord::from_value(&raw.await?) })
    }
    fn start_turn(&self, request: TurnStart) -> AdapterFuture<'_, TurnStarted> {
        let request = request.to_value();
        let raw: AdapterFuture<'_, Value> = {
            Box::pin(async move { Ok(request) })
        };
        Box::pin(async move { TurnStarted::from_value(&raw.await?) })
    }
    fn interrupt_turn(&self, request: TurnInterrupt) -> AdapterFuture<'_, ()> {
        let request = request.to_value();
        let raw: AdapterFuture<'_, Value> = {
            Box::pin(async move { Ok(request) })
        };
        Box::pin(async move { raw.await.map(|_| ()) })
    }
    fn dispose(&self) -> AdapterFuture<'_, ()> {
        self.disposals.set(self.disposals.get() + 1);
        if self.dispose_failures.get() > 0 {
            self.dispose_failures.set(self.dispose_failures.get() - 1);
            return Box::pin(async { Err(AgentError::new("cleanup failed")) });
        }
        Box::pin(async { Ok(()) })
    }
}
fn manifest(id: &str, priority: u32) -> Value {
    json!({ "id": id, "priority": priority, "displayName": id,
        "execution": { "kind": "local-process", "distribution": "user-installed", "controller": "bundled-adapter" },
        "protocol": { "kind": "rpc", "transport": "stdio-json-rpc" },
        "integration": { "kind": "specialized-native", "adapter": "specialized" },
        "trust": { "level": "first-party", "publisher": "Fixture" },
        "ownership": { "harness": "runtime", "credentials": ["runtime"], "models": "runtime", "billing": ["runtime"], "session": "runtime" }
    })
}
fn ready(id: &str) -> Value {
    json!({ "runtimeId": id, "status": "ready", "code": "READY", "executablePath": format!("/{id}") })
}
fn definition(
    id: &str,
    priority: u32,
    discovery: Rc<dyn RuntimeDiscovery>,
    adapter: Rc<Adapter>,
) -> RuntimeDefinition {
    RuntimeDefinition {
        manifest: manifest(id, priority),
        discovery,
        create_adapter: Rc::new(move |_| Ok(adapter.clone() as Rc<dyn AgentRuntimeAdapter>)),
        dispose: None,
    }
}
fn resolver(registry: &AgentRuntimeRegistry) -> RuntimeResolutionCoordinator {
    RuntimeResolutionCoordinator::new(registry.clone(), AgentProcessSupervisor::new(None), None)
}
async fn wait_until(ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !ready() {
        assert!(Instant::now() < deadline, "native probe did not settle");
        tokio::task::yield_now().await;
    }
}

fn failed_cursor_probe() -> Value {
    json!({ "runtimeId": "cursor", "provider": "cursor", "status": "error", "code": "AUTHENTICATION_PROBE_FAILED", "version": "2026.08.1", "minimumVersion": null,
        "executablePath": "/tools/cursor-agent", "environment": {}, "inspectionFallback": "runtime-handshake",
        "message": "Cursor status failed.", "diagnostic": "Cursor status probe ended with exit code 139." })
}
fn cursor_inspection() -> Value {
    json!({ "account": { "account": { "type": "cursor", "email": null, "planType": null }, "requiresOpenaiAuth": false },
        "providers": [], "models": [{ "id": "cursor/auto", "model": "cursor/auto", "displayName": "Auto", "description": "Cursor automatic model", "isDefault": true }],
        "modes": [], "commands": [], "capabilities": {}, "warnings": [] })
}
fn cursor_registry(adapter: Rc<Adapter>) -> AgentRuntimeRegistry {
    let discovery = Probe::new(|_, _| Box::pin(async { Ok(failed_cursor_probe()) }));
    AgentRuntimeRegistry::new(
        vec![definition("cursor", 1, discovery, adapter)],
        None,
        None,
    )
    .unwrap()
}

#[test]
fn every_native_adapter_implements_its_advertised_operations_and_history_contract() {
    crate::install();
    use crate::agent::runtime::agent_session_history_port::assert_agent_session_history_capabilities;
    use crate::agent::contract::runtime_schema::assert_agent_runtime_capabilities;
    use crate::agent::protocols::acp::acp_runtime_adapter::{
        AcpAdapterOptions, AcpRuntimeAdapter, BASE_ACP_CAPABILITIES,
    };
    use crate::agent::protocols::pi_rpc::pi_rpc_runtime_adapter::{
        PI_CAPABILITIES, PiAdapterOptions,
    };
    use crate::agent::runtimes::claude::claude_agent_sdk_adapter::{
        CLAUDE_CAPABILITIES, ClaudeAdapterOptions, ClaudeAgentSdkAdapter,
    };
    use crate::agent::runtimes::codex::codex_app_server_adapter::{
        CODEX_CAPABILITIES, CodexAdapterOptions, CodexAppServerAdapter,
    };
    use crate::agent::runtimes::cursor::cursor_acp_adapter::cursor_acp_adapter;
    use crate::agent::runtimes::pi::pi_rpc_adapter::pi_rpc_adapter;
    run_local(async {
        let readiness = json!({ "executablePath": "/tools/fixture", "environment": {} });
        let codex = CodexAppServerAdapter::new(CodexAdapterOptions {
            executable_path: "/tools/codex".into(),
            environment: Some(json!({})),
            workspace_root: "/workspace".into(),
            app_version: "test".into(),
            spawner: None,
            connection_factory: None,
            on_event: Rc::new(|_| {}),
            on_exit: Rc::new(|_| {}),
            on_session_persisted: None,
            standby: None,
            fast_model_list_timeout_ms: None,
        });
        let claude =
            ClaudeAgentSdkAdapter::new(ClaudeAdapterOptions::new(readiness.clone(), "/workspace"));
        let acp = AcpRuntimeAdapter::new(AcpAdapterOptions::new(
            readiness.clone(),
            "/workspace",
            json!({ "id": "opencode-acp", "displayName": "OpenCode" }),
        ))
        .unwrap();
        let cursor = cursor_acp_adapter(AcpAdapterOptions::new(
            json!({ "executablePath": "/tools/cursor-agent", "environment": {} }),
            "/workspace",
            json!({ "id": "cursor", "displayName": "Cursor" }),
        ))
        .unwrap();
        let pi = pi_rpc_adapter(PiAdapterOptions::new(
            readiness,
            "/workspace",
            json!({ "id": "pi", "displayName": "Pi" }),
            "default".into(),
        ))
        .unwrap();
        let mut acp_caps = BASE_ACP_CAPABILITIES.clone();
        acp_caps["revision"] = json!("opencode-acp:1");
        acp_caps["protocol"] = json!({ "name": "acp", "version": 1 });
        let mut cursor_caps = acp_caps.clone();
        cursor_caps["structuredQuestions"] = json!(true);
        cursor_caps["revision"] = json!("cursor-acp:1");
        let adapters: Vec<(&str, &dyn AgentRuntimeAdapter, &Value)> = vec![
            ("codex", &codex, &CODEX_CAPABILITIES),
            ("claude", &claude, &CLAUDE_CAPABILITIES),
            ("opencode-acp", &acp, &acp_caps),
            ("cursor", &cursor, &cursor_caps),
            ("pi", &pi, &PI_CAPABILITIES),
        ];
        for (id, adapter, capabilities) in adapters {
            let normalized = assert_agent_runtime_capabilities(
                |method| adapter.implements(method),
                capabilities,
                id,
            )
            .unwrap();
            assert_agent_session_history_capabilities(adapter, &normalized, id).unwrap();
            assert!(!normalized["revision"].as_str().unwrap().is_empty());
            assert!(!normalized["protocol"]["name"].as_str().unwrap().is_empty());
            adapter.dispose().await.unwrap();
        }
        assert_eq!(
            PI_CAPABILITIES["history"],
            json!({ "discovery": "unsupported", "exactOpen": "supported", "hydration": "snapshot" })
        );
    });
}

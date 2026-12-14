//! `tests/integration/agent/sessions/electron.agent-production-composition.test.mjs`:
//! the engine's runtime registry over the installed built-in products.
use super::super::DEFAULT_AGENT_RUNTIME_ID;
use crate::agent::host::create_agent_runtime_host::{
    DefaultRuntimeHostOptions, create_default_agent_runtime_host as engine_runtime_host,
};
use crate::agent::runtime::agent_runtime_registry::AgentRuntimeHost;
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::application::tests_support::run_local;
use crate::agent::runtime::agent_runtime_registry::RuntimeDiscovery;
use crate::agent::runtime::tasks::CancelSignal;
use core::prelude::v1::test;
use futures_util::future::LocalBoxFuture;
use serde_json::{Value, json};
use std::rc::Rc;

struct Fixed(Value);

impl RuntimeDiscovery for Fixed {
    fn discover(
        &self,
        _refresh: bool,
        _signal: CancelSignal,
    ) -> LocalBoxFuture<'static, AgentResult<Value>> {
        let readiness = self.0.clone();
        Box::pin(async move { Ok(readiness) })
    }
}

struct Broken;

impl RuntimeDiscovery for Broken {
    fn discover(
        &self,
        _refresh: bool,
        _signal: CancelSignal,
    ) -> LocalBoxFuture<'static, AgentResult<Value>> {
        Box::pin(async { Err(AgentError::new("cursor discovery failed")) })
    }
}

fn create_default_agent_runtime_host(
    options: DefaultRuntimeHostOptions,
) -> AgentResult<AgentRuntimeHost> {
    super::super::install();
    engine_runtime_host(options)
}

fn readiness(runtime_id: &str, status: &str) -> Rc<dyn RuntimeDiscovery> {
    let code = match status {
        "ready" => "READY",
        "not-installed" => "RUNTIME_NOT_INSTALLED",
        "protocol-unavailable" => "PROTOCOL_UNAVAILABLE",
        _ => "RUNTIME_DISCOVERY_FAILED",
    };
    let ready = status == "ready";
    Rc::new(Fixed(json!({
        "runtimeId": runtime_id,
        "provider": runtime_id,
        "status": status,
        "code": code,
        "version": if ready { Value::from("1.0.0") } else { Value::Null },
        "minimumVersion": null,
        "executablePath": if ready { Value::from(format!("/{runtime_id}")) } else { Value::Null },
        "environment": {},
        "message": status,
    })))
}

fn production_host(
    statuses: &[(&str, &str)],
    cursor: Option<Rc<dyn RuntimeDiscovery>>,
) -> DefaultRuntimeHostOptions {
    let of = |id: &str| {
        statuses
            .iter()
            .find(|(runtime, _)| *runtime == id)
            .map(|(runtime, status)| readiness(runtime, status))
    };
    let mut options = DefaultRuntimeHostOptions::default();
    for id in [
        "codex",
        "claude",
        "opencode-native",
        "pi",
        "workbuddy-china",
        "workbuddy-international",
        "hermes",
        "puppyone-agent",
    ] {
        if let Some(discovery) = of(id) {
            options = options.with_discovery(id, discovery);
        }
    }
    if let Some(discovery) = cursor.or_else(|| of("cursor")) {
        options = options.with_discovery("cursor", discovery);
    }
    options
}

#[test]
fn registers_independent_native_backends_and_never_silently_replaces_an_explicit_selection() {
    run_local(async {
        let host = create_default_agent_runtime_host(production_host(
            &[
                ("codex", "ready"),
                ("claude", "ready"),
                ("opencode-native", "not-installed"),
                ("pi", "ready"),
                ("cursor", "protocol-unavailable"),
                ("workbuddy-china", "ready"),
                ("workbuddy-international", "ready"),
                ("hermes", "ready"),
                ("puppyone-agent", "ready"),
            ],
            None,
        ))
        .unwrap();
        let catalog = host.discover(false, None).await;
        let all: Vec<String> = host
            .descriptors()
            .iter()
            .map(|d| d["id"].as_str().unwrap().to_string())
            .collect();
        // Every built-in data-defined ACP product joins; the products with
        // code keep their order around them.
        let data: Vec<&str> = po_contracts::acp_agents::builtin_acp_agents()
            .iter()
            .map(|agent| agent.id)
            .collect();
        assert!(data.iter().all(|id| all.iter().any(|seen| seen == id)));
        let ids: Vec<&String> = all.iter().filter(|id| !data.contains(&id.as_str())).collect();
        assert_eq!(
            ids,
            [
                "puppyone-agent",
                "codex",
                "claude",
                "opencode-native",
                "cursor",
                "hermes",
                "pi",
                "workbuddy-china",
                "workbuddy-international",
            ]
        );
        assert_eq!(DEFAULT_AGENT_RUNTIME_ID, "codex");
        assert!(
            catalog
                .iter()
                .any(|entry| entry.descriptor["id"] == DEFAULT_AGENT_RUNTIME_ID)
        );
        assert_eq!(
            host.require("claude").unwrap().descriptor["displayName"],
            "Claude Agent"
        );
        let manifests: Vec<Value> = host
            .manifests()
            .iter()
            .filter(|m| !data.contains(&m["id"].as_str().unwrap_or_default()))
            .map(|m| {
                json!([
                    m["id"],
                    m["integration"]["kind"],
                    m["protocol"]["kind"],
                    m["trust"]["level"]
                ])
            })
            .collect();
        assert_eq!(
            manifests,
            [
                json!([
                    "puppyone-agent",
                    "managed-harness",
                    "rpc",
                    "bundled-verified"
                ]),
                json!(["codex", "specialized-native", "app-server", "first-party"]),
                json!(["claude", "specialized-native", "agent-sdk", "first-party"]),
                json!(["opencode-native", "native-protocol", "acp", "first-party"]),
                json!(["cursor", "native-protocol", "acp", "first-party"]),
                json!(["hermes", "native-protocol", "acp", "first-party"]),
                json!(["pi", "specialized-native", "rpc", "first-party"]),
                json!(["workbuddy-china", "native-protocol", "acp", "first-party"]),
                json!([
                    "workbuddy-international",
                    "native-protocol",
                    "acp",
                    "first-party"
                ]),
            ]
        );
        let built_in = host.require("puppyone-agent").unwrap();
        assert_eq!(built_in.descriptor["displayName"], "Built-in Agent");
        assert_eq!(built_in.descriptor["iconKey"], "built-in-agent");
        host.dispose().await.unwrap();
    });
}

#[test]
fn isolates_discovery_failure_to_the_backend_that_failed() {
    run_local(async {
        let host = create_default_agent_runtime_host(production_host(
            &[
                ("codex", "ready"),
                ("claude", "not-installed"),
                ("opencode-native", "not-installed"),
                ("pi", "not-installed"),
                ("workbuddy-china", "not-installed"),
                ("workbuddy-international", "not-installed"),
                ("hermes", "not-installed"),
                ("puppyone-agent", "ready"),
            ],
            Some(Rc::new(Broken)),
        ))
        .unwrap();
        let catalog = host.discover(false, None).await;
        let readiness = |id: &str| {
            catalog
                .iter()
                .find(|entry| entry.descriptor["id"] == id)
                .unwrap()
                .readiness
                .clone()
        };
        assert_eq!(readiness("cursor")["status"], "error");
        assert_eq!(readiness("codex")["status"], "ready");
        host.dispose().await.unwrap();
    });
}

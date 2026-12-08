//! Copilot policy and profile around [`AcpRuntimeAdapter`].
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::protocols::acp::acp_runtime_adapter::{AcpAdapterOptions, AcpRuntimeAdapter};
use crate::agent::runtime::agent_runtime_manifest::{
    define_agent_runtime_manifest, runtime_descriptor_from_manifest,
};
use serde_json::{Value, json};
use std::rc::Rc;
use std::sync::LazyLock;

/// `COPILOT_RUNTIME_MANIFEST`.
pub static COPILOT_RUNTIME_MANIFEST: LazyLock<Value> = LazyLock::new(|| {
    define_agent_runtime_manifest(&json!({
        "id": "github-copilot",
        "displayName": "GitHub Copilot",
        "description": "The member's GitHub Copilot CLI, signed in with their own GitHub account.",
        "iconKey": "github-copilot",
        "priority": 40,
        "execution": {
            "kind": "local-process",
            "distribution": "managed-download",
            "controller": "bundled-adapter",
        },
        "protocol": { "kind": "acp", "transport": "stdio-json-rpc" },
        "integration": { "kind": "native-protocol", "adapter": "generic-acp" },
        "trust": { "level": "first-party", "publisher": "GitHub" },
        "ownership": {
            "harness": "runtime",
            "credentials": ["user-provider"],
            "models": "runtime",
            "billing": ["user-provider"],
            "session": "runtime",
        },
    }))
    .expect("the Copilot runtime manifest is valid")
});

/// `COPILOT_RUNTIME_DESCRIPTOR`.
pub static COPILOT_RUNTIME_DESCRIPTOR: LazyLock<Value> = LazyLock::new(|| {
    runtime_descriptor_from_manifest(&COPILOT_RUNTIME_MANIFEST)
        .expect("the Copilot runtime descriptor is valid")
});

/// Copilot's ACP server: `copilot --acp` on stdio. The CLI is already signed
/// in (the token lives in the VM's `~/.copilot`), so no ACP `authenticate`
/// call is made; a signed-out CLI answers `session/new` with -32000.
pub fn copilot_acp_adapter(mut options: AcpAdapterOptions) -> AgentResult<AcpRuntimeAdapter> {
    if !options.runtime_descriptor.is_object() {
        options.runtime_descriptor = COPILOT_RUNTIME_DESCRIPTOR.clone();
    }
    options.account_type = Some("github-copilot".into());
    options.created_title = Some("New Copilot session".into());
    options.resumed_title = Some("Copilot session".into());
    options.process_args = Some(Rc::new(|_, _, _| vec!["--acp".into()]));
    options.event_source = Some("copilot-acp".into());
    options.embedded_text = true;
    AcpRuntimeAdapter::new(options)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn manifest_describes_a_user_billed_acp_runtime() {
        let descriptor = &*COPILOT_RUNTIME_DESCRIPTOR;
        assert!(descriptor.is_object());
        assert_eq!(COPILOT_RUNTIME_MANIFEST["iconKey"], "github-copilot");
        assert_eq!(COPILOT_RUNTIME_MANIFEST["protocol"]["kind"], "acp");
        assert_eq!(
            COPILOT_RUNTIME_MANIFEST["ownership"]["billing"],
            json!(["user-provider"])
        );
    }
}

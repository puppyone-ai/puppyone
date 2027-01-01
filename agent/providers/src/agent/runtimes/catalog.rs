//! The built-in Agent products: the one list that names them.
//!
//! Each product keeps everything about itself in `agent/runtimes/<product>/`
//! and exports it as one [`ProviderBundle`]. This file lists the bundles and
//! installs them into the engine's registries ([`install`]); every
//! per-layer list is derived from them there. Adding a product with code is
//! its folder plus one line in [`builtin_bundles`]; adding a plain ACP
//! product is a directory of data under `assets/agents/acp/` (no code).
use crate::agent::bootstrap::provider_registry::{BuiltinProviders, install_builtin_providers};
use crate::agent::runtime::provider_bundle::ProviderBundle;
use crate::agent::runtimes::{
    claude, codex, copilot, cursor, hermes, opencode_native, pi, puppyone_agent, workbuddy,
};

/// The runtime a session runs when it names none
/// (`DEFAULT_AGENT_RUNTIME_ID`).
pub const DEFAULT_AGENT_RUNTIME_ID: &str = codex::spec::CANONICAL_ID;

/// Every built-in product, in catalog order: the products with code, then
/// the data-defined ACP products shipped in `assets/agents/acp/`.
pub fn builtin_bundles() -> Vec<ProviderBundle> {
    let mut bundles = vec![
        puppyone_agent::bundle::bundle(),
        codex::bundle::bundle(),
        claude::bundle::bundle(),
        opencode_native::bundle::bundle(),
        pi::bundle::bundle(),
        copilot::bundle::bundle(),
        cursor::bundle::bundle(),
        hermes::bundle::bundle(),
        workbuddy::bundle::bundle(),
    ];
    bundles.extend(crate::agent::runtimes::acp_registry::builtin_bundles());
    bundles
}

/// Installs the built-in products into the engine's registries (once; later
/// calls do nothing). Every composition root calls it before it reads a
/// product list or starts the engine.
pub fn install() {
    install_builtin_providers(BuiltinProviders {
        bundles: builtin_bundles,
        default_runtime_id: DEFAULT_AGENT_RUNTIME_ID,
        legacy_hooks,
    });
}

fn legacy_hooks() {
    // Session journal v1 predated runtime selection: its records ran on Codex.
    // Before ADR-005, `opencode` meant PuppyOne's managed product runtime;
    // user-owned OpenCode sessions carry the distinct `opencode-native` id and
    // never pass through this rename.
    crate::agent::storage::legacy_session_format::register_legacy_runtime_ids(
        codex::spec::CANONICAL_ID,
        &[("opencode", puppyone_agent::spec::CANONICAL_ID)],
    );
    crate::agent::storage::legacy_session_format::register_legacy_channel_resolver(
        workbuddy::spec::CANONICAL_ID,
        workbuddy::workbuddy_channels::WORKBUDDY_INTERNATIONAL_CHANNEL.id,
        |source_scope_id, requested_runtime_id, environment, home| {
            workbuddy::workbuddy_history_source::legacy_work_buddy_runtime_id_for_source_scope(
                source_scope_id,
                environment,
                home,
            )
            .or_else(|| match requested_runtime_id {
                Some(id) if id == workbuddy::workbuddy_channels::WORKBUDDY_CHINA_CHANNEL.id => {
                    Some(workbuddy::workbuddy_channels::WORKBUDDY_CHINA_CHANNEL.id)
                }
                Some(id)
                    if id == workbuddy::workbuddy_channels::WORKBUDDY_INTERNATIONAL_CHANNEL.id =>
                {
                    Some(workbuddy::workbuddy_channels::WORKBUDDY_INTERNATIONAL_CHANNEL.id)
                }
                _ => None,
            })
            .unwrap_or(workbuddy::workbuddy_channels::WORKBUDDY_INTERNATIONAL_CHANNEL.id)
            .to_string()
        },
    );
    // A host Agent session whose request names no provider runs Pi.
    po_transport::protocol::install_default_agent_launcher(pi::spec::CANONICAL_ID);
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/unit/po_providers/runtimes/catalog_tests.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/integration/po_providers/runtimes/catalog_installations.rs"]
mod integration_tests;

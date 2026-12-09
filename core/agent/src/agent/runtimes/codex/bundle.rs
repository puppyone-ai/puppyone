//! Codex, whole.
use super::codex_discovery::{CodexDiscoveryOptions, create_codex_discovery};
use super::codex_identity::CODEX_RUNTIME_MANIFEST;
use super::codex_runtime_definition::create_codex_runtime_definition_with_standby;
use super::codex_standby::CodexStandbyPool;
use super::{codex_tool, hooks, installation, setup, spec};
use crate::agent::runtime::provider_bundle::{
    ProviderBundle, ProviderRuntimes, RuntimeBuildContext,
};
use std::rc::Rc;

pub fn bundle() -> ProviderBundle {
    ProviderBundle {
        installations: vec![installation::codex_installation_definition()],
        local_agents: vec![installation::LOCAL_AGENT],
        local_tools: vec![codex_tool::codex_local_tool()],
        setup_routes: vec![setup::ROUTE],
        activity_adapters: vec![hooks::ACTIVITY],
        hook_registrations: vec![hooks::REGISTRATION],
        runtimes: Some(Rc::new(runtimes)),
        ..ProviderBundle::new(spec::provider_spec())
    }
}

fn runtimes(context: &RuntimeBuildContext) -> ProviderRuntimes {
    let discovery = context.discovery(&CODEX_RUNTIME_MANIFEST, || {
        Rc::new(create_codex_discovery(
            CodexDiscoveryOptions {
                read_environment: Some(context.read_environment.clone()),
                ..Default::default()
            },
            None,
        ))
    });
    let model_cache = context.user_data_path.as_deref().map(|root| {
        std::path::PathBuf::from(root)
            .join("agent-runtime")
            .join("codex-models-cache.json")
    });
    let standby = CodexStandbyPool::new(model_cache);
    let definition = create_codex_runtime_definition_with_standby(
        context.app_version(),
        Some(discovery),
        None,
        Some(standby.clone()),
    );
    ProviderRuntimes {
        definitions: vec![definition],
        on_refresh: Some(Rc::new(move || standby.evict_all())),
    }
}

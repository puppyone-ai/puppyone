//! The user's own OpenCode, whole.
use super::opencode_native_discovery::{OpenCodeDiscoveryOptions, create_user_open_code_discovery};
use super::opencode_native_runtime_definition::OPENCODE_NATIVE_RUNTIME_MANIFEST;
use super::opencode_native_runtime_definition::create_open_code_native_runtime_definition;
use super::{hooks, installation, opencode_tool, setup, spec};
use crate::agent::runtime::provider_bundle::{
    ProviderBundle, ProviderRuntimes, RuntimeBuildContext,
};
use std::rc::Rc;

pub fn bundle() -> ProviderBundle {
    ProviderBundle {
        installations: vec![installation::opencode_installation_definition()],
        local_agents: vec![installation::LOCAL_AGENT],
        local_tools: vec![opencode_tool::opencode_local_tool()],
        setup_routes: vec![setup::ROUTE],
        activity_adapters: vec![hooks::ACTIVITY],
        hook_registrations: vec![hooks::REGISTRATION],
        runtimes: Some(Rc::new(runtimes)),
        ..ProviderBundle::new(spec::provider_spec())
    }
}

fn runtimes(context: &RuntimeBuildContext) -> ProviderRuntimes {
    let discovery = context.discovery(&OPENCODE_NATIVE_RUNTIME_MANIFEST, || {
        Rc::new(create_user_open_code_discovery(
            OpenCodeDiscoveryOptions {
                read_environment: Some(context.read_environment.clone()),
                ..Default::default()
            },
            None,
        ))
    });
    ProviderRuntimes::of(vec![create_open_code_native_runtime_definition(
        Some(discovery),
        context.logger.clone(),
        context.app_version(),
    )])
}

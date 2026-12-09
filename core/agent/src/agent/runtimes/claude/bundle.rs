//! Claude Code, whole.
use super::claude_discovery::{ClaudeDiscoveryOptions, create_claude_discovery, default_sdk_loader};
use super::claude_identity::CLAUDE_RUNTIME_MANIFEST;
use super::claude_runtime_definition::{
    ClaudeRuntimeDefinitionOptions, create_claude_runtime_definition,
};
use super::{claude_tool, hooks, installation, setup, spec};
use crate::agent::runtime::provider_bundle::{
    ProviderBundle, ProviderRuntimes, RuntimeBuildContext,
};
use std::rc::Rc;

pub fn bundle() -> ProviderBundle {
    ProviderBundle {
        installations: vec![installation::claude_installation_definition()],
        local_agents: vec![installation::LOCAL_AGENT],
        local_tools: vec![claude_tool::claude_local_tool()],
        setup_routes: vec![setup::ROUTE],
        activity_adapters: vec![hooks::ACTIVITY],
        hook_registrations: vec![hooks::REGISTRATION],
        runtimes: Some(Rc::new(runtimes)),
        ..ProviderBundle::new(spec::provider_spec())
    }
}

fn runtimes(context: &RuntimeBuildContext) -> ProviderRuntimes {
    let discovery = context.discovery(&CLAUDE_RUNTIME_MANIFEST, || {
        Rc::new(create_claude_discovery(
            ClaudeDiscoveryOptions {
                read_environment: Some(context.read_environment.clone()),
                sdk_loader: Some(default_sdk_loader()),
                ..Default::default()
            },
            None,
        ))
    });
    ProviderRuntimes::of(vec![create_claude_runtime_definition(
        ClaudeRuntimeDefinitionOptions {
            app_version: context.app_version.clone(),
            discovery: Some(discovery),
            logger: context.logger.clone(),
            ..Default::default()
        },
    )])
}

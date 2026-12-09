//! Cursor, whole.
use super::cursor_discovery::{CursorDiscoveryOptions, create_cursor_discovery};
use super::cursor_identity::CURSOR_RUNTIME_MANIFEST;
use super::cursor_runtime_definition::create_cursor_runtime_definition_with_standby;
use super::{cursor_tool, hooks, installation, setup, spec};
use crate::agent::runtime::provider_bundle::{
    ProviderBundle, ProviderRuntimes, RuntimeBuildContext,
};
use std::rc::Rc;

pub fn bundle() -> ProviderBundle {
    ProviderBundle {
        installations: vec![installation::cursor_installation_definition()],
        local_agents: vec![installation::LOCAL_AGENT],
        local_tools: vec![cursor_tool::cursor_local_tool()],
        setup_routes: vec![setup::ROUTE],
        activity_adapters: vec![hooks::ACTIVITY],
        hook_registrations: vec![hooks::REGISTRATION],
        runtimes: Some(Rc::new(runtimes)),
        ..ProviderBundle::new(spec::provider_spec())
    }
}

fn runtimes(context: &RuntimeBuildContext) -> ProviderRuntimes {
    let discovery = context.discovery(&CURSOR_RUNTIME_MANIFEST, || {
        Rc::new(create_cursor_discovery(
            CursorDiscoveryOptions {
                read_environment: Some(context.read_environment.clone()),
                ..Default::default()
            },
            None,
        ))
    });
    ProviderRuntimes::of(vec![create_cursor_runtime_definition_with_standby(
        Some(discovery),
        context.logger.clone(),
        context.app_version(),
        Some(context.acp_standby.clone()),
    )])
}

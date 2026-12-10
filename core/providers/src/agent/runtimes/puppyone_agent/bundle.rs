//! The Built-in Agent, whole.
use super::puppyone_agent_identity::PUPPYONE_AGENT_RUNTIME_MANIFEST;
use super::puppyone_agent_runtime_definition::{
    PuppyOneRuntimeDefinitionOptions, create_puppyone_agent_runtime_definition,
};
use super::spec;
use crate::agent::runtime::provider_bundle::{
    ProviderBundle, ProviderRuntimes, RuntimeBuildContext,
};
use std::rc::Rc;

pub fn bundle() -> ProviderBundle {
    ProviderBundle {
        runtimes: Some(Rc::new(runtimes)),
        ..ProviderBundle::new(spec::provider_spec())
    }
}

fn runtimes(context: &RuntimeBuildContext) -> ProviderRuntimes {
    ProviderRuntimes::of(vec![create_puppyone_agent_runtime_definition(
        PuppyOneRuntimeDefinitionOptions {
            app_path: context.app_path.clone(),
            user_data_path: context.user_data_path.clone(),
            executable_path: context.executable_path.clone(),
            model_connection_port: context.model_connection_port.clone(),
            discovery: context.discovery_override(&PUPPYONE_AGENT_RUNTIME_MANIFEST),
            adapter_factory: None,
            spawner: context.kernel_spawner.clone(),
        },
    )])
}

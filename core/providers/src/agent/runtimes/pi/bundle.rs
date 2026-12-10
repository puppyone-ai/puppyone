//! Pi, whole.
use super::pi_discovery::{PiDiscoveryOptions, create_pi_discovery};
use super::pi_identity::PI_RUNTIME_MANIFEST;
use super::pi_runtime_definition::create_pi_runtime_definition;
use super::{hooks, installation, setup, spec};
use crate::agent::runtime::provider_bundle::{
    ProviderBundle, ProviderRuntimes, RuntimeBuildContext,
};
use std::rc::Rc;

pub fn bundle() -> ProviderBundle {
    ProviderBundle {
        installations: vec![installation::pi_installation_definition()],
        local_agents: vec![installation::LOCAL_AGENT],
        setup_routes: vec![setup::ROUTE],
        activity_adapters: vec![hooks::ACTIVITY],
        hook_registrations: vec![hooks::REGISTRATION],
        runtimes: Some(Rc::new(runtimes)),
        ..ProviderBundle::new(spec::provider_spec())
    }
}

fn runtimes(context: &RuntimeBuildContext) -> ProviderRuntimes {
    let discovery = context.discovery(&PI_RUNTIME_MANIFEST, || {
        Rc::new(create_pi_discovery(
            PiDiscoveryOptions {
                read_environment: Some(context.read_environment.clone()),
                ..Default::default()
            },
            None,
        ))
    });
    ProviderRuntimes::of(vec![create_pi_runtime_definition(Some(discovery))])
}

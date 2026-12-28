//! WorkBuddy (China and International channels), whole.
use super::workbuddy_channels::{
    WORKBUDDY_CHINA_CHANNEL, WORKBUDDY_INTERNATIONAL_CHANNEL, WorkBuddyChannel,
};
use super::workbuddy_discovery::{WorkBuddyDiscoveryOptions, create_work_buddy_discovery};
use super::workbuddy_identity::{
    WORKBUDDY_CHINA_RUNTIME_MANIFEST, WORKBUDDY_INTERNATIONAL_RUNTIME_MANIFEST,
};
use super::workbuddy_runtime_definition::create_work_buddy_runtime_definition_with_standby;
use super::{installation, setup, spec};
use crate::agent::runtime::agent_runtime_registry::RuntimeDefinition;
use crate::agent::runtime::provider_bundle::{
    ProviderBundle, ProviderRuntimes, RuntimeBuildContext,
};
use serde_json::Value;
use std::rc::Rc;

pub fn bundle() -> ProviderBundle {
    ProviderBundle {
        installations: vec![
            installation::work_buddy_china_installation_definition(),
            installation::work_buddy_international_installation_definition(),
        ],
        local_agents: vec![
            installation::CHINA_LOCAL_AGENT,
            installation::INTERNATIONAL_LOCAL_AGENT,
        ],
        setup_routes: vec![setup::CHINA_ROUTE, setup::INTERNATIONAL_ROUTE],
        runtimes: Some(Rc::new(runtimes)),
        ..ProviderBundle::new(spec::provider_spec())
    }
}

fn runtimes(context: &RuntimeBuildContext) -> ProviderRuntimes {
    ProviderRuntimes::of(vec![
        channel(context, WORKBUDDY_CHINA_CHANNEL, &WORKBUDDY_CHINA_RUNTIME_MANIFEST),
        channel(
            context,
            WORKBUDDY_INTERNATIONAL_CHANNEL,
            &WORKBUDDY_INTERNATIONAL_RUNTIME_MANIFEST,
        ),
    ])
}

fn channel(
    context: &RuntimeBuildContext,
    channel: WorkBuddyChannel,
    manifest: &Value,
) -> RuntimeDefinition {
    let discovery = context.discovery(manifest, || {
        Rc::new(create_work_buddy_discovery(
            channel,
            WorkBuddyDiscoveryOptions {
                read_environment: Some(context.read_environment.clone()),
                ..Default::default()
            },
            None,
        ))
    });
    create_work_buddy_runtime_definition_with_standby(
        channel,
        Some(discovery),
        context.logger.clone(),
        context.app_version(),
        Some(context.acp_standby.clone()),
    )
}

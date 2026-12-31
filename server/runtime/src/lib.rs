//! Shared process lifetime. The selected modules run under one profile lease.
mod app_session;
pub mod config;
pub mod enrollment;
pub mod file_keys;
pub mod connector;
pub mod control;
pub mod files;
pub mod git;
pub use po_transport::lines::Allow as CapabilityCheck;
pub mod process;
pub mod process_channel;
pub mod registry;
pub mod service;
pub mod ssh;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use po_server_ports::screen;
pub use po_transport::{access, agent_session, identity, profile::AVAILABLE, protocol, relay};
#[cfg(any(test, feature = "test-support"))]
use po_contracts::agent;


use config::{ServerConfig, KeyStorage, Records};
use file_keys::{FileKeys, key_dir};
use po_platform::platform;
use crate::{
    access::AgentAuthority,
    process::{ServerModules, ServerProcessOptions, keys},
};

/// Keep the identity and profile locked through startup, serving and drain.
pub fn start(
    config: &ServerConfig,
    modules: ServerModules,
    stop_on_signals: bool,
    serve: impl FnOnce(ServerProcessOptions, Option<uuid::Uuid>) -> i32,
) -> i32 {
    if !modules.valid() {
        eprintln!("Invalid Server module configuration.");
        return 2;
    }
    if modules.files.is_none()
        && (!config.gated
            || config.keys != KeyStorage::System
            || config.records != Records::Local
            || config.enrollment.is_some()
            || config.cli_manifest.is_some())
    {
        eprintln!(
            "A Server without Files requires a personal profile. Cloud enrollment and headless operation require Files."
        );
        return 2;
    }
    if !modules.agent_runtime && config.cli_manifest.is_some() {
        eprintln!("A managed Agent CLI manifest requires the Agent Runtime module.");
        return 2;
    }
    if stop_on_signals {
        platform::diagnostics::keep_logs_in(config.data_dir.join("logs"));
    }
    // Elect the sole process before opening records, the Agent engine, IPC
    // or the relay. A failed socket probe alone cannot arbitrate two starts.
    let _owner = match crate::process::claim_server(&config.data_dir) {
        Ok(Some(lock)) => lock,
        Ok(None) => return 0,
        Err(error) => {
            po_platform::diagnosticln!("Cannot lock the Server state: {error}");
            return 1;
        }
    };
    let agent_authority = authority(&config.records, config.gated && config.enrollment.is_none());
    let machine_id = if agent_authority == AgentAuthority::PersonalOwner {
        match platform::paths::local_machine_id(&config.data_dir) {
            Ok(id) => Some(id),
            Err(error) => {
                po_platform::diagnosticln!("Cannot identify the local Server profile: {error}");
                return 1;
            }
        }
    } else {
        None
    };
    let keys = match config.keys {
        KeyStorage::System => keys(),
        KeyStorage::Files => FileKeys::shared(key_dir(&config.data_dir)),
    };
    let enrollment = config.enrollment.clone().zip(config.deployment.clone());
    let started = enrollment.map(|(enrollment, api)| {
        Box::new(
            move |service: &std::sync::Arc<crate::service::ServerService>| {
                if service.sharing_available() {
                    self::enrollment::watch(service, api, enrollment);
                }
            },
        ) as crate::process::ServerStartedCallback
    });
    serve(
        ServerProcessOptions {
            modules,
            keys,
            deployment: config.deployment.clone(),
            gated: config.gated,
            agent_authority,
            stop_on_signals,
            channel1: None,
            gateways: None,
            started,
        },
        machine_id,
    )
}

/// Only a personal Desktop and the existing single-owner cloud runtime
/// accept owner turns. Headless local-record deployments remain guests.
/// The user certificate and folder ACL are verified by ServerSsh first.
pub fn authority(records: &Records, personal_desktop: bool) -> AgentAuthority {
    match records {
        Records::Cloud => AgentAuthority::CloudOwner,
        Records::Local if personal_desktop => AgentAuthority::PersonalOwner,
        Records::Local => AgentAuthority::Guest,
    }
}

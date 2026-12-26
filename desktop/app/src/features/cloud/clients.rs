//! The signed-in account's Cloud API clients, over the account's broker:
//! Project requests (the Homepage's rename and delete, the spaces) and
//! billing (Settings → Plan).
use crate::features::cloud::account;
use gpui::App;
use po_client::cloud_access::services::{self, Client};
use std::sync::Arc;

/// The signed-in account's Project requests.
pub fn services_client(cx: &App) -> Option<Client> {
    let (broker, binding) = account::broker_and_binding(cx)?;
    Some(Client::new(Arc::new(services::BrokerTransport {
        broker,
        binding,
        cancel: Default::default(),
    })))
}

/// The signed-in account's billing requests (Settings → Plan).
pub fn billing_client(cx: &App) -> Option<po_client::cloud_access::billing::Client> {
    let (broker, binding) = account::broker_and_binding(cx)?;
    Some(po_client::cloud_access::billing::Client::new(Arc::new(
        services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        },
    )))
}

/// The signed-in account's Project Agent requests (`agent-links` & `access/sessions`).
pub fn agents_client(cx: &App) -> Option<po_client::cloud_access::agents::Client> {
    let (broker, binding) = account::broker_and_binding(cx)?;
    Some(po_client::cloud_access::agents::Client::new(Arc::new(
        services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        },
    )))
}

/// The signed-in account's Cloud Agent Compute requests (`/workbench/personal-agent/*`).
pub fn personal_agent_client(
    cx: &App,
) -> Option<po_client::cloud_access::agent_compute_api::Client> {
    let (broker, binding) = account::broker_and_binding(cx)?;
    Some(po_client::cloud_access::agent_compute_api::Client::new(
        Arc::new(services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        }),
    ))
}

//! The signed-in account's Cloud API clients, over the account's broker:
//! Project requests (the Homepage's rename and delete, the spaces) and
//! billing (Settings → Plan).
use crate::features::cloud::account;
use crate::workspace::cloud::services::{self, Client};
use gpui::App;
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
pub fn billing_client(cx: &App) -> Option<crate::workspace::cloud::billing::Client> {
    let (broker, binding) = account::broker_and_binding(cx)?;
    Some(crate::workspace::cloud::billing::Client::new(Arc::new(
        services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        },
    )))
}

/// The signed-in account's Project Agent requests (`agent-links` & `access/sessions`).
pub fn agents_client(cx: &App) -> Option<crate::workspace::cloud::agents::Client> {
    let (broker, binding) = account::broker_and_binding(cx)?;
    Some(crate::workspace::cloud::agents::Client::new(Arc::new(
        services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        },
    )))
}

/// The signed-in account's Personal BYO Agent VM requests (`/workbench/personal-agent/*`).
#[allow(dead_code)]
pub fn personal_agent_client(
    cx: &App,
) -> Option<crate::workspace::cloud::personal_agent::Client> {
    let (broker, binding) = account::broker_and_binding(cx)?;
    Some(crate::workspace::cloud::personal_agent::Client::new(Arc::new(
        services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        },
    )))
}

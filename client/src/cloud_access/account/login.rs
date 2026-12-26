//! Pin long-lived Cloud and Server Access operations to the login that
//! authorized them. Refreshing tokens does not start a new login, signing in
//! again does, even when the account and deployment are unchanged.
use super::{Broker, Snapshot, model::Binding};
use tokio::sync::watch;

#[derive(Clone)]
pub struct LoginScope {
    binding: Binding,
    updates: watch::Receiver<Snapshot>,
}

impl LoginScope {
    /// For work created now, before it is queued on a worker.
    pub fn capture(broker: &Broker) -> Option<Self> {
        let updates = broker.subscribe();
        let binding = updates.borrow().account.as_ref()?.binding.clone();
        Some(Self { binding, updates })
    }

    /// Already admitted work must keep its original identity.
    pub(crate) fn pinned(broker: &Broker, binding: &Binding) -> Self {
        Self {
            binding: binding.clone(),
            updates: broker.subscribe(),
        }
    }

    pub fn binding(&self) -> &Binding {
        &self.binding
    }

    pub fn is_current(&self) -> bool {
        self.updates
            .borrow()
            .account
            .as_ref()
            .is_some_and(|a| a.binding == self.binding)
    }

    /// Checks the initial value as well, so a fast logout/login between
    /// capture and the first poll cannot be missed.
    pub async fn ended(&self) {
        let mut updates = self.updates.clone();
        let _ = updates
            .wait_for(|state| {
                state
                    .account
                    .as_ref()
                    .is_none_or(|a| a.binding != self.binding)
            })
            .await;
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/cloud_access/account/login.rs"]
mod unit_tests;

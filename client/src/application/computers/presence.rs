//! Automatic inbound access belongs to the local computer. No stage of
//! this handshake is a prerequisite for reading the owner's directory.
use crate::{cloud_access::account::model::Binding, server_access::local::LocalServerStatus};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct AutomaticAccess {
    enabled: bool,
    retry_at: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PresenceStep {
    Wait,
    Attach,
    Configure(String),
    Register,
}

/// Transient status for the settings view. Only the Server reports online.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ConnectionProgress {
    Connecting,
    RetryPending,
}

impl AutomaticAccess {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Stop only on an actual opt-out. Opening a controller with automatic
    /// access off must not dial the Server or change an existing manual share.
    pub fn set_enabled(&mut self, enabled: bool) -> bool {
        let changed = self.enabled != enabled;
        if changed {
            self.enabled = enabled;
            self.retry_now();
        }
        changed && !enabled
    }

    pub fn retry_now(&mut self) {
        self.retry_at = None;
    }

    pub fn back_off(&mut self, delay: Duration) {
        if self.enabled {
            self.retry_at = Some(Instant::now() + delay);
        }
    }

    pub fn next_step(
        &self,
        binding: &Binding,
        attached: bool,
        status: Option<&LocalServerStatus>,
    ) -> PresenceStep {
        if !self.enabled || self.retry_at.is_some_and(|date| Instant::now() < date) {
            return PresenceStep::Wait;
        }
        if !attached {
            return PresenceStep::Attach;
        }
        let api = binding.environment.api().trim_end_matches('/');
        let Some(status) = status.filter(|s| s.deployment.as_deref() == Some(api)) else {
            return PresenceStep::Configure(api.to_owned());
        };
        if status.reconnect_account.as_ref() == Some(&binding.user) || status.state == "outdated" {
            return PresenceStep::Wait;
        }
        // A cached registration alone does not mean the connector is running.
        // A paused Server, however, must stay paused until the owner resumes it.
        if status
            .registered
            .as_ref()
            .is_some_and(|o| o.account_id == binding.user)
            && (status.paused || (!status.home_pending && status.state != "off"))
        {
            return PresenceStep::Wait;
        }
        PresenceStep::Register
    }

    pub fn progress(
        &self,
        status: Option<&LocalServerStatus>,
        busy: bool,
    ) -> Option<ConnectionProgress> {
        if !self.enabled
            || status.is_some_and(|s| s.paused || !matches!(s.state.as_str(), "off" | ""))
        {
            return None;
        }
        if busy {
            Some(ConnectionProgress::Connecting)
        } else {
            self.retry_at.map(|_| ConnectionProgress::RetryPending)
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/application/computers/presence.rs"]
mod unit_tests;

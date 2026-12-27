//! Pin each job to the account, device and grants that admitted it. Neither
//! a late Server reply nor a delayed worker can borrow a replacement login.
use super::super::{StatusTransport, scope::Grants};
use crate::cloud_access::{
    account::{Broker, Cancellation, LoginScope},
    devices::status::{
        SessionStatusPayload, close_window_heartbeat, is_removed, renew_window_heartbeat,
        report_session_snapshot, report_session_status,
    },
};
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone)]
pub(super) struct Login {
    pub broker: Arc<Broker>,
    pub auth: LoginScope,
}

#[derive(Clone)]
pub(super) struct Publication {
    account: watch::Receiver<Option<Login>>,
    grants: watch::Receiver<Arc<Grants>>,
    login: Login,
    pub permissions: Arc<Grants>,
    pub device: String,
    pub cancel: Cancellation,
}

impl Publication {
    pub fn capture(
        account: &watch::Receiver<Option<Login>>,
        grants: &watch::Receiver<Arc<Grants>>,
    ) -> Option<Self> {
        let login = account.borrow().clone()?;
        let binding = login.auth.binding();
        if !login.auth.is_current() || is_removed(binding) {
            return None;
        }
        let permissions = grants.borrow().clone();
        let device = permissions
            .device_for(binding.environment.api(), &binding.user)?
            .to_owned();
        Some(Self {
            account: account.clone(),
            grants: grants.clone(),
            login,
            permissions,
            device,
            cancel: Cancellation::default(),
        })
    }

    pub fn current(&self) -> bool {
        matches!(self.account.has_changed(), Ok(false))
            && matches!(self.grants.has_changed(), Ok(false))
            && self.login.auth.is_current()
            && !is_removed(self.login.auth.binding())
    }

    pub async fn invalidated(&self) {
        let mut accounts = self.account.clone();
        let mut grants = self.grants.clone();
        tokio::select! {
            _ = accounts.changed() => {},
            _ = grants.changed() => {},
            _ = self.login.auth.ended() => {},
        }
    }

    fn check(&self, device: &str) -> Result<(), String> {
        if self.device == device && self.current() && !self.cancel.is_cancelled() {
            Ok(())
        } else {
            Err("Status authorization changed.".into())
        }
    }

    pub fn heartbeat(&self) {
        if self.check(&self.device).is_ok() {
            let _ = renew_window_heartbeat(
                &self.login.broker,
                self.login.auth.binding(),
                &self.device,
                30,
                &self.cancel,
            );
        }
    }

    /// Sent while retaining the exclusive lease and after outstanding requests
    /// have finished. The 30s expiration covers an ungraceful process exit.
    pub fn close(&self) {
        if self.current() {
            let _ = close_window_heartbeat(
                &self.login.broker,
                self.login.auth.binding(),
                &self.device,
                &Cancellation::default(),
            );
        }
    }
}

impl StatusTransport for Publication {
    fn send_status(&self, device_id: &str, payload: &SessionStatusPayload) -> Result<(), String> {
        self.check(device_id)?;
        report_session_status(
            &self.login.broker,
            self.login.auth.binding(),
            device_id,
            payload,
            &self.cancel,
        )
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
    }
    fn send_snapshot(
        &self,
        device_id: &str,
        complete: bool,
        sessions: &[SessionStatusPayload],
    ) -> Result<(), String> {
        self.check(device_id)?;
        report_session_snapshot(
            &self.login.broker,
            self.login.auth.binding(),
            device_id,
            complete,
            sessions,
            &self.cancel,
        )
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
    }
}

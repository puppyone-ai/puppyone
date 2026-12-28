//! One presence subscription per project and login. The optional endpoint's
//! compatibility policy is independent of window visibility and poll timers.
use crate::cloud_access::{
    account::{Broker, model::Binding},
    presence::{self, WorkbenchPresenceSnapshot as Snapshot},
    services::{self, BrokerTransport, Error},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone)]
pub struct ProjectPresence {
    project: String,
    login: Binding,
    presence: presence::Client,
    services: services::Client,
    legacy: Arc<AtomicBool>,
}

impl ProjectPresence {
    pub fn new(broker: Arc<Broker>, login: Binding, project: String) -> Self {
        let transport = Arc::new(BrokerTransport {
            broker,
            binding: login.clone(),
            cancel: Default::default(),
        });
        Self {
            login,
            project,
            presence: presence::Client::new(transport.clone()),
            services: services::Client::new(transport),
            legacy: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn login(&self) -> &Binding {
        &self.login
    }
    pub fn project(&self) -> &str {
        &self.project
    }

    pub fn leave(self) {
        if !self.legacy.load(Ordering::Relaxed) {
            let _ = self.presence.heartbeat(&self.project, None, true);
        }
    }

    pub fn refresh(
        &self,
        org: Option<&str>,
        path: Option<&str>,
        name: Option<&str>,
        email: Option<&str>,
    ) -> services::Result<Snapshot> {
        if !self.legacy.load(Ordering::Relaxed) {
            match self.presence.heartbeat(&self.project, path, false) {
                Ok(snapshot) => {
                    if (!snapshot.project_id.is_empty() && self.project != snapshot.project_id)
                        || org
                            .zip(snapshot.org_id.as_deref())
                            .is_some_and(|(a, b)| a != b)
                    {
                        return Err(Error::Invalid("presence target"));
                    }
                    return Ok(snapshot);
                }
                Err(error) if presence::Client::is_route_missing(&error) => {
                    self.legacy.store(true, Ordering::Relaxed);
                }
                Err(error) => return Err(error),
            }
        }
        let members = match org {
            Some(org) => self.services.members(org)?,
            None => Vec::new(),
        };
        Ok(presence::fallback_snapshot_with_name(
            &self.project,
            org,
            members,
            &self.login.user,
            name,
            email,
        ))
    }

    /// A transport failure may leave the last observation visible. A
    /// refusal withdraws it, and never implies a missing route.
    pub fn withdraw(error: &Error) -> bool {
        super::directory_refused(error.status_code()) || matches!(error, Error::Invalid(_))
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_client/application/account/presence.rs"]
mod integration_tests;

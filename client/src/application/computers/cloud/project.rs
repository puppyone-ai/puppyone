//! One project on one login. A project id can be reused after removal or
//! sign-in, so a completed operation also has to belong to its original lease.
use crate::cloud_access::{
    Prepared, Target,
    account::{Broker, Cancellation, Error, model::Binding},
    computers::sandbox::{
        CloudSandbox, SandboxError, SandboxSettings, SandboxTarget, fetch_project_sandbox,
        update_project_sandbox,
    },
    history, opening,
};
use std::sync::Arc;

#[derive(Clone)]
pub struct CloudProject {
    broker: Arc<Broker>,
    login: Binding,
    id: String,
    lease: Cancellation,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ComputerSetting {
    Stream,
    IsolatedAgents,
}

pub enum ScreenLookup {
    Inspect,
    Wake,
}

impl CloudProject {
    /// Use the binding captured by the invocation, never the login found
    /// later by a background worker. The lease may be a directory child.
    pub fn new(broker: Arc<Broker>, login: Binding, id: String, lease: Cancellation) -> Self {
        Self {
            broker,
            login,
            id,
            lease,
        }
    }

    pub fn matches(&self, login: &Binding, id: &str) -> bool {
        &self.login == login && self.id == id && self.current()
    }

    pub fn current(&self) -> bool {
        self.lease.check().is_ok() && self.broker.signed_in_binding().as_ref() == Some(&self.login)
    }

    pub fn retire(&self) {
        self.lease.cancel();
    }

    fn checked<T, E>(&self, stale: E, run: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        if !self.current() {
            return Err(stale);
        }
        let result = run();
        if self.current() { result } else { Err(stale) }
    }

    pub fn open(&self, report: impl FnMut(opening::Phase)) -> Result<Prepared, opening::Failure> {
        self.checked(opening::Failure::auth(Error::SessionChanged), || {
            opening::prepare(
                self.broker.clone(),
                self.login.clone(),
                Target::ProjectRoot {
                    project_id: self.id.clone(),
                },
                &self.lease,
                false,
                report,
            )
        })
    }

    /// Selection is passive. Only an explicit user wake can open a workspace.
    pub fn screen(&self, mode: ScreenLookup) -> Result<SandboxTarget, SandboxError> {
        if matches!(mode, ScreenLookup::Wake) {
            self.open(|_| {}).map_err(|failure| match failure.code {
                "workspace-hours-exhausted" => SandboxError::HoursExhausted,
                "workspace-plan-required" => SandboxError::PlanRequired,
                "workspace-billing-pending" | "workspace-start-conflict" => SandboxError::Busy,
                _ => SandboxError::Failed,
            })?;
        }
        self.checked(SandboxError::Failed, || {
            SandboxTarget::fetch(
                self.broker.clone(),
                self.login.clone(),
                self.id.clone(),
                &self.lease,
            )
        })
    }

    pub fn history_page(&self, cursor: Option<&str>) -> Result<history::History, history::Failure> {
        self.checked(history::Failure::Auth(Error::SessionChanged), || {
            history::read_page(&self.broker, &self.login, &self.lease, &self.id, cursor)
        })
    }

    /// A continuation is never displayed as a new first page. If the snapshot
    /// moved, fetch the current head once, including its labels and refs.
    pub fn history(
        &self,
        previous: Option<&history::History>,
    ) -> Result<history::History, history::Failure> {
        if let Some(history) = previous.filter(|h| h.more()) {
            match self.history_page(history.next_cursor.as_deref()) {
                Ok(page) => {
                    if let Ok(merged) = history::merge(history, page) {
                        return Ok(merged);
                    }
                }
                Err(error) if error.restarts() => {}
                Err(error) => return Err(error),
            }
        }
        self.history_page(None)
    }

    pub fn version(&self, id: &str) -> Result<history::Commit, history::Failure> {
        self.checked(history::Failure::Auth(Error::SessionChanged), || {
            history::read_detail(&self.broker, &self.login, &self.lease, &self.id, id)
        })
    }

    pub fn settings(&self) -> Result<ComputerSettings, SandboxError> {
        self.checked(SandboxError::Failed, || {
            let sandbox = fetch_project_sandbox(&self.broker, &self.login, &self.id, &self.lease)?;
            Ok(ComputerSettings {
                project: self.clone(),
                sandbox,
            })
        })
    }
}

/// A failed load never yields an editable default. Every confirmation stays
/// on the project which supplied the values shown to the person.
#[derive(Clone)]
pub struct ComputerSettings {
    project: CloudProject,
    sandbox: CloudSandbox,
}

impl ComputerSettings {
    pub fn value(&self) -> &CloudSandbox {
        &self.sandbox
    }

    pub fn update(&self, key: ComputerSetting, enabled: bool) -> Result<Self, SandboxError> {
        let project = &self.project;
        project.checked(SandboxError::Failed, || {
            let mut patch = SandboxSettings::default();
            match key {
                ComputerSetting::Stream => patch.screen_stream = Some(enabled),
                ComputerSetting::IsolatedAgents => patch.isolated_agent_sandboxes = Some(enabled),
            }
            let sandbox = update_project_sandbox(
                &project.broker,
                &project.login,
                &project.id,
                patch,
                &project.lease,
            )?;
            Ok(Self {
                project: project.clone(),
                sandbox,
            })
        })
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_client/application/computers/cloud/project.rs"]
mod integration_tests;

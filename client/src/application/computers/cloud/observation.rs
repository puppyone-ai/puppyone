//! Facts about the current user's personal Agent. File workspaces and screen
//! sessions have their own authority. Reading these facts never opens either.
use crate::cloud_access::{
    computers::PersonalAgentWorkbench,
    failure::{self, Described, Stage},
    opening::parse_deadline_millis,
    services::Error,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComputeStatus {
    #[default]
    Unknown,
    NotCreated,
    Running,
    Waking,
    Pausing,
    Asleep,
    Retained,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Observation {
    pub power: ComputeStatus,
    pub instance: Option<String>,
    pub host_instance: Option<String>,
    pub generation: Option<String>,
    pub operation_id: Option<String>,
    pub phase: Option<String>,
    pub deadline_ms: Option<i64>,
    /// A refusal or previous operation error, never a substitute for power.
    pub failure: Option<Described>,
}

impl Observation {
    pub fn inspect(result: &Result<Option<PersonalAgentWorkbench>, Error>) -> Self {
        let wb = match result {
            Ok(Some(wb)) => wb,
            Ok(None) => {
                return Self {
                    power: ComputeStatus::NotCreated,
                    ..Self::default()
                };
            }
            Err(error) => {
                return Self {
                    failure: Some(api_failure(error)),
                    ..Self::default()
                };
            }
        };
        let op = wb.operation.as_ref();
        let deadline_ms = op
            .and_then(|o| o.deadline.as_deref())
            .and_then(parse_deadline_millis);
        let expired = op.is_some_and(|o| o.pending)
            && deadline_ms.is_some_and(|d| d <= chrono::Utc::now().timestamp_millis());
        let failure = if expired {
            Some(operation_failure("workbench_start_timeout", Some(true)))
        } else {
            wb.operation_error()
                .map(|code| operation_failure(code, op.map(|o| o.retryable)))
        };
        let power = match wb.state.as_str() {
            "retained" | "cleanup_pending" => ComputeStatus::Retained,
            _ if expired => ComputeStatus::Unknown,
            "pausing" if failure.is_none() => ComputeStatus::Pausing,
            _ if wb.is_waking() => ComputeStatus::Waking,
            _ if wb.is_running() => ComputeStatus::Running,
            "paused" | "stopped" | "asleep" | "sleeping" => ComputeStatus::Asleep,
            _ => ComputeStatus::Unknown,
        };
        Self {
            power,
            instance: Some(wb.id.clone()),
            host_instance: wb.server_workbench_id.clone(),
            generation: wb.generation.clone(),
            operation_id: op.and_then(|o| o.id.clone()),
            phase: op.and_then(|o| o.phase.clone()),
            deadline_ms,
            failure,
        }
    }
}

pub(super) fn api_failure(err: &Error) -> Described {
    failure::describe(
        err.status_code(),
        err.code(),
        err.retryable(),
        Stage::Workspace,
    )
}

pub(super) fn operation_failure(code: &str, retryable: Option<bool>) -> Described {
    failure::describe(None, Some(code), retryable, Stage::Workspace)
}

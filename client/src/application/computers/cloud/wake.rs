//! Waking a person's cloud computer and formatting Cloud API wake errors.
//!
//! Everything here blocks; hosts call it off their UI thread.

use crate::cloud_access::computers::{Client, PersonalAgentWorkbench};
use crate::cloud_access::services::Error as ServiceError;
use crate::localization::t;
use std::time::{Duration, Instant};

/// How long the lifecycle waits between tries and for how long in all.
/// Tests run with [`Pace::FAST`]; the real waits are [`Pace::REAL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// Between retries of a request that failed for a moment (502–504).
    pub retry: Duration,
    /// Between status reads while the computer wakes.
    pub wake_poll: Duration,
    /// How long a wake may take.
    pub wake_timeout: Duration,
    /// How long a running cloud computer's Server may take to enroll and
    /// answer.
    pub server_wait: Duration,
}

impl Pace {
    pub const REAL: Self = Self {
        retry: Duration::from_secs(2),
        wake_poll: Duration::from_secs(2),
        wake_timeout: Duration::from_secs(180),
        server_wait: Duration::from_secs(120),
    };
    /// The same steps with millisecond waits, for scripted tests.
    pub const FAST: Self = Self {
        retry: Duration::from_millis(1),
        wake_poll: Duration::from_millis(10),
        server_wait: Duration::from_millis(300),
        ..Self::REAL
    };
}

impl Default for Pace {
    fn default() -> Self {
        Self::REAL
    }
}

#[derive(Debug)]
pub enum WakeError {
    Api(ServiceError),
    Operation(String),
    TimedOut {
        state: String,
        phase: Option<String>,
    },
}

impl WakeError {
    pub(super) fn description(&self) -> crate::cloud_access::failure::Described {
        match self {
            Self::Api(error) => super::observation::api_failure(error),
            Self::Operation(code) => super::observation::operation_failure(code, None),
            Self::TimedOut { .. } => super::observation::operation_failure("workbench_start_timeout", Some(true)),
        }
    }
}

fn refusal_message(code: &str) -> Option<String> {
    match code {
        "workspace-hours-exhausted"
        | "workspace-plan-required"
        | "workspace-billing-pending"
        | "workspace-billing-conflict"
        | "workspace-billing-unavailable"
        | "workspace-access-denied"
        | "workspace-start-timeout"
        | "workspace-recovery-required" => Some(t(&format!("cloud.message.{code}")).to_owned()),
        _ => None,
    }
}

pub fn format_wake_error(err: WakeError) -> String {
    if let Some(message) = refusal_message(err.description().code) {
        return message;
    }
    match err {
        WakeError::Api(api) => format_api_error(api),
        WakeError::Operation(code) => {
            crate::platform::diagnostics::note(
                "[agent-compute] wake operation error",
                &[("code", &code)],
            );
            t("cloud.agentCompute.error.startFailed").to_owned()
        }
        WakeError::TimedOut { state, phase } => {
            crate::platform::diagnostics::note(
                "[agent-compute] wake timed out",
                &[
                    ("state", &state),
                    ("phase", phase.as_deref().unwrap_or("-")),
                ],
            );
            t("cloud.agentCompute.error.startTimedOut").to_owned()
        }
    }
}

pub fn format_api_error(err: ServiceError) -> String {
    if let Some(message) = refusal_message(super::observation::api_failure(&err).code) {
        return message;
    }
    let raw = format!("{err:?}");
    let status_text = err
        .status_code()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "-".to_owned());
    crate::platform::diagnostics::note(
        "[agent-compute] api error",
        &[
            ("status", &status_text),
            ("code", err.code().unwrap_or("-")),
            ("stage", err.stage().unwrap_or("-")),
            ("request_id", err.request_id().unwrap_or("-")),
            ("error", &raw),
        ],
    );
    let key = match err {
        ServiceError::Status(401) | ServiceError::Detailed { status: 401, .. } => {
            "cloud.agentCompute.error.signInCloudFirst"
        }
        ServiceError::Detailed { status, code, .. } => match code {
            Some("personal_agent_connection_unavailable") => {
                "cloud.agentCompute.error.startingOrReconnecting"
            }
            Some("workbench_connection_unavailable" | "workbench_connection_timeout") => {
                "cloud.agentCompute.error.connectionInterrupted"
            }
            Some("workbench_preparing") => "cloud.agentCompute.error.restarting",
            Some(
                "personal_agent_thin_executor_unsupported"
                | "personal_agent_host_unsupported"
                | "workbench_desktop_image_unavailable",
            ) => "cloud.agentCompute.error.runtimeUpdating",
            Some("personal_agent_control_failed") => "cloud.agentCompute.error.commandFailed",
            Some("personal_agent_not_running" | "personal_agent_not_provisioned") => {
                "cloud.agentCompute.error.paused"
            }
            Some("personal_agent_ownership_mismatch") => "cloud.agentCompute.error.accessDenied",
            _ if status == 503 => "cloud.agentCompute.error.temporarilyUnavailable",
            _ => "cloud.agentCompute.error.requestFailed",
        },
        ServiceError::Status(503) | ServiceError::Unavailable => {
            "cloud.agentCompute.error.temporarilyUnavailable"
        }
        ServiceError::Status(_) => "cloud.agentCompute.error.requestFailed",
        ServiceError::Invalid(_) => "cloud.agentCompute.error.unexpectedResponse",
        ServiceError::Unknown => "cloud.agentCompute.error.unknownOutcome",
        ServiceError::BillingDisabled => "cloud.agentCompute.error.billingDisabled",
        ServiceError::ProjectLimitReached => "cloud.agentCompute.error.projectLimitReached",
    };
    t(key).to_owned()
}

fn wb_phase_tag(wb: &PersonalAgentWorkbench) -> String {
    wb.operation
        .as_ref()
        .and_then(|op| op.phase.as_deref())
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(wb.state.as_str())
        .to_owned()
}

pub(super) fn is_transient_open_error(err: &ServiceError) -> bool {
    if err.retryable() == Some(false) {
        return false;
    }
    matches!(err.status_code(), Some(502..=504)) || matches!(err, ServiceError::Unavailable)
}

fn log_personal_agent_error(event: &str, project_id: &str, err: &ServiceError) {
    let status = err
        .status_code()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "-".to_owned());
    let code = err.code().unwrap_or("-");
    let stage = err.stage().unwrap_or("-");
    let req_id = err.request_id().unwrap_or("-");
    let raw = format!("{err:?}");
    crate::platform::diagnostics::note(
        event,
        &[
            ("project", project_id),
            ("status", &status),
            ("code", code),
            ("stage", stage),
            ("request_id", req_id),
            ("error", &raw),
        ],
    );
}

/// Optional fields may be absent on earlier API versions. Once an identity is
/// known, an intervening partial response cannot reset it.
pub(super) fn same_computer(previous: &PersonalAgentWorkbench, next: &PersonalAgentWorkbench) -> bool {
    previous.id == next.id
        && !previous.id.trim().is_empty()
        // A queued open can still describe the retired instance. Acquisition
        // assigns the new generation only after the worker accepts the intent.
        && (previous.state == "retired" && previous.is_waking()
            || !matches!((&previous.generation, &next.generation), (Some(a), Some(b)) if a != b))
}

fn bound_deadline(until: Instant, wb: &PersonalAgentWorkbench) -> Instant {
    let Some(end) = wb.operation.as_ref()
        .filter(|op| op.pending)
        .and_then(|op| op.deadline.as_deref())
        .and_then(crate::cloud_access::opening::parse_deadline_millis)
    else {
        return until;
    };
    let left = end.saturating_sub(chrono::Utc::now().timestamp_millis()).max(0);
    let now = Instant::now();
    now + until.saturating_duration_since(now).min(Duration::from_millis(left as u64))
}

/// Opens the person's own computer and waits until it runs, telling
/// `on_phase` each step the Cloud reports.
pub fn open_and_wait_until_running_detailed(
    client: &Client,
    project_id: &str,
    pace: Pace,
    mut on_phase: impl FnMut(&str),
) -> std::result::Result<PersonalAgentWorkbench, WakeError> {
    let retry_backoff = pace.retry;
    let mut deadline = Instant::now() + pace.wake_timeout;

    on_phase("queued");
    let mut open_attempt = 0usize;
    let wb = loop {
        match client.open(project_id) {
            Ok(wb) => break wb,
            Err(err) if is_transient_open_error(&err) && open_attempt < 3 => {
                open_attempt += 1;
                log_personal_agent_error(
                    "[personal-agent] transient open error; retrying",
                    project_id,
                    &err,
                );
                on_phase("connecting");
                std::thread::sleep(retry_backoff);
            }
            Err(err) => {
                log_personal_agent_error("[personal-agent] open failed", project_id, &err);
                return Err(WakeError::Api(err));
            }
        }
    };
    if wb.id.trim().is_empty() {
        return Err(WakeError::Api(ServiceError::Invalid("personal agent identity")));
    }
    if wb.is_running() && wb.operation_error().is_none() {
        on_phase("discovering");
        return Ok(wb);
    }
    if let Some(error) = wb.operation_error() {
        crate::platform::diagnostics::note(
            "[personal-agent] open operation failed",
            &[
                ("project", project_id),
                ("state", &wb.state),
                ("error", error),
            ],
        );
        return Err(WakeError::Operation(error.to_owned()));
    }
    on_phase(&wb_phase_tag(&wb));
    let mut latest = wb;
    while latest.is_waking() {
        deadline = bound_deadline(deadline, &latest);
        std::thread::sleep(pace.wake_poll.min(deadline.saturating_duration_since(Instant::now())));
        if Instant::now() >= deadline {
            break;
        }
        match client.status(project_id) {
            Ok(Some(mut next)) => {
                if !same_computer(&latest, &next) {
                    return Err(WakeError::Operation("workbench_replaced".to_owned()));
                }
                if next.generation.is_none() && latest.state != "retired" {
                    next.generation.clone_from(&latest.generation);
                }
                if let Some(error) = next.operation_error() {
                    crate::platform::diagnostics::note(
                        "[personal-agent] wake operation failed",
                        &[
                            ("project", project_id),
                            ("state", &next.state),
                            ("error", error),
                        ],
                    );
                    return Err(WakeError::Operation(error.to_owned()));
                }
                if next.is_running() {
                    on_phase("discovering");
                    return Ok(next);
                }
                on_phase(&wb_phase_tag(&next));
                latest = next;
            }
            Ok(None) => return Err(WakeError::Operation("workbench_not_found".to_owned())),
            Err(err) if is_transient_open_error(&err) => {
                crate::platform::diagnostics::note(
                    "[personal-agent] transient status error while waking; continuing poll",
                    &[("project", project_id), ("error", &format!("{err:?}"))],
                );
            }
            Err(err) => return Err(WakeError::Api(err)),
        }
    }
    if latest.is_running() {
        Ok(latest)
    } else if let Some(error) = latest.operation_error() {
        Err(WakeError::Operation(error.to_owned()))
    } else {
        let phase = latest.operation.as_ref().and_then(|op| op.phase.clone());
        crate::platform::diagnostics::note(
            "[personal-agent] wake did not reach running",
            &[
                ("project", project_id),
                ("state", &latest.state),
                ("phase", phase.as_deref().unwrap_or("none")),
            ],
        );
        Err(WakeError::TimedOut {
            state: latest.state,
            phase,
        })
    }
}

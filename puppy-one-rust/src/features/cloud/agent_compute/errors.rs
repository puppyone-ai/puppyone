//! User-facing localized error formatting, structured diagnostics logging, and
//! retry/fallback classification for Cloud Agent Compute.

use super::loopback_relay::{LoopbackRelayError, OAuthFlowError};
use crate::localization::t;
use crate::workspace::cloud::agent_compute_api::PersonalAgentWorkbench;
use crate::workspace::cloud::services::Error as ServiceError;

#[derive(Debug)]
pub(super) enum WakeError {
    Api(ServiceError),
    Operation(String),
    TimedOut {
        state: String,
        phase: Option<String>,
    },
}

pub(super) fn format_wake_error(err: WakeError) -> String {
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

pub(super) fn wb_phase_tag(wb: &PersonalAgentWorkbench) -> String {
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
    matches!(err.status_code(), Some(502 | 503 | 504)) || matches!(err, ServiceError::Unavailable)
}

pub(super) fn is_not_running_conflict(err: &ServiceError) -> bool {
    err.status_code() == Some(409)
}

pub(super) fn log_personal_agent_error(event: &str, project_id: &str, err: &ServiceError) {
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

pub(super) fn should_fallback_to_legacy_http(err: &ServiceError) -> bool {
    match err.status_code() {
        Some(404 | 405) => true,
        Some(503) => matches!(
            err.code(),
            None | Some("personal_agent_thin_executor_unsupported")
        ),
        _ => false,
    }
}

pub(super) fn format_api_error(err: ServiceError) -> String {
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

pub(super) fn format_oauth_error(err: OAuthFlowError) -> String {
    match err {
        OAuthFlowError::Api(api) => format_api_error(api),
        other => {
            crate::platform::diagnostics::note(
                "[agent-compute] oauth error",
                &[("error", &format!("{other:?}"))],
            );
            let key = match other {
                OAuthFlowError::MissingAuthUrl => "cloud.agentCompute.error.authUrlMissing",
                OAuthFlowError::UnsupportedMode(_) => {
                    "cloud.agentCompute.error.authModeUnsupported"
                }
                OAuthFlowError::Relay(LoopbackRelayError::TimedOut) => {
                    "cloud.agentCompute.error.authTimedOut"
                }
                OAuthFlowError::Relay(LoopbackRelayError::BindFailed(_)) => {
                    "cloud.agentCompute.error.authPortBusy"
                }
                OAuthFlowError::Relay(LoopbackRelayError::Cancelled) => {
                    "cloud.agentCompute.error.authCancelled"
                }
                OAuthFlowError::Relay(LoopbackRelayError::MalformedRequest) => {
                    "cloud.agentCompute.error.authMalformedRedirect"
                }
                OAuthFlowError::Relay(LoopbackRelayError::Io(_)) => {
                    "cloud.agentCompute.error.authRelayFailed"
                }
                OAuthFlowError::BrowserOpen(_) => "cloud.agentCompute.error.browserOpenFailed",
                OAuthFlowError::DeviceFailed(_) => "cloud.agentCompute.error.deviceAuthFailed",
                OAuthFlowError::Api(_) => unreachable!(),
            };
            t(key).to_owned()
        }
    }
}

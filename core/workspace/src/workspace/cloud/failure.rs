//! `cloudOpeningFailure.ts`: one classification for project and workspace
//! opening failures, shared by the project menu, Homepage and Header.
//!
//! Copy describes the observed boundary and never guesses a network root
//! cause. A server's explicit access decision (401/403/404) always wins over
//! a dependency hint; project authorization and runtime availability are
//! independent facts. Only allowlisted reason codes and numeric statuses
//! survive as diagnostics; server prose never becomes copy.
use crate::cloud::auth::{Error as AuthError, ServiceCode, model::RequestId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Repository-context / project authorization.
    Project,
    /// Workbench opening and file readiness after authorization.
    Workspace,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Retry,
    Account,
    None,
}
/// A product message (`cloud.message.{code}`) with its action and the
/// allowlisted diagnostics shown beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Described {
    pub code: &'static str,
    pub action: Action,
    pub status: Option<u16>,
    pub reason: Option<&'static str>,
    /// The workspace moved while it was opening (replaced, paused, fenced,
    /// or its authorization revision changed): opening it again is the
    /// remedy, so the window does that once by itself before saying anything.
    pub reopen: bool,
}
/// What a broker error says about a failed request: status, allowlisted
/// reason, the server's retry decision and its request id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cause {
    pub status: Option<u16>,
    pub reason: Option<&'static str>,
    pub retryable: Option<bool>,
    pub request_id: Option<RequestId>,
}

/// Reason codes the client may show (`connectionReasons` + `openingReasons`).
pub const REASONS: &[&str] = &[
    "CLOUD_TRANSPORT_UNAVAILABLE",
    "CLOUD_REQUEST_TIMEOUT",
    "project_authorization_unreachable",
    "project_authorization_timeout",
    "project_authorization_unavailable",
    "database_schema_outdated",
    "workbench_connection_unavailable",
    "workbench_plan_required",
    "workbench_hours_exhausted",
    "runtime_credit_insufficient",
    "workbench_billing_pending",
    "workbench_billing_conflict",
    "workbench_billing_unavailable",
    "workbench_start_conflict",
    "workbench_start_failed",
    "workbench_busy",
    "repository_target_mismatch",
    "workbench_provider_not_configured",
    "workbench_provider_authentication",
    "workbench_protocol_mismatch",
    "workbench_access_denied",
    "workbench_requires_recovery",
    "workbench_preparing",
    "workbench_start_timeout",
    "workbench_connection_timeout",
    "workbench_disk_lost",
    "workbench_unavailable",
    "workbench_not_ready",
    "workbench_operation_replaced",
    "workbench_context_changed",
    // First publication (`mapCloudMutationError`, cleanup refusal).
    "initialization_not_abandonable",
    "organization_required",
    "schema_migration_required",
    "service_upgrade_required",
];
/// Client-side transport/protocol diagnostic codes that never alter copy,
/// shown so a failed opening is never silent.
const CLIENT_DIAGNOSTICS: &[&str] = &[
    "CLOUD_INVALID_RESPONSE",
    "CLOUD_OUTCOME_UNKNOWN",
    "CLOUD_CONFIGURATION_INVALID",
    "CLOUD_SECURE_STORAGE_FAILED",
];

/// Allowlisted Cloud Agent refusal codes (`POST /agents/runs` and run
/// commands). Only exact reviewed codes survive; server prose never does.
pub const AGENT_REASONS: &[&str] = &[
    "agent_session_busy",
    "agent_model_unconfigured",
    "project_agent_not_ready",
    "agent_unavailable",
    "agent_request_conflict",
    "agent_context_changed",
    "agent_workbench_required",
    "agent_workbench_session_mismatch",
    "agent_approval_unavailable",
    "agent_approval_conflict",
    "agent_session_mismatch",
    "agent_configuration_changed",
    "agent_scope_not_supported",
    "agent_repository_path_invalid",
    "interactive_workspace_required",
    "cloud_workbench_unavailable",
    "managed_agent_inference_disabled",
];

/// The allowlisted Cloud Agent refusal code, if any.
pub fn agent_code(code: &str) -> Option<&'static str> {
    AGENT_REASONS.iter().copied().find(|r| *r == code)
}

/// Allowlisted refusals from picking a Slack channel (`chat-apps`), each
/// answered with its own line.
pub const CHAT_APP_REASONS: &[&str] = &[
    "chat_app_channel_private",
    "chat_app_channel_taken",
    "chat_app_channel_archived",
    "chat_app_channel_not_found",
    "chat_app_reconnect_needed",
    "chat_app_connection_not_ready",
    "chat_app_rate_limited",
];

/// The allowlisted chat-app refusal code, if any.
pub fn chat_app_code(code: &str) -> Option<&'static str> {
    CHAT_APP_REASONS.iter().copied().find(|r| *r == code)
}

/// The allowlisted spelling of `code`, if any.
pub fn allowlisted(code: &str) -> Option<&'static str> {
    REASONS.iter().copied().find(|r| *r == code)
}
/// `openingDiagnostic` (`cloudOpeningFailure.ts`): the server's own
/// `^workbench_[a-z_]{1,80}$` namespace, interned like [`RequestId`] so
/// diagnostic reasons stay `Copy` and bounded while rejecting arbitrary prose.
pub fn workbench_code(code: &str) -> Option<&'static str> {
    let tail = code.strip_prefix("workbench_")?;
    if tail.is_empty()
        || tail.len() > 80
        || !tail.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        return None;
    }
    if let Some(known) = allowlisted(code) {
        return Some(known);
    }
    if let Some(known) = [
        ServiceCode::GenerationChanged,
        ServiceCode::NotRunning,
        ServiceCode::WorkbenchNotFound,
    ]
    .into_iter()
    .filter_map(service_reason)
    .find(|r| *r == code)
    {
        return Some(known);
    }
    static KEPT: std::sync::Mutex<Option<std::collections::HashSet<&'static str>>> =
        std::sync::Mutex::new(None);
    let mut kept = KEPT.lock().ok()?;
    let kept = kept.get_or_insert_with(Default::default);
    if let Some(known) = kept.get(code) {
        return Some(known);
    }
    if kept.len() >= 256 {
        return None;
    }
    let interned: &'static str = Box::leak(code.to_owned().into_boxed_str());
    kept.insert(interned);
    Some(interned)
}
/// Allowlisted Personal BYO Agent refusal namespace (`^personal_agent_[a-z_]{1,80}$`),
/// interned boundedly like [`workbench_code`] so diagnostics stay `Copy` and
/// structured while rejecting arbitrary server prose.
pub fn personal_agent_code(code: &str) -> Option<&'static str> {
    let tail = code.strip_prefix("personal_agent_")?;
    if tail.is_empty()
        || tail.len() > 80
        || !tail.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        return None;
    }
    static KEPT: std::sync::Mutex<Option<std::collections::HashSet<&'static str>>> =
        std::sync::Mutex::new(None);
    let mut kept = KEPT.lock().ok()?;
    let kept = kept.get_or_insert_with(Default::default);
    if let Some(known) = kept.get(code) {
        return Some(known);
    }
    if kept.len() >= 128 {
        return None;
    }
    let interned: &'static str = Box::leak(code.to_owned().into_boxed_str());
    kept.insert(interned);
    Some(interned)
}

/// The codes a diagnostic may name: the allowlist, client transport/protocol
/// codes, and the workspace's own `workbench_*` / `personal_agent_*` namespaces.
pub(super) fn diagnostic_code(code: &str) -> Option<&'static str> {
    allowlisted(code)
        .or_else(|| CLIENT_DIAGNOSTICS.iter().copied().find(|r| *r == code))
        .or_else(|| workbench_code(code))
        .or_else(|| personal_agent_code(code))
}
/// The workspace's own refusals the file provider tells apart
/// (`ServiceCode`), as the opening reads them.
fn service_reason(code: ServiceCode) -> Option<&'static str> {
    match code {
        ServiceCode::GenerationChanged => Some("workbench_generation_changed"),
        ServiceCode::NotRunning => Some("workbench_not_running"),
        ServiceCode::WorkbenchNotFound => Some("workbench_not_found"),
        _ => None,
    }
}

fn connection_reason(code: &str) -> Option<&'static str> {
    Some(match code {
        "CLOUD_TRANSPORT_UNAVAILABLE" => "connection-unreachable",
        "CLOUD_REQUEST_TIMEOUT" => "connection-timeout",
        "project_authorization_unreachable" => "access-check-unreachable",
        "project_authorization_timeout" => "access-check-timeout",
        "project_authorization_unavailable" => "access-check-unavailable",
        "database_schema_outdated" => "service-updating",
        "workbench_connection_unavailable" => "workspace-connection-unavailable",
        _ => return None,
    })
}
fn status_reason(status: u16) -> Option<&'static str> {
    Some(match status {
        408 | 504 => "connection-timeout",
        426 => "app-update-required",
        429 => "service-busy",
        _ => return None,
    })
}
/// `openingReasons`, by the user's next step: wait and retry, open it again
/// (reopened once by itself), a new one, recovery, or the account.
fn opening_reason(code: &str) -> Option<(&'static str, Action, bool)> {
    let (code, action) = match code {
        "workbench_generation_changed"
        | "workbench_not_running"
        | "workbench_not_ready"
        | "workbench_operation_replaced"
        | "workbench_context_changed" => return Some(("workspace-changed", Action::Retry, true)),
        "workbench_start_timeout" | "workbench_connection_timeout" => {
            ("workspace-start-timeout", Action::Retry)
        }
        "workbench_disk_lost" => ("workspace-disk-lost", Action::Retry),
        "workbench_unavailable" => ("project-unavailable", Action::None),
        "workbench_plan_required" => ("workspace-plan-required", Action::Account),
        "workbench_hours_exhausted" | "runtime_credit_insufficient" => {
            ("workspace-hours-exhausted", Action::Account)
        }
        "workbench_billing_pending" => ("workspace-billing-pending", Action::Retry),
        "workbench_billing_conflict" => ("workspace-billing-conflict", Action::None),
        "workbench_billing_unavailable" => ("workspace-billing-unavailable", Action::Retry),
        "workbench_start_conflict" => ("workspace-start-conflict", Action::Retry),
        "workbench_start_failed" => ("workspace-start-failed", Action::Retry),
        "workbench_busy" => ("service-busy", Action::Retry),
        "repository_target_mismatch" => ("project-response-mismatch", Action::None),
        "workbench_provider_not_configured" | "workbench_provider_authentication" => {
            ("workspace-not-configured", Action::None)
        }
        "workbench_protocol_mismatch" => ("workspace-service-unavailable", Action::None),
        "workbench_access_denied" => ("workspace-access-denied", Action::None),
        "workbench_requires_recovery" => ("workspace-recovery-required", Action::None),
        "workbench_preparing" => ("workspace-preparing", Action::Retry),
        _ => return None,
    };
    Some((code, action, false))
}
fn valid_status(status: Option<u16>) -> Option<u16> {
    status.filter(|s| (400..=599).contains(s))
}

/// `describeCloudConnectionFailure`.
pub fn connection(status: Option<u16>, reason: Option<&str>) -> Option<&'static str> {
    let status = valid_status(status);
    if matches!(status, Some(401 | 403 | 404)) {
        return None;
    }
    reason
        .and_then(connection_reason)
        .or_else(|| status.and_then(status_reason))
        .or_else(|| status.filter(|s| *s >= 500).map(|_| "service-unavailable"))
}
/// `cloudFailureTitle`.
pub fn title(code: &str) -> Option<&'static str> {
    Some(match code {
        "workspace-hours-exhausted" => "cloud.recovery.hoursTitle",
        "workspace-billing-pending"
        | "workspace-billing-conflict"
        | "workspace-billing-unavailable" => "cloud.recovery.billingTitle",
        "workspace-access-denied" | "project-access-denied" => "cloud.recovery.permissionTitle",
        "connection-unreachable" => "cloud.recovery.connectionTitle",
        "connection-timeout" => "cloud.recovery.timeoutTitle",
        c if c.starts_with("access-check-") => "cloud.recovery.accessCheckTitle",
        "service-updating" => "cloud.recovery.updatingTitle",
        "app-update-required" => "cloud.recovery.updateAppTitle",
        _ => return None,
    })
}

/// `describeCloudOpeningFailure(cause, stage)`.
pub fn describe(
    status: Option<u16>,
    reason: Option<&str>,
    retryable: Option<bool>,
    stage: Stage,
) -> Described {
    let status = valid_status(status);
    let reason_code = reason.and_then(diagnostic_code);
    let make = |code, action| Described {
        code,
        action,
        status,
        reason: reason_code,
        reopen: false,
    };
    match status {
        Some(401) => return make("project-sign-in-required", Action::Account),
        Some(403) => {
            return make(
                if stage == Stage::Workspace {
                    "workspace-access-denied"
                } else {
                    "project-access-denied"
                },
                Action::None,
            );
        }
        Some(402) => {
            return make(
                if matches!(
                    reason,
                    Some("workbench_hours_exhausted" | "runtime_credit_insufficient")
                ) {
                    "workspace-hours-exhausted"
                } else {
                    "workspace-plan-required"
                },
                Action::Account,
            );
        }
        _ => {}
    }
    if let Some((code, action, reopen)) = reason.and_then(opening_reason) {
        // An explicit non-retryable operation can still offer Plan or Account.
        if action == Action::Retry && !reopen && retryable == Some(false) {
            return make(code, Action::None);
        }
        return Described {
            reopen,
            ..make(code, action)
        };
    }
    if stage == Stage::Workspace && matches!(status, Some(404 | 405 | 501)) {
        return make("workspace-service-unavailable", Action::None);
    }
    if status == Some(404) {
        return make("project-unavailable", Action::None);
    }
    if let Some(code) = connection(status, reason)
        && (stage == Stage::Project || code != "service-unavailable")
    {
        let action = if status == Some(426) || retryable == Some(false) {
            Action::None
        } else {
            Action::Retry
        };
        return make(code, action);
    }
    make(
        if stage == Stage::Workspace {
            "workspace-open-failed"
        } else {
            "project-open-failed"
        },
        if retryable == Some(false) {
            Action::None
        } else {
            Action::Retry
        },
    )
}

/// What a broker error carries for the classification.
pub fn from_auth(error: &AuthError) -> Cause {
    let cause = |status, reason, retryable| Cause {
        status,
        reason,
        retryable,
        request_id: None,
    };
    match error {
        AuthError::InvalidCredentials | AuthError::Expired => cause(Some(401), None, None),
        AuthError::Http(status) => cause(Some(*status), None, None),
        AuthError::Service(status, code) => cause(Some(*status), service_reason(*code), None),
        AuthError::Response(status, reason, diagnostic) => Cause {
            request_id: diagnostic.request_id,
            ..cause(Some(*status), *reason, diagnostic.retryable)
        },
        AuthError::Unavailable => cause(None, Some("CLOUD_TRANSPORT_UNAVAILABLE"), None),
        AuthError::Timeout => cause(None, Some("CLOUD_REQUEST_TIMEOUT"), None),
        AuthError::InvalidResponse => cause(None, Some("CLOUD_INVALID_RESPONSE"), None),
        AuthError::OutcomeUnknown => cause(None, Some("CLOUD_OUTCOME_UNKNOWN"), None),
        AuthError::SecureStorage => cause(None, Some("CLOUD_SECURE_STORAGE_FAILED"), Some(false)),
        AuthError::Configuration => cause(None, Some("CLOUD_CONFIGURATION_INVALID"), Some(false)),
        AuthError::SessionChanged | AuthError::Cancelled => cause(None, None, Some(false)),
        AuthError::Unsupported | AuthError::NoProviders => cause(None, None, Some(false)),
        AuthError::RemoteLogoutUnavailable => Cause::default(),
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/unit/po_workspace/cloud/failure.rs"]
mod unit_tests;

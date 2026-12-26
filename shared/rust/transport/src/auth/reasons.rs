//! Stable service and transport codes allowed across the wire.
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
pub fn diagnostic_code(code: &str) -> Option<&'static str> {
    allowlisted(code)
        .or_else(|| CLIENT_DIAGNOSTICS.iter().copied().find(|r| *r == code))
        .or_else(|| workbench_code(code))
        .or_else(|| personal_agent_code(code))
}

use super::ServiceCode;

/// The workspace's own refusals the file provider tells apart
/// (`ServiceCode`), as the opening reads them.
pub fn service_reason(code: ServiceCode) -> Option<&'static str> {
    match code {
        ServiceCode::GenerationChanged => Some("workbench_generation_changed"),
        ServiceCode::NotRunning => Some("workbench_not_running"),
        ServiceCode::WorkbenchNotFound => Some("workbench_not_found"),
        _ => None,
    }
}


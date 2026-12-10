//! `AgentCommandActivity`: shell commands always render as `Ran` / `Running`
//! with the command's recorded purpose (else a clean collapsed summary) and
//! no first-screen pass/fail badges; the exact command, exit code, duration,
//! and output live inside the borderless expanded detail block.
use super::*;

/// `AgentCommandActivity`.
pub(super) fn command_shell(activity: &Part) -> ActivityShell {
    let status = status_of(activity);
    let raw_command = command_for_activity(activity);
    let output = output_for_activity(activity);
    let visible = visible_command_for_activity(activity);
    let full_command = if !visible.is_empty() {
        visible.clone()
    } else {
        raw_command
    };
    // The row says what the command is for when the Agent recorded it; the
    // exact command stays in the detail.
    let purpose = command_purpose_for_activity(activity);
    let subject = if !purpose.is_empty() {
        Some(StepSubject::text(&purpose))
    } else if full_command.is_empty() {
        Some(StepSubject::text(t("agent.activity.detailsNotProvided")))
    } else {
        let summary = summarize_shell_command(&full_command);
        (!summary.is_empty()).then(|| StepSubject::text(&summary))
    };
    let (exit_code_raw, duration_meta) = command_metadata(activity);
    let exit_code = exit_code_raw.map(|code| code.round() as i64);
    let duration_ms = duration_meta.or(activity.duration_ms);
    let running = is_active_tool_status(&status);
    let failed = matches!(status.as_str(), "failed" | "warning" | "blocked")
        || exit_code.is_some_and(|code| code != 0);

    ActivityShell {
        title: step_verb("command", &status),
        subject,
        summary: None,
        metadata: None,
        icon: glyph("bash", &status),
        status,
        detail: ShellDetail::Command(CommandTerminalDetail {
            command: full_command,
            output,
            exit_code,
            duration_ms,
            failed,
            running,
        }),
        default_expanded: false,
    }
}

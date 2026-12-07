//! `AgentCommandActivity`: shell commands always render as `Ran` / `Running`
//! with a clean collapsed summary and no first-screen pass/fail badges; exit
//! code, duration, and output live inside the borderless expanded detail block.
use super::*;

/// `AgentCommandActivity`.
pub(super) fn command_shell(activity: &Part) -> ActivityShell {
    let status = status_of(activity);
    let raw_command = command_for_activity(activity);
    let output = output_for_activity(activity);
    let visible = visible_command_for_activity(activity);
    let full_command = if !visible.is_empty() {
        visible.clone()
    } else if !raw_command.is_empty() {
        raw_command
    } else {
        activity.label.clone()
    };
    let collapsed_summary = summarize_shell_command(&full_command);
    let (exit_code_raw, duration_meta) = command_metadata(activity);
    let exit_code = exit_code_raw.map(|code| code.round() as i64);
    let duration_ms = duration_meta.or_else(|| activity.duration_ms.map(|ms| ms as f64));
    let running = is_active_tool_status(&status);
    let failed = matches!(status.as_str(), "failed" | "warning" | "blocked")
        || exit_code.is_some_and(|code| code != 0);

    ActivityShell {
        title: step_verb("command", &status),
        subject: (!collapsed_summary.is_empty()).then(|| StepSubject::text(&collapsed_summary)),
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

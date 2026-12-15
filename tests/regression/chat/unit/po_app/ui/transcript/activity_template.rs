use super::{ActivityKind, ActivityStatus, Part, kind, status, step_status};
use crate::features::chat_session::domain::agent_activity_views::{ActivityView, activity_view};

#[test]
fn template_command_with_a_bad_exit_uses_the_failure_layout() {
    let part: Part = serde_json::from_value(serde_json::json!({
        "kind":"command", "status":"completed", "label":"localized action",
        "detail":{"tool":"bash", "command":"cargo test", "exitCode":1}
    }))
    .unwrap();
    let ActivityView::Shell(shell) = activity_view(&part) else {
        panic!("missing activity")
    };
    assert_eq!(kind(&shell), ActivityKind::Command);
    assert_eq!(step_status(&shell), ActivityStatus::Failed);
}

#[test]
fn template_activity_status_is_independent_of_display_language() {
    assert_eq!(status("in-progress"), ActivityStatus::Running);
    assert_eq!(status("waiting-for-user"), ActivityStatus::Pending);
    assert_eq!(status("succeeded"), ActivityStatus::Completed);
    assert_eq!(status("interrupted"), ActivityStatus::Stopped);
    assert_eq!(status("blocked"), ActivityStatus::Failed);
    assert_eq!(status("unknown"), ActivityStatus::Other);
}

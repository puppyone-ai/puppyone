//! Only the normalized kind and status select a precompiled tree. Host-owned
//! subjects, labels, and detail renderers are inserted here, never exported.
use super::super::{
    activity::agent_activity_views::{
        ActivityShell, AgentToolGlyphKind as Glyph, ShellDetail, StepIcon, StepMetadata,
    },
    elements::{metadata_element, step_icon, subject_element},
    theme::AgentTheme,
};
use crate::agent::contract::dto::Part;
use crate::features::{
    chat_session::domain::{
        activity_presentation::command_metadata, turn_timeline::format_timeline_duration,
    },
    ui_templates::{Skin, draw_scene},
};
use crate::localization::t;
use crate::ui::components::Icon as GlyphIcon;
use gpui::{prelude::*, *};
use gpui_kit::component::Sizable as _;
use po_ui_templates::ui::{ActivityKind, ActivityPart, ActivityStatus, Kind, View as Layout};

fn kind(shell: &ActivityShell) -> ActivityKind {
    match shell.icon {
        StepIcon::Brain => ActivityKind::Thinking,
        StepIcon::Glyph { kind, .. } => match kind {
            Glyph::Command => ActivityKind::Command,
            Glyph::Edit | Glyph::Write => ActivityKind::Edit,
            Glyph::Explore | Glyph::Search | Glyph::List => ActivityKind::Search,
            Glyph::Read | Glyph::Fetch => ActivityKind::Read,
            Glyph::Generic => ActivityKind::Other,
        },
        StepIcon::ListTodo => ActivityKind::Other,
    }
}
fn status(value: &str) -> ActivityStatus {
    match value {
        "running" | "in-progress" => ActivityStatus::Running,
        "pending" | "queued" | "waiting-for-user" => ActivityStatus::Pending,
        "completed" | "succeeded" => ActivityStatus::Completed,
        "error" | "failed" | "warning" | "blocked" => ActivityStatus::Failed,
        "cancelled" | "interrupted" | "stopped" => ActivityStatus::Stopped,
        _ => ActivityStatus::Other,
    }
}
fn step_status(shell: &ActivityShell) -> ActivityStatus {
    let state = status(&shell.status);
    if matches!(&shell.detail, ShellDetail::Command(cmd) if cmd.failed && !cmd.running)
        && !matches!(state, ActivityStatus::Stopped)
    {
        ActivityStatus::Failed
    } else {
        state
    }
}

pub(super) fn layout<'a>(skin: &'a Skin, shell: &ActivityShell) -> Option<&'a Layout> {
    skin.activity.as_ref()?.get(kind(shell), step_status(shell))
}

pub(super) fn header(
    view: &Layout,
    shell: &ActivityShell,
    part: &Part,
    key: &str,
    openness: f32,
    a: &AgentTheme,
) -> AnyElement {
    let label = |s: String| div().min_w_0().truncate().child(s).into_any_element();
    draw_scene(view, None, |slot| {
        let Kind::ActivityPart(mount) = slot else {
            return None;
        };
        use ActivityPart::*;
        Some(match mount {
            Icon => {
                let mut colors = *a;
                if let Some(ink) = view.find(slot).and_then(|v| v.style.ink) {
                    colors.tool_step = crate::theme::template_color(ink);
                    colors.tool_active = colors.tool_step;
                }
                step_icon(format!("step-{key}"), shell.icon, &colors)
            }
            Title => label(shell.title.clone()),
            Summary => {
                if let Some(text) = shell.summary.as_ref().filter(|s| !s.is_empty()) {
                    label(text.clone())
                } else if let Some(subject) = &shell.subject {
                    subject_element(subject, a)
                } else if !view.has(&Kind::ActivityPart(Title)) {
                    label(shell.title.clone())
                } else {
                    return None;
                }
            }
            Duration => {
                let ms = part
                    .duration_ms
                    .or_else(|| command_metadata(part).1)
                    .filter(|v| v.is_finite() && *v >= 0.)?;
                label(format_timeline_duration(ms))
            }
            Status => label(
                t(match shell.status.as_str() {
                    "warning" => "agent.status.warning",
                    "waiting-for-user" => "agent.status.waitingForUser",
                    _ => match step_status(shell) {
                        ActivityStatus::Pending => "agent.status.queued",
                        ActivityStatus::Running => "agent.status.running",
                        ActivityStatus::Completed => "agent.status.completed",
                        ActivityStatus::Stopped => "agent.status.stopped",
                        ActivityStatus::Failed => "agent.status.failed",
                        ActivityStatus::Other => "agent.status.unknown",
                    },
                })
                .to_owned(),
            ),
            DiffStats | Facts => {
                let metadata = shell.metadata.as_ref()?;
                if matches!(metadata, StepMetadata::DiffStats { .. }) != (*mount == DiffStats) {
                    return None;
                }
                metadata_element(metadata, a)?
            }
            Expand if shell.has_detail() => GlyphIcon::new("chevron-right")
                .with_size(px(13.))
                .color(a.text_muted)
                .rotate(openness * std::f32::consts::FRAC_PI_2)
                .into_any_element(),
            Expand | Body | Ribbon => return None,
        })
    })
}

/// The detail stays outside the header click target, including when a template
/// places it first. Its copy, link and scroll handlers remain independent.
pub(super) fn with_body(
    view: &Layout,
    frame: Div,
    line: Stateful<Div>,
    body: Option<AnyElement>,
) -> AnyElement {
    let slot = Kind::ActivityPart(ActivityPart::Body);
    let content = body.map(|body| {
        if let Some(mount) = view.find(&slot) {
            let mut content = Some(body);
            draw_scene(mount, None, |_| content.take())
        } else {
            body
        }
    });
    let frame = frame.when(content.is_some() && view.has(&slot), |d| {
        d.gap(px(view.style.gap))
    });
    if view.children.first().is_some_and(|v| v.kind == slot) {
        frame.children(content).child(line).into_any_element()
    } else {
        frame.child(line).children(content).into_any_element()
    }
}

#[cfg(test)]
mod unit_tests {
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
}

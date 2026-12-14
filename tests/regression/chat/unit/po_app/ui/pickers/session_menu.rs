use super::*;
use crate::features::chat_session::domain::session_controls::AgentSessionControlOption;
use core::prelude::v1::test;

fn control(
    id: AgentSessionControlId,
    value: &str,
    options: &[(&str, &str)],
) -> AgentSessionControl {
    AgentSessionControl {
        id,
        value: Some(value.to_owned()),
        options: options
            .iter()
            .map(|(value, label)| AgentSessionControlOption {
                value: (*value).to_owned(),
                label: (*label).to_owned(),
                ..Default::default()
            })
            .collect(),
    }
}

/// The trigger names the chosen model without the catalog's suffix and
/// the effort beside it; an Agent without a chosen model shows its name.
#[test]
fn the_trigger_names_the_model_then_the_effort() {
    crate::localization::set_current("en");
    let controls = vec![
        control(
            AgentSessionControlId::Model,
            "gpt-5.4",
            &[("gpt-5.4", "GPT-5.4 (recommended)"), ("o3", "o3")],
        ),
        control(
            AgentSessionControlId::Effort,
            "high",
            &[("low", "low"), ("high", "high")],
        ),
    ];
    let (label, effort) = trigger_summary(&controls, "Codex");
    assert_eq!(label, "GPT-5.4");
    assert_eq!(effort.as_deref(), Some(effort_label("high").as_str()));

    let default = vec![control(
        AgentSessionControlId::Model,
        "default",
        &[("default", "Default")],
    )];
    assert_eq!(
        trigger_summary(&default, "Claude Code"),
        ("Claude Code".to_owned(), None)
    );
    assert_eq!(trigger_summary(&[], "Pi"), ("Pi".to_owned(), None));
}

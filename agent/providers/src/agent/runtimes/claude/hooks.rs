//! Claude Code's terminal activity Hook: how its events map to phases, and
//! where its Hook config lives. PuppyOne writes its own Hook entries into the CLI's config.
//! Registered by the composition root into `platform::agent_activity`.
use crate::platform::agent_activity::Phase::{Completed, Failed, Started};
use crate::platform::agent_activity::adapters::ActivityAdapterSpec;
use crate::platform::agent_activity::registration::{HookFormat, HookRegistrationSpec};

pub const ACTIVITY: ActivityAdapterSpec = ActivityAdapterSpec {
    provider_id: super::spec::CANONICAL_ID,
    display_name: super::spec::DISPLAY_NAME,
    phase_events: &[
        ("pretooluse", Started),
        ("posttooluse", Completed),
        ("posttoolusefailure", Failed),
    ],
    session_end_events: &["sessionend"],
};

pub const REGISTRATION: HookRegistrationSpec = HookRegistrationSpec {
    provider_id: super::spec::CANONICAL_ID,
    display_name: super::spec::DISPLAY_NAME,
    configurable: true,
    config_rel_path: Some(".claude/settings.json"),
    format: Some(HookFormat::Json(&[
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "SessionEnd",
    ])),
};

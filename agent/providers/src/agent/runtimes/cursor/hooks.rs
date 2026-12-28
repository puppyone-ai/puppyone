//! Cursor Agent CLI's terminal activity Hook: how its events map to phases, and
//! where its Hook config lives. PuppyOne writes its own Hook entries into the CLI's config.
//! Registered by the composition root into `platform::agent_activity`.
use crate::platform::agent_activity::Phase::{Completed, Failed, Started};
use crate::platform::agent_activity::adapters::ActivityAdapterSpec;
use crate::platform::agent_activity::registration::{HookFormat, HookRegistrationSpec};

/// The tools Cursor reports to PuppyOne.
const MATCHER: &str = "Read|Write|Grep|Delete";

pub const ACTIVITY: ActivityAdapterSpec = ActivityAdapterSpec {
    provider_id: super::spec::CANONICAL_ID,
    display_name: "Cursor Agent CLI",
    phase_events: &[
        ("pretooluse", Started),
        ("posttooluse", Completed),
        ("posttoolusefailure", Failed),
        ("beforereadfile", Started),
        ("afterfileedit", Completed),
    ],
    session_end_events: &["sessionend"],
};

pub const REGISTRATION: HookRegistrationSpec = HookRegistrationSpec {
    provider_id: super::spec::CANONICAL_ID,
    display_name: "Cursor Agent CLI",
    configurable: true,
    config_rel_path: Some(".cursor/hooks.json"),
    format: Some(HookFormat::VersionedMatcherJson {
        events: &[
            ("preToolUse", Some(MATCHER)),
            ("postToolUse", Some(MATCHER)),
            ("postToolUseFailure", Some(MATCHER)),
            ("sessionEnd", None),
        ],
        schema_error_prefix: "AGENT_ACTIVITY_CURSOR_CONFIG",
    }),
};

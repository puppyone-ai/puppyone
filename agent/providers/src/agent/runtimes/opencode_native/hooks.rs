//! OpenCode's terminal activity Hook: how its events map to phases, and
//! where its Hook config lives. PuppyOne reads its events but does not manage its Hook config.
//! Registered by the composition root into `platform::agent_activity`.
use crate::platform::agent_activity::Phase::{Completed, Failed, Started};
use crate::platform::agent_activity::adapters::ActivityAdapterSpec;
use crate::platform::agent_activity::registration::HookRegistrationSpec;

pub const ACTIVITY: ActivityAdapterSpec = ActivityAdapterSpec {
    provider_id: super::spec::CANONICAL_ID,
    display_name: super::spec::DISPLAY_NAME,
    phase_events: &[
        ("tool.execute.before", Started),
        ("tool.execute.after", Completed),
        ("tool.execute.error", Failed),
    ],
    session_end_events: &[],
};

pub const REGISTRATION: HookRegistrationSpec = HookRegistrationSpec {
    provider_id: super::spec::CANONICAL_ID,
    display_name: super::spec::DISPLAY_NAME,
    configurable: false,
    config_rel_path: None,
    format: None,
};

//! Hermes Agent's terminal activity Hook: how its events map to phases, and
//! where its Hook config lives. PuppyOne reads its events but does not manage its Hook config.
//! Registered by the composition root into `platform::agent_activity`.
use crate::platform::agent_activity::Phase::{Completed, Failed, Started};
use crate::platform::agent_activity::adapters::ActivityAdapterSpec;
use crate::platform::agent_activity::registration::HookRegistrationSpec;

pub const ACTIVITY: ActivityAdapterSpec = ActivityAdapterSpec {
    provider_id: super::spec::CANONICAL_ID,
    display_name: "Hermes Agent",
    phase_events: &[
        ("pre_tool_call", Started),
        ("post_tool_call", Completed),
        ("tool_call_error", Failed),
    ],
    session_end_events: &["on_session_end", "on_session_finalize"],
};

pub const REGISTRATION: HookRegistrationSpec = HookRegistrationSpec {
    provider_id: super::spec::CANONICAL_ID,
    display_name: "Hermes Agent",
    configurable: false,
    config_rel_path: None,
    format: None,
};

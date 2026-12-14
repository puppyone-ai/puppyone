//! How a person signs in again to a local Agent's CLI: the command the
//! session menu's sign-in card runs in a terminal tab when the Agent says it
//! needs them to (`cursor-agent login`).

/// The arguments after the Agent's CLI that start its own sign-in, read from
/// the Agent's registered `ProviderSpec`; `None` for Agents whose sign-in names
/// a provider (the person signs in there, then asks for a check again) and for
/// unknown ids.
pub(crate) fn sign_in_args(agent_id: &str) -> Option<&'static [&'static str]> {
    let spec = crate::agent::contract::provider_catalog::lookup_provider(agent_id)?;
    Some(spec.sign_in_args).filter(|args| !args.is_empty())
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/unit/po_app/local_agents/sign_in.rs"]
mod unit_tests;

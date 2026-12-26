//! The product's AgentService tests, over the same harness.
/// The Agent service over scripted runtimes, for this crate's tests and the
/// window's (`test-support`).
pub mod harness;

#[cfg(test)]
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../tests/regression/agent/unit/po_agent/application/tests/concurrency.rs"]
    mod concurrency;
    #[path = "../../../../../../tests/regression/agent/unit/po_agent/application/tests/control.rs"]
    mod control;
    #[path = "../../../../../../tests/regression/agent/unit/po_agent/application/tests/guest_access.rs"]
    mod guest_access;
    #[path = "../../../../../../tests/regression/agent/unit/po_agent/application/tests/input_policy.rs"]
    mod input_policy;
    #[path = "../../../../../../tests/regression/agent/unit/po_agent/application/tests/resolution.rs"]
    mod resolution;
    #[path = "../../../../../../tests/regression/agent/unit/po_agent/application/tests/runtime_contract.rs"]
    mod runtime_contract;
    #[path = "../../../../../../tests/regression/agent/unit/po_agent/application/tests/session_title.rs"]
    mod session_title;
}

#[cfg(test)]
#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../tests/regression/agent/integration/po_agent/application/tests/history_identity.rs"]
    mod history_identity;
    #[path = "../../../../../../tests/regression/agent/integration/po_agent/application/tests/requests.rs"]
    mod requests;
    #[path = "../../../../../../tests/regression/agent/integration/po_agent/application/tests/service.rs"]
    mod service;
}

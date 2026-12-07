//! The product's AgentService tests, over the same harness.
/// The Agent service over scripted runtimes, for this crate's tests and the
/// window's (`test-support`).
pub mod harness;

#[cfg(test)]
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    mod concurrency;
    mod control;
    mod guest_access;
    mod input_policy;
    mod resolution;
    mod runtime_contract;
    mod session_title;
}

#[cfg(test)]
#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    mod history_identity;
    mod requests;
    mod service;
}

//! The product's Renderer controller tests (`tests/unit/agent/**/desktop-agent.*`).
#[cfg(test)]
pub mod display_fixture;
pub mod fake_client;
#[cfg_attr(not(test), allow(dead_code))]
pub mod support;

#[cfg(test)]
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    mod controller;
    mod controller_registry;
    mod history_controller;
    mod reference_drafts;
    mod session_feed;
    mod session_ui_state;
    mod submission_lifecycle;
}

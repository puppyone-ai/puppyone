//! The product's Renderer controller tests (`tests/unit/agent/**/desktop-agent.*`).
pub mod display_fixture;
pub mod fake_client;
pub mod support;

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

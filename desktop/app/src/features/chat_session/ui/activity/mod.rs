//! `ui/activity`: tool activity presentation.
// What each activity shows and how tool steps fold are core's; the drawing
// is here.
pub use crate::features::chat_session::domain::{
    agent_activity_views, agent_tool_steps, folding_policy,
};
#[cfg(test)]
#[path = "../../../../../../../tests/regression/chat/component/po_app/ui/activity/tests.rs"]
mod component_tests;
mod html_artifacts;
pub mod viewed_images;

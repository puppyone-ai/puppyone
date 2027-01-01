//! Pure, GPUI-free presentation domain for unified chat sessions.
//!
//! All modules here are pure Rust over `po-contracts` DTOs and state snapshots —
//! zero GPUI dependencies, zero OS I/O, zero concrete provider branching.
pub mod activity_presentation;
pub mod agent_activity_views;
pub mod agent_tool_steps;
pub mod backend_routing;
pub mod chat_policy;
pub mod command_summary;
pub mod degraded_recovery;
pub mod error_presentation;
pub mod folding_policy;
pub mod history_presentation;
pub mod history_source;
pub mod history_target;
pub mod interactions;
pub mod markdown;
pub mod markdown_policy;
pub mod panel_presentation;
pub mod prompt_mentions;
pub mod runtime_inventory;
pub mod seeded;
pub mod session_activity;
pub mod session_controls;
pub mod stream_presentation;
pub mod tool_evidence;
pub mod tool_progress;
pub mod transcript_rows;
pub mod turn_feedback;
pub mod turn_timeline;
pub mod turn_wait;
pub mod ui_state;
pub mod view_model;

#[cfg(test)]
#[path = "../../../../../tests/regression/chat/unit/po_client/application/chat/domain/tests.rs"]
mod unit_tests;

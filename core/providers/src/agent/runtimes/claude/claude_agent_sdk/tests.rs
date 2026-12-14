//! The Agent SDK equivalent against the SDK's own behavior: CLI arguments,
//! the stream-json control protocol and the transcript-store helpers.
use super::process_transport::{build_args, build_env};
use super::query::query;
use super::sessions::{
    fork_session, get_session_info, get_session_messages, list_sessions, sanitize_path,
};
use super::{
    CanUseTool, ClaudeQuery, ForkSessionOptions, ListSessionsOptions, PermissionOptions,
    PromptSource, QueryOptions, SessionMessagesOptions, SpawnClaudeCodeProcess, SpawnOptions,
    SystemPrompt,
};
use crate::agent::application::tests_support::run_local;
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::runtimes::claude::claude_message_channel::ClaudeMessageChannel;
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::agent::transports::jsonl_rpc_connection::{ConnectionOptions, ProcessIo, Spawner};
use crate::agent::transports::test_support::{FakeChild, fake_spawner};
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn base_options() -> QueryOptions {
    QueryOptions {
        cwd: Some("/workspace".into()),
        env: Some(EnvMap::new()),
        path_to_claude_code_executable: Some("/tools/claude".into()),
        include_partial_messages: true,
        setting_sources: Some(vec!["user".into()]),
        ..Default::default()
    }
}

fn allow_everything() -> CanUseTool {
    Rc::new(|_tool, input, _options| {
        Box::pin(async move { Ok(json!({ "behavior": "allow", "updatedInput": input })) })
    })
}

#[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/claude/claude_agent_sdk/tests.rs"]
mod integration_tests;

#[cfg(feature = "live-tests")]
#[path = "../../../../../../../tests/regression/agent/live/po_providers/runtimes/claude/claude_agent_sdk/tests.rs"]
mod e2e_live_tests;

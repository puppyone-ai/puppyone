//! Host-owned Channel 1 service. Both transports call the same handler.
use crate::workspace::hosts::agent_session::protocol;

use crate::workspace::hosts::agent_session::artifact_discovery;
pub mod server;

pub use server::{
    BackgroundStopCallback, DefaultHostAgentExecutor, HostAgentExecutor, HostAgentSessionService,
    HostExecutionContext, HostExecutionMode, HostExecutionOutput, HostRunSink,
};

#[cfg(test)]
mod integration_tests;

#[cfg(any(test, feature = "test-support"))]
pub fn fake_with_agent_executor(
    root: std::path::PathBuf,
    executor: std::sync::Arc<dyn HostAgentExecutor>,
) -> std::sync::Arc<crate::workspace::hosts::testing::Fake> {
    use std::sync::Arc;
    crate::workspace::hosts::testing::fake_with_handler(
        root,
        Some(Arc::new(HostAgentSessionService::new(executor))),
    )
}

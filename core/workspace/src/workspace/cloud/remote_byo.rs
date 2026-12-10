//! The user's own CLI Agent on their cloud computer (Personal BYO), as the
//! client drives it today: the client opens `execd` streams on the computer
//! and a driver runs the CLI's native protocol over them.
//!
//! The driver is the Agent engine's (it reuses the products' adapters), so
//! the client does not link it: the composition root installs it
//! (`po_providers::install`), and the client calls [`driver`]. This is the
//! compatibility path for cloud computers without a PuppyOne Host; once
//! every cloud computer runs one, the client reaches it over the Host
//! protocol instead and this module goes.
use crate::cloud::auth::ScreenSocket;
use crate::workspace::cloud::personal_agent::{CliAgentId, CloudCliAccountSummary, CloudCliModel};
use futures_util::future::LocalBoxFuture;
use po_contracts::agent::agent_error::{AgentError, AgentResult};
use po_contracts::agent::contract::remote_byo::RemoteByoUpdate;
use std::rc::Rc;
use std::sync::OnceLock;
use tokio::sync::oneshot;

/// Opens a fresh `execd` stream on the computer: the first spawn, and every
/// transparent reconnect after the network drops.
pub type OpenSocket = Rc<dyn Fn() -> LocalBoxFuture<'static, AgentResult<ScreenSocket>>>;

/// One turn of the user's CLI on their cloud computer.
#[derive(Clone, Debug)]
pub struct RemoteByoTurnRequest {
    pub cli: CliAgentId,
    pub prompt: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Optional native provider session/thread id for multi-turn continuation.
    pub provider_session_id: Option<String>,
}

/// Combined result of live CLI inspection over `execd`: real provider models,
/// non-secret account metadata, and whether the CLI reported auth is required/expired.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteByoInspection {
    pub models: Vec<CloudCliModel>,
    pub account: Option<CloudCliAccountSummary>,
    pub requires_auth: bool,
}

/// Runs the CLI on the computer.
pub trait RemoteByoDriver: Send + Sync {
    /// Runs one turn; every update (deltas, tools, the terminal state) goes
    /// to `on_update`. Resolves when the turn has ended.
    fn run_turn(
        &self,
        request: RemoteByoTurnRequest,
        open: OpenSocket,
        stop: oneshot::Receiver<()>,
        on_update: Box<dyn Fn(RemoteByoUpdate)>,
    ) -> LocalBoxFuture<'static, ()>;

    /// Asks the CLI for its live models and account.
    fn inspect(&self, cli: CliAgentId, open: OpenSocket) -> LocalBoxFuture<'static, AgentResult<RemoteByoInspection>>;
}

static DRIVER: OnceLock<Box<dyn RemoteByoDriver>> = OnceLock::new();

/// Installs the driver (once; later calls do nothing).
pub fn install_driver(driver: Box<dyn RemoteByoDriver>) {
    let _ = DRIVER.set(driver);
}

/// The installed driver, or why there is none.
pub fn driver() -> AgentResult<&'static dyn RemoteByoDriver> {
    DRIVER
        .get()
        .map(|driver| driver.as_ref())
        .ok_or_else(|| AgentError::new("No Personal BYO driver is installed in this program."))
}

#[cfg(test)]
#[path = "remote_byo_tests.rs"]
mod unit_tests;

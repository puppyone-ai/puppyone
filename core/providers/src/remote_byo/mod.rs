//! Sanctioned public facade for Personal BYO remote sandbox execution
//! (`po_providers::remote_byo`).
//!
//! Presentation and Cloud feature layers import from this facade rather than
//! reaching into the products' `runtimes` or the engine's `transports`.
pub use crate::agent::runtimes::remote_byo_runner::{
    RemoteByoInspection, RemoteByoTurnOutcome, RemoteByoTurnRequest, RemoteByoUpdate,
    inspect_remote_byo_local, parse_remote_byo_inspection_account,
    parse_remote_byo_inspection_models, run_remote_byo_turn_local,
};
pub use crate::agent::transports::remote_process::{
    REMOTE_WORKSPACE_ROOT, RemoteExecConnector, RemoteExecTransport, RemoteProcessConfig,
    ScreenSocketExecTransport,
};

/// The engine's Personal BYO driver: the products' native adapters over the
/// computer's `execd` streams. [`crate::install`] installs it for the client
/// (`po_workspace::workspace::cloud::remote_byo::driver`).
pub(crate) struct EngineDriver;

fn connector(open: crate::workspace::cloud::remote_byo::OpenSocket) -> RemoteExecConnector {
    std::rc::Rc::new(move || {
        let open = open.clone();
        Box::pin(async move {
            let socket = open().await?;
            Ok(std::rc::Rc::new(ScreenSocketExecTransport::new(socket))
                as std::rc::Rc<dyn RemoteExecTransport>)
        })
    })
}

impl crate::workspace::cloud::remote_byo::RemoteByoDriver for EngineDriver {
    fn run_turn(
        &self,
        request: RemoteByoTurnRequest,
        open: crate::workspace::cloud::remote_byo::OpenSocket,
        stop: tokio::sync::oneshot::Receiver<()>,
        on_update: Box<dyn Fn(RemoteByoUpdate)>,
    ) -> futures_util::future::LocalBoxFuture<'static, ()> {
        Box::pin(async move {
            let _ = run_remote_byo_turn_local(
                request,
                connector(open),
                RemoteProcessConfig::default(),
                stop,
                on_update,
            )
            .await;
        })
    }

    fn inspect(
        &self,
        cli: crate::workspace::cloud::personal_agent::CliAgentId,
        open: crate::workspace::cloud::remote_byo::OpenSocket,
    ) -> futures_util::future::LocalBoxFuture<'static, crate::agent::agent_error::AgentResult<RemoteByoInspection>>
    {
        Box::pin(async move {
            inspect_remote_byo_local(cli, connector(open), RemoteProcessConfig::default()).await
        })
    }
}

#[cfg(test)]
#[path = "remote_byo_tests.rs"]
mod unit_tests;
